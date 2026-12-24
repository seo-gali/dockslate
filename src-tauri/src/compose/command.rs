use super::*;

pub(super) fn system_wsl() -> Result<PathBuf, String> {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
        }
        let mut buffer = vec![0u16; 32768];
        let length =
            unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
        if length == 0 || length >= buffer.len() {
            return Err("Windows 시스템 경로를 확인할 수 없습니다.".into());
        }
        Ok(PathBuf::from(String::from_utf16_lossy(&buffer[..length])).join("wsl.exe"))
    }
    #[cfg(not(windows))]
    {
        Err("Compose 가져오기는 Windows에서 지원합니다.".into())
    }
}
pub(super) fn verify(client: &crate::docker::Client) -> Result<(), String> {
    client.transport.verify_tool_session()?;
    if text(&client.json("GET", "/info")?, "ID") != client.identity {
        return Err("엔진 ID가 변경되었습니다. 파일을 다시 선택하세요.".into());
    }
    Ok(())
}
pub(super) enum ComposeOutput {
    Completed(Vec<u8>),
    MissingVariable(String),
}

pub(super) fn required_variable(stderr: &str) -> Option<&str> {
    let name = stderr.lines().find_map(|line| {
        line.strip_prefix("error while interpolating ")?
            .split_once(": required variable ")?
            .1
            .split_once(" is missing a value")
            .map(|(name, _)| name)
    })?;
    let mut bytes = name.bytes();
    (name.len() <= 128
        && bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'))
    .then_some(name)
}

pub(super) fn inline_environment(
    values: &BTreeMap<String, String>,
    requested: &BTreeSet<String>,
) -> Result<Vec<u8>, String> {
    if values.len() > 128 {
        return Err("환경 변수가 너무 많습니다. 환경 파일을 선택하세요.".into());
    }
    let mut dotenv = String::new();
    for (name, value) in values {
        if !requested.contains(name)
            || value.is_empty()
            || value.len() > 16384
            || value.chars().any(char::is_control)
        {
            return Err("요청된 환경 변수에 비어 있지 않은 한 줄 값을 입력하거나 환경 파일을 선택하세요.".into());
        }
        dotenv.push_str(name);
        dotenv.push_str("=\"");
        for character in value.chars() {
            match character {
                '$' => dotenv.push_str("$$"),
                '\\' => dotenv.push_str("\\\\"),
                '"' => dotenv.push_str("\\\""),
                _ => dotenv.push(character),
            }
        }
        dotenv.push_str("\"\n");
    }
    if dotenv.len() > FILE_LIMIT as usize {
        return Err("환경 값이 너무 큽니다. 환경 파일을 선택하세요.".into());
    }
    Ok(dotenv.into_bytes())
}

pub(super) const CONFIG_WITH_VALUES: &str = r#"
file=$(/usr/bin/mktemp /dev/shm/dockslate-compose.XXXXXXXXXX) || exit 1
exec 3<>"$file" || { /usr/bin/rm -- "$file"; exit 1; }
/usr/bin/rm -- "$file" || exit 1
IFS= read -r size || exit 1
/usr/bin/head -c "$size" >&3 || exit 1
"$@" --env-file "/proc/$$/fd/3" config --format json --no-path-resolution
exit $?
"#;

pub(super) fn build_failure(planning: bool, code: Option<i32>, stdout: &[u8], stderr: &[u8]) -> String {
    let stdout = String::from_utf8_lossy(stdout);
    let stderr = String::from_utf8_lossy(stderr);
    let has = |phrase: &str| stderr.contains(phrase) || stdout.contains(phrase);
    let cause = if planning && code == Some(124) {
        "30초 안에 빌드 계획을 만들지 못했습니다. 전용 엔진과 기본 빌더 상태를 확인하세요."
    } else if code == Some(124) {
        "15분 안에 빌드를 완료하지 못했습니다. 빌드 기록에서 지연된 단계를 확인하세요."
    } else if has("Cannot connect to the Docker daemon")
        || has("failed to dial gRPC")
        || has("failed to list workers")
        || (has("Error response from daemon") && has("buildx_buildkit_default"))
    {
        "Buildx가 전용 엔진의 빌더에 연결하지 못했습니다. 빌더 관리에서 default 상태를 확인하고 다시 빌드하세요."
    } else if has("failed to update builder last activity time")
        || has("failed to create builder")
        || has("no builder ")
        || has("failed to get builder")
        || has("'buildx' is not a docker command")
    {
        "Buildx 빌더를 준비하지 못했습니다. 설정의 런타임 상태와 빌더 관리에서 default 상태를 확인하세요."
    } else if has("failed to resolve source metadata")
        || has("pull access denied")
        || has("failed to authorize")
        || has("toomanyrequests")
    {
        "빌드에 필요한 이미지를 레지스트리에서 가져오지 못했습니다. Dockerfile의 FROM 이미지 태그, 네트워크와 접근 권한을 확인하세요."
    } else if has("failed to read dockerfile")
        || has("unable to open Dockerfile")
        || has("unable to prepare context")
        || has("excluded by .dockerignore")
        || (has("failed to calculate checksum") && has("not found"))
    {
        "Dockerfile 또는 빌드에 필요한 파일을 읽지 못했습니다. 빌드 폴더, COPY 경로와 .dockerignore를 확인하세요."
    } else if has("additional privileges requested") {
        "빌드가 허용 범위 밖의 파일 또는 추가 권한을 요청했습니다. Dockerfile과 빌드 폴더가 선택한 프로젝트 안에 있는지 확인하세요."
    } else if has("did not complete successfully: exit code:") {
        "Dockerfile 명령이 실패했습니다. 빌드 기록에서 실패한 명령과 단계를 확인하세요."
    } else if has("buildx Docker CLI plugin not found")
        || has("compose build requires buildx")
        || has("failed to get version of buildx")
    {
        "Compose가 필요한 Buildx를 사용할 수 없습니다. 설정의 런타임 상태와 빌드의 빌더 관리를 확인하세요."
    } else if planning {
        "빌드가 시작되기 전에 실패했습니다. 전용 런타임의 Compose와 default 빌더 상태를 확인하세요."
    } else {
        "빌드 기록에서 실패한 작업의 상세를 확인하세요. 기록이 없으면 빌더 관리에서 default 빌더 상태를 확인하세요."
    };
    let code = code.map_or_else(|| "미확인".into(), |code| code.to_string());
    let stage = if planning { "빌드 계획" } else { "빌드" };
    format!("Compose {stage} 실패 (종료 코드 {code}). {cause}")
}

pub(super) fn run_failure(code: Option<i32>, stderr: &[u8]) -> String {
    let stderr = String::from_utf8_lossy(stderr);
    let cause = if code == Some(124) {
        "2분 안에 서비스를 시작하지 못했습니다. 의존 서비스가 준비되었는지 확인하세요."
    } else if stderr.contains("port is already allocated")
        || stderr.contains("address already in use")
    {
        "공개 포트가 이미 사용 중입니다. Compose의 포트와 사용 중인 서비스를 확인하세요."
    } else if stderr.contains("is unhealthy")
        || stderr.contains("dependency failed to start")
        || stderr.contains("didn't complete successfully")
        || stderr.contains("is missing dependency")
    {
        "의존 서비스가 정상 상태에 도달하지 못했거나 초기화 명령이 실패했습니다. 컨테이너 상태와 로그를 확인하세요."
    } else {
        "Docker가 서비스 생성 또는 시작 중 오류를 반환했습니다. 컨테이너에서 생성된 서비스의 상태를 확인하세요."
    };
    let code = code.map_or_else(|| "미확인".into(), |code| code.to_string());
    format!("Compose 실행 실패 (종료 코드 {code}). {cause} 생성된 컨테이너·볼륨·네트워크가 남아 있을 수 있습니다.")
}

pub(super) fn command(
    client: &crate::docker::Client,
    root: &str,
    project: &str,
    config: &[u8],
    operation: &str,
    env_file: Option<&str>,
    values: &[u8],
    extra: &[String],
) -> Result<ComposeOutput, String> {
    let mutation = !matches!(operation, "config" | "plan");
    verify(client)?;
    if mutation {
        client.transport.verify_tool_start()?;
    }
    let seconds = match operation {
        "config" | "plan" => 30,
        "build" | "pull" => 900,
        "up" => 120,
        _ => return Err("지원하지 않는 Compose 작업입니다.".into()),
    };
    let mut arguments: Vec<String> = [
        "--distribution",
        "DockSlate",
        "--user",
        "root",
        "--exec",
        "/usr/bin/timeout",
        "--signal=TERM",
        "--kill-after=5s",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    arguments.push(format!("{seconds}s"));
    arguments.extend(
        [
            "/usr/bin/env",
            "--chdir",
            root,
            "-i",
            "PATH=/usr/bin:/bin",
            "HOME=/nonexistent",
            "DOCKER_CONFIG=/nonexistent/dockslate-import",
            "COMPOSE_DISABLE_ENV_FILE=1",
            "BUILDX_BUILDER=default",
            "DOCKER_BUILDKIT=1",
        ]
        .into_iter()
        .map(String::from),
    );
    if !values.is_empty() {
        arguments.extend(
            ["/bin/sh", "-c", CONFIG_WITH_VALUES, "dockslate-compose"]
                .into_iter()
                .map(String::from),
        );
    }
    arguments.extend(
        ["/usr/bin/docker", "--host", "unix:///var/run/docker.sock"]
            .into_iter()
            .map(String::from),
    );
    if operation != "build" {
        arguments.extend(
            [
                "compose",
                "--ansi",
                "never",
                "--progress",
                "plain",
                "--env-file",
                env_file.unwrap_or("/dev/null"),
                "--project-directory",
                root,
                "--file",
                "-",
            ]
            .into_iter()
            .map(String::from),
        );
        if operation != "config" || !project.is_empty() {
            arguments.extend(["--project-name", project].into_iter().map(String::from));
        }
        for profile in extra {
            arguments.extend(["--profile".to_owned(), profile.clone()]);
        }
    }
    match operation {
        "config" if !values.is_empty() => {}
        "config" => arguments.extend(
            ["config", "--format", "json", "--no-path-resolution"]
                .into_iter()
                .map(String::from),
        ),
        "plan" => arguments.extend(
            ["build", "--builder", "default", "--print"]
                .into_iter()
                .map(String::from),
        ),
        "build" => {
            arguments.extend(
                ["buildx", "bake", "--builder", "default", "--progress", "plain", "--file", "-"]
                    .into_iter()
                    .map(String::from),
            );
            for path in extra {
                arguments.extend(["--allow".to_owned(), format!("fs.read={path}")]);
            }
        }
        "pull" => arguments.extend(
            ["pull", "--policy", "missing"]
                .into_iter()
                .map(String::from),
        ),
        "up" => arguments.extend(
            [
                "up",
                "--detach",
                "--no-build",
                "--pull",
                "never",
            ]
            .into_iter()
            .map(String::from),
        ),
        _ => unreachable!(),
    }
    let mut input = Vec::new();
    let stdin = if values.is_empty() {
        config
    } else {
        input.extend(format!("{}\n", values.len()).bytes());
        input.extend_from_slice(values);
        input.extend_from_slice(config);
        &input
    };
    let output = crate::process::execute(&system_wsl()?, &arguments, Some(stdin), Duration::from_secs(seconds + 10), OUTPUT_LIMIT)
        .map_err(|_| match operation {
            "config" => "Compose 구성을 제한 시간 안에 읽을 수 없습니다.",
            "plan" => "Compose 빌드 계획을 제한 시간 또는 출력 한도 안에 준비하지 못했습니다.",
            "build" => "Compose 빌드가 시간 또는 출력 한도를 초과했습니다. 이미지 목록에서 결과를 확인하세요.",
            "pull" => "Compose 이미지 다운로드가 시간 또는 출력 한도를 초과했습니다. 이미지 목록에서 받은 항목을 확인하세요.",
            _ => "Compose 실행이 시간 또는 출력 한도를 초과했습니다. 생성된 컨테이너·볼륨·네트워크가 남아 있을 수 있습니다.",
        }.to_owned())?;
    if !output.status.success() {
        if operation == "config" {
            if let Some(name) = required_variable(&String::from_utf8_lossy(&output.stderr)) {
                if name.starts_with("COMPOSE_") {
                    return Err(format!("필수 변수 {name}을(를) 환경 파일에 설정한 뒤 선택하세요."));
                }
                return Ok(ComposeOutput::MissingVariable(name.into()));
            }
            return Err("Compose가 구성을 읽지 못했습니다. YAML 문법과 선택한 환경 파일을 확인하세요.".into());
        }
        if operation == "pull" {
            return Err("이미지를 내려받지 못했습니다. 이미지 이름과 태그, 네트워크 및 레지스트리 접근 권한을 확인한 뒤 다시 시도하세요.".into());
        }
        if matches!(operation, "plan" | "build") {
            return Err(build_failure(operation == "plan", output.status.code(), &output.stdout, &output.stderr));
        }
        return Err(run_failure(output.status.code(), &output.stderr));
    }
    verify(client)?;
    Ok(ComposeOutput::Completed(output.stdout))
}
