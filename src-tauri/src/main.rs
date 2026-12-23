#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(all(not(debug_assertions), dev))]
compile_error!("Release GUI builds require embedded frontend assets. Use corepack pnpm run desktop:build or --features tauri/custom-protocol.");

mod builds;
mod cli_platform;
mod compose;
mod contracts;
mod container_tools;
mod container_edit;
mod desktop;
mod docker;
mod docker_ops;
mod engine_events;
mod host_ports;
mod image_build;
mod image_pull;
mod image_removal;
mod live_logs;
mod pipe;
mod previews;
mod process;
mod resources;
mod runtime;
mod security;
mod transport;
mod startup;
#[cfg(test)]
mod security_tests;
mod tray;
mod window_state;
mod volumes;
mod wsl;

use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};
use tauri::{Emitter, Manager};

static MUTATION: Mutex<()> = Mutex::new(());
static EXIT_PENDING: AtomicBool = AtomicBool::new(false);
static INSTALLER_SETUP: AtomicBool = AtomicBool::new(false);
static AUTO_START_ALLOWED: AtomicBool = AtomicBool::new(true);
static ENGINE_FROM_LOGIN: AtomicBool = AtomicBool::new(false);

#[tauri::command]
fn desktop_tray_language(app: tauri::AppHandle, language: String) -> Result<(), String> {
    tray::set_language(&app, &language)
}

#[tauri::command]
fn desktop_edit_menu(window: tauri::WebviewWindow, editable: bool) -> Result<(), String> {
    use tauri::menu::{Menu, PredefinedMenuItem};
    let copy = PredefinedMenuItem::copy(&window, None).map_err(|error| error.to_string())?;
    let select_all = PredefinedMenuItem::select_all(&window, None).map_err(|error| error.to_string())?;
    let menu = if editable {
        let cut = PredefinedMenuItem::cut(&window, None).map_err(|error| error.to_string())?;
        let paste = PredefinedMenuItem::paste(&window, None).map_err(|error| error.to_string())?;
        Menu::with_items(&window, &[&cut, &copy, &paste, &select_all])
    } else { Menu::with_items(&window, &[&copy, &select_all]) }.map_err(|error| error.to_string())?;
    window.popup_menu(&menu).map_err(|error| error.to_string())
}

fn request_exit(app: &tauri::AppHandle, code: i32) {
    let guard = MUTATION.try_lock();
    let blocked = if docker::is_pulling() {
        Some("이미지나 파일을 전송하는 중입니다. 완료 후 앱을 종료할 수 있습니다.")
    } else if image_build::is_building() {
        Some("이미지 빌드가 진행 중입니다. 완료 후 앱을 종료할 수 있습니다.")
    } else if volumes::is_busy() || builds::is_busy() || compose::is_busy() {
        Some("파일 전송 중입니다. 완료 후 앱을 종료할 수 있습니다.")
    } else if wsl::is_compacting() {
        Some("VHDX 압축이 진행 중이므로 앱을 종료할 수 없습니다.")
    } else if runtime::is_mutating() {
        Some("엔진 설치 또는 상태 변경이 진행 중입니다. 완료 결과를 확인할 때까지 앱을 종료할 수 없습니다.")
    } else if guard.is_err() {
        Some("선택한 작업이 진행 중입니다. 완료 후 앱을 종료할 수 있습니다.")
    } else {
        None
    };
    if let Some(reason) = blocked {
        tray::show_window(app);
        let _ = app.emit("close-blocked", reason);
        return;
    }
    EXIT_PENDING.store(true, Ordering::Release);
    window_state::save_main(app);
    app.exit(code);
}

#[tauri::command]
async fn startup_settings() -> Result<Value, String> {
    read(|| {
        let mut value = startup::settings()?;
        value["autoStartAllowed"] = Value::Bool(AUTO_START_ALLOWED.load(Ordering::Acquire));
        value["engineFromLogin"] = Value::Bool(ENGINE_FROM_LOGIN.load(Ordering::Acquire));
        Ok(value)
    }).await
}

#[tauri::command]
async fn startup_set(start_engine: bool, start_app: bool) -> Result<Value, String> {
    mutate(move || {
        let mut value = startup::set(start_engine, start_app)?;
        value["autoStartAllowed"] = Value::Bool(AUTO_START_ALLOWED.load(Ordering::Acquire));
        value["engineFromLogin"] = Value::Bool(ENGINE_FROM_LOGIN.load(Ordering::Acquire));
        Ok(value)
    }).await
}

