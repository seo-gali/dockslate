use crate::docker::{self, text, Client};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub(crate) const APPROVAL_TTL: Duration = Duration::from_secs(120);
static APPROVALS: OnceLock<Mutex<HashMap<String, NetworkApproval>>> = OnceLock::new();

pub(crate) struct EngineBinding {
    identity: String,
    owner: String,
    context: String,
    api: String,
}
impl EngineBinding {
    pub(crate) fn capture(client: &Client) -> Self {
        Self {
            identity: client.identity.clone(),
            owner: client.transport.owner.clone(),
            context: client.transport.context.clone(),
            api: client.api.clone(),
        }
    }
    pub(crate) fn verify(&self, client: &Client) -> Result<(), String> {
        if self.identity != client.identity
            || !self.owner.eq_ignore_ascii_case(&client.transport.owner)
            || self.context != client.transport.context
            || self.api != client.api
            || client.json("GET", "/info")?["ID"].as_str() != Some(&self.identity)
        {
            return Err(
                "Engine identity or runtime ownership changed; create a new approval preview"
                    .into(),
            );
        }
        Ok(())
    }
}

struct NetworkApproval {
    id: String,
    engine: EngineBinding,
    fingerprint: Value,
    references: Value,
    created: Instant,
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
pub(crate) fn object_id(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}
pub(crate) fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                (byte as char).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}
#[cfg(windows)]
pub(crate) fn approval_token() -> Result<String, String> {
    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptGenRandom(
            algorithm: *mut std::ffi::c_void,
            buffer: *mut u8,
            length: u32,
            flags: u32,
        ) -> i32;
    }
    let mut bytes = [0u8; 32];
    if unsafe { BCryptGenRandom(std::ptr::null_mut(), bytes.as_mut_ptr(), 32, 2) } < 0 {
        return Err("Approval token creation failed".into());
    }
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}
#[cfg(not(windows))]
pub(crate) fn approval_token() -> Result<String, String> {
    Err("This operation requires Windows".into())
}

