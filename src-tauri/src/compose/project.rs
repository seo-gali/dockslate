use super::*;

pub(super) fn verify_project_engine(prepared: &Prepared, client: &crate::docker::Client) -> Result<(), String> {
    if client.identity != prepared.engine_id {
        return Err("The selected Docker engine changed. Select the file again.".into());
    }
    verify(client)
}

pub(super) fn verify_build_tags(
    prepared: &Prepared,
    client: &crate::docker::Client,
    project: &str,
) -> Result<(), String> {
    verify_project_engine(prepared, client)?;
    let services = prepared.config["services"]
        .as_object()
        .ok_or("서비스 구성을 확인할 수 없습니다.")?;
    for (name, service) in services.iter().filter(|(_, value)| !value["build"].is_null()) {
        let reference = text(service, "image");
        let Some(image) = inspect_image(client, reference)? else {
            continue;
        };
        let labels = &image["Config"]["Labels"];
        let source = text(labels, SOURCE_LABEL);
        if text(labels, "com.docker.compose.project") != project
            || !(source == prepared.source_id
                || (source.is_empty() && text(labels, "com.docker.compose.service") == name))
        {
            return Err(format!("이미지 태그 {reference}을(를) 다른 빌드가 사용 중입니다. Compose에서 이 서비스의 이미지 이름을 바꾼 뒤 다시 확인하세요."));
        }
    }
    Ok(())
}

pub(super) fn legacy_import(labels: &Value) -> bool {
    let token = text(labels, "io.dockslate.import");
    matches!(token.len(), 32 | 64) && token.bytes().all(|digit| digit.is_ascii_hexdigit())
}

