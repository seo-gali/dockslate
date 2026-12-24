use super::*;

pub(super) fn finish(id: &str, result: Result<Vec<Value>, String>) {
    if let Ok(mut guard) = jobs().lock() {
        if let Some(job) = guard.as_mut().filter(|job| job["id"] == id) {
            let completed = result.is_ok();
            job["state"] = json!(if result.is_ok() {
                "completed"
            } else {
                "failed"
            });
            match result {
                Ok(services) => job["services"] = Value::Array(services),
                Err(error) => job["error"] = json!(error),
            }
            job["finishedAt"] = json!(now_ms());
            job["logs"] = json!(match (job["operation"].as_str(), completed) {
                (_, false) => "",
                (Some("build"), true) =>
                    "이미지 빌드가 끝났습니다. 실행 미리보기에서 프로젝트를 시작할 수 있습니다.",
                (Some("pull"), true) =>
                    "이미지를 받았습니다. 실행 미리보기에서 프로젝트를 시작할 수 있습니다.",
                _ => "Compose 작업이 끝났습니다. 컨테이너 목록에서 서비스 상태를 확인하세요.",
            });
        }
    }
    ACTIVE.store(false, Ordering::Release);
}
pub(super) fn launch(
    id: String,
    operation: &'static str,
    project: String,
    task: impl FnOnce() -> Result<Vec<Value>, String> + Send + 'static,
) -> Result<Value, String> {
    let logs = match operation {
        "build" => "전용 WSL의 default 빌더에서 Compose 서비스를 빌드합니다. 최대 15분 동안 실행합니다.",
        "pull" => "전용 엔진에 없는 이미지를 레지스트리에서 받는 중입니다. 최대 15분 동안 실행합니다.",
        _ => "승인된 Compose 서비스와 새 볼륨·네트워크를 생성하고 시작합니다. 최대 2분 동안 실행합니다.",
    };
    let initial = json!({"id":id,"operation":operation,"project":project,"state":"running","logs":logs,"error":null,"startedAt":now_ms()});
    *jobs()
        .lock()
        .map_err(|_| "가져오기 작업을 기록할 수 없습니다.")? = Some(initial.clone());
    let job_id = id.clone();
    if thread::Builder::new()
        .name("dockslate-compose-import".into())
        .spawn(move || {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(task))
                .unwrap_or_else(|_| Err("Compose 작업이 예기치 않게 종료되었습니다. 부분 결과를 전체 새로고침으로 확인하세요.".into()));
            finish(&job_id, outcome);
        })
        .is_err()
    {
        finish(&id, Err("Compose 작업 스레드를 시작할 수 없습니다.".into()));
        return job_status(id);
    }
    Ok(initial)
}
pub fn build_start(id: String) -> Result<Value, String> {
    if ACTIVE.swap(true, Ordering::AcqRel) {
        return Err("Compose 작업이 이미 진행 중입니다.".into());
    }
    let outcome = (|| {
        if crate::image_build::is_building()
            || crate::builds::is_busy()
            || crate::volumes::is_busy()
        {
            return Err("다른 빌드 또는 파일 작업을 마친 뒤 가져오세요.".into());
        }
        let mut guard = store()
            .lock()
            .map_err(|_| "가져오기 상태에 접근할 수 없습니다.")?;
        let selection = selected(&mut guard, &id)?;
        let prepared = selection
            .prepared
            .as_ref()
            .ok_or("Compose 미리보기를 먼저 확인하세요.")?
            .clone();
        if !prepared.has_build {
            return Err("빌드할 서비스가 없습니다. 실행 미리보기를 여세요.".into());
        }
        let client = crate::docker::connected()?;
        verify_build_tags(&prepared, &client, &selection.project)?;
        let (fingerprint, pins) = context_snapshot(&prepared.contexts)?;
        if fingerprint != prepared.fingerprint {
            return Err("빌드 폴더가 미리보기 이후 변경되었습니다. 파일을 다시 선택하세요.".into());
        }
        let root = client.transport.build_path(&display(&selection.root)?)?;
        let project = selection.project.clone();
        let mut config = prepared.config.clone();
        replace_compose_dollars(&mut config, "$", "$$");
        let config = serde_json::to_vec(&config).map_err(|_| "빌드 구성을 준비할 수 없습니다.")?;
        selection.run = None;
        selection.built = false;
        let job_id = token()?;
        drop(guard);
        launch(job_id, "build", project.clone(), move || {
            let _pins = pins;
            let ComposeOutput::Completed(plan) =
                command(&client, &root, &project, &config, "plan", None, &[], &[])?
            else {
                return Err("Compose 빌드 계획을 가져오지 못했습니다.".into());
            };
            let mut definition: Value = serde_json::from_slice(&plan)
                .map_err(|_| "Compose가 올바른 JSON 빌드 계획을 반환하지 않았습니다.")?;
            if !definition["group"]["default"]["targets"]
                .as_array()
                .is_some_and(|targets| !targets.is_empty())
            {
                return Err("Compose 빌드 계획에 빌드할 서비스가 없습니다.".into());
            }
            for target in definition["target"].as_object_mut().ok_or("Compose 빌드 대상이 없습니다.")?.values_mut() {
                target["labels"][SOURCE_LABEL] = json!(prepared.source_id);
                target["labels"]["com.docker.compose.project"] = json!(project);
            }
            let definition = serde_json::to_vec(&definition).map_err(|_| "빌드 계획을 준비할 수 없습니다.")?;
            verify_build_tags(&prepared, &client, &project)?;
            let mut readable = Vec::new();
            for path in &prepared.contexts {
                readable.push(client.transport.build_path(&display(path)?)?);
            }
            command(&client, &root, &project, &definition, "build", None, &[], &readable)?;
            let (fingerprint, _) = context_snapshot(&prepared.contexts)?;
            if fingerprint != prepared.fingerprint {
                return Err("빌드 중 소스 폴더가 변경되었습니다. 실행을 차단했습니다. 파일을 다시 선택하세요.".into());
            }
            let mut guard = store()
                .lock()
                .map_err(|_| "빌드 완료 상태를 기록할 수 없습니다.")?;
            selected(&mut guard, &id)?.built = true;
            Ok(Vec::new())
        })
    })();
    if outcome.is_err() {
        ACTIVE.store(false, Ordering::Release);
    }
    outcome
}
pub(super) fn inspect_image(client: &crate::docker::Client, reference: &str) -> Result<Option<Value>, String> {
    match client.json("GET", &format!("/images/{}/json", encode(reference))) {
        Ok(image) => Ok(Some(image)),
        Err(error) if error.starts_with("Docker HTTP 404:") => Ok(None),
        Err(error) => Err(format!(
                "서비스 이미지를 조회하지 못했습니다 ({reference}). {error}"
            )),
    }
}
pub(super) fn image_id(client: &crate::docker::Client, reference: &str) -> Result<Option<String>, String> {
    let Some(image) = inspect_image(client, reference)? else {
        return Ok(None);
    };
    let id = text(&image, "Id");
    if id.len() != 71
        || !id.starts_with("sha256:")
        || !id[7..].bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err("서비스 이미지 ID를 검증할 수 없습니다.".into());
    }
    Ok(Some(id.into()))
}
pub(super) fn image_availability(
    services: &Map<String, Value>,
    mut inspect: impl FnMut(&str) -> Result<Option<String>, String>,
) -> Result<(BTreeMap<String, String>, BTreeSet<String>), String> {
    let mut local = BTreeMap::new();
    let mut missing = BTreeSet::new();
    for service in services.values() {
        let reference = text(service, "image");
        if local.contains_key(reference) || missing.contains(reference) {
            continue;
        }
        if let Some(id) = inspect(reference)? {
            local.insert(reference.to_owned(), id);
        } else {
            missing.insert(reference.to_owned());
        }
    }
    Ok((local, missing))
}