#[tauri::command]
fn host_ports_status(refresh: bool) -> Result<Value, String> {
    host_ports::status(refresh)
}

#[tauri::command]
async fn host_ports_set(enabled: bool, approved: bool) -> Result<Value, String> {
    mutate(move || host_ports::set_enabled(enabled, approved)).await
}

#[tauri::command]
async fn host_ports_set_exception(port: u16, exception: Option<host_ports::Exception>, approved: bool) -> Result<Value, String> {
    mutate(move || host_ports::set_exception(port, exception, approved)).await
}

#[tauri::command]
async fn host_ports_firewall(address: String, port: u16, allow: bool, approved: bool) -> Result<Value, String> {
    mutate(move || host_ports::firewall(address, port, allow, approved)).await
}

async fn read<F>(operation: F) -> Result<Value, String>
where
    F: FnOnce() -> Result<Value, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(operation)
        .await
        .map_err(|error| error.to_string())?
}

fn admit() -> Result<std::sync::MutexGuard<'static, ()>, String> {
    let guard = MUTATION
        .try_lock()
        .map_err(|_| "다른 작업이 진행 중입니다".to_string())?;
    if EXIT_PENDING.load(Ordering::Acquire) {
        return Err("DockSlate가 종료 중입니다.".into());
    }
    if wsl::is_compacting() {
        return Err("VHDX 압축이 진행 중입니다".into());
    }
    if runtime::is_mutating() {
        return Err("엔진 설치 또는 상태 변경이 진행 중입니다".into());
    }
    if volumes::is_busy() || builds::is_busy() || compose::is_busy() {
        return Err("파일 전송 작업이 진행 중입니다. 완료 후 다시 시도하세요.".into());
    }
    if image_build::is_building() {
        return Err("이미지 빌드가 진행 중입니다. 완료 후 다시 시도하세요.".into());
    }
    Ok(guard)
}

async fn mutate<F>(operation: F) -> Result<Value, String>
where
    F: FnOnce() -> Result<Value, String> + Send + 'static,
{
    read(move || {
        let _guard = admit()?;
        operation()
    })
    .await
}

async fn transfer<F>(operation: F) -> Result<Value, String>
where
    F: FnOnce() -> Result<Value, String> + Send + 'static,
{
    read(move || {
        drop(admit()?);
        operation()
    })
    .await
}

#[tauri::command]
async fn container_top(id: String) -> Result<Value, String> {
    read(move || docker_ops::container_top(id)).await
}
#[tauri::command]
async fn container_changes(id: String) -> Result<Value, String> {
    read(move || docker_ops::container_changes(id)).await
}
#[tauri::command]
async fn container_commit(id: String, reference: String) -> Result<Value, String> {
    mutate(move || docker_ops::container_commit(id, reference)).await
}
#[tauri::command]
async fn container_copy(id: String, path: String, direction: String) -> Result<Value, String> {
    transfer(move || docker_ops::container_copy(id, path, direction)).await
}
#[tauri::command]
async fn image_tag(id: String, reference: String) -> Result<Value, String> {
    mutate(move || docker_ops::image_tag(id, reference)).await
}
#[tauri::command]
async fn image_push(reference: String, approved: bool) -> Result<Value, String> {
    transfer(move || docker_ops::image_push(reference, approved)).await
}
#[tauri::command]
async fn registry_list() -> Result<Value, String> {
    read(docker_ops::registry_list).await
}
#[tauri::command]
async fn registry_login(server: String, username: String, password: String) -> Result<Value, String> {
    mutate(move || docker_ops::registry_login(server, username, password)).await
}
#[tauri::command]
async fn registry_logout(server: String) -> Result<Value, String> {
    mutate(move || docker_ops::registry_logout(server)).await
}
#[tauri::command]
async fn project_logs(project: String) -> Result<Value, String> {
    read(move || docker_ops::project_logs(project)).await
}
#[tauri::command]
async fn network_attach(id: String, container: String, connect: bool) -> Result<Value, String> {
    mutate(move || resources::network_attach(id, container, connect)).await
}
#[tauri::command]
async fn image_build_cancel(id: String) -> Result<Value, String> {
    read(move || image_build::cancel(id)).await
}

#[tauri::command]
async fn container_program_version(id: String, program: String) -> Result<Value, String> {
    read(move || container_tools::program_version(id, program).map(Value::String)).await
}
#[tauri::command]
async fn container_files(id: String, path: String) -> Result<Value, String> {
    read(move || container_tools::files(id, path)).await
}

