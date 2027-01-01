use super::{config, execute_download_internal, queued_selected_files_map, telemetry};
use crate::state::{ActiveTaskHandle, AppState};
use chrono::Local;
use edm_ipc::DownloadState;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub fn try_start_next_queued(state: &AppState) {
    let settings_val = config::load_app_settings(state);
    let max_active = config::read_max_active_downloads(settings_val.as_ref());
    let queues =
        crate::commands::scheduler::load_queues_from_store(&state.store).unwrap_or_default();
    let category_policies = config::load_category_policies(state);
    let now = Local::now();

    let records = match state.store.list_all_downloads() {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("Queue scheduler failed to list downloads: {}", e);
            return;
        }
    };

    let mut active_by_queue: HashMap<String, usize> = HashMap::new();
    let mut active_by_category: HashMap<String, usize> = HashMap::new();
    let mut queued_items = Vec::new();
    {
        let active_tasks = crate::lock_unpoisoned(&state.tasks);
        for rec in &records {
            let id_str = rec.id.to_string();
            let is_running = active_tasks
                .get(&id_str)
                .is_some_and(|h| !h.cancelled.load(Ordering::Relaxed));
            if is_running {
                if let Some(q) = queues
                    .iter()
                    .find(|q| q.task_ids.iter().any(|tid| tid == &id_str))
                {
                    *active_by_queue.entry(q.id.clone()).or_insert(0) += 1;
                }
                *active_by_category
                    .entry(rec.category.to_ascii_lowercase())
                    .or_insert(0) += 1;
            }
            if rec.state == DownloadState::Queued {
                queued_items.push(rec.clone());
            }
        }
    }

    if queued_items.is_empty() {
        return;
    }
    // FIFO order: oldest created first
    queued_items.sort_by_key(|d| d.created_at);

    // Reserve slots synchronously under state.tasks lock so concurrent callers
    // cannot double-start the same queued download or exceed caps.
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

            // Enforce per-queue enabled flag, schedule window, concurrency, and speed cap.
            let mut speed_cap: Option<u64> = None;
            if let Some(owner_q) = queues
                .iter()
                .find(|q| q.task_ids.iter().any(|tid| tid == &id_str))
            {
                if !owner_q.enabled || !owner_q.schedule.is_within_window(now) {
                    continue;
                }
                let running_in_q = active_by_queue.get(&owner_q.id).copied().unwrap_or(0);
                if running_in_q >= owner_q.max_concurrent.max(1) as usize {
                    continue;
                }
                if let Some(lim) = owner_q.max_speed_bps.filter(|&v| v > 0) {
                    speed_cap = Some(lim);
                }
            }

            // Enforce per-category policy max_concurrent and max_speed_bps.
            let cat_key = queued.category.to_ascii_lowercase();
            if let Some(policy) =
                edm_core::routing::find_category_policy(&queued.category, &category_policies)
            {
                if let Some(cat_max) = policy.max_concurrent {
                    let running_in_cat = active_by_category.get(&cat_key).copied().unwrap_or(0);
                    if running_in_cat >= cat_max.max(1) as usize {
                        continue;
                    }
                }
                if let Some(cat_lim) = policy.max_speed_bps.filter(|&v| v > 0) {
                    speed_cap = Some(speed_cap.map_or(cat_lim, |prev| prev.min(cat_lim)));
                }
            }

            if let Err(e) =
                state
                    .store
                    .update_download_state(queued.id, DownloadState::Downloading, None)
            {
                tracing::error!(
                    "Failed to mark queued download {} Downloading in SQLite: {}",
                    id_str,
                    e
                );
                continue;
            }
            if let Some(owner_q) = queues
                .iter()
                .find(|q| q.task_ids.iter().any(|tid| tid == &id_str))
            {
                *active_by_queue.entry(owner_q.id.clone()).or_insert(0) += 1;
            }
            *active_by_category.entry(cat_key).or_insert(0) += 1;
            tasks.insert(
                id_str,
                ActiveTaskHandle {
                    cancelled: Arc::new(AtomicBool::new(false)),
                    telemetry: Arc::new(Mutex::new(None)),
                },
            );
            picked.push((queued, speed_cap));
        }
        picked
    };

    for (queued, speed_cap) in reserved {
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
            "[QUEUE START] id={} url={} filename={} save_dir={} has_cookies={} has_referer={} has_ua={} conns={} speed_cap={:?}",
            queued.id,
            redacted_url,
            queued.filename,
            queued.save_dir,
            decrypted_cookies.is_some(),
            queued.referer.is_some(),
            queued.user_agent.is_some(),
            queued.connections,
            speed_cap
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
                None,
                speed_cap,
            ) {
                tracing::error!("Queued download {} failed to start: {}", id_str, err);
                crate::lock_unpoisoned(&state_clone.tasks).remove(&id_str);
                if let Err(db_err) = state_clone.store.update_download_state(
                    queued.id,
                    DownloadState::Failed,
                    Some(&err),
                ) {
                    tracing::error!(
                        "Failed to mark queued download {} Failed in SQLite: {}",
                        id_str,
                        db_err
                    );
                }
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
