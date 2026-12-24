use super::*;

pub(super) fn unavailable_snapshot(engine: Result<Value, String>, message: String) -> DockerSnapshot {
    let error: Result<Value, String> = Err(message);
    DockerSnapshot { engine_status: engine, overview: error.clone(), containers_list: error.clone(), images_list: error.clone(), disk_usage: error.clone(), volumes_list: error.clone(), networks_list: error }
}
pub fn dashboard_snapshot(include_wsl: bool) -> Result<Value, String> {
    std::thread::scope(|scope| {
        let inventory = include_wsl.then(|| scope.spawn(crate::wsl::inventory));
        let runtime = crate::runtime::inspect_status();
        let transport = runtime
            .as_ref()
            .map_err(Clone::clone)
            .and_then(Transport::from_status);
        let mut snapshot = serde_json::to_value(docker_snapshot(transport, 31)).map_err(|error| error.to_string())?;
        if let Some(object) = snapshot.as_object_mut() {
            object.insert(
                "runtime_status".into(),
                json!(runtime.map(crate::runtime::public_status)),
            );
            if let Some(inventory) = inventory { object.insert(
                "wsl_inventory".into(),
                json!(inventory
                    .join()
                    .unwrap_or_else(|_| Err("WSL disk inventory worker failed.".into()))),
            ); }
        }
        Ok(snapshot)
    })
}

pub fn events_snapshot(mask: u8) -> Result<Value, String> {
    if !(1..=31).contains(&mask) { return Err("Invalid Docker change mask.".into()); }
    let mut snapshot = serde_json::to_value(docker_snapshot(Transport::discover(), mask)).map_err(|error| error.to_string())?;
    if let Some(object) = snapshot.as_object_mut() {
        object.retain(|name, _| mask & match name.as_str() {
            "engine_status" => 16, "overview" | "disk_usage" => 23,
            "containers_list" | "networks_list" => 25, "images_list" => 19, "volumes_list" => 21,
            _ => 0,
        } != 0);
    }
    Ok(snapshot)
}

pub(super) fn snapshot_sources(mask: u8) -> (bool, bool) {
    (mask & 23 != 0, mask & 25 != 0)
}
pub(super) fn docker_snapshot(transport: Result<Transport, String>, mask: u8) -> DockerSnapshot {
    let (engine, client) = match probe_transport(transport) {
        Ok(result) => result,
        Err(message) => {
            return unavailable_snapshot(Err(message.clone()), message);
        }
    };
    let Some(client) = client else {
        let message = text(&engine, "message").to_owned();
        return unavailable_snapshot(Ok(engine), message);
    };
    let (needs_usage, needs_networks) = snapshot_sources(mask);
    let (containers, images, usage, networks) = std::thread::scope(|scope| {
        let containers = scope.spawn(|| client.containers());
        let images = needs_usage.then(|| scope.spawn(|| client.images()));
        let usage = needs_usage.then(|| scope.spawn(|| client.usage()));
        let networks = needs_networks.then(|| scope.spawn(|| client.json("GET", "/networks")));
        (
            containers
                .join()
                .unwrap_or_else(|_| Err("Container snapshot worker failed.".into())),
            images.map(|worker| worker.join().unwrap_or_else(|_| Err("Image snapshot worker failed.".into())))
                .unwrap_or_else(|| Err("Image snapshot was not requested.".into())),
            usage.map(|worker| worker.join().unwrap_or_else(|_| Err("Docker usage snapshot worker failed.".into())))
                .unwrap_or_else(|| Err("Docker usage snapshot was not requested.".into())),
            networks.map(|worker| worker.join().unwrap_or_else(|_| Err("Network snapshot worker failed.".into())))
                .unwrap_or_else(|| Err("Network snapshot was not requested.".into())),
        )
    });
    let volumes = match (&usage, &containers) {
        (Ok(usage), Ok(containers)) => crate::volumes::list_from_snapshot(usage, containers),
        (Err(message), _) | (_, Err(message)) => Err(message.clone()),
    };
    let networks = match (&networks, &containers) {
        (Ok(networks), Ok(containers)) => {
            crate::resources::networks_from_values(networks, containers)
        }
        (Err(error), _) | (_, Err(error)) => Err(error.clone()),
    };
    let container_list = containers
        .as_ref()
        .map(|items| normalize_containers(items))
        .map_err(Clone::clone);
    let image_list = match (&images, &containers) {
        (Ok(images), Ok(containers)) => Ok(normalize_images(images, containers)),
        (Err(message), _) | (_, Err(message)) => Err(message.clone()),
    };
    let disk_usage = match (&usage, &containers) {
        (Ok(usage), Ok(containers)) => Ok(summarize_usage(&client, usage, containers)),
        (Err(message), _) | (_, Err(message)) => Err(message.clone()),
    };
    let overview = match (&usage, &containers, &images, &disk_usage) {
        (Ok(usage), Ok(containers), Ok(images), Ok(summary)) => Ok(summarize_overview(
            &engine, containers, images, usage, summary,
        )),
        (Err(message), _, _, _) | (_, Err(message), _, _) | (_, _, Err(message), _) | (_, _, _, Err(message)) => Err(message.clone()),
    };
    let engine_status: Result<Value, String> = Ok(engine);
    DockerSnapshot { engine_status, overview, containers_list: container_list, images_list: image_list, disk_usage, volumes_list: volumes, networks_list: networks }
}
pub fn overview() -> Result<Value, String> {
    let (engine, client) = probe()?;
    let Some(client) = client else {
        return Ok(
            json!({"engine":engine,"containersRunning":null,"containersStopped":null,"images":null,"dockerBytes":null,"reclaimableBytes":null}),
        );
    };
    let (containers, images, usage_data) = std::thread::scope(|scope| {
        let containers = scope.spawn(|| client.containers());
        let images = scope.spawn(|| client.images());
        let usage = client.usage();
        (containers.join().unwrap_or_else(|_| Err("Container overview worker failed.".into())), images.join().unwrap_or_else(|_| Err("Image overview worker failed.".into())), usage)
    });
    let (containers, images, usage_data) = (containers?, images?, usage_data?);
    let summary = summarize_usage(&client, &usage_data, &containers);
    Ok(summarize_overview(
        &engine,
        &containers,
        &images,
        &usage_data,
        &summary,
    ))
}
pub(super) fn summarize_overview(
    engine: &Value,
    containers: &[Value],
    images: &[Value],
    usage_data: &Value,
    usage: &Value,
) -> Value {
    let running = containers
        .iter()
        .filter(|c| ["running", "restarting", "paused"].contains(&text(c, "State")))
        .count();
    let cache_values = array(usage_data, "BuildCache");
    let unshared_cache = if cache_values
        .iter()
        .any(|cache| cache["Shared"].as_bool().is_none())
    {
        None
    } else {
        measured_sum(
            &cache_values
                .into_iter()
                .filter(|cache| cache["Shared"].as_bool() == Some(false))
                .collect::<Vec<_>>(),
            "Size",
        )
    };
    let total = [
        usage["imagesBytes"].as_u64(),
        usage["containersBytes"].as_u64(),
        usage["volumesBytes"].as_u64(),
        unshared_cache,
    ]
    .into_iter()
    .try_fold(0u64, |sum, value| {
        value.map(|value| sum.saturating_add(value))
    });
    json!({"engine":engine,"containersRunning":running,"containersStopped":containers.len()-running,"images":images.len(),"dockerBytes":total,"reclaimableBytes":usage["reclaimableBytes"]})
}