#[tauri::command]
async fn container_file_preview(id: String, path: String) -> Result<Value, String> {
    read(move || container_tools::file_preview(id, path)).await
}
#[tauri::command]
async fn terminal_open(id: String, shell: String, cols: u16, rows: u16) -> Result<Value, String> {
    read(move || container_tools::terminal_open(id, shell, cols, rows)).await
}
#[tauri::command]
async fn terminal_read(session_id: String, cursor: u64) -> Result<Value, String> {
    read(move || container_tools::terminal_read(session_id, cursor)).await
}
#[tauri::command]
async fn terminal_input(session_id: String, data: String) -> Result<Value, String> {
    read(move || container_tools::terminal_input(session_id, data)).await
}
#[tauri::command]
async fn terminal_resize(session_id: String, cols: u16, rows: u16) -> Result<Value, String> {
    read(move || container_tools::terminal_resize(session_id, cols, rows)).await
}
#[tauri::command]
async fn terminal_close(session_id: String) -> Result<Value, String> {
    read(move || container_tools::terminal_close(session_id)).await
}

#[tauri::command]
async fn volumes_list() -> Result<Value, String> {
    read(volumes::list).await
}
#[tauri::command]
async fn volume_inspect(name: String) -> Result<Value, String> {
    read(move || volumes::inspect(name)).await
}
#[tauri::command]
async fn volume_create(name: String) -> Result<Value, String> {
    mutate(move || volumes::create(name)).await
}
#[tauri::command]
async fn volume_clone(name: String, destination: String) -> Result<Value, String> {
    mutate(move || volumes::clone_volume(name, destination)).await
}
#[tauri::command]
async fn volume_browse(name: String, path: String) -> Result<Value, String> {
    read(move || volumes::browse(name, path)).await
}
#[tauri::command]
async fn volume_file_preview(name: String, path: String) -> Result<Value, String> {
    read(move || volumes::file_preview(name, path)).await
}
#[tauri::command]
async fn volume_pick_archive(purpose: String) -> Result<Value, String> {
    read(move || volumes::pick_archive(purpose)).await
}
#[tauri::command]
async fn volume_export(name: String, archive_token: String) -> Result<Value, String> {
    mutate(move || volumes::export(name, archive_token)).await
}
#[tauri::command]
async fn volume_import_preview(
    name: String,
    archive_token: String,
    mode: String,
) -> Result<Value, String> {
    read(move || volumes::import_preview(name, archive_token, mode)).await
}
#[tauri::command]
async fn volume_destructive_preview(kind: String, name: String) -> Result<Value, String> {
    read(move || volumes::destructive_preview(kind, name)).await
}
#[tauri::command]
async fn volume_execute(token: String, approved: bool) -> Result<Value, String> {
    mutate(move || volumes::execute(token, approved)).await
}
#[tauri::command]
async fn discard_preview(kind: String, token: String) -> Result<Value, String> {
    read(move || previews::discard(&kind, &token)).await
}
#[tauri::command]
async fn volume_discard_preview(token: String) -> Result<Value, String> {
    read(move || volumes::discard_preview(token)).await
}
#[tauri::command]
async fn volume_job_status(id: String) -> Result<Value, String> {
    read(move || volumes::job_status(id)).await
}
#[tauri::command]
async fn builds_snapshot() -> Result<Value, String> {
    read(builds::snapshot).await
}
#[tauri::command]
async fn builds_builder_inspect(name: String) -> Result<Value, String> {
    read(move || builds::builder_inspect(name)).await
}
#[tauri::command]
async fn builds_history_list(builder: String) -> Result<Value, String> {
    read(move || builds::history_list(builder)).await
}
#[tauri::command]
async fn builds_history_detail(
    builder: String,
    reference: String,
    imported_id: Option<String>,
) -> Result<Value, String> {
    read(move || builds::history_detail(builder, reference, imported_id)).await
}
#[tauri::command]
async fn builds_builder_change(
    request: builds::BuilderRequest,
    approved: bool,
) -> Result<Value, String> {
    mutate(move || builds::builder_change(request, approved)).await
}
#[tauri::command]
async fn builds_transfer_start(
    request: builds::TransferRequest,
    approved: bool,
) -> Result<Value, String> {
    mutate(move || builds::transfer_start(request, approved)).await
}
#[tauri::command]
async fn builds_transfer_status(id: String) -> Result<Value, String> {
    read(move || builds::transfer_status(id)).await
}
#[tauri::command]
async fn builds_imported_delete(archive_id: String, approved: bool) -> Result<Value, String> {
    mutate(move || builds::imported_delete(archive_id, approved)).await
}
#[tauri::command]
async fn builds_pick_file(save: bool) -> Result<Value, String> {
    read(move || builds::pick_file(save)).await
}

