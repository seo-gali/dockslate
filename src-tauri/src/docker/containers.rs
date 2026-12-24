use super::*;

pub fn containers_list() -> Result<Value, String> {
    let client = connected()?;
    Ok(normalize_containers(&client.containers()?))
}
pub(super) fn normalize_containers(containers: &[Value]) -> Value {
    let items: Vec<_> = containers.iter().map(|c| {
        let ports = array(c, "Ports").iter().map(|p| {
            let Some(private) = p["PrivatePort"].as_u64() else { return "Port unavailable".to_owned(); };
            let kind = text(p, "Type");
            if let Some(public) = p["PublicPort"].as_u64() { format!("{}:{public} → {private}/{kind}", p["IP"].as_str().unwrap_or("IP unavailable")) } else { format!("{private}/{kind}") }
        }).collect::<Vec<_>>().join(", ");
        let name = c["Names"].as_array().and_then(|names| names.first()).and_then(Value::as_str).unwrap_or("").trim_start_matches('/');
        json!({"id":c["Id"],"name":name,"image":c["Image"],"state":c["State"],"status":c["Status"],"ports":ports,"publishedPorts":array(c,"Ports").iter().filter(|p|p["PublicPort"].as_u64().is_some()).map(|p|json!({"privatePort":p["PrivatePort"],"publicPort":p["PublicPort"],"protocol":p["Type"],"ip":p["IP"]})).collect::<Vec<_>>(),"composeProject":c["Labels"]["com.docker.compose.project"].as_str()})
    }).collect();
    json!(items)
}
pub fn container_action(id: String, action: String) -> Result<Value, String> {
    let _lock = MUTATION.lock().map_err(|_| "Operation lock unavailable")?;
    if !container_id(&id)
        || !["start", "stop", "restart", "pause", "unpause", "kill"].contains(&action.as_str())
    {
        return Err("Unsupported container action or ID".into());
    }
    let client = connected()?;
    let container = client
        .containers()?
        .into_iter()
        .find(|c| text(c, "Id") == id)
        .ok_or("Container no longer exists")?;
    container_action_with_client(&client, &id, &action, text(&container, "State"))
}

pub(super) fn port_conflict(error: String) -> String {
    if error.contains("port is already allocated") || error.contains("address already in use") || error.contains("ports are not available") {
        format!("내 PC 포트가 이미 사용 중입니다. 다른 포트로 바꾸거나 해당 포트를 쓰는 프로그램을 종료해 주세요. {error}")
    } else { error }
}

pub(super) fn container_action_with_client(client: &Client, id: &str, action: &str, current_state: &str) -> Result<Value, String> {
    if action == "start" && ["running", "paused", "restarting"].contains(&current_state)
    {
        return Err("Container is already active".into());
    }
    if ["stop", "kill"].contains(&action) && !["running", "paused", "restarting"].contains(&current_state)
    {
        return Err("Container is already stopped".into());
    }
    if action == "pause" && current_state != "running" {
        return Err("실행 중인 컨테이너만 일시정지할 수 있습니다.".into());
    }
    if action == "unpause" && current_state != "paused" {
        return Err("일시정지된 컨테이너만 다시 실행할 수 있습니다.".into());
    }
    let query = if ["stop", "restart"].contains(&action) {
        "?t=10".into()
    } else {
        String::new()
    };
    client.bytes("POST", &format!("/containers/{id}/{action}{query}"), Duration::from_secs(120), BODY_LIMIT).map_err(port_conflict)?;
    if action == "kill" { std::thread::sleep(Duration::from_millis(300)); }
    let inspected = client.json("GET", &format!("/containers/{id}/json"))?;
    let state = text(&inspected["State"], "Status");
    let exit_code = inspected["State"]["ExitCode"].as_i64();
    let message = if ["start", "restart"].contains(&action) && matches!(state, "exited" | "dead") {
        format!(
            "컨테이너가 종료되었습니다. 종료 코드: {}",
            exit_code.unwrap_or(-1)
        )
    } else {
        format!(
            "{} 완료",
            match action {
                "start" => "시작",
                "stop" => "중지",
                "kill" => "강제 종료",
                "restart" => "재시작",
                "pause" => "일시정지",
                _ => "다시 진행",
            }
        )
    };
    Ok(
        json!({"message":message,"state":state,"exitCode":exit_code,"startedAt":inspected["State"]["StartedAt"],"finishedAt":inspected["State"]["FinishedAt"]}),
    )
}

