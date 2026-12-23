use super::native_guard::{
    normalize, pin, pinned_json, plain_path, removal_registrations, valid_guid,
};
use serde_json::Value;
use std::{
    fs::{self, File, OpenOptions},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    time::Duration,
};

const METADATA: [&str; 5] = [
    "ownership.json",
    "operation.json",
    "keeper.json",
    "mutation.lock",
    "ubuntu-rootfs.tar",
];

struct Target {
    root: PathBuf,
    marker: Value,
    registered: bool,
    root_present: bool,
    marker_pin: Option<File>,
    mutation: Option<File>,
    root_pin: Option<File>,
}

struct Plan {
    targets: Vec<Target>,
    extras: Vec<PathBuf>,
    _extra_parents: Vec<File>,
}

fn path_text(path: &Path) -> Result<&str, String> {
    path.to_str()
        .ok_or_else(|| "The owned data path is not valid Unicode.".into())
}

fn same_guid(first: &Value, second: &Value) -> bool {
    valid_guid(first)
        && valid_guid(second)
        && first
            .as_str()
            .unwrap()
            .trim_matches(['{', '}'])
            .eq_ignore_ascii_case(second.as_str().unwrap().trim_matches(['{', '}']))
}

fn validate_tree(path: &Path) -> Result<(), String> {
    let metadata =
        fs::symlink_metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
    if metadata.file_attributes() & 0x400 != 0 {
        return Err(format!("Data paths must not be links: {}", path.display()));
    }
    if metadata.is_dir() {
        for entry in fs::read_dir(path).map_err(|error| error.to_string())? {
            validate_tree(&entry.map_err(|error| error.to_string())?.path())?;
        }
    } else if !metadata.is_file() {
        return Err("Unsupported data entry; complete removal is blocked.".into());
    }
    Ok(())
}

fn registered(root: &Path, marker: &Value, entries: &[Value]) -> Result<bool, String> {
    let root = normalize(path_text(root)?)?;
    let install = normalize(
        marker["installPath"]
            .as_str()
            .ok_or("Missing owned runtime path.")?,
    )?;
    let mut found = false;
    for entry in entries {
        let base = normalize(
            entry["basePath"]
                .as_str()
                .ok_or("Missing WSL registration path.")?,
        )?;
        if base == root
            || base.starts_with(&(root.clone() + "\\"))
            || same_guid(&entry["id"], &marker["registrationId"])
        {
            if found
                || entry["name"] != "DockSlate"
                || base != install
                || entry["version"] != 2
                || entry["vhdFileName"] != "ext4.vhdx"
                || !same_guid(&entry["id"], &marker["registrationId"])
            {
                return Err("Another or changed WSL registration uses this data directory. No removal is allowed.".into());
            }
            found = true;
        }
    }
    Ok(found)
}

fn metadata_name(value: &std::ffi::OsStr) -> bool {
    let Some(value) = value.to_str() else {
        return false;
    };
    let value = value.to_ascii_lowercase();
    if METADATA.contains(&value.as_str()) {
        return true;
    }
    ["ownership.json.", "operation.json.", "keeper.json."]
        .iter()
        .any(|prefix| {
            value
                .strip_prefix(prefix)
                .and_then(|suffix| suffix.strip_suffix(".tmp"))
                .is_some_and(|id| id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
        })
}

fn validate_layout(root: &Path) -> Result<(), String> {
    validate_tree(root)?;
    for entry in fs::read_dir(root).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let kind = entry.file_type().map_err(|error| error.to_string())?;
        if entry.file_name().eq_ignore_ascii_case("wsl") && kind.is_dir() {
            for file in fs::read_dir(entry.path()).map_err(|error| error.to_string())? {
                let file = file.map_err(|error| error.to_string())?;
                if !file.file_name().eq_ignore_ascii_case("ext4.vhdx")
                    || !file
                        .file_type()
                        .map_err(|error| error.to_string())?
                        .is_file()
                {
                    return Err(
                        "Unexpected files in the runtime disk directory; reset is blocked.".into(),
                    );
                }
            }
        } else if !metadata_name(&entry.file_name()) || !kind.is_file() {
            return Err(format!(
                "Unexpected runtime data entry: {}",
                entry.path().display()
            ));
        }
    }
    Ok(())
}

