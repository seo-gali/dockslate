use super::*;

pub fn images_list() -> Result<Value, String> {
    let client = connected()?;
    let (images, containers) = std::thread::scope(|scope| {
        let images = scope.spawn(|| client.images());
        let containers = client.containers();
        (images.join().unwrap_or_else(|_| Err("Image list worker failed.".into())), containers)
    });
    Ok(normalize_images(&images?, &containers?))
}
pub(super) fn normalize_images(images: &[Value], containers: &[Value]) -> Value {
    let mut references = HashMap::<&str, Vec<Value>>::new();
    for container in containers {
        references.entry(text(container, "ImageID")).or_default().push(json!({"id":container["Id"],"name":container["Names"].as_array().and_then(|names| names.first()).and_then(Value::as_str).unwrap_or("").trim_start_matches('/'),"state":container["State"]}));
    }
    let values: Vec<_> = images.iter().map(|image| {
        let id = text(image, "Id");
        let references = references.get(id).map(Vec::as_slice).unwrap_or(&[]);
        let tags: Vec<_> = array(image, "RepoTags").into_iter().filter(|tag| tag.as_str() != Some("<none>:<none>")).collect();
        json!({"id":id,"tags":tags,"size":image["Size"],"containers":references.len(),"references":references,"created":image["Created"]})
    }).collect();
    json!(values)
}
pub fn image_search(term: String) -> Result<Value, String> {
    let term = term.trim();
    if term.is_empty()
        || term.len() > 128
        || !term
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/_.-".contains(&b))
        || term.contains("..")
        || term.split('/').any(|part| {
            part.is_empty()
                || !part.as_bytes()[0].is_ascii_alphanumeric()
                || !part.as_bytes()[part.len() - 1].is_ascii_alphanumeric()
        })
        || term
            .split_once('/')
            .is_some_and(|(namespace, _)| namespace.contains('.'))
    {
        return Err("Docker Hub 검색어는 1~128자의 영문, 숫자, /, _, ., -로 입력하세요. 외부 레지스트리 주소는 검색할 수 없습니다.".into());
    }
    let client = connected()?;
    let body = client.bytes(
        "GET",
        &format!("/images/search?term={}&limit=25", encode(term)),
        REQUEST_TIMEOUT,
        512 * 1024,
    )?;
    let response: Value = serde_json::from_slice(&body)
        .map_err(|_| "Docker Hub returned an invalid search response")?;
    let rows = response
        .as_array()
        .ok_or("Docker Hub returned an invalid search result list")?;
    let mut results = Vec::new();
    for row in rows.iter().take(25) {
        let name = row["name"]
            .as_str()
            .filter(|name| {
                !name.is_empty()
                    && name.len() <= 256
                    && name.bytes().all(|b| {
                        b.is_ascii_lowercase() || b.is_ascii_digit() || b"/_.-".contains(&b)
                    })
                    && !name.contains("..")
                    && name.split('/').count() <= 2
                    && name.split('/').all(|part| {
                        !part.is_empty()
                            && part.as_bytes()[0].is_ascii_alphanumeric()
                            && part.as_bytes()[part.len() - 1].is_ascii_alphanumeric()
                    })
            })
            .ok_or("Docker Hub returned an invalid repository name")?;
        results.push(json!({
            "name": name,
            "description": text(row, "description").chars().take(1000).collect::<String>(),
            "starCount": row["star_count"].as_u64().unwrap_or(0),
            "isOfficial": row["is_official"].as_bool().unwrap_or(false)
        }));
    }
    Ok(json!(results))
}
pub fn image_pull(reference: String) -> Result<Value, String> {
    image_pull_with_progress(reference, |_| {})
}

pub(crate) struct Transfer;
impl Drop for Transfer {
    fn drop(&mut self) {
        PULLING.store(false, Ordering::Release);
    }
}
pub(crate) fn begin_transfer() -> Result<Transfer, String> {
    if PULLING.swap(true, Ordering::AcqRel) {
        return Err("다른 이미지나 파일을 전송하는 중입니다. 완료된 뒤 다시 시도해 주세요.".into());
    }
    Ok(Transfer)
}

pub fn is_pulling() -> bool {
    PULLING.load(Ordering::Acquire)
}

pub fn image_pull_with_progress(
    reference: String,
    emit: impl FnMut(Value) + Send + 'static,
) -> Result<Value, String> {
    if reference.is_empty()
        || reference.len() > 256
        || reference.starts_with(['-', '/', ':', '.', '@'])
        || !reference
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/_.-:@".contains(&b))
        || reference.contains("..")
    {
        return Err("Invalid image reference".into());
    }
    let reference =
        if !reference.contains('@') && !reference.rsplit('/').next().unwrap_or("").contains(':') {
            format!("{reference}:latest")
        } else {
            reference
        };
    let _transfer = begin_transfer()?;
    let progress = crate::image_pull::Progress::new(reference.clone(), emit);
    let outcome: Result<Value, String> = (|| {
        let client = connected()?;
        let body = match client.transport.request_observed(
            "POST",
            &format!(
                "/v{}/images/create?fromImage={}",
                client.api,
                encode(&reference)
            ),
            Duration::from_secs(2 * 60 * 60),
            32 * 1024 * 1024,
            progress.observer(),
        ) {
            Err(error) if registry_denied(&error) => return authenticated_pull(&client, &reference, &progress, error),
            result => result?,
        };
        let mut final_status = None;
        for line in body.split(|b| *b == b'\n').filter(|line| !line.is_empty()) {
            let value: Value = serde_json::from_slice(line)
                .map_err(|_| "Invalid Docker pull progress response; outcome may be unknown")?;
            if let Some(error) = value["error"].as_str() {
                if registry_denied(error) {
                    return authenticated_pull(&client, &reference, &progress, format!("Image pull failed: {error}"));
                }
                return Err(format!(
                    "Image pull failed: {}",
                    error.chars().take(1000).collect::<String>()
                ));
            }
            if let Some(status) = value["status"].as_str() {
                final_status = Some(status.chars().take(300).collect::<String>());
            }
        }
        let final_status = final_status.ok_or("Image pull returned no completion response")?;
        progress.phase("verifying", "Verifying the downloaded image", None);
        let image = client.json("GET", &format!("/images/{}/json", encode(&reference)))?;
        if !image_id(text(&image, "Id")) {
            return Err(format!("Pull response completed ({final_status}), but the requested image identity could not be verified"));
        }
        Ok(json!({"message":format!("Image pull completed: {final_status}")}))
    })();
    match &outcome {
        Ok(_) => progress.phase("completed", "Image pull completed", None),
        Err(error) => progress.phase("failed", "Image pull failed", Some(error)),
    }
    outcome
}

pub(super) fn registry_denied(error: &str) -> bool {
    ["denied", "unauthorized", "authentication required", "no basic auth"].iter().any(|value| error.contains(value))
}
pub(super) fn authenticated_pull(client: &Client, reference: &str, progress: &crate::image_pull::Progress, denied: String) -> Result<Value, String> {
    progress.phase("downloading", "Pulling with registry credentials", None);
    match crate::docker_ops::authenticated_pull(client, reference) {
        Some(result) => result.map(|_| json!({"message":"Image pull completed"})),
        None => Err(denied),
    }
}