pub fn containers_action(ids: Vec<String>, action: String) -> Result<Value, String> {
    if ids.is_empty() || ids.len() > 256 || ids.iter().any(|id| !container_id(id))
        || !["start", "stop", "restart", "autostart-enable", "autostart-disable"].contains(&action.as_str()) {
        return Err("시작·중지·재시작할 컨테이너 ID를 1~256개 지정하세요.".into());
    }
    let mut order: [u8; 256] = std::array::from_fn(|index| index as u8);
    let order = &mut order[..ids.len()];
    order.sort_unstable_by(|left,right| ids[*left as usize].cmp(&ids[*right as usize]));
    if order.windows(2).any(|pair| ids[pair[0] as usize] == ids[pair[1] as usize]) {
        return Err("중복된 컨테이너 ID는 한 번만 지정하세요.".into());
    }
    let _lock = MUTATION.lock().map_err(|_| "Operation lock unavailable")?;
    let client = connected()?;
    let containers = client.containers()?;
    let mut container_order: Vec<_> = (0..containers.len()).collect();
    container_order.sort_unstable_by(|left,right| text(&containers[*left],"Id").cmp(text(&containers[*right],"Id")));
    let results: [OnceLock<Value>; 256] = std::array::from_fn(|_| OnceLock::new());
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..ids.len().min(4) {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(id) = ids.get(index) else { break };
                let entry = (|| {
                    let position = container_order.binary_search_by(|position| text(&containers[*position],"Id").cmp(id.as_str())).map_err(|_| "Container no longer exists".to_string())?;
                    let container = &containers[container_order[position]];
                    let name = container["Names"].as_array().and_then(|names| names.first()).and_then(Value::as_str).unwrap_or(id).trim_start_matches('/');
                    let current_state = text(container,"State");
                    if let Some(policy) = autostart_policy(&action) {
                        crate::resources::EngineBinding::capture(&client).verify(&client)?;
                        client.transport.set_restart_policy(&client.api, id, policy)?;
                        let inspected = client.json("GET", &format!("/containers/{id}/json"))?;
                        if inspected["Id"] != *id || inspected["HostConfig"]["RestartPolicy"]["Name"] != policy {
                            return Err("컨테이너 자동 시작 설정을 확인하지 못했습니다. 다시 조회하세요.".into());
                        }
                        return Ok(json!({"id":id,"name":name,"outcome":"completed","restartPolicy":policy}));
                    }
                    let active = ["running","paused","restarting"].contains(&current_state);
                    if (action == "start" && active) || (action != "start" && !active) {
                        return Ok(json!({"id":id,"name":name,"outcome":"skipped","state":current_state}));
                    }
                    match container_action_with_client(&client,id,&action,current_state) {
                        Ok(mut result) => {
                            let failed = action != "stop" && (result["state"] == "dead" || (result["state"] == "exited" && result["exitCode"].as_i64() != Some(0)));
                            result["id"] = json!(id); result["name"] = json!(name); result["outcome"] = json!(if failed {"failed"} else {"completed"});
                            if failed {result["error"] = result["message"].clone();}
                            Ok(result)
                        }
                        Err(error) => Ok(json!({"id":id,"name":name,"outcome":"failed","error":error})),
                    }
                })().unwrap_or_else(|error:String| json!({"id":id,"name":id,"outcome":"failed","error":error}));
                let _ = results[index].set(entry);
            });
        }
    });
    let results: Vec<_> = results.into_iter().take(ids.len()).enumerate().map(|(index,result)| result.into_inner().unwrap_or_else(|| json!({"id":ids[index],"name":ids[index],"outcome":"failed","error":"컨테이너 작업 결과를 확인할 수 없습니다."}))).collect();
    Ok(json!({"results":results}))
}

