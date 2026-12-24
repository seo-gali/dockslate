use super::*;

#[test]
fn compose_build_failure_reports_the_stage_without_echoing_output() {
    for (code, stdout, stderr, expected) in [
        (1, "", "failed to solve: failed to resolve source metadata for fixture", "FROM"),
        (1, "#4 ERROR: failed to calculate checksum: fixture not found", "", "COPY"),
        (1, "", "process \"fixture\" did not complete successfully: exit code: 1", "Dockerfile 명령"),
        (1, "", "failed to dial gRPC: fixture", "빌더에 연결하지"),
        (1, "", "failed to update builder last activity time: fixture", "빌더를 준비하지"),
        (1, "", "additional privileges requested: fixture", "추가 권한"),
        (1, "", "failed to execute bake: exit status 1 fixture", "빌더 관리"),
        (124, "", "fixture", "15분"),
    ] {
        let message = build_failure(false, Some(code), stdout.as_bytes(), stderr.as_bytes());
        assert!(message.contains(expected), "{message}");
        assert!(!message.contains("fixture"));
    }
    let message = build_failure(true, Some(124), b"", b"fixture");
    assert!(message.starts_with("Compose 빌드 계획 실패"));
    assert!(message.contains("30초"));
    assert!(!message.contains("fixture"));
}

#[test]
fn compose_run_failure_uses_a_safe_reason_and_identifies_possible_partial_creation() {
    for (input, expected) in [
        ("bind: address already in use fixture", "공개 포트"),
        ("service fixture didn't complete successfully", "의존 서비스"),
    ] {
        let message = run_failure(Some(1), input.as_bytes());
        assert!(message.contains(expected));
        assert!(message.contains("컨테이너·볼륨·네트워크"));
        assert!(!message.contains("fixture"));
    }
}

#[test]
fn compose_reports_only_the_required_variable_name() {
    let stderr = "warning: fixture\nerror while interpolating services.db.environment.PASSWORD: required variable POSTGRES_PASSWORD is missing a value: help: required variable PRIVATE_TEXT is missing a value";
    assert_eq!(required_variable(stderr), Some("POSTGRES_PASSWORD"));
    assert_eq!(
        required_variable("dotenv error: required variable PRIVATE_TEXT is missing a value"),
        None
    );
}