#[tauri::command]
async fn engine_status() -> Result<Value, String> {
    read(docker::engine_status).await
}
#[tauri::command]
async fn docker_events_snapshot(mask: u8) -> Result<Value, String> {
    read(move || docker::events_snapshot(mask)).await
}
#[tauri::command]
async fn engine_events_start(app: tauri::AppHandle, stream_id: String, engine_id: String) -> Result<Value, String> {
    read(move || engine_events::start(app, stream_id, engine_id)).await
}
#[tauri::command]
async fn engine_events_stop(stream_id: String) -> Result<Value, String> {
    read(move || engine_events::stop(stream_id)).await
}
#[tauri::command]
async fn dashboard_snapshot(include_wsl: Option<bool>) -> Result<Value, String> {
    read(move || {
        let mut snapshot = docker::dashboard_snapshot(include_wsl.unwrap_or(true))?;
        snapshot["installer_setup_mode"] = serde_json::json!({"Ok":installer_setup_mode()});
        Ok(snapshot)
    }).await
}
#[tauri::command]
fn installer_setup_mode() -> bool {
    INSTALLER_SETUP.load(Ordering::Acquire)
}

fn installer_cli_output(arguments: &[&str], output: Result<std::process::Output, String>) -> Result<String, String> {
    let failure = |reason: &str| format!(
        "Windows Docker CLI verification failed: {}.\n{reason}\nSetup is not complete.",
        arguments.join(" ")
    );
    let output = output.map_err(|error| failure(&error))?;
    let value = std::str::from_utf8(&output.stdout).ok().map(str::trim);
    if !output.status.success() || value == Some("") {
        let detail = if output.stderr.is_empty() { &output.stdout } else { &output.stderr };
        let detail: String = String::from_utf8_lossy(detail).chars()
            .filter(|value| !value.is_control() || matches!(value, '\n' | '\t'))
            .take(2000).collect();
        let code = output.status.code().map(|code| code.to_string()).unwrap_or_else(|| "terminated".into());
        return Err(failure(&format!("Exit code: {code}. {}", if detail.trim().is_empty() { "Required output is missing." } else { detail.trim() })));
    }
    value.map(str::to_owned)
        .ok_or_else(|| failure("The Windows Docker CLI returned invalid UTF-8 output."))
}