pub(super) fn pull_services(
    services: &Map<String, Value>,
    missing: &BTreeSet<String>,
) -> Result<Map<String, Value>, String> {
    let mut pull = Map::new();
    for (name, service) in services {
        let reference = text(service, "image");
        if !missing.contains(reference) {
            continue;
        }
        if !service["build"].is_null() {
            return Err(format!("빌드 이미지 {reference}를 찾을 수 없습니다. 파일을 다시 선택하고 빌드 결과를 확인하세요."));
        }
        if text(service, "pull_policy") == "never" {
            return Err(format!("이미지 {reference}가 없고 서비스 {name}은 pull_policy: never로 설정되어 있습니다. 사용할 이미지를 먼저 준비하세요."));
        }
        let mut target = json!({"image":reference});
        if let Some(platform) = service["platform"].as_str() {
            target["platform"] = json!(platform);
        }
        pull.insert(name.clone(), target);
    }
    Ok(pull)
}

pub fn pull_start(id: String, references: Vec<String>) -> Result<Value, String> {
    if references.is_empty() || references.len() > 16 {
        return Err("내려받을 이미지를 다시 확인하세요.".into());
    }
    if ACTIVE.swap(true, Ordering::AcqRel) {
        return Err("Compose 작업이 이미 진행 중입니다.".into());
    }
    let outcome = (|| {
        let mut guard = store()
            .lock()
            .map_err(|_| "가져오기 상태에 접근할 수 없습니다.")?;
        let selection = selected(&mut guard, &id)?;
        selection.run = None;
        let prepared = selection
            .prepared
            .as_ref()
            .ok_or("Compose 미리보기가 없습니다.")?;
        if prepared.has_build && !selection.built {
            return Err("Compose 빌드를 먼저 완료하세요.".into());
        }
        let client = crate::docker::connected()?;
        verify_project_engine(prepared, &client)?;
        let services = prepared.config["services"]
            .as_object()
            .ok_or("서비스 구성이 없습니다.")?;
        let requested: BTreeSet<_> = references.into_iter().collect();
        let known: BTreeSet<_> = services
            .values()
            .map(|service| text(service, "image"))
            .collect();
        if requested
            .iter()
            .any(|reference| !known.contains(reference.as_str()))
        {
            return Err(
                "확인한 Compose 이미지 목록이 변경되었습니다. 실행 미리보기를 다시 확인하세요."
                    .into(),
            );
        }
        let (_, missing) = image_availability(services, |reference| image_id(&client, reference))?;
        if !missing.is_subset(&requested) {
            return Err(
                "내려받을 이미지가 변경되었습니다. 실행 미리보기를 다시 확인하세요.".into(),
            );
        }
        let pull = pull_services(services, &missing)?;
        let root = client.transport.build_path(&display(&selection.root)?)?;
        let project = selection.project.clone();
        let mut config = json!({"services":pull});
        replace_compose_dollars(&mut config, "$", "$$");
        let config = serde_json::to_vec(&config)
            .map_err(|_| "이미지 다운로드 구성을 준비할 수 없습니다.")?;
        drop(guard);
        launch(token()?, "pull", project.clone(), move || {
            if !missing.is_empty() {
                command(&client, &root, &project, &config, "pull", None, &[], &[])?;
            }
            for reference in missing {
                if image_id(&client, &reference)?.is_none() {
                    return Err(format!(
                        "다운로드 뒤 이미지 {reference}를 확인할 수 없습니다."
                    ));
                }
            }
            Ok(Vec::new())
        })
    })();
    if outcome.is_err() {
        ACTIVE.store(false, Ordering::Release);
    }
    outcome
}
pub(crate) fn expire_run() {
    if let Ok(mut current) = store().try_lock() {
        if let Some(selection) = current.as_mut() {
            if selection.run.as_ref().is_some_and(|run| run.created.elapsed() >= Duration::from_secs(120)) {
                selection.run = None;
            }
        }
    }
}

