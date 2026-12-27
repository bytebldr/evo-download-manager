use edm_ipc::{DownloadState, ExtensionMessage};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use tauri::{command, State};
use uuid::Uuid;

use crate::os::{open_file, open_folder};
use crate::services::download_manager::remove_download_task;
use crate::services::extension_bridge::handle_extension_message;
use crate::state::AppState;

#[command]
pub async fn inspect_torrent_files(
    url: String,
    save_dir: Option<String>,
) -> Result<edm_core::packs::bittorrent::TorrentInspectionResult, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("URL or torrent path cannot be empty".into());
    }
    crate::os::validate_url_security(trimmed)?;
    let dir = save_dir
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    edm_core::packs::bittorrent::BitTorrentPack::inspect_torrent(trimmed, &dir).await
}

#[command]
pub async fn start_download(
    state: State<'_, AppState>,
    url: String,
    filename: Option<String>,
    save_dir: Option<String>,
    max_connections: Option<u32>,
    selected_files: Option<Vec<usize>>,
    queue_only: Option<bool>,
    cookies: Option<String>,
    referer: Option<String>,
    user_agent: Option<String>,
) -> Result<serde_json::Value, String> {
    let id = Uuid::new_v4();
    let save_path = save_dir.map(PathBuf::from);
    let (download_id, is_started) =
        crate::services::download_manager::execute_download_with_options(
            &state,
            id,
            url,
            filename,
            save_path,
            max_connections,
            None,
            cookies,
            referer,
            user_agent,
            selected_files,
            queue_only.unwrap_or(false),
        )?;

    Ok(serde_json::json!({
        "status": if is_started { "started" } else { "queued" },
        "id": download_id.to_string()
    }))
}

#[command]
pub async fn list_downloads(
    state: State<'_, AppState>,
    filter: Option<String>,
) -> Result<serde_json::Value, String> {
    let reply = handle_extension_message(ExtensionMessage::ListDownloads { filter }, &state).await;
    serde_json::to_value(reply).map_err(|e| e.to_string())
}

#[command]
pub async fn list_active_downloads(
    state: State<'_, AppState>,
) -> Result<serde_json::Value, String> {
    let reply =
        handle_extension_message(ExtensionMessage::ListDownloads { filter: None }, &state).await;
    if let edm_ipc::AppReply::DownloadList {
        downloads,
        active_count,
        queued_count,
        completed_count,
        aggregate_speed_bps,
    } = reply
    {
        let active: Vec<_> = downloads
            .into_iter()
            .filter(|d| {
                matches!(
                    d.state,
                    DownloadState::Downloading
                        | DownloadState::Probing
                        | DownloadState::Queued
                        | DownloadState::Verifying
                        | DownloadState::Paused
                )
            })
            .collect();
        return serde_json::to_value(edm_ipc::AppReply::DownloadList {
            downloads: active,
            active_count,
            queued_count,
            completed_count,
            aggregate_speed_bps,
        })
        .map_err(|e| e.to_string());
    }
    serde_json::to_value(reply).map_err(|e| e.to_string())
}

#[command]
pub async fn resume_download(
    state: State<'_, AppState>,
    id: String,
) -> Result<serde_json::Value, String> {
    if let Ok(uuid) = Uuid::parse_str(&id) {
        let records = state.store.list_all_downloads().unwrap_or_default();
        if let Some(_) = records.into_iter().find(|d| d.id == uuid) {
            let _ = state
                .store
                .update_download_state(uuid, DownloadState::Queued, None);

            state.ws_manager.sync_from_store().await;
            state.ws_manager.broadcast_snapshot().await;
            crate::services::download_manager::try_start_next_queued(&state);

            if let Ok(guard) = state.app_handle.lock() {
                if let Some(ref handle) = *guard {
                    use tauri::Emitter;
                    let _ = handle.emit(
                        "downloads-changed",
                        serde_json::json!({ "id": id, "action": "resumed" }),
                    );
                }
            }
            return Ok(serde_json::json!({ "status": "resumed", "id": id }));
        }
    }
    Err(format!("Task {} not found", id))
}

#[command]
pub fn cancel_download(
    state: State<'_, AppState>,
    id: String,
) -> Result<serde_json::Value, String> {
    {
        let mut tasks = state.tasks.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(task) = tasks.remove(&id) {
            task.cancelled.store(true, Ordering::Relaxed);
        }
    }
    if let Ok(uuid) = Uuid::parse_str(&id) {
        let _ = state.store.update_download_state(
            uuid,
            DownloadState::Cancelled,
            Some("Cancelled by user"),
        );
    }
    let ws_mgr = state.ws_manager.clone();
    state.rt_handle.spawn(async move {
        ws_mgr.sync_from_store().await;
        ws_mgr.broadcast_snapshot().await;
    });
    crate::services::download_manager::try_start_next_queued(&state);

    if let Ok(guard) = state.app_handle.lock() {
        if let Some(ref handle) = *guard {
            use tauri::Emitter;
            let _ = handle.emit(
                "downloads-changed",
                serde_json::json!({ "id": id, "action": "cancelled" }),
            );
        }
    }
    Ok(serde_json::json!({ "status": "cancelled", "id": id }))
}

