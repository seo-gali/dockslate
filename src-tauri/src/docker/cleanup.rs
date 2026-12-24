use super::*;

pub(super) static PREVIEWS: OnceLock<Mutex<HashMap<String, Preview>>> = OnceLock::new();

#[derive(Clone)]
pub(super) struct Preview {
    kind: String,
    ids: Vec<String>,
    image_ids: Vec<String>,
    images: Vec<Value>,
    resources: Vec<Value>,
    cache_ids: Vec<String>,
    expires: u64,
    identity: String,
    context: String,
    owner: String,
}

pub(super) fn request_ids(
    request: &Value,
    key: &str,
    validator: fn(&str) -> bool,
) -> Result<Vec<String>, String> {
    let Some(values) = request.get(key) else {
        return Ok(Vec::new());
    };
    let values = values
        .as_array()
        .ok_or("Selection must be an array of IDs")?;
    if values.len() > 100 {
        return Err("A maximum of 100 objects can be selected per operation".into());
    }
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    for value in values {
        let id = value.as_str().ok_or("Invalid selected ID")?;
        if !validator(id) || !seen.insert(id) {
            return Err("Invalid or duplicate selected ID".into());
        }
        result.push(id.to_owned());
    }
    Ok(result)
}
pub(super) fn container_deletion_error(containers: &[Value], id: &str) -> Option<&'static str> {
    match containers.iter().find(|c| text(c, "Id") == id) {
        None => Some("Selected container no longer exists"),
        Some(container) if !["created", "exited", "dead"].contains(&text(container, "State")) => Some("Container deletion blocked: container must be stopped; running, paused and restarting containers are excluded"),
        _ => None,
    }
}
pub(super) fn validate_selection(client: &Client, preview: &Preview) -> Result<Option<u64>, String> {
    let info = client.json("GET", "/info")?;
    if text(&info, "ID") != client.identity {
        return Err("Engine identity changed; create a new approval preview".into());
    }
    let containers = client.containers()?;
    let mut estimate = if preview.ids.is_empty() {
        Some(0u64)
    } else {
        None
    };
    for id in &preview.ids {
        if preview.kind == "container_force_delete" {
            if !containers.iter().any(|container| text(container, "Id") == id) {
                return Err("Selected container no longer exists".into());
            }
        } else if let Some(error) = container_deletion_error(&containers, id) {
            return Err(error.into());
        }
    }
    if !preview.image_ids.is_empty() || !preview.cache_ids.is_empty() {
        for image in &preview.images {
            let id = text(image, "Id");
            if preview.image_ids.iter().any(|value| value == id) && crate::image_removal::inspect_image(client, id)? != *image {
                return Err("Image metadata or tags changed; create a new approval preview".into());
            }
        }
        let usage = summarize_usage(client, &client.usage()?, &containers);
        for (ids, key) in [
            (&preview.image_ids, "images"),
            (&preview.cache_ids, "buildCache"),
        ] {
            let candidates = array(&usage, key);
            for id in ids {
                let candidate = candidates
                    .iter()
                    .find(|c| text(c, "id") == id)
                    .ok_or("Selected cleanup object no longer exists")?;
                if candidate["eligible"].as_bool() != Some(true) {
                    return Err(format!(
                        "Cleanup blocked: {}",
                        candidate["reason"]
                            .as_str()
                            .unwrap_or("Object is not eligible")
                    ));
                }
                let size = if key == "images" {
                    candidate["estimatedReclaimableBytes"].as_u64()
                } else {
                    candidate["size"].as_u64()
                };
                estimate = estimate
                    .zip(size)
                    .map(|(sum, size)| sum.saturating_add(size));
            }
        }
    }
    Ok(estimate)
}
pub(super) fn random_token() -> Result<String, String> {
    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptGenRandom(
            algorithm: *mut std::ffi::c_void,
            buffer: *mut u8,
            len: u32,
            flags: u32,
        ) -> i32;
    }
    let mut buffer = [0u8; 32];
    if unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            buffer.as_mut_ptr(),
            buffer.len() as u32,
            2,
        )
    } != 0
    {
        return Err("Approval token creation failed".into());
    }
    Ok(buffer.iter().map(|byte| format!("{byte:02x}")).collect())
}
pub(super) fn resource_snapshot(client: &Client, kind: &str, id: &str, containers: &[Value]) -> Result<Value, String> {
    match kind {
        "volume_delete" => crate::volumes::deletion_snapshot(client, id, containers),
        "network_delete" => crate::resources::deletion_snapshot(client, id, containers),
        _ => Err("지원하지 않는 리소스 삭제입니다.".into()),
    }
}

