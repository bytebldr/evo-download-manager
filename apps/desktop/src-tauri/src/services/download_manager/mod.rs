mod maintenance;
mod queue;

pub use maintenance::{
    reconcile_missing_files, remove_download_task, spawn_missing_file_reconciler,
};
pub use queue::try_start_next_queued;

mod config;
mod telemetry;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use chrono::Utc;
use edm_core::adaptive::AdaptiveDownloadTask;
use edm_ipc::DownloadState;
use edm_store::DownloadRecord;
use uuid::Uuid;

use crate::state::{ActiveTaskHandle, AppState};

pub(super) fn queued_selected_files_map() -> &'static Mutex<HashMap<Uuid, Vec<usize>>> {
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
pub(super) fn execute_download_internal(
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
    if settings_val
        .as_ref()
        .and_then(|s| s.get("security"))
        .and_then(|sec| sec.get("blockInsecureHttp"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
        && url.trim_start().to_ascii_lowercase().starts_with("http://")
    {
        return Err("Blocked insecure HTTP download (disable in Security & Engine settings to allow plain HTTP).".into());
    }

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
        (pack_target.is_p2p, pack_target.is_stream, is_resuming),
    )?;

    let ext = final_clean_name
        .split('.')
        .next_back()
        .unwrap_or("")
        .to_lowercase();
    let mut exec_cfg = config::build_execution_config(
        state,
        settings_val.as_ref(),
        max_connections,
        pack_target.is_p2p || ext == "torrent",
    );
    let mut url = url;
    let mut referer = referer;
    let mut user_agent = user_agent;

    let effective_size = size_total.or(pack_target.estimated_size);

    // Encrypt cookies upfront for persistence AFTER insert_download, and decrypt stored
    // cookies if none were passed directly (e.g. resume or queued execution).
    let mut cookies = cookies;
    if exec_cfg.proxy_url.is_none() && !exec_cfg.no_proxy {
        if let Some(rule_proxy) = config::resolve_domain_proxy_rule(state, &url) {
            if let Ok(p) = reqwest::Proxy::all(&rule_proxy) {
                exec_cfg.proxy = Some(p);
                exec_cfg.proxy_url = Some(rule_proxy);
            }
        }
    }
    config::apply_task_request_override(
        state,
        id,
        &mut url,
        &mut cookies,
        &mut referer,
        &mut user_agent,
        &mut exec_cfg.proxy_url,
    );
    if let Some(ref p_url) = exec_cfg.proxy_url {
        if exec_cfg.proxy.is_none() {
            if let Ok(p) = reqwest::Proxy::all(p_url) {
                exec_cfg.proxy = Some(p);
            }
        }
    }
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

    // Atomically check active slot cap and reserve handle under a single mutex lock
    // so concurrent starts cannot exceed max_active_downloads.
    type ReservedSlot = (
        Arc<AtomicBool>,
        Arc<Mutex<Option<edm_core::AdaptiveTelemetry>>>,
    );
    let reserved_slot: Option<ReservedSlot> = {
        let mut tasks = crate::lock_unpoisoned(&state.tasks);
        let active_count = tasks
            .values()
            .filter(|h| !h.cancelled.load(Ordering::Relaxed))
            .count();
        if queue_only || (!slot_reserved && active_count >= exec_cfg.max_active_downloads) {
            None
        } else if let Some(existing_handle) = tasks.get(&id_str) {
            Some((
                existing_handle.cancelled.clone(),
                existing_handle.telemetry.clone(),
            ))
        } else {
            let cancelled = Arc::new(AtomicBool::new(false));
            let telemetry_store = Arc::new(Mutex::new(None));
            let handle = ActiveTaskHandle {
                cancelled: cancelled.clone(),
                telemetry: telemetry_store.clone(),
            };
            tasks.insert(id_str.clone(), handle);
            Some((cancelled, telemetry_store))
        }
    };

    if reserved_slot.is_none() {
        if let Some(ref sf) = selected_files {
            crate::lock_unpoisoned(queued_selected_files_map()).insert(id, sf.clone());
        }
        let record = DownloadRecord {
            id,
            url: url.clone(),
            final_url: existing_record.as_ref().and_then(|r| r.final_url.clone()),
            filename: final_clean_name.clone(),
            save_dir: save_path.to_string_lossy().to_string(),
            category: existing_record
                .as_ref()
                .map(|r| r.category.clone())
                .unwrap_or_else(|| category.into()),
            state: DownloadState::Queued,
            size_total: effective_size
                .or_else(|| existing_record.as_ref().and_then(|r| r.size_total)),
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
            telemetry::WsRegisterArgs {
                id: id_str.clone(),
                filename: final_clean_name,
                save_dir: save_path,
                size_total: effective_size,
                status: "queued",
                broadcast_snapshot: true,
            },
        );
        telemetry::emit_downloads_changed(&state.app_handle, &id_str, "queued");
        return Ok((id, false));
    }

    let (cancelled, telemetry_store) = match reserved_slot {
        Some(pair) => pair,
        None => return Err("Download slot could not be reserved".into()),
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
        telemetry::WsRegisterArgs {
            id: id_str.clone(),
            filename: final_clean_name.clone(),
            save_dir: save_path.clone(),
            size_total: effective_size,
            status: "downloading",
            broadcast_snapshot: false,
        },
    );

    let client = match exec_cfg.build_http_client() {
        Ok(c) => c,
        Err(e) => {
            let _ = state
                .store
                .update_download_state(id, DownloadState::Failed, Some(&e));
            crate::lock_unpoisoned(&state.tasks).remove(&id_str);
            try_start_next_queued(state);
            return Err(e);
        }
    };
    let my_cancelled = cancelled.clone();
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
        proxy_url: exec_cfg.proxy_url,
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

        // Evict active task handle only if it still belongs to this run (prevents evicting a quick restart).
        {
            let mut tasks = crate::lock_unpoisoned(&tasks_map);
            if tasks
                .get(&ws_id_cb)
                .is_some_and(|h| Arc::ptr_eq(&h.cancelled, &my_cancelled))
            {
                tasks.remove(&ws_id_cb);
            }
        }
        telemetry::emit_downloads_changed(&state_drain.app_handle, &ws_id_cb, "finished");

        // Auto-drain next queued tasks from the persistent database in FIFO order
        try_start_next_queued(&state_drain);
    });

    Ok((id, true))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod settings_wiring_tests;