#[command]
pub async fn delete_download(
    state: State<'_, AppState>,
    id: String,
    delete_file: Option<bool>,
) -> Result<serde_json::Value, String> {
    remove_download_task(&state, &id, delete_file.unwrap_or(false)).await?;
    Ok(serde_json::json!({ "status": "deleted", "id": id }))
}

#[command]
pub fn open_file_path(state: State<'_, AppState>, id: String) -> Result<serde_json::Value, String> {
    if let Ok(uuid) = Uuid::parse_str(&id) {
        if let Ok(records) = state.store.list_all_downloads() {
            if let Some(r) = records.into_iter().find(|d| d.id == uuid) {
                open_file(&r.save_dir, &r.filename);
                return Ok(serde_json::json!({ "status": "opened" }));
            }
        }
    }
    Err("Not found".into())
}

#[command]
pub fn open_dir_path(state: State<'_, AppState>, id: String) -> Result<serde_json::Value, String> {
    if let Ok(uuid) = Uuid::parse_str(&id) {
        if let Ok(records) = state.store.list_all_downloads() {
            if let Some(r) = records.into_iter().find(|d| d.id == uuid) {
                open_folder(&r.save_dir, &r.filename);
                return Ok(serde_json::json!({ "status": "opened" }));
            }
        }
    }
    Err("Not found".into())
}

#[command]
pub fn pause_download(state: State<'_, AppState>, id: String) -> Result<serde_json::Value, String> {
    {
        let mut tasks = state.tasks.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(task) = tasks.remove(&id) {
            task.cancelled.store(true, Ordering::Relaxed);
        }
    }
    if let Ok(uuid) = Uuid::parse_str(&id) {
        let _ = state
            .store
            .update_download_state(uuid, DownloadState::Paused, None);
    }
    let ws_mgr = state.ws_manager.clone();
    state.rt_handle.spawn(async move {
        ws_mgr.sync_from_store().await;
        ws_mgr.broadcast_snapshot().await;
    });
    crate::services::download_manager::try_start_next_queued(&state);

    if let Ok(guard) = state.app_handle.lock() {
        if let Some(ref handle) = *guard {
            use tauri::Emitter;
            let _ = handle.emit(
                "downloads-changed",
                serde_json::json!({ "id": id, "action": "paused" }),
            );
        }
    }
    Ok(serde_json::json!({ "status": "paused", "id": id }))
}

#[command]
pub fn get_download_telemetry(
    state: State<'_, AppState>,
    id: String,
) -> Result<serde_json::Value, String> {
    let tasks = state.tasks.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(task) = tasks.get(&id) {
        let lock = task.telemetry.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ref telem) = *lock {
            serde_json::to_value(telem).map_err(|e| e.to_string())
        } else {
            Ok(serde_json::json!({ "status": "initializing" }))
        }
    } else {
        Err(format!("Task {} not found", id))
    }
}

#[command]
pub fn get_stats(state: State<'_, AppState>) -> serde_json::Value {
    let tasks = state.tasks.lock().unwrap_or_else(|e| e.into_inner());
    let active_count = tasks.len();
    serde_json::json!({
        "status": "ready",
        "active_downloads": active_count,
        "engine": "adaptive_v1",
    })
}

#[command]
pub fn get_feature_packs() -> serde_json::Value {
    let packs = edm_core::FeaturePackManager::list_all_packs();
    serde_json::to_value(packs).unwrap_or_else(|_| serde_json::json!([]))
}

#[command]
pub fn set_speed_limit(
    state: State<'_, AppState>,
    bytes_per_sec: Option<u64>,
) -> Result<(), String> {
    let limit = bytes_per_sec.unwrap_or(0);
    state.global_limiter.set_limit(limit);
    // Persist so restarts retain the user's speed limit instead of resetting to unlimited.
    let mut settings_json = state
        .store
        .get_setting("app_settings")
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    if !settings_json.get("downloads").is_some_and(|d| d.is_object()) {
        settings_json["downloads"] = serde_json::json!({});
    }
    settings_json["downloads"]["globalSpeedLimitBytesPerSecond"] = serde_json::json!(limit);
    let _ = state.store.set_setting("app_settings", &settings_json.to_string());
    Ok(())
}
