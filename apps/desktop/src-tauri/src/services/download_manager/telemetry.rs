use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use edm_core::adaptive::AdaptiveTelemetry;
use edm_ipc::DownloadState;
use edm_store::Store;
use uuid::Uuid;

use crate::features::PowerCountdownController;
use crate::ws_server::WsManager;

/// Emit a `downloads-changed` Tauri event to the frontend window if available.
pub(super) fn emit_downloads_changed(
    app_handle: &Arc<Mutex<Option<tauri::AppHandle>>>,
    id: &str,
    action: &str,
) {
    if let Ok(guard) = app_handle.lock() {
        if let Some(ref handle) = *guard {
            use tauri::Emitter;
            let _ = handle.emit(
                "downloads-changed",
                serde_json::json!({ "id": id, "action": action }),
            );
        }
    }
}

pub(super) struct WsRegisterArgs {
    pub id: String,
    pub filename: String,
    pub save_dir: PathBuf,
    pub size_total: Option<u64>,
    pub status: &'static str,
    pub broadcast_snapshot: bool,
}

/// Register a task in `WsManager` (either `"queued"` or `"downloading"`), optionally broadcasting a snapshot.
pub(super) fn spawn_ws_register(
    rt_handle: &tokio::runtime::Handle,
    ws_manager: Arc<WsManager>,
    args: WsRegisterArgs,
) {
    rt_handle.spawn(async move {
        ws_manager
            .register_task(
                args.id,
                args.filename,
                args.save_dir,
                args.size_total,
                args.status.into(),
                Some(Utc::now().timestamp_millis() as u64),
            )
            .await;
        if args.broadcast_snapshot {
            ws_manager.broadcast_snapshot().await;
        }
    });
}

/// Bounded 60-sample ring buffer held only while a download is active (freed on completion).
pub(super) struct ActiveTelemetryRecorder {
    started_at: Instant,
    base_elapsed: u64,
    last_sample: Instant,
    last_flush: Instant,
    speed_history: Vec<u64>,
    upload_history: Vec<u64>,
    peak_speed_bps: u64,
    uploaded_bytes: u64,
}

impl ActiveTelemetryRecorder {
    pub(super) fn from_store(store: &Store, id: Uuid) -> Self {
        let now = Instant::now();
        let prev = store
            .get_download_telemetry_snapshot(id)
            .ok()
            .flatten()
            .unwrap_or_default();
        Self {
            started_at: now,
            base_elapsed: prev.elapsed_seconds,
            last_sample: now,
            last_flush: now,
            speed_history: prev.speed_history,
            upload_history: prev.upload_history,
            peak_speed_bps: prev.peak_speed_bps,
            uploaded_bytes: prev.uploaded_bytes,
        }
    }

    pub(super) fn record(&mut self, speed_bps: u64, upload_bps: u64, uploaded_bytes: u64) -> bool {
        // Ignore initial burst flush during first 2s so peak reflects sustained throughput.
        if self.started_at.elapsed() >= Duration::from_secs(2) {
            self.peak_speed_bps = self.peak_speed_bps.max(speed_bps);
        }
        self.uploaded_bytes = self.uploaded_bytes.max(uploaded_bytes);
        if self.last_sample.elapsed() >= Duration::from_secs(1) {
            self.last_sample = Instant::now();
            self.speed_history.push(speed_bps);
            if self.speed_history.len() > 60 {
                let overflow = self.speed_history.len() - 60;
                self.speed_history.drain(..overflow);
            }
            self.upload_history.push(upload_bps);
            if self.upload_history.len() > 60 {
                let overflow = self.upload_history.len() - 60;
                self.upload_history.drain(..overflow);
            }
        }
        if self.last_flush.elapsed() >= Duration::from_secs(5) {
            self.last_flush = Instant::now();
            return true;
        }
        false
    }

