#[path = "host_port_relay.rs"]
mod relay;
#[path = "host_port_preferences.rs"]
mod preference;
#[path = "host_port_firewall.rs"]
mod firewall;

pub(crate) use preference::Exception;
use firewall::{InboundRules, Interface, Inventory};
use preference::Preferences;
use relay::Relay;
use serde::Deserialize;
use serde_json::{json, Value};
use tauri::Emitter;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    net::{IpAddr, Ipv4Addr, SocketAddrV4},
    sync::{atomic::{AtomicBool, Ordering}, Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};

static STATE: OnceLock<Mutex<State>> = OnceLock::new();
static SCANNER: OnceLock<thread::Thread> = OnceLock::new();
static ACCEPTOR: OnceLock<thread::Thread> = OnceLock::new();
static FIREWALL_SCANNER: OnceLock<thread::Thread> = OnceLock::new();
static REFRESH: AtomicBool = AtomicBool::new(false);
static CHANGE: Mutex<()> = Mutex::new(());
const SCAN_INTERVAL: Duration = Duration::from_secs(12);

struct State {
    preference: Preferences,
    preference_error: Option<String>,
    revision: u64,
    snapshot: Value,
    measured: Option<Instant>,
    interfaces: Vec<Interface>,
    inventory: Option<Inventory>,
    firewall_failed: bool,
    firewall: Option<InboundRules>,
    firewall_measured: Option<Instant>,
    firewall_checking: bool,
    relays: BTreeMap<SocketAddrV4, (Target, Relay)>,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Target {
    address: SocketAddrV4,
    container_id: String,
    container_port: u16,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Published {
    container: String,
    container_id: String,
    guest_address: IpAddr,
    port: u16,
    container_port: u16,
    protocol: String,
}

#[derive(Deserialize)]
struct Guest {
    mode: String,
    guest: Option<Ipv4Addr>,
    gateway: Option<Ipv4Addr>,
    ports: Vec<Published>,
}

#[derive(Deserialize)]
struct Listener {
    address: IpAddr,
    port: u16,
    pid: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Windows {
    elevated: bool,
    addresses: Vec<Interface>,
    listeners: Vec<Listener>,
}

fn blank() -> Value {
    json!({"mode":"unknown","engineAvailable":false,"elevated":false,"ports":[],"rules":[]})
}

fn state() -> &'static Mutex<State> {
    STATE.get_or_init(|| {
        let (preference, preference_error) = read_settings();
        Mutex::new(State {
            preference, preference_error, revision: 0, snapshot: blank(), measured: None,
            interfaces: Vec::new(), inventory: None, firewall_failed: false,
            firewall: None, firewall_measured: None, firewall_checking: false, relays: BTreeMap::new(),
        })
    })
}

pub fn enabled() -> bool {
    preference::load().is_ok_and(|settings| settings.enabled)
}

fn read_settings() -> (Preferences, Option<String>) {
    match preference::load() {
        Ok(preference) => (preference, None),
        Err(error) => (Preferences::default(), Some(error)),
    }
}

fn update_settings(state: &mut State, preference: Preferences, error: Option<String>) -> bool {
    if state.preference == preference && state.preference_error == error {
        return false;
    }
    state.relays.retain(|address, _| preference.enabled && preference.allows(address.port()));
    state.preference = preference;
    state.preference_error = error;
    state.revision += 1;
    state.snapshot = blank();
    if state.relays.is_empty() { state.measured = None; }
    true
}

fn request_scan() {
    REFRESH.store(true, Ordering::Release);
    if let Some(worker) = SCANNER.get() { worker.unpark(); }
}

pub fn engine_changed() {
    if STATE.get().is_some_and(|state| state.lock().unwrap().preference.enabled) {
        request_scan();
    }
}

pub fn runtime_changed() {
    if STATE.get().is_some() { request_scan(); }
}

pub fn start(app: tauri::AppHandle) {
    let _ = state();
    let notifications = app.clone();
    thread::spawn(move || {
        let _ = SCANNER.set(thread::current());
        let mut periodic = true;
        loop {
            let enabled = {
                let mut state = state().lock().unwrap();
                let (loaded, error) = read_settings();
                if update_settings(&mut state, loaded, error) {
                    REFRESH.store(true, Ordering::Release);
                }
                state.preference.enabled
            };
            if REFRESH.swap(false, Ordering::AcqRel) || (periodic && enabled) {
                scan();
                let _ = app.emit("host-ports-changed", ());
            }
            periodic = {
                let state = state().lock().unwrap();
                state.preference.enabled && (state.snapshot["error"].is_string() || state.snapshot["ports"].as_array().is_some_and(|ports| !ports.is_empty()))
            };
            if periodic { thread::park_timeout(SCAN_INTERVAL); } else { thread::park(); }
        }
    });
    thread::spawn(move || {
        let _ = FIREWALL_SCANNER.set(thread::current());
        loop {
            thread::park();
            let inventory = powershell(json!({"operation":"firewall"})).ok()
                .and_then(|value| serde_json::from_value::<Inventory>(value).ok());
            let diagnose = {
                let mut state = state().lock().unwrap();
                state.firewall_failed = inventory.is_none();
                if inventory.is_some() { state.inventory = inventory; }
                state.firewall = None;
                !state.firewall_failed && has_bindings(&state)
            };
            if diagnose { let _ = notifications.emit("host-ports-changed", ()); }
            let inbound = if diagnose {
                powershell(json!({"operation":"diagnose"})).ok().and_then(|value| serde_json::from_value(value).ok())
            } else { None };
            {
                let mut state = state().lock().unwrap();
                state.firewall_failed |= diagnose && inbound.is_none();
                state.firewall = inbound;
                state.firewall_measured = (diagnose || state.firewall_failed).then(Instant::now);
                state.firewall_checking = false;
            }
            let _ = notifications.emit("host-ports-changed", ());
        }
    });
    thread::spawn(|| {
        let _ = ACCEPTOR.set(thread::current());
        loop {
            let active = {
                let mut state = state().lock().unwrap();
                if state.measured.is_some_and(|time| time.elapsed() > Duration::from_secs(45)) && !state.relays.is_empty() {
                    state.relays.clear();
                    state.snapshot = blank();
                    state.measured = None;
                    request_scan();
                }
                state.relays.retain(|_, (_, relay)| relay.poll().is_ok());
                !state.relays.is_empty()
            };
            if active { thread::park_timeout(Duration::from_millis(20)); } else { thread::park(); }
        }
    });
}

fn has_bindings(state: &State) -> bool {
    state.snapshot["ports"].as_array().is_some_and(|ports| {
        ports.iter().any(|port| port["bindings"].as_array().is_some_and(|bindings| !bindings.is_empty()))
    })
}

fn refresh_firewall(state: &mut State) {
    if let Some(worker) = FIREWALL_SCANNER.get() {
        state.firewall_checking = true;
        worker.unpark();
    }
}

pub fn status(refresh: bool) -> Result<Value, String> {
    let mut state = state().lock().unwrap();
    if refresh { request_scan(); }
    let due = state.firewall_measured.is_none_or(|time| time.elapsed() >= Duration::from_secs(30));
    if !state.firewall_checking && (refresh || (has_bindings(&state) && due)) {
        refresh_firewall(&mut state);
    }
    let mut snapshot = state.snapshot.clone();
    snapshot["firewallFailed"] = json!(state.firewall_failed);
    snapshot["connectionLimitReached"] = json!(relay::limit_reached());
    if let Some(inventory) = &state.inventory {
        snapshot["rules"] = json!(inventory.rules);
        if !state.firewall_failed {
            for port in snapshot["ports"].as_array_mut().into_iter().flatten() {
                let Some(number) = port["port"].as_u64() else { continue };
                for binding in port["bindings"].as_array_mut().into_iter().flatten() {
                    let Some(interface) = state.interfaces.iter().find(|entry| binding["address"] == entry.address.to_string()) else { continue };
                    let (verdict, profile, rules) = inventory.assess(interface, number as u16, state.firewall.as_ref());
                    binding["firewall"] = json!(verdict);
                    binding["firewallProfile"] = json!(profile);
                    binding["firewallRules"] = json!(rules);
                }
            }
        }
    }
    snapshot["firewallChecking"] = json!(state.firewall_checking);
    snapshot["enabled"] = json!(state.preference.enabled);
    snapshot["exceptions"] = json!(state.preference.exceptions.iter().map(|(port, mode)| json!({"port":port,"mode":mode})).collect::<Vec<_>>());
    snapshot["preferenceError"] = json!(state.preference_error);
    snapshot["checked"] = json!(state.measured.is_some());
    Ok(snapshot)
}

pub fn set_enabled(enabled: bool, approved: bool) -> Result<Value, String> {
    set_preferences(Some(enabled), None, approved)
}

pub fn set_exception(port: u16, exception: Option<Exception>, approved: bool) -> Result<Value, String> {
    if port == 0 { return Err("A TCP port between 1 and 65535 is required.".into()); }
    set_preferences(None, Some((port, exception)), approved)
}

fn set_preferences(enabled: Option<bool>, change: Option<(u16, Option<Exception>)>, approved: bool) -> Result<Value, String> {
    if !approved { return Err("Host port publishing changes require approval.".into()); }
    let _change = CHANGE.try_lock().map_err(|_| "Another Windows port change is running.")?;
    preference::save(enabled, change)?;
    let (loaded, error) = read_settings();
    update_settings(&mut state().lock().unwrap(), loaded, error);
    status(true)
}

fn powershell(mut request: Value) -> Result<Value, String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    request["program"] = json!(program.to_str().ok_or("DockSlate executable path is unavailable.")?);
    let ascii: String = request.to_string().encode_utf16().map(|unit| {
        if unit <= 127 { char::from(unit as u8).to_string() } else { format!("\\u{unit:04x}") }
    }).collect();
    let input = format!("$env:PSModulePath = Join-Path $PSHOME 'Modules'\n$request = @'\n{ascii}\n'@ | ConvertFrom-Json\n{}",
        include_str!("../scripts/host-ports.ps1"));
    let timeout = if request["operation"] == "inventory" { 10 } else { 30 };
    let result = crate::process::execute(
        &crate::runtime::system_directory()?.join("WindowsPowerShell/v1.0/powershell.exe"),
        &["-NoLogo".into(), "-NoProfile".into(), "-NonInteractive".into(), "-Command".into(),
            "& ([scriptblock]::Create([Console]::In.ReadToEnd()))".into()],
        Some(input.as_bytes()), Duration::from_secs(timeout), 1024 * 1024,
    )?;
    if !result.status.success() { return Err("Windows port or firewall query failed.".into()); }
    serde_json::from_slice(&result.stdout).map_err(|_| "Windows port query returned an invalid response.".into())
}

pub(crate) fn remove_owned_rules(korean: bool) -> Result<(), String> {
    let result = powershell(json!({"operation":"cleanup"}));
    if result.is_ok_and(|value| value["ok"] == true) { return Ok(()); }
    Err(if korean {
        "DockSlate 방화벽 규칙 정리를 확인하지 못했습니다. 설정 → Windows 포트에서 관리자 권한으로 허용 규칙을 제거한 뒤 다시 시도하세요."
    } else {
        "Could not verify DockSlate firewall cleanup. Remove the allow rules as administrator in Settings → Windows ports and retry."
    }.into())
}

fn guest() -> Result<Guest, String> {
    let client = crate::docker::connected()?;
    client.transport.verify_tool_start()?;
    let script = include_str!("../scripts/host-ports.py").replace("\r\n", "\n");
    let result = crate::process::execute(
        &crate::runtime::system_directory()?.join("wsl.exe"),
        &["--distribution".into(), "DockSlate".into(), "--user".into(), "root".into(),
            "--exec".into(), "/usr/bin/python3".into(), "-I".into(), "-c".into(), script, client.api, client.identity],
        None, Duration::from_secs(10), 1024 * 1024,
    )?;
    if !result.status.success() { return Err("Docker published ports or WSL networking mode could not be read.".into()); }
    client.transport.verify_tool_session()?;
    serde_json::from_slice(&result.stdout).map_err(|_| "Docker port query returned an invalid response.".into())
}

fn lan_address(address: Ipv4Addr) -> bool {
    !address.is_loopback() && !address.is_unspecified() && !address.is_multicast() && !address.is_broadcast() && !address.is_link_local()
}

fn scan() {
    let revision = state().lock().unwrap().revision;
    let result = powershell(json!({"operation":"inventory"})).and_then(|result| {
        let windows = serde_json::from_value::<Windows>(result).map_err(|_| "Windows port inventory is invalid.")?;
        Ok((windows, guest()))
    });
    let mut state = state().lock().unwrap();
    if state.revision != revision { return; }
    state.measured = Some(Instant::now());
    state.snapshot = match result {
        Ok((windows, guest)) => {
            let snapshot = reconcile(&mut state, &windows, guest);
            state.interfaces = windows.addresses;
            snapshot
        }
        Err(error) => {
            state.relays.clear();
            let mut value = blank();
            value["error"] = json!(error);
            value
        }
    };
    if let Some(worker) = ACCEPTOR.get() { worker.unpark(); }
}

fn binding_state(windows: &Windows, local: SocketAddrV4) -> (&'static str, Option<u32>) {
    let exact = windows.listeners.iter().find(|other| {
        other.port == local.port() && other.address == IpAddr::V4(*local.ip()) && other.pid != std::process::id()
    });
    let wildcard = windows.listeners.iter().find(|other| {
        other.port == local.port() && other.address.is_unspecified() && other.pid != std::process::id()
    });
    if let Some(other) = exact.or(wildcard) { ("conflict", Some(other.pid)) } else { ("available", None) }
}

fn reconcile(state: &mut State, windows: &Windows, guest: Result<Guest, String>) -> Value {
    let mut snapshot = json!({"mode":"unknown","engineAvailable":false,"elevated":windows.elevated,"ports":[],"rules":[]});
    let guest = match guest {
        Ok(guest) => guest,
        Err(error) => {
            state.relays.clear();
            snapshot["error"] = json!(error);
            return snapshot;
        }
    };
    let isolated = guest.gateway.and_then(|gateway| windows.addresses.iter().find(|entry| entry.address == gateway));
    let guest_ip = guest.guest.filter(|address| lan_address(*address) && isolated.is_some() &&
        windows.addresses.iter().all(|entry| entry.address != *address));
    let interfaces: Vec<_> = windows.addresses.iter().filter(|entry| lan_address(entry.address) &&
        !isolated.is_some_and(|virtual_nic| virtual_nic.interface_index == entry.interface_index)).collect();
    let mut candidates: BTreeMap<SocketAddrV4, BTreeSet<Target>> = BTreeMap::new();
    for port in &guest.ports {
        if guest.mode != "nat" || port.protocol != "tcp" || port.port == 0 { continue; }
        if !state.preference.allows(port.port) { continue; }
        let IpAddr::V4(binding) = port.guest_address else { continue };
        let Some(upstream) = guest_ip else { continue };
        if binding != Ipv4Addr::UNSPECIFIED { continue; }
        for interface in &interfaces {
            let target = Target { address: SocketAddrV4::new(upstream, port.port), container_id: port.container_id.clone(), container_port: port.container_port };
            candidates.entry(SocketAddrV4::new(interface.address, port.port)).or_default().insert(target);
        }
    }
    state.relays.retain(|address, (target, _)| state.preference.enabled && candidates.get(address).is_some_and(|set| set.len() == 1 && set.contains(target)));
    let mut local_states = BTreeMap::new();
    for (address, targets) in candidates {
        let (binding, pid) = binding_state(windows, address);
        let result = if targets.len() != 1 {
            "ambiguous"
        } else if !state.preference.enabled {
            if binding == "conflict" { "conflict" } else { "off" }
        } else if state.relays.contains_key(&address) {
            "forwarding"
        } else if binding == "conflict" {
            "conflict"
        } else if state.relays.len() >= 512 {
            "limit"
        } else {
            let target = targets.into_iter().next().unwrap();
            match Relay::bind(address, target.address) {
                Ok(relay) => { state.relays.insert(address, (target, relay)); "forwarding" }
                Err(error) if matches!(error.kind(), io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied) => "bindConflict",
                Err(_) => "bindFailed",
            }
        };
        local_states.insert(address, (result, pid));
    }
    let ports: Vec<_> = guest.ports.iter().map(|port| {
        let loopback = match port.guest_address {
            IpAddr::V4(address) => address.is_loopback(),
            IpAddr::V6(address) => address.is_loopback() || address.to_ipv4_mapped().is_some_and(|ipv4| ipv4.is_loopback()),
        };
        let status = if loopback { "local" }
            else if guest.mode == "mirrored" { "mirrored" }
            else if port.protocol != "tcp" || !port.guest_address.is_ipv4() { "unsupported" }
            else if state.preference.exceptions.get(&port.port) == Some(&Exception::Exclude) { "excluded" }
            else if state.preference.exceptions.get(&port.port) == Some(&Exception::RequireOriginalIp) { "directRequired" }
            else if guest.mode != "nat" || guest_ip.is_none() { "unverified" }
            else if !port.guest_address.is_unspecified() { "guestOnly" }
            else if interfaces.is_empty() { "noInterface" }
            else if !state.preference.allows(port.port) { "notAllowed" }
            else { "candidate" };
        let bindings: Vec<_> = interfaces.iter().filter_map(|entry| {
            let (result, pid) = local_states.get(&SocketAddrV4::new(entry.address, port.port))?;
            Some(json!({"address":entry.address,"interface":entry.name,"state":result,"pid":pid,
                "firewall":"unknown","firewallProfile":null,"firewallRules":[]}))
        }).filter(|_| status == "candidate").collect();
        let loopback_listening = port.protocol == "tcp" && windows.listeners.iter().any(|listener| {
            listener.port == port.port && listener.address.is_loopback() && listener.address.is_ipv4() == port.guest_address.is_ipv4()
        });
        json!({"container":port.container,"containerId":port.container_id,"guestAddress":port.guest_address,"port":port.port,
            "containerPort":port.container_port,"protocol":port.protocol,"state":status,"bindings":bindings,"loopbackListening":loopback_listening})
    }).collect();
    snapshot["engineAvailable"] = json!(true);
    snapshot["mode"] = json!(guest.mode);
    snapshot["ports"] = json!(ports);
    snapshot
}

pub fn firewall(address: String, port: u16, allow: bool, approved: bool) -> Result<Value, String> {
    let address: Ipv4Addr = address.parse().map_err(|_| "Invalid Windows IPv4 address.")?;
    if !approved || !lan_address(address) || port == 0 {
        return Err("A concrete Windows address, TCP port and approval are required.".into());
    }
    let _change = CHANGE.try_lock().map_err(|_| "Another Windows port change is running.")?;
    if allow {
        let state = state().lock().unwrap();
        if !state.preference.enabled || !state.measured.is_some_and(|time| time.elapsed() <= Duration::from_secs(30))
            || !state.relays.contains_key(&SocketAddrV4::new(address, port)) {
            return Err("The approved TCP endpoint is no longer forwarded. Refresh the published ports.".into());
        }
    }
    let result = powershell(json!({"operation":if allow {"allow"} else {"remove"},"address":address,"port":port}));
    refresh_firewall(&mut state().lock().unwrap());
    result
}
