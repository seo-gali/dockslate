use crate::docker::{self, connected, text, Client};
use crate::resources::{encode, object_id};
use serde_json::{json, Value};
use std::{path::Path, time::Duration};

const COMMAND_LIMIT: usize = 4 * 1024 * 1024;
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(2 * 60 * 60);

fn split_reference(reference: &str) -> Result<(String, String), String> {
    let reference = reference.trim();
    if !crate::image_build::valid_tag(reference) {
        return Err("이미지 이름과 태그를 확인해 주세요. 예: my-app:1.0".into());
    }
    Ok(match reference.rsplit_once(':') {
        Some((repository, tag)) if !tag.contains('/') => (repository.into(), tag.into()),
        _ => (reference.into(), "latest".into()),
    })
}

fn registry(reference: &str) -> &str {
    match reference.split_once('/') {
        Some((host, _)) if host.contains(['.', ':']) || host == "localhost" => host,
        _ => "docker.io",
    }
}

fn valid_registry(server: &str) -> bool {
    !server.is_empty()
        && server.len() <= 253
        && server.as_bytes()[0].is_ascii_alphanumeric()
        && server.bytes().all(|byte| byte.is_ascii_alphanumeric() || b".-:".contains(&byte))
}

fn run(client: &Client, arguments: &[&str], input: Option<&[u8]>, timeout: Duration) -> Result<String, String> {
    let arguments: Vec<String> = arguments.iter().map(|value| (*value).to_owned()).collect();
    let output = client.transport.docker_command(&arguments, true, input, timeout, COMMAND_LIMIT)?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    if output.status.success() {
        return Ok(stdout.into_owned());
    }
    let error = String::from_utf8_lossy(&output.stderr);
    let detail = if error.trim().is_empty() { stdout.trim() } else { error.trim() };
    let count = detail.chars().count();
    Err(detail.chars().skip(count.saturating_sub(1500)).collect())
}

fn container(client: &Client, id: &str) -> Result<Value, String> {
    if !object_id(id) {
        return Err("컨테이너 ID가 올바르지 않습니다.".into());
    }
    let value = client.json("GET", &format!("/containers/{id}/json"))?;
    if text(&value, "Id") != id {
        return Err("컨테이너를 확인하지 못했습니다. 목록을 새로고침해 주세요.".into());
    }
    Ok(value)
}

pub fn container_top(id: String) -> Result<Value, String> {
    let client = connected()?;
    if text(&container(&client, &id)?["State"], "Status") != "running" {
        return Err("실행 중인 컨테이너의 프로세스만 볼 수 있습니다.".into());
    }
    let value = client.json("GET", &format!("/containers/{id}/top"))?;
    Ok(json!({"titles":value["Titles"],"processes":value["Processes"]}))
}

pub fn container_changes(id: String) -> Result<Value, String> {
    let client = connected()?;
    container(&client, &id)?;
    let value = client.json("GET", &format!("/containers/{id}/changes"))?;
    let changes: Vec<&Value> = value.as_array().map(|items| items.iter().collect()).unwrap_or_default();
    Ok(json!({
        "total":changes.len(),
        "changes":changes.iter().take(2000).map(|change| json!({
            "path":change["Path"],
            "kind":match change["Kind"].as_u64() { Some(1) => "added", Some(2) => "deleted", _ => "changed" }
        })).collect::<Vec<_>>()
    }))
}

pub fn container_commit(id: String, reference: String) -> Result<Value, String> {
    let (repository, tag) = split_reference(&reference)?;
    let client = connected()?;
    container(&client, &id)?;
    let bytes = client.bytes(
        "POST",
        &format!("/commit?container={id}&repo={}&tag={}&pause=true", encode(&repository), encode(&tag)),
        Duration::from_secs(1800),
        docker::BODY_LIMIT,
    )?;
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|_| "저장한 이미지를 확인하지 못했습니다. 이미지 목록을 새로고침해 주세요.")?;
    if text(&value, "Id").is_empty() {
        return Err("저장한 이미지를 확인하지 못했습니다. 이미지 목록을 새로고침해 주세요.".into());
    }
    Ok(json!({"message":format!("{repository}:{tag} 이미지로 저장했습니다.")}))
}