#[tauri::command]
async fn installer_setup_finish(app: tauri::AppHandle) -> Result<(), String> {
    if !installer_setup_mode() {
        return Err("This command is only available during installer setup.".into());
    }
    read(|| {
        if runtime::is_mutating() {
            return Err("Docker Engine setup is still running.".into());
        }
        let runtime = runtime::inspect_status()?;
        if runtime["state"] != "running" || runtime["keeperVerified"] != true {
            return Err("The owned Docker Engine runtime is not running and verified.".into());
        }
        let engine = docker::connected()?;
        let executable = std::env::current_exe().map_err(|error| error.to_string())?;
        cli_platform::ensure_proxy(&executable)?;
        let cli = executable.parent().ok_or("The installed application directory is unavailable.")?.join("bin/docker.exe");
        if !cli.is_file() {
            return Err("The installed Windows Docker CLI is missing.".into());
        }
        let path_check = include_str!("../scripts/cli-registration.ps1");
        let path_output = process::execute(
            &runtime::system_directory()?.join("WindowsPowerShell/v1.0/powershell.exe"),
            &["-NoLogo".into(), "-NoProfile".into(), "-NonInteractive".into(), "-Command".into(), path_check.into()],
            Some(cli.to_str().ok_or("The installed Windows Docker CLI path is invalid.")?.as_bytes()),
            std::time::Duration::from_secs(30),
            64 * 1024,
        )?;
        if !path_output.status.success() || path_output.stdout != b"verified" {
            return Err(format!("Windows docker command registration could not be verified: {} Setup is not complete.", String::from_utf8_lossy(&path_output.stderr).trim()));
        }
        let info = ["info", "--format", "{{.ID}}"];
        let args: Vec<String> = info.iter().map(|argument| (*argument).into()).collect();
        let identity = installer_cli_output(&info, process::execute(&cli, &args, None, std::time::Duration::from_secs(30), 64 * 1024))?;
        if identity != engine.identity {
            return Err("The Windows Docker CLI is connected to a different engine. Setup is not complete.".into());
        }
        let checks: [&[&str]; 2] = [&["compose", "version", "--short"], &["buildx", "version"]];
        let outputs = std::thread::scope(|scope| {
            let cli = &cli;
            checks.map(|arguments| scope.spawn(move || {
                let args: Vec<String> = arguments.iter().map(|argument| (*argument).into()).collect();
                process::execute(cli, &args, None, std::time::Duration::from_secs(30), 64 * 1024)
            })).map(|worker| worker.join().unwrap_or_else(|_| Err("Windows Docker CLI verification worker failed.".into())))
        });
        for (arguments, output) in checks.into_iter().zip(outputs) {
            installer_cli_output(arguments, output)?;
        }
        let windows_endpoint = cli_platform::endpoint()?;
        Ok(serde_json::json!({"verified":true,"windowsEndpoint":windows_endpoint}))
    }).await?;
    app.exit(0);
    Ok(())
}
#[tauri::command]
async fn overview() -> Result<Value, String> {
    read(docker::overview).await
}
#[tauri::command]
async fn containers_list() -> Result<Value, String> {
    read(docker::containers_list).await
}
#[tauri::command]
async fn container_inspect(id: String) -> Result<Value, String> {
    read(move || docker::container_inspect(id)).await
}
#[tauri::command]
async fn container_edit_read(id: String) -> Result<Value, String> { read(move || container_edit::read(id)).await }
#[tauri::command]
async fn container_edit_preview(request: container_edit::Request) -> Result<Value, String> { read(move || container_edit::preview(request)).await }
#[tauri::command]
async fn container_edit_execute(token: String, approved: bool) -> Result<Value, String> { mutate(move || container_edit::execute(token, approved)).await }
#[tauri::command]
async fn container_stats(id: String) -> Result<Value, String> {
    read(move || docker::container_stats(id)).await
}
#[tauri::command]
async fn containers_metrics(ids: Vec<String>) -> Result<Value, String> {
    read(move || docker::containers_metrics(ids)).await
}
#[tauri::command]
async fn container_open_port(
    id: String,
    private_port: u16,
    public_port: u16,
) -> Result<Value, String> {
    read(move || docker::container_open_port(id, private_port, public_port)).await
}
#[tauri::command]
async fn container_action(id: String, action: String) -> Result<Value, String> {
    mutate(move || docker::container_action(id, action)).await
}
#[tauri::command]
async fn containers_action(ids: Vec<String>, action: String) -> Result<Value, String> {
    mutate(move || docker::containers_action(ids, action)).await
}
#[tauri::command]
async fn container_project_action(project: String, action: String) -> Result<Value, String> {
    mutate(move || docker::container_project_action(project, action)).await
}
#[tauri::command]
async fn container_run(
    image_id: String,
    name: String,
    ports: Vec<docker::ContainerPort>,
    options: Option<docker::ContainerOptions>,
) -> Result<Value, String> {
    mutate(move || docker::container_run(image_id, name, ports, options)).await
}
#[tauri::command]
async fn networks_list() -> Result<Value, String> {
    read(resources::networks_list).await
}
#[tauri::command]
async fn network_create(name: String, internal: bool, subnet: Option<String>, gateway: Option<String>) -> Result<Value, String> {
    mutate(move || resources::network_create(name, internal, subnet.unwrap_or_default(), gateway.unwrap_or_default())).await
}
#[tauri::command]
async fn container_logs(id: String) -> Result<Value, String> {
    read(move || docker::container_logs(id)).await
}
#[tauri::command]
async fn container_logs_start(
    app: tauri::AppHandle,
    id: String,
    stream_id: String,
) -> Result<Value, String> {
    read(move || live_logs::start(app, id, stream_id)).await
}
#[tauri::command]
async fn container_logs_stop(stream_id: String) -> Result<Value, String> {
    read(move || live_logs::stop(stream_id)).await
}
#[tauri::command]
async fn images_list() -> Result<Value, String> {
    read(docker::images_list).await
}
#[tauri::command]
async fn image_details(id: String) -> Result<Value, String> {
    read(move || docker::image_details(id)).await
}
#[tauri::command]
async fn image_search(term: String) -> Result<Value, String> {
    read(move || docker::image_search(term)).await
}
#[tauri::command]
async fn image_pull(
    app: tauri::AppHandle,
    reference: String,
    request_id: Option<String>,
) -> Result<Value, String> {
    let request_id = request_id.unwrap_or_default();
    if request_id.len() > 128
        || !request_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
    {
        return Err("Invalid image pull request identifier".into());
    }
    transfer(move || {
        docker::image_pull_with_progress(reference, move |mut progress| {
            progress["requestId"] = Value::String(request_id.clone());
            let _ = app.emit("image-pull-progress", progress);
        })
    })
    .await
}
#[tauri::command]
async fn image_build_start(
    context_path: String,
    dockerfile: String,
    tag: String,
    no_cache: bool,
) -> Result<Value, String> {
    mutate(move || image_build::start(context_path, dockerfile, tag, no_cache)).await
}
#[tauri::command]
async fn image_build_status(id: String, log_version: Option<u64>) -> Result<Value, String> {
    read(move || image_build::status(id, log_version)).await
}
#[tauri::command]
async fn image_build_pick_context() -> Result<Value, String> {
    read(image_build::pick_context).await
}
#[tauri::command]
async fn disk_usage() -> Result<Value, String> {
    read(docker::disk_usage).await
}
#[tauri::command]
async fn destructive_preview(request: Value) -> Result<Value, String> {
    read(move || docker::destructive_preview(request)).await
}
#[tauri::command]
async fn destructive_execute(app: tauri::AppHandle, token: String, approved: bool, request_id: Option<String>) -> Result<Value, String> {
    let request_id = request_id.unwrap_or_default();
    if request_id.len() > 128 || !request_id.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte)) {
        return Err("Invalid cleanup request identifier".into());
    }
    mutate(move || docker::destructive_execute(token, approved, move |mut progress| {
        progress["requestId"] = Value::String(request_id.clone());
        let _ = app.emit("destructive-progress", progress);
    })).await
}
#[tauri::command]
async fn wsl_inventory() -> Result<Value, String> {
    read(wsl::inventory).await
}
#[tauri::command]
async fn wsl_preview(disk_id: String) -> Result<Value, String> {
    read(move || wsl::preview(disk_id)).await
}
#[tauri::command]
async fn wsl_shutdown_preview(disk_id: String) -> Result<Value, String> {
    read(move || wsl::shutdown_preview(disk_id)).await
}
#[tauri::command]
async fn wsl_shutdown(token: String, approved: bool) -> Result<Value, String> {
    mutate(move || { if approved { engine_events::close_all()?; } wsl::shutdown(token, approved) }).await
}
#[tauri::command]
async fn wsl_compact(token: String, approved: bool) -> Result<Value, String> {
    mutate(move || { if approved { engine_events::close_all()?; } wsl::compact(token, approved) }).await
}