#[cfg(test)]
mod resource_deletion_security_tests {
    use super::*;
    #[test]
    fn invalid_event_masks_stop_before_engine_access() {
        for mask in [0, 32, 128, 255] {
            assert_eq!(events_snapshot(mask).unwrap_err(), "Invalid Docker change mask.");
        }
    }
    #[test]
    fn event_sources_keep_overview_dependencies_and_skip_unrelated_reads() {
        for (mask, expected) in [(1,(true,true)),(2,(true,false)),(4,(true,false)),(8,(false,true)),(16,(true,true))] {
            assert_eq!(snapshot_sources(mask), expected);
        }
        for mask in 1..=31 {
            let (usage, networks) = snapshot_sources(mask);
            if mask & 23 != 0 { assert!(usage, "Overview requires both image counts and disk usage"); }
            if mask & 25 != 0 { assert!(networks, "Container and network lists require network data"); }
        }
    }
    #[test]
    fn invalid_resource_selection_stops_before_engine_access() {
        for kind in ["volume_delete", "network_delete"] {
            let id = if kind == "volume_delete" { "db-data".to_owned() } else { "a".repeat(64) };
            for ids in [vec![], vec![id.clone(),id.clone()], vec![id.clone();101], vec!["bad/name".into()]] {
                let error = destructive_preview(json!({"kind":kind,"ids":ids})).unwrap_err();
                assert!(error.contains("empty") || error.contains("duplicate") || error.contains("maximum"), "{error}");
            }
            let error = destructive_preview(json!({"kind":kind,"ids":[id],"imageIds":[format!("sha256:{}","b".repeat(64))]})).unwrap_err();
            assert!(error.contains("Unsupported"));
        }
    }
    #[test]
    fn expired_resource_approval_is_consumed_without_engine_access() {
        for kind in ["volume_delete", "network_delete"] {
            let token = random_token().unwrap();
            PREVIEWS.get_or_init(||Mutex::new(HashMap::new())).lock().unwrap().insert(token.clone(),Preview {
                kind:kind.into(),ids:vec![],resources:vec![],image_ids:vec![],images:vec![],cache_ids:vec![],expires:now_ms()-1,identity:String::new(),owner:String::new(),context:String::new(),
            });
            assert!(destructive_execute(token.clone(), false, |_| panic!("unapproved progress")).unwrap_err().contains("approval"));
            assert!(destructive_execute(token.clone(), true, |_| panic!("expired progress")).unwrap_err().contains("expired"));
            assert!(destructive_execute(token, true, |_| panic!("consumed progress")).unwrap_err().contains("consumed"));
        }
    }
}

pub(crate) fn prune_previews(token: Option<&str>) -> bool {
    let Some(store) = PREVIEWS.get() else { return false };
    let Ok(mut current) = store.lock() else { return false };
    if let Some(token) = token {
        return current.remove(token).is_some();
    }
    let now = now_ms();
    current.retain(|_, preview| preview.expires > now);
    false
}

