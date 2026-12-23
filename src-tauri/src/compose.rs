use crate::{
    docker::text,
    resources::{encode, now_ms},
};
use serde_json::{json, Map, Value};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs::{self, File},
    io::Read,
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant, UNIX_EPOCH},
};

const FILE_LIMIT: u64 = 1024 * 1024;
const OUTPUT_LIMIT: usize = 2 * 1024 * 1024;
const CONTEXT_FILES: usize = 20_000;
const CONTEXT_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const SOURCE_LABEL: &str = "io.dockslate.compose.source";
static ACTIVE: AtomicBool = AtomicBool::new(false);
static STORE: OnceLock<Mutex<Option<Selection>>> = OnceLock::new();
static JOB: OnceLock<Mutex<Option<Value>>> = OnceLock::new();

struct Selection {
    token: String,
    file: PathBuf,
    root: PathBuf,
    _pins: Vec<File>,
    source: Vec<u8>,
    env_file: Option<PathBuf>,
    env_pins: Vec<File>,
    requested_values: BTreeSet<String>,
    reference_pins: Vec<File>,
    project: String,
    prepared: Option<Prepared>,
    run: Option<RunPreview>,
    built: bool,
}
#[derive(Clone)]
struct Prepared {
    _folder_pins: std::sync::Arc<Vec<File>>,
    engine_id: String,
    source_id: String,
    config: Value,
    summary: Value,
    contexts: Vec<PathBuf>,
    fingerprint: String,
    has_build: bool,
}
struct RunPreview {
    token: String,
    created: Instant,
    config: Value,
    images: Vec<(String, String)>,
    image_ids: Vec<String>,
    existing: ExistingProject,
}
#[derive(Default, PartialEq)]
struct ExistingProject {
    containers: BTreeSet<String>,
    resources: BTreeMap<(String, String), Value>,
}
fn store() -> &'static Mutex<Option<Selection>> {
    STORE.get_or_init(|| Mutex::new(None))
}
fn jobs() -> &'static Mutex<Option<Value>> {
    JOB.get_or_init(|| Mutex::new(None))
}
pub fn is_busy() -> bool {
    ACTIVE.load(Ordering::Acquire)
}
fn token() -> Result<String, String> {
    #[cfg(windows)]
    {
        #[link(name = "bcrypt")]
        unsafe extern "system" {
            fn BCryptGenRandom(
                provider: *mut std::ffi::c_void,
                bytes: *mut u8,
                length: u32,
                flags: u32,
            ) -> i32;
        }
        let mut bytes = [0u8; 16];
        if unsafe { BCryptGenRandom(std::ptr::null_mut(), bytes.as_mut_ptr(), 16, 2) } < 0 {
            return Err("가져오기 승인 토큰을 만들 수 없습니다.".into());
        }
        Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
    }
    #[cfg(not(windows))]
    {
        Err("파일 가져오기는 Windows에서 지원합니다.".into())
    }
}
fn plain(path: &Path) -> Result<(), String> {
    for ancestor in path.ancestors() {
        let metadata =
            fs::symlink_metadata(ancestor).map_err(|_| "선택한 경로에 접근할 수 없습니다.")?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 {
                return Err("링크 또는 재분석 지점이 있는 경로는 가져올 수 없습니다.".into());
            }
        }
        if metadata.file_type().is_symlink() {
            return Err("링크가 있는 경로는 가져올 수 없습니다.".into());
        }
    }
    Ok(())
}
fn pin(path: &Path, directory: bool) -> Result<File, String> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .access_mode(0x80)
            .share_mode(if directory { 3 } else { 1 })
            .custom_flags(if directory { 0x02200000 } else { 0x00200000 })
            .open(path)
            .map_err(|_| {
                "가져올 파일 또는 폴더를 고정할 수 없습니다. 편집 작업을 마친 뒤 다시 선택하세요."
                    .into()
            })
    }
    #[cfg(not(windows))]
    {
        let _ = directory;
        File::open(path).map_err(|_| "파일을 열 수 없습니다.".into())
    }
}
fn display(path: &Path) -> Result<String, String> {
    Ok(path
        .to_str()
        .ok_or("파일 경로 인코딩을 확인할 수 없습니다.")?
        .strip_prefix("\\\\?\\")
        .unwrap_or(path.to_str().unwrap_or(""))
        .into())
}
fn local_drive(value: &str) -> Result<(), String> {
    let bytes = value.as_bytes();
    if bytes.len() < 4
        || bytes.len() > 32760
        || !bytes[0].is_ascii_alphabetic()
        || bytes[1] != b':'
        || ![b'\\', b'/'].contains(&bytes[2])
        || value[2..].contains(':')
        || value.chars().any(char::is_control)
    {
        return Err("Windows 로컬 드라이브의 파일을 선택하세요.".into());
    }
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetDriveTypeW(root: *const u16) -> u32;
        }
        let root: Vec<u16> = format!("{}:\\", bytes[0] as char)
            .encode_utf16()
            .chain(Some(0))
            .collect();
        if !matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3) {
            return Err("네트워크 드라이브의 파일은 지원하지 않습니다.".into());
        }
    }
    Ok(())
}
fn selected_path(value: &str) -> Result<(PathBuf, PathBuf, Vec<File>, Vec<u8>), String> {
    local_drive(value)?;
    let original = PathBuf::from(value);
    plain(&original)?;
    let file = fs::canonicalize(&original).map_err(|_| "선택한 파일을 찾을 수 없습니다.")?;
    let root = file
        .parent()
        .filter(|parent| parent.parent().is_some())
        .ok_or("드라이브 루트 대신 프로젝트 폴더 안의 파일을 선택하세요.")?
        .to_owned();
    let mut pins = Vec::new();
    for ancestor in root.ancestors() {
        pins.push(pin(ancestor, true)?);
    }
    pins.push(pin(&file, false)?);
    plain(&file)?;
    let metadata = fs::metadata(&file).map_err(|_| "선택한 파일 정보를 읽을 수 없습니다.")?;
    if !metadata.is_file() || metadata.len() > FILE_LIMIT {
        return Err("1 MiB 이하의 일반 텍스트 파일을 선택하세요.".into());
    }
    let mut source = Vec::new();
    File::open(&file)
        .map_err(|_| "선택한 파일을 읽을 수 없습니다.")?
        .take(FILE_LIMIT + 1)
        .read_to_end(&mut source)
        .map_err(|_| "선택한 파일을 읽을 수 없습니다.")?;
    if source.len() as u64 > FILE_LIMIT
        || source.contains(&0)
        || std::str::from_utf8(&source).is_err()
    {
        return Err("UTF-8 텍스트 파일만 가져올 수 있습니다 (최대 1 MiB).".into());
    }
    Ok((file, root, pins, source))
}
pub fn pick_file(kind: String) -> Result<Value, String> {
    if !matches!(kind.as_str(), "dockerfile" | "compose") {
        return Err("지원하지 않는 파일 종류입니다.".into());
    }
    if is_busy() {
        return Err("가져오기 작업이 진행 중입니다.".into());
    }
    #[cfg(windows)]
    let path = picker::pick(&kind, None)?;
    #[cfg(not(windows))]
    let path: Option<String> = None;
    let Some(path) = path else {
        return Ok(json!({"token":null,"path":null,"kind":kind}));
    };
    let (file, root, pins, source) = selected_path(&path)?;
    if kind == "compose"
        && !file.extension().is_some_and(|extension| {
            extension.eq_ignore_ascii_case("yml") || extension.eq_ignore_ascii_case("yaml")
        })
    {
        return Err("Compose .yaml 또는 .yml 파일을 선택하세요.".into());
    }
    let id = token()?;
    let mut result = json!({"token":id,"kind":kind,"path":display(&file)?,"contextPath":display(&root)?,"dockerfile":file.file_name().and_then(|name| name.to_str())});
    if kind == "compose" {
        result["profiles"] = json!(profile_names(&yaml_document(&source)?));
        let mut guard = store()
            .lock()
            .map_err(|_| "가져오기 상태를 저장할 수 없습니다.")?;
        if is_busy() {
            return Err("가져오기 작업이 진행 중입니다.".into());
        }
        *guard = Some(Selection {
            project: format!("dockslate-import-{}", &source_id(&file)?[..32]),
            token: id,
            file,
            root,
            _pins: pins,
            source,
            env_file: None,
            env_pins: Vec::new(),
            requested_values: BTreeSet::new(),
            reference_pins: Vec::new(),
            prepared: None,
            run: None,
            built: false,
        });
    }
    Ok(result)
}
fn selected<'a>(guard: &'a mut Option<Selection>, id: &str) -> Result<&'a mut Selection, String> {
    guard
        .as_mut()
        .filter(|value| value.token == id)
        .ok_or_else(|| "파일 선택이 만료되었습니다. 파일을 다시 선택하세요.".into())
}
pub fn pick_env_file(id: String) -> Result<Value, String> {
    if is_busy() {
        return Err("가져오기 작업이 진행 중입니다.".into());
    }
    #[cfg(windows)]
    let path = {
        let directory = {
            let mut guard = store()
                .lock()
                .map_err(|_| "가져오기 상태에 접근할 수 없습니다.")?;
            display(&selected(&mut guard, &id)?.root)?
        };
        picker::pick("environment", Some(directory))?
    };
    #[cfg(not(windows))]
    let path: Option<String> = None;
    let Some(path) = path else {
        return Ok(json!({"path":null}));
    };
    let (file, _, pins, _) = selected_path(&path)?;
    let mut guard = store()
        .lock()
        .map_err(|_| "가져오기 상태에 접근할 수 없습니다.")?;
    if is_busy() {
        return Err("가져오기 작업이 진행 중입니다.".into());
    }
    let selection = selected(&mut guard, &id)?;
    selection.env_file = Some(file.clone());
    selection.env_pins = pins;
    selection.requested_values.clear();
    selection.reference_pins.clear();
    selection.prepared = None;
    selection.run = None;
    selection.built = false;
    Ok(json!({"path":display(&file)?}))
}
fn yaml_document(source: &[u8]) -> Result<yaml_rust2::Yaml, String> {
    use yaml_rust2::parser::{Event, Parser};
    let source = std::str::from_utf8(source).map_err(|_| "UTF-8 Compose 파일을 선택하세요.")?;
    let mut parser = Parser::new_from_str(source);
    let mut anchors = std::collections::HashMap::<usize, usize>::new();
    let mut stack = vec![(0, 0usize)];
    for _ in 0..100_000 {
        let (event, _) = parser
            .next_token()
            .map_err(|_| "Compose YAML 문법을 확인하세요.")?;
        let (anchor, weight) = match event {
            Event::SequenceStart(anchor, _) | Event::MappingStart(anchor, _) => {
                if stack.len() >= 64 {
                    return Err("Compose YAML 중첩 한도(64)를 초과했습니다.".into());
                }
                stack.push((anchor, 128));
                continue;
            }
            Event::SequenceEnd | Event::MappingEnd => {
                stack.pop().ok_or("Compose YAML 구성을 확인하세요.")?
            }
            Event::Scalar(ref value, _, anchor, _) => (anchor, value.len() + 128),
            Event::Alias(anchor) => (
                0,
                *anchors
                    .get(&anchor)
                    .ok_or("Compose YAML 별칭을 확인하세요.")?,
            ),
            Event::StreamEnd => {
                let mut documents = yaml_rust2::YamlLoader::load_from_str(source)
                    .map_err(|_| "Compose YAML 문법을 확인하세요.")?;
                if documents.len() != 1 || !documents[0].is_hash() {
                    return Err("Compose 파일에는 하나의 설정 객체가 필요합니다.".into());
                }
                return Ok(documents.remove(0));
            }
            _ => continue,
        };
        if anchor != 0 {
            anchors.insert(anchor, weight);
        }
        let parent = stack.last_mut().ok_or("Compose YAML 구성을 확인하세요.")?;
        parent.1 = parent
            .1
            .checked_add(weight)
            .filter(|size| *size <= 8 * 1024 * 1024)
            .ok_or("Compose YAML 별칭 확장 한도를 초과했습니다.")?;
    }
    Err("Compose YAML 항목 한도(100,000)를 초과했습니다.".into())
}
fn yaml_value<'a>(value: &'a yaml_rust2::Yaml, key: &str) -> Option<&'a yaml_rust2::Yaml> {
    use yaml_rust2::Yaml;
    if let Some(values) = value.as_vec() {
        return values.iter().find_map(|value| yaml_value(value, key));
    }
    let map = value.as_hash()?;
    map.get(&Yaml::String(key.into())).or_else(|| {
        map.get(&Yaml::String("<<".into()))
            .and_then(|value| yaml_value(value, key))
    })
}
fn profile_names(document: &yaml_rust2::Yaml) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut pending = Vec::from_iter(yaml_value(document, "services"));
    while let Some(group) = pending.pop() {
        if let Some(list) = group.as_vec() {
            pending.extend(list);
        }
        for (key, service) in group.as_hash().into_iter().flatten() {
            if key.as_str() == Some("<<") {
                pending.push(service);
            } else if let Some(profiles) = yaml_value(service, "profiles").and_then(|v| v.as_vec()) {
                for name in profiles.iter().filter_map(|v| v.as_str()).filter(|v| valid_name(v)) {
                    names.insert(name.to_owned());
                }
            }
        }
    }
    names
}
fn source_safe(source: &[u8], root: &Path) -> Result<(bool, Vec<File>), String> {
    use yaml_rust2::Yaml;
    let document = yaml_document(source)?;
    for key in ["include", "secrets", "configs"] {
        if yaml_value(&document, key).is_some_and(|value| !value.is_null()) {
            return Err(format!(
                "Compose의 {key} 파일 참조는 아직 지원하지 않습니다. 해당 참조는 읽지 않았습니다."
            ));
        }
    }
    let mut pins = Vec::new();
    let mut services = vec![yaml_value(&document, "services").ok_or("Compose 서비스가 없습니다.")?];
    while let Some(group) = services.pop() {
        if let Some(values) = group.as_vec() {
            services.extend(values);
            continue;
        }
        for (name, service) in group.as_hash().ok_or("Compose 서비스 형식을 확인하세요.")?
        {
            if name.as_str() == Some("<<") {
                services.push(service);
                continue;
            }
            for key in ["extends", "credential_spec"] {
                if yaml_value(service, key).is_some_and(|value| !value.is_null()) {
                    return Err(format!("서비스의 {key} 참조는 아직 지원하지 않습니다. 해당 참조는 읽지 않았습니다."));
                }
            }
            for key in ["env_file", "label_file"] {
                let Some(value) = yaml_value(service, key) else {
                    continue;
                };
                let files = value
                    .as_vec()
                    .map(Vec::as_slice)
                    .unwrap_or(std::slice::from_ref(value));
                for file in files {
                    let path = file
                        .as_str()
                        .or_else(|| yaml_value(file, "path").and_then(Yaml::as_str))
                        .ok_or_else(|| format!("{key} 경로를 확인하세요."))?;
                    if path.contains('$') {
                        return Err(format!("{key}의 파일 경로에는 변수를 사용할 수 없습니다. 환경 변수 값의 치환은 지원합니다."));
                    }
                    let file = relative(root, path)?;
                    let metadata =
                        fs::metadata(&file).map_err(|_| "참조 파일 정보를 읽을 수 없습니다.")?;
                    if !metadata.is_file() || metadata.len() > FILE_LIMIT {
                        return Err("참조 설정 파일은 1 MiB 이하의 일반 파일이어야 합니다.".into());
                    }
                    pins.push(pin(&file, false)?);
                }
            }
        }
    }
    Ok((
        yaml_value(&document, "name").is_some_and(|value| !value.is_null()),
        pins,
    ))
}
fn system_wsl() -> Result<PathBuf, String> {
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
fn verify(client: &crate::docker::Client) -> Result<(), String> {
    client.transport.verify_tool_session()?;
    if text(&client.json("GET", "/info")?, "ID") != client.identity {
        return Err("엔진 ID가 변경되었습니다. 파일을 다시 선택하세요.".into());
    }
    Ok(())
}
enum ComposeOutput {
    Completed(Vec<u8>),
    MissingVariable(String),
}

fn required_variable(stderr: &str) -> Option<&str> {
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

fn inline_environment(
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

const CONFIG_WITH_VALUES: &str = r#"
file=$(/usr/bin/mktemp /dev/shm/dockslate-compose.XXXXXXXXXX) || exit 1
exec 3<>"$file" || { /usr/bin/rm -- "$file"; exit 1; }
/usr/bin/rm -- "$file" || exit 1
IFS= read -r size || exit 1
/usr/bin/head -c "$size" >&3 || exit 1
"$@" --env-file "/proc/$$/fd/3" config --format json --no-path-resolution
exit $?
"#;

fn build_failure(planning: bool, code: Option<i32>, stdout: &[u8], stderr: &[u8]) -> String {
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

fn run_failure(code: Option<i32>, stderr: &[u8]) -> String {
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

fn command(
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
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 63
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}
fn keys(value: &Value, allowed: &[&str], location: &str) -> Result<(), String> {
    let object = value
        .as_object()
        .ok_or_else(|| format!("{location} 형식을 확인하세요."))?;
    if let Some(key) = object
        .keys()
        .find(|key| !key.starts_with("x-") && !allowed.contains(&key.as_str()))
    {
        return Err(format!(
            "{location}의 {key} 옵션은 가져오기에서 지원하지 않습니다."
        ));
    }
    Ok(())
}
fn source_id(path: &Path) -> Result<String, String> {
    crate::builds::content_sha256(display(path)?.as_bytes())
}

fn labels(value: &mut Value, source: &str) -> Result<(), String> {
    if value.is_null() {
        *value = json!({});
    }
    let labels = value
        .as_object_mut()
        .ok_or("라벨 형식이 올바르지 않습니다.")?;
    if labels
        .keys()
        .any(|key| key.starts_with("com.docker.compose.") || key.starts_with("io.dockslate."))
    {
        return Err("Compose 또는 DockSlate 소유권 라벨은 직접 지정할 수 없습니다.".into());
    }
    labels.insert(SOURCE_LABEL.into(), json!(source));
    Ok(())
}
fn relative(root: &Path, path: &str) -> Result<PathBuf, String> {
    if path.is_empty()
        || path.len() > 2048
        || path.contains([':', '\\'])
        || path.chars().any(char::is_control)
        || path.starts_with('/')
        || Path::new(path).components().any(|part| {
            matches!(
                part,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(format!("{path} 경로를 읽을 수 없습니다. 선택한 Compose 폴더 안의 상대 경로로 지정해 주세요."));
    }
    let path = root.join(path);
    plain(&path)?;
    let path = fs::canonicalize(path).map_err(|_| "Compose가 참조하는 경로를 찾을 수 없습니다.")?;
    if !path.starts_with(root) {
        return Err("선택한 Compose 폴더 밖을 가리키는 경로입니다.".into());
    }
    Ok(path)
}
#[derive(Default)]
struct ApprovedFolders {
    paths: BTreeMap<PathBuf, PathBuf>,
    pins: Vec<File>,
}

impl ApprovedFolders {
    fn resolve(&mut self, root: &Path, mount: &Value, service: &str) -> Result<PathBuf, String> {
        let source = text(mount, "source");
        if !source.contains([':', '\\']) && !source.starts_with('/')
            && !source.split('/').any(|part| part == "..")
        {
            return relative(root, source);
        }
        if mount["read_only"] != true {
            return Err("프로젝트 밖 폴더는 읽기 전용으로만 연결할 수 있습니다. read_only: true 또는 :ro를 지정하세요.".into());
        }
        self.external(root, source, format!("{service} 서비스에 읽기 전용으로 연결할 외부 폴더를 선택하세요."))
    }

    fn build_path(&mut self, base: &Path, path: &str, directory: bool, service: &str) -> Result<PathBuf, String> {
        if path.is_empty() || path.len() > 2048 || path.chars().any(char::is_control) {
            return Err("빌드 경로를 확인해 주세요.".into());
        }
        if !path.contains([':', '\\']) && !path.starts_with('/') && !path.split('/').any(|part| part == "..") {
            return relative(base, path);
        }
        let expected = windows_target(base, path)?;
        let folder = if directory { expected.as_path() } else { expected.parent().ok_or("Dockerfile 경로를 확인해 주세요.")? };
        let base = PathBuf::from(display(base)?);
        let inside = folder.starts_with(&base) || self.paths.keys().any(|approved| folder.starts_with(approved));
        if !inside {
            let shown = folder.display();
            self.external(&base, &folder.to_string_lossy(), format!("{service} 서비스를 빌드할 때 읽을 폴더를 선택하세요: {shown}"))?;
        }
        plain(&expected)?;
        fs::canonicalize(&expected).map_err(|_| format!("빌드 경로를 찾을 수 없습니다: {}", expected.display()))
    }

    fn external(&mut self, root: &Path, source: &str, prompt: String) -> Result<PathBuf, String> {
        let expected = windows_target(root, source)?;
        if expected.parent().is_none() {
            return Err("드라이브 전체를 연결할 수 없습니다.".into());
        }
        if let Some(approved) = self.paths.get(&expected) {
            return Ok(approved.clone());
        }
        #[cfg(windows)]
        let selected = crate::image_build::picker::pick(prompt, expected.to_str())?;
        #[cfg(not(windows))]
        let selected: Option<String> = { let _ = prompt; None };
        let selected = selected.ok_or("외부 폴더 연결을 취소했습니다.")?;
        local_drive(&selected)?;
        let folder = Path::new(&selected);
        let selected_path = std::path::absolute(folder).map_err(|_| "외부 폴더 경로를 확인하세요.")?;
        if !selected_path.as_os_str().eq_ignore_ascii_case(expected.as_os_str()) {
            return Err(format!("Compose에 적힌 폴더와 다른 폴더입니다. {} 폴더를 선택해 주세요.", expected.display()));
        }
        plain(folder)?;
        for ancestor in folder.ancestors() {
            self.pins.push(pin(ancestor, true)?);
        }
        plain(folder)?;
        let canonical = fs::canonicalize(folder).map_err(|_| "외부 폴더를 확인할 수 없습니다.")?;
        if !canonical.is_dir() || canonical.parent().is_none() {
            return Err("로컬 드라이브의 하위 폴더를 선택하세요.".into());
        }
        self.paths.insert(expected, canonical.clone());
        Ok(canonical)
    }
}

fn windows_target(base: &Path, source: &str) -> Result<PathBuf, String> {
    let path = if let Some(rest) = source.strip_prefix("/mnt/") {
        let (drive, tail) = rest.split_once('/').ok_or("Windows 드라이브의 폴더를 지정하세요.")?;
        if drive.len() != 1 || !drive.as_bytes()[0].is_ascii_alphabetic() {
            return Err("Windows 드라이브의 폴더를 지정하세요.".into());
        }
        format!("{drive}:/{tail}")
    } else if source.starts_with('/') {
        return Err(format!("{source} 경로는 Windows에서 찾을 수 없습니다. D:\\폴더 또는 /mnt/d/폴더 형식으로 지정해 주세요."));
    } else if Path::new(source).is_relative() && !source.contains(':') {
        format!("{}/{source}", display(base)?)
    } else {
        source.to_owned()
    };
    local_drive(&path)?;
    std::path::absolute(path).map_err(|_| "외부 폴더 경로를 확인하세요.".into())
}

fn remote_context(context: &str) -> Result<bool, String> {
    let lower = context.to_ascii_lowercase();
    if lower.starts_with("git@") || lower.starts_with("ssh://") {
        return Err("SSH 원격 빌드는 키를 전달하지 않아 지원하지 않습니다. https:// 주소를 사용해 주세요.".into());
    }
    if lower.starts_with("github.com/") {
        return Ok(true);
    }
    let Some((scheme, rest)) = lower.split_once("://") else {
        return Ok(false);
    };
    if !["https", "http", "git"].contains(&scheme) {
        return Err("원격 빌드 주소는 https://, http://, git://를 지원합니다.".into());
    }
    let host = rest.split(['/', '#', '?']).next().unwrap_or("");
    if host.is_empty() || host.contains('@') || context.len() > 2048 || context.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("원격 빌드 주소를 확인해 주세요. 사용자 이름이나 토큰이 든 주소는 사용할 수 없습니다.".into());
    }
    Ok(true)
}

fn service_summary(name: &str, service: &Value, build: Value) -> Value {
    json!({"name":name,"image":service["image"],"build":build,"networkMode":service["network_mode"],"ports":service["ports"],"volumes":service["volumes"],"networks":service["networks"].as_object().map(|value| value.keys().collect::<Vec<_>>()).unwrap_or_default(),"environmentKeys":service["environment"].as_object().map(|value| value.keys().collect::<Vec<_>>()).unwrap_or_default()})
}
fn normalize(
    selection: &Selection,
    engine_id: &str,
    mut config: Value,
    guest_path: impl Fn(&Path) -> Result<String, String>,
) -> Result<Prepared, String> {
    keys(
        &config,
        &["name", "version", "services", "networks", "volumes"],
        "Compose",
    )?;
    config["name"] = json!(selection.project);
    let source_id = source_id(&selection.file)?;
    let mut contexts = Vec::<PathBuf>::new();
    let mut folders = ApprovedFolders::default();
    let mut summaries = Vec::new();
    let mut has_build = false;
    let mut remote = false;
    let services = config["services"]
        .as_object_mut()
        .ok_or("Compose 서비스가 없습니다.")?;
    if services.is_empty() || services.len() > 16 {
        return Err("1~16개 서비스가 있는 Compose 파일만 가져올 수 있습니다.".into());
    }
    for (name, service) in services {
        if !valid_name(name) || *name != name.to_ascii_lowercase() {
            return Err(
                "Compose 서비스 이름은 영문 소문자·숫자·_.-로 지정하세요 (최대 63자).".into(),
            );
        }
        keys(
            service,
            &[
                "image",
                "build",
                "command",
                "entrypoint",
                "environment",
                "ports",
                "volumes",
                "networks",
                "network_mode",
                "profiles",
                "depends_on",
                "restart",
                "healthcheck",
                "working_dir",
                "user",
                "hostname",
                "domainname",
                "init",
                "tty",
                "stdin_open",
                "stop_grace_period",
                "stop_signal",
                "expose",
                "labels",
                "logging",
                "read_only",
                "cpus",
                "mem_limit",
                "mem_reservation",
                "pids_limit",
                "platform",
                "container_name",
                "pull_policy",
                "annotations",
                "attach",
                "extra_hosts",
                "dns",
                "dns_search",
                "dns_opt",
                "tmpfs",
                "shm_size",
                "ulimits",
            ],
            "서비스",
        )?;
        if let Some(mode) = service.get("network_mode") {
            if mode != "host" {
                return Err("network_mode는 host만 지원합니다.".into());
            }
            if service.get("ports").and_then(Value::as_array).is_some_and(|ports| !ports.is_empty()) {
                return Err("network_mode: host와 ports를 함께 사용할 수 없습니다.".into());
            }
        }
        if let Some(fields) = service.as_object_mut() {
            fields.remove("profiles");
        }
        let mut build_summary = Value::Null;
        if !service["build"].is_null() {
            has_build = true;
            let build = &mut service["build"];
            keys(
                build,
                &[
                    "context",
                    "dockerfile",
                    "args",
                    "target",
                    "no_cache",
                    "pull",
                ],
                "빌드",
            )?;
            let source = build["context"].as_str().unwrap_or(".").to_owned();
            let recipe = build["dockerfile"].as_str().unwrap_or("Dockerfile").to_owned();
            if remote_context(&source)? {
                if recipe.starts_with('/') || recipe.contains([':', '\\']) || recipe.split('/').any(|part| part == "..") {
                    return Err("원격 빌드의 Dockerfile은 저장소 안의 상대 경로로 지정해 주세요.".into());
                }
                build["dockerfile"] = json!(recipe);
                build_summary = json!({"contextPath":source,"dockerfile":recipe});
                remote = true;
            } else {
                let context = folders.build_path(&selection.root, &source, true, name)?;
                if !context.is_dir() {
                    return Err("빌드 context는 폴더여야 합니다.".into());
                }
                let dockerfile = folders.build_path(&context, &recipe, false, name)?;
                if !dockerfile.is_file()
                    || fs::metadata(&dockerfile)
                        .map_err(|_| "Dockerfile 정보를 확인할 수 없습니다.")?
                        .len()
                        > FILE_LIMIT
                {
                    return Err("빌드 Dockerfile은 1 MiB 이하의 일반 파일이어야 합니다.".into());
                }
                build["context"] = json!(guest_path(&context)?);
                build["dockerfile"] = json!(guest_path(&dockerfile)?);
                build_summary =
                    json!({"contextPath":display(&context)?,"dockerfile":display(&dockerfile)?});
                for path in [context, dockerfile] {
                    if !contexts.contains(&path) {
                        contexts.push(path);
                    }
                }
            }
            if service["image"].is_null() {
                service["image"] = json!(format!("{}-{}:latest", selection.project, name));
            }
        }
        let image = service["image"].as_str().unwrap_or("");
        if image.is_empty()
            || image.len() > 256
            || image.starts_with('-')
            || image
                .chars()
                .any(|value| value.is_control() || value.is_whitespace())
        {
            return Err("각 서비스에 로컬 이미지 또는 빌드 구성이 필요합니다.".into());
        }
        if let Some(mounts) = service.get_mut("volumes").and_then(Value::as_array_mut) {
            for mount in mounts {
                keys(
                    mount,
                    &[
                        "type",
                        "source",
                        "target",
                        "read_only",
                        "volume",
                        "bind",
                        "tmpfs",
                        "consistency",
                    ],
                    "볼륨 연결",
                )?;
                match text(mount, "type") {
                    "volume" if mount["source"].is_null() || valid_name(text(mount, "source")) => {},
                    "tmpfs" => {},
                    "bind" if text(mount, "source") == "/var/run/docker.sock" && text(mount, "target") == "/var/run/docker.sock" => {},
                    "bind" => {
                        let source = folders.resolve(&selection.root, mount, name)?;
                        mount["source"] = json!(guest_path(&source)?);
                        mount["bind"]["create_host_path"] = json!(false);
                    },
                    _ => return Err("볼륨 연결 종류와 경로를 확인하세요.".into()),
                }
            }
        }
        if let Some(ports) = service["ports"].as_array() {
            if ports.len() > 32 {
                return Err("서비스마다 포트 연결은 최대 32개까지 허용합니다.".into());
            }
            for port in ports {
                keys(
                    port,
                    &[
                        "target",
                        "published",
                        "host_ip",
                        "protocol",
                        "mode",
                        "name",
                        "app_protocol",
                    ],
                    "포트",
                )?;
                if !matches!(port["mode"].as_str(), None | Some("ingress")) {
                    return Err("호스트 모드 포트는 지원하지 않습니다.".into());
                }
            }
        }
        if let Some(networks) = service["networks"].as_object() {
            for options in networks.values() {
                if !options.is_null() {
                    keys(
                        options,
                        &[
                            "aliases",
                            "ipv4_address",
                            "ipv6_address",
                            "link_local_ips",
                            "priority",
                            "gw_priority",
                            "mac_address",
                            "interface_name",
                            "driver_opts",
                        ],
                        "서비스 네트워크",
                    )?;
                }
            }
        }
        if !service["logging"].is_null() {
            keys(&service["logging"], &["driver", "options"], "로그")?;
            if !matches!(
                service["logging"]["driver"].as_str(),
                None | Some("local" | "json-file")
            ) {
                return Err("외부로 로그를 전송하는 드라이버는 지원하지 않습니다.".into());
            }
            if !service["logging"]["options"].is_null() {
                keys(
                    &service["logging"]["options"],
                    &["max-size", "max-file"],
                    "로그 옵션",
                )?;
            }
        }
        labels(&mut service["labels"], &source_id)?;
        summaries.push(service_summary(name, service, build_summary));
    }
    let mut resources = Vec::new();
    for category in ["volumes", "networks"] {
        if let Some(values) = config.get_mut(category).and_then(Value::as_object_mut) {
            for (name, value) in values {
                if !valid_name(name) {
                    return Err("볼륨과 네트워크 이름을 확인하세요 (최대 63자).".into());
                }
                if value.is_null() {
                    *value = json!({});
                }
                keys(
                    value,
                    if category == "volumes" {
                        &["name", "labels", "driver", "external"]
                    } else {
                        &[
                            "name",
                            "labels",
                            "driver",
                            "external",
                            "internal",
                            "attachable",
                            "enable_ipv6",
                            "enable_ipv4",
                            "ipam",
                        ]
                    },
                    "프로젝트 리소스",
                )?;
                if !matches!(value["external"], Value::Null | Value::Bool(false))
                    || (!value["driver"].is_null()
                        && text(value, "driver")
                            != if category == "volumes" {
                                "local"
                            } else {
                                "bridge"
                            })
                {
                    return Err(
                        "외부 리소스와 사용자 지정 볼륨·네트워크 드라이버는 지원하지 않습니다."
                            .into(),
                    );
                }
                let owned = value["name"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("{}_{}", selection.project, name));
                if !valid_name(&owned) {
                    return Err("볼륨 또는 네트워크의 실제 이름을 확인하세요.".into());
                }
                value["name"] = json!(owned);
                labels(&mut value["labels"], &source_id)?;
                resources.push(json!({"kind":category,"key":name,"name":owned}));
            }
        }
    }
    let (fingerprint, _) = context_snapshot(&contexts)?;
    let mut warnings = Vec::new();
    if summaries.iter().any(|service| service["networkMode"] == "host") {
        warnings.push("호스트 모드는 전용 WSL 엔진의 네트워크를 공유합니다. Windows LAN 포트 자동 전달은 적용되지 않습니다.");
    }
    if !folders.paths.is_empty() {
        warnings.push("서비스나 빌드가 선택한 외부 폴더의 파일을 읽을 수 있습니다. 연결 경로를 확인하세요.");
    }
    if remote {
        warnings.push("원격 저장소의 내용을 내려받아 그 안의 명령을 실행합니다. 미리보기 이후 원격 내용이 바뀔 수 있으니 신뢰하는 주소인지 확인하세요.");
    }
    if has_build {
        warnings.push("빌드 시 Dockerfile과 .dockerignore에 따라 파일을 읽고 이미지를 만듭니다. 비밀 파일이 빌드에 포함되지 않도록 확인하세요.");
    }
    if summaries.iter().any(|service| {
        service["volumes"].as_array().is_some_and(|mounts| {
            mounts
                .iter()
                .any(|mount| text(mount, "source") == "/var/run/docker.sock")
        })
    }) {
        warnings.push("Docker 소켓 연결은 컨테이너에 전용 엔진 제어 권한을 줍니다. 읽기 전용 연결도 Docker API 호출을 막지 않습니다.");
    }
    let summary = json!({"token":selection.token,"path":display(&selection.file)?,"contextPath":display(&selection.root)?,"project":selection.project,"engineId":engine_id,"services":summaries,"resources":resources,"hasBuild":has_build,"contextFingerprint":fingerprint,"warnings":warnings});
    Ok(Prepared {
        _folder_pins: std::sync::Arc::new(folders.pins),
        engine_id: engine_id.into(),
        source_id,
        config,
        summary,
        contexts,
        fingerprint,
        has_build,
    })
}
fn context_snapshot(contexts: &[PathBuf]) -> Result<(String, Vec<File>), String> {
    let started = Instant::now();
    let mut paths = Vec::new();
    let mut pins = Vec::new();
    let mut total = 0u64;
    let mut seen = HashSet::<PathBuf>::new();
    let mut queue = contexts.to_vec();
    while let Some(path) = queue.pop() {
        if !seen.insert(path.clone()) {
            continue;
        }
        if seen.len() > CONTEXT_FILES || started.elapsed() > Duration::from_secs(20) {
            return Err("빌드 폴더 조회 한도를 초과했습니다 (20,000개 항목, 20초). 더 작은 프로젝트 폴더를 선택하세요.".into());
        }
        plain(&path)?;
        let metadata = fs::metadata(&path).map_err(|_| "빌드 폴더 항목을 확인할 수 없습니다.")?;
        if !metadata.is_dir() && !metadata.is_file() {
            return Err("빌드 폴더의 특수 파일은 지원하지 않습니다.".into());
        }
        if metadata.is_file() {
            total = total
                .checked_add(metadata.len())
                .ok_or("빌드 폴더 크기를 확인할 수 없습니다.")?;
            if total > CONTEXT_BYTES {
                return Err("가져오기 빌드 폴더는 총 2 GiB까지 지원합니다.".into());
            }
        }
        pins.push(pin(&path, metadata.is_dir())?);
        let modified = metadata
            .modified()
            .map_err(|_| "빌드 파일 변경 시각을 확인할 수 없습니다.")?
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "빌드 파일 시각을 확인할 수 없습니다.")?
            .as_nanos()
            .to_string();
        paths.push(json!([
            display(&path)?,
            metadata.is_dir(),
            metadata.len(),
            modified
        ]));
        if metadata.is_dir() {
            for entry in fs::read_dir(&path).map_err(|_| "빌드 폴더를 읽을 수 없습니다.")?
            {
                queue.push(
                    entry
                        .map_err(|_| "빌드 폴더 항목을 읽을 수 없습니다.")?
                        .path(),
                );
            }
        }
    }
    paths.sort_by_cached_key(Value::to_string);
    Ok((
        crate::builds::content_sha256(
            &serde_json::to_vec(&paths).map_err(|_| "빌드 폴더 상태를 구성할 수 없습니다.")?,
        )?,
        pins,
    ))
}
fn verify_project_engine(prepared: &Prepared, client: &crate::docker::Client) -> Result<(), String> {
    if client.identity != prepared.engine_id {
        return Err("The selected Docker engine changed. Select the file again.".into());
    }
    verify(client)
}

fn verify_build_tags(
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

fn legacy_import(labels: &Value) -> bool {
    let token = text(labels, "io.dockslate.import");
    matches!(token.len(), 32 | 64) && token.bytes().all(|digit| digit.is_ascii_hexdigit())
}

fn existing_project(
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
fn replace_compose_dollars(value: &mut Value, from: &str, to: &str) {
    match value {
        Value::String(value) => *value = value.replace(from, to),
        Value::Array(values) => values.iter_mut().for_each(|value| replace_compose_dollars(value, from, to)),
        Value::Object(values) => values.values_mut().for_each(|value| replace_compose_dollars(value, from, to)),
        _ => {}
    }
}
#[cfg(test)]
mod configuration_tests {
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
        let source = include_bytes!("../../scripts/fixtures/compose-standard.yaml");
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
}
fn finish(id: &str, result: Result<Vec<Value>, String>) {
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
fn launch(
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
fn inspect_image(client: &crate::docker::Client, reference: &str) -> Result<Option<Value>, String> {
    match client.json("GET", &format!("/images/{}/json", encode(reference))) {
        Ok(image) => Ok(Some(image)),
        Err(error) if error.starts_with("Docker HTTP 404:") => Ok(None),
        Err(error) => Err(format!(
                "서비스 이미지를 조회하지 못했습니다 ({reference}). {error}"
            )),
    }
}
fn image_id(client: &crate::docker::Client, reference: &str) -> Result<Option<String>, String> {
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
fn image_availability(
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

fn pull_services(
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

#[cfg(windows)]
mod picker {
    use std::{ffi::c_void, thread};
    #[repr(C)]
    struct OpenFileName {
        size: u32,
        owner: *mut c_void,
        instance: *mut c_void,
        filter: *const u16,
        custom_filter: *mut u16,
        max_custom_filter: u32,
        filter_index: u32,
        file: *mut u16,
        max_file: u32,
        file_title: *mut u16,
        max_file_title: u32,
        initial_directory: *const u16,
        title: *const u16,
        flags: u32,
        file_offset: u16,
        file_extension: u16,
        default_extension: *const u16,
        data: isize,
        hook: *mut c_void,
        template: *const u16,
        reserved: *mut c_void,
        reserved_size: u32,
        extended_flags: u32,
    }
    #[link(name = "comdlg32")]
    unsafe extern "system" {
        fn GetOpenFileNameW(value: *mut OpenFileName) -> i32;
        fn CommDlgExtendedError() -> u32;
    }
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> i32;
        fn CoUninitialize();
    }
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }
    pub fn pick(kind: &str, directory: Option<String>) -> Result<Option<String>, String> {
        let compose = kind == "compose";
        let environment = kind == "environment";
        thread::Builder::new()
            .name("dockslate-import-picker".into())
            .spawn(move || {
                if unsafe { CoInitializeEx(std::ptr::null_mut(), 0x2 | 0x4) } < 0 {
                    return Err("파일 선택 창을 초기화할 수 없습니다.".into());
                }
                let _apartment = Apartment;
                let mut file = vec![0u16; 32768];
                let filter: Vec<u16> = if compose {
                    "Compose (*.yaml;*.yml)\0*.yaml;*.yml\0\0"
                } else if environment {
                    "Environment files (*.env; .env.*; *.env.*)\0*.env;.env;.env.*;*.env.*\0All files\0*.*\0\0"
                } else {
                    "Dockerfile\0Dockerfile*;*.dockerfile\0All files\0*.*\0\0"
                }
                .encode_utf16()
                .collect();
                let title: Vec<u16> = if compose {
                    "빌드할 Compose 파일 선택\0"
                } else if environment {
                    "Compose 환경 파일 선택\0"
                } else {
                    "빌드할 Dockerfile 선택\0"
                }
                .encode_utf16()
                .collect();
                let directory = directory
                    .as_ref()
                    .map(|path| path.encode_utf16().chain(Some(0)).collect::<Vec<_>>());
                let mut value: OpenFileName = unsafe { std::mem::zeroed() };
                value.size = std::mem::size_of::<OpenFileName>() as u32;
                value.filter = filter.as_ptr();
                value.filter_index = 1;
                value.file = file.as_mut_ptr();
                value.max_file = file.len() as u32;
                value.title = title.as_ptr();
                if let Some(directory) = &directory {
                    value.initial_directory = directory.as_ptr();
                }
                value.flags = 0x80000 | 0x800 | 0x8 | 0x1000;
                if unsafe { GetOpenFileNameW(&mut value) } == 0 {
                    let error = unsafe { CommDlgExtendedError() };
                    return if error == 0 {
                        Ok(None)
                    } else {
                        Err(format!("파일 선택 창 오류: {error}"))
                    };
                }
                Ok(Some(String::from_utf16_lossy(
                    &file[..file
                        .iter()
                        .position(|value| *value == 0)
                        .unwrap_or(file.len())],
                )))
            })
            .map_err(|_| "파일 선택 창 스레드를 시작할 수 없습니다.".to_owned())?
            .join()
            .map_err(|_| "파일 선택 창이 종료되었습니다.".to_owned())?
    }
}