#[test]
fn compose_inline_environment_encodes_literal_values_for_requested_keys() {
    let requested = BTreeSet::from(["DEMO".to_owned()]);
    let mut values = BTreeMap::from([("DEMO".to_owned(), r#"  ab${HOME} # '"\테스트\"#.to_owned())]);
    assert_eq!(
        String::from_utf8(inline_environment(&values, &requested).unwrap()).unwrap(),
        concat!(r#"DEMO="  ab$${HOME} # '\"\\테스트\\""#, "\n"),
    );
    assert!(inline_environment(&values, &BTreeSet::new()).is_err());
    values.insert("DEMO".into(), "first\nINJECT=second".into());
    assert!(inline_environment(&values, &requested).is_err());
}

#[test]
fn compose_pull_targets_only_missing_images_and_keeps_build_outputs_local() {
    let config = json!({
        "app": {"image":"local-app:prod", "build":{"context":"."}},
        "migrate": {"image":"local-app:prod"},
        "db": {"image":"postgres:18", "platform":"linux/amd64", "environment":{"POSTGRES_PASSWORD":"fixture-only"}},
        "worker": {"image":"redis:7"}
    });
    let services = config.as_object().unwrap();
    let mut inspected = Vec::new();
    let (local, missing) = image_availability(services, |reference| {
        inspected.push(reference.to_owned());
        Ok((reference != "postgres:18").then(|| "local-id".into()))
    })
    .unwrap();
    assert_eq!(inspected, ["local-app:prod", "postgres:18", "redis:7"]);
    assert_eq!(local.len(), 2);
    let pull = pull_services(services, &missing).unwrap();
    assert_eq!(
        json!(pull),
        json!({"db":{"image":"postgres:18","platform":"linux/amd64"}})
    );
    let build_missing = BTreeSet::from(["local-app:prod".into()]);
    assert!(pull_services(services, &build_missing)
        .unwrap_err()
        .contains("빌드 이미지"));
    let forbidden = json!({"db":{"image":"postgres:18","pull_policy":"never"}});
    assert!(pull_services(forbidden.as_object().unwrap(), &missing)
        .unwrap_err()
        .contains("pull_policy: never"));
    assert_eq!(
        image_availability(services, |_| Err("engine timeout".into())).unwrap_err(),
        "engine timeout"
    );
}

#[test]
fn compose_yaml_accepts_real_project_variables_anchors_and_literal_punctuation() {
    let source = include_bytes!("../../../scripts/fixtures/compose-standard.yaml");
    let (named, pins) = source_safe(source, Path::new(".")).unwrap();
    assert!(named && pins.is_empty());
    let source = br#"services:
  app:
image: demo:local
command: ['echo', '$VALUE', 'include secrets env_file ! C:\example']
environment: {configs: literal, extends: literal}
labels: {secrets: literal}
"#;
    assert!(!source_safe(source, Path::new(".")).unwrap().0);
}

#[test]
fn compose_yaml_checks_decoded_keys_and_merged_file_references_before_loading() {
    for source in [
        "services:\n  app:\n    image: demo:local\n    \"\\x65nv_file\": /etc/passwd\n",
        "x-base: &base {include: [https://example.invalid/project.yaml]}\n<<: *base\nservices: {app: {image: demo:local}}\n",
        "x-base: &base {extends: {file: private.yaml, service: app}}\nservices: {app: {<<: *base, image: demo:local}}\n",
        "x-services: &services {app: {credential_spec: {file: private.json}}}\nservices: {<<: *services}\n",
    ] { assert!(source_safe(source.as_bytes(), Path::new(".")).is_err()); }
    let mut expanded =
        "a: &a [value, value, value, value, value, value, value, value]\n".to_owned();
    for (current, previous) in [
        ('b', 'a'),
        ('c', 'b'),
        ('d', 'c'),
        ('e', 'd'),
        ('f', 'e'),
        ('g', 'f'),
    ] {
        expanded.push_str(&format!("{current}: &{current} [*{previous}, *{previous}, *{previous}, *{previous}, *{previous}, *{previous}, *{previous}, *{previous}]\n"));
    }
    assert!(yaml_document(expanded.as_bytes())
        .unwrap_err()
        .contains("한도"));
}

#[test]
fn compose_yaml_pins_selected_project_environment_files() {
    let root = std::env::temp_dir().join(format!(
        "dockslate-compose-env-{}-{}",
        std::process::id(),
        now_ms()
    ));
    fs::create_dir(&root).unwrap();
    fs::write(root.join("app.env"), "VALUE=fake-only\n").unwrap();
    let source = b"services:\n  app:\n    image: demo:local\n    env_file: [app.env]\n";
    let result = source_safe(source, &fs::canonicalize(&root).unwrap()).unwrap();
    assert_eq!(result.1.len(), 1);
    drop(result);
    fs::remove_file(root.join("app.env")).unwrap();
    fs::remove_dir(root).unwrap();
}

#[test]
fn compose_preserves_shared_images_resource_names_and_socket_approval() {
    let selection = Selection {
        token: "fixture".into(),
        file: PathBuf::from("compose.yaml"),
        root: PathBuf::from("."),
        _pins: Vec::new(),
        source: Vec::new(),
        env_file: None,
        project: "another-project".into(),
        env_pins: Vec::new(),
        requested_values: BTreeSet::new(),
        reference_pins: Vec::new(),
        prepared: None,
        run: None,
        built: false,
    };
    let config = json!({"name":"another-project","services":{
        "proxy":{"image":"traefik:local","command":["--providers.docker.network=custom-edge"],"volumes":[{"type":"bind","source":"/var/run/docker.sock","target":"/var/run/docker.sock","read_only":true}]},
        "app":{"image":"shared:local","environment":{"TOKEN":"fake-not-a-real-secret"},"labels":{"traefik.docker.network":"custom-edge"}},
        "migrate":{"image":"shared:local","depends_on":{"app":{"condition":"service_healthy"}}}
    },"networks":{"edge":{"name":"custom-edge"}},"volumes":{"state":{"name":"custom-state"}}});
    let result = normalize(&selection, "fake-engine", config, |_| {
        panic!("no build path expected")
    })
    .unwrap();
    assert_eq!(result.config["services"]["app"]["image"], "shared:local");
    assert_eq!(
        result.config["services"]["migrate"]["image"],
        "shared:local"
    );
    assert_eq!(result.config["networks"]["edge"]["name"], "custom-edge");
    assert_eq!(result.config["volumes"]["state"]["name"], "custom-state");
    assert_eq!(
        result.config["services"]["app"]["labels"]["traefik.docker.network"],
        "custom-edge"
    );
    assert!(result.summary["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|warning| warning.as_str().unwrap().contains("Docker API")));
    assert!(!result
        .summary
        .to_string()
        .contains("fake-not-a-real-secret"));
    let mut blocked = result.config.clone();
    blocked["services"]["app"]["privileged"] = json!(true);
    assert!(normalize(&selection, "fake-engine", blocked, |_| unreachable!()).is_err());
}

#[test]
fn compose_build_keeps_explicit_image_and_accepts_dockerignored_environment_file() {
    let root = std::env::temp_dir().join(format!(
        "dockslate-compose-test-{}-{}",
        std::process::id(),
        now_ms()
    ));
    fs::create_dir(&root).unwrap();
    fs::write(root.join("Dockerfile"), "FROM scratch\n").unwrap();
    fs::write(root.join(".env"), "IGNORED=fake-only\n").unwrap();
    fs::write(root.join(".dockerignore"), ".env\n").unwrap();
    let root = fs::canonicalize(root).unwrap();
    let selection = Selection {
        token: "fixture".into(),
        file: root.join("compose.yaml"),
        root: root.clone(),
        _pins: Vec::new(),
        source: Vec::new(),
        env_file: None,
        project: "example".into(),
        env_pins: Vec::new(),
        requested_values: BTreeSet::new(),
        reference_pins: Vec::new(),
        prepared: None,
        run: None,
        built: false,
    };
    let result = normalize(
        &selection,
        "fake-engine",
        json!({"services":{
            "app":{"image":"shared:build","build":{"context":".","dockerfile":"Dockerfile"}},
            "worker":{"image":"shared:build"}, "unnamed":{"build":{"context":"."}}
        }}),
        |path| {
            Ok(format!(
                "/fixture/{}",
                path.file_name().unwrap().to_string_lossy()
            ))
        },
    )
    .unwrap();
    assert_eq!(result.config["services"]["app"]["image"], "shared:build");
    assert_eq!(result.config["services"]["worker"]["image"], "shared:build");
    assert_eq!(
        result.config["services"]["unnamed"]["image"],
        "example-unnamed:latest"
    );
    assert!(result.has_build);
    assert!(!result.summary.to_string().contains("IGNORED"));
    fs::remove_file(root.join("Dockerfile")).unwrap();
    fs::remove_file(root.join(".env")).unwrap();
    fs::remove_file(root.join(".dockerignore")).unwrap();
    fs::remove_dir(root).unwrap();
}

#[test]
fn compose_literals_escape_once_and_public_summary_omits_values() {
    let fragments = ["", "$", "$$", "${VAR}", "'", "\"", "\\", "&", "한"];
    for first in fragments {
        for second in fragments {
            for third in fragments {
                let password = format!("fixture-password-{first}{second}{third}");
                let service = json!({
                    "image": "demo/app:latest",
                    "environment": { "PASSWORD": password },
                    "command": ["sh", "-c", "printf '%s' \"$PASSWORD\""],
                    "healthcheck": { "test": ["CMD-SHELL", "test -n \"$PASSWORD\""] }
                });
                let summary = service_summary("web", &service, Value::Null);
                assert_eq!(summary["environmentKeys"], json!(["PASSWORD"]));
                let public = summary.to_string();
                assert!(!public.contains("fixture-password"));
                assert!(!public.contains("printf"));
                assert!(!public.contains("healthcheck"));
                let mut escaped = service.clone();
                replace_compose_dollars(&mut escaped, "$", "$$");
                assert_eq!(escaped["environment"]["PASSWORD"], password.replace('$', "$$"));
                assert_eq!(escaped["command"][2], "printf '%s' \"$$PASSWORD\"");
                assert_eq!(escaped["healthcheck"]["test"][1], "test -n \"$$PASSWORD\"");
                replace_compose_dollars(&mut escaped, "$$", "$");
                assert_eq!(escaped, service);
            }
        }
    }
}
