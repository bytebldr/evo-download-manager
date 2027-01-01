use chrono::Utc;
use edm_ipc::DownloadState;
use edm_store::DownloadRecord;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tracing::{debug, error, info, warn};
use url::Url;

use super::helpers::has_expiry_query_params;
use super::helpers::{
    apply_limit_rate, await_checkpoint, build_checkpoint_segments, is_unexpected_html_response,
    pick_best_mirror, redact_headers, should_invalidate_resume,
};
use super::{
    ActiveDownloadGuard, AdaptiveDownloadTask, AdaptiveEngine, BudgetState, MirrorLaneState,
    TelemetryCallback, GLOBAL_CONNECTION_BUDGET, TAIL_THRESHOLD_BYTES,
};
use crate::adaptive::client_registry::ProxyKey;
use crate::adaptive::controller::{AdaptiveController, ControllerSample};
use crate::adaptive::pipeline_writer::PipelinedWriterHandle;
use crate::adaptive::range_set::RangeSet;
use crate::adaptive::scheduler::WorkScheduler;
use crate::adaptive::types::{
    AccelerationMode, AdaptiveDecision, AdaptiveTelemetry, ControllerPhase,
};
use crate::adaptive::worker::{epoch_ms_now, origin_key, AdaptiveWorkerEvent};
use crate::planner::Planner;
use crate::probe::Probe;

impl AdaptiveEngine {
    pub async fn download(
        &self,
        task: AdaptiveDownloadTask,
        telemetry_callback: Option<TelemetryCallback>,
    ) -> Result<PathBuf, String> {
        info!("AdaptiveEngine: Probing {}", task.url);

        let proxy_key = task
            .proxy_url
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(ProxyKey::new);
        let client_pair = self
            .client_registry
            .get_or_build(proxy_key.as_ref(), task.config.request_timeout.as_secs())?;
        let probe_client = client_pair.probe_client();

        let mut probe_attempt = 0u32;
        let max_probe_retries = 3u32;
        let (
            resolved_url,
            effective_cookies,
            effective_referer,
            effective_extra_headers,
            initial_proto,
            probe,
        ) = loop {
            if probe_attempt > 0 && task.cancelled.load(Ordering::Relaxed) {
                return Err("Download cancelled by user".into());
            }
            let (
                resolved_url,
                effective_cookies,
                effective_referer,
                effective_extra_headers,
                initial_proto,
            ) = self
                .resolve_safe_redirects_with_client(
                    &probe_client,
                    &task.url,
                    super::RedirectRequestHeaders {
                        cookies: task.cookies.as_deref(),
                        referer: task.referer.as_deref(),
                        user_agent: task.user_agent.as_deref(),
                        extra_headers: &task.extra_headers,
                    },
                    task.config.request_timeout,
                )
                .await?;

            match Probe::probe_url_with_headers(
                &probe_client,
                &resolved_url,
                effective_cookies.as_deref(),
                effective_referer.as_deref(),
                task.user_agent.as_deref(),
            )
            .await
            {
                Ok(p) if p.status_code >= 400 => {
                    let transient =
                        matches!(p.status_code, 408 | 425 | 429 | 500 | 502 | 503 | 504);
                    if transient && probe_attempt < max_probe_retries {
                        let backoff_ms = 500u64 << probe_attempt;
                        probe_attempt += 1;
                        warn!(
                            "Task {}: Probe returned transient HTTP {} (attempt {}/{}), retrying in {}ms",
                            task.id, p.status_code, probe_attempt, max_probe_retries, backoff_ms
                        );
                        tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                        continue;
                    }
                    return Err(format!("Server returned HTTP {} error", p.status_code));
                }
                Ok(p) => {
                    break (
                        resolved_url,
                        effective_cookies,
                        effective_referer,
                        effective_extra_headers,
                        initial_proto,
                        p,
                    );
                }
                Err(e) => {
                    if probe_attempt < max_probe_retries {
                        let backoff_ms = 500u64 << probe_attempt;
                        probe_attempt += 1;
                        warn!(
                            "Task {}: Probe failed ({}) (attempt {}/{}), retrying in {}ms",
                            task.id, e, probe_attempt, max_probe_retries, backoff_ms
                        );
                        tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                        continue;
                    }
                    return Err(format!("Probe failed: {}", e));
                }
            }
        };

        if is_unexpected_html_response(&task.url, &task.filename, probe.content_type.as_deref()) {
            return Err(format!(
                "Server returned an HTML error/challenge page ({}) instead of the expected file",
                probe.content_type.as_deref().unwrap_or("text/html")
            ));
        }

        let total_size = probe.size_total;
        let is_resumable = probe.resumable && total_size.is_some_and(|s| s > 0);

        let redacted = redact_headers(&probe.response_headers);
        info!(
            "Task {}: Probed URL '{}' -> Final URL: '{}' | Proto: {} | Status: {} | Range Support: {} | Total Size: {:?} | Content-Type: {:?} | Headers: {:?}",
            task.id,
            task.url,
            probe.final_url,
            initial_proto.as_str(),
            probe.status_code,
            if probe.resumable { "bytes" } else { "none" },
            total_size,
            probe.content_type,
            redacted
        );

        // 1. Load existing record & segments BEFORE resolving duplicate filenames so resume
        // never renames an existing `.edmpart` target to `file (1).bin`.
        let existing_record = {
            let store = self.store.clone();
            let id = task.id;
            tokio::task::spawn_blocking(move || {
                store
                    .list_all_downloads()
                    .ok()
                    .and_then(|records| records.into_iter().find(|d| d.id == id))
            })
            .await
            .map_err(|e| format!("Store lookup failed: {}", e))?
        };

        let is_task_name_valid = !task.filename.trim().is_empty()
            && task.filename != "download"
            && task.filename != "download.bin";

        let candidate_filename = if let Some(ref existing) = existing_record {
            if existing.size_done == 0
                && (existing.filename == "download" || existing.filename == "download.bin")
            {
                probe
                    .filename
                    .clone()
                    .unwrap_or_else(|| existing.filename.clone())
            } else {
                existing.filename.clone()
            }
        } else if is_task_name_valid {
            task.filename.clone()
        } else if let Some(ref pf) = probe.filename {
            pf.clone()
        } else {
            task.filename.clone()
        };

        let sanitized = crate::sanitizer::Sanitizer::sanitize_filename(&candidate_filename);
        let should_keep_existing_name = existing_record.as_ref().is_some_and(|r| r.size_done > 0);
        let filename = if should_keep_existing_name {
            sanitized
        } else {
            let save_dir_clone = task.save_dir.clone();
            let sanitized_clone = sanitized.clone();
            let resolved_path = tokio::task::spawn_blocking(move || {
                crate::sanitizer::Sanitizer::resolve_duplicate(&save_dir_clone, &sanitized_clone)
            })
            .await
            .map_err(|e| format!("Filename resolution task failed: {}", e))?;
            resolved_path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or(sanitized)
        };

        let part_path = task.save_dir.join(format!("{}.edmpart", filename));
        let partial_or_target_exists = tokio::task::spawn_blocking({
            let part_path = part_path.clone();
            move || part_path.exists()
        })
        .await
        .map_err(|e| format!("Path existence check failed: {}", e))?;

        let mut existing_segments = if is_resumable {
            let store = self.store.clone();
            let id = task.id;
            tokio::task::spawn_blocking(move || store.get_segments(id).unwrap_or_default())
                .await
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        if let Some(ref existing) = existing_record {
            if !existing_segments.is_empty() {
                if should_invalidate_resume(
                    existing,
                    probe.etag.as_deref(),
                    probe.last_modified.as_deref(),
                    total_size,
                    partial_or_target_exists,
                ) {
                    warn!("Server file changed or partial file missing; restarting from byte 0");
                    let store = self.store.clone();
                    let id = task.id;
                    let etag = probe.etag.clone();
                    let lm = probe.last_modified.clone();
                    let part_to_remove = part_path.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        let _ = store.delete_segments(id);
                        if part_to_remove.exists() {
                            let _ = std::fs::remove_file(&part_to_remove);
                        }
                        let _ = store.update_download_validators(
                            id,
                            etag.as_deref(),
                            lm.as_deref(),
                            total_size,
                        );
                        let _ = store.update_download_progress(id, 0);
                    })
                    .await;
                    existing_segments.clear();
                } else if (existing.etag.is_none() && probe.etag.is_some())
                    || (existing.last_modified.is_none() && probe.last_modified.is_some())
                    || (existing.size_total.is_none() && total_size.is_some())
                {
                    let store = self.store.clone();
                    let id = task.id;
                    let etag = existing.etag.clone().or_else(|| probe.etag.clone());
                    let lm = existing
                        .last_modified
                        .clone()
                        .or_else(|| probe.last_modified.clone());
                    let tot = existing.size_total.or(total_size);
                    let _ = tokio::task::spawn_blocking(move || {
                        let _ = store.update_download_validators(
                            id,
                            etag.as_deref(),
                            lm.as_deref(),
                            tot,
                        );
                    })
                    .await;
                }
            }
        }

