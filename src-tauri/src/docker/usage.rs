use super::*;

pub(super) fn measured_sum(values: &[Value], key: &str) -> Option<u64> {
    values.iter().try_fold(0u64, |sum, value| {
        value[key].as_u64().map(|number| sum.saturating_add(number))
    })
}
pub(super) fn aggregate_size(usage: &Value, key: &str, fallback: Option<u64>) -> Option<u64> {
    let Some(aggregate) = usage.get(key).and_then(Value::as_object) else {
        return fallback;
    };
    match aggregate.get("TotalSize") {
        Some(value) => value.as_u64(),
        None => Some(0),
    }
}
pub(super) fn summarize_usage(client: &Client, usage: &Value, containers: &[Value]) -> Value {
    let referenced_images: HashSet<_> = containers
        .iter()
        .map(|container| text(container, "ImageID"))
        .collect();
    let image_values = array(usage, "Images");
    let container_values = array(usage, "Containers");
    let volume_values = array(usage, "Volumes");
    let caches = array(usage, "BuildCache");
    let mut reclaimable = Some(0u64);
    let mut referenced_caches = HashSet::new();
    for cache in &caches {
        if let Some(parents) = cache.get("Parents").or_else(|| cache.get(" Parents")).and_then(Value::as_array) {
            referenced_caches.extend(parents.iter().filter_map(Value::as_str));
        }
        if let Some(parent) = cache.get("Parent").and_then(Value::as_str).filter(|id| !id.is_empty()) {
            referenced_caches.insert(parent);
        }
    }
    let images: Vec<_> = image_values.iter().map(|image| {
        let id = text(image,"Id");
        let referenced = referenced_images.contains(id);
        let eligible = image_id(id) && !referenced;
        let unique = image["Size"].as_u64().zip(image["SharedSize"].as_u64()).map(|(size,shared)|size.saturating_sub(shared));
        if eligible { reclaimable = reclaimable.zip(unique).map(|(sum,unique)|sum.saturating_add(unique)); }
        let label = array(image,"RepoTags").iter().filter_map(Value::as_str).filter(|tag| *tag != "<none>:<none>").collect::<Vec<_>>().join(", ");
        json!({"id":id,"label":if label.is_empty(){id.to_owned()}else{label},"size":image["Size"],"createdAt":image["Created"],"eligible":eligible,"reason":if referenced {Some("Referenced by an existing container")} else if !image_id(id) {Some("Invalid image identity")} else {None},"estimatedReclaimableBytes":unique})
    }).collect();
    let build_cache: Vec<_> = caches.iter().map(|cache| {
        let id = text(cache,"ID");
        let in_use = cache["InUse"].as_bool() != Some(false);
        let shared = cache["Shared"].as_bool() != Some(false);
        let record_type = text(cache,"Type");
        let reason = if !client.cache_supported() { Some("Selective build cache cleanup requires supported Docker API 1.51") }
            else if in_use { Some("Build cache is in use or its usage is unknown") }
            else if shared { Some("Build cache is shared with an image or its sharing state is unknown") }
            else if referenced_caches.contains(id) { Some("Build cache is referenced by other cache records; clean dependent caches first") }
            else if ["internal", "frontend"].contains(&record_type) { Some("Internal/frontend cache is excluded") }
            else if !cache_id(id) { Some("Invalid build cache identity") } else { None };
        if cache["InUse"].as_bool().is_none() || cache["Shared"].as_bool().is_none() { reclaimable = None; }
        if reason.is_none() { reclaimable = reclaimable.zip(cache["Size"].as_u64()).map(|(sum,size)|sum.saturating_add(size)); }
        json!({"id":id,"label":cache["Description"].as_str().filter(|s|!s.is_empty()).unwrap_or(id),"size":cache["Size"],"createdAt":cache["CreatedAt"],"eligible":reason.is_none(),"reason":reason})
    }).collect();
    let volume_bytes = volume_values.iter().try_fold(0u64, |sum, volume| {
        volume["UsageData"]["Size"]
            .as_u64()
            .map(|size| sum.saturating_add(size))
    });
    let mut warnings = vec!["Docker reclamation is an estimate; shared layers can change actual freed bytes. VHDX file size and Windows reclaimed space are separate measurements.".to_owned(), "Container and volume automatic cleanup is excluded.".to_owned()];
    if !client.cache_supported() {
        warnings.push(format!("Selective build cache cleanup is blocked for Engine {}: Docker API 1.51 is outside its supported API range.",client.server));
    }
    if volume_bytes.is_none() {
        warnings
            .push("Some volume sizes are unavailable; volume usage is shown as unknown.".into());
    }
    json!({"imagesBytes":aggregate_size(usage,"ImageUsage",usage["LayersSize"].as_u64()),"containersBytes":aggregate_size(usage,"ContainerUsage",measured_sum(&container_values,"SizeRw")),"volumesBytes":aggregate_size(usage,"VolumeUsage",volume_bytes),"buildCacheBytes":aggregate_size(usage,"BuildCacheUsage",measured_sum(&caches,"Size")),"reclaimableBytes":reclaimable,"images":images,"buildCache":build_cache,"warnings":warnings})
}
pub fn disk_usage() -> Result<Value, String> {
    let client = connected()?;
    let (usage, containers) = std::thread::scope(|scope| {
        let usage = scope.spawn(|| client.usage());
        let containers = client.containers();
        (usage.join().unwrap_or_else(|_| Err("Disk usage worker failed.".into())), containers)
    });
    Ok(summarize_usage(&client, &usage?, &containers?))
}