fn builtin(network: &Value) -> bool {
    matches!(network["Name"].as_str(), Some("bridge" | "host" | "none"))
        || network["Labels"]["com.docker.network.bridge.default_bridge"].as_str() == Some("true")
}
fn fingerprint(network: &Value) -> Value {
    let mut value = network.clone();
    if let Some(object) = value.as_object_mut() {
        object.remove("Containers");
    }
    value
}
fn inspect_network(client: &Client, id: &str) -> Result<Value, String> {
    if !object_id(id) {
        return Err("Invalid network ID".into());
    }
    let network = client.json("GET", &format!("/networks/{id}"))?;
    if network["Id"].as_str() != Some(id) || network["Name"].as_str().is_none_or(str::is_empty) {
        return Err("Network identity could not be verified".into());
    }
    Ok(network)
}
fn container_name(container: &Value) -> Result<String, String> {
    let names = container["Names"]
        .as_array()
        .ok_or("Container names are unavailable; network references cannot be verified")?;
    let mut names: Vec<_> = names
        .iter()
        .map(|value| {
            value
                .as_str()
                .filter(|name| !name.is_empty())
                .map(|name| name.trim_start_matches('/').to_owned())
                .ok_or("Invalid container name")
        })
        .collect::<Result<_, _>>()?;
    names.sort();
    names.dedup();
    if names.is_empty() {
        return Err("Container name is unavailable; network references cannot be verified".into());
    }
    Ok(names.join(", "))
}
fn matches_network(value: &str, id: &str, name: &str) -> bool {
    value == name
        || (!value.is_empty()
            && value.len() <= id.len()
            && value.bytes().all(|byte| byte.is_ascii_hexdigit())
            && id.starts_with(value))
}
fn references(network: &Value, containers: &[Value], inspected: bool) -> Result<Value, String> {
    let id = network["Id"].as_str().ok_or("Network ID is unavailable")?;
    let name = network["Name"]
        .as_str()
        .ok_or("Network name is unavailable")?;
    let mut found = BTreeMap::new();
    let mut seen = HashSet::new();
    for container in containers {
        let container_id = container["Id"]
            .as_str()
            .filter(|id| object_id(id))
            .ok_or("Invalid container identity; network references cannot be verified")?;
        if !seen.insert(container_id) {
            return Err("Duplicate container identity; refresh the resource list".into());
        }
        let networks = container["NetworkSettings"]["Networks"]
            .as_object()
            .ok_or("Container network attachments are unavailable; deletion is blocked")?;
        let mode = container["HostConfig"]["NetworkMode"]
            .as_str()
            .ok_or("Container network mode is unavailable; deletion is blocked")?;
        let attached = networks
            .iter()
            .try_fold(false, |matched, (key, attachment)| {
                let network_id = attachment["NetworkID"]
                    .as_str()
                    .ok_or("Container network identity is unavailable; deletion is blocked")?;
                Ok::<_, String>(matched || network_id == id || matches_network(key, id, name))
            })?;
        if attached || matches_network(mode, id, name) || (mode == "default" && name == "bridge") {
            let state = container["State"]
                .as_str()
                .filter(|state| !state.is_empty())
                .ok_or("Container state is unavailable; network references cannot be verified")?;
            found.insert(
                container_id.to_owned(),
                json!({"id":container_id,"name":container_name(container)?,"state":state}),
            );
        }
    }
    if inspected && !network["Containers"].is_object() {
        return Err("Network endpoint references are unavailable; deletion is blocked".into());
    }
    for (container_id, endpoint) in network["Containers"].as_object().into_iter().flatten() {
        if !object_id(container_id) {
            return Err("Invalid network endpoint identity; deletion is blocked".into());
        }
        found.entry(container_id.clone()).or_insert_with(|| {
            json!({"id":container_id,"name":endpoint["Name"].as_str().unwrap_or(container_id),"state":"unknown"})
        });
    }
    Ok(json!(found.into_values().collect::<Vec<_>>()))
}
fn deletion_block(network: &Value, references: &Value) -> Option<&'static str> {
    if builtin(network) {
        Some("Built-in networks cannot be deleted")
    } else if references.as_array().is_none_or(|items| !items.is_empty()) {
        Some("Network is referenced by containers; remove its container references first")
    } else if network["Scope"].as_str() != Some("local")
        || network["ConfigOnly"].as_bool() != Some(false)
        || network["Ingress"].as_bool() != Some(false)
        || network["Driver"].as_str().is_none_or(str::is_empty)
        || network["Internal"].as_bool().is_none()
        || !network["IPAM"].is_object()
    {
        Some("Only verified local, non-ingress, non-config networks can be deleted")
    } else {
        None
    }
}
pub(crate) fn deletion_snapshot(client: &Client, id: &str, containers: &[Value]) -> Result<Value, String> {
    let network = inspect_network(client, id)?;
    deletion_state(&network, containers)
}
fn deletion_state(network: &Value, containers: &[Value]) -> Result<Value, String> {
    let references = references(network, containers, true)?;
    if let Some(reason) = deletion_block(network, &references) { return Err(reason.into()); }
    Ok(fingerprint(network))
}
fn row(network: &Value, references: &Value) -> Value {
    let reason = deletion_block(network, references);
    json!({
        "id":network["Id"],"name":network["Name"],"driver":network["Driver"],
        "scope":network["Scope"],"internal":network["Internal"],"builtin":builtin(network),
        "ipam":network["IPAM"],"containers":references,"deletable":reason.is_none(),
        "deleteBlockedReason":reason
    })
}