        // 2. Persist download in SQLite store (non-blocking)
        if existing_record.is_none() {
            let record = DownloadRecord {
                id: task.id,
                url: task.url.clone(),
                final_url: Some(probe.final_url.clone()),
                filename: filename.clone(),
                save_dir: task.save_dir.to_string_lossy().to_string(),
                category: "General".into(),
                state: DownloadState::Downloading,
                size_total: total_size,
                size_done: 0,
                resumable: is_resumable,
                etag: probe.etag.clone(),
                last_modified: probe.last_modified.clone(),
                content_type: probe.content_type.clone(),
                referer: effective_referer.clone(),
                user_agent: task.user_agent.clone(),
                connections: if is_resumable {
                    task.config.initial_connections
                } else {
                    1
                },
                created_at: Utc::now(),
                error_msg: None,
            };
            let store = self.store.clone();
            let _ = tokio::task::spawn_blocking(move || store.insert_download(&record)).await;
        } else {
            let store = self.store.clone();
            let id = task.id;
            let _ = tokio::task::spawn_blocking(move || {
                store.update_download_state(id, DownloadState::Downloading, None)
            })
            .await;
        }

        // 3. Check early cancellation before creating/preallocating .edmpart
        if task.cancelled.load(Ordering::Relaxed) {
            let store = self.store.clone();
            let id = task.id;
            let _ = tokio::task::spawn_blocking(move || {
                let _ = store.update_download_state(id, DownloadState::Paused, None);
                let _ = store.checkpoint();
            })
            .await;
            return Err("Download cancelled by user".into());
        }

        // 4. Initialize AdaptiveController & register with GlobalBudgetAllocator
        self.active_downloads.fetch_add(1, Ordering::AcqRel);
        let _active_dl_guard = ActiveDownloadGuard {
            id: task.id,
            active_downloads: self.active_downloads.clone(),
            allocator: self.budget_allocator.clone(),
        };
        let effective_config = task.config.clone();
        let mut controller = AdaptiveController::new(effective_config, is_resumable);
        // Start on negotiated protocol (including HTTP/2 pool) instead of unconditionally forcing HTTP/1.1.
        controller.set_protocol(initial_proto);
        if let Ok(mut alloc) = self.budget_allocator.lock() {
            alloc.update_download(task.id, BudgetState::Ramping, 0.0);
        }

        // 5. Handle zero-byte files cleanly without spawning workers or hanging
        if total_size == Some(0) {
            let save_dir = task.save_dir.clone();
            let fname = filename.clone();
            let url_copy = task.url.clone();
            let final_path = tokio::task::spawn_blocking(move || {
                let writer = PipelinedWriterHandle::new(&save_dir, &fname, Some(0), 16)
                    .map_err(|e| format!("Writer init failed for empty file: {}", e))?;
                writer
                    .finish(Some(&url_copy))
                    .map_err(|e| format!("Failed to finalize empty file: {}", e))
            })
            .await
            .map_err(|e| format!("Empty file task failed: {}", e))??;

            let store = self.store.clone();
            let id = task.id;
            let _ = tokio::task::spawn_blocking(move || {
                let _ = store.update_download_progress(id, 0);
                let _ = store.update_download_state(id, DownloadState::Completed, None);
            })
            .await;

            if let Some(ref cb) = telemetry_callback {
                cb(AdaptiveTelemetry {
                    download_id: task.id.to_string(),
                    total_bytes: Some(0),
                    downloaded_bytes: 0,
                    progress_pct: 100.0,
                    phase: Some("Completed".to_string()),
                    active_connections: 1,
                    target_connections: 1,
                    live_workers: 0,
                    max_allowed_connections: task.config.max_connections,
                    mode: controller.mode(),
                    eta_seconds: Some(0),
                    decision_reason: "Empty file (0 bytes) completed".into(),
                    negotiated_protocol: controller.protocol().as_str().to_string(),
                    updated_at: Utc::now(),
                    ..Default::default()
                });
            }

            info!("Completed 0-byte download: {:?}", final_path);
            return Ok(final_path);
        }

        // 6. Preflight checks + pipelined disk writer off tokio worker threads
        let mut writer_handle = {
            let save_dir = task.save_dir.clone();
            let fname = filename.clone();
            tokio::task::spawn_blocking(move || {
                let _preflight =
                    crate::reliability::run_preflight_checks(&save_dir, &fname, total_size)?;
                let writer_budget = total_size
                    .map(|s| s.clamp(512 * 1024, 16 * 1024 * 1024) as usize)
                    .unwrap_or(16 * 1024 * 1024);
                PipelinedWriterHandle::with_byte_budget(
                    &save_dir,
                    &fname,
                    total_size,
                    1024,
                    writer_budget,
                )
                .map_err(|e| format!("Writer init failed: {}", e))
            })
            .await
            .map_err(|e| format!("Writer init task panicked: {}", e))??
        };
        let mut writer_tx = writer_handle.writer();

        let host_key = Url::parse(&probe.final_url)
            .ok()
            .map(|u| {
                format!(
                    "{}:{}",
                    u.host_str().unwrap_or("unknown").to_ascii_lowercase(),
                    u.port_or_known_default().unwrap_or(80)
                )
            })
            .unwrap_or_else(|| "unknown".to_string());
        let (host_gate, host_circuit) = self
            .host_registry
            .get_or_create(&host_key, task.config.max_connections_per_host);
        if let Some((cap, rem_ttl)) = host_circuit.server_cap_with_ttl_secs() {
            if rem_ttl > 0 {
                controller.seed_server_cap(cap, Duration::from_secs(rem_ttl), Instant::now());
            }
        }
        let paused_until_ms = Arc::new(AtomicU64::new(
            host_circuit.paused_until_ms.load(Ordering::Acquire),
        ));
        // Reuse negotiated HTTP/2 pool (4 parallel connections) when supported, honoring per-host preference;
        // falls back cleanly to HTTP/1.1 for HTTP/1.1 servers or when a host marks Http1 preferred.
        let active_proto = host_circuit.preferred_protocol().unwrap_or(initial_proto);
        controller.set_protocol(active_proto);
        let worker_client = client_pair.client_for_worker(0, active_proto);

        // Validate supplied mirrors before using them as simultaneous lanes
        let primary_origin = Url::parse(&probe.final_url).ok().map(|u| origin_key(&u));
        let mut mirrors: Vec<MirrorLaneState> = vec![MirrorLaneState {
            id: 0,
            url: probe.final_url.clone(),
            is_third_party: false,
            etag: probe.etag.clone(),
            rate_ewma_bps: 0.0,
            mirror_cap: None,
            mirror_cap_expires: None,
            quarantined_until: None,
        }];
        if is_resumable && !task.mirror_urls.is_empty() {
            for m_url in &task.mirror_urls {
                if m_url == &probe.final_url || m_url == &task.url {
                    continue;
                }
                let is_third_party = Url::parse(m_url)
                    .ok()
                    .map(|u| Some(origin_key(&u)) != primary_origin)
                    .unwrap_or(true);
                let (m_cookies, m_referer) = if is_third_party {
                    (None, None)
                } else {
                    (effective_cookies.as_deref(), effective_referer.as_deref())
                };
                match Probe::probe_url_with_headers(
                    &probe_client,
                    m_url,
                    m_cookies,
                    m_referer,
                    task.user_agent.as_deref(),
                )
                .await
                {
                    Ok(mp) if mp.status_code < 400 && mp.resumable => {
                        let size_ok = match (total_size, mp.size_total) {
                            (Some(p_sz), Some(m_sz)) => p_sz == m_sz,
                            _ => false,
                        };
                        let digest_ok = match (&probe.repr_digest, &mp.repr_digest) {
                            (Some(a), Some(b)) => a == b,
                            (Some(_), None) | (None, Some(_)) => false,
                            (None, None) => true,
                        };
                        if size_ok && digest_ok {
                            let id = mirrors.len();
                            info!(
                                "Validated mirror {} for task {}: {}",
                                id, task.id, mp.final_url
                            );
                            mirrors.push(MirrorLaneState {
                                id,
                                url: mp.final_url,
                                is_third_party,
                                etag: mp.etag,
                                rate_ewma_bps: 0.0,
                                mirror_cap: None,
                                mirror_cap_expires: None,
                                quarantined_until: None,
                            });
                        } else {
                            warn!(
                                "Rejected mirror {} for task {}: size_ok={}, digest_ok={}",
                                m_url, task.id, size_ok, digest_ok
                            );
                        }
                    }
                    Ok(mp) => {
                        warn!(
                            "Rejected mirror {} for task {}: status={}, resumable={}",
                            m_url, task.id, mp.status_code, mp.resumable
                        );
                    }
                    Err(e) => {
                        warn!(
                            "Rejected mirror {} for task {}: probe failed: {}",
                            m_url, task.id, e
                        );
                    }
                }
            }
        }

