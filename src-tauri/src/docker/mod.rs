use crate::contracts::DockerSnapshot;
use crate::transport::Transport;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, OnceLock,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

mod snapshot;
mod containers;
mod run;
mod observe;
mod images;
mod usage;
mod cleanup;
pub(crate) use snapshot::*;
pub(crate) use containers::*;
pub(crate) use run::*;
pub(crate) use observe::*;
pub(crate) use images::*;
pub(crate) use usage::*;
pub(crate) use cleanup::*;

const ENDPOINT: &str = "wsl://DockSlate/var/run/docker.sock";
pub(crate) const BODY_LIMIT: usize = 16 * 1024 * 1024;
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
pub(crate) static MUTATION: Mutex<()> = Mutex::new(());
static PULLING: AtomicBool = AtomicBool::new(false);

#[derive(Clone)]
pub(crate) struct Client {
    pub(crate) transport: Transport,
    context: String,
    owner: String,
    pub(crate) api: String,
    server: String,
    pub(crate) identity: String,
    cache_api_supported: bool,
    engine_cpu_count: Option<u64>,
    memory_total_bytes: Option<u64>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn status(state: &str, message: &str, context: Option<&str>, owner: Option<&str>) -> Value {
    json!({"state":state,"context":context,"endpoint":ENDPOINT,"engine":null,"serverVersion":null,"apiVersion":null,"ownerPath":owner,"message":message})
}
fn failure_state(message: &str) -> &'static str {
    if message.starts_with("A runtime or disk operation is running;") {
        "busy"
    } else if message.contains("error 5")
        || message.to_ascii_lowercase().contains("permission denied")
    {
        "permission_denied"
    } else if message.starts_with("Unsupported")
        || message.contains("verification")
        || message.contains("cannot be verified")
    {
        "unsupported"
    } else {
        "unavailable"
    }
}
fn api_number(value: &str) -> Result<u32, String> {
    let Some(minor) = value.strip_prefix("1.") else {
        return Err("Unsupported Docker API version".into());
    };
    minor
        .parse()
        .map_err(|_| "Unsupported Docker API version".into())
}

fn probe() -> Result<(Value, Option<Client>), String> {
    probe_transport(Transport::discover())
}

