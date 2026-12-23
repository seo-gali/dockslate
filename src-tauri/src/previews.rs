use std::{sync::OnceLock, thread, time::Duration};

static EXPIRATION: OnceLock<Result<(), String>> = OnceLock::new();

pub fn watch() -> Result<(), String> {
    EXPIRATION.get_or_init(|| {
        thread::Builder::new()
            .name("approval-expiry".into())
            .stack_size(128 * 1024)
            .spawn(|| loop {
                thread::sleep(Duration::from_secs(5));
                crate::volumes::expire_handles();
                crate::docker::prune_previews(None);
                crate::container_edit::prune_previews(None);
                crate::resources::prune_previews(None);
                crate::image_removal::prune_previews(None);
                crate::runtime::prune_previews(None);
                crate::wsl::prune_previews(None);
                crate::compose::expire_run();
            })
            .map(|_| ())
            .map_err(|_| "승인 만료 처리를 준비할 수 없습니다.".into())
    }).clone()
}

pub fn discard(kind: &str, token: &str) -> Result<serde_json::Value, String> {
    let remove = match kind {
        "destructive" => crate::docker::prune_previews,
        "container" => crate::container_edit::prune_previews,
        "network" => crate::resources::prune_previews,
        "image" => crate::image_removal::prune_previews,
        "runtime" => crate::runtime::prune_previews,
        "wsl" => crate::wsl::prune_previews,
        _ => return Err("지원하지 않는 승인 종류입니다.".into()),
    };
    Ok(serde_json::json!({"discarded":remove(Some(token))}))
}