pub(super) fn project_dependencies(container: &Value) -> Result<Vec<(&str, &str)>, String> {
    text(&container["Labels"], "com.docker.compose.depends_on").split(',')
        .filter(|entry| !entry.is_empty()).map(|entry| {
            let mut parts = entry.split(':');
            let service = parts.next().unwrap_or("");
            let condition = parts.next().unwrap_or("service_started");
            if service.is_empty() || !["service_started", "service_healthy", "service_completed_successfully"].contains(&condition) {
                return Err("Compose 의존 조건을 확인하지 못했습니다. 원본 Compose 파일에서 실행하세요.".into());
            }
            Ok((service, condition))
        }).collect()
}

pub(super) fn project_order(containers: &[Value]) -> Result<Vec<usize>, String> {
    let mut service_counts = HashMap::new();
    for container in containers {
        let service = text(&container["Labels"], "com.docker.compose.service");
        *service_counts.entry(service).or_insert(0usize) += 1;
    }

    let mut dependents: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut remaining = vec![0; containers.len()];
    let mut ready = BTreeSet::new();
    for (index, container) in containers.iter().enumerate() {
        for (service, _) in project_dependencies(container)? {
            if !service_counts.contains_key(service) {
                return Err(format!("Compose 의존 서비스 {service}의 컨테이너가 없습니다. 원본 Compose 파일에서 실행하세요."));
            }
            dependents.entry(service).or_default().push(index);
            remaining[index] += 1;
        }
        if remaining[index] == 0 { ready.insert(index); }
    }

    let mut order = Vec::with_capacity(containers.len());
    while let Some(index) = ready.pop_first() {
        order.push(index);
        let service = text(&containers[index]["Labels"], "com.docker.compose.service");
        let count = service_counts.get_mut(service).unwrap();
        *count -= 1;
        if *count != 0 { continue; }
        for dependent in dependents.remove(service).into_iter().flatten() {
            remaining[dependent] -= 1;
            if remaining[dependent] == 0 { ready.insert(dependent); }
        }
    }
    if order.len() != containers.len() {
        return Err("Compose 의존 순서에 순환 참조가 있습니다.".into());
    }
    Ok(order)
}

pub(super) fn project_steps(order: &[usize], mut run: impl FnMut(usize) -> Result<Value, String>) -> Vec<(usize, Result<Value, String>)> {
    let mut failed = false;
    order.iter().map(|index| {
        let result = if failed { Err("앞선 프로젝트 작업이 실패하여 실행하지 않았습니다. 상태를 확인한 뒤 다시 시도하세요.".into()) } else { run(*index) };
        failed |= result.is_err();
        (*index, result)
    }).collect()
}

pub(super) fn dependency_wait_budget(container: &Value, condition: &str) -> Duration {
    if condition != "service_healthy" { return Duration::from_secs(1800); }
    let health = &container["Config"]["Healthcheck"];
    let nanos = |key: &str, default| Duration::from_nanos(health[key].as_u64().filter(|value| *value > 0).unwrap_or(default));
    let retries = health["Retries"].as_u64().unwrap_or(3).clamp(1, u32::MAX as u64) as u32;
    nanos("StartPeriod", 0).saturating_add(nanos("Interval", 30_000_000_000).saturating_add(nanos("Timeout", 30_000_000_000)).saturating_mul(retries))
        .clamp(Duration::from_secs(120), Duration::from_secs(1800))
}
pub(super) fn wait_project_dependency(client: &Client, id: &str, condition: &str) -> Result<(), String> {
    let mut inspected = client.json("GET", &format!("/containers/{id}/json"))?;
    let deadline = std::time::Instant::now() + dependency_wait_budget(&inspected, condition);
    loop {
        let state = &inspected["State"];
        let ready = match condition {
            "service_healthy" => state["Health"]["Status"] == "healthy",
            "service_completed_successfully" => state["Status"] == "exited" && state["ExitCode"] == 0,
            _ => state["Status"] == "running",
        };
        if ready { return Ok(()); }
        let terminal = state["Status"] == "dead" || state["Status"] == "exited" || (condition == "service_healthy" && state["Health"]["Status"] == "unhealthy");
        if terminal || condition == "service_started" || (condition == "service_healthy" && state["Health"].is_null()) || std::time::Instant::now() >= deadline {
            return Err(format!("의존 컨테이너 {id}의 {condition} 조건이 충족되지 않았습니다. 후속 서비스를 시작하지 않습니다."));
        }
        std::thread::sleep(Duration::from_millis(500));
        inspected = client.json("GET", &format!("/containers/{id}/json"))?;
    }
}