pub fn destructive_preview(request: Value) -> Result<Value, String> {
    let _lock = MUTATION.lock().map_err(|_| "Operation lock unavailable")?;
    let kind = request["kind"].as_str().ok_or("Operation kind required")?;
    if kind == "project_down" {
        return project_down_preview(&request);
    }
    let ids = request_ids(
        &request,
        "ids",
        match kind {
            "container_delete" | "container_force_delete" | "network_delete" => container_id,
            "volume_delete" => |value| crate::volumes::name(value).is_ok(),
            _ => image_id,
        },
    )?;
    let mut image_ids = request_ids(&request, "imageIds", image_id)?;
    let cache_ids = request_ids(&request, "buildCacheIds", cache_id)?;
    match kind {
        "container_delete" | "container_force_delete" | "volume_delete" | "network_delete" if !ids.is_empty() && image_ids.is_empty() && cache_ids.is_empty() => {}
        "image_delete" if !ids.is_empty() && image_ids.is_empty() && cache_ids.is_empty() => {
            image_ids = ids.clone();
        }
        "cleanup" if ids.is_empty() && (!image_ids.is_empty() || !cache_ids.is_empty()) => {}
        _ => return Err("Unsupported or empty destructive selection".into()),
    }
    let client = connected()?;
    let images = image_ids.iter().map(|id| crate::image_removal::inspect_image(&client, id)).collect::<Result<Vec<_>, _>>()?;
    let mut preview = Preview {
        kind: kind.into(),
        ids: if matches!(kind, "container_delete" | "container_force_delete" | "volume_delete" | "network_delete") {
            ids
        } else {
            Vec::new()
        },
        image_ids,
        images,
        resources: Vec::new(),
        cache_ids,
        expires: now_ms() + 120000,
        identity: client.identity.clone(),
        context: client.context.clone(),
        owner: client.owner.clone(),
    };
    if kind == "container_delete" {
        let containers = client.containers()?;
        let blocked: Vec<_> = preview.ids.iter().filter_map(|id| container_deletion_error(&containers, id).map(|error| json!({"id":id,"error":error}))).collect();
        if !blocked.is_empty() {
            return Ok(json!({"token":null,"kind":kind,"targets":preview.ids,"blocked":blocked,"impact":[],"recoverable":false,"expiresAt":preview.expires,"estimatedBytes":null}));
        }
    }
    let resource = matches!(kind, "volume_delete" | "network_delete");
    if resource {
        let containers = client.containers()?;
        let mut blocked = Vec::new();
        for chunk in preview.ids.chunks(4) {
            let inspected = std::thread::scope(|scope| {
                let workers: Vec<_> = chunk.iter().map(|id| { let containers = &containers; let client = &client; scope.spawn(move || resource_snapshot(client, kind, id, containers)) }).collect();
                workers.into_iter().map(|worker| worker.join().unwrap_or_else(|_| Err("리소스 검사 작업이 실패했습니다.".into()))).collect::<Vec<_>>()
            });
            for (id, result) in chunk.iter().zip(inspected) {
                match result {
                    Ok(value) => preview.resources.push(value),
                    Err(error) => blocked.push(json!({"id":id,"error":error})),
                }
            }
        }
        if !blocked.is_empty() { return Ok(json!({"token":null,"kind":kind,"targets":preview.ids,"blocked":blocked,"impact":[],"recoverable":false,"expiresAt":now_ms()+120000,"estimatedBytes":null})); }
        preview.expires = now_ms() + 120000;
    }
    let estimated = if resource { None } else { validate_selection(&client, &preview)? };
    let targets = preview
        .ids
        .iter()
        .chain(preview.image_ids.iter())
        .chain(preview.cache_ids.iter())
        .cloned()
        .collect::<Vec<_>>();
    let mut impact = vec![
        "Deletion is irreversible within DockSlate.".to_owned(),
        "Existing volumes are retained. Force deletion and system-wide prune are excluded."
            .to_owned(),
    ];
    if resource {
        impact = vec![if kind == "volume_delete" { "선택한 미참조 볼륨과 저장된 파일을 영구 삭제합니다. 컨테이너와 이미지는 유지합니다." } else { "선택한 미사용 네트워크의 설정만 삭제합니다. 다시 만들면 ID와 IP 대역이 달라질 수 있습니다." }.to_owned()];
    }
    if kind == "container_force_delete" {
        impact.push("실행 중인 컨테이너는 즉시 종료하고 컨테이너 안에 저장된 파일과 설정을 삭제합니다. 이미지와 볼륨은 유지합니다.".into());
    }
    if kind == "container_delete" {
        impact.push("The stopped container writable layer and configuration will be removed; its image and named/anonymous volumes are retained.".into());
    }
    if !preview.image_ids.is_empty() {
        impact.push("Only selected images are requested for deletion; image metadata and unreferenced layers may be removed. Downloading an image again requires its source registry.".into());
    }
    if !preview.cache_ids.is_empty() {
        impact.push("Only exact selected unused, unshared build cache IDs are requested. Subsequent builds may take longer.".into());
    }
    let expires = preview.expires;
    let token = store_preview(preview)?;
    Ok(
        json!({"token":token,"kind":kind,"targets":targets,"impact":impact,"recoverable":false,"expiresAt":expires,"estimatedBytes":if kind.starts_with("container_"){None}else{estimated}}),
    )
}
pub(super) fn store_preview(preview: Preview) -> Result<String, String> {
    crate::previews::watch()?;
    let token = random_token()?;
    let mut previews = PREVIEWS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .map_err(|_| "Approval state unavailable")?;
    previews.retain(|_, p| p.expires > now_ms());
    if previews.len() >= 20 {
        return Err("Too many pending previews; retry after existing previews expire".into());
    }
    previews.insert(token.clone(), preview);
    Ok(token)
}