    pub(super) fn snapshot(&self) -> edm_store::PersistedDownloadTelemetry {
        let elapsed = self
            .base_elapsed
            .saturating_add(self.started_at.elapsed().as_secs());
        let mut speed_history = self.speed_history.clone();
        if speed_history.is_empty() && self.peak_speed_bps > 0 {
            speed_history.push(self.peak_speed_bps);
        }
        edm_store::PersistedDownloadTelemetry {
            elapsed_seconds: elapsed,
            peak_speed_bps: self.peak_speed_bps,
            speed_history,
            upload_history: self.upload_history.clone(),
            uploaded_bytes: self.uploaded_bytes,
        }
    }
}

/// Build the throttled telemetry callback for DB progress persistence and WS broadcasts.
pub(super) fn build_telemetry_callback(
    id: Uuid,
    ws_id: String,
    telem_target: Arc<Mutex<Option<AdaptiveTelemetry>>>,
    recorder: Arc<Mutex<ActiveTelemetryRecorder>>,
    store: Store,
    ws_mgr: Arc<WsManager>,
) -> Arc<dyn Fn(AdaptiveTelemetry) + Send + Sync> {
    let last_db_bytes = Arc::new(AtomicU64::new(0));
    let last_db_time = Arc::new(Mutex::new(Instant::now()));
    let last_ws_time = Arc::new(Mutex::new(Instant::now()));

    Arc::new(move |telem: AdaptiveTelemetry| {
        if let Ok(mut lock) = telem_target.lock() {
            *lock = Some(telem.clone());
        }

        // Use sustained throughput (not raw instant burst) so socket flushes don't spike peak speed.
        let speed_bytes = if telem.rolling_throughput_bps > 0 {
            telem.rolling_throughput_bps / 8
        } else {
            telem.aggregate_goodput_bytes_per_sec
        };
        let upload_bytes_per_sec = telem.upload_throughput_bps / 8;
        let maybe_snap = {
            let mut rec = crate::lock_unpoisoned(&recorder);
            if rec.record(speed_bytes, upload_bytes_per_sec, telem.uploaded_bytes) {
                Some(rec.snapshot())
            } else {
                None
            }
        };
        if let Some(snap) = maybe_snap {
            if let Err(e) = store.set_download_telemetry_snapshot(id, &snap) {
                tracing::warn!("Failed to persist telemetry snapshot for {}: {}", id, e);
            }
        }

        // Low-overhead throttled database persistence (at most once per 1.5s, only when bytes advance)
        let prev_bytes = last_db_bytes.load(Ordering::Relaxed);
        let should_update_db = {
            let mut inst = crate::lock_unpoisoned(&last_db_time);
            if inst.elapsed() >= Duration::from_millis(1500) && telem.downloaded_bytes != prev_bytes
            {
                *inst = Instant::now();
                true
            } else {
                false
            }
        };
        if should_update_db {
            last_db_bytes.store(telem.downloaded_bytes, Ordering::Relaxed);
            if let Err(e) = store.update_download_size_and_progress(
                id,
                telem.downloaded_bytes,
                telem.total_bytes,
            ) {
                tracing::warn!("Failed to persist download progress for {}: {}", id, e);
            }
        }

        // Low-overhead throttled WebSocket progress broadcast (at most every 250ms)
        let should_update_ws = {
            let mut inst = crate::lock_unpoisoned(&last_ws_time);
            if inst.elapsed() >= Duration::from_millis(250) {
                *inst = Instant::now();
                true
            } else {
                false
            }
        };
        if should_update_ws {
            let ws_mgr_c = ws_mgr.clone();
            let id_c = ws_id.clone();
            // Only report "completed" over WS once backend reports verified Completed phase.
            let status_str = if telem.phase.as_deref() == Some("Completed") {
                "completed"
            } else {
                "downloading"
            };
            tokio::spawn(async move {
                ws_mgr_c
                    .update_task_progress(
                        &id_c,
                        telem.downloaded_bytes,
                        telem.total_bytes,
                        speed_bytes,
                        status_str,
                    )
                    .await;
            });
        }
    })
}

fn dir_size_recursive(dir: &std::path::Path) -> u64 {
    let mut total = 0u64;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                total += dir_size_recursive(&p);
            } else {
                total += std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    total
}

