use super::*;

pub(super) fn plain(path: &Path) -> Result<(), String> {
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
pub(super) fn pin(path: &Path, directory: bool) -> Result<File, String> {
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
pub(super) fn display(path: &Path) -> Result<String, String> {
    Ok(path
        .to_str()
        .ok_or("파일 경로 인코딩을 확인할 수 없습니다.")?
        .strip_prefix("\\\\?\\")
        .unwrap_or(path.to_str().unwrap_or(""))
        .into())
}
pub(super) fn local_drive(value: &str) -> Result<(), String> {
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
pub(super) fn selected_path(value: &str) -> Result<(PathBuf, PathBuf, Vec<File>, Vec<u8>), String> {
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
pub(super) fn selected<'a>(guard: &'a mut Option<Selection>, id: &str) -> Result<&'a mut Selection, String> {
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