pub(super) fn project_down_preview(request: &Value) -> Result<Value, String> {
    let project = request["project"].as_str().unwrap_or("");
    let volumes = request["volumes"].as_bool().unwrap_or(false);
    let client = connected()?;
    let targets = crate::docker_ops::project_targets(&client, project, volumes)?;
    if targets.is_empty() {
        return Err("정리할 프로젝트 항목이 없습니다. 목록을 새로고침해 주세요.".into());
    }
    let expires = now_ms() + 120000;
    let labels: Vec<_> = targets.iter().map(|target| json!({"id":target["id"],"name":target["name"],"kind":target["kind"]})).collect();
    let ids: Vec<_> = targets.iter().map(|target| target["id"].clone()).collect();
    let token = store_preview(Preview {
        kind: "project_down".into(),
        ids: Vec::new(),
        image_ids: Vec::new(),
        images: vec![json!({"project":project,"volumes":volumes})],
        resources: targets,
        cache_ids: Vec::new(),
        expires,
        identity: client.identity.clone(),
        context: client.context.clone(),
        owner: client.owner.clone(),
    })?;
    let impact = if volumes {
        "프로젝트의 컨테이너를 중지한 뒤 컨테이너, 네트워크, 볼륨을 삭제합니다. 볼륨에 저장된 데이터도 영구 삭제합니다."
    } else {
        "프로젝트의 컨테이너를 중지한 뒤 컨테이너와 네트워크를 삭제합니다. 이미지와 볼륨은 유지합니다."
    };
    Ok(json!({"token":token,"kind":"project_down","targets":ids,"labels":labels,"impact":[impact],"recoverable":false,"expiresAt":expires,"estimatedBytes":null}))
}

pub(super) fn project_down_execute(client: &Client, preview: &Preview, progress: impl Fn(Value)) -> Result<Value, String> {
    let options = preview.images.first().ok_or("Approval preview is missing or already consumed")?;
    let current = crate::docker_ops::project_targets(client, text(options, "project"), options["volumes"] == true)?;
    if current != preview.resources {
        return Err("프로젝트 구성이 승인한 뒤 바뀌었습니다. 대상을 다시 검사해 주세요.".into());
    }
    let total = current.len();
    let mut deleted: Vec<Value> = Vec::new();
    let mut failed = Vec::new();
    for target in &current {
        progress(json!({"phase":"deleting","completed":deleted.len()+failed.len(),"total":total,"target":target["name"]}));
        match crate::docker_ops::project_remove(client, target) {
            Ok(()) => deleted.push(target["id"].clone()),
            Err(error) => failed.push(json!({"id":target["id"],"error":error})),
        }
    }
    Ok(json!({"message":"Selected resources processed","deleted":deleted,"failed":failed}))
}