        let mut scheduler = WorkScheduler::new(
            task.config.tuning.min_chunk_bytes.max(64 * 1024),
            task.config.stall_timeout,
            task.config.max_worker_retries,
        );
        scheduler.set_download_context(
            probe.last_modified.clone(),
            total_size,
            paused_until_ms.clone(),
            None,
            task.config.request_timeout,
        );
        scheduler.set_host_gate(Some(host_gate.clone()));
        scheduler.set_tail_hedging(
            task.config.enable_hedged_requests,
            task.config.max_hedged_workers,
        );
        scheduler.set_target_connections(controller.current_connections());
        scheduler.set_extra_headers(&resolved_url, effective_extra_headers);

        let (event_tx, mut event_rx) = mpsc::channel::<AdaptiveWorkerEvent>(512);

        let mut range_set = RangeSet::new();
        let mut total_downloaded: u64 = 0;

        if let Some(size) = total_size {
            let initial_conns = controller.current_connections().max(1);

            if !existing_segments.is_empty() {
                info!(
                    "Resuming download for task {} with {} saved segments",
                    task.id,
                    existing_segments.len()
                );
                let max_resumed = controller.effective_max_connections().max(1);
                let mut spawned_resumed = 0u32;
                for s in existing_segments {
                    if s.pos > s.start {
                        range_set.add(s.start, s.pos.saturating_sub(1));
                    }
                    if s.pos <= s.end {
                        if spawned_resumed < max_resumed {
                            scheduler.spawn_worker_at(
                                probe.final_url.clone(),
                                s.start,
                                s.end,
                                s.pos,
                                probe.etag.clone(),
                                effective_cookies.clone(),
                                effective_referer.clone(),
                                task.user_agent.clone(),
                                worker_client.clone(),
                                writer_tx.clone(),
                                task.limiter.clone(),
                                event_tx.clone(),
                            );
                            spawned_resumed += 1;
                        } else {
                            // Keep extra fragmented paused ranges queued instead of spawning excess sockets.
                            scheduler.return_range(s.pos, s.end);
                        }
                    }
                }
                if spawned_resumed > 0 {
                    controller.sync_resumed_connections(spawned_resumed);
                    scheduler.set_target_connections(controller.current_connections());
                }
                total_downloaded = range_set.total_covered_bytes();
            } else if task.config.auto_scale && is_resumable {
                // Seed entire file into PendingRangeQueue and start linearly at N = 1
                scheduler.return_range(0, size.saturating_sub(1));
                if let Some((cs, ce)) =
                    scheduler.pop_proportional_chunk(1, task.config.tuning.min_chunk_bytes)
                {
                    scheduler.spawn_worker_on_mirror(
                        mirrors[0].url.clone(),
                        0,
                        cs,
                        ce,
                        probe.etag.clone(),
                        effective_cookies.clone(),
                        effective_referer.clone(),
                        task.user_agent.clone(),
                        worker_client.clone(),
                        writer_tx.clone(),
                        task.limiter.clone(),
                        event_tx.clone(),
                    );
                }
            } else {
                let plans = Planner::plan(size, initial_conns, task.config.tuning.min_chunk_bytes);
                for plan in plans {
                    scheduler.spawn_worker_on_mirror(
                        mirrors[0].url.clone(),
                        0,
                        plan.start,
                        plan.end,
                        probe.etag.clone(),
                        effective_cookies.clone(),
                        effective_referer.clone(),
                        task.user_agent.clone(),
                        worker_client.clone(),
                        writer_tx.clone(),
                        task.limiter.clone(),
                        event_tx.clone(),
                    );
                }
            }
        } else {
            scheduler.spawn_worker(
                probe.final_url.clone(),
                0,
                u64::MAX - 1,
                probe.etag.clone(),
                effective_cookies.clone(),
                effective_referer.clone(),
                task.user_agent.clone(),
                worker_client.clone(),
                writer_tx.clone(),
                task.limiter.clone(),
                event_tx.clone(),
            );
        }

        let mut last_sample_time = Instant::now();
        let mut sample_bytes: u64 = 0;
        let mut last_checkpoint = Instant::now();
        let mut checkpoint_handle: Option<tokio::task::JoinHandle<()>> = None;
        let mut sample_ticker = tokio::time::interval(task.config.sample_interval);
        sample_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut cancel_ticker = tokio::time::interval(Duration::from_millis(50));
        cancel_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        let mut etag_restarts = 0u32;
        let mut retry_gap_attempts = 0u32;
        let mut server_ignored_range = false;
        let mut http_429_count = 0u32;
        let mut http_503_count = 0u32;
        let mut reset_count = 0u32;
        let start_time = Instant::now();
        let mut smoothed_speed_bytes: f64 = 0.0;
        let mut smoothed_eta_sec: Option<u64> = None;
        let mut last_progress_time = Instant::now();
        let mut active_etag = probe.etag.clone();
        let mut active_last_modified = probe.last_modified.clone();

        let mut latest_ttfb: Option<Duration> = None;
        let mut last_probe_worker_idx: Option<u32> = None;
        let mut last_outlier_replace = Instant::now();
        let mut slow_lane_strikes: HashMap<u32, u32> = HashMap::new();
        let mut slow_segment_cooldowns: HashMap<u64, Instant> = HashMap::new();
        let mut last_even_update = Instant::now();
        let mut prev_even_active_count = 0u32;

