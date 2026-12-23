use serde::{Deserialize, Serialize};
use std::sync::{atomic::{AtomicBool, Ordering}, Mutex};
use tauri::{AppHandle, Manager, WebviewWindow};

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Saved {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    maximized: bool,
}

static LAST: Mutex<Option<Saved>> = Mutex::new(None);
static MAXIMIZE_ON_SHOW: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
mod placement {
    use super::Saved;
    use std::{ffi::c_void, path::PathBuf};

    #[repr(C)]
    struct WindowPlacement {
        length: u32,
        flags: u32,
        show: u32,
        minimized: [i32; 2],
        maximized: [i32; 2],
        normal: [i32; 4],
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetWindowPlacement(window: *mut c_void, value: *mut WindowPlacement) -> i32;
        fn SetWindowPlacement(window: *mut c_void, value: *const WindowPlacement) -> i32;
    }

    fn query(window: *mut c_void) -> Option<WindowPlacement> {
        let mut value: WindowPlacement = unsafe { std::mem::zeroed() };
        value.length = std::mem::size_of::<WindowPlacement>() as u32;
        (unsafe { GetWindowPlacement(window, &mut value) } != 0).then_some(value)
    }

    pub fn read(window: *mut c_void, maximized: bool) -> Option<Saved> {
        let value = query(window)?;
        let [left, top, right, bottom] = value.normal;
        let maximized = maximized || value.show == 3 || (value.show == 2 && value.flags & 2 != 0);
        Some(Saved { left, top, right, bottom, maximized })
    }

    pub fn apply(window: *mut c_void, saved: Saved) {
        for _ in 0..2 {
            let Some(mut value) = query(window) else { return };
            value.flags = 0;
            value.show = 0;
            value.normal = [saved.left, saved.top, saved.right, saved.bottom];
            if unsafe { SetWindowPlacement(window, &value) } == 0 { return; }
        }
    }

    pub fn path() -> Option<PathBuf> {
        Some(crate::desktop::app_data_directory(false).ok()?.join("DockSlateData/window.json"))
    }
}

fn valid(saved: &Saved) -> bool {
    let width = i64::from(saved.right) - i64::from(saved.left);
    let height = i64::from(saved.bottom) - i64::from(saved.top);
    (400..=32_000).contains(&width) && (300..=32_000).contains(&height)
}

#[cfg(windows)]
pub fn save(window: &WebviewWindow) {
    if crate::installer_setup_mode() { return; }
    let Ok(handle) = window.hwnd() else { return };
    let maximized = MAXIMIZE_ON_SHOW.load(Ordering::Acquire) || window.is_maximized().unwrap_or(false);
    let Some(current) = placement::read(handle.0, maximized).filter(valid) else { return };
    let Ok(mut last) = LAST.lock() else { return };
    if *last == Some(current) { return; }
    let Some(path) = placement::path() else { return };
    let Some(folder) = path.parent() else { return };
    let temporary = folder.join(format!("window-{}.tmp", std::process::id()));
    let saved = std::fs::create_dir_all(folder)
        .and_then(|_| std::fs::write(&temporary, serde_json::to_vec(&current).unwrap_or_default()))
        .and_then(|_| std::fs::rename(&temporary, &path));
    match saved {
        Ok(()) => *last = Some(current),
        Err(error) => {
            let _ = std::fs::remove_file(temporary);
            eprintln!("DockSlate window position: {error}");
        }
    }
}

#[cfg(not(windows))]
pub fn save(_: &WebviewWindow) {}

pub fn save_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") { save(&window); }
}

pub fn restore(app: &AppHandle, visible: bool) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window("main") else { return Ok(()) };
    #[cfg(windows)]
    if !crate::installer_setup_mode() {
        let saved = placement::path()
            .and_then(|path| std::fs::metadata(&path).ok().filter(|file| file.len() <= 4096).and_then(|_| std::fs::read(path).ok()))
            .and_then(|bytes| serde_json::from_slice::<Saved>(&bytes).ok())
            .filter(valid);
        if let Some(saved) = saved {
            placement::apply(window.hwnd()?.0, saved);
            MAXIMIZE_ON_SHOW.store(saved.maximized, Ordering::Release);
            if let Ok(mut last) = LAST.lock() { *last = Some(saved); }
        }
    }
    if visible { reveal(&window)?; }
    Ok(())
}

pub fn reveal(window: &WebviewWindow) -> tauri::Result<()> {
    window.show()?;
    if MAXIMIZE_ON_SHOW.swap(false, Ordering::AcqRel) { window.maximize()?; }
    Ok(())
}