pub fn container_copy(id: String, path: String, direction: String) -> Result<Value, String> {
    if !path.starts_with('/') || path.len() > 4096 || path.chars().any(char::is_control) {
        return Err("컨테이너 경로를 확인해 주세요.".into());
    }
    let client = connected()?;
    container(&client, &id)?;
    let selected = match direction.as_str() {
        "export" => crate::image_build::pick_folder("컨테이너 파일을 저장할 폴더 선택".into())?,
        "import-folder" => crate::image_build::pick_folder("컨테이너에 복사할 폴더 선택".into())?,
        "import-file" => crate::builds::pick_any_file()?,
        _ => return Err("지원하지 않는 복사 방향입니다.".into()),
    };
    let Some(selected) = selected else { return Ok(json!({"cancelled":true})) };
    let _transfer = docker::begin_transfer()?;
    let guest = client.transport.build_path(&selected)?;
    let remote = format!("{id}:{path}");
    if direction == "export" {
        let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
        if name.is_empty() {
            return Err("복사할 파일이나 폴더를 선택해 주세요.".into());
        }
        if name.contains(['<', '>', ':', '"', '\\', '|', '?', '*']) {
            return Err("Windows에서 사용할 수 없는 이름이라 복사하지 못했습니다.".into());
        }
        if Path::new(&selected).join(name).try_exists().map_err(|error| error.to_string())? {
            return Err(format!("선택한 폴더에 {name} 항목이 이미 있습니다. 다른 폴더를 선택해 주세요."));
        }
        run(&client, &["cp", "--", &remote, &guest], None, TRANSFER_TIMEOUT)?;
        return Ok(json!({"message":format!("{}에 저장했습니다.", Path::new(&selected).join(name).display())}));
    }
    run(&client, &["cp", "--", &guest, &remote], None, TRANSFER_TIMEOUT)?;
    Ok(json!({"message":format!("{path}에 복사했습니다.")}))
}

pub fn image_tag(id: String, reference: String) -> Result<Value, String> {
    let (repository, tag) = split_reference(&reference)?;
    if !docker::image_id(&id) {
        return Err("이미지 ID가 올바르지 않습니다.".into());
    }
    let client = connected()?;
    client.json("POST", &format!("/images/{}/tag?repo={}&tag={}", encode(&id), encode(&repository), encode(&tag)))?;
    let image = client.json("GET", &format!("/images/{}/json", encode(&format!("{repository}:{tag}"))))?;
    if text(&image, "Id") != id {
        return Err("추가한 태그를 확인하지 못했습니다. 이미지 목록을 새로고침해 주세요.".into());
    }
    Ok(json!({"message":format!("{repository}:{tag} 태그를 추가했습니다.")}))
}

pub fn image_push(reference: String, approved: bool) -> Result<Value, String> {
    if !approved {
        return Err("레지스트리에 올리려면 승인이 필요합니다.".into());
    }
    let (repository, tag) = split_reference(&reference)?;
    let target = format!("{repository}:{tag}");
    let client = connected()?;
    client.json("GET", &format!("/images/{}/json", encode(&target)))?;
    let _transfer = docker::begin_transfer()?;
    run(&client, &["push", &target], None, TRANSFER_TIMEOUT).map_err(|error| {
        if error.contains("denied") || error.contains("unauthorized") || error.contains("authentication") {
            format!("{} 레지스트리에 올릴 권한이 없습니다. 로그인 계정과 이미지 이름을 확인해 주세요. {error}", registry(&target))
        } else { error }
    })?;
    Ok(json!({"message":format!("{target} 이미지를 레지스트리에 올렸습니다.")}))
}

fn logged_in(client: &Client) -> Result<Vec<String>, String> {
    let output = client.transport.registry_servers()?;
    let servers: Vec<String> = serde_json::from_slice(&output)
        .map_err(|_| "레지스트리 로그인 정보를 확인하지 못했습니다.")?;
    let mut servers: Vec<_> = servers.into_iter().map(|server| {
        let host = server.trim_start_matches("https://").trim_start_matches("http://").split('/').next().unwrap_or("").to_owned();
        if matches!(host.as_str(), "index.docker.io" | "registry-1.docker.io") { "docker.io".into() } else { host }
    }).filter(|server| valid_registry(server)).collect();
    servers.sort();
    servers.dedup();
    Ok(servers)
}

pub fn registry_list() -> Result<Value, String> {
    Ok(json!(logged_in(&connected()?)?))
}

pub fn registry_login(server: String, username: String, password: String) -> Result<Value, String> {
    let server = if server.trim().is_empty() { "docker.io" } else { server.trim() };
    let username = username.trim();
    if !valid_registry(server) {
        return Err("레지스트리 주소를 확인해 주세요. 예: ghcr.io".into());
    }
    if username.is_empty() || username.len() > 256 || username.starts_with('-') || username.chars().any(char::is_control) {
        return Err("사용자 이름을 확인해 주세요.".into());
    }
    if password.is_empty() || password.len() > 16 * 1024 || password.contains(['\r', '\n', '\0']) {
        return Err("비밀번호 또는 액세스 토큰을 확인해 주세요.".into());
    }
    let client = connected()?;
    let mut arguments = vec!["login", "--username", username, "--password-stdin"];
    if server != "docker.io" { arguments.push(server); }
    run(&client, &arguments, Some(password.as_bytes()), Duration::from_secs(60))
        .map_err(|error| format!("{server}에 로그인하지 못했습니다. {}", error.replace(&password, "***")))?;
    Ok(json!({"message":format!("{server}에 로그인했습니다.")}))
}