        loop {
            if task.cancelled.load(Ordering::Relaxed) {
                info!("Download task {} received cancellation signal", task.id);
                scheduler.cancel_all();
                writer_tx.close_budget();
                scheduler.join_all().await;

                while let Ok(ev) = event_rx.try_recv() {
                    if let AdaptiveWorkerEvent::Progress {
                        range_start,
                        range_end,
                        ..
                    } = ev
                    {
                        range_set.add(range_start, range_end);
                        total_downloaded = range_set.total_covered_bytes();
                    }
                }

                // Flush already-queued chunks (that w.pos already reflects) before aborting rename;
                // only persist segment positions when disk flush succeeds.
                let flush_ok = writer_tx.flush().await.is_ok();
                let _ = tokio::task::spawn_blocking(move || writer_handle.abort()).await;
                await_checkpoint(&mut checkpoint_handle).await;

                let seg_records =
                    build_checkpoint_segments(task.id, &range_set, &scheduler, total_size, true);

                let store = self.store.clone();
                let id = task.id;
                let _ = tokio::task::spawn_blocking(move || {
                    if flush_ok {
                        let _ = store.save_segment_positions(&seg_records);
                        let _ = store.update_download_progress(id, total_downloaded);
                    }
                    // Do not overwrite an explicit Cancelled state set by cancel_download().
                    let is_cancelled = store
                        .list_all_downloads()
                        .ok()
                        .and_then(|all| all.into_iter().find(|d| d.id == id))
                        .is_some_and(|d| d.state == DownloadState::Cancelled);
                    if !is_cancelled {
                        let _ = store.update_download_state(id, DownloadState::Paused, None);
                    }
                    let _ = store.checkpoint();
                })
                .await;
                return Err("Download cancelled by user".into());
            }

            tokio::select! {
                _ = cancel_ticker.tick() => {}

                maybe_event = event_rx.recv() => {
                    match maybe_event {
                        Some(AdaptiveWorkerEvent::Progress { bytes_read, range_start, range_end, .. }) => {
                            range_set.add(range_start, range_end);
                            total_downloaded = range_set.total_covered_bytes();
                            sample_bytes = sample_bytes.saturating_add(bytes_read);

                            // Non-blocking 2s SQLite checkpoint via tracked JoinHandle:
                            // flush buffered file data before saving segment positions atomically.
                            if last_checkpoint.elapsed() >= Duration::from_secs(2)
                                && checkpoint_handle.as_ref().is_none_or(|h| h.is_finished())
                            {
                                await_checkpoint(&mut checkpoint_handle).await;
                                // Never record byte ranges as committed if the disk flush failed.
                                if writer_tx.flush().await.is_ok() {
                                    let seg_records = build_checkpoint_segments(
                                        task.id,
                                        &range_set,
                                        &scheduler,
                                        total_size,
                                        false,
                                    );
                                    let store = self.store.clone();
                                    let id = task.id;
                                    let done = total_downloaded;
                                    checkpoint_handle = Some(tokio::task::spawn_blocking(move || {
                                        let _ = store.save_segment_positions(&seg_records);
                                        let _ = store.update_download_progress(id, done);
                                    }));
                                }
                                last_checkpoint = Instant::now();
                            }
                        }
                        Some(AdaptiveWorkerEvent::ProtocolDetected { protocol, .. }) => {
                            if controller.protocol() != protocol {
                                controller.set_protocol(protocol);
                                scheduler.set_target_connections(controller.current_connections());
                            }
                        }
                        Some(AdaptiveWorkerEvent::TtfbMeasured { ttfb, .. }) => {
                            latest_ttfb = Some(match latest_ttfb {
                                Some(prev) => prev.min(ttfb),
                                None => ttfb,
                            });
                        }
                        Some(AdaptiveWorkerEvent::FirstByte { .. }) => {}
                        Some(AdaptiveWorkerEvent::TransientError { .. }) => {
                            reset_count = reset_count.saturating_add(1);
                            controller.record_transient_error();
                        }
                        Some(AdaptiveWorkerEvent::ServerIgnoredRange { idx }) => {
                            let m_id = scheduler.worker_mirror(idx);
                            if m_id > 0 && m_id < mirrors.len() {
                                warn!(
                                    "Task {}: Mirror {} (worker {}) ignored Range header; quarantining mirror.",
                                    task.id, m_id, idx
                                );
                                mirrors[m_id].quarantined_until =
                                    Some(Instant::now() + Duration::from_secs(300));
                                scheduler.close_worker_and_requeue(idx);
                                continue;
                            }
                            if server_ignored_range && idx != 0 {
                                // Ignore duplicate notifications from secondary workers already being cancelled
                                continue;
                            }
                            server_ignored_range = true;
                            scheduler.clear_pending_ranges();
                            warn!(
                                "Task {}: Worker {} reported server ignored Range header. Switching to single-stream fallback.",
                                task.id, idx
                            );
                            controller.force_single_stream();
                            scheduler.set_target_connections(1);
                            scheduler.cancel_all_except(0);

                            if idx == 0 {
                                // Worker 0 reset to byte 0 on 200 OK: reset RangeSet cleanly to avoid double-counting
                                range_set = RangeSet::new();
                                total_downloaded = 0;
                                sample_bytes = 0;
                            }

                            let mut w0_active = false;
                            for w in &scheduler.workers {
                                if w.idx == 0 {
                                    if let Some(tot) = total_size {
                                        w.end.store(tot.saturating_sub(1), Ordering::SeqCst);
                                    } else {
                                        w.end.store(u64::MAX - 1, Ordering::SeqCst);
                                    }
                                    let s = w.get_status();
                                    if s == crate::adaptive::types::WorkerStatus::Connecting
                                        || s == crate::adaptive::types::WorkerStatus::Downloading
                                    {
                                        w0_active = true;
                                    }
                                }
                            }

                            if !w0_active {
                                let full_end = total_size.map(|s| s.saturating_sub(1)).unwrap_or(u64::MAX - 1);
                                scheduler.spawn_worker(
                                    probe.final_url.clone(),
                                    0,
                                    full_end,
                                    active_etag.clone(),
                                    effective_cookies.clone(),
                                    effective_referer.clone(),
                                    task.user_agent.clone(),
                                    worker_client.clone(),
                                    writer_tx.clone(),
                                    task.limiter.clone(),
                                    event_tx.clone(),
                                );
                            }
                        }
                        Some(AdaptiveWorkerEvent::ETagChanged { idx, old_etag, new_etag }) => {
                            warn!(
                                "Task {}: Worker {} detected validator change ('{}' -> '{}'). Restarting clean download.",
                                task.id, idx, old_etag, new_etag
                            );
                            scheduler.cancel_all();
                            scheduler.join_all().await;

                            if etag_restarts < 2 {
                                etag_restarts += 1;
                                while event_rx.try_recv().is_ok() {}

                                let _ = tokio::task::spawn_blocking(move || writer_handle.abort()).await;
                                let part_to_remove = part_path.clone();
                                let save_dir = task.save_dir.clone();
                                let fname = filename.clone();
                                writer_handle = tokio::task::spawn_blocking(move || {
                                    if part_to_remove.exists() {
                                        let _ = std::fs::remove_file(&part_to_remove);
                                    }
                                    PipelinedWriterHandle::new(&save_dir, &fname, total_size, 256)
                                })
                                .await
                                .map_err(|e| format!("Writer reinit failed: {}", e))?
                                .map_err(|e| format!("Writer reinit failed: {}", e))?;
                                writer_tx = writer_handle.writer();

                                active_etag = Some(new_etag.clone());
                                await_checkpoint(&mut checkpoint_handle).await;
                                let store = self.store.clone();
                                let id = task.id;
                                let etag_save = active_etag.clone();
                                let lm_save = active_last_modified.clone();
                                let _ = tokio::task::spawn_blocking(move || {
                                    let _ = store.delete_segments(id);
                                    let _ = store.update_download_validators(
                                        id,
                                        etag_save.as_deref(),
                                        lm_save.as_deref(),
                                        total_size,
                                    );
                                    let _ = store.update_download_progress(id, 0);
                                })
                                .await;

                                range_set = RangeSet::new();
                                total_downloaded = 0;
                                sample_bytes = 0;
                                last_sample_time = Instant::now();

                                if let Some(size) = total_size {
                                    let initial_conns = controller.current_connections().max(1);
                                    let plans = Planner::plan(size, initial_conns, task.config.tuning.min_chunk_bytes);
                                    for plan in plans {
                                        scheduler.spawn_worker(
                                            probe.final_url.clone(),
                                            plan.start,
                                            plan.end,
                                            active_etag.clone(),
                                            effective_cookies.clone(),
                                            effective_referer.clone(),
                                            task.user_agent.clone(),
                                            worker_client.clone(),
                                            writer_tx.clone(),
                                            task.limiter.clone(),
                                            event_tx.clone(),
                                        );
                                    }
                                } else {
                                    scheduler.spawn_worker(
                                        probe.final_url.clone(),
                                        0,
                                        u64::MAX - 1,
                                        active_etag.clone(),
                                        effective_cookies.clone(),
                                        effective_referer.clone(),
                                        task.user_agent.clone(),
                                        worker_client.clone(),
                                        writer_tx.clone(),
                                        task.limiter.clone(),
                                        event_tx.clone(),
                                    );
                                }
                            } else {
                                error!("Task {}: Server ETag changed repeatedly. Aborting.", task.id);
                                let _ = tokio::task::spawn_blocking(move || writer_handle.abort()).await;
                                await_checkpoint(&mut checkpoint_handle).await;
                                let store = self.store.clone();
                                let id = task.id;
                                let _ = tokio::task::spawn_blocking(move || {
                                    let _ = store.update_download_state(id, DownloadState::Failed, Some("ETag changed repeatedly"));
                                })
                                .await;
                                return Err("Server ETag changed repeatedly mid-download".into());
                            }
                        }
                        Some(AdaptiveWorkerEvent::LastModifiedChanged { idx, old_last_modified, new_last_modified }) => {
                            warn!(
                                "Task {}: Worker {} detected Last-Modified change ('{}' -> '{}'). Restarting clean download.",
                                task.id, idx, old_last_modified, new_last_modified
                            );
                            scheduler.cancel_all();
                            scheduler.join_all().await;

                            if etag_restarts < 2 {
                                etag_restarts += 1;
                                while event_rx.try_recv().is_ok() {}

                                let _ = tokio::task::spawn_blocking(move || writer_handle.abort()).await;
                                let part_to_remove = part_path.clone();
                                let save_dir = task.save_dir.clone();
                                let fname = filename.clone();
                                writer_handle = tokio::task::spawn_blocking(move || {
                                    if part_to_remove.exists() {
                                        let _ = std::fs::remove_file(&part_to_remove);
                                    }
                                    PipelinedWriterHandle::new(&save_dir, &fname, total_size, 256)
                                })
                                .await
                                .map_err(|e| format!("Writer reinit failed: {}", e))?
                                .map_err(|e| format!("Writer reinit failed: {}", e))?;
                                writer_tx = writer_handle.writer();

                                active_last_modified = Some(new_last_modified.clone());
                                await_checkpoint(&mut checkpoint_handle).await;
                                scheduler.set_download_context(
                                    active_last_modified.clone(),
                                    total_size,
                                    paused_until_ms.clone(),
                                    None,
                                    task.config.request_timeout,
                                );

                                let store = self.store.clone();
                                let id = task.id;
                                let etag_save = active_etag.clone();
                                let lm_save = active_last_modified.clone();
                                let _ = tokio::task::spawn_blocking(move || {
                                    let _ = store.delete_segments(id);
                                    let _ = store.update_download_validators(
                                        id,
                                        etag_save.as_deref(),
                                        lm_save.as_deref(),
                                        total_size,
                                    );
                                    let _ = store.update_download_progress(id, 0);
                                })
                                .await;

                                range_set = RangeSet::new();
                                total_downloaded = 0;
                                sample_bytes = 0;
                                last_sample_time = Instant::now();

                                if let Some(size) = total_size {
                                    let initial_conns = controller.current_connections().max(1);
                                    let plans = Planner::plan(size, initial_conns, task.config.tuning.min_chunk_bytes);
                                    for plan in plans {
                                        scheduler.spawn_worker(
                                            probe.final_url.clone(),
                                            plan.start,
                                            plan.end,
                                            active_etag.clone(),
                                            effective_cookies.clone(),
                                            effective_referer.clone(),
                                            task.user_agent.clone(),
                                            worker_client.clone(),
                                            writer_tx.clone(),
                                            task.limiter.clone(),
                                            event_tx.clone(),
                                        );
                                    }
                                } else {
                                    scheduler.spawn_worker(
                                        probe.final_url.clone(),
                                        0,
                                        u64::MAX - 1,
                                        active_etag.clone(),
                                        effective_cookies.clone(),
                                        effective_referer.clone(),
                                        task.user_agent.clone(),
                                        worker_client.clone(),
                                        writer_tx.clone(),
                                        task.limiter.clone(),
                                        event_tx.clone(),
                                    );
                                }
                            } else {
                                error!("Task {}: Server Last-Modified changed repeatedly. Aborting.", task.id);
                                let _ = tokio::task::spawn_blocking(move || writer_handle.abort()).await;
                                await_checkpoint(&mut checkpoint_handle).await;
                                let store = self.store.clone();
                                let id = task.id;
                                let _ = tokio::task::spawn_blocking(move || {
                                    let _ = store.update_download_state(id, DownloadState::Failed, Some("Last-Modified changed repeatedly"));
                                })
                                .await;
                                return Err("Server Last-Modified changed repeatedly mid-download".into());
                            }
                        }
                        Some(AdaptiveWorkerEvent::RateLimited { idx, status_code, retry_after }) => {
                            if status_code == 429 {
                                http_429_count = http_429_count.saturating_add(1);
                            } else if status_code == 503 {
                                http_503_count = http_503_count.saturating_add(1);
                            }
                            let m_id = scheduler.worker_mirror(idx);
                            warn!("Worker {} (mirror {}) reported HTTP {} rate limiting", idx, m_id, status_code);
                            let host_backoff = retry_after
                                .unwrap_or_else(|| Duration::from_secs(15))
                                .clamp(Duration::from_secs(5), Duration::from_secs(120));
                            if m_id == 0 {
                                host_circuit.record_rate_limit(host_backoff);
                                let cap_val = controller.current_connections().saturating_sub(1).max(1);
                                host_circuit.set_server_cap(
                                    cap_val,
                                    Duration::from_secs(task.config.tuning.server_cap_ttl_secs),
                                );
                            }
                            if m_id < mirrors.len() {
                                let m_lanes = scheduler.active_lanes_for_mirror(m_id);
                                let cap_val = m_lanes.saturating_sub(1).max(1);
                                mirrors[m_id].mirror_cap = Some(cap_val);
                                mirrors[m_id].mirror_cap_expires = Some(
                                    Instant::now()
                                        + Duration::from_secs(task.config.tuning.server_cap_ttl_secs),
                                );
                                if m_id > 0 {
                                    mirrors[m_id].quarantined_until = Some(Instant::now() + host_backoff);
                                    scheduler.close_worker_and_requeue(idx);
                                }
                            }
                            let has_other_mirror = mirrors.iter().enumerate().any(|(i, m)| {
                                i != m_id
                                    && m.quarantined_until
                                        .is_none_or(|q| Instant::now() >= q)
                            });
                            if m_id == 0 || !has_other_mirror {
                                let decision = controller.evaluate_sample(
                                    sample_bytes,
                                    last_sample_time.elapsed(),
                                    0,
                                    true,
                                    retry_after,
                                );
                                if let AdaptiveDecision::LimitRate { retry_after, .. } = decision {
                                    apply_limit_rate(
                                        &paused_until_ms,
                                        &mut scheduler,
                                        controller.current_connections(),
                                        retry_after,
                                    );
                                    sample_bytes = 0;
                                    last_sample_time = Instant::now();
                                }
                            }
                        }
                        Some(AdaptiveWorkerEvent::Stalled { idx }) => {
                            warn!("Worker {} reported stall", idx);
                        }
                        Some(AdaptiveWorkerEvent::Done { idx }) => {
                            info!("Worker {} completed assigned byte range", idx);
                            let _hedged_won = scheduler.on_worker_finished(idx);

                            // Check completion BEFORE stealing/pruning
                            if let Some(tot) = total_size {
                                if range_set.is_complete(tot) {
                                    info!("All bytes verified and received for download {}", task.id);
                                    break;
                                }
                            }

                            if is_resumable && controller.mode() != AccelerationMode::FallbackSingleStream {
                                let rem_total = total_size
                                    .map(|tot| tot.saturating_sub(range_set.total_covered_bytes()))
                                    .unwrap_or(u64::MAX);

                                let target = controller.current_connections();
                                let mut refilled = 0u32;
                                while scheduler.has_pending_ranges()
                                    && scheduler.active_count() < target
                                    && refilled < 4
                                {
                                    let remaining_slots = target
                                        .saturating_sub(scheduler.active_count())
                                        .max(1);
                                    let Some((cs, ce)) = scheduler.pop_proportional_chunk(
                                        remaining_slots,
                                        task.config.tuning.min_chunk_bytes,
                                    ) else {
                                        break;
                                    };
                                    let m_idx = pick_best_mirror(
                                        &mut mirrors,
                                        &scheduler,
                                        task.config.max_connections,
                                    );
                                    let m = &mirrors[m_idx];
                                    let (mc, mr) = if m.is_third_party {
                                        (None, None)
                                    } else {
                                        (effective_cookies.clone(), effective_referer.clone())
                                    };
                                    scheduler.spawn_worker_on_mirror(
                                        m.url.clone(),
                                        m.id,
                                        cs,
                                        ce,
                                        m.etag.clone(),
                                        mc,
                                        mr,
                                        task.user_agent.clone(),
                                        worker_client.clone(),
                                        writer_tx.clone(),
                                        task.limiter.clone(),
                                        event_tx.clone(),
                                    );
                                    refilled += 1;
                                }
                                if rem_total <= TAIL_THRESHOLD_BYTES {
                                    if scheduler.active_count() < target
                                        && scheduler
                                            .try_tail_snipe(
                                                worker_client.clone(),
                                                writer_tx.clone(),
                                                task.limiter.clone(),
                                                event_tx.clone(),
                                                TAIL_THRESHOLD_BYTES,
                                            )
                                            .is_none()
                                    {
                                        scheduler.try_hedge_tail(
                                            worker_client.clone(),
                                            writer_tx.clone(),
                                            task.limiter.clone(),
                                            event_tx.clone(),
                                            TAIL_THRESHOLD_BYTES,
                                        );
                                    }
                                } else {
                                    while scheduler.active_count() < target && refilled < 4 {
                                        if scheduler
                                            .try_steal_work(
                                                worker_client.clone(),
                                                writer_tx.clone(),
                                                task.limiter.clone(),
                                                event_tx.clone(),
                                            )
                                            .is_none()
                                        {
                                            break;
                                        }
                                        refilled += 1;
                                    }
                                }
                            }

                            scheduler.prune_finished_workers();
                            let active = scheduler.active_count();
                            if let Some(tot) = total_size {
                                if range_set.is_complete(tot) {
                                    info!("All bytes verified and received for download {}", task.id);
                                    break;
                                } else if active == 0 {
                                    let missing = range_set.missing_ranges(tot);
                                    warn!("Task {}: All workers stopped but {} byte ranges are missing: {:?}", task.id, missing.len(), missing);
                                    if retry_gap_attempts < 3 {
                                        retry_gap_attempts += 1;
                                        info!("Task {}: Recovering {} missing byte ranges (attempt {}/3)...", task.id, missing.len(), retry_gap_attempts);
                                        for (gap_start, gap_end) in missing {
                                            scheduler.spawn_worker(
                                                probe.final_url.clone(),
                                                gap_start,
                                                gap_end,
                                                active_etag.clone(),
                                                effective_cookies.clone(),
                                                effective_referer.clone(),
                                                task.user_agent.clone(),
                                                worker_client.clone(),
                                                writer_tx.clone(),
                                                task.limiter.clone(),
                                                event_tx.clone(),
                                            );
                                        }
                                    } else {
                                        error!("Task {}: Failed to fill missing byte ranges after retries", task.id);
                                        scheduler.cancel_all();
                                        scheduler.join_all().await;
                                        let _ = writer_tx.flush().await;
                                        let _ = tokio::task::spawn_blocking(move || writer_handle.abort()).await;
                                        await_checkpoint(&mut checkpoint_handle).await;
                                        let missing_count = missing.len();
                                        let store = self.store.clone();
                                        let id = task.id;
                                        let _ = tokio::task::spawn_blocking(move || {
                                            let _ = store.update_download_state(
                                                id,
                                                DownloadState::Failed,
                                                Some(&format!("Integrity check failed: {} unwritten ranges", missing_count)),
                                            );
                                        })
                                        .await;
                                        return Err(format!("Download failed integrity check: {} missing byte ranges", missing_count));
                                    }
                                }
                            } else if active == 0 {
                                info!("All workers stopped for unbounded download {}", task.id);
                                break;
                            }
                        }
                        Some(AdaptiveWorkerEvent::Failed { idx, reason }) => {
                            error!("Worker {} failed: {}", idx, reason);
                            scheduler.on_worker_failed(idx);
                            controller.record_transient_error();

                            let is_fatal_disk_or_perm = reason.contains("Insufficient disk space")
                                || reason.contains("expired")
                                || reason.contains("Permanent HTTP");

                            if !is_fatal_disk_or_perm {
                                // Return uncompleted range to pending_ranges so a neighbour or new worker can continue into it
                                scheduler.close_worker_and_requeue(idx);
                            }
                            scheduler.prune_worker(idx);

                            if is_fatal_disk_or_perm || scheduler.active_count() == 0 {
                                if !is_fatal_disk_or_perm {
                                    if let Some(tot) = total_size {
                                        if range_set.is_complete(tot) {
                                            info!("Download {} complete despite failed worker event", task.id);
                                            break;
                                        }
                                        let missing = range_set.missing_ranges(tot);
                                        if retry_gap_attempts < 3 && !missing.is_empty() {
                                            retry_gap_attempts += 1;
                                            info!("Task {}: Retrying {} missing ranges after worker failure...", task.id, missing.len());
                                            for (gap_start, gap_end) in missing {
                                                scheduler.spawn_worker(
                                                    probe.final_url.clone(),
                                                    gap_start,
                                                    gap_end,
                                                    active_etag.clone(),
                                                    effective_cookies.clone(),
                                                    effective_referer.clone(),
                                                    task.user_agent.clone(),
                                                    worker_client.clone(),
                                                    writer_tx.clone(),
                                                    task.limiter.clone(),
                                                    event_tx.clone(),
                                                );
                                            }
                                            continue;
                                        }
                                    }
                                }

                                scheduler.cancel_all();
                                scheduler.join_all().await;
                                while let Ok(ev) = event_rx.try_recv() {
                                    if let AdaptiveWorkerEvent::Progress {
                                        range_start,
                                        range_end,
                                        ..
                                    } = ev
                                    {
                                        range_set.add(range_start, range_end);
                                        total_downloaded = range_set.total_covered_bytes();
                                    }
                                }
                                let flush_ok = writer_tx.flush().await.is_ok();
                                let seg_records = build_checkpoint_segments(
                                    task.id,
                                    &range_set,
                                    &scheduler,
                                    total_size,
                                    true,
                                );
                                let _ = tokio::task::spawn_blocking(move || writer_handle.abort()).await;
                                await_checkpoint(&mut checkpoint_handle).await;

                                let existing_done = existing_record
                                    .as_ref()
                                    .map(|r| r.size_done)
                                    .unwrap_or(0);
                                let is_expired = reason.contains("401")
                                    || reason.contains("410")
                                    || (reason.contains("403")
                                        && (total_downloaded > 0
                                            || existing_done > 0
                                            || has_expiry_query_params(&task.url)));
                                let state = if is_expired {
                                    DownloadState::LinkExpired
                                } else {
                                    DownloadState::Failed
                                };
                                let store = self.store.clone();
                                let id = task.id;
                                let done = total_downloaded;
                                let err_reason = reason.clone();
                                let _ = tokio::task::spawn_blocking(move || {
                                    if flush_ok {
                                        let _ = store.save_segment_positions(&seg_records);
                                        let _ = store.update_download_progress(id, done);
                                    }
                                    // Preserve Cancelled if cancel_download() already set it.
                                    if store.get_download_state(id).ok().flatten().as_deref()
                                        != Some("cancelled")
                                    {
                                        let _ = store.update_download_state(
                                            id,
                                            state,
                                            Some(&err_reason),
                                        );
                                    }
                                    let _ = store.checkpoint();
                                })
                                .await;
                                return Err(format!("Workers stopped: {}", reason));
                            }
                        }
                        None => {
                            break;
                        }
                    }
                }

                _ = sample_ticker.tick() => {
                    let sample_duration = last_sample_time.elapsed();
                    let error_count = scheduler.active_error_count();
                    let now_ms = epoch_ms_now();
                    let (open_workers, active_workers) =
                        scheduler.open_and_active_counts(now_ms, 1000);
                    let user_limiter_active = task
                        .limiter
                        .as_ref()
                        .is_some_and(|l| l.get_limit() > 0);
                    let disk_backpressured =
                        writer_tx.is_backpressured() || scheduler.disk_blocked_count() > 0;

                    let warmup_ms = (task.config.tuning.warmup_secs * 1000.0).max(100.0) as u64;
                    let warm_rates = scheduler.warm_lane_rates(now_ms, warmup_ms);
                    let warm_lanes = warm_rates.len() as u32;

                    // Update per-mirror EWMA from warm lanes
                    for m in &mut mirrors {
                        let m_rates: Vec<f64> = warm_rates
                            .iter()
                            .filter(|&&(_, _, mid)| mid == m.id)
                            .map(|&(_, r, _)| r)
                            .collect();
                        if !m_rates.is_empty() {
                            let avg_m = m_rates.iter().sum::<f64>() / (m_rates.len() as f64);
                            m.rate_ewma_bps = if m.rate_ewma_bps == 0.0 {
                                avg_m
                            } else {
                                0.4 * avg_m + 0.6 * m.rate_ewma_bps
                            };
                        }
                    }

                    let median_conn_bps = if warm_rates.is_empty() {
                        0.0
                    } else {
                        let mut sorted: Vec<f64> = warm_rates.iter().map(|&(_, r, _)| r).collect();
                        sorted.sort_by(|a, b| a.total_cmp(b));
                        sorted[sorted.len() / 2]
                    };

                    let (probe_warm, probe_failed) = match last_probe_worker_idx {
                        Some(p_idx) => match scheduler.is_worker_warm_or_done(p_idx, now_ms, warmup_ms) {
                            Some(true) => {
                                last_probe_worker_idx = None;
                                (true, false)
                            }
                            Some(false) => {
                                last_probe_worker_idx = None;
                                (false, true)
                            }
                            None => (false, false),
                        },
                        None => (true, false),
                    };

                    let now_inst = Instant::now();
                    let mirror_total_cap: u32 = mirrors
                        .iter_mut()
                        .filter(|m| m.quarantined_until.is_none_or(|q| now_inst >= q))
                        .map(|m| m.effective_cap(task.config.max_connections, now_inst))
                        .sum::<u32>()
                        .max(1);

                    let global_share = if let Ok(mut alloc) = self.budget_allocator.lock() {
                        let b_state = match controller.phase() {
                            ControllerPhase::Hold | ControllerPhase::Reprobe => {
                                BudgetState::Holding(controller.current_connections())
                            }
                            ControllerPhase::Limited => {
                                BudgetState::Limited(controller.current_connections())
                            }
                            _ => BudgetState::Ramping,
                        };
                        alloc.update_download(
                            task.id,
                            b_state,
                            controller.rolling_throughput_bps() as f64,
                        );
                        alloc.share_for(task.id)
                    } else {
                        GLOBAL_CONNECTION_BUDGET
                    };

                    let decision = controller.evaluate_sample_window(ControllerSample {
                        bytes_transferred: sample_bytes,
                        sample_duration,
                        active_error_count: error_count,
                        has_http_429: false,
                        retry_after: None,
                        sample_rtt: latest_ttfb.take(),
                        gate_contended: host_gate.is_contended(),
                        open_workers,
                        active_workers,
                        user_limiter_active,
                        disk_backpressured,
                        probe_warm,
                        probe_failed,
                        warm_lanes,
                        median_conn_bps,
                        file_size: total_size,
                        global_budget_share: Some(global_share),
                        mirror_total_cap: Some(mirror_total_cap),
                        immediate_connect_reset: false,
                    });

                    match decision {
                        AdaptiveDecision::ScaleUp { to, .. } => {
                            scheduler.set_target_connections(to);
                            if is_resumable
                                && controller.mode() != AccelerationMode::FallbackSingleStream
                                && scheduler.active_count() < to
                            {
                                let m_idx = pick_best_mirror(
                                    &mut mirrors,
                                    &scheduler,
                                    task.config.max_connections,
                                );
                                let m_url = mirrors[m_idx].url.clone();
                                let m_etag = mirrors[m_idx].etag.clone();
                                let m_third_party = mirrors[m_idx].is_third_party;
                                let (mc, mr) = if m_third_party {
                                    (None, None)
                                } else {
                                    (effective_cookies.clone(), effective_referer.clone())
                                };
                                let chunk_sz = WorkScheduler::dynamic_chunk_bytes(
                                    mirrors[m_idx].rate_ewma_bps,
                                    task.config.tuning.chunk_target_secs,
                                    task.config.tuning.min_chunk_bytes,
                                    task.config.tuning.max_chunk_bytes,
                                );
                                if let Some((cs, ce)) = scheduler.pop_pending_chunk(chunk_sz) {
                                    let w = scheduler.spawn_worker_on_mirror(
                                        m_url,
                                        m_idx,
                                        cs,
                                        ce,
                                        m_etag,
                                        mc,
                                        mr,
                                        task.user_agent.clone(),
                                        worker_client.clone(),
                                        writer_tx.clone(),
                                        task.limiter.clone(),
                                        event_tx.clone(),
                                    );
                                    last_probe_worker_idx = Some(w.idx);
                                } else if let Some(w) = scheduler.try_steal_work(
                                    worker_client.clone(),
                                    writer_tx.clone(),
                                    task.limiter.clone(),
                                    event_tx.clone(),
                                ) {
                                    last_probe_worker_idx = Some(w.idx);
                                }
                            }
                        }
                        AdaptiveDecision::ScaleDown { to, .. } => {
                            scheduler.set_target_connections(to);
                            scheduler.retire_excess_workers(to);
                        }
                        AdaptiveDecision::LimitRate { retry_after, .. } => {
                            apply_limit_rate(
                                &paused_until_ms,
                                &mut scheduler,
                                controller.current_connections(),
                                retry_after,
                            );
                        }
                        AdaptiveDecision::HoldStable { connections, .. } => {
                            scheduler.set_target_connections(connections);
                            if is_resumable
                                && controller.mode() != AccelerationMode::FallbackSingleStream
                                && scheduler.active_count() < connections
                            {
                                // Refill lost workers up to committed target (max 4 per tick)
                                let mut refilled = 0u32;
                                while scheduler.active_count() < connections && refilled < 4 {
                                    let m_idx = pick_best_mirror(
                                        &mut mirrors,
                                        &scheduler,
                                        task.config.max_connections,
                                    );
                                    let m = &mirrors[m_idx];
                                    let (mc, mr) = if m.is_third_party {
                                        (None, None)
                                    } else {
                                        (effective_cookies.clone(), effective_referer.clone())
                                    };
                                    let remaining_slots = controller
                                        .current_connections()
                                        .saturating_sub(scheduler.active_count())
                                        .max(1);
                                    if let Some((cs, ce)) = scheduler.pop_proportional_chunk(
                                        remaining_slots,
                                        task.config.tuning.min_chunk_bytes,
                                    ) {
                                        scheduler.spawn_worker_on_mirror(
                                            m.url.clone(),
                                            m.id,
                                            cs,
                                            ce,
                                            m.etag.clone(),
                                            mc,
                                            mr,
                                            task.user_agent.clone(),
                                            worker_client.clone(),
                                            writer_tx.clone(),
                                            task.limiter.clone(),
                                            event_tx.clone(),
                                        );
                                        refilled += 1;
                                    } else if scheduler
                                        .try_steal_work(
                                            worker_client.clone(),
                                            writer_tx.clone(),
                                            task.limiter.clone(),
                                            event_tx.clone(),
                                        )
                                        .is_some()
                                        || scheduler
                                            .try_tail_snipe(
                                                worker_client.clone(),
                                                writer_tx.clone(),
                                                task.limiter.clone(),
                                                event_tx.clone(),
                                                TAIL_THRESHOLD_BYTES,
                                            )
                                            .is_some()
                                    {
                                        refilled += 1;
                                    } else {
                                        break;
                                    }
                                }
                            }
                        }
                        AdaptiveDecision::FallbackSingleStream { .. } => {
                            scheduler.set_target_connections(1);
                        }
                    }

                    // Outlier replacement: replace persistently slow warm lanes (<25% of median for 5s) when N >= 4
                    if is_resumable
                        && controller.current_connections() >= 4
                        && median_conn_bps > 0.0
                        && last_outlier_replace.elapsed()
                            >= Duration::from_secs(task.config.tuning.replace_cooldown_secs)
                    {
                        let now_cool = Instant::now();
                        let threshold = median_conn_bps * task.config.tuning.slow_lane_ratio;
                        let mut slow_candidate: Option<(u32, u64)> = None;
                        for &(w_idx, rate, _) in &warm_rates {
                            if rate < threshold {
                                let strikes = slow_lane_strikes.entry(w_idx).or_insert(0);
                                *strikes += 1;
                                if *strikes >= 20 {
                                    if let Some(w) = scheduler.workers.iter().find(|w| w.idx == w_idx) {
                                        let seg_start = w.start;
                                        if slow_segment_cooldowns
                                            .get(&seg_start)
                                            .is_none_or(|&until| now_cool >= until)
                                        {
                                            slow_candidate = Some((w_idx, seg_start));
                                        }
                                    }
                                }
                            } else {
                                slow_lane_strikes.remove(&w_idx);
                            }
                        }
                        if let Some((slow_idx, seg_start)) = slow_candidate {
                            slow_lane_strikes.remove(&slow_idx);
                            slow_segment_cooldowns
                                .insert(seg_start, now_cool + Duration::from_secs(10));
                            if scheduler.close_worker_and_requeue(slow_idx) {
                                last_outlier_replace = Instant::now();
                                let m_idx = pick_best_mirror(
                                    &mut mirrors,
                                    &scheduler,
                                    task.config.max_connections,
                                );
                                let m = &mirrors[m_idx];
                                let (mc, mr) = if m.is_third_party {
                                    (None, None)
                                } else {
                                    (effective_cookies.clone(), effective_referer.clone())
                                };
                                let chunk_sz = WorkScheduler::dynamic_chunk_bytes(
                                    m.rate_ewma_bps,
                                    task.config.tuning.chunk_target_secs,
                                    task.config.tuning.min_chunk_bytes,
                                    task.config.tuning.max_chunk_bytes,
                                );
                                if let Some((cs, ce)) = scheduler.pop_pending_chunk(chunk_sz) {
                                    scheduler.spawn_worker_on_mirror(
                                        m.url.clone(),
                                        m.id,
                                        cs,
                                        ce,
                                        m.etag.clone(),
                                        mc,
                                        mr,
                                        task.user_agent.clone(),
                                        worker_client.clone(),
                                        writer_tx.clone(),
                                        task.limiter.clone(),
                                        event_tx.clone(),
                                    );
                                    info!(
                                        "Replaced slow outlier worker {} on task {}",
                                        slow_idx, task.id
                                    );
                                }
                            }
                        }
                    }

                    if error_count == 0 && http_429_count == 0 {
                        host_circuit.decay_if_healthy();
                    }

                    // Even mode (when enabled): apply 1.25x fair-share cap per connection once settled in Hold,
                    // recomputed every 1s from best recent total; off while ramping/probing or when count changes.
                    if task.config.even_mode {
                        if controller.phase() != ControllerPhase::Hold
                            || active_workers == 0
                            || active_workers != prev_even_active_count
                        {
                            scheduler.set_even_mode_cap(0);
                            prev_even_active_count = active_workers;
                            last_even_update = Instant::now();
                        } else if last_even_update.elapsed() >= Duration::from_secs(1) {
                            let best_total_bytes_per_sec = controller
                                .best_goodput_bps()
                                .max(controller.rolling_throughput_bps() as f64)
                                / 8.0;
                            if best_total_bytes_per_sec > 0.0 {
                                let fair_share =
                                    best_total_bytes_per_sec / (active_workers.max(1) as f64);
                                let cap_bytes_per_sec =
                                    (fair_share * 1.25).round().max(1024.0) as u64;
                                scheduler.set_even_mode_cap(cap_bytes_per_sec);
                            }
                            last_even_update = Instant::now();
                        }
                    }

                    let rem_total = total_size
                        .map(|tot| tot.saturating_sub(range_set.total_covered_bytes()))
                        .unwrap_or(u64::MAX);
                    let is_tail = total_size.is_some() && rem_total <= TAIL_THRESHOLD_BYTES;

                    scheduler.check_stalled_workers_adaptive(
                        &worker_client,
                        &writer_tx,
                        task.limiter.clone(),
                        &event_tx,
                        is_tail,
                    );

                    // Speculative tail hedging check during tail phase if a straggler remains
                    if is_tail
                        && is_resumable
                        && controller.mode() != AccelerationMode::FallbackSingleStream
                    {
                        scheduler.try_hedge_tail(
                            worker_client.clone(),
                            writer_tx.clone(),
                            task.limiter.clone(),
                            event_tx.clone(),
                            TAIL_THRESHOLD_BYTES,
                        );
                    }

                    let worker_snaps = scheduler.get_telemetry_snapshot();
                    if let Some(ref cb) = telemetry_callback {
                        let secs = sample_duration.as_secs_f64().max(0.001);
                        let instant_rate = if sample_duration.as_secs_f64() > 0.0 {
                            (sample_bytes as f64 / secs) as u64
                        } else {
                            0
                        };

                        if sample_bytes > 0 {
                            last_progress_time = Instant::now();
                        }

                        if smoothed_speed_bytes <= 0.0 {
                            smoothed_speed_bytes = instant_rate as f64;
                        } else if instant_rate == 0 && last_progress_time.elapsed() >= Duration::from_secs(2) {
                            smoothed_speed_bytes *= 0.5;
                            if smoothed_speed_bytes < 64.0 {
                                smoothed_speed_bytes = 0.0;
                            }
                        } else {
                            smoothed_speed_bytes = 0.12 * (instant_rate as f64) + 0.88 * smoothed_speed_bytes;
                        }

                        let progress = if let Some(tot) = total_size {
                            if tot > 0 {
                                ((total_downloaded as f64 / tot as f64) * 100.0).min(100.0)
                            } else {
                                100.0
                            }
                        } else {
                            0.0
                        };

                        let effective_rate_bytes = (controller.rolling_throughput_bps() / 8).max(smoothed_speed_bytes as u64);

                        let is_warmed_up = start_time.elapsed() >= Duration::from_secs(3) || total_downloaded >= 1024 * 1024;
                        let eta = if !is_warmed_up {
                            None
                        } else if let Some(tot) = total_size {
                            let rem = tot.saturating_sub(total_downloaded);
                            if let Some(raw_eta) = rem.checked_div(effective_rate_bytes) {
                                let smoothed = if let Some(prev) = smoothed_eta_sec {
                                    let max_delta = (prev as f64 * 0.15).max(1.0) as u64;
                                    if raw_eta > prev + max_delta {
                                        prev + max_delta
                                    } else if prev > max_delta && raw_eta < prev - max_delta {
                                        prev - max_delta
                                    } else {
                                        raw_eta
                                    }
                                } else {
                                    raw_eta
                                };
                                smoothed_eta_sec = Some(smoothed);
                                Some(smoothed)
                            } else if last_progress_time.elapsed() < Duration::from_secs(10) {
                                smoothed_eta_sec
                            } else {
                                None
                            }
                        } else {
                            None
                        };

                        let stable_conns = controller.stable_target().max(1);
                        let now_ms = epoch_ms_now();
                        let (open_workers, active_workers) =
                            scheduler.open_and_active_counts(now_ms, 1000);
                        let efficiency = if open_workers > 0 {
                            (active_workers as f64 / open_workers as f64).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        let (cap_val, cap_ttl) = match controller.server_cap_at(Instant::now()) {
                            Some((c, ttl)) => (Some(c), Some(ttl)),
                            None => (None, None),
                        };
                        let mut mirror_lanes = HashMap::new();
                        for m in &mirrors {
                            let c = scheduler.active_lanes_for_mirror(m.id);
                            if c > 0 || m.id == 0 {
                                mirror_lanes.insert(format!("mirror-{}", m.id), c);
                            }
                        }
                        let telemetry = AdaptiveTelemetry {
                            download_id: task.id.to_string(),
                            total_bytes: total_size,
                            downloaded_bytes: total_downloaded,
                            progress_pct: progress,
                            instant_throughput_bps: instant_rate * 8,
                            rolling_throughput_bps: if controller.rolling_throughput_bps() > 0 {
                                controller.rolling_throughput_bps()
                            } else {
                                (smoothed_speed_bytes as u64) * 8
                            },
                            aggregate_goodput_bytes_per_sec: effective_rate_bytes,
                            upload_throughput_bps: 0,
                            uploaded_bytes: 0,
                            active_connections: stable_conns,
                            open_workers,
                            active_workers,
                            efficiency,
                            target_connections: controller.current_connections().max(1),
                            live_workers: scheduler.active_count(),
                            max_allowed_connections: task.config.max_connections,
                            mode: controller.mode(),
                            eta_seconds: eta,
                            decision_reason: controller.status_reason().to_string(),
                            phase: Some(controller.phase().as_str().to_string()),
                            workers: worker_snaps,
                            completed_ranges: range_set.ranges().to_vec(),
                            updated_at: Utc::now(),
                            negotiated_protocol: controller.protocol().as_str().to_string(),
                            hedged_requests_won: scheduler.hedged_requests_won(),
                            coalesced_write_ops: writer_handle.coalesced_write_ops(),
                            writer_channel_depth: writer_tx.channel_depth(),
                            writer_channel_capacity: writer_tx.channel_capacity(),
                            writer_fill_ratio: writer_tx.fill_ratio(),
                            total_retries: scheduler.total_retries(),
                            http_429_count,
                            http_503_count,
                            reset_count,
                            bottleneck: controller.bottleneck(),
                            mirror_lanes,
                            server_cap: cap_val,
                            server_cap_ttl_secs: cap_ttl,
                            global_share,
                            slope: controller.last_slope(),
                            fair_share_bps: controller.last_fair_bps(),
                            median_conn_bps: controller.last_median_conn_bps(),
                            warm_lanes: controller.last_warm_lanes(),
                            guard_fired: controller.last_guard_fired().map(str::to_string),
                            decision_log: controller.decision_log(),
                        };

                        debug!(
                            "[{:?}] Telemetry emission: id={}, proto={}, stable_target={}, live_workers={}, speed_bps={}, eta_sec={:?}",
                            Utc::now(), task.id, controller.protocol().as_str(), stable_conns, scheduler.active_count(), effective_rate_bytes * 8, eta
                        );

                        cb(telemetry);
                    }

                    sample_bytes = 0;
                    last_sample_time = Instant::now();
                }
            }
        }

        // 7. Graceful Worker Join Barrier before flushing/closing/finalizing writer
        scheduler.cancel_all();
        scheduler.join_all().await;
        await_checkpoint(&mut checkpoint_handle).await;

        while let Ok(ev) = event_rx.try_recv() {
            if let AdaptiveWorkerEvent::Progress {
                range_start,
                range_end,
                ..
            } = ev
            {
                range_set.add(range_start, range_end);
                total_downloaded = range_set.total_covered_bytes();
            }
        }

        if let Some(tot) = total_size {
            if !range_set.is_complete(tot) {
                let missing = range_set.missing_ranges(tot);
                let err = format!(
                    "Integrity verification failed: {} byte ranges missing from file",
                    missing.len()
                );
                error!("{}", err);
                drop(writer_tx);
                let _ = tokio::task::spawn_blocking(move || writer_handle.abort()).await;
                let store = self.store.clone();
                let id = task.id;
                let err_copy = err.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = store.update_download_state(id, DownloadState::Failed, Some(&err_copy));
                })
                .await;
                return Err(err);
            }
        }

        let coalesced_ops = writer_handle.coalesced_write_ops();
        let hedged_won = scheduler.hedged_requests_won();
        let final_workers = scheduler.get_final_telemetry_snapshot();
        let url_for_zone = task.url.clone();
        let effective_hash = task.expected_hash.clone().or(probe.repr_digest.clone());
        drop(writer_tx);
        let final_path = tokio::task::spawn_blocking(move || {
            writer_handle.finish_verified(Some(&url_for_zone), total_size, effective_hash.as_ref())
        })
        .await
        .map_err(|e| format!("File finalization task failed: {}", e))?
        .map_err(|e| format!("Failed to finalize file: {}", e))?;

        let final_completed_bytes = total_size.unwrap_or(total_downloaded);
        if total_size.is_none() && final_completed_bytes == 0 {
            let err = "Download failed: 0 bytes received from server".to_string();
            error!("{}", err);
            let store = self.store.clone();
            let id = task.id;
            let err_copy = err.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let _ = store.update_download_state(id, DownloadState::Failed, Some(&err_copy));
            })
            .await;
            return Err(err);
        }

        let store = self.store.clone();
        let id = task.id;
        let _ = tokio::task::spawn_blocking(move || {
            let _ = store.update_download_progress(id, final_completed_bytes);
            let _ = store.update_download_state(id, DownloadState::Completed, None);
        })
        .await;

        if let Some(ref cb) = telemetry_callback {
            cb(AdaptiveTelemetry {
                download_id: task.id.to_string(),
                total_bytes: total_size.or(Some(final_completed_bytes)),
                downloaded_bytes: final_completed_bytes,
                progress_pct: 100.0,
                active_connections: 0,
                target_connections: 0,
                live_workers: 0,
                max_allowed_connections: task.config.max_connections,
                mode: controller.mode(),
                eta_seconds: Some(0),
                decision_reason: "Completed and verified".into(),
                phase: Some("Completed".to_string()),
                workers: final_workers,
                negotiated_protocol: controller.protocol().as_str().to_string(),
                hedged_requests_won: hedged_won,
                coalesced_write_ops: coalesced_ops,
                bottleneck: controller.bottleneck(),
                decision_log: controller.decision_log(),
                updated_at: Utc::now(),
                ..Default::default()
            });
        }

        info!(
            "Download completed and verified successfully: {:?} ({} bytes, proto={}, coalesced_ops={})",
            final_path,
            final_completed_bytes,
            controller.protocol().as_str(),
            coalesced_ops
        );
        Ok(final_path)
    }
}
