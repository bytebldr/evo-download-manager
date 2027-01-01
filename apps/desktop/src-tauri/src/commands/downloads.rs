use edm_ipc::{DownloadState, ExtensionMessage};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use tauri::{command, State};
use uuid::Uuid;

use crate::os::{secure_open_file, secure_open_folder};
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

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartDownloadRequest {
    pub url: String,
    pub filename: Option<String>,
    pub save_dir: Option<String>,
    pub max_connections: Option<u32>,
    pub selected_files: Option<Vec<usize>>,
    pub queue_only: Option<bool>,
    pub cookies: Option<String>,
    pub referer: Option<String>,
    pub user_agent: Option<String>,
    pub torrent_power: Option<edm_core::adaptive::types::TorrentPowerConfig>,
    pub queue_id: Option<String>,
}

#[command]
pub async fn start_download(
    state: State<'_, AppState>,
    req: StartDownloadRequest,
) -> Result<serde_json::Value, String> {
    let id = Uuid::new_v4();
    let save_path = req.save_dir.map(PathBuf::from);
    let queue_only = req.queue_only.unwrap_or(false)
        || req
            .queue_id
            .as_deref()
            .is_some_and(|q| !q.trim().is_empty());
    let (download_id, is_started) =
        crate::services::download_manager::execute_download_with_overrides(
            &state,
            crate::services::download_manager::DownloadRequestOptions {
                id,
                url: req.url,
                filename: req.filename,
                save_dir: save_path,
                max_connections: req.max_connections,
                size_total: None,
                cookies: req.cookies,
                referer: req.referer,
                user_agent: req.user_agent,
                selected_files: req.selected_files,
                queue_only,
                torrent_power: req.torrent_power,
            },
        )?;

    if let Some(ref qid) = req.queue_id {
        if !qid.trim().is_empty() {
            crate::commands::scheduler::assign_task_to_queue(
                &state,
                qid,
                &download_id.to_string(),
            )?;
            crate::services::download_manager::try_start_next_queued(&state);
        }
    }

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
    let uuid = Uuid::parse_str(&id).map_err(|_| format!("Invalid task ID: {}", id))?;
    let Some(_) = state.store.get_download(uuid).map_err(|e| e.to_string())? else {
        return Err(format!("Task {} not found", id));
    };
    state
        .store
        .update_download_state(uuid, DownloadState::Queued, None)
        .map_err(|e| e.to_string())?;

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
    Ok(serde_json::json!({ "status": "resumed", "id": id }))
}

#[command]
pub fn cancel_download(
    state: State<'_, AppState>,
    id: String,
) -> Result<serde_json::Value, String> {
    let uuid = Uuid::parse_str(&id).map_err(|_| format!("Invalid task ID: {}", id))?;
    {
        let mut tasks = state.tasks.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(task) = tasks.remove(&id) {
            task.cancelled.store(true, Ordering::Relaxed);
        }
    }
    state
        .store
        .update_download_state(uuid, DownloadState::Cancelled, Some("Cancelled by user"))
        .map_err(|e| e.to_string())?;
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
    let uuid = Uuid::parse_str(&id).map_err(|_| format!("Invalid task ID: {}", id))?;
    let Some(r) = state.store.get_download(uuid).map_err(|e| e.to_string())? else {
        return Err("Not found".into());
    };
    let status = if r.state == DownloadState::Completed {
        "completed"
    } else {
        "downloading"
    };
    secure_open_file(&PathBuf::from(r.save_dir), &r.filename, status)?;
    Ok(serde_json::json!({ "status": "opened" }))
}

#[command]
pub fn open_dir_path(state: State<'_, AppState>, id: String) -> Result<serde_json::Value, String> {
    let uuid = Uuid::parse_str(&id).map_err(|_| format!("Invalid task ID: {}", id))?;
    let Some(r) = state.store.get_download(uuid).map_err(|e| e.to_string())? else {
        return Err("Not found".into());
    };
    secure_open_folder(&PathBuf::from(r.save_dir), &r.filename)?;
    Ok(serde_json::json!({ "status": "opened" }))
}

#[command]
pub fn pause_download(state: State<'_, AppState>, id: String) -> Result<serde_json::Value, String> {
    let uuid = Uuid::parse_str(&id).map_err(|_| format!("Invalid task ID: {}", id))?;
    {
        let mut tasks = state.tasks.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(task) = tasks.remove(&id) {
            task.cancelled.store(true, Ordering::Relaxed);
        }
    }
    state
        .store
        .update_download_state(uuid, DownloadState::Paused, None)
        .map_err(|e| e.to_string())?;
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
    if !settings_json
        .get("downloads")
        .is_some_and(|d| d.is_object())
    {
        settings_json["downloads"] = serde_json::json!({});
    }
    settings_json["downloads"]["globalSpeedLimitBytesPerSecond"] = serde_json::json!(limit);
    state
        .store
        .set_setting("app_settings", &settings_json.to_string())
        .map_err(|e| e.to_string())?;
    state.ws_manager.bump_rev();
    Ok(())
}
