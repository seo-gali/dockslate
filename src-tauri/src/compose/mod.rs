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

mod files;
mod source;
mod command;
mod normalize;
mod project;
mod jobs;
#[cfg(test)]
mod configuration_tests;
#[cfg(windows)]
mod picker;
pub(crate) use files::*;
use source::*;
use command::*;
use normalize::*;
pub(crate) use project::*;
pub(crate) use jobs::*;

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