#[tauri::command]
async fn runtime_status() -> Result<Value, String> {
    read(runtime::status).await
}
#[tauri::command]
async fn runtime_install_preview() -> Result<Value, String> {
    read(runtime::installation_preview).await
}
#[tauri::command]
async fn runtime_install(
    token: String,
    approved: bool,
    start_engine: Option<bool>,
) -> Result<Value, String> {
    mutate(move || runtime::install(token, approved, start_engine.unwrap_or(false))).await
}
#[tauri::command]
async fn runtime_start(approved: bool) -> Result<Value, String> {
    mutate(move || runtime::start(approved)).await
}
#[tauri::command]
async fn runtime_reinstall(approved: bool, korean: bool) -> Result<Value, String> {
    mutate(move || {
        if approved {
            engine_events::close_all()?;
            container_tools::close_all();
            live_logs::close_all();
        }
        runtime::reinstall(approved, korean)
    }).await
}
#[tauri::command]
async fn runtime_stop(approved: bool) -> Result<Value, String> {
    mutate(move || {
        if approved {
            engine_events::close_all()?;
            container_tools::close_all();
            live_logs::close_all();
        }
        runtime::stop(approved)
    })
    .await
}

#[tauri::command]
async fn desktop_restart_elevated(app: tauri::AppHandle, approved: bool) -> Result<Value, String> {
    mutate(move || {
        if docker::is_pulling() {
            return Err("이미지나 파일을 전송하는 중입니다. 완료된 뒤 다시 시도해 주세요.".into());
        }
        window_state::save_main(&app);
        let result = desktop::restart_elevated(approved)?;
        if result["started"] == true {
            EXIT_PENDING.store(true, Ordering::Release);
            app.exit(0);
        }
        Ok(result)
    })
    .await
}

#[tauri::command]
async fn desktop_open_windows_features() -> Result<Value, String> {
    read(desktop::open_windows_features).await
}