pub(super) fn existing_project(
    prepared: &Prepared,
    client: &crate::docker::Client,
    project: &str,
    guest_file: &str,
    root: &str,
) -> Result<ExistingProject, String> {
    verify_project_engine(prepared, client)?;
    let (containers, networks, volumes) = std::thread::scope(|scope| {
        let containers = scope.spawn(|| client.containers());
        let networks = scope.spawn(|| client.json("GET", "/networks"));
        let volumes = client.json("GET", "/volumes");
        (
            containers
                .join()
                .unwrap_or_else(|_| Err("Compose container check worker failed.".into())),
            networks
                .join()
                .unwrap_or_else(|_| Err("Compose network check worker failed.".into())),
            volumes,
        )
    });
    let mut existing = ExistingProject::default();
    let services = prepared.config["services"]
        .as_object()
        .ok_or("서비스 구성을 확인할 수 없습니다.")?;
    let prefix = format!("{project}-");
    for container in containers? {
        let labels = &container["Labels"];
        let source = text(labels, SOURCE_LABEL);
        let same_project = text(labels, "com.docker.compose.project") == project;
        let same_source = source == prepared.source_id
            || (source.is_empty()
                && text(labels, "com.docker.compose.project.working_dir") == root
                && (legacy_import(labels)
                    || text(labels, "com.docker.compose.project.config_files") == guest_file));
        if same_project && same_source {
            if services.contains_key(text(labels, "com.docker.compose.service"))
                && text(labels, "com.docker.compose.oneoff") != "True"
            {
                existing.containers.insert(text(&container, "Id").into());
            }
        } else if same_project
            || container["Names"].as_array().is_some_and(|names| {
                names.iter().filter_map(Value::as_str).any(|name| {
                    let name = name.trim_start_matches('/');
                    name.starts_with(&prefix)
                        || services.values().any(|service| text(service, "container_name") == name)
                })
            })
        {
            return Err("같은 이름을 쓰는 다른 Compose 프로젝트 또는 컨테이너가 있습니다. 프로젝트나 컨테이너 이름을 확인하세요.".into());
        }
    }
    let networks = networks?;
    let volumes = volumes?;
    let networks = networks.as_array().ok_or("네트워크 목록을 확인할 수 없습니다.")?;
    for resource in prepared.summary["resources"].as_array().into_iter().flatten() {
        let (kind, key, name) = (text(resource, "kind"), text(resource, "key"), text(resource, "name"));
        let (listed, driver, label, title) = if kind == "volumes" {
            (volumes["Volumes"].as_array().map_or(&[][..], Vec::as_slice), "local", "com.docker.compose.volume", "볼륨")
        } else {
            (networks.as_slice(), "bridge", "com.docker.compose.network", "네트워크")
        };
        let mut matches = listed.iter().filter(|resource| text(resource, "Name") == name);
        let Some(current) = matches.next() else { continue };
        let labels = &current["Labels"];
        let source = text(labels, SOURCE_LABEL);
        if matches.next().is_some()
            || text(current, "Driver") != driver
            || text(labels, "com.docker.compose.project") != project
            || text(labels, label) != key
            || !(source == prepared.source_id
                || (source.is_empty()
                    && (legacy_import(labels) || !existing.containers.is_empty())))
        {
            return Err(format!("{title} {name}을(를) 다른 프로젝트가 사용 중이거나 소유권을 확인할 수 없습니다. Compose의 리소스 이름을 확인하세요."));
        }
        existing.resources.insert(
            (kind.into(), key.into()),
            json!([current["Id"], current["Name"], current["CreatedAt"], current["Labels"], current["Driver"], current["Mountpoint"], current["Options"]]),
        );
    }
    Ok(existing)
}
pub fn preview(id: String, approved: bool, values: BTreeMap<String, String>, profiles: Vec<String>) -> Result<Value, String> {
    if !approved {
        return Err("프로젝트 구성과 참조 파일 읽기를 먼저 승인하세요.".into());
    }
    if is_busy() {
        return Err("가져오기 작업이 진행 중입니다.".into());
    }
    let mut guard = store()
        .lock()
        .map_err(|_| "가져오기 상태에 접근할 수 없습니다.")?;
    let selection = selected(&mut guard, &id)?;
    selection.prepared = None;
    selection.run = None;
    selection.built = false;
    let values = inline_environment(&values, &selection.requested_values)?;
    if !profiles.is_empty() {
        let available = profile_names(&yaml_document(&selection.source)?);
        if profiles.len() > available.len() || profiles.iter().any(|name| !available.contains(name)) {
            return Err("선택한 Compose 프로필을 확인하세요.".into());
        }
    }
    let (has_project_name, pins) = source_safe(&selection.source, &selection.root)?;
    selection.reference_pins = pins;
    let client = crate::docker::connected()?;
    let root = client.transport.build_path(&display(&selection.root)?)?;
    let env_file = selection
        .env_file
        .as_ref()
        .map(|path| client.transport.build_path(&display(path)?))
        .transpose()?;
    let bytes = match command(
        &client,
        &root,
        if has_project_name {
            ""
        } else {
            &selection.project
        },
        &selection.source,
        "config",
        env_file.as_deref(),
        &values,
        &profiles,
    )? {
        ComposeOutput::Completed(bytes) => bytes,
        ComposeOutput::MissingVariable(name) => {
            selection.requested_values.insert(name.clone());
            return Ok(json!({"missingVariable": name}));
        }
    };
    let mut config: Value =
        serde_json::from_slice(&bytes).map_err(|_| "Compose 정규화 JSON을 읽을 수 없습니다.")?;
    replace_compose_dollars(&mut config, "$$", "$");
    let project = config["name"]
        .as_str()
        .filter(|name| valid_name(name))
        .ok_or("Compose 프로젝트 이름을 확인할 수 없습니다.")?;
    selection.project = project.into();
    let engine_path = fs::canonicalize(&client.transport.owner)
        .map_err(|_| "전용 엔진 디스크 위치를 확인할 수 없습니다.")?;
    let prepared = normalize(selection, &client.identity, config, |path| {
        if path.starts_with(&engine_path) || engine_path.starts_with(path) {
            return Err("전용 엔진 디스크와 겹치는 폴더는 연결하거나 빌드할 수 없습니다.".into());
        }
        client.transport.build_path(&display(path)?)
    })?;
    let result = prepared.summary.clone();
    selection.prepared = Some(prepared);
    selection.run = None;
    selection.built = false;
    Ok(result)
}
pub(super) fn replace_compose_dollars(value: &mut Value, from: &str, to: &str) {
    match value {
        Value::String(value) => *value = value.replace(from, to),
        Value::Array(values) => values.iter_mut().for_each(|value| replace_compose_dollars(value, from, to)),
        Value::Object(values) => values.values_mut().for_each(|value| replace_compose_dollars(value, from, to)),
        _ => {}
    }
}
