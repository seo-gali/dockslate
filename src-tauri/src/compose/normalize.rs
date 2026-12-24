use super::*;

pub(super) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 63
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}
pub(super) fn keys(value: &Value, allowed: &[&str], location: &str) -> Result<(), String> {
    let object = value
        .as_object()
        .ok_or_else(|| format!("{location} 형식을 확인하세요."))?;
    if let Some(key) = object
        .keys()
        .find(|key| !key.starts_with("x-") && !allowed.contains(&key.as_str()))
    {
        return Err(format!(
            "{location}의 {key} 옵션은 가져오기에서 지원하지 않습니다."
        ));
    }
    Ok(())
}
pub(super) fn source_id(path: &Path) -> Result<String, String> {
    crate::builds::content_sha256(display(path)?.as_bytes())
}

pub(super) fn labels(value: &mut Value, source: &str) -> Result<(), String> {
    if value.is_null() {
        *value = json!({});
    }
    let labels = value
        .as_object_mut()
        .ok_or("라벨 형식이 올바르지 않습니다.")?;
    if labels
        .keys()
        .any(|key| key.starts_with("com.docker.compose.") || key.starts_with("io.dockslate."))
    {
        return Err("Compose 또는 DockSlate 소유권 라벨은 직접 지정할 수 없습니다.".into());
    }
    labels.insert(SOURCE_LABEL.into(), json!(source));
    Ok(())
}
pub(super) fn relative(root: &Path, path: &str) -> Result<PathBuf, String> {
    if path.is_empty()
        || path.len() > 2048
        || path.contains([':', '\\'])
        || path.chars().any(char::is_control)
        || path.starts_with('/')
        || Path::new(path).components().any(|part| {
            matches!(
                part,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(format!("{path} 경로를 읽을 수 없습니다. 선택한 Compose 폴더 안의 상대 경로로 지정해 주세요."));
    }
    let path = root.join(path);
    plain(&path)?;
    let path = fs::canonicalize(path).map_err(|_| "Compose가 참조하는 경로를 찾을 수 없습니다.")?;
    if !path.starts_with(root) {
        return Err("선택한 Compose 폴더 밖을 가리키는 경로입니다.".into());
    }
    Ok(path)
}
#[derive(Default)]
pub(super) struct ApprovedFolders {
    paths: BTreeMap<PathBuf, PathBuf>,
    pins: Vec<File>,
}

impl ApprovedFolders {
    fn resolve(&mut self, root: &Path, mount: &Value, service: &str) -> Result<PathBuf, String> {
        let source = text(mount, "source");
        if !source.contains([':', '\\']) && !source.starts_with('/')
            && !source.split('/').any(|part| part == "..")
        {
            return relative(root, source);
        }
        if mount["read_only"] != true {
            return Err("프로젝트 밖 폴더는 읽기 전용으로만 연결할 수 있습니다. read_only: true 또는 :ro를 지정하세요.".into());
        }
        self.external(root, source, format!("{service} 서비스에 읽기 전용으로 연결할 외부 폴더를 선택하세요."))
    }

    fn build_path(&mut self, base: &Path, path: &str, directory: bool, service: &str) -> Result<PathBuf, String> {
        if path.is_empty() || path.len() > 2048 || path.chars().any(char::is_control) {
            return Err("빌드 경로를 확인해 주세요.".into());
        }
        if !path.contains([':', '\\']) && !path.starts_with('/') && !path.split('/').any(|part| part == "..") {
            return relative(base, path);
        }
        let expected = windows_target(base, path)?;
        let folder = if directory { expected.as_path() } else { expected.parent().ok_or("Dockerfile 경로를 확인해 주세요.")? };
        let base = PathBuf::from(display(base)?);
        let inside = folder.starts_with(&base) || self.paths.keys().any(|approved| folder.starts_with(approved));
        if !inside {
            let shown = folder.display();
            self.external(&base, &folder.to_string_lossy(), format!("{service} 서비스를 빌드할 때 읽을 폴더를 선택하세요: {shown}"))?;
        }
        plain(&expected)?;
        fs::canonicalize(&expected).map_err(|_| format!("빌드 경로를 찾을 수 없습니다: {}", expected.display()))
    }

    fn external(&mut self, root: &Path, source: &str, prompt: String) -> Result<PathBuf, String> {
        let expected = windows_target(root, source)?;
        if expected.parent().is_none() {
            return Err("드라이브 전체를 연결할 수 없습니다.".into());
        }
        if let Some(approved) = self.paths.get(&expected) {
            return Ok(approved.clone());
        }
        #[cfg(windows)]
        let selected = crate::image_build::picker::pick(prompt, expected.to_str())?;
        #[cfg(not(windows))]
        let selected: Option<String> = { let _ = prompt; None };
        let selected = selected.ok_or("외부 폴더 연결을 취소했습니다.")?;
        local_drive(&selected)?;
        let folder = Path::new(&selected);
        let selected_path = std::path::absolute(folder).map_err(|_| "외부 폴더 경로를 확인하세요.")?;
        if !selected_path.as_os_str().eq_ignore_ascii_case(expected.as_os_str()) {
            return Err(format!("Compose에 적힌 폴더와 다른 폴더입니다. {} 폴더를 선택해 주세요.", expected.display()));
        }
        plain(folder)?;
        for ancestor in folder.ancestors() {
            self.pins.push(pin(ancestor, true)?);
        }
        plain(folder)?;
        let canonical = fs::canonicalize(folder).map_err(|_| "외부 폴더를 확인할 수 없습니다.")?;
        if !canonical.is_dir() || canonical.parent().is_none() {
            return Err("로컬 드라이브의 하위 폴더를 선택하세요.".into());
        }
        self.paths.insert(expected, canonical.clone());
        Ok(canonical)
    }
}

pub(super) fn windows_target(base: &Path, source: &str) -> Result<PathBuf, String> {
    let path = if let Some(rest) = source.strip_prefix("/mnt/") {
        let (drive, tail) = rest.split_once('/').ok_or("Windows 드라이브의 폴더를 지정하세요.")?;
        if drive.len() != 1 || !drive.as_bytes()[0].is_ascii_alphabetic() {
            return Err("Windows 드라이브의 폴더를 지정하세요.".into());
        }
        format!("{drive}:/{tail}")
    } else if source.starts_with('/') {
        return Err(format!("{source} 경로는 Windows에서 찾을 수 없습니다. D:\\폴더 또는 /mnt/d/폴더 형식으로 지정해 주세요."));
    } else if Path::new(source).is_relative() && !source.contains(':') {
        format!("{}/{source}", display(base)?)
    } else {
        source.to_owned()
    };
    local_drive(&path)?;
    std::path::absolute(path).map_err(|_| "외부 폴더 경로를 확인하세요.".into())
}

pub(super) fn remote_context(context: &str) -> Result<bool, String> {
    let lower = context.to_ascii_lowercase();
    if lower.starts_with("git@") || lower.starts_with("ssh://") {
        return Err("SSH 원격 빌드는 키를 전달하지 않아 지원하지 않습니다. https:// 주소를 사용해 주세요.".into());
    }
    if lower.starts_with("github.com/") {
        return Ok(true);
    }
    let Some((scheme, rest)) = lower.split_once("://") else {
        return Ok(false);
    };
    if !["https", "http", "git"].contains(&scheme) {
        return Err("원격 빌드 주소는 https://, http://, git://를 지원합니다.".into());
    }
    let host = rest.split(['/', '#', '?']).next().unwrap_or("");
    if host.is_empty() || host.contains('@') || context.len() > 2048 || context.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("원격 빌드 주소를 확인해 주세요. 사용자 이름이나 토큰이 든 주소는 사용할 수 없습니다.".into());
    }
    Ok(true)
}

pub(super) fn service_summary(name: &str, service: &Value, build: Value) -> Value {
    json!({"name":name,"image":service["image"],"build":build,"networkMode":service["network_mode"],"ports":service["ports"],"volumes":service["volumes"],"networks":service["networks"].as_object().map(|value| value.keys().collect::<Vec<_>>()).unwrap_or_default(),"environmentKeys":service["environment"].as_object().map(|value| value.keys().collect::<Vec<_>>()).unwrap_or_default()})
}
pub(super) fn normalize(
    selection: &Selection,
    engine_id: &str,
    mut config: Value,
    guest_path: impl Fn(&Path) -> Result<String, String>,
) -> Result<Prepared, String> {
    keys(
        &config,
        &["name", "version", "services", "networks", "volumes"],
        "Compose",
    )?;
    config["name"] = json!(selection.project);
    let source_id = source_id(&selection.file)?;
    let mut contexts = Vec::<PathBuf>::new();
    let mut folders = ApprovedFolders::default();
    let mut summaries = Vec::new();
    let mut has_build = false;
    let mut remote = false;
    let services = config["services"]
        .as_object_mut()
        .ok_or("Compose 서비스가 없습니다.")?;
    if services.is_empty() || services.len() > 16 {
        return Err("1~16개 서비스가 있는 Compose 파일만 가져올 수 있습니다.".into());
    }
    for (name, service) in services {
        if !valid_name(name) || *name != name.to_ascii_lowercase() {
            return Err(
                "Compose 서비스 이름은 영문 소문자·숫자·_.-로 지정하세요 (최대 63자).".into(),
            );
        }
        keys(
            service,
            &[
                "image",
                "build",
                "command",
                "entrypoint",
                "environment",
                "ports",
                "volumes",
                "networks",
                "network_mode",
                "profiles",
                "depends_on",
                "restart",
                "healthcheck",
                "working_dir",
                "user",
                "hostname",
                "domainname",
                "init",
                "tty",
                "stdin_open",
                "stop_grace_period",
                "stop_signal",
                "expose",
                "labels",
                "logging",
                "read_only",
                "cpus",
                "mem_limit",
                "mem_reservation",
                "pids_limit",
                "platform",
                "container_name",
                "pull_policy",
                "annotations",
                "attach",
                "extra_hosts",
                "dns",
                "dns_search",
                "dns_opt",
                "tmpfs",
                "shm_size",
                "ulimits",
            ],
            "서비스",
        )?;
        if let Some(mode) = service.get("network_mode") {
            if mode != "host" {
                return Err("network_mode는 host만 지원합니다.".into());
            }
            if service.get("ports").and_then(Value::as_array).is_some_and(|ports| !ports.is_empty()) {
                return Err("network_mode: host와 ports를 함께 사용할 수 없습니다.".into());
            }
        }
        if let Some(fields) = service.as_object_mut() {
            fields.remove("profiles");
        }
        let mut build_summary = Value::Null;
        if !service["build"].is_null() {
            has_build = true;
            let build = &mut service["build"];
            keys(
                build,
                &[
                    "context",
                    "dockerfile",
                    "args",
                    "target",
                    "no_cache",
                    "pull",
                ],
                "빌드",
            )?;
            let source = build["context"].as_str().unwrap_or(".").to_owned();
            let recipe = build["dockerfile"].as_str().unwrap_or("Dockerfile").to_owned();
            if remote_context(&source)? {
                if recipe.starts_with('/') || recipe.contains([':', '\\']) || recipe.split('/').any(|part| part == "..") {
                    return Err("원격 빌드의 Dockerfile은 저장소 안의 상대 경로로 지정해 주세요.".into());
                }
                build["dockerfile"] = json!(recipe);
                build_summary = json!({"contextPath":source,"dockerfile":recipe});
                remote = true;
            } else {
                let context = folders.build_path(&selection.root, &source, true, name)?;
                if !context.is_dir() {
                    return Err("빌드 context는 폴더여야 합니다.".into());
                }
                let dockerfile = folders.build_path(&context, &recipe, false, name)?;
                if !dockerfile.is_file()
                    || fs::metadata(&dockerfile)
                        .map_err(|_| "Dockerfile 정보를 확인할 수 없습니다.")?
                        .len()
                        > FILE_LIMIT
                {
                    return Err("빌드 Dockerfile은 1 MiB 이하의 일반 파일이어야 합니다.".into());
                }
                build["context"] = json!(guest_path(&context)?);
                build["dockerfile"] = json!(guest_path(&dockerfile)?);
                build_summary =
                    json!({"contextPath":display(&context)?,"dockerfile":display(&dockerfile)?});
                for path in [context, dockerfile] {
                    if !contexts.contains(&path) {
                        contexts.push(path);
                    }
                }
            }
            if service["image"].is_null() {
                service["image"] = json!(format!("{}-{}:latest", selection.project, name));
            }
        }
        let image = service["image"].as_str().unwrap_or("");
        if image.is_empty()
            || image.len() > 256
            || image.starts_with('-')
            || image
                .chars()
                .any(|value| value.is_control() || value.is_whitespace())
        {
            return Err("각 서비스에 로컬 이미지 또는 빌드 구성이 필요합니다.".into());
        }
        if let Some(mounts) = service.get_mut("volumes").and_then(Value::as_array_mut) {
            for mount in mounts {
                keys(
                    mount,
                    &[
                        "type",
                        "source",
                        "target",
                        "read_only",
                        "volume",
                        "bind",
                        "tmpfs",
                        "consistency",
                    ],
                    "볼륨 연결",
                )?;
                match text(mount, "type") {
                    "volume" if mount["source"].is_null() || valid_name(text(mount, "source")) => {},
                    "tmpfs" => {},
                    "bind" if text(mount, "source") == "/var/run/docker.sock" && text(mount, "target") == "/var/run/docker.sock" => {},
                    "bind" => {
                        let source = folders.resolve(&selection.root, mount, name)?;
                        mount["source"] = json!(guest_path(&source)?);
                        mount["bind"]["create_host_path"] = json!(false);
                    },
                    _ => return Err("볼륨 연결 종류와 경로를 확인하세요.".into()),
                }
            }
        }
        if let Some(ports) = service["ports"].as_array() {
            if ports.len() > 32 {
                return Err("서비스마다 포트 연결은 최대 32개까지 허용합니다.".into());
            }
            for port in ports {
                keys(
                    port,
                    &[
                        "target",
                        "published",
                        "host_ip",
                        "protocol",
                        "mode",
                        "name",
                        "app_protocol",
                    ],
                    "포트",
                )?;
                if !matches!(port["mode"].as_str(), None | Some("ingress")) {
                    return Err("호스트 모드 포트는 지원하지 않습니다.".into());
                }
            }
        }
        if let Some(networks) = service["networks"].as_object() {
            for options in networks.values() {
                if !options.is_null() {
                    keys(
                        options,
                        &[
                            "aliases",
                            "ipv4_address",
                            "ipv6_address",
                            "link_local_ips",
                            "priority",
                            "gw_priority",
                            "mac_address",
                            "interface_name",
                            "driver_opts",
                        ],
                        "서비스 네트워크",
                    )?;
                }
            }
        }
        if !service["logging"].is_null() {
            keys(&service["logging"], &["driver", "options"], "로그")?;
            if !matches!(
                service["logging"]["driver"].as_str(),
                None | Some("local" | "json-file")
            ) {
                return Err("외부로 로그를 전송하는 드라이버는 지원하지 않습니다.".into());
            }
            if !service["logging"]["options"].is_null() {
                keys(
                    &service["logging"]["options"],
                    &["max-size", "max-file"],
                    "로그 옵션",
                )?;
            }
        }
        labels(&mut service["labels"], &source_id)?;
        summaries.push(service_summary(name, service, build_summary));
    }
    let mut resources = Vec::new();
    for category in ["volumes", "networks"] {
        if let Some(values) = config.get_mut(category).and_then(Value::as_object_mut) {
            for (name, value) in values {
                if !valid_name(name) {
                    return Err("볼륨과 네트워크 이름을 확인하세요 (최대 63자).".into());
                }
                if value.is_null() {
                    *value = json!({});
                }
                keys(
                    value,
                    if category == "volumes" {
                        &["name", "labels", "driver", "external"]
                    } else {
                        &[
                            "name",
                            "labels",
                            "driver",
                            "external",
                            "internal",
                            "attachable",
                            "enable_ipv6",
                            "enable_ipv4",
                            "ipam",
                        ]
                    },
                    "프로젝트 리소스",
                )?;
                if !matches!(value["external"], Value::Null | Value::Bool(false))
                    || (!value["driver"].is_null()
                        && text(value, "driver")
                            != if category == "volumes" {
                                "local"
                            } else {
                                "bridge"
                            })
                {
                    return Err(
                        "외부 리소스와 사용자 지정 볼륨·네트워크 드라이버는 지원하지 않습니다."
                            .into(),
                    );
                }
                let owned = value["name"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("{}_{}", selection.project, name));
                if !valid_name(&owned) {
                    return Err("볼륨 또는 네트워크의 실제 이름을 확인하세요.".into());
                }
                value["name"] = json!(owned);
                labels(&mut value["labels"], &source_id)?;
                resources.push(json!({"kind":category,"key":name,"name":owned}));
            }
        }
    }
    let (fingerprint, _) = context_snapshot(&contexts)?;
    let mut warnings = Vec::new();
    if summaries.iter().any(|service| service["networkMode"] == "host") {
        warnings.push("호스트 모드는 전용 WSL 엔진의 네트워크를 공유합니다. Windows LAN 포트 자동 전달은 적용되지 않습니다.");
    }
    if !folders.paths.is_empty() {
        warnings.push("서비스나 빌드가 선택한 외부 폴더의 파일을 읽을 수 있습니다. 연결 경로를 확인하세요.");
    }
    if remote {
        warnings.push("원격 저장소의 내용을 내려받아 그 안의 명령을 실행합니다. 미리보기 이후 원격 내용이 바뀔 수 있으니 신뢰하는 주소인지 확인하세요.");
    }
    if has_build {
        warnings.push("빌드 시 Dockerfile과 .dockerignore에 따라 파일을 읽고 이미지를 만듭니다. 비밀 파일이 빌드에 포함되지 않도록 확인하세요.");
    }
    if summaries.iter().any(|service| {
        service["volumes"].as_array().is_some_and(|mounts| {
            mounts
                .iter()
                .any(|mount| text(mount, "source") == "/var/run/docker.sock")
        })
    }) {
        warnings.push("Docker 소켓 연결은 컨테이너에 전용 엔진 제어 권한을 줍니다. 읽기 전용 연결도 Docker API 호출을 막지 않습니다.");
    }
    let summary = json!({"token":selection.token,"path":display(&selection.file)?,"contextPath":display(&selection.root)?,"project":selection.project,"engineId":engine_id,"services":summaries,"resources":resources,"hasBuild":has_build,"contextFingerprint":fingerprint,"warnings":warnings});
    Ok(Prepared {
        _folder_pins: std::sync::Arc::new(folders.pins),
        engine_id: engine_id.into(),
        source_id,
        config,
        summary,
        contexts,
        fingerprint,
        has_build,
    })
}
pub(super) fn context_snapshot(contexts: &[PathBuf]) -> Result<(String, Vec<File>), String> {
    let started = Instant::now();
    let mut paths = Vec::new();
    let mut pins = Vec::new();
    let mut total = 0u64;
    let mut seen = HashSet::<PathBuf>::new();
    let mut queue = contexts.to_vec();
    while let Some(path) = queue.pop() {
        if !seen.insert(path.clone()) {
            continue;
        }
        if seen.len() > CONTEXT_FILES || started.elapsed() > Duration::from_secs(20) {
            return Err("빌드 폴더 조회 한도를 초과했습니다 (20,000개 항목, 20초). 더 작은 프로젝트 폴더를 선택하세요.".into());
        }
        plain(&path)?;
        let metadata = fs::metadata(&path).map_err(|_| "빌드 폴더 항목을 확인할 수 없습니다.")?;
        if !metadata.is_dir() && !metadata.is_file() {
            return Err("빌드 폴더의 특수 파일은 지원하지 않습니다.".into());
        }
        if metadata.is_file() {
            total = total
                .checked_add(metadata.len())
                .ok_or("빌드 폴더 크기를 확인할 수 없습니다.")?;
            if total > CONTEXT_BYTES {
                return Err("가져오기 빌드 폴더는 총 2 GiB까지 지원합니다.".into());
            }
        }
        pins.push(pin(&path, metadata.is_dir())?);
        let modified = metadata
            .modified()
            .map_err(|_| "빌드 파일 변경 시각을 확인할 수 없습니다.")?
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "빌드 파일 시각을 확인할 수 없습니다.")?
            .as_nanos()
            .to_string();
        paths.push(json!([
            display(&path)?,
            metadata.is_dir(),
            metadata.len(),
            modified
        ]));
        if metadata.is_dir() {
            for entry in fs::read_dir(&path).map_err(|_| "빌드 폴더를 읽을 수 없습니다.")?
            {
                queue.push(
                    entry
                        .map_err(|_| "빌드 폴더 항목을 읽을 수 없습니다.")?
                        .path(),
                );
            }
        }
    }
    paths.sort_by_cached_key(Value::to_string);
    Ok((
        crate::builds::content_sha256(
            &serde_json::to_vec(&paths).map_err(|_| "빌드 폴더 상태를 구성할 수 없습니다.")?,
        )?,
        pins,
    ))
}