fn target(root: PathBuf, entries: &[Value]) -> Result<Target, String> {
    plain_path(&root)?;
    let root_pin = pin(&root, true)?;
    let mutation = OpenOptions::new().read(true).write(true).share_mode(0).custom_flags(0x00200000).open(root.join("mutation.lock"))
        .map_err(|_| "DockSlate data is busy or its ownership lock is missing. Close DockSlate and Docker clients before removing it.")?;
    let mut marker_pin = pin(&root.join("ownership.json"), false)?;
    let marker = pinned_json(&mut marker_pin)?;
    let install = root.join("wsl");
    let hash = marker["rootfsSha256"].as_str().unwrap_or("");
    if marker["schema"] != 1
        || marker["owner"] != "DockSlate"
        || marker["distribution"] != "DockSlate"
        || !valid_guid(&marker["installId"])
        || !matches!(marker["state"].as_str(), Some("installed" | "installing"))
        || hash.len() != 64
        || !hash.bytes().all(|value| value.is_ascii_hexdigit())
        || marker["engineVersion"].as_str().is_none_or(str::is_empty)
        || normalize(
            marker["installPath"]
                .as_str()
                .ok_or("Missing owned runtime path.")?,
        )? != normalize(path_text(&install)?)?
    {
        return Err(format!(
            "DockSlate ownership cannot be verified: {}",
            root.display()
        ));
    }
    if !valid_guid(&marker["registrationId"])
        && !(marker["state"] == "installing"
            && marker["stage"] == "downloading"
            && marker["registrationId"].is_null()
            && !install.exists())
    {
        return Err("Incomplete registration ownership; data was preserved.".into());
    }
    validate_layout(&root)?;
    let registered = registered(&root, &marker, entries)?;
    Ok(Target {
        root,
        marker,
        registered,
        root_present: true,
        marker_pin: Some(marker_pin),
        mutation: Some(mutation),
        root_pin: Some(root_pin),
    })
}

fn recovery_plan(root: PathBuf, entries: &[Value]) -> Result<Plan, String> {
    let matches: Vec<_> = entries
        .iter()
        .filter(|entry| {
            entry["name"]
                .as_str()
                .is_some_and(|name| name.eq_ignore_ascii_case("DockSlate"))
        })
        .collect();
    if matches.len() > 1 {
        return Err("여러 DockSlate 등록이 있어 초기화 대상을 확정할 수 없습니다.".into());
    }
    let install = root.join("wsl");
    let marker = serde_json::json!({"installPath":install,"registrationId":matches.first().map(|entry| &entry["id"])});
    if let Some(entry) = matches.first() {
        if entry["name"] != "DockSlate"
            || entry["version"] != 2
            || entry["vhdFileName"] != "ext4.vhdx"
            || !valid_guid(&entry["id"])
            || normalize(
                entry["basePath"]
                    .as_str()
                    .ok_or("WSL 등록 경로가 없습니다.")?,
            )? != normalize(path_text(&install)?)?
        {
            return Err("소유권 기록 없이 기본 DockSlate 전용 폴더 밖의 WSL을 초기화할 수 없습니다. 기존 데이터는 유지했습니다.".into());
        }
    }
    let registered = registered(&root, &marker, entries)?;
    let root_present = root.try_exists().map_err(|error| error.to_string())?;
    let parent = root
        .ancestors()
        .skip(1)
        .find(|ancestor| ancestor.is_dir())
        .ok_or("전용 데이터의 상위 폴더를 확인할 수 없습니다.")?;
    plain_path(parent)?;
    let parents = vec![pin(parent, true)?];
    if !root_present && !registered {
        return Ok(Plan {
            targets: vec![],
            extras: vec![],
            _extra_parents: parents,
        });
    }
    let (root_pin, marker_pin, mutation) = if root_present {
        plain_path(&root)?;
        validate_layout(&root)?;
        let root_pin = pin(&root, true)?;
        let ownership = root.join("ownership.json");
        let mut marker_pin = if ownership.exists() {
            Some(pin(&ownership, false)?)
        } else {
            None
        };
        if let Some(file) = &mut marker_pin {
            if file.metadata().map_err(|error| error.to_string())?.len() > 131072 {
                return Err("설치 기록의 크기가 비정상적이어서 초기화하지 않았습니다.".into());
            }
            if let Ok(value) = pinned_json(file) {
                if value["owner"]
                    .as_str()
                    .is_some_and(|owner| owner != "DockSlate")
                    || value["distribution"]
                        .as_str()
                        .is_some_and(|name| name != "DockSlate")
                {
                    return Err("다른 소유자가 표시된 런타임은 초기화할 수 없습니다.".into());
                }
            }
        }
        let lock = root.join("mutation.lock");
        let mutation = if lock.exists() {
            Some(OpenOptions::new().read(true).write(true).share_mode(0).custom_flags(0x00200000).open(lock).map_err(|_| "전용 엔진 데이터가 사용 중입니다. DockSlate의 다른 창과 Docker CLI를 닫은 뒤 다시 시도하세요.")?)
        } else {
            None
        };
        (Some(root_pin), marker_pin, mutation)
    } else {
        (None, None, None)
    };
    Ok(Plan {
        targets: vec![Target {
            root,
            marker,
            registered,
            root_present,
            root_pin,
            marker_pin,
            mutation,
        }],
        extras: vec![],
        _extra_parents: parents,
    })
}