pub fn destructive_execute(token: String, approved: bool, progress: impl Fn(Value)) -> Result<Value, String> {
    if !approved {
        return Err("Explicit user approval is required".into());
    }
    let _lock = MUTATION.lock().map_err(|_| "Operation lock unavailable")?;
    let preview = PREVIEWS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .map_err(|_| "Approval state unavailable")?
        .remove(&token)
        .ok_or("Approval preview is missing or already consumed")?;
    if preview.expires <= now_ms() {
        return Err("Approval preview expired; create a new preview".into());
    }
    let client = connected()?;
    if client.identity != preview.identity
        || client.context != preview.context
        || !client.owner.eq_ignore_ascii_case(&preview.owner)
    {
        return Err(
            "Engine identity or context changed after approval; create a new preview".into(),
        );
    }
    if preview.kind == "project_down" {
        return project_down_execute(&client, &preview, progress);
    }
    let total = preview.ids.len() + preview.image_ids.len() + preview.cache_ids.len();
    progress(json!({"phase":"validating","completed":0,"total":total}));
    let resource = matches!(preview.kind.as_str(), "volume_delete" | "network_delete");
    if resource {
        if preview.ids.len() != preview.resources.len() { return Err("리소스 승인 정보가 불완전합니다.".into()); }
    } else { validate_selection(&client, &preview)?; }
    let mut deleted = Vec::new();
    let mut failed = Vec::new();
    if resource {
        for (id, expected) in preview.ids.iter().zip(&preview.resources) {
            progress(json!({"phase":"deleting","completed":deleted.len()+failed.len(),"total":total,"target":id}));
            let path = if preview.kind == "volume_delete" { format!("/volumes/{id}?force=false") } else { format!("/networks/{id}") };
            let result = (|| {
                if text(&client.json("GET", "/info")?, "ID") != client.identity { return Err("Engine identity changed; create a new approval preview".into()); }
                if resource_snapshot(&client, &preview.kind, id, &client.containers()?)? != *expected { return Err("선택한 리소스의 설정이 변경되었습니다. 다시 검사하세요.".into()); }
                client.json("DELETE", &path)
            })();
            match result {
                Ok(_) => deleted.push(id.clone()),
                Err(error) => failed.push(json!({"id":id,"error":error})),
            }
            progress(json!({"phase":"deleting","completed":deleted.len()+failed.len(),"total":total}));
        }
        return Ok(json!({"message":"Selected resources processed","deleted":deleted,"failed":failed}));
    }
    for id in &preview.ids {
        progress(json!({"phase":"deleting","completed":deleted.len()+failed.len(),"total":total,"target":id}));
        let selected = Preview {
            ids: vec![id.clone()],
            image_ids: Vec::new(),
            cache_ids: Vec::new(),
            ..preview.clone()
        };
        let result = validate_selection(&client, &selected)
            .and_then(|_| client.json("DELETE", &format!("/containers/{id}?force={}&v=0", u8::from(preview.kind == "container_force_delete"))));
        match result {
            Ok(_) => deleted.push(id.clone()),
            Err(error) => failed.push(json!({"id":id,"error":error})),
        };
        progress(json!({"phase":"deleting","completed":deleted.len()+failed.len(),"total":total}));
    }
    for id in &preview.image_ids {
        progress(json!({"phase":"deleting","completed":deleted.len()+failed.len(),"total":total,"target":id}));
        let selected = Preview {
            ids: Vec::new(),
            image_ids: vec![id.clone()],
            cache_ids: Vec::new(),
            ..preview.clone()
        };
        let result = validate_selection(&client, &selected).and_then(|_| {
            let image = preview.images.iter().find(|image| text(image, "Id") == id).ok_or("Approved image metadata is unavailable")?;
            crate::image_removal::delete_unreferenced(&client, image)
        });
        match result {
            Ok(_) => deleted.push(id.clone()),
            Err(error) => failed.push(json!({"id":id,"error":error})),
        };
        progress(json!({"phase":"deleting","completed":deleted.len()+failed.len(),"total":total}));
    }
    for id in &preview.cache_ids {
        progress(json!({"phase":"deleting","completed":deleted.len()+failed.len(),"total":total,"target":id}));
        let selected = Preview {
            ids: Vec::new(),
            image_ids: Vec::new(),
            cache_ids: vec![id.clone()],
            ..preview.clone()
        };
        let filters = encode(&json!({"id":[format!("^{id}$")]}).to_string());
        let result =
            validate_selection(&client, &selected).and_then(|_| client.prune_cache(&filters));
        match result {
            Ok(report) => {
                let removed = array(&report, "CachesDeleted");
                if removed.iter().any(|removed| removed.as_str() != Some(id)) {
                    failed.push(json!({"id":id,"error":"Engine returned an unexpected cache ID; stop cleanup and inspect the engine"}));
                    progress(json!({"phase":"deleting","completed":deleted.len()+failed.len(),"total":total}));
                    break;
                }
                if removed.iter().any(|removed| removed.as_str() == Some(id)) {
                    deleted.push(id.clone());
                } else {
                    failed.push(json!({"id":id,"error":"The engine retained this cache; refresh usage to check image sharing and cache references"}));
                }
            }
            Err(error) => failed.push(json!({"id":id,"error":error})),
        }
        progress(json!({"phase":"deleting","completed":deleted.len()+failed.len(),"total":total}));
    }
    Ok(
        json!({"message":format!("{}: {} deleted, {} failed",preview.kind,deleted.len(),failed.len()),"deleted":deleted,"failed":failed}),
    )
}