fn is_user_cancelled_error(msg: &str) -> bool {
    let lower = msg.trim().to_ascii_lowercase();
    lower == "cancelled"
        || lower.contains("download cancelled")
        || lower.contains("cancelled by user")
        || lower.contains("task cancelled")
        || lower.contains("operation cancelled")
}

fn is_http_expiry_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    if lower.contains("waf") {
        return false;
    }
    if lower.contains("link expired")
        || lower.contains("url expired")
        || lower.contains("token expired")
        || lower.contains("signature expired")
        || lower.contains("401 unauthorized")
        || lower.contains("403 forbidden")
        || lower.contains("404 not found")
        || lower.contains("410 gone")
    {
        return true;
    }
    const PREFIXES: &[&str] = &[
        "http ",
        "http/",
        "status ",
        "status: ",
        "code ",
        "returned ",
    ];
    const CODES: &[&str] = &["401", "403", "404", "410"];
    for prefix in PREFIXES {
        for code in CODES {
            let needle = format!("{prefix}{code}");
            let mut start = 0;
            while let Some(pos) = lower[start..].find(&needle) {
                let end = start + pos + needle.len();
                let next_ok = lower[end..]
                    .chars()
                    .next()
                    .is_none_or(|c| !c.is_ascii_alphanumeric());
                if next_ok {
                    return true;
                }
                start = end;
            }
        }
    }
    false
}

fn is_http_status_code(msg: &str, code: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    if lower.contains(&format!("{code} too many")) {
        return true;
    }
    for prefix in ["http ", "status ", "status: ", "code ", "returned "] {
        let needle = format!("{prefix}{code}");
        if let Some(pos) = lower.find(&needle) {
            let end = pos + needle.len();
            if lower[end..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_ascii_alphanumeric())
            {
                return true;
            }
        }
    }
    false
}

/// Map `PackExecutor::execute` output into final `DownloadState`, optional error message, verified size, and actual final path.
pub(super) fn classify_execution_result(
    result: Result<PathBuf, String>,
) -> (DownloadState, Option<String>, Option<u64>, Option<PathBuf>) {
    match result {
        Ok(final_path) => {
            let s = if final_path.is_dir() {
                dir_size_recursive(&final_path)
            } else {
                std::fs::metadata(&final_path).map(|m| m.len()).unwrap_or(0)
            };
            if s > 0 {
                (DownloadState::Completed, None, Some(s), Some(final_path))
            } else {
                (
                    DownloadState::Failed,
                    Some("Download failed: 0 bytes received or merge failed".to_string()),
                    None,
                    None,
                )
            }
        }
        Err(ref e) if is_user_cancelled_error(e) => (DownloadState::Paused, None, None, None),
        Err(ref e) if is_http_expiry_error(e) => (
            DownloadState::LinkExpired,
            Some(
                "Download link expired (HTTP 401/403/404/410). Refresh link to resume.".to_string(),
            ),
            None,
            None,
        ),
        Err(ref e) if is_http_status_code(e, "429") => (
            DownloadState::Failed,
            Some("HTTP 429 Rate Limited".to_string()),
            None,
            None,
        ),
        Err(ref e)
            if e.to_ascii_lowercase().contains("connection stalled")
                || e.to_ascii_lowercase().contains("stalled") =>
        {
            (
                DownloadState::Failed,
                Some("Connection Stalled".to_string()),
                None,
                None,
            )
        }
        Err(e) => (
            DownloadState::Failed,
            Some(edm_core::observability::redact_secrets(&e)),
            None,
            None,
        ),
    }
}