pub(crate) fn networks_from_values(
    networks: &Value,
    containers: &[Value],
) -> Result<Value, String> {
    let networks = networks.as_array().ok_or("Invalid Docker network list")?;
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    for network in networks {
        let id = network["Id"]
            .as_str()
            .filter(|id| object_id(id))
            .ok_or("Network ID is unavailable")?;
        if !seen.insert(id) {
            return Err("Duplicate network identity; refresh the resource list".into());
        }
        if network["Name"].as_str().is_none_or(str::is_empty) {
            return Err("Network name is unavailable".into());
        }
        let references = references(network, containers, false)?;
        result.push(row(network, &references));
    }
    result.sort_by(|left, right| left["name"].as_str().cmp(&right["name"].as_str()));
    Ok(json!(result))
}
pub fn networks_list() -> Result<Value, String> {
    let client = docker::connected()?;
    let (networks, containers) = std::thread::scope(|scope| {
        let networks = scope.spawn(|| client.json("GET", "/networks"));
        let containers = client.containers();
        (networks.join().unwrap_or_else(|_| Err("Network list worker failed.".into())), containers)
    });
    networks_from_values(&networks?, &containers?)
}

pub(crate) fn prune_previews(token: Option<&str>) -> bool {
    let Some(store) = APPROVALS.get() else { return false };
    let Ok(mut current) = store.lock() else { return false };
    if let Some(token) = token {
        return current.remove(token).is_some();
    }
    current.retain(|_, preview| preview.created.elapsed() < APPROVAL_TTL);
    false
}

pub fn network_delete_preview(id: String) -> Result<Value, String> {
    if !object_id(&id) { return Err("Invalid network ID".into()); }
    let client = docker::connected()?;
    let (network, containers) = std::thread::scope(|scope| {
        let network = scope.spawn(|| inspect_network(&client, &id));
        let containers = client.containers();
        (network.join().unwrap_or_else(|_| Err("Network preview worker failed.".into())), containers)
    });
    let network = network?;
    let references = references(&network, &containers?, true)?;
    if let Some(reason) = deletion_block(&network, &references) {
        return Err(reason.into());
    }
    crate::previews::watch()?;
    let token = approval_token()?;
    let mut approvals = APPROVALS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .map_err(|_| "Network approval state unavailable")?;
    approvals.retain(|_, value| value.created.elapsed() < APPROVAL_TTL && value.id != id);
    if approvals.len() >= 20 {
        return Err(
            "Too many pending network previews; wait for an existing preview to expire".into(),
        );
    }
    approvals.insert(
        token.clone(),
        NetworkApproval {
            id: id.clone(),
            engine: EngineBinding::capture(&client),
            fingerprint: fingerprint(&network),
            references: references.clone(),
            created: Instant::now(),
        },
    );
    Ok(json!({
        "token":token,"kind":"network_delete","targets":[id],"network":row(&network,&references),
        "impact":["Only this unused network configuration will be deleted. Containers, images and volumes are retained.","This action cannot be undone within DockSlate. Recreating the network may assign a different ID or subnet."],
        "recoverable":false,"expiresAt":now_ms()+APPROVAL_TTL.as_millis() as u64,"estimatedBytes":null
    }))
}

pub fn network_delete_execute(token: String, approved: bool) -> Result<Value, String> {
    if !object_id(&token) {
        return Err("Invalid network approval token".into());
    }
    let approval = APPROVALS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .map_err(|_| "Network approval state unavailable")?
        .remove(&token)
        .ok_or("Network approval is missing or already consumed")?;
    if !approved {
        return Err("Explicit user approval is required".into());
    }
    if approval.created.elapsed() >= APPROVAL_TTL {
        return Err("Network approval expired; create a new preview".into());
    }
    let client = docker::connected()?;
    approval.engine.verify(&client)?;
    let network = inspect_network(&client, &approval.id)?;
    let references = references(&network, &client.containers()?, true)?;
    if fingerprint(&network) != approval.fingerprint || references != approval.references {
        return Err(
            "Network configuration or container references changed; create a new approval preview"
                .into(),
        );
    }
    if let Some(reason) = deletion_block(&network, &references) {
        return Err(reason.into());
    }
    approval.engine.verify(&client)?;
    client.json("DELETE", &format!("/networks/{}", approval.id))?;
    Ok(json!({"message":"Network deleted","deleted":[approval.id],"failed":[]}))
}

