use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use edm_ipc::DownloadState;
use crate::state::{ActiveTaskHandle, AppState};
use super::{config, execute_download_internal, queued_selected_files_map, telemetry};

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