/// Persist final state/history, apply MOTW, notify user, trigger post-queue power action, and broadcast WS update.
#[allow(clippy::too_many_arguments)]
pub(super) async fn handle_download_completion(
    id: Uuid,
    ws_id: &str,
    url: &str,
    filename: &str,
    save_path: &std::path::Path,
    actual_final_path: Option<PathBuf>,
    referer: Option<&str>,
    effective_size: Option<u64>,
    final_state: DownloadState,
    error_msg: Option<String>,
    verified_size: Option<u64>,
    final_telemetry: edm_store::PersistedDownloadTelemetry,
    store: &Store,
    ws_mgr: &Arc<WsManager>,
    power_ctrl: &Arc<PowerCountdownController>,
    app_handle_opt: Option<tauri::AppHandle>,
) {
    // Guard against post-deletion resurrection and avoid overwriting explicit Cancelled with Paused
    let existing = match store.get_download(id) {
        Ok(rec) => rec,
        Err(e) => {
            tracing::error!("Failed to load download {} on completion: {}", id, e);
            return;
        }
    };

    let Some(existing_rec) = existing else {
        return;
    };

    if final_state == DownloadState::Paused
        && matches!(
            existing_rec.state,
            DownloadState::Cancelled | DownloadState::Queued
        )
    {
        return;
    }

    let mut final_telemetry = final_telemetry;
    if final_state == DownloadState::Completed && final_telemetry.elapsed_seconds == 0 {
        final_telemetry.elapsed_seconds = 1;
    }
    if let Err(e) = store.set_download_telemetry_snapshot(id, &final_telemetry) {
        tracing::warn!("Failed to persist final telemetry for {}: {}", id, e);
    }
    if let Err(e) = store.update_download_state(id, final_state, error_msg.as_deref()) {
        tracing::error!("Failed to persist final state for {}: {}", id, e);
    }
    if let Some(vs) = verified_size {
        if let Err(e) = store.update_download_size_and_progress(id, vs, Some(vs)) {
            tracing::warn!("Failed to persist verified size for {}: {}", id, e);
        }
    }

    if final_state == DownloadState::Completed {
        let full_path = actual_final_path.unwrap_or_else(|| save_path.join(filename));
        if full_path.is_dir() {
            if let Some(dir_name) = full_path.file_name().and_then(|n| n.to_str()) {
                if let Err(e) = store.update_download_filename(id, dir_name) {
                    tracing::warn!("Failed to update directory filename for {}: {}", id, e);
                }
            }
        }
        let display_name = full_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(filename);
        crate::os::security_scan::spawn_post_download_scan(
            id,
            ws_id.to_string(),
            full_path.clone(),
            url.to_string(),
            store.clone(),
            ws_mgr.clone(),
        );
        crate::os::archive::spawn_post_download_extract(
            full_path.clone(),
            store.clone(),
            app_handle_opt.clone(),
        );
        if let Err(e) = store.purge_encrypted_cookies(id) {
            tracing::warn!("Failed to purge encrypted cookies for {}: {}", id, e);
        }
        let app_settings = store
            .get_setting("app_settings")
            .ok()
            .flatten()
            .and_then(|json| serde_json::from_str::<serde_json::Value>(&json).ok());
        let notify_completed = app_settings
            .as_ref()
            .and_then(|v| v.get("notifications")?.get("downloadCompleted")?.as_bool())
            .unwrap_or(true);
        let play_sound = app_settings
            .as_ref()
            .and_then(|v| v.get("notifications")?.get("playSound")?.as_bool())
            .unwrap_or(true);
        if notify_completed {
            let _ = crate::os::notifications::send_system_notification_with_sound(
                "EDM Download Complete",
                &format!("{} has finished downloading.", display_name),
                Some(&full_path.to_string_lossy()),
                play_sound,
            );
        }
        if let Ok(Some(r)) = store.get_download(id) {
            if let Err(e) = store.add_to_history(&r, Utc::now()) {
                tracing::warn!("Failed to record download {} in history: {}", id, e);
            }
        }
        // Scope post_action to the completed task's queue (or unassigned default queue).
        let scheduled_queues =
            crate::commands::scheduler::load_queues_from_store(store).unwrap_or_default();
        let all_records = store.list_all_downloads().unwrap_or_default();
        let id_str = id.to_string();
        let owner_queue = scheduled_queues
            .iter()
            .find(|q| q.task_ids.iter().any(|tid| tid == &id_str));
        let (post_action, scoped_records): (String, Vec<_>) = if let Some(q) = owner_queue {
            let scoped = all_records
                .into_iter()
                .filter(|r| q.task_ids.iter().any(|tid| tid == &r.id.to_string()))
                .collect();
            (q.post_action.clone(), scoped)
        } else {
            let action = scheduled_queues
                .iter()
                .find(|q| q.id == "default")
                .map(|q| q.post_action.clone())
                .or_else(|| {
                    store.list_queues().ok().and_then(|qs| {
                        qs.into_iter()
                            .find(|q| q.id == "default")
                            .map(|q| q.post_action)
                    })
                })
                .unwrap_or_else(|| "none".to_string());
            let scoped = all_records
                .into_iter()
                .filter(|r| {
                    !scheduled_queues.iter().any(|q| {
                        q.id != "default" && q.task_ids.iter().any(|tid| tid == &r.id.to_string())
                    })
                })
                .collect();
            (action, scoped)
        };
        if post_action != "none" && !scoped_records.is_empty() {
            let all_done = scoped_records
                .iter()
                .all(|d| d.state == DownloadState::Completed);
            let no_errors = scoped_records
                .iter()
                .all(|d| d.state != DownloadState::Failed && d.state != DownloadState::LinkExpired);
            if all_done && no_errors {
                power_ctrl.start_countdown(&post_action, ws_mgr.clone(), app_handle_opt);
            }
        }
    } else if final_state == DownloadState::LinkExpired {
        ws_mgr
            .broadcast_refresh_link(&id.to_string(), referer, filename, effective_size)
            .await;
    }

    if matches!(
        final_state,
        DownloadState::Completed | DownloadState::Failed
    ) {
        if let Ok(Some(raw_cfg)) = store.get_setting("edm_automation_config") {
            if let Ok(cfg) =
                serde_json::from_str::<edm_core::automation::webhooks::AutomationConfig>(&raw_cfg)
            {
                if cfg.on_complete_enabled {
                    if let Some(ref hook_url) = cfg.webhook_url {
                        let hook_url = hook_url.trim().to_string();
                        if !hook_url.is_empty() {
                            let event = if final_state == DownloadState::Completed {
                                "edm.download.completed"
                            } else {
                                "edm.download.failed"
                            };
                            let payload = serde_json::json!({
                                "event": event,
                                "id": id.to_string(),
                                "filename": filename,
                                "url": url.split('?').next().unwrap_or(url),
                                "sizeBytes": verified_size.or(effective_size),
                                "error": error_msg,
                            });
                            tokio::spawn(async move {
                                if let Err(e) =
                                    edm_core::automation::webhooks::dispatch_completion_webhook(
                                        &hook_url, payload,
                                    )
                                    .await
                                {
                                    tracing::warn!(
                                        "Completion webhook to {} failed: {}",
                                        edm_core::observability::redact_secrets(&hook_url),
                                        edm_core::observability::redact_secrets(&e)
                                    );
                                }
                            });
                        }
                    }
                }
            }
        }
    }

    let final_status_str = match final_state {
        DownloadState::Completed => "completed".to_string(),
        DownloadState::Paused => "paused".to_string(),
        DownloadState::LinkExpired => "needs_fresh_link".to_string(),
        _ => "failed".to_string(),
    };
    let (final_done, final_total) = match store.get_download(id) {
        Ok(Some(d)) => (d.size_done, d.size_total),
        _ => (0, effective_size),
    };
    let final_total = verified_size.or(final_total);
    let final_done = verified_size.unwrap_or(final_done);

    let ws_mgr_fin = ws_mgr.clone();
    let ws_id_fin = ws_id.to_string();
    tokio::spawn(async move {
        if final_state == DownloadState::Failed {
            ws_mgr_fin.update_task_error(&ws_id_fin, error_msg).await;
        } else {
            ws_mgr_fin
                .update_task_progress(&ws_id_fin, final_done, final_total, 0, &final_status_str)
                .await;
        }
        ws_mgr_fin.broadcast_snapshot().await;
    });
}