fn verify_read_only(report: &str, context: &tauri::Context<tauri::Wry>) -> Result<(), String> {
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    let output = cwd.join(report);
    if report != "docs/results/native-verification.json" {
        return Err("검증 보고서는 지정된 프로젝트 결과 파일에만 저장할 수 있습니다".into());
    }
    if tauri::is_dev() || context.assets().get(&"index.html".into()).is_none() {
        return Err("배포용 화면이 EXE에 내장되지 않았습니다. corepack pnpm run desktop:build로 다시 빌드하세요.".into());
    }
    let result = serde_json::json!({
        "frontendEmbedded": true,
        "engine": docker::engine_status(),
        "containers": docker::containers_list(),
        "images": docker::images_list(),
        "diskUsage": docker::disk_usage(),
        "wsl": wsl::inventory(),
        "invalidDiskPreview": wsl::preview("dockslate-invalid-verification-disk".into()),
        "unapprovedDelete": docker::destructive_execute("invalid-verification-token".into(), false, |_| {}),
        "unapprovedCompact": wsl::compact("invalid-verification-token".into(), false),
        "invalidPull": docker::image_pull("--invalid-reference".into()),
        "runtime": runtime::status(),
        "runtimeInstallPreview": runtime::installation_preview(),
        "unapprovedRuntimeInstall": runtime::install("invalid-verification-token".into(), false, false),
        "unapprovedRuntimeStart": runtime::start(false),
        "unapprovedRuntimeStop": runtime::stop(false),
        "unapprovedDesktopElevation": desktop::restart_elevated(false),
        "mode": "read-only; no valid mutation token or approved destructive operation"
    });
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    std::fs::write(
        output,
        serde_json::to_vec_pretty(&result).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())
}

#[tauri::command]
async fn network_delete_preview(id: String) -> Result<Value, String> {
    mutate(move || resources::network_delete_preview(id)).await
}
#[tauri::command]
async fn network_delete_execute(token: String, approved: bool) -> Result<Value, String> {
    mutate(move || resources::network_delete_execute(token, approved)).await
}
#[tauri::command]
async fn image_removal_preview(
    id: String,
    delete_referencing_containers: bool,
) -> Result<Value, String> {
    read(move || image_removal::preview(id, delete_referencing_containers)).await
}
#[tauri::command]
async fn image_removal_execute(token: String, approved: bool) -> Result<Value, String> {
    mutate(move || image_removal::execute(token, approved)).await
}
#[tauri::command]
async fn compose_pick_file(kind: String) -> Result<Value, String> {
    read(move || compose::pick_file(kind)).await
}
#[tauri::command]
async fn compose_pick_env_file(id: String) -> Result<Value, String> {
    read(move || compose::pick_env_file(id)).await
}
#[tauri::command]
async fn compose_preview(
    id: String,
    approved: bool,
    values: Option<BTreeMap<String, String>>,
    profiles: Option<Vec<String>>,
) -> Result<Value, String> {
    read(move || compose::preview(id, approved, values.unwrap_or_default(), profiles.unwrap_or_default())).await
}
#[tauri::command]
async fn compose_build_start(id: String) -> Result<Value, String> {
    mutate(move || compose::build_start(id)).await
}
#[tauri::command]
async fn compose_pull_start(id: String, references: Vec<String>) -> Result<Value, String> {
    mutate(move || compose::pull_start(id, references)).await
}
#[tauri::command]
async fn compose_run_preview(id: String) -> Result<Value, String> {
    read(move || compose::run_preview(id)).await
}
#[tauri::command]
async fn compose_run_start(approval: String, approved: bool) -> Result<Value, String> {
    mutate(move || compose::run_start(approval, approved)).await
}
#[tauri::command]
async fn compose_job_status(id: String) -> Result<Value, String> {
    read(move || compose::job_status(id)).await
}
#[tauri::command]
async fn compose_discard(id: String) -> Result<Value, String> {
    read(move || compose::discard(id)).await
}