fn plan(
    candidates: Vec<PathBuf>,
    extra_paths: Vec<PathBuf>,
    entries: &[Value],
) -> Result<Plan, String> {
    if entries
        .iter()
        .filter(|entry| {
            entry["name"]
                .as_str()
                .is_some_and(|name| name.eq_ignore_ascii_case("DockSlate"))
        })
        .count()
        > 1
    {
        return Err("Multiple DockSlate WSL registrations exist. Removal is blocked.".into());
    }
    let mut targets = Vec::new();
    for candidate in candidates {
        if !candidate.try_exists().map_err(|error| error.to_string())? {
            continue;
        }
        plain_path(&candidate)?;
        let candidate = fs::canonicalize(candidate).map_err(|error| error.to_string())?;
        let candidate = PathBuf::from(
            path_text(&candidate)?
                .strip_prefix("\\\\?\\")
                .unwrap_or(path_text(&candidate)?),
        );
        if targets.iter().any(|existing: &Target| {
            normalize(path_text(&existing.root).unwrap()).ok()
                == normalize(path_text(&candidate).unwrap()).ok()
        }) {
            continue;
        }
        targets.push(target(candidate, entries)?);
    }
    if entries.iter().any(|entry| entry["name"] == "DockSlate")
        && targets.iter().filter(|target| target.registered).count() != 1
    {
        return Err("The registered DockSlate runtime has no verifiable ownership directory. Uninstallation was stopped without removing the registration.".into());
    }
    let mut extras = Vec::new();
    let mut parents = Vec::new();
    for path in extra_paths {
        if path.try_exists().map_err(|error| error.to_string())? {
            plain_path(&path)?;
            validate_tree(&path)?;
            parents.push(pin(
                path.parent()
                    .ok_or("Owned application data has no parent.")?,
                true,
            )?);
            extras.push(path);
        }
    }
    Ok(Plan {
        targets,
        extras,
        _extra_parents: parents,
    })
}

fn remove_data(
    plan: &mut Plan,
    approved: bool,
    registrations: impl Fn() -> Result<Vec<Value>, String>,
    mut unregister: impl FnMut() -> Result<(), String>,
) -> Result<(), String> {
    if !approved {
        return Err("Explicit approval is required for complete data deletion.".into());
    }
    for target in &mut plan.targets {
        let current = registrations()?;
        if registered(&target.root, &target.marker, &current)? != target.registered {
            return Err("WSL ownership changed after confirmation. Removal stopped.".into());
        }
        if target
            .root
            .try_exists()
            .map_err(|error| error.to_string())?
            != target.root_present
        {
            return Err("초기화 대상 폴더의 상태가 변경되었습니다. 다시 시도하세요.".into());
        }
        if target.root_present {
            plain_path(&target.root)?;
            validate_layout(&target.root)?;
            if target.mutation.is_none() {
                target.mutation = Some(
                    OpenOptions::new()
                        .read(true)
                        .write(true)
                        .create_new(true)
                        .share_mode(0)
                        .custom_flags(0x00200000)
                        .open(target.root.join("mutation.lock"))
                        .map_err(|_| {
                            "전용 데이터가 사용 중이거나 변경되었습니다. 다시 시도하세요."
                        })?,
                );
            }
        }
        if target.registered {
            unregister()?;
            let remaining = registrations()?;
            if remaining.iter().any(|entry| {
                entry["name"]
                    .as_str()
                    .is_some_and(|name| name.eq_ignore_ascii_case("DockSlate"))
            }) || registered(&target.root, &target.marker, &remaining)?
            {
                return Err(
                    "WSL unregistration could not be verified. No disk file was removed directly."
                        .into(),
                );
            }
        }
        if !target.root_present {
            continue;
        }
        let install = target.root.join("wsl");
        let disk = install.join("ext4.vhdx");
        if disk.try_exists().map_err(|error| error.to_string())? {
            if registered(&target.root, &target.marker, &registrations()?)? {
                return Err("The disk is still registered; file removal is blocked.".into());
            }
            plain_path(&disk)?;
            let exclusive = OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(0)
                .custom_flags(0x00200000)
                .open(&disk)
                .map_err(|_| {
                    "The owned disk is still in use. No direct file removal was attempted."
                })?;
            drop(exclusive);
            fs::remove_file(&disk)
                .map_err(|error| format!("Owned disk removal failed: {error}"))?;
        }
        if install.exists() {
            fs::remove_dir(&install).map_err(|error| error.to_string())?;
        }
        target.marker_pin.take();
        for entry in fs::read_dir(&target.root).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            if metadata_name(&entry.file_name())
                && !entry.file_name().eq_ignore_ascii_case("mutation.lock")
            {
                fs::remove_file(entry.path()).map_err(|error| error.to_string())?;
            }
        }
        target.mutation.take();
        fs::remove_file(target.root.join("mutation.lock")).map_err(|error| error.to_string())?;
        target.root_pin.take();
        fs::remove_dir(&target.root).map_err(|error| error.to_string())?;
    }
    for path in &plan.extras {
        plain_path(path)?;
        validate_tree(path)?;
        if path.is_dir() {
            fs::remove_dir_all(path).map_err(|error| error.to_string())?;
        } else {
            fs::remove_file(path).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

fn message(text: &str, title: &str, flags: u32) -> i32 {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(
            window: *mut std::ffi::c_void,
            text: *const u16,
            caption: *const u16,
            flags: u32,
        ) -> i32;
    }
    let wide = |value: &str| {
        std::ffi::OsStr::new(value)
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>()
    };
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            wide(text).as_ptr(),
            wide(title).as_ptr(),
            flags | 0x10000,
        )
    }
}

