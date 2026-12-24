use super::*;

pub(super) fn unavailable_stats(id: &str, reason: &str) -> Value {
    json!({
        "id":id,"cpuPercent":null,"memoryUsageBytes":null,"memoryLimitBytes":null,
        "memoryPercent":null,"readAt":null,"cpuReason":reason,"memoryReason":reason,
        "cpuUsageDelta":null,"systemUsageDelta":null,"onlineCpus":null,
        "memoryRawUsageBytes":null,"memoryCacheBytes":null
    })
}

pub(super) fn stats_with_client(client: &Client, id: &str, state: Option<&str>) -> Value {
    if !matches!(state, Some("running" | "paused")) {
        let reason = if state.is_some() {
            "실행 중이거나 일시정지된 컨테이너의 사용량만 조회합니다."
        } else {
            "컨테이너가 더 이상 존재하지 않습니다."
        };
        return unavailable_stats(id, reason);
    }
    let result: Result<Value, String> = (|| {
        let bytes = client.bytes(
            "GET",
            &format!("/containers/{id}/stats?stream=false"),
            Duration::from_secs(5),
            1024 * 1024,
        )?;
        let stats: Value = serde_json::from_slice(&bytes)
            .map_err(|_| "컨테이너 사용량 응답을 읽지 못했습니다.")?;
        if stats["id"].as_str() != Some(id) {
            return Err("컨테이너 사용량 응답의 ID가 요청과 다릅니다.".into());
        }
        Ok(normalize_stats(id, &stats))
    })();
    result.unwrap_or_else(|reason| unavailable_stats(id, &reason))
}

pub(super) fn normalize_stats(id: &str, stats: &Value) -> Value {
    let timestamp = |field: &str| {
        stats[field]
            .as_str()
            .filter(|value| !value.is_empty() && value.len() <= 128 && !value.starts_with("0001-"))
    };
    let read_at = timestamp("read");
    let previous_at = timestamp("preread");
    let current = &stats["cpu_stats"];
    let previous = &stats["precpu_stats"];
    let cpu_delta = current["cpu_usage"]["total_usage"]
        .as_u64()
        .zip(previous["cpu_usage"]["total_usage"].as_u64())
        .and_then(|(current, previous)| current.checked_sub(previous));
    let system_delta = current["system_cpu_usage"]
        .as_u64()
        .zip(previous["system_cpu_usage"].as_u64())
        .and_then(|(current, previous)| {
            (previous > 0)
                .then(|| current.checked_sub(previous))
                .flatten()
        })
        .filter(|delta| *delta > 0);
    let cpus = current["online_cpus"]
        .as_u64()
        .filter(|count| *count > 0)
        .or_else(|| {
            current["cpu_usage"]["percpu_usage"]
                .as_array()
                .map(|values| values.len() as u64)
                .filter(|count| *count > 0)
        });
    let cpu_percent = cpu_delta
        .zip(system_delta)
        .zip(cpus)
        .filter(|_| read_at.is_some() && previous_at.is_some() && read_at != previous_at)
        .map(|((cpu, system), cpus)| cpu as f64 / system as f64 * cpus as f64 * 100.0)
        .filter(|percent| percent.is_finite());
    let memory = &stats["memory_stats"];
    let raw_usage = memory["usage"].as_u64();
    let cache = memory["stats"]["total_inactive_file"]
        .as_u64()
        .or_else(|| memory["stats"]["inactive_file"].as_u64());
    let usage = raw_usage
        .zip(cache)
        .and_then(|(usage, cache)| usage.checked_sub(cache));
    let limit = memory["limit"].as_u64().filter(|bytes| *bytes > 0);
    let memory_percent = usage
        .zip(limit)
        .map(|(usage, limit)| usage as f64 / limit as f64 * 100.0)
        .filter(|percent| percent.is_finite());
    let cpu_reason = cpu_percent
        .is_none()
        .then_some("CPU 사용량 계산에 필요한 두 시점의 샘플 또는 CPU 수를 확인하지 못했습니다.");
    let memory_reason = if usage.is_none() {
        Some("메모리 사용량 또는 Linux 캐시 값을 확인하지 못했습니다.")
    } else if limit.is_none() {
        Some("메모리 제한을 확인하지 못했습니다.")
    } else {
        None
    };
    json!({
        "id":id,"cpuPercent":cpu_percent,"memoryUsageBytes":usage,"memoryLimitBytes":limit,
        "memoryPercent":memory_percent,"readAt":read_at,"cpuReason":cpu_reason,"memoryReason":memory_reason,
        "cpuUsageDelta":cpu_delta,"systemUsageDelta":system_delta,"onlineCpus":cpus,
        "memoryRawUsageBytes":raw_usage,"memoryCacheBytes":cache
    })
}