fn main() {
    let mut arguments = std::env::args().skip(1);
    let first = arguments.next();
    let mut tray_login = false;
    if first.as_deref() == Some("--installer-uninstall") {
        let korean = match arguments.next().as_deref() { None | Some("ko") => true, Some("en") => false, _ => std::process::exit(2) };
        if arguments.next().is_some() { std::process::exit(2); }
        match runtime::installer_uninstall(korean) {
            Ok(true) => std::process::exit(0),
            Ok(false) => std::process::exit(2),
            Err(error) => { eprintln!("DockSlate complete uninstall: {error}"); std::process::exit(1); }
        }
    }
    if first.as_deref() == Some("--startup") {
        let mode = arguments.next().unwrap_or_default();
        if arguments.next().is_some() { std::process::exit(2); }
        match startup::from_login(&mode) {
            Ok(startup::Login::Window) => ENGINE_FROM_LOGIN.store(mode == "both", Ordering::Release),
            Ok(startup::Login::Tray) => tray_login = true,
            Ok(startup::Login::Skip) => return,
            Err(error) => { eprintln!("DockSlate startup: {error}"); std::process::exit(1); }
        }
    }
    if first.as_deref() == Some("--engine-proxy") {
        if arguments.next().is_some() {
            std::process::exit(2);
        }
        if let Err(error) = pipe::serve() {
            eprintln!("DockSlate engine proxy: {error}");
            std::process::exit(125);
        }
        return;
    }
    if first.as_deref() == Some("--installer-setup") {
        if arguments.next().is_some() {
            std::process::exit(2);
        }
        INSTALLER_SETUP.store(true, Ordering::Release);
        AUTO_START_ALLOWED.store(false, Ordering::Release);
    }
    if first.as_deref() == Some("--dockslate-elevated") {
        AUTO_START_ALLOWED.store(false, Ordering::Release);
        if arguments.next().is_some() || desktop::prepare_elevated_startup().is_err() {
            std::process::exit(1);
        }
    }
    let context = tauri::generate_context!();
    if first.as_deref() == Some("--verify-read-only") {
        let report = arguments
            .next()
            .unwrap_or_else(|| "docs/results/native-verification.json".into());
        if let Err(error) = verify_read_only(&report, &context) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    tauri::Builder::default()
        .setup(move |app| {
            tray::setup(app)?;
            window_state::restore(app.handle(), !tray_login)?;
            if !installer_setup_mode() { host_ports::start(app.handle().clone()); }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
 network_delete_preview, network_delete_execute, image_removal_preview, image_removal_execute, compose_pick_file, compose_pick_env_file, compose_preview, compose_build_start, compose_pull_start, compose_run_preview, compose_run_start, compose_job_status, compose_discard,
            volumes_list, volume_inspect, volume_create, volume_clone, volume_browse, volume_file_preview,
            volume_pick_archive, volume_export, volume_import_preview, volume_destructive_preview, volume_execute, volume_discard_preview, discard_preview, volume_job_status,
            builds_snapshot, builds_builder_inspect, builds_history_list, builds_history_detail, builds_imported_delete, builds_builder_change, builds_transfer_start, builds_transfer_status, builds_pick_file,
            container_program_version, container_files,
            container_file_preview,
            terminal_open, terminal_read, terminal_input, terminal_resize, terminal_close,
            engine_status,
            docker_events_snapshot,
            engine_events_start,
            engine_events_stop,
            dashboard_snapshot,
            installer_setup_mode,
            installer_setup_finish,
            startup_settings,
            startup_set,
            host_ports_status,
            host_ports_set,
            host_ports_set_exception,
            host_ports_firewall,
            overview,
            containers_list,
            container_inspect,
            container_edit_read, container_edit_preview, container_edit_execute,
            container_stats,
            containers_metrics,
            container_open_port,
            container_action,
            containers_action,
            container_project_action,
            container_run,
            networks_list,
            network_create,
            container_logs,
            container_logs_start,
            container_logs_stop,
            images_list,
            image_details,
            image_search,
            image_pull,
            image_build_start,
            image_build_status,
            image_build_cancel, container_top, container_changes, container_commit, container_copy,
            image_tag, image_push, registry_list, registry_login, registry_logout, project_logs, network_attach,
            image_build_pick_context,
            disk_usage,
            destructive_preview,
            destructive_execute,
            wsl_inventory,
            wsl_preview,
            wsl_shutdown_preview,
            wsl_shutdown,
            wsl_compact,
            runtime_status,
            runtime_reinstall,
            runtime_install_preview,
            runtime_install,
            runtime_start,
            runtime_stop,
            desktop_restart_elevated,
            desktop_open_windows_features,
            desktop_tray_language, desktop_edit_menu
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Focused(false) = event {
                window_state::save_main(window.app_handle());
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                window_state::save_main(window.app_handle());
                if installer_setup_mode() {
                    request_exit(window.app_handle(), 2);
                } else if let Err(error) = window.hide() {
                    let _ = window.emit("close-blocked", format!("창을 트레이로 숨기지 못했습니다: {error}"));
                } else {
                    let _ = window.emit("tray-visibility", serde_json::json!({"hidden":true,"pauseEvents":!host_ports::enabled()}));
                }
            }
        })
        .build(context)
        .expect("DockSlate Windows 실행 실패")
        .run(|_, event| {
            if let tauri::RunEvent::Exit = event {
                let _ = engine_events::close_all();
                container_tools::close_all();
                live_logs::close_all();
            }
        });
}