pub fn registry_logout(server: String) -> Result<Value, String> {
    if !valid_registry(&server) {
        return Err("레지스트리 주소를 확인해 주세요. 예: ghcr.io".into());
    }
    let client = connected()?;
    let mut arguments = vec!["logout"];
    if server != "docker.io" { arguments.push(&server); }
    run(&client, &arguments, None, Duration::from_secs(30))?;
    Ok(json!({"message":format!("{server}에서 로그아웃했습니다.")}))
}

pub(crate) fn authenticated_pull(client: &Client, reference: &str) -> Option<Result<(), String>> {
    let server = registry(reference);
    if !logged_in(client).ok()?.iter().any(|value| value == server) {
        return None;
    }
    Some(run(client, &["pull", "--quiet", reference], None, TRANSFER_TIMEOUT).map(|_| ()))
}

fn valid_project(project: &str) -> bool {
    !project.is_empty()
        && project.len() <= 256
        && !project.starts_with(['-', '_'])
        && project.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_-".contains(&byte))
}

pub fn project_logs(project: String) -> Result<Value, String> {
    if !valid_project(&project) {
        return Err("Compose 프로젝트 이름을 확인하지 못했습니다.".into());
    }
    let client = connected()?;
    let content = run(&client, &["compose", "--project-name", &project, "logs", "--no-color", "--timestamps", "--tail", "200"], None, Duration::from_secs(30))?;
    Ok(json!({"content":content}))
}

pub(crate) fn project_targets(client: &Client, project: &str, volumes: bool) -> Result<Vec<Value>, String> {
    if project.is_empty() || project.len() > 256 || project.chars().any(char::is_control) {
        return Err("Compose 프로젝트 이름을 확인하지 못했습니다.".into());
    }
    let owned = |value: &Value| text(&value["Labels"], "com.docker.compose.project") == project;
    let mut targets = Vec::new();
    let mut mounted = Vec::new();
    for container in client.containers()?.iter().filter(|value| owned(value)) {
        let id = text(container, "Id");
        let name = container["Names"].as_array().and_then(|names| names.first()).and_then(Value::as_str).unwrap_or(id).trim_start_matches('/');
        targets.push(json!({"kind":"container","id":id,"name":name}));
        for mount in container["Mounts"].as_array().into_iter().flatten().filter(|mount| mount["Type"] == "volume") {
            mounted.push(text(mount, "Name").to_owned());
        }
    }
    for network in client.json("GET", "/networks")?.as_array().into_iter().flatten().filter(|value| owned(value)) {
        targets.push(json!({"kind":"network","id":network["Id"],"name":network["Name"]}));
    }
    if volumes {
        for volume in client.json("GET", "/volumes")?["Volumes"].as_array().into_iter().flatten() {
            let name = text(volume, "Name");
            let anonymous = volume["Labels"].get("com.docker.volume.anonymous").is_some() && mounted.iter().any(|value| value == name);
            if owned(volume) || anonymous {
                targets.push(json!({"kind":"volume","id":name,"name":name,"created":volume["CreatedAt"]}));
            }
        }
    }
    if targets.len() > 256 || targets.iter().any(|target| match text(target, "kind") {
        "volume" => crate::volumes::name(text(target, "id")).is_err(),
        _ => !object_id(text(target, "id")),
    }) {
        return Err("프로젝트의 정리 대상을 확인하지 못했습니다.".into());
    }
    Ok(targets)
}

pub(crate) fn project_remove(client: &Client, target: &Value) -> Result<(), String> {
    let id = text(target, "id");
    match text(target, "kind") {
        "container" => {
            let state = container(client, id)?;
            if ["running", "paused", "restarting"].contains(&text(&state["State"], "Status")) {
                client.bytes("POST", &format!("/containers/{id}/stop?t=10"), Duration::from_secs(120), docker::BODY_LIMIT)?;
            }
            client.json("DELETE", &format!("/containers/{id}?force=0&v=0"))?;
        }
        "network" => { client.json("DELETE", &format!("/networks/{id}"))?; }
        "volume" => { client.json("DELETE", &format!("/volumes/{id}?force=false"))?; }
        _ => return Err("지원하지 않는 정리 대상입니다.".into()),
    }
    Ok(())
}