pub fn container_stats(id: String) -> Result<Value, String> {
    if !container_id(&id) {
        return Err("컨테이너 ID가 올바르지 않습니다.".into());
    }
    let client = connected()?;
    let containers = client.containers()?;
    let state = containers
        .iter()
        .find(|container| text(container, "Id") == id)
        .map(|container| text(container, "State"));
    Ok(stats_with_client(&client, &id, state))
}

pub fn usage_summary() -> Result<Option<(usize, f64, u64)>, String> {
    let ids: Vec<String> = connected()?.containers()?.iter()
        .filter(|container| text(container, "State") == "running")
        .map(|container| text(container, "Id").to_owned()).take(256).collect();
    if ids.is_empty() { return Ok(Some((0, 0.0, 0))); }
    let count = ids.len();
    let metrics = containers_metrics(ids)?;
    let samples = array(&metrics, "samples");
    let cpu = samples.iter().map(|sample| sample["cpuPercent"].as_f64()).sum::<Option<f64>>();
    let memory = samples.iter().map(|sample| sample["memoryUsageBytes"].as_u64()).sum::<Option<u64>>();
    let cpus = metrics["engineCpuCount"].as_u64().unwrap_or(1).max(1) as f64;
    Ok(cpu.zip(memory).map(|(cpu, memory)| (count, cpu / cpus, memory)))
}

pub fn containers_metrics(ids: Vec<String>) -> Result<Value, String> {
    if ids.len() > 256 || ids.iter().any(|id| !container_id(id)) {
        return Err("사용량을 조회할 컨테이너 ID는 중복 없이 최대 256개까지 지정할 수 있습니다.".into());
    }
    let mut order: [u8; 256] = std::array::from_fn(|index| index as u8);
    let order = &mut order[..ids.len()];
    order.sort_unstable_by(|left, right| ids[*left as usize].cmp(&ids[*right as usize]));
    if order.windows(2).any(|pair| ids[pair[0] as usize] == ids[pair[1] as usize]) {
        return Err("사용량을 조회할 컨테이너 ID는 중복 없이 최대 256개까지 지정할 수 있습니다.".into());
    }
    let client = connected()?;
    let containers = client.containers();
    let samples = match containers {
        Err(reason) => ids.iter().map(|id| unavailable_stats(id, &reason)).collect::<Vec<_>>(),
        Ok(containers) => {
            let mut work: [u16; 256] = std::array::from_fn(|index| index as u16);
            for container in &containers {
                let id = text(container, "Id");
                if let Ok(position) = order.binary_search_by(|index| ids[*index as usize].as_str().cmp(id)) {
                    let index = order[position] as usize;
                    let state = match text(container, "State") { "running" => 2, "paused" => 3, _ => 1 };
                    work[index] = index as u16 | state << 8;
                }
            }
            let samples: [OnceLock<Value>; 256] = std::array::from_fn(|_| OnceLock::new());
            let next = std::sync::atomic::AtomicUsize::new(0);
            std::thread::scope(|scope| {
                let mut workers = [None, None, None, None];
                for worker in workers.iter_mut().take(ids.len().min(4)) {
                    *worker = Some(scope.spawn(|| {
                        loop {
                            let index = next.fetch_add(1, Ordering::Relaxed);
                            let Some(entry) = work[..ids.len()].get(index) else { break };
                            let id = &ids[(entry & 255) as usize];
                            let state = match entry >> 8 { 0 => None, 2 => Some("running"), 3 => Some("paused"), _ => Some("stopped") };
                            let _ = samples[index].set(stats_with_client(&client, id, state));
                        }
                    }));
                }
                for worker in workers.into_iter().flatten() { let _ = worker.join(); }
            });
            samples.into_iter().zip(&ids).map(|(sample, id)| sample.into_inner().unwrap_or_else(|| unavailable_stats(id, "사용량 조회 작업을 완료하지 못했습니다."))).collect()
        }
    };
    Ok(json!({"samples":samples,"engineCpuCount":client.engine_cpu_count,"memoryTotalBytes":client.memory_total_bytes,"measuredAt":now_ms()}))
}