#[cfg(test)]
mod security_tests {
    use super::*;
    #[test]
    fn resource_deletion_rejects_builtin_referenced_and_unverified_networks() {
        let network = json!({"Id":"a".repeat(64),"Name":"project_default","Driver":"bridge","Scope":"local","ConfigOnly":false,"Ingress":false,"Internal":false,"IPAM":{},"Containers":{}});
        let approved = deletion_state(&network, &[]).unwrap();
        let container = json!({"Id":"b".repeat(64),"Names":["/stopped-db"],"State":"exited","HostConfig":{"NetworkMode":"project_default"},"NetworkSettings":{"Networks":{"project_default":{"NetworkID":"a".repeat(64)}}}});
        assert!(deletion_state(&network, &[container]).is_err());
        assert!(deletion_state(&network, &[json!({"Id":"b".repeat(64)})]).is_err());
        let mut changed = network.clone();
        changed["Internal"] = json!(true);
        assert_ne!(deletion_state(&changed, &[]).unwrap(), approved);
        changed["Name"] = json!("bridge");
        assert!(deletion_state(&changed, &[]).is_err());
        changed["Name"] = json!("custom");
        changed["Scope"] = json!("swarm");
        assert!(deletion_state(&changed, &[]).is_err());
        changed["Scope"] = json!("local");
        changed["Containers"] = Value::Null;
        assert!(deletion_state(&changed, &[]).is_err());
    }
    #[test]
    fn expired_network_approval_is_consumed_without_contacting_engine() {
        let token = approval_token().unwrap();
        APPROVALS.get_or_init(||Mutex::new(HashMap::new())).lock().unwrap().insert(token.clone(),NetworkApproval {
            created:Instant::now()-APPROVAL_TTL,
            engine:EngineBinding {identity:String::new(),owner:String::new(),context:String::new(),api:String::new()},
            id:String::new(),fingerprint:Value::Null,references:Value::Null,
        });
        let error=network_delete_execute(token.clone(),true).unwrap_err();
        assert!(error.contains("expired"));
        assert!(network_delete_execute(token,true).unwrap_err().contains("already consumed"));
    }
}

fn subnet(value: &str) -> Result<(std::net::Ipv4Addr, u32), String> {
    let invalid = || "IP 대역은 172.30.0.0/16처럼 입력해 주세요.".to_string();
    let (address, prefix) = value.split_once('/').ok_or_else(invalid)?;
    let address: std::net::Ipv4Addr = address.parse().map_err(|_| invalid())?;
    let prefix: u32 = prefix.parse().map_err(|_| invalid())?;
    if !(8..=30).contains(&prefix) || u32::from(address) & (u32::MAX >> prefix) != 0 {
        return Err(invalid());
    }
    Ok((address, u32::MAX << (32 - prefix)))
}

pub fn network_attach(id: String, container: String, connect: bool) -> Result<Value, String> {
    let _lock = docker::MUTATION.lock().map_err(|_| "Operation lock unavailable")?;
    let client = docker::connected()?;
    let network = inspect_network(&client, &id)?;
    if ["host", "none"].contains(&text(&network, "Name")) {
        return Err("host와 none 네트워크에는 연결을 추가하거나 해제할 수 없습니다.".into());
    }
    client.transport.network_attachment(&client.api, &id, &container, connect).map_err(|error| {
        if error.contains("already exists in network") { "이미 이 네트워크에 연결된 컨테이너입니다.".into() }
        else if error.contains("is not connected to") { "이미 연결이 해제된 컨테이너입니다.".into() }
        else { error }
    })?;
    Ok(json!({"message":if connect { "컨테이너를 네트워크에 연결했습니다." } else { "컨테이너의 네트워크 연결을 해제했습니다." }}))
}