pub fn container_project_action(project: String, action: String) -> Result<Value, String> {
    if project.is_empty() || project.len() > 256 || project.chars().any(char::is_control) || !["start", "stop", "restart"].contains(&action.as_str()) {
        return Err("Compose 프로젝트와 시작·중지·재시작 작업을 지정하세요.".into());
    }
    let _lock = MUTATION.lock().map_err(|_| "Operation lock unavailable")?;
    let client = connected()?;
    let containers: Vec<_> = client.containers()?.into_iter().filter(|container| {
        text(&container["Labels"], "com.docker.compose.project") == project && !text(&container["Labels"], "com.docker.compose.oneoff").eq_ignore_ascii_case("true")
    }).collect();
    if containers.is_empty() || containers.len() > 256 || containers.iter().any(|container| !container_id(text(container, "Id"))) {
        return Err("프로젝트의 컨테이너를 1~256개 확인할 수 있어야 합니다.".into());
    }
    let mut order = project_order(&containers)?;
    let binding = crate::resources::EngineBinding::capture(&client);
    let mut results = Vec::new();
    let phases: &[&str] = match action.as_str() { "restart" => &["stop", "start"], "stop" => &["stop"], _ => &["start"] };
    for phase in phases {
        if *phase == "stop" { order.reverse(); }
        results = project_steps(&order, |index| {
            binding.verify(&client)?;
            let container = &containers[index];
            let id = text(container, "Id");
            if *phase == "start" {
                for (service, condition) in project_dependencies(container)? {
                    for dependency in containers.iter().filter(|candidate| text(&candidate["Labels"], "com.docker.compose.service") == service) {
                        wait_project_dependency(&client, text(dependency, "Id"), condition)?;
                    }
                }
            }
            let inspected = client.json("GET", &format!("/containers/{id}/json"))?;
            let state = text(&inspected["State"], "Status");
            let active = ["running", "paused", "restarting"].contains(&state);
            if (*phase == "start" && active) || (*phase == "stop" && !active) {
                return Ok(json!({"outcome":"skipped","state":state}));
            }
            let mut result = container_action_with_client(&client, id, phase, state)?;
            if *phase == "start" && (result["state"] == "dead" || (result["state"] == "exited" && result["exitCode"] != 0)) {
                return Err(text(&result, "message").into());
            }
            result["outcome"] = json!("completed");
            Ok(result)
        });
        if *phase == "stop" { order.reverse(); }
        if results.iter().any(|(_, result)| result.is_err()) { break; }
    }
    Ok(json!({"results":results.into_iter().map(|(index,result)| {
        let container = &containers[index];
        let mut result = result.unwrap_or_else(|error| json!({"outcome":"failed","error":error}));
        result["id"] = container["Id"].clone();
        result["name"] = json!(container["Names"].as_array().and_then(|names| names.first()).and_then(Value::as_str).unwrap_or(text(container,"Id")).trim_start_matches('/'));
        result
    }).collect::<Vec<_>>()}))
}

