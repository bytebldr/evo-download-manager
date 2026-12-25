mod config;
mod telemetry;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use chrono::Utc;
use edm_core::adaptive::AdaptiveDownloadTask;
use edm_ipc::DownloadState;
use edm_store::DownloadRecord;
use uuid::Uuid;

use crate::state::{ActiveTaskHandle, AppState};

fn queued_selected_files_map() -> &'static Mutex<HashMap<Uuid, Vec<usize>>> {
    static MAP: OnceLock<Mutex<HashMap<Uuid, Vec<usize>>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

#[allow(clippy::too_many_arguments)]
pub fn execute_download(
    state: &AppState,
    id: Uuid,
    url: String,
    filename: Option<String>,
    save_dir: Option<PathBuf>,
    max_connections: Option<u32>,
    size_total: Option<u64>,
    cookies: Option<String>,
    referer: Option<String>,
    user_agent: Option<String>,
) -> Result<(Uuid, bool), String> {
    execute_download_with_selected_files(
        state,
        id,
        url,
        filename,
        save_dir,
        max_connections,
        size_total,
        cookies,
        referer,
        user_agent,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn execute_download_with_selected_files(
    state: &AppState,
    id: Uuid,
    url: String,
    filename: Option<String>,
    save_dir: Option<PathBuf>,
    max_connections: Option<u32>,
    size_total: Option<u64>,
    cookies: Option<String>,
    referer: Option<String>,
    user_agent: Option<String>,
    selected_files: Option<Vec<usize>>,
) -> Result<(Uuid, bool), String> {
    execute_download_with_options(
        state,
        id,
        url,
        filename,
        save_dir,
        max_connections,
        size_total,
        cookies,
        referer,
        user_agent,
        selected_files,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn execute_download_with_options(
    state: &AppState,
    id: Uuid,
    url: String,
    filename: Option<String>,
    save_dir: Option<PathBuf>,
    max_connections: Option<u32>,
    size_total: Option<u64>,
    cookies: Option<String>,
    referer: Option<String>,
    user_agent: Option<String>,
    selected_files: Option<Vec<usize>>,
    queue_only: bool,
) -> Result<(Uuid, bool), String> {
    execute_download_internal(
        state,
        id,
        url,
        filename,
        save_dir,
        max_connections,
        size_total,
        cookies,
        referer,
        user_agent,
        selected_files,
        queue_only,
        false,
    )
}

#[cfg(test)]
static ALLOW_LOOPBACK_IN_TESTS: AtomicBool = AtomicBool::new(false);

pub(crate) fn validate_task_url(url: &str) -> Result<(), String> {
    #[cfg(test)]
    if ALLOW_LOOPBACK_IN_TESTS.load(Ordering::Relaxed) {
        if let Ok(parsed) = url::Url::parse(url.trim()) {
            if matches!(parsed.scheme(), "http" | "https") {
                return Ok(());
            }
        }
    }
    crate::os::validate_url_security(url).map(|_| ())
}

#[allow(clippy::too_many_arguments)]
fn execute_download_internal(
    state: &AppState,
    id: Uuid,
    url: String,
    filename: Option<String>,
    save_dir: Option<PathBuf>,
    max_connections: Option<u32>,
    size_total: Option<u64>,
    cookies: Option<String>,
    referer: Option<String>,
    user_agent: Option<String>,
    selected_files: Option<Vec<usize>>,
    queue_only: bool,
    slot_reserved: bool,
) -> Result<(Uuid, bool), String> {
    let lc = state.lifecycle.clone();
    state.rt_handle.spawn(async move {
        lc.record_activity().await;
    });
    validate_task_url(&url)?;
    let id_str = id.to_string();

    let pack_target = edm_core::FeaturePackManager::classify_target(&url);
    let settings_val = config::load_app_settings(state);

    let existing_record = state
        .store
        .list_all_downloads()
        .ok()
        .and_then(|records| records.into_iter().find(|r| r.id == id));
    let is_resuming = existing_record.as_ref().is_some_and(|r| {
        r.size_done > 0
            || (r.state != DownloadState::Queued
                && PathBuf::from(&r.save_dir)
                    .join(format!("{}.edmpart", r.filename))
                    .exists())
    });

    let (final_clean_name, save_path, category) = config::resolve_destination(
        settings_val.as_ref(),
        &url,
        filename.as_deref(),
        pack_target.suggested_filename.as_deref(),
        save_dir.as_ref(),
        pack_target.is_p2p,
        pack_target.is_stream,
        is_resuming,
    )?;

    let ext = final_clean_name
        .split('.')
        .next_back()
        .unwrap_or("")
        .to_lowercase();
    let exec_cfg = config::build_execution_config(
        state,
        settings_val.as_ref(),
        max_connections,
        pack_target.is_p2p || ext == "torrent",
    );

    let effective_size = size_total.or(pack_target.estimated_size);

    // Encrypt cookies upfront for persistence AFTER insert_download, and decrypt stored
    // cookies if none were passed directly (e.g. resume or queued execution).
    let mut cookies = cookies;
    let encrypted_cookies = cookies
        .as_ref()
        .and_then(|c| edm_core::security::encrypt_dpapi(c.as_bytes()).ok());
    if cookies.is_none() {
        if let Ok(Some(enc)) = state.store.get_encrypted_cookies(id) {
            if let Ok(dec) = edm_core::security::decrypt_dpapi(&enc) {
                if let Ok(s) = String::from_utf8(dec) {
                    cookies = Some(s);
                }
            }
        }
    }

    let active_count = {
        let tasks = crate::lock_unpoisoned(&state.tasks);
        tasks
            .values()
            .filter(|h| !h.cancelled.load(Ordering::Relaxed))
            .count()
    };

    if queue_only || (!slot_reserved && active_count >= exec_cfg.max_active_downloads) {
        if let Some(ref sf) = selected_files {
            crate::lock_unpoisoned(queued_selected_files_map()).insert(id, sf.clone());
        }
        let record = DownloadRecord {
            id,
            url: url.clone(),
            final_url: None,
            filename: final_clean_name.clone(),
            save_dir: save_path.to_string_lossy().to_string(),
            category: category.into(),
            state: DownloadState::Queued,
            size_total: effective_size,
            size_done: 0,
            resumable: true,
            etag: None,
            last_modified: None,
            content_type: None,
            referer: referer.clone(),
            user_agent: user_agent.clone(),
            connections: exec_cfg.adaptive.max_connections,
            created_at: Utc::now(),
            error_msg: None,
        };
        let _ = state.store.insert_download(&record);
        if let Some(ref enc) = encrypted_cookies {
            let _ = state.store.save_encrypted_cookies(id, enc);
        }
        if let Some(ref sf) = selected_files {
            let _ = state.store.save_selected_files(id, sf);
        }
        let redacted_url = url.split('?').next().unwrap_or(&url);
        tracing::info!(
            "[QUEUE ADD] id={} url={} filename={} save_dir={} has_cookies={} has_referer={} has_ua={} conns={}",
            id,
            redacted_url,
            final_clean_name,
            save_path.display(),
            cookies.is_some(),
            referer.is_some(),
            user_agent.is_some(),
            exec_cfg.adaptive.max_connections
        );

        telemetry::spawn_ws_register(
            &state.rt_handle,
            state.ws_manager.clone(),
            id_str.clone(),
            final_clean_name,
            save_path,
            effective_size,
            "queued",
            true,
        );
        telemetry::emit_downloads_changed(&state.app_handle, &id_str, "queued");
        return Ok((id, false));
    }

    let (cancelled, telemetry_store) = {
        let mut tasks = crate::lock_unpoisoned(&state.tasks);
        if let Some(existing_handle) = tasks.get(&id_str) {
            (
                existing_handle.cancelled.clone(),
                existing_handle.telemetry.clone(),
            )
        } else {
            let cancelled = Arc::new(AtomicBool::new(false));
            let telemetry_store = Arc::new(Mutex::new(None));
            let handle = ActiveTaskHandle {
                cancelled: cancelled.clone(),
                telemetry: telemetry_store.clone(),
            };
            tasks.insert(id_str.clone(), handle);
            (cancelled, telemetry_store)
        }
    };

    if let Some(sz) = effective_size {
        if let Err(e) = edm_core::security::check_disk_space(&save_path, sz) {
            tracing::warn!("[DISK SPACE] {}", e);
        }
    }

    if let Some(ref existing) = existing_record {
        let seg_count = state.store.get_segments(id).map(|s| s.len()).unwrap_or(0);
        tracing::info!(
            "[RESUME] Resuming download {} ({}) with {} saved segment(s), size_done={}, etag={:?}, last_modified={:?}",
            id,
            final_clean_name,
            seg_count,
            existing.size_done,
            existing.etag,
            existing.last_modified
        );
    }

    let record = DownloadRecord {
        id,
        url: url.clone(),
        final_url: existing_record.as_ref().and_then(|r| r.final_url.clone()),
        filename: final_clean_name.clone(),
        save_dir: save_path.to_string_lossy().to_string(),
        category: category.into(),
        state: DownloadState::Downloading,
        size_total: effective_size.or_else(|| existing_record.as_ref().and_then(|r| r.size_total)),
        size_done: existing_record.as_ref().map(|r| r.size_done).unwrap_or(0),
        resumable: existing_record
            .as_ref()
            .map(|r| r.resumable)
            .unwrap_or(true),
        etag: existing_record.as_ref().and_then(|r| r.etag.clone()),
        last_modified: existing_record
            .as_ref()
            .and_then(|r| r.last_modified.clone()),
        content_type: existing_record
            .as_ref()
            .and_then(|r| r.content_type.clone()),
        referer: referer.clone(),
        user_agent: user_agent.clone(),
        connections: exec_cfg.adaptive.max_connections,
        created_at: existing_record
            .as_ref()
            .map(|r| r.created_at)
            .unwrap_or_else(Utc::now),
        error_msg: None,
    };
    let _ = state.store.insert_download(&record);
    if let Some(ref enc) = encrypted_cookies {
        let _ = state.store.save_encrypted_cookies(id, enc);
    }
    if let Some(ref sf) = selected_files {
        let _ = state.store.save_selected_files(id, sf);
    }

    telemetry::spawn_ws_register(
        &state.rt_handle,
        state.ws_manager.clone(),
        id_str.clone(),
        final_clean_name.clone(),
        save_path.clone(),
        effective_size,
        "downloading",
        false,
    );

    let client = exec_cfg.build_http_client();
    let task = AdaptiveDownloadTask {
        id,
        url: url.clone(),
        filename: final_clean_name.clone(),
        save_dir: save_path.clone(),
        config: exec_cfg.adaptive,
        limiter: Some((*state.global_limiter).clone()),
        cancelled,
        cookies,
        referer: referer.clone(),
        user_agent,
        selected_files,
        torrent_power: exec_cfg.torrent_power,
        ..Default::default()
    };

    let engine = state.engine.clone();
    let store_clone = state.store.clone();
    let ws_mgr_cb = state.ws_manager.clone();
    let ws_id_cb = id_str.clone();
    let tasks_map = state.tasks.clone();
    let power_ctrl = state.power_countdown.clone();
    let state_drain = state.clone();

    state.rt_handle.spawn(async move {
        let recorder = Arc::new(Mutex::new(telemetry::ActiveTelemetryRecorder::from_store(
            &store_clone,
            id,
        )));
        let cb = telemetry::build_telemetry_callback(
            id,
            ws_id_cb.clone(),
            telemetry_store,
            recorder.clone(),
            store_clone.clone(),
            ws_mgr_cb.clone(),
        );
        let result = edm_core::PackExecutor::execute(task, engine, client, Some(cb)).await;
        let final_telemetry = crate::lock_unpoisoned(&recorder).snapshot();
        drop(recorder);
        let (final_state, error_msg, verified_size, actual_final_path) =
            telemetry::classify_execution_result(result);
        let app_handle_opt = crate::lock_unpoisoned(&state_drain.app_handle).clone();

        telemetry::handle_download_completion(
            id,
            &ws_id_cb,
            &url,
            &final_clean_name,
            &save_path,
            actual_final_path,
            referer.as_deref(),
            effective_size,
            final_state,
            error_msg,
            verified_size,
            final_telemetry,
            &store_clone,
            &ws_mgr_cb,
            &power_ctrl,
            app_handle_opt,
        )
        .await;

        // Evict active task handle and telemetry buffers from live memory
        crate::lock_unpoisoned(&tasks_map).remove(&ws_id_cb);
        telemetry::emit_downloads_changed(&state_drain.app_handle, &ws_id_cb, "finished");

        // Auto-drain next queued tasks from the persistent database in FIFO order
        try_start_next_queued(&state_drain);
    });

    Ok((id, true))
}

pub fn try_start_next_queued(state: &AppState) {
    let settings_val = config::load_app_settings(state);
    let max_active = config::read_max_active_downloads(settings_val.as_ref());

    let Ok(records) = state.store.list_all_downloads() else {
        return;
    };
    let mut queued_items: Vec<_> = records
        .into_iter()
        .filter(|d| d.state == DownloadState::Queued)
        .collect();
    if queued_items.is_empty() {
        return;
    }
    // FIFO order: oldest created first
    queued_items.sort_by_key(|d| d.created_at);

    // Reserve slots synchronously under state.tasks lock so concurrent callers
    // cannot double-start the same queued download or exceed max_active_downloads.
    let reserved: Vec<_> = {
        let mut tasks = crate::lock_unpoisoned(&state.tasks);
        let active_count = tasks
            .values()
            .filter(|h| !h.cancelled.load(Ordering::Relaxed))
            .count();
        let slots_available = max_active.saturating_sub(active_count);
        if slots_available == 0 {
            return;
        }

        let mut picked = Vec::new();
        for queued in queued_items {
            if picked.len() >= slots_available {
                break;
            }
            let id_str = queued.id.to_string();
            if tasks.contains_key(&id_str) {
                continue;
            }
            let _ = state
                .store
                .update_download_state(queued.id, DownloadState::Downloading, None);
            tasks.insert(
                id_str,
                ActiveTaskHandle {
                    cancelled: Arc::new(AtomicBool::new(false)),
                    telemetry: Arc::new(Mutex::new(None)),
                },
            );
            picked.push(queued);
        }
        picked
    };

    for queued in reserved {
        let state_clone = state.clone();
        let decrypted_cookies = state
            .store
            .get_encrypted_cookies(queued.id)
            .ok()
            .flatten()
            .and_then(|enc| edm_core::security::decrypt_dpapi(&enc).ok())
            .and_then(|dec| String::from_utf8(dec).ok());
        // Always drain the in-memory fallback map so entries never leak after DB persistence succeeded.
        let mem_selected = crate::lock_unpoisoned(queued_selected_files_map()).remove(&queued.id);
        let selected_files = state
            .store
            .get_selected_files(queued.id)
            .ok()
            .flatten()
            .or(mem_selected);
        let redacted_url = queued.url.split('?').next().unwrap_or(&queued.url);
        tracing::info!(
            "[QUEUE START] id={} url={} filename={} save_dir={} has_cookies={} has_referer={} has_ua={} conns={}",
            queued.id,
            redacted_url,
            queued.filename,
            queued.save_dir,
            decrypted_cookies.is_some(),
            queued.referer.is_some(),
            queued.user_agent.is_some(),
            queued.connections
        );

        state.rt_handle.spawn(async move {
            let id_str = queued.id.to_string();
            if let Err(err) = execute_download_internal(
                &state_clone,
                queued.id,
                queued.url,
                Some(queued.filename),
                Some(PathBuf::from(queued.save_dir)),
                Some(queued.connections),
                queued.size_total,
                decrypted_cookies,
                queued.referer,
                queued.user_agent,
                selected_files,
                false,
                true,
            ) {
                tracing::error!("Queued download {} failed to start: {}", id_str, err);
                crate::lock_unpoisoned(&state_clone.tasks).remove(&id_str);
                let _ = state_clone.store.update_download_state(
                    queued.id,
                    DownloadState::Failed,
                    Some(&err),
                );
                state_clone
                    .ws_manager
                    .update_task_error(&id_str, Some(err))
                    .await;
                state_clone.ws_manager.broadcast_snapshot().await;
                telemetry::emit_downloads_changed(&state_clone.app_handle, &id_str, "failed");
                try_start_next_queued(&state_clone);
            }
        });
    }
}

async fn delete_file_with_recycle_fallback(path: &Path) {
    if !path.exists() {
        return;
    }

    let mut removed = false;
    for attempt in 1..=3 {
        if !path.exists() {
            removed = true;
            break;
        }
        match crate::ws_server::send_to_recycle_bin(path) {
            Ok(()) => {
                tracing::info!(
                    "Moved file {:?} to Recycle Bin on attempt {}",
                    path,
                    attempt
                );
                removed = true;
                break;
            }
            Err(e) => {
                tracing::warn!(
                    "Attempt {} send_to_recycle_bin failed for {:?}: {}. Retrying...",
                    attempt,
                    path,
                    e
                );
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
    }

    if !removed && path.exists() {
        tracing::warn!(
            "Recycle Bin failed for {:?}. Falling back to permanent removal",
            path
        );
        for attempt in 1..=3 {
            if !path.exists() {
                break;
            }
            let res = if path.is_dir() {
                std::fs::remove_dir_all(path)
            } else {
                std::fs::remove_file(path)
            };
            if let Err(e) = res {
                tracing::warn!(
                    "Permanent remove attempt {} failed for {:?}: {}",
                    attempt,
                    path,
                    e
                );
                tokio::time::sleep(std::time::Duration::from_millis(120)).await;
            } else {
                tracing::info!("Permanently removed {:?}", path);
                break;
            }
        }
    }
}

pub async fn remove_download_task(
    state: &AppState,
    id_str: &str,
    delete_file: bool,
) -> Result<(), String> {
    // 1. Cancel and evict in-memory active task
    {
        let mut tasks = crate::lock_unpoisoned(&state.tasks);
        if let Some(t) = tasks.remove(id_str) {
            t.cancelled.store(true, Ordering::SeqCst);
        }
    }

    // Yield control briefly to allow any closing file handles on Windows to release
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    // 2. Lookup record in store for file paths if delete_file requested
    let id_uuid = Uuid::parse_str(id_str).map_err(|e| format!("Invalid UUID: {}", e))?;
    let maybe_record = state
        .store
        .list_all_downloads()
        .ok()
        .and_then(|records| records.into_iter().find(|d| d.id == id_uuid));

    // 3. Delete from persistent SQLite database
    let _ = state.store.delete_download(id_uuid);
    crate::lock_unpoisoned(queued_selected_files_map()).remove(&id_uuid);

    // 4. Remove from ws_manager live memory and broadcast task_removed immediately
    state.ws_manager.broadcast_task_removed(id_str).await;

    // 5. Always delete partial/temp files when incomplete; delete completed files only if delete_file == true
    let is_completed = maybe_record
        .as_ref()
        .is_some_and(|r| r.state == edm_ipc::DownloadState::Completed);
    if delete_file || !is_completed {
        if let Some(r) = maybe_record {
            let base_dir = PathBuf::from(&r.save_dir);
            let target_file = base_dir.join(&r.filename);
            let mut candidates = vec![
                target_file.clone(),
                base_dir.join(format!("{}.edmpart", r.filename)),
                base_dir.join(format!("{}.edmpart.corrupt", r.filename)),
                base_dir.join(format!("{}.aria2", r.filename)),
                base_dir.join(format!("{}.part", r.filename)),
                base_dir.join(format!("{}.ytdl", r.filename)),
                target_file.with_extension("raw.part"),
                base_dir.join(format!(".tmp_{}", id_str)),
                base_dir.join(format!(".tmp_{}_video", id_str)),
                base_dir.join(format!(".tmp_{}_video.edmpart", id_str)),
                base_dir.join(format!(".tmp_{}_audio", id_str)),
                base_dir.join(format!(".tmp_{}_audio.edmpart", id_str)),
            ];
            if let Some(stem) = Path::new(&r.filename).file_stem().and_then(|s| s.to_str()) {
                if !stem.is_empty() {
                    if let Ok(entries) = std::fs::read_dir(&base_dir) {
                        for entry in entries.flatten() {
                            let p = entry.path();
                            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                                if name.starts_with(stem)
                                    && (name.ends_with(".part") || name.ends_with(".ytdl"))
                                {
                                    candidates.push(p);
                                }
                            }
                        }
                    }
                }
            }
            for path in candidates {
                if path.exists() {
                    delete_file_with_recycle_fallback(&path).await;
                }
            }
        }
    }

    // 6. Notify desktop frontend window
    telemetry::emit_downloads_changed(&state.app_handle, id_str, "removed");

    // 7. Auto-drain queued tasks now that a slot may have freed up
    try_start_next_queued(state);

    Ok(())
}

/// Remove completed download entries whose files were deleted from an accessible download folder.
/// Skips entries whose download folder is unavailable (e.g. disconnected drive) and never touches
/// active, queued, paused, failed, or partial downloads.
pub async fn reconcile_missing_files(state: &AppState) -> usize {
    let Ok(records) = state.store.list_all_downloads() else {
        return 0;
    };

    let mut removed = 0usize;
    for r in records {
        if r.state != DownloadState::Completed {
            continue;
        }
        let id_str = r.id.to_string();
        if crate::lock_unpoisoned(&state.tasks).contains_key(&id_str) {
            continue;
        }
        // Never auto-remove quarantined files or files currently being scanned by Defender.
        if matches!(
            state.store.get_scan_status(r.id).ok().flatten().as_deref(),
            Some("quarantined" | "scanning")
        ) {
            continue;
        }
        let save_dir = PathBuf::from(&r.save_dir);
        // If folder/drive is disconnected or unreadable, keep the entry intact.
        let Ok(meta) = std::fs::metadata(&save_dir) else {
            continue;
        };
        if !meta.is_dir() {
            continue;
        }
        let target = save_dir.join(&r.filename);
        // Only remove when the OS explicitly reports NotFound; ignore PermissionDenied or transient I/O errors.
        if matches!(
            std::fs::symlink_metadata(&target),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound
        ) {
            tracing::info!(
                "[RECONCILE] Completed file missing from accessible folder; removing entry id={} path={}",
                id_str,
                target.display()
            );
            let _ = state.store.delete_download(r.id);
            state.ws_manager.broadcast_task_removed(&id_str).await;
            telemetry::emit_downloads_changed(&state.app_handle, &id_str, "removed");
            removed += 1;
        }
    }
    removed
}

pub fn spawn_missing_file_reconciler(state: AppState, rt_handle: tokio::runtime::Handle) {
    rt_handle.spawn(async move {
        // Immediate check on app start / wake.
        let _ = reconcile_missing_files(&state).await;
        // shortcut: polls every 5s instead of OS directory watcher; upgrade to ReadDirectoryChangesW if instant deletion detection is needed.
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(5));
        loop {
            interval.tick().await;
            let _ = reconcile_missing_files(&state).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        extract::State as AxumState,
        http::{HeaderMap, StatusCode},
        response::IntoResponse,
        routing::get,
        Router,
    };
    use edm_core::adaptive::AdaptiveEngine;
    use edm_store::Store;
    use std::sync::atomic::AtomicUsize;

    fn make_test_state(db_path: &Path, save_dir: &Path) -> AppState {
        let store = Store::open(db_path).expect("open store");
        let settings = serde_json::json!({
            "downloads": {
                "maxActiveDownloads": 1,
                "defaultDirectory": save_dir.to_string_lossy().to_string(),
                "autoAdaptiveStreams": true,
                "maxConnectionsPerFile": 4
            },
            "storage": {
                "folderMode": "none",
                "filenameConflictPolicy": "overwrite"
            },
            "notifications": {
                "downloadCompleted": false
            }
        });
        store
            .set_setting("app_settings", &settings.to_string())
            .expect("set settings");

        let engine = Arc::new(AdaptiveEngine::new(store.clone()));
        let (tx_c, _rx_c) = tokio::sync::mpsc::channel(16);
        let (tx_a, _rx_a) = tokio::sync::mpsc::channel(16);
        let (tx_r, _rx_r) = tokio::sync::mpsc::channel(16);
        let (tx_p, _rx_p) = tokio::sync::mpsc::channel(16);
        let ws_manager = Arc::new(crate::ws_server::WsManager::new(
            "test-token".into(),
            crate::ws_server::EXTENSION_ID.into(),
            store.clone(),
            tx_c,
            tx_a,
            tx_r,
            tx_p,
        ));
        let lifecycle = Arc::new(crate::lifecycle::LifecycleManager::new(
            store.clone(),
            ws_manager.clone(),
        ));
        AppState {
            store,
            engine,
            tasks: Arc::new(Mutex::new(HashMap::new())),
            rt_handle: tokio::runtime::Handle::current(),
            ws_manager,
            tray_handle: Arc::new(Mutex::new(None)),
            app_handle: Arc::new(Mutex::new(None)),
            app_ready: Arc::new(tokio::sync::Notify::new()),
            pending_add_downloads: Arc::new(Mutex::new(std::collections::VecDeque::new())),
            lifecycle,
            power_countdown: Arc::new(crate::features::PowerCountdownController::new()),
            global_limiter: Arc::new(edm_core::TokenBucketLimiter::new(0)),
        }
    }

    #[derive(Clone)]
    struct TestServerState {
        payload: Arc<Vec<u8>>,
        req_count: Arc<AtomicUsize>,
    }

    async fn serve_file(
        AxumState(srv): AxumState<TestServerState>,
        headers: HeaderMap,
    ) -> impl IntoResponse {
        srv.req_count.fetch_add(1, Ordering::Relaxed);
        let total = srv.payload.len();
        if let Some(range_hdr) = headers
            .get(axum::http::header::RANGE)
            .and_then(|v| v.to_str().ok())
        {
            if let Some(spec) = range_hdr.strip_prefix("bytes=") {
                let mut parts = spec.split('-');
                let start = parts
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(0);
                let end = parts
                    .next()
                    .and_then(|s| {
                        if s.is_empty() {
                            None
                        } else {
                            s.parse::<usize>().ok()
                        }
                    })
                    .unwrap_or(total - 1)
                    .min(total - 1);
                if start <= end && start < total {
                    let slice = srv.payload[start..=end].to_vec();
                    let cr = format!("bytes {}-{}/{}", start, end, total);
                    return (
                        StatusCode::PARTIAL_CONTENT,
                        [
                            (axum::http::header::CONTENT_RANGE, cr),
                            (axum::http::header::ACCEPT_RANGES, "bytes".to_string()),
                            (axum::http::header::ETAG, "\"test-etag-1\"".to_string()),
                        ],
                        slice,
                    )
                        .into_response();
                }
            }
        }
        (
            StatusCode::OK,
            [
                (axum::http::header::ACCEPT_RANGES, "bytes".to_string()),
                (axum::http::header::ETAG, "\"test-etag-1\"".to_string()),
            ],
            srv.payload.as_ref().clone(),
        )
            .into_response()
    }

    async fn serve_cookie_file(
        AxumState(srv): AxumState<TestServerState>,
        headers: HeaderMap,
    ) -> impl IntoResponse {
        let cookie_ok = headers
            .get(axum::http::header::COOKIE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|c| c.contains("session=secret123"));
        if !cookie_ok {
            return (StatusCode::UNAUTHORIZED, "Missing or invalid cookie").into_response();
        }
        serve_file(AxumState(srv), headers).await.into_response()
    }

    #[tokio::test]
    async fn queue_three_files_with_max_concurrent_one_and_cookies() {
        ALLOW_LOOPBACK_IN_TESTS.store(true, Ordering::Relaxed);
        let temp_dir = std::env::temp_dir().join(format!("edm_queue_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("test.db");
        let save_dir = temp_dir.join("downloads");
        std::fs::create_dir_all(&save_dir).unwrap();

        let payload: Vec<u8> = (0..(2 * 1024 * 1024)).map(|i| (i % 251) as u8).collect();
        let srv_state = TestServerState {
            payload: Arc::new(payload),
            req_count: Arc::new(AtomicUsize::new(0)),
        };
        let app = Router::new()
            .route("/f1.bin", get(serve_file))
            .route("/f2.bin", get(serve_file))
            .route("/f3.bin", get(serve_cookie_file))
            .with_state(srv_state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let state = make_test_state(&db_path, &save_dir);
        let id1 = Uuid::new_v4();
        let id2 = Uuid::new_v4();
        let id3 = Uuid::new_v4();

        let r1 = execute_download(
            &state,
            id1,
            format!("http://{}/f1.bin", addr),
            Some("f1.bin".into()),
            Some(save_dir.clone()),
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let r2 = execute_download(
            &state,
            id2,
            format!("http://{}/f2.bin", addr),
            Some("f2.bin".into()),
            Some(save_dir.clone()),
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let r3 = execute_download(
            &state,
            id3,
            format!("http://{}/f3.bin", addr),
            Some("f3.bin".into()),
            Some(save_dir.clone()),
            None,
            None,
            Some("session=secret123".into()),
            None,
            None,
        )
        .unwrap();

        assert!(r1.1, "first should start immediately");
        assert!(!r2.1, "second should be queued");
        assert!(!r3.1, "third should be queued");

        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let records = state.store.list_all_downloads().unwrap();
            let done_count = records
                .iter()
                .filter(|r| r.state == DownloadState::Completed)
                .count();
            let failed: Vec<_> = records
                .iter()
                .filter(|r| matches!(r.state, DownloadState::Failed | DownloadState::LinkExpired))
                .map(|r| (r.filename.clone(), r.state.clone(), r.error_msg.clone()))
                .collect();
            if !failed.is_empty() {
                panic!("Queued download failed: {:?}", failed);
            }
            if done_count == 3 {
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                panic!(
                    "Timed out waiting for queued downloads. States: {:?}",
                    records
                        .iter()
                        .map(|r| (r.filename.clone(), r.state.clone(), r.error_msg.clone()))
                        .collect::<Vec<_>>()
                );
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }

        srv_handle.abort();
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn queue_expired_link_marks_link_expired_and_recovers_after_refresh() {
        ALLOW_LOOPBACK_IN_TESTS.store(true, Ordering::Relaxed);
        let temp_dir = std::env::temp_dir().join(format!("edm_exp_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("test.db");
        let save_dir = temp_dir.join("downloads");
        std::fs::create_dir_all(&save_dir).unwrap();

        let payload: Vec<u8> = (0..(2 * 1024 * 1024)).map(|i| (i % 251) as u8).collect();
        let srv_state = TestServerState {
            payload: Arc::new(payload.clone()),
            req_count: Arc::new(AtomicUsize::new(0)),
        };
        let app = Router::new()
            .route("/f1.bin", get(serve_file))
            .route(
                "/expired.bin",
                get(|| async { (StatusCode::GONE, "Link expired") }),
            )
            .route("/fresh.bin", get(serve_file))
            .with_state(srv_state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let state = make_test_state(&db_path, &save_dir);
        let id1 = Uuid::new_v4();
        let id2 = Uuid::new_v4();
        let id3 = Uuid::new_v4();

        execute_download(
            &state,
            id1,
            format!("http://{}/f1.bin", addr),
            Some("f1.bin".into()),
            Some(save_dir.clone()),
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        execute_download(
            &state,
            id2,
            format!("http://{}/expired.bin", addr),
            Some("exp.bin".into()),
            Some(save_dir.clone()),
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        execute_download(
            &state,
            id3,
            format!("http://{}/fresh.bin", addr),
            Some("f3.bin".into()),
            Some(save_dir.clone()),
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap();

        // Wait for f1 and f3 to complete, and exp.bin to be marked LinkExpired (one failed task must not stop the queue)
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let records = state.store.list_all_downloads().unwrap();
            let s1 = records
                .iter()
                .find(|r| r.id == id1)
                .map(|r| r.state.clone());
            let s2 = records
                .iter()
                .find(|r| r.id == id2)
                .map(|r| r.state.clone());
            let s3 = records
                .iter()
                .find(|r| r.id == id3)
                .map(|r| r.state.clone());
            if s1 == Some(DownloadState::Completed)
                && s2 == Some(DownloadState::LinkExpired)
                && s3 == Some(DownloadState::Completed)
            {
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                panic!(
                    "Timed out waiting for LinkExpired + queue continue: {:?}, {:?}, {:?}",
                    s1, s2, s3
                );
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }

        // Refresh link for id2 and resume
        let refreshed_url = format!("http://{}/fresh.bin", addr);
        crate::features::validate_and_refresh_link(&state.store, id2, &refreshed_url, None)
            .await
            .expect("refresh link should succeed");
        try_start_next_queued(&state);

        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let records = state.store.list_all_downloads().unwrap();
            let s2 = records
                .iter()
                .find(|r| r.id == id2)
                .map(|r| r.state.clone());
            if s2 == Some(DownloadState::Completed) {
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                panic!("Timed out waiting for refreshed task to complete: {:?}", s2);
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }

        let rec2 = state
            .store
            .list_all_downloads()
            .unwrap()
            .into_iter()
            .find(|r| r.id == id2)
            .unwrap();
        assert_eq!(
            std::fs::read(PathBuf::from(&rec2.save_dir).join(&rec2.filename)).unwrap(),
            payload
        );
        srv_handle.abort();
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn queue_survives_app_restart_with_cookies() {
        ALLOW_LOOPBACK_IN_TESTS.store(true, Ordering::Relaxed);
        let temp_dir = std::env::temp_dir().join(format!("edm_restart_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("test.db");
        let save_dir = temp_dir.join("downloads");
        std::fs::create_dir_all(&save_dir).unwrap();

        let payload: Vec<u8> = (0..(1024 * 1024)).map(|i| (i % 251) as u8).collect();
        let srv_state = TestServerState {
            payload: Arc::new(payload.clone()),
            req_count: Arc::new(AtomicUsize::new(0)),
        };
        let app = Router::new()
            .route("/cookie1.bin", get(serve_cookie_file))
            .route("/cookie2.bin", get(serve_cookie_file))
            .with_state(srv_state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let id1 = Uuid::new_v4();
        let id2 = Uuid::new_v4();
        {
            let state1 = make_test_state(&db_path, &save_dir);
            let r1 = execute_download_with_options(
                &state1,
                id1,
                format!("http://{}/cookie1.bin", addr),
                Some("c1.bin".into()),
                Some(save_dir.clone()),
                None,
                None,
                Some("session=secret123".into()),
                None,
                None,
                None,
                true,
            )
            .unwrap();
            let r2 = execute_download_with_options(
                &state1,
                id2,
                format!("http://{}/cookie2.bin", addr),
                Some("c2.bin".into()),
                Some(save_dir.clone()),
                None,
                None,
                Some("session=secret123".into()),
                None,
                None,
                None,
                true,
            )
            .unwrap();
            assert!(!r1.1 && !r2.1);
        }

        // Simulate app restart with a brand-new AppState pointing at the same SQLite DB
        let state2 = make_test_state(&db_path, &save_dir);
        try_start_next_queued(&state2);

        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let records = state2.store.list_all_downloads().unwrap();
            let done_count = records
                .iter()
                .filter(|r| r.state == DownloadState::Completed)
                .count();
            let failed: Vec<_> = records
                .iter()
                .filter(|r| matches!(r.state, DownloadState::Failed | DownloadState::LinkExpired))
                .map(|r| (r.filename.clone(), r.state.clone(), r.error_msg.clone()))
                .collect();
            if !failed.is_empty() {
                panic!("Restarted queued download failed: {:?}", failed);
            }
            if done_count == 2 {
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                panic!("Timed out waiting for restarted queued downloads");
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }

        let recs = state2.store.list_all_downloads().unwrap();
        let r1 = recs.iter().find(|r| r.id == id1).unwrap();
        let r2 = recs.iter().find(|r| r.id == id2).unwrap();
        assert_eq!(
            std::fs::read(PathBuf::from(&r1.save_dir).join(&r1.filename)).unwrap(),
            payload
        );
        assert_eq!(
            std::fs::read(PathBuf::from(&r2.save_dir).join(&r2.filename)).unwrap(),
            payload
        );
        srv_handle.abort();
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn reconcile_missing_files_removes_only_deleted_in_accessible_dir() {
        let temp_dir = std::env::temp_dir().join(format!("edm_reconcile_test_{}", Uuid::new_v4()));
        let accessible_dir = temp_dir.join("downloads");
        let disconnected_dir = temp_dir.join("unmounted_drive");
        std::fs::create_dir_all(&accessible_dir).unwrap();
        let db_path = temp_dir.join("test.db");

        let state = make_test_state(&db_path, &accessible_dir);

        let make_rec = |id: Uuid, name: &str, dir: &Path, st: DownloadState| DownloadRecord {
            id,
            url: format!("https://example.com/{}", name),
            final_url: None,
            filename: name.into(),
            save_dir: dir.to_string_lossy().to_string(),
            category: "General".into(),
            state: st,
            size_total: Some(12),
            size_done: 12,
            resumable: true,
            etag: None,
            last_modified: None,
            content_type: None,
            referer: None,
            user_agent: None,
            connections: 4,
            created_at: Utc::now(),
            error_msg: None,
        };

        let id_deleted = Uuid::new_v4();
        let id_present = Uuid::new_v4();
        let id_disconnected = Uuid::new_v4();
        let id_paused = Uuid::new_v4();

        std::fs::write(accessible_dir.join("present.bin"), b"hello world!").unwrap();
        state
            .store
            .insert_download(&make_rec(
                id_deleted,
                "deleted.bin",
                &accessible_dir,
                DownloadState::Completed,
            ))
            .unwrap();
        state
            .store
            .insert_download(&make_rec(
                id_present,
                "present.bin",
                &accessible_dir,
                DownloadState::Completed,
            ))
            .unwrap();
        state
            .store
            .insert_download(&make_rec(
                id_disconnected,
                "offline.bin",
                &disconnected_dir,
                DownloadState::Completed,
            ))
            .unwrap();
        state
            .store
            .insert_download(&make_rec(
                id_paused,
                "paused.bin",
                &accessible_dir,
                DownloadState::Paused,
            ))
            .unwrap();

        let removed = reconcile_missing_files(&state).await;
        assert_eq!(removed, 1, "only deleted.bin in accessible dir should be removed");

        let remaining: Vec<Uuid> = state
            .store
            .list_all_downloads()
            .unwrap()
            .into_iter()
            .map(|r| r.id)
            .collect();
        assert!(!remaining.contains(&id_deleted));
        assert!(remaining.contains(&id_present));
        assert!(remaining.contains(&id_disconnected));
        assert!(remaining.contains(&id_paused));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
