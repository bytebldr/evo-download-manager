use super::{
    build_extension_settings_reply, emit_prompt_add_download_async, should_ask_before_download,
};
use edm_ipc::{AppReply, DownloadOverview, DownloadState, ExtensionMessage, PROTOCOL_VERSION};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use uuid::Uuid;

use crate::os::{secure_open_file, secure_open_folder};
use crate::services::download_manager::execute_download;
use crate::state::AppState;

pub async fn handle_extension_message(msg: ExtensionMessage, state: &AppState) -> AppReply {
    match msg {
        ExtensionMessage::Ping => AppReply::Pong,

        ExtensionMessage::Hello { .. } => build_extension_settings_reply(&state.store),

        ExtensionMessage::GetStatus => {
            let records = state.store.list_all_downloads().unwrap_or_default();
            let active = records
                .iter()
                .filter(|d| d.state == DownloadState::Downloading)
                .count();
            let queued = records
                .iter()
                .filter(|d| d.state == DownloadState::Queued)
                .count();
            let completed = records
                .iter()
                .filter(|d| d.state == DownloadState::Completed)
                .count();

            let mut agg_speed: u64 = 0;
            {
                let tasks = crate::lock_unpoisoned(&state.tasks);
                for r in &records {
                    if r.state == DownloadState::Downloading {
                        if let Some(h) = tasks.get(&r.id.to_string()) {
                            if let Ok(lock) = h.telemetry.lock() {
                                if let Some(ref telem) = *lock {
                                    agg_speed += telem.rolling_throughput_bps / 8;
                                }
                            }
                        }
                    }
                }
            }

            AppReply::Status {
                status: "connected".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                protocol: PROTOCOL_VERSION,
                active_downloads: active,
                queued_tasks: queued,
                completed_tasks: completed,
                aggregate_speed_bps: agg_speed,
                running: true,
                port: Some(14370),
                token: Some(state.ws_manager.get_token().to_string()),
            }
        }

        ExtensionMessage::ListDownloads { filter } => {
            let records = state.store.list_all_downloads().unwrap_or_default();
            let meta_map = state.store.list_all_downloads_meta().unwrap_or_default();
            let filter_lower = filter.unwrap_or_else(|| "all".into()).to_lowercase();
            let mut overviews = Vec::new();
            let mut active_count = 0;
            let mut queued_count = 0;
            let mut completed_count = 0;
            let mut aggregate_speed = 0u64;

            let tasks = crate::lock_unpoisoned(&state.tasks);

            for r in records {
                let live_handle = tasks
                    .get(&r.id.to_string())
                    .filter(|h| !h.cancelled.load(Ordering::Relaxed));
                let effective_state = if r.state == DownloadState::Queued && live_handle.is_some() {
                    DownloadState::Downloading
                } else {
                    r.state
                };
                let is_active = effective_state == DownloadState::Downloading;
                let is_queued = effective_state == DownloadState::Queued;
                let is_completed = effective_state == DownloadState::Completed;

                let mut current_speed = 0u64;
                let mut current_done = r.size_done;
                let mut current_total = r.size_total;
                let mut current_connections = r.connections;
                let mut current_eta = None;

                if is_active {
                    active_count += 1;
                    if let Some(h) = live_handle {
                        if let Ok(lock) = h.telemetry.lock() {
                            if let Some(ref telem) = *lock {
                                current_speed = telem.rolling_throughput_bps / 8;
                                current_done = telem.downloaded_bytes;
                                if telem.total_bytes.is_some() {
                                    current_total = telem.total_bytes;
                                }
                                current_connections = telem.target_connections.max(1);
                                current_eta = telem.eta_seconds;
                            }
                        }
                    }
                    aggregate_speed += current_speed;
                }
                if is_queued {
                    queued_count += 1;
                }
                if is_completed {
                    completed_count += 1;
                    if let Some(tot) = current_total {
                        if tot > 0 {
                            current_done = tot;
                        }
                    }
                    current_speed = 0;
                    current_connections = 0;
                    current_eta = None;
                }

                let matches_filter = match filter_lower.as_str() {
                    "active" => is_active || is_queued,
                    "completed" => is_completed,
                    "failed" => {
                        r.state == DownloadState::Failed || r.state == DownloadState::Cancelled
                    }
                    _ => true,
                };

                if matches_filter {
                    let (completed_at, snap) = meta_map.get(&r.id).cloned().unwrap_or((None, None));
                    overviews.push(DownloadOverview {
                        id: r.id,
                        url: r.url,
                        filename: r.filename,
                        save_dir: r.save_dir,
                        category: r.category,
                        state: effective_state,
                        size_total: current_total,
                        size_done: current_done,
                        resumable: r.resumable,
                        speed_bytes_per_sec: current_speed,
                        connections: current_connections,
                        eta_seconds: current_eta,
                        created_at: r.created_at,
                        completed_at,
                        error_msg: r.error_msg,
                        elapsed_seconds: snap.as_ref().map(|t| t.elapsed_seconds),
                        peak_speed_bps: snap.as_ref().map(|t| t.peak_speed_bps),
                        speed_history: snap.as_ref().and_then(|t| {
                            (!t.speed_history.is_empty()).then(|| t.speed_history.clone())
                        }),
                        upload_history: snap.as_ref().and_then(|t| {
                            (!t.upload_history.is_empty()).then(|| t.upload_history.clone())
                        }),
                        uploaded_bytes: snap.as_ref().map(|t| t.uploaded_bytes),
                        scan_status: state.store.get_scan_status(r.id).ok().flatten(),
                    });
                }
            }

            AppReply::DownloadList {
                downloads: overviews,
                active_count,
                queued_count,
                completed_count,
                aggregate_speed_bps: aggregate_speed,
            }
        }

        ExtensionMessage::GetDownload { id } => {
            let record = match state.store.get_download(id) {
                Ok(r) => r,
                Err(e) => {
                    return AppReply::Error {
                        message: format!("Failed to read download {}: {}", id, e),
                    };
                }
            };
            if let Some(r) = record {
                let tasks = crate::lock_unpoisoned(&state.tasks);
                let live_handle = tasks
                    .get(&id.to_string())
                    .filter(|h| !h.cancelled.load(Ordering::Relaxed));
                let effective_state = if r.state == DownloadState::Queued && live_handle.is_some() {
                    DownloadState::Downloading
                } else {
                    r.state
                };
                let mut speed = 0u64;
                let mut done = r.size_done;
                let mut total = r.size_total;
                let mut connections = r.connections;
                let mut eta_seconds = None;
                if effective_state == DownloadState::Downloading {
                    if let Some(h) = live_handle {
                        if let Ok(lock) = h.telemetry.lock() {
                            if let Some(ref telem) = *lock {
                                speed = telem.rolling_throughput_bps / 8;
                                done = telem.downloaded_bytes;
                                if telem.total_bytes.is_some() {
                                    total = telem.total_bytes;
                                }
                                connections = telem.target_connections.max(1);
                                eta_seconds = telem.eta_seconds;
                            }
                        }
                    }
                } else if effective_state == DownloadState::Completed {
                    if let Some(tot) = total {
                        if tot > 0 {
                            done = tot;
                        }
                    }
                    speed = 0;
                    connections = 0;
                    eta_seconds = None;
                }
                drop(tasks);
                let snap = state
                    .store
                    .get_download_telemetry_snapshot(r.id)
                    .ok()
                    .flatten();
                AppReply::DownloadDetail {
                    download: DownloadOverview {
                        id: r.id,
                        url: r.url,
                        filename: r.filename,
                        save_dir: r.save_dir,
                        category: r.category,
                        state: effective_state,
                        size_total: total,
                        size_done: done,
                        resumable: r.resumable,
                        speed_bytes_per_sec: speed,
                        connections,
                        eta_seconds,
                        created_at: r.created_at,
                        completed_at: state.store.get_completed_at(r.id).ok().flatten(),
                        error_msg: r.error_msg,
                        elapsed_seconds: snap.as_ref().map(|t| t.elapsed_seconds),
                        peak_speed_bps: snap.as_ref().map(|t| t.peak_speed_bps),
                        speed_history: snap.as_ref().and_then(|t| {
                            (!t.speed_history.is_empty()).then(|| t.speed_history.clone())
                        }),
                        upload_history: snap.as_ref().and_then(|t| {
                            (!t.upload_history.is_empty()).then(|| t.upload_history.clone())
                        }),
                        uploaded_bytes: snap.as_ref().map(|t| t.uploaded_bytes),
                        scan_status: state.store.get_scan_status(r.id).ok().flatten(),
                    },
                }
            } else {
                AppReply::Error {
                    message: format!("Download task {} not found", id),
                }
            }
        }

        ExtensionMessage::AddDownload {
            url,
            final_url,
            filename,
            size,
            cookies,
            referrer,
            user_agent,
            ..
        } => {
            let lower_url = url.trim().to_ascii_lowercase();
            if lower_url.starts_with("file:")
                || !(lower_url.starts_with("http://")
                    || lower_url.starts_with("https://")
                    || lower_url.starts_with("ftp://")
                    || lower_url.starts_with("ftps://")
                    || lower_url.starts_with("sftp://")
                    || lower_url.starts_with("magnet:")
                    || lower_url.starts_with("ed2k://"))
            {
                return AppReply::Error {
                    message: "Security violation: local paths and unsupported schemes are rejected from browser clients".into(),
                };
            }
            if let Err(err) = crate::os::validate_url_security(&url) {
                return AppReply::Error { message: err };
            }
            if let Some(ref fu) = final_url {
                if let Err(err) = crate::os::validate_url_security(fu) {
                    return AppReply::Error { message: err };
                }
            }
            let pairs: Vec<String> = cookies
                .iter()
                .map(|c| format!("{}={}", c.name, c.value))
                .collect();
            let cookie_header = if pairs.is_empty() {
                None
            } else {
                Some(pairs.join("; "))
            };
            if should_ask_before_download(state) {
                if emit_prompt_add_download_async(
                    state,
                    &url,
                    filename.as_deref(),
                    size,
                    cookie_header.as_deref(),
                    referrer.as_deref(),
                    user_agent.as_deref(),
                )
                .await
                {
                    return AppReply::Success {
                        action: "pending_confirmation".into(),
                        id: None,
                    };
                }
                return AppReply::Error {
                    message: "Failed to open Add Download confirmation window".into(),
                };
            }

            let id = Uuid::new_v4();
            match execute_download(
                state,
                id,
                url,
                filename,
                None,
                None,
                size,
                cookie_header,
                referrer,
                user_agent,
            ) {
                Ok((id, _)) => AppReply::Accepted { id },
                Err(err) => AppReply::Error { message: err },
            }
        }

        ExtensionMessage::PauseDownload { id } => {
            {
                let mut tasks = crate::lock_unpoisoned(&state.tasks);
                if let Some(task) = tasks.remove(&id.to_string()) {
                    task.cancelled.store(true, Ordering::Relaxed);
                }
            }
            if let Err(e) = state
                .store
                .update_download_state(id, DownloadState::Paused, None)
            {
                return AppReply::Error {
                    message: format!("Failed to pause download {}: {}", id, e),
                };
            }
            state.ws_manager.sync_from_store().await;
            state.ws_manager.broadcast_snapshot().await;
            crate::services::download_manager::try_start_next_queued(state);
            AppReply::Success {
                action: "pause".into(),
                id: Some(id),
            }
        }

        ExtensionMessage::ResumeDownload { id } => {
            match state.store.get_download(id) {
                Ok(Some(_)) => {
                    if let Err(e) =
                        state
                            .store
                            .update_download_state(id, DownloadState::Queued, None)
                    {
                        return AppReply::Error {
                            message: format!("Failed to resume download {}: {}", id, e),
                        };
                    }
                    state.ws_manager.sync_from_store().await;
                    state.ws_manager.broadcast_snapshot().await;
                    crate::services::download_manager::try_start_next_queued(state);
                }
                Ok(None) => {
                    return AppReply::Error {
                        message: format!("Download task {} not found", id),
                    };
                }
                Err(e) => {
                    return AppReply::Error {
                        message: format!("Failed to read download {}: {}", id, e),
                    };
                }
            }
            AppReply::Success {
                action: "resume".into(),
                id: Some(id),
            }
        }

        ExtensionMessage::CancelDownload { id } => {
            {
                let mut tasks = crate::lock_unpoisoned(&state.tasks);
                if let Some(task) = tasks.remove(&id.to_string()) {
                    task.cancelled.store(true, Ordering::Relaxed);
                }
            }
            if let Err(e) = state.store.update_download_state(
                id,
                DownloadState::Cancelled,
                Some("Cancelled by user"),
            ) {
                return AppReply::Error {
                    message: format!("Failed to cancel download {}: {}", id, e),
                };
            }
            state.ws_manager.sync_from_store().await;
            state.ws_manager.broadcast_snapshot().await;
            crate::services::download_manager::try_start_next_queued(state);
            AppReply::Success {
                action: "cancel".into(),
                id: Some(id),
            }
        }

        ExtensionMessage::RetryDownload { id } => {
            let record = match state.store.get_download(id) {
                Ok(Some(r)) => r,
                Ok(None) => {
                    return AppReply::Error {
                        message: format!("Download task {} not found", id),
                    };
                }
                Err(e) => {
                    return AppReply::Error {
                        message: format!("Failed to read download {}: {}", id, e),
                    };
                }
            };
            match execute_download(
                state,
                id,
                record.url,
                Some(record.filename),
                Some(PathBuf::from(record.save_dir)),
                Some(record.connections),
                record.size_total,
                None,
                record.referer,
                record.user_agent,
            ) {
                Ok(_) => {}
                Err(e) => {
                    return AppReply::Error {
                        message: format!("Retry failed: {}", e),
                    };
                }
            }
            state.ws_manager.sync_from_store().await;
            state.ws_manager.broadcast_snapshot().await;
            AppReply::Success {
                action: "retry".into(),
                id: Some(id),
            }
        }

        ExtensionMessage::OpenDownloadedFile { id } => {
            match state.store.get_download(id) {
                Ok(Some(r)) => {
                    if r.state != DownloadState::Completed {
                        return AppReply::Error {
                            message: "Cannot open file before download completes".into(),
                        };
                    }
                    if let Err(e) =
                        secure_open_file(&PathBuf::from(r.save_dir), &r.filename, "completed")
                    {
                        return AppReply::Error { message: e };
                    }
                }
                Ok(None) => {
                    return AppReply::Error {
                        message: format!("Download task {} not found", id),
                    };
                }
                Err(e) => {
                    return AppReply::Error {
                        message: format!("Failed to read download {}: {}", id, e),
                    };
                }
            }
            AppReply::Success {
                action: "open_file".into(),
                id: Some(id),
            }
        }

        ExtensionMessage::OpenDownloadFolder { id } => {
            match state.store.get_download(id) {
                Ok(Some(r)) => {
                    if let Err(e) = secure_open_folder(&PathBuf::from(r.save_dir), &r.filename) {
                        return AppReply::Error { message: e };
                    }
                }
                Ok(None) => {
                    return AppReply::Error {
                        message: format!("Download task {} not found", id),
                    };
                }
                Err(e) => {
                    return AppReply::Error {
                        message: format!("Failed to read download {}: {}", id, e),
                    };
                }
            }
            AppReply::Success {
                action: "open_folder".into(),
                id: Some(id),
            }
        }

        ExtensionMessage::RemoveDownloadHistory { id, delete_file } => {
            if let Err(e) = crate::services::download_manager::remove_download_task(
                state,
                &id.to_string(),
                delete_file.unwrap_or(false),
            )
            .await
            {
                return AppReply::Error { message: e };
            }
            AppReply::Success {
                action: "remove_history".into(),
                id: Some(id),
            }
        }

        _ => AppReply::Error {
            message: "Unsupported message type".into(),
        },
    }
}