#[cfg(test)]
mod container_project_security_tests {
    use super::*;
    fn service(name: &str, dependencies: &str) -> Value {
        json!({"Labels":{"com.docker.compose.service":name,"com.docker.compose.depends_on":dependencies}})
    }
    #[test]
    fn project_health_wait_respects_start_period_and_bounds_slow_jobs() {
        let container = json!({"Config":{"Healthcheck":{"StartPeriod":600_000_000_000u64,"Interval":10_000_000_000u64,"Timeout":5_000_000_000u64,"Retries":4}}});
        assert_eq!(dependency_wait_budget(&container,"service_healthy"),Duration::from_secs(660));
        assert_eq!(dependency_wait_budget(&json!({}),"service_healthy"),Duration::from_secs(180));
        let extreme = json!({"Config":{"Healthcheck":{"StartPeriod":u64::MAX,"Retries":u64::MAX}}});
        assert_eq!(dependency_wait_budget(&extreme,"service_healthy"),Duration::from_secs(1800));
        assert_eq!(dependency_wait_budget(&container,"service_completed_successfully"),Duration::from_secs(1800));
    }
    #[test]
    fn project_dependencies_order_replicas_and_reject_cycles_or_missing_services() {
        let containers = vec![service("web", "db:service_healthy:false"), service("db", ""), service("db", "")];
        assert_eq!(project_order(&containers).unwrap(), vec![1,2,0]);
        assert_eq!(project_order(&containers).unwrap().into_iter().rev().collect::<Vec<_>>(), vec![0,2,1]);
        assert!(project_order(&[service("web","db"),service("db","web")]).is_err());
        assert!(project_order(&[service("web","missing")]).is_err());
        assert!(project_order(&[service("web","db:unsupported"),service("db","")]).is_err());
    }
    #[test]
    fn project_order_matches_the_first_valid_order_for_every_three_service_graph() {
        let services = ["app", "db", "migrate"];
        let orders = [[0,1,2], [0,2,1], [1,0,2], [1,2,0], [2,0,1], [2,1,0]];
        for graph in 0..512 {
            let depends_on = |dependent, dependency| graph & (1 << (dependent * 3 + dependency)) != 0;
            let containers: Vec<_> = services.iter().enumerate().map(|(index, name)| {
                let dependencies = (0..services.len()).filter(|other| depends_on(index, *other))
                    .map(|other| services[other]).collect::<Vec<_>>().join(",");
                service(name, &dependencies)
            }).collect();
            let expected = orders.iter().find(|order| {
                (0..services.len()).all(|dependent| (0..services.len()).all(|dependency| {
                    !depends_on(dependent, dependency) ||
                        order.iter().position(|index| *index == dependency)
                            < order.iter().position(|index| *index == dependent)
                }))
            });
            assert_eq!(project_order(&containers).ok().as_deref(), expected.map(|order| order.as_slice()), "graph {graph}");
        }
    }
    #[test]
    fn failed_project_step_never_runs_a_following_dependency_or_service() {
        for length in 0..=16 {
            let order: Vec<_> = (0..length).rev().collect();
            for failure in 0..=length {
                let mut called = Vec::new();
                let results = project_steps(&order, |index| {
                    let position = called.len();
                    called.push(index);
                    if position == failure { Err("start failed".into()) } else { Ok(Value::Null) }
                });
                assert_eq!(called, order[..length.min(failure + 1)]);
                assert_eq!(results.len(), order.len());
                for (position, (index, result)) in results.iter().enumerate() {
                    assert_eq!(*index, order[position]);
                    assert_eq!(result.is_ok(), position < failure);
                    if position > failure {
                        assert!(result.as_ref().unwrap_err().contains("실행하지 않았습니다"));
                    }
                }
            }
        }
    }
}

pub(super) fn autostart_policy(action: &str) -> Option<&'static str> {
    match action { "autostart-enable" => Some("always"), "autostart-disable" => Some("no"), _ => None }
}

#[cfg(test)]
mod startup_security_tests {
    use super::*;
    #[test]
    fn autostart_and_deletion_are_explicit_and_reject_unknown_states() {
        assert_eq!(autostart_policy("autostart-enable"), Some("always"));
        assert_eq!(autostart_policy("autostart-disable"), Some("no"));
        assert_eq!(autostart_policy("start"), None);
        assert_eq!(autostart_policy("arbitrary"), None);
        let containers = vec![json!({"Id":"stopped","State":"exited"}),json!({"Id":"active","State":"running"}),json!({"Id":"unknown"})];
        assert!(container_deletion_error(&containers, "stopped").is_none());
        for id in ["active","unknown","missing"] { assert!(container_deletion_error(&containers,id).is_some()); }
    }
}