fn probe_transport(
    transport: Result<Transport, String>,
) -> Result<(Value, Option<Client>), String> {
    let transport = match transport {
        Ok(transport) => transport,
        Err(message) => {
            return Ok((
                status(failure_state(&message), &message, Some("DockSlate"), None),
                None,
            ))
        }
    };
    let owner = transport.owner.clone();
    let context = transport.context.clone();
    let result: Result<(Value, Option<Client>), String> = (|| {
        let version: Value = serde_json::from_slice(&transport.request(
            "GET",
            "/version",
            REQUEST_TIMEOUT,
            BODY_LIMIT,
        )?)
        .map_err(|_| "Invalid Docker version response")?;
        if version["Os"].as_str() != Some("linux")
            || !version["Components"].as_array().is_some_and(|parts| {
                parts
                    .iter()
                    .any(|part| part["Name"].as_str() == Some("Engine"))
            })
        {
            return Err(
                "Unsupported engine; Linux Moby Engine required, containerd is not Docker Engine"
                    .into(),
            );
        }
        let server = version["Version"]
            .as_str()
            .ok_or("Docker Engine version unavailable")?
            .to_owned();
        let max_api = api_number(
            version["ApiVersion"]
                .as_str()
                .ok_or("Docker API version unavailable")?,
        )?;
        let min_api = api_number(
            version["MinAPIVersion"]
                .as_str()
                .ok_or("Docker minimum API version unavailable")?,
        )?;
        let negotiated = max_api.min(55);
        if negotiated < min_api || negotiated < 41 {
            return Err("Unsupported Docker API range; API 1.41 through 1.55 required".into());
        }
        let api = format!("1.{negotiated}");
        let mut client = Client {
            transport,
            context: context.clone(),
            owner: owner.clone(),
            api: api.clone(),
            server: server.clone(),
            identity: String::new(),
            cache_api_supported: min_api <= 51 && max_api >= 51,
            engine_cpu_count: None,
            memory_total_bytes: None,
        };
        let info = client.json("GET", "/info")?;
        if info["OSType"].as_str() != Some("linux")
            || info["OperatingSystem"]
                .as_str()
                .is_some_and(|os| os.to_ascii_lowercase().contains("docker desktop"))
        {
            return Err("Unsupported engine operating system".into());
        }
        client.identity = info["ID"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or("Engine identity unavailable; operation blocked")?
            .to_owned();
        client.engine_cpu_count = info["NCPU"].as_u64().filter(|count| *count > 0);
        client.memory_total_bytes = info["MemTotal"].as_u64().filter(|bytes| *bytes > 0);
        Ok((
            json!({"state":"connected","context":context,"endpoint":ENDPOINT,"engine":"moby","provider":"DockSlate","serverVersion":server,"apiVersion":api,"ownerPath":owner,"message":"Verified independent DockSlate Moby Engine", "id":info["ID"],"os":info["OperatingSystem"],"kernel":info["KernelVersion"],"architecture":info["Architecture"],"storageDriver":info["Driver"],"cpuCount":info["NCPU"],"memoryTotalBytes":info["MemTotal"],"dockerRootDir":info["DockerRootDir"],"appVersion":env!("CARGO_PKG_VERSION")}),
            Some(client),
        ))
    })();
    match result {
        Ok(value) => Ok(value),
        Err(message) => Ok((
            status(
                failure_state(&message),
                &message,
                Some(&context),
                Some(&owner),
            ),
            None,
        )),
    }
}

impl Client {
    pub(crate) fn bytes(
        &self,
        method: &str,
        path: &str,
        timeout: Duration,
        limit: usize,
    ) -> Result<Vec<u8>, String> {
        self.bytes_version(&self.api, method, path, timeout, limit)
    }
    fn bytes_version(
        &self,
        api: &str,
        method: &str,
        path: &str,
        timeout: Duration,
        limit: usize,
    ) -> Result<Vec<u8>, String> {
        self.transport.request(method, &format!("/v{api}{path}"), timeout, limit).map_err(|message| {
            if method != "GET" && !message.starts_with("Docker HTTP") && !message.starts_with("Invalid internal Docker request") { format!("{message}. The operation outcome is unknown; refresh the engine state before retrying.") } else { message }
        })
    }
    pub(crate) fn json(&self, method: &str, path: &str) -> Result<Value, String> {
        let timeout = if method == "DELETE" { Duration::from_secs(120) } else { REQUEST_TIMEOUT };
        let body = self.bytes(method, path, timeout, BODY_LIMIT)?;
        if body.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&body).map_err(|_| "Invalid Docker JSON response".into())
    }
    pub(crate) fn containers(&self) -> Result<Vec<Value>, String> {
        self.json("GET", "/containers/json?all=1")?
            .as_array()
            .cloned()
            .ok_or_else(|| "Invalid Docker container list".into())
    }
    fn images(&self) -> Result<Vec<Value>, String> {
        self.json("GET", "/images/json?all=0")?
            .as_array()
            .cloned()
            .ok_or_else(|| "Invalid Docker image list".into())
    }
    pub(crate) fn usage(&self) -> Result<Value, String> {
        let usage = self.json("GET", "/system/df")?;
        for key in ["Images", "Containers", "Volumes", "BuildCache"] {
            if !usage
                .get(key)
                .is_some_and(|value| value.is_array() || value.is_null())
            {
                return Err(format!("Docker disk usage field {key} is unavailable"));
            }
        }
        Ok(usage)
    }
    fn cache_supported(&self) -> bool {
        self.cache_api_supported
    }
    fn prune_cache(&self, filters: &str) -> Result<Value, String> {
        if !self.cache_supported() {
            return Err("Selective cache cleanup requires supported Docker API 1.51".into());
        }
        let body = self.bytes_version(
            "1.51",
            "POST",
            &format!("/build/prune?all=0&filters={filters}"),
            REQUEST_TIMEOUT,
            BODY_LIMIT,
        )?;
        serde_json::from_slice(&body)
            .map_err(|_| "Invalid Docker cache cleanup response; outcome may be unknown".into())
    }
}
pub(crate) fn connected() -> Result<Client, String> {
    let (state, client) = probe()?;
    client.ok_or_else(|| text(&state, "message").to_owned())
}

pub(crate) struct BuildEngine(Client);
pub(crate) fn prepare_image_build() -> Result<BuildEngine, String> {
    connected().map(BuildEngine)
}
impl BuildEngine {
    pub(crate) fn path(&self, path: &str) -> Result<String, String> {
        self.0.transport.build_path(path)
    }
    fn verify_identity(&self) -> Result<(), String> {
        if text(&self.0.json("GET", "/info")?, "ID") != self.0.identity {
            return Err("엔진 ID가 변경되었습니다. 연결을 새로고침한 뒤 다시 빌드하세요.".into());
        }
        Ok(())
    }
    pub(crate) fn spawn_on(
        &self,
        context: &str,
        dockerfile: &str,
        tag: &str,
        no_cache: bool,
        builder: &str,
    ) -> Result<std::process::Child, String> {
        self.verify_identity()?;
        self.0
            .transport
            .spawn_configured_image_build(context, dockerfile, tag, no_cache, builder)
    }
    pub(crate) fn cancel(&self) -> Result<(), String> {
        self.0.transport.cancel_image_build()
    }
    pub(crate) fn image_id(&self, tag: &str) -> Result<String, String> {
        self.verify_identity()?;
        let image = self
            .0
            .json("GET", &format!("/images/{}/json", encode(tag)))?;
        let id = text(&image, "Id");
        if !image_id(id) {
            return Err("빌드한 로컬 이미지 ID를 확인할 수 없습니다.".into());
        }
        Ok(id.into())
    }
}
pub(crate) fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("")
}
fn array(value: &Value, key: &str) -> Vec<Value> {
    value[key].as_array().cloned().unwrap_or_default()
}
pub(crate) fn image_id(id: &str) -> bool {
    id.strip_prefix("sha256:").is_some_and(container_id)
}
fn container_id(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn cache_id(id: &str) -> bool {
    (1..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}
fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

pub fn engine_status() -> Result<Value, String> {
    probe().map(|(status, _)| status)
}
