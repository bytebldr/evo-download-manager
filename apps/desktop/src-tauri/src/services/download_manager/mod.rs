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
        None,
        None,
    )
}

pub struct DownloadRequestOptions {
    pub id: Uuid,
    pub url: String,
    pub filename: Option<String>,
    pub save_dir: Option<PathBuf>,
    pub max_connections: Option<u32>,
    pub size_total: Option<u64>,
    pub cookies: Option<String>,
    pub referer: Option<String>,
    pub user_agent: Option<String>,
    pub selected_files: Option<Vec<usize>>,
    pub queue_only: bool,
    pub torrent_power: Option<edm_core::adaptive::types::TorrentPowerConfig>,
}

pub fn execute_download_with_overrides(
    state: &AppState,
    opts: DownloadRequestOptions,
) -> Result<(Uuid, bool), String> {
    execute_download_internal(
        state,
        opts.id,
        opts.url,
        opts.filename,
        opts.save_dir,
        opts.max_connections,
        opts.size_total,
        opts.cookies,
        opts.referer,
        opts.user_agent,
        opts.selected_files,
        opts.queue_only,
        false,
        opts.torrent_power,
        None,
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
    torrent_power_override: Option<edm_core::adaptive::types::TorrentPowerConfig>,
    speed_cap_override: Option<u64>,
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

    let existing_record = state.store.get_download(id).ok().flatten();
    let is_resuming = existing_record.as_ref().is_some_and(|r| {
        r.size_done > 0
            || (r.state != DownloadState::Queued
                && PathBuf::from(&r.save_dir)
                    .join(format!("{}.edmpart", r.filename))
                    .exists())
    });

    let category_policies = config::load_category_policies(state);
    let (final_clean_name, mut save_path, category) = config::resolve_destination(
        settings_val.as_ref(),
        &url,
        filename.as_deref(),
        pack_target.suggested_filename.as_deref(),
        save_dir.as_ref(),
        (pack_target.is_p2p, pack_target.is_stream, is_resuming),
    )?;
    // Apply category policy save_dir when caller did not provide an explicit override.
    let mut category_speed_cap: Option<u64> = None;
    let mut category_max_concurrent: Option<u32> = None;
    if let Some(policy) = edm_core::routing::find_category_policy(category, &category_policies) {
        category_speed_cap = policy.max_speed_bps.filter(|&v| v > 0);
        category_max_concurrent = policy.max_concurrent.map(|c| c.max(1));
        if save_dir.is_none() {
            if let Some(ref pdir) = policy.save_dir {
                let p = PathBuf::from(pdir.trim());
                if !pdir.trim().is_empty() {
                    let _ = std::fs::create_dir_all(&p);
                    config::guard_restricted_system_dir(&p)?;
                    save_path = p;
                }
            }
        }
    }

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
        torrent_power_override,
    )?;
    let mut url = url;
    let mut referer = referer;
    let mut user_agent = user_agent;
    let mut extra_headers: Vec<(String, String)> = Vec::new();

    let effective_size = size_total.or(pack_target.estimated_size);

    // Encrypt cookies upfront for persistence AFTER insert_download, and decrypt stored
    // cookies if none were passed directly (e.g. resume or queued execution).
    let mut cookies = cookies;
    if exec_cfg.proxy_url.is_none() && !exec_cfg.no_proxy {
        if let Some(rule_proxy) = config::resolve_domain_proxy_rule(state, &url) {
            let p = reqwest::Proxy::all(&rule_proxy)
                .map_err(|e| format!("Invalid domain proxy rule '{}': {}", rule_proxy, e))?;
            exec_cfg.proxy = Some(p);
            exec_cfg.proxy_url = Some(rule_proxy);
        }
    }
    config::apply_task_request_override(
        state,
        id,
        config::TaskRequestFields {
            url: &mut url,
            cookies: &mut cookies,
            referer: &mut referer,
            user_agent: &mut user_agent,
            proxy_url: &mut exec_cfg.proxy_url,
            extra_headers: &mut extra_headers,
        },
    );
    if let Some(ref p_url) = exec_cfg.proxy_url {
        if exec_cfg.proxy.is_none() {
            let p = reqwest::Proxy::all(p_url)
                .map_err(|e| format!("Invalid task proxy override '{}': {}", p_url, e))?;
            exec_cfg.proxy = Some(p);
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

    // Check category concurrency limit on fresh direct starts as well.
    let category_full = if !slot_reserved {
        if let Some(cat_max) = category_max_concurrent {
            let active_tasks = crate::lock_unpoisoned(&state.tasks);
            let running_in_cat = state
                .store
                .list_all_downloads()
                .ok()
                .map(|recs| {
                    recs.into_iter()
                        .filter(|r| {
                            r.category.eq_ignore_ascii_case(category)
                                && active_tasks
                                    .get(&r.id.to_string())
                                    .is_some_and(|h| !h.cancelled.load(Ordering::Relaxed))
                        })
                        .count()
                })
                .unwrap_or(0);
            running_in_cat >= cat_max as usize
        } else {
            false
        }
    } else {
        false
    };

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
        if queue_only
            || category_full
            || (!slot_reserved && active_count >= exec_cfg.max_active_downloads)
        {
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
        state
            .store
            .insert_download(&record)
            .map_err(|e| format!("Failed to persist queued download: {}", e))?;
        if let Some(ref enc) = encrypted_cookies {
            if let Err(e) = state.store.save_encrypted_cookies(id, enc) {
                tracing::warn!("Failed to persist encrypted cookies for {}: {}", id, e);
            }
        }
        if let Some(ref sf) = selected_files {
            if let Err(e) = state.store.save_selected_files(id, sf) {
                tracing::warn!("Failed to persist selected files for {}: {}", id, e);
            }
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
            crate::lock_unpoisoned(&state.tasks).remove(&id_str);
            return Err(format!("Insufficient disk space: {}", e));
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
    if let Err(e) = state.store.insert_download(&record) {
        crate::lock_unpoisoned(&state.tasks).remove(&id_str);
        return Err(format!("Failed to persist download record: {}", e));
    }
    if let Some(ref enc) = encrypted_cookies {
        if let Err(e) = state.store.save_encrypted_cookies(id, enc) {
            tracing::warn!("Failed to persist encrypted cookies for {}: {}", id, e);
        }
    }
    if let Some(ref sf) = selected_files {
        if let Err(e) = state.store.save_selected_files(id, sf) {
            tracing::warn!("Failed to persist selected files for {}: {}", id, e);
        }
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
            if let Err(db_err) =
                state
                    .store
                    .update_download_state(id, DownloadState::Failed, Some(&e))
            {
                tracing::error!("Failed to mark task {} Failed: {}", id, db_err);
            }
            crate::lock_unpoisoned(&state.tasks).remove(&id_str);
            try_start_next_queued(state);
            return Err(e);
        }
    };
    let effective_speed_cap = match (speed_cap_override, category_speed_cap) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    let task_limiter = if let Some(cap) = effective_speed_cap.filter(|&v| v > 0) {
        Some(edm_core::TokenBucketLimiter::new(cap))
    } else {
        Some((*state.global_limiter).clone())
    };
    let my_cancelled = cancelled.clone();
    let task = AdaptiveDownloadTask {
        id,
        url: url.clone(),
        filename: final_clean_name.clone(),
        save_dir: save_path.clone(),
        config: exec_cfg.adaptive,
        limiter: task_limiter,
        cancelled,
        cookies,
        referer: referer.clone(),
        user_agent,
        selected_files,
        torrent_power: exec_cfg.torrent_power,
        proxy_url: exec_cfg.proxy_url,
        extra_headers,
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

        // Skip stale completion/WS updates if a newer resume run already replaced this handle.
        let is_superseded = {
            let tasks = crate::lock_unpoisoned(&tasks_map);
            tasks
                .get(&ws_id_cb)
                .is_some_and(|h| !Arc::ptr_eq(&h.cancelled, &my_cancelled))
        };
        if is_superseded {
            tracing::debug!(
                "Skipping stale completion update for superseded run {}",
                ws_id_cb
            );
            return;
        }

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
