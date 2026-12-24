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