pub fn run_preview(id: String) -> Result<Value, String> {
    if is_busy() {
        return Err("Compose 작업을 마친 뒤 실행하세요.".into());
    }
    let mut guard = store()
        .lock()
        .map_err(|_| "가져오기 상태에 접근할 수 없습니다.")?;
    let selection = selected(&mut guard, &id)?;
    selection.run = None;
    let prepared = selection
        .prepared
        .as_ref()
        .ok_or("Compose 미리보기가 없습니다.")?;
    if prepared.has_build && !selection.built {
        return Err("Compose 빌드를 먼저 완료하세요.".into());
    }
    let client = crate::docker::connected()?;
    let root = client.transport.build_path(&display(&selection.root)?)?;
    let guest_file = client.transport.build_path(&display(&selection.file)?)?;
    let existing = existing_project(prepared, &client, &selection.project, &guest_file, &root)?;
    if context_snapshot(&prepared.contexts)?.0 != prepared.fingerprint {
        return Err("빌드 폴더가 변경되었습니다. 파일을 다시 선택하고 빌드하세요.".into());
    }
    let services = prepared.config["services"]
        .as_object()
        .ok_or("서비스 구성이 없습니다.")?;
    let (images, missing) = image_availability(services, |reference| image_id(&client, reference))?;
    if !missing.is_empty() {
        pull_services(services, &missing)?;
        return Ok(json!({"missingImages":missing}));
    }
    let mut config = prepared.config.clone();
    for (kind, key) in existing.resources.keys() {
        config[kind][key] = json!({"name":config[kind][key]["name"],"external":true});
    }
    let image_ids: Vec<_> = images
        .values()
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    for service in config["services"]
        .as_object_mut()
        .ok_or("서비스 구성이 없습니다.")?
        .values_mut()
    {
        let image = images
            .get(text(service, "image"))
            .ok_or("서비스 이미지 ID를 확인할 수 없습니다.")?;
        service["image"] = json!(image);
        service
            .as_object_mut()
            .ok_or("서비스 구성을 확인할 수 없습니다.")?
            .remove("build");
    }
    crate::previews::watch()?;
    let approval = token()?;
    let mut result = prepared.summary.clone();
    if let Some(resources) = result["resources"].as_array_mut() {
        for resource in resources {
            let key = (text(resource, "kind").into(), text(resource, "key").into());
            resource["reuse"] = json!(existing.resources.contains_key(&key));
        }
    }
    result["updatesExistingServices"] = json!(!existing.containers.is_empty());
    result["previewToken"] = json!(approval);
    result["imageIds"] = json!(image_ids);
    result["expiresInSeconds"] = json!(120);
    result["impact"] = json!("서비스를 생성하거나 업데이트하고 시작합니다. 변경된 서비스 컨테이너는 재생성될 수 있습니다. 재사용으로 표시된 볼륨 데이터와 네트워크 설정은 유지됩니다. 공개 포트로 접근할 수 있으며 이미지는 자동으로 내려받지 않습니다. 실패 시 일부 변경이 남을 수 있습니다.");
    selection.run = Some(RunPreview {
        token: approval,
        created: Instant::now(),
        config,
        images: images.into_iter().collect(),
        image_ids,
        existing,
    });
    Ok(result)
}
pub fn run_start(approval: String, approved: bool) -> Result<Value, String> {
    if !approved {
        return Err("Compose 실행 승인이 필요합니다.".into());
    }
    if ACTIVE.swap(true, Ordering::AcqRel) {
        return Err("Compose 작업이 이미 진행 중입니다.".into());
    }
    let outcome = (|| {
        if crate::image_build::is_building()
            || crate::builds::is_busy()
            || crate::volumes::is_busy()
        {
            return Err("다른 빌드 또는 파일 작업을 마친 뒤 실행하세요.".into());
        }
        let mut guard = store()
            .lock()
            .map_err(|_| "가져오기 상태에 접근할 수 없습니다.")?;
        let selection = guard.as_mut().ok_or("가져오기 선택이 없습니다.")?;
        let run = selection
            .run
            .take()
            .filter(|run| {
                run.token == approval && run.created.elapsed() <= Duration::from_secs(120)
            })
            .ok_or("실행 승인이 만료되었습니다. 미리보기를 다시 확인하세요.")?;
        let prepared = selection
            .prepared
            .as_ref()
            .ok_or("가져오기 구성이 없습니다.")?
            .clone();
        let client = crate::docker::connected()?;
        let root = client.transport.build_path(&display(&selection.root)?)?;
        let guest_file = client.transport.build_path(&display(&selection.file)?)?;
        let project = selection.project.clone();
        if existing_project(&prepared, &client, &project, &guest_file, &root)? != run.existing {
            return Err("실행 대상이 승인 이후 변경되었습니다. 실행 미리보기를 다시 확인하세요.".into());
        }
        let (fingerprint, pins) = context_snapshot(&prepared.contexts)?;
        if fingerprint != prepared.fingerprint {
            return Err("소스 폴더가 변경되었습니다. 파일을 다시 선택하고 빌드하세요.".into());
        }
        for (reference, expected) in &run.images {
            if image_id(&client, reference)?.as_ref() != Some(expected) {
                return Err(
                    "승인 이후 서비스 이미지가 변경되었습니다. 실행 미리보기를 다시 확인하세요."
                        .into(),
                );
            }
        }
        for image in &run.image_ids {
            if image_id(&client, image)?.as_ref() != Some(image) {
                return Err("승인한 로컬 이미지가 없어졌습니다. 실행을 중단했습니다.".into());
            }
        }
        let expected = run.config["services"].as_object()
            .ok_or("실행할 서비스 목록을 확인할 수 없습니다.")?
            .iter().map(|(name, service)| (name.clone(), text(service, "image").to_owned()))
            .collect::<Vec<_>>();
        let mut config = run.config;
        replace_compose_dollars(&mut config, "$", "$$");
        let config = serde_json::to_vec(&config).map_err(|_| "실행 구성을 준비할 수 없습니다.")?;
        let job_id = token()?;
        let id = selection.token.clone();
        drop(guard);
        launch(job_id, "run", project.clone(), move || {
            let _pins = pins;
            if existing_project(&prepared, &client, &project, &guest_file, &root)? != run.existing {
                return Err("실행 대상이 승인 이후 변경되었습니다. 실행 미리보기를 다시 확인하세요.".into());
            }
            command(&client, &root, &project, &config, "up", None, &[], &[])?;
            let containers = client.containers()?;
            let mut services = Vec::new();
            for (service, image) in expected {
                let mut matches = containers
                    .iter()
                    .filter(|container| {
                        text(&container["Labels"], "com.docker.compose.project") == project
                            && text(&container["Labels"], "com.docker.compose.service") == service
                            && container["Labels"][SOURCE_LABEL] == prepared.source_id
                            && text(&container["Labels"], "com.docker.compose.oneoff") != "True"
                    });
                let Some(container) = matches.next().filter(|_| matches.next().is_none()) else {
                    return Err("Compose 실행 뒤 서비스 소유권 라벨을 확인하지 못했습니다. 전체 새로고침으로 부분 생성 결과를 확인하세요.".into());
                };
                services.push(json!({
                    "name":service, "id":container["Id"], "state":container["State"],
                    "imageMatches":text(container, "ImageID") == image
                }));
            }
            let mut current = store().lock().map_err(|_| "가져오기 상태에 접근할 수 없습니다.")?;
            if current.as_ref().is_some_and(|selection| selection.token == id) {
                *current = None;
            }
            Ok(services)
        })
    })();
    if outcome.is_err() {
        ACTIVE.store(false, Ordering::Release);
    }
    outcome
}
pub fn job_status(id: String) -> Result<Value, String> {
    jobs()
        .lock()
        .map_err(|_| "Compose 작업 상태를 읽을 수 없습니다.")?
        .as_ref()
        .filter(|job| job["id"] == id)
        .cloned()
        .ok_or_else(|| "Compose 작업을 찾을 수 없습니다.".into())
}
pub fn discard(id: String) -> Result<Value, String> {
    if is_busy() {
        return Err("진행 중인 가져오기는 닫을 수 없습니다.".into());
    }
    let mut guard = store()
        .lock()
        .map_err(|_| "가져오기 상태에 접근할 수 없습니다.")?;
    if guard.as_ref().is_some_and(|value| value.token == id) {
        *guard = None;
    }
    Ok(json!({"discarded":true}))
}
