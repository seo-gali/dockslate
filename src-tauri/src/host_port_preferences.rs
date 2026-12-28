use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Exception {
    Allow,
    Exclude,
    RequireOriginalIp,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Overrides {
    enabled: Option<bool>,
    exceptions: BTreeMap<u16, Exception>,
}

#[derive(Default, PartialEq, Eq)]
pub(super) struct Preferences {
    pub enabled: bool,
    pub exceptions: BTreeMap<u16, Exception>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OwnershipDefaults {
    owner: String,
    distribution: String,
    #[serde(default)]
    host_port_publishing_default: bool,
}

impl Preferences {
    pub fn allows(&self, port: u16) -> bool {
        self.exceptions.get(&port) == Some(&Exception::Allow)
    }
}

#[cfg(windows)]
fn directory() -> Result<PathBuf, String> {
    Ok(crate::desktop::app_data_directory(false)?.join("DockSlateData"))
}

#[cfg(not(windows))]
fn directory() -> Result<PathBuf, String> {
    Err("Host port publishing requires Windows.".into())
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let mut bytes = Vec::new();
    file.take(64 * 1024 + 1).read_to_end(&mut bytes).map_err(|error| error.to_string())?;
    if bytes.len() > 64 * 1024 { return Err("Windows port settings exceeded the size limit.".into()); }
    serde_json::from_slice(&bytes).map(Some).map_err(|_| "Windows port settings could not be verified.".into())
}

fn defaults(directory: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(directory.join("host-port-publishing")) {
        Ok(value) if value.is_file() && value.len() == 0 => return Ok(true),
        Ok(_) => return Err("The previous Windows port settings could not be verified.".into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => (),
        Err(error) => return Err(error.to_string()),
    }
    let ownership: Option<OwnershipDefaults> = read_json(&directory.join("runtime/ownership.json"))?;
    Ok(ownership.is_some_and(|value| {
        value.host_port_publishing_default && value.owner == "DockSlate" && value.distribution == "DockSlate"
    }))
}

fn overrides(path: &Path) -> Result<Overrides, String> {
    let value: Overrides = read_json(path)?.unwrap_or_default();
    if value.exceptions.len() > 512 || value.exceptions.contains_key(&0) {
        return Err("Windows port exceptions are invalid.".into());
    }
    Ok(value)
}

pub(super) fn load() -> Result<Preferences, String> {
    let directory = directory()?;
    let overrides = overrides(&directory.join("host-ports.json"))?;
    let enabled = match overrides.enabled {
        Some(value) => value,
        None => defaults(&directory)?,
    };
    Ok(Preferences { enabled, exceptions: overrides.exceptions })
}

pub(super) fn save(enabled: Option<bool>, change: Option<(u16, Option<Exception>)>) -> Result<(), String> {
    let directory = directory()?;
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0).custom_flags(0x00200000);
    }
    let _lock = options.open(directory.join("host-ports.lock"))
        .map_err(|_| "Windows port settings are in use. Try again after the current change.")?;
    let path = directory.join("host-ports.json");
    let mut value = overrides(&path)?;
    if let Some(enabled) = enabled {
        value.enabled = Some(enabled);
    }
    if let Some((port, exception)) = change {
        if let Some(exception) = exception {
            if value.exceptions.len() >= 512 && !value.exceptions.contains_key(&port) {
                return Err("There are too many Windows port exceptions.".into());
            }
            value.exceptions.insert(port, exception);
        } else {
            value.exceptions.remove(&port);
        }
    }

    let bytes = serde_json::to_vec(&value).map_err(|error| error.to_string())?;
    let temporary = directory.join(format!("host-ports-{}.tmp", crate::runtime::new_token()?));
    let mut output = OpenOptions::new().write(true).create_new(true).open(&temporary)
        .map_err(|error| error.to_string())?;
    let written = output.write_all(&bytes).and_then(|_| output.sync_all());
    drop(output);
    let saved = written.and_then(|_| fs::rename(&temporary, path));
    if saved.is_err() { let _ = fs::remove_file(temporary); }
    saved.map_err(|error| error.to_string())
}