pub(super) fn browser_endpoint(private_port: u16, public_port: u16) -> Result<String, String> {
    if matches!(
        private_port,
        1433 | 1521 | 3306 | 5432 | 5672 | 6379 | 6380 | 9042 | 11211 | 27017..=27019
    ) {
        return Err("This port is normally used by a database or messaging client. Copy the address and connect with the corresponding client instead of a browser.".into());
    }
    let program = crate::runtime::system_directory()?.join("curl.exe");
    if !program.is_file() {
        return Err(
            "Windows curl is unavailable; the port's HTTP protocol cannot be verified.".into(),
        );
    }
    let schemes = if matches!(private_port, 443 | 8443 | 9443) {
        ["https", "http"]
    } else {
        ["http", "https"]
    };
    for scheme in schemes {
        let url = format!("{scheme}://127.0.0.1:{public_port}/");
        let args: Vec<String> = [
            "--disable",
            "--silent",
            "--show-error",
            "--noproxy",
            "*",
            "--proto",
            "=http,https",
            "--http1.1",
            "--head",
            "--insecure",
            "--connect-timeout",
            "0.5",
            "--max-time",
            "1.2",
            "--max-filesize",
            "16384",
            "--output",
            "NUL",
            "--write-out",
            "%{http_code}",
            "--",
            &url,
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let output = crate::process::execute(
            &program,
            &args,
            None,
            Duration::from_millis(1500),
            16 * 1024,
        );
        if let Ok(output) = output {
            let code = std::str::from_utf8(&output.stdout)
                .ok()
                .and_then(|text| text.trim().parse::<u16>().ok());
            if output.status.success() && code.is_some_and(|code| (100..600).contains(&code)) {
                return Ok(url);
            }
        }
    }
    Err("No HTTP or HTTPS response was detected on this published port. The service may still be starting or may require a different client.".into())
}

pub fn container_open_port(
    id: String,
    private_port: u16,
    public_port: u16,
) -> Result<Value, String> {
    if !container_id(&id) || private_port == 0 || public_port == 0 {
        return Err("컨테이너 ID와 포트를 확인하세요.".into());
    }
    let container = inspect_container(&connected()?, &id)?;
    if container["State"]["Running"].as_bool() != Some(true) {
        return Err("실행 중인 컨테이너의 포트만 열 수 있습니다.".into());
    }
    let bindings = &container["NetworkSettings"]["Ports"][format!("{private_port}/tcp")];
    let verified = bindings.as_array().is_some_and(|bindings| {
        bindings.iter().any(|binding| {
            binding["HostPort"]
                .as_str()
                .and_then(|port| port.parse::<u16>().ok())
                == Some(public_port)
                && matches!(binding["HostIp"].as_str(), Some("127.0.0.1" | "0.0.0.0"))
        })
    });
    if !verified {
        return Err(
            "선택한 포트의 로컬 TCP 연결을 확인하지 못했습니다. 전체 새로고침 후 다시 시도하세요."
                .into(),
        );
    }
    let url = browser_endpoint(private_port, public_port)?;
    #[cfg(windows)]
    {
        use std::{ffi::c_void, os::windows::ffi::OsStrExt};
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn ShellExecuteW(
                window: *mut c_void,
                operation: *const u16,
                file: *const u16,
                parameters: *const u16,
                directory: *const u16,
                show: i32,
            ) -> *mut c_void;
        }
        let file: Vec<_> = std::ffi::OsStr::new(&url)
            .encode_wide()
            .chain(Some(0))
            .collect();
        let operation: Vec<_> = "open".encode_utf16().chain(Some(0)).collect();
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                operation.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
            )
        };
        if result as isize <= 32 {
            return Err(
                "기본 브라우저를 열지 못했습니다. Windows의 기본 앱 설정을 확인하세요.".into(),
            );
        }
        Ok(json!({"url":url}))
    }
    #[cfg(not(windows))]
    {
        Err("컨테이너 포트 열기는 Windows에서 지원합니다.".into())
    }
}

pub fn container_logs(id: String) -> Result<Value, String> {
    if !container_id(&id) {
        return Err("Invalid container ID".into());
    }
    let client = connected()?;
    let (inspect, body) = std::thread::scope(|scope| {
        let inspect = scope.spawn(|| client.json("GET", &format!("/containers/{id}/json")));
        let body = client.bytes("GET", &format!("/containers/{id}/logs?stdout=1&stderr=1&timestamps=1&tail=300&follow=0"), REQUEST_TIMEOUT, 4 * 1024 * 1024);
        (inspect.join().unwrap_or_else(|_| Err("Container log format worker failed.".into())), body)
    });
    let tty = inspect?["Config"]["Tty"].as_bool().ok_or("Container log format unavailable")?;
    let body = body?;
    let mut content = Vec::new();
    if tty {
        content = body;
    } else {
        let mut position = 0;
        while position < body.len() {
            if body.len() - position < 8
                || ![0, 1, 2].contains(&body[position])
                || body[position + 1..position + 4] != [0, 0, 0]
            {
                return Err("Invalid Docker log stream framing".into());
            }
            let size = u32::from_be_bytes(
                body[position + 4..position + 8]
                    .try_into()
                    .map_err(|_| "Invalid Docker log frame")?,
            ) as usize;
            position += 8;
            if body.len() - position < size {
                return Err("Incomplete Docker log frame".into());
            }
            content.extend_from_slice(&body[position..position + size]);
            position += size;
        }
    }
    let truncated = content.len() > 1024 * 1024;
    if truncated {
        content.drain(..content.len() - 1024 * 1024);
    }
    Ok(
        json!({"content":String::from_utf8_lossy(&content),"truncated":truncated,"tail":300,"follow":false}),
    )
}