pub fn network_create(name: String, internal: bool, subnet_value: String, gateway: String) -> Result<Value, String> {
    let (subnet_value, gateway) = (subnet_value.trim(), gateway.trim());
    if !gateway.is_empty() && subnet_value.is_empty() {
        return Err("게이트웨이를 지정하려면 IP 대역도 입력해 주세요.".into());
    }
    let mut ipam = json!({"Driver":"default"});
    if !subnet_value.is_empty() {
        let (address, mask) = subnet(subnet_value)?;
        let mut config = json!({"Subnet":subnet_value});
        if !gateway.is_empty() {
            let value: std::net::Ipv4Addr = gateway.parse().map_err(|_| "게이트웨이는 172.30.0.1처럼 입력해 주세요.")?;
            if u32::from(value) & mask != u32::from(address) || value == address {
                return Err("게이트웨이는 입력한 IP 대역 안의 주소여야 합니다.".into());
            }
            config["Gateway"] = json!(gateway);
        }
        ipam["Config"] = json!([config]);
    }
    let _lock = docker::MUTATION.lock().map_err(|_| "Operation lock unavailable")?;
    let has_controls = name.chars().any(char::is_control);
    let name = name.trim();
    if has_controls || name.is_empty()
        || name.len() > 63
        || !name.as_bytes()[0].is_ascii_alphanumeric()
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
        || ["bridge", "host", "none", "default", "ingress"].contains(&name)
    {
        return Err("네트워크 이름은 영문·숫자로 시작하는 1~63자의 영문·숫자·밑줄·마침표·하이픈을 사용하세요. 기본 네트워크 이름은 사용할 수 없습니다.".into());
    }
    let client = docker::connected()?;
    let networks = client.json("GET", "/networks")?;
    let networks = networks
        .as_array()
        .ok_or("Docker 네트워크 목록을 확인하지 못했습니다.")?;
    if networks.iter().any(|network| text(network, "Name") == name) {
        return Err("같은 이름의 Docker 네트워크가 이미 있습니다. 다른 이름을 입력하세요.".into());
    }
    let body = serde_json::to_vec(&json!({
        "Name":name,"Driver":"bridge","Scope":"local","Internal":internal,
        "Attachable":false,"Ingress":false,"ConfigOnly":false,"IPAM":ipam
    }))
    .map_err(|_| "네트워크 생성 요청을 구성하지 못했습니다.")?;
    let response =
        client
            .transport
            .create_network(&client.api, &body, docker::REQUEST_TIMEOUT, docker::BODY_LIMIT)?;
    let response: Value = serde_json::from_slice(&response)
        .map_err(|_| "네트워크 생성 응답을 읽지 못했습니다. 네트워크 목록을 새로고침하세요.")?;
    let id = text(&response, "Id");
    if !object_id(id) {
        return Err(
            "생성된 네트워크 ID를 확인하지 못했습니다. 네트워크 목록을 새로고침하세요.".into(),
        );
    }
    let network = client
        .json("GET", &format!("/networks/{id}"))
        .map_err(|error| format!("네트워크 {name} ({id})를 생성했지만 설정 확인을 완료하지 못했습니다. 네트워크 목록을 새로고침하세요. {error}"))?;
    if !docker::supported_network(&network)
        || text(&network, "Id") != id
        || text(&network, "Name") != name
        || text(&network, "Driver") != "bridge"
        || network["Internal"] != internal
    {
        return Err(format!(
            "네트워크 {name} ({id})의 설정이 요청과 다릅니다. 네트워크 목록을 새로고침하세요."
        ));
    }
    serde_json::to_value(crate::contracts::NetworkCreated { id, name, internal }).map_err(|error| error.to_string())
}