fn unregister_runtime() -> Result<(), String> {
    let output = crate::process::execute(
        &super::system_directory()?.join("wsl.exe"),
        &["--unregister".into(), "DockSlate".into()],
        None,
        Duration::from_secs(120),
        262_144,
    )?;
    if !output.status.success() {
        return Err("DockSlate WSL 등록 해제에 실패했습니다. 남아 있는 디스크를 강제로 삭제하지 않았습니다. WSL 상태를 확인한 뒤 다시 시도하세요.".into());
    }
    Ok(())
}

pub(super) fn reset(korean: bool) -> Result<bool, String> {
    let root = crate::desktop::app_data_directory(false)?.join("DockSlateData/runtime");
    let entries = removal_registrations()?;
    let named: Vec<_> = entries
        .iter()
        .filter(|entry| {
            entry["name"]
                .as_str()
                .is_some_and(|name| name.eq_ignore_ascii_case("DockSlate"))
        })
        .collect();
    let mut removal = if let [entry] = named.as_slice() {
        let install = PathBuf::from(
            entry["basePath"]
                .as_str()
                .ok_or("WSL 등록 경로가 없습니다.")?,
        );
        let registered_root = install
            .parent()
            .ok_or("전용 런타임의 상위 경로를 확인할 수 없습니다.")?;
        if normalize(path_text(registered_root)?)? != normalize(path_text(&root)?)? {
            plan(vec![registered_root.to_owned()], vec![], &entries)?
        } else {
            recovery_plan(root, &entries)?
        }
    } else {
        recovery_plan(root, &entries)?
    };
    if removal.targets.is_empty() {
        return Ok(true);
    }
    let paths = removal
        .targets
        .iter()
        .map(|target| target.root.display().to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let text = if korean {
        format!("기존 DockSlate 전용 엔진을 초기화한 뒤 설치를 다시 준비합니다. 아래 경로의 컨테이너·이미지·볼륨·ext4.vhdx와 설치 기록을 영구 삭제합니다. 복구할 수 없습니다.\n\nWSL: DockSlate\n전용 데이터:\n{paths}\n\n설치 기록이 없거나 손상된 기본 전용 경로도 포함합니다. 앱 설정·Docker Desktop·다른 WSL 배포판·공유 커널은 유지합니다. 초기화 후 새 엔진의 설치·시작을 별도로 승인합니다.\n\n이 전용 엔진 데이터를 모두 삭제하고 다시 설치할까요?")
    } else {
        format!("Reset the existing DockSlate engine, then prepare installation again. Permanently delete containers, images, volumes, ext4.vhdx and installation records under the listed path. This cannot be undone.\n\nWSL: DockSlate\nDedicated data:\n{paths}\n\nThis includes the default dedicated path with missing or damaged installation records. Application settings, Docker Desktop, other WSL distributions and shared kernels are retained. New engine installation and startup require a separate approval.\n\nDelete this dedicated engine data and prepare reinstallation?")
    };
    if message(&text, "DockSlate", 0x31 | 0x100) != 1 {
        return Ok(false);
    }
    remove_data(&mut removal, true, removal_registrations, unregister_runtime).map_err(|error| {
        if korean { format!("초기화를 완료하지 못했습니다. 일부 전용 데이터는 이미 삭제됐을 수 있습니다. 새 설치는 시작하지 않았습니다.\n{error}") }
        else { format!("Reset failed. Some dedicated data may already have been removed. New installation was not started.\n{error}") }
    })?;
    Ok(true)
}

pub(super) fn show_error(error: &str, korean: bool) {
    let text = if korean {
        format!("완전 삭제를 완료하지 못해 앱 제거를 중단했습니다. 일부 전용 데이터는 이미 삭제됐을 수 있습니다. 다른 WSL 배포판은 삭제하지 않습니다.\n\n{error}")
    } else {
        format!("Complete removal failed, so application uninstallation was stopped. Some owned data may already have been removed. Other WSL distributions were not removed.\n\n{error}")
    };
    message(&text, "DockSlate", 0x10);
}

pub(super) fn run(korean: bool) -> Result<bool, String> {
    let local = crate::desktop::app_data_directory(false)?;
    let roaming = crate::desktop::app_data_directory(true)?;
    let application = std::env::current_exe()
        .map_err(|error| error.to_string())?
        .parent()
        .ok_or("The installed application directory is unavailable.")?
        .to_owned();
    let entries = removal_registrations()?;
    let mut candidates = Vec::new();
    for entry in entries.iter().filter(|entry| {
        entry["name"]
            .as_str()
            .is_some_and(|name| name.eq_ignore_ascii_case("DockSlate"))
    }) {
        if entry["name"] != "DockSlate" {
            return Err("The WSL distribution name does not match DockSlate ownership.".into());
        }
        let directory = PathBuf::from(
            entry["basePath"]
                .as_str()
                .ok_or("Missing WSL registration path.")?,
        );
        if !directory
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("wsl"))
        {
            return Err("The WSL registration does not use the owned runtime layout.".into());
        }
        candidates.push(
            directory
                .parent()
                .ok_or("Missing runtime root.")?
                .to_owned(),
        );
    }
    candidates.extend([
        local.join("DockSlateData/runtime"),
        application.join("runtime"),
    ]);
    let mut extras = [
        "cli",
        "WebView2-admin",
        "migration",
        "build-records",
        "security.jsonl",
    ]
    .map(|name| local.join("DockSlate").join(name))
    .to_vec();
    extras.extend([
        local.join("DockSlateData/host-port-publishing"),
        local.join("DockSlateData/host-ports.json"),
        local.join("DockSlateData/host-ports.lock"),
        local.join("DockSlateData/window.json"),
        local.join("dev.dockslate.desktop"),
        roaming.join("dev.dockslate.desktop"),
    ]);
    let mut plan = plan(candidates, extras, &entries)?;
    let paths = plan
        .targets
        .iter()
        .map(|target| target.root.display().to_string())
        .chain(plan.extras.iter().map(|path| path.display().to_string()))
        .collect::<Vec<_>>()
        .join("\n");
    let text = if korean {
        format!("DockSlate 앱과 화면 설정, 이 설치 경로에서 현재 사용자가 만든 DockSlate 방화벽 허용 규칙, 전용 WSL 배포판 및 컨테이너·이미지·볼륨·ext4.vhdx를 영구 삭제합니다. 복구할 수 없습니다.\n\n앱: {}\n데이터:\n{}\n\n업데이트가 목적이면 취소하고 설치 파일에서 데이터 유지 업데이트를 선택하세요. Docker Desktop과 다른 WSL 배포판·공유 커널은 삭제하지 않습니다.\n\n완전히 삭제할까요?", application.display(), if paths.is_empty() { "확인된 엔진 데이터 없음" } else { &paths })
    } else {
        format!("Permanently remove DockSlate, its application settings, this user’s DockSlate firewall allow rules for this installation, owned WSL distribution, containers, images, volumes and ext4.vhdx. This cannot be undone.\n\nApplication: {}\nData:\n{}\n\nFor an update, cancel and select the data-preserving update in Setup. Docker Desktop, other WSL distributions and shared kernels are not removed.\n\nRemove everything listed?", application.display(), if paths.is_empty() { "No owned engine data found" } else { &paths })
    };
    if message(&text, "DockSlate", 0x31 | 0x100) != 1 {
        return Ok(false);
    }
    crate::host_ports::remove_owned_rules(korean)?;
    remove_data(&mut plan, true, removal_registrations, unregister_runtime)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{
        cell::{Cell, RefCell},
        sync::atomic::{AtomicU32, Ordering},
    };

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../.analysis")
                .join(format!(
                    "uninstall-fixture-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn owned(&self) -> (PathBuf, Value) {
            let root = self.0.join("runtime");
            fs::create_dir_all(root.join("wsl")).unwrap();
            fs::write(root.join("wsl/ext4.vhdx"), b"fake disk; not a VHDX").unwrap();
            fs::write(root.join("mutation.lock"), []).unwrap();
            let marker = json!({"schema":1,"owner":"DockSlate","distribution":"DockSlate","installId":"11111111-1111-4111-8111-111111111111","registrationId":"22222222-2222-4222-8222-222222222222","installPath":root.join("wsl"),"rootfsSha256":"a".repeat(64),"engineVersion":"old-engine-version","state":"installed"});
            fs::write(
                root.join("ownership.json"),
                serde_json::to_vec(&marker).unwrap(),
            )
            .unwrap();
            let entry = json!({"id":marker["registrationId"],"name":"DockSlate","basePath":root.join("wsl"),"version":2,"vhdFileName":"ext4.vhdx"});
            (root, entry)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn complete_removal_requires_confirmation_and_preserves_other_distributions() {
        let fixture = Fixture::new();
        let (root, mut entry) = fixture.owned();
        entry["basePath"] = json!(format!("\\\\?\\{}", root.join("wsl").display()));
        entry["id"] = json!("{22222222-2222-4222-8222-222222222222}");
        let other = json!({"id":"33333333-3333-4333-8333-333333333333","name":"docker-desktop","basePath":fixture.0.join("desktop"),"version":2,"vhdFileName":"ext4.vhdx"});
        fs::create_dir(fixture.0.join("desktop")).unwrap();
        fs::write(fixture.0.join("desktop/ext4.vhdx"), b"other data").unwrap();
        let entries = RefCell::new(vec![entry, other.clone()]);
        let called = Cell::new(0);
        let mut removal =
            plan(vec![root.clone(), root.clone()], vec![], &entries.borrow()).unwrap();
        assert_eq!(removal.targets.len(), 1);
        assert!(remove_data(
            &mut removal,
            false,
            || Ok(entries.borrow().clone()),
            || {
                called.set(1);
                Ok(())
            }
        )
        .is_err());
        assert_eq!(called.get(), 0);
        assert!(root.join("wsl/ext4.vhdx").is_file());
        remove_data(
            &mut removal,
            true,
            || Ok(entries.borrow().clone()),
            || {
                called.set(called.get() + 1);
                entries.borrow_mut().remove(0);
                fs::remove_file(root.join("wsl/ext4.vhdx")).unwrap();
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(called.get(), 1);
        assert!(!root.exists());
        assert_eq!(*entries.borrow(), vec![other]);
        assert_eq!(
            fs::read(fixture.0.join("desktop/ext4.vhdx")).unwrap(),
            b"other data"
        );
    }

    #[test]
    fn orphaned_owned_disk_and_application_profiles_are_removed() {
        let fixture = Fixture::new();
        let (root, _) = fixture.owned();
        let profile = fixture.0.join("profile");
        fs::create_dir(&profile).unwrap();
        fs::write(profile.join("settings.json"), b"{}").unwrap();
        let mut removal = plan(vec![root.clone()], vec![profile.clone()], &[]).unwrap();
        remove_data(
            &mut removal,
            true,
            || Ok(vec![]),
            || panic!("orphan must not call WSL"),
        )
        .unwrap();
        assert!(!root.exists());
        assert!(!profile.exists());
    }

    #[test]
    fn failed_or_unverified_unregistration_never_falls_back_to_disk_deletion() {
        for failure in [true, false] {
            let fixture = Fixture::new();
            let (root, entry) = fixture.owned();
            let mut removal = plan(vec![root.clone()], vec![], &[entry.clone()]).unwrap();
            assert!(remove_data(
                &mut removal,
                true,
                || Ok(vec![entry.clone()]),
                || if failure {
                    Err("WSL timeout".into())
                } else {
                    Ok(())
                }
            )
            .is_err());
            assert!(root.join("wsl/ext4.vhdx").is_file());
            assert!(root.join("ownership.json").is_file());
        }
    }

    #[test]
    fn changed_registration_and_busy_disk_are_preserved() {
        let fixture = Fixture::new();
        let (root, mut entry) = fixture.owned();
        let mut removal = plan(vec![root.clone()], vec![], &[entry.clone()]).unwrap();
        entry["id"] = json!("44444444-4444-4444-8444-444444444444");
        assert!(remove_data(
            &mut removal,
            true,
            || Ok(vec![entry.clone()]),
            || panic!("changed ownership")
        )
        .is_err());
        drop(removal);
        let disk = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(root.join("wsl/ext4.vhdx"))
            .unwrap();
        let mut removal = plan(vec![root.clone()], vec![], &[]).unwrap();
        assert!(remove_data(&mut removal, true, || Ok(vec![]), || panic!("orphan")).is_err());
        assert!(root.join("wsl/ext4.vhdx").is_file());
        drop(disk);
    }

    #[test]
    fn ambiguous_unowned_and_unexpected_data_are_rejected_before_mutation() {
        for scenario in 0..5 {
            let fixture = Fixture::new();
            let (root, mut entry) = fixture.owned();
            match scenario {
                0 => {
                    fs::remove_file(root.join("ownership.json")).unwrap();
                }
                1 => {
                    fs::write(root.join("do-not-delete.txt"), b"unknown").unwrap();
                }
                2 => {
                    entry["name"] = json!("Ubuntu");
                }
                3 => {
                    entry["basePath"] = json!(fixture.0.join("other"));
                }
                _ => {
                    fs::write(root.join("wsl/other.vhdx"), b"unknown").unwrap();
                }
            }
            assert!(
                plan(vec![root.clone()], vec![], &[entry]).is_err(),
                "scenario {scenario}"
            );
            assert!(root.join("wsl/ext4.vhdx").is_file());
        }
    }

    #[test]
    fn missing_directory_with_live_registration_is_not_silently_ignored() {
        let fixture = Fixture::new();
        let (_, entry) = fixture.owned();
        assert!(plan(vec![fixture.0.join("absent")], vec![], &[entry]).is_err());
        assert!(plan(vec![fixture.0.join("absent")], vec![], &[]).is_ok());
    }

    #[test]
    fn recovery_handles_damaged_records_only_after_approval_and_retains_other_data() {
        for contents in [None, Some(b"not json".as_slice()), Some(b"{}".as_slice())] {
            let fixture = Fixture::new();
            let (root, mut entry) = fixture.owned();
            entry["basePath"] = json!(format!("\\\\?\\{}", root.join("wsl").display()));
            entry["id"] = json!("{22222222-2222-4222-8222-222222222222}");
            fs::remove_file(root.join("ownership.json")).unwrap();
            if let Some(contents) = contents {
                fs::write(root.join("ownership.json"), contents).unwrap();
            }
            fs::remove_file(root.join("mutation.lock")).unwrap();
            fs::write(
                root.join("operation.json.0123456789abcdef0123456789abcdef.tmp"),
                b"partial",
            )
            .unwrap();
            let other = json!({"id":"33333333-3333-4333-8333-333333333333","name":"docker-desktop","basePath":fixture.0.join("desktop"),"version":2,"vhdFileName":"ext4.vhdx"});
            fs::create_dir(fixture.0.join("desktop")).unwrap();
            fs::write(fixture.0.join("desktop/ext4.vhdx"), b"desktop data").unwrap();
            fs::write(fixture.0.join("settings.json"), b"application settings").unwrap();
            let entries = RefCell::new(vec![entry, other.clone()]);
            let mut recovery = recovery_plan(root.clone(), &entries.borrow()).unwrap();
            assert!(!root.join("mutation.lock").exists());
            assert!(remove_data(
                &mut recovery,
                false,
                || panic!("not approved"),
                || panic!("not approved")
            )
            .is_err());
            assert!(root.join("wsl/ext4.vhdx").is_file());
            remove_data(
                &mut recovery,
                true,
                || Ok(entries.borrow().clone()),
                || {
                    entries.borrow_mut().remove(0);
                    fs::remove_file(root.join("wsl/ext4.vhdx")).unwrap();
                    Ok(())
                },
            )
            .unwrap();
            assert!(!root.exists());
            assert_eq!(*entries.borrow(), vec![other]);
            assert_eq!(
                fs::read(fixture.0.join("desktop/ext4.vhdx")).unwrap(),
                b"desktop data"
            );
            assert_eq!(
                fs::read(fixture.0.join("settings.json")).unwrap(),
                b"application settings"
            );
        }
    }

    #[test]
    fn recovery_handles_orphaned_disk_partial_install_and_missing_registered_directory() {
        for scenario in 0..3 {
            let fixture = Fixture::new();
            let (root, entry) = fixture.owned();
            fs::remove_file(root.join("ownership.json")).unwrap();
            let entries = RefCell::new(if scenario == 2 { vec![entry] } else { vec![] });
            if scenario > 0 {
                fs::remove_file(root.join("wsl/ext4.vhdx")).unwrap();
            }
            if scenario == 2 {
                fs::remove_file(root.join("mutation.lock")).unwrap();
                fs::remove_dir(root.join("wsl")).unwrap();
                fs::remove_dir(&root).unwrap();
            }
            let mut recovery = recovery_plan(root.clone(), &entries.borrow()).unwrap();
            let calls = Cell::new(0);
            remove_data(
                &mut recovery,
                true,
                || Ok(entries.borrow().clone()),
                || {
                    calls.set(calls.get() + 1);
                    entries.borrow_mut().clear();
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(calls.get(), usize::from(scenario == 2));
            assert!(!root.exists());
        }
    }

    #[test]
    fn recovery_blocks_foreign_paths_owners_shared_registrations_and_unexpected_files() {
        for scenario in 0..9 {
            let fixture = Fixture::new();
            let (root, mut entry) = fixture.owned();
            fs::remove_file(root.join("ownership.json")).unwrap();
            let mut extra = None;
            match scenario {
                0 => entry["basePath"] = json!(fixture.0.join("foreign/wsl")),
                1 => entry["name"] = json!("dockslate"),
                2 => entry["version"] = json!(1),
                3 => entry["vhdFileName"] = json!("other.vhdx"),
                4 => {
                    fs::write(root.join("ownership.json"), br#"{"owner":"OtherApp"}"#).unwrap();
                }
                5 => {
                    let mut shared = entry.clone();
                    shared["name"] = json!("Ubuntu");
                    shared["id"] = json!("33333333-3333-4333-8333-333333333333");
                    extra = Some(shared);
                }
                6 => {
                    fs::write(root.join("do-not-delete.txt"), b"unknown").unwrap();
                }
                7 => {
                    fs::write(root.join("wsl/other.vhdx"), b"unknown disk").unwrap();
                }
                _ => {
                    fs::write(root.join("operation.json.invalid.tmp"), b"unknown").unwrap();
                }
            }
            let mut entries = vec![entry];
            if let Some(extra) = extra {
                entries.push(extra);
            }
            assert!(
                recovery_plan(root.clone(), &entries).is_err(),
                "scenario {scenario}"
            );
            assert!(root.join("wsl/ext4.vhdx").is_file());
        }
    }

    #[test]
    fn recovery_revalidates_registration_and_never_deletes_disk_after_unregister_failure() {
        for scenario in 0..3 {
            let fixture = Fixture::new();
            let (root, entry) = fixture.owned();
            fs::remove_file(root.join("ownership.json")).unwrap();
            let mut recovery = recovery_plan(root.clone(), &[entry.clone()]).unwrap();
            let mut current = entry;
            if scenario == 0 {
                current["id"] = json!("33333333-3333-4333-8333-333333333333");
            }
            let calls = Cell::new(0);
            assert!(remove_data(
                &mut recovery,
                true,
                || Ok(vec![current.clone()]),
                || {
                    calls.set(calls.get() + 1);
                    if scenario == 1 {
                        Err("WSL timeout".into())
                    } else {
                        Ok(())
                    }
                }
            )
            .is_err());
            assert_eq!(calls.get(), usize::from(scenario > 0));
            assert!(root.join("wsl/ext4.vhdx").is_file());
        }
    }

    #[test]
    fn recovery_preserves_busy_disks_and_locks() {
        let fixture = Fixture::new();
        let (root, _) = fixture.owned();
        fs::remove_file(root.join("ownership.json")).unwrap();
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(root.join("mutation.lock"))
            .unwrap();
        assert!(recovery_plan(root.clone(), &[]).is_err());
        drop(lock);
        let mut recovery = recovery_plan(root.clone(), &[]).unwrap();
        let disk = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(root.join("wsl/ext4.vhdx"))
            .unwrap();
        assert!(remove_data(
            &mut recovery,
            true,
            || Ok(vec![]),
            || panic!("orphaned disk")
        )
        .is_err());
        assert!(root.join("wsl/ext4.vhdx").is_file());
        drop(disk);
    }
}
