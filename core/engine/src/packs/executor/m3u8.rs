use super::super::m3u8::M3u8Pack;
use super::{
    apply_task_headers_for_url, read_bytes_bounded, read_text_bounded, validate_nested_http_url,
    PackExecutor,
};
use crate::adaptive::{
    AccelerationMode, AdaptiveDownloadTask, AdaptiveTelemetry, TelemetryCallback,
};
use chrono::Utc;
use reqwest::Client;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

impl PackExecutor {
    pub(crate) async fn execute_m3u8(
        task: AdaptiveDownloadTask,
        client: Client,
        telemetry_cb: Option<TelemetryCallback>,
    ) -> Result<PathBuf, String> {
        if task
            .url
            .split('?')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
            .ends_with(".mpd")
        {
            let safe_name = crate::sanitizer::Sanitizer::sanitize_filename(&task.filename);
            let target_file = task.save_dir.join(&safe_name);
            let mut rec_cfg =
                crate::packs::dash::LiveRecordConfig::new(task.url.clone(), target_file.clone());
            rec_cfg.cookies = task.cookies.clone();
            rec_cfg.referer = task.referer.clone();
            rec_cfg.user_agent = task.user_agent.clone();
            let recorder = crate::packs::dash::DashLiveRecorder::with_client(rec_cfg, client)
                .with_extra_headers(task.extra_headers.clone())
                .with_limiter(task.limiter.clone())
                .with_telemetry(task.id.to_string(), telemetry_cb.clone());
            let cancel_handle = recorder.cancel_handle();
            let task_cancelled = task.cancelled.clone();
            let watcher = tokio::spawn(async move {
                while !task_cancelled.load(std::sync::atomic::Ordering::Relaxed) {
                    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                }
                cancel_handle.cancel();
            });
            let res = recorder.record().await;
            watcher.abort();
            return res.map(|p| {
                let _ = crate::security::apply_mark_of_the_web(&p.output_path, Some(&task.url));
                p.output_path
            });
        }

        const MAX_MANIFEST_BYTES: usize = 4 * 1024 * 1024;
        let resp = apply_task_headers_for_url(client.get(&task.url), &task, &task.url)
            .send()
            .await
            .map_err(|e| format!("Failed to fetch M3U8 manifest: {}", e))?;
        if !resp.status().is_success() {
            return Err(format!(
                "M3U8 manifest returned HTTP {}",
                resp.status().as_u16()
            ));
        }
        if let Ok(base) = url::Url::parse(&task.url) {
            crate::security::validate_redirect_target(&base, resp.url(), false)?;
        }

        let manifest_text = read_text_bounded(resp, MAX_MANIFEST_BYTES).await?;

        let playlist = if manifest_text.contains("#EXT-X-STREAM-INF") {
            if manifest_text.contains("#EXT-X-MEDIA:")
                && manifest_text.to_ascii_uppercase().contains("TYPE=AUDIO")
            {
                tracing::warn!(
                    "HLS master playlist declares separate #EXT-X-MEDIA:TYPE=AUDIO renditions; EDM currently fetches the selected video variant only and does not mux separate audio tracks"
                );
            }
            let variants = M3u8Pack::parse_master_playlist(&manifest_text, &task.url)?;
            let best_variant = variants
                .into_iter()
                .max_by_key(|v| v.bandwidth)
                .ok_or_else(|| "No stream variants found in master playlist".to_string())?;
            validate_nested_http_url(&task.url, &best_variant.url)?;

            let sub_resp =
                apply_task_headers_for_url(client.get(&best_variant.url), &task, &best_variant.url)
                    .send()
                    .await
                    .map_err(|e| e.to_string())?;
            if !sub_resp.status().is_success() {
                return Err(format!(
                    "M3U8 variant playlist returned HTTP {}",
                    sub_resp.status().as_u16()
                ));
            }
            if let Ok(base) = url::Url::parse(&best_variant.url) {
                crate::security::validate_redirect_target(&base, sub_resp.url(), false)?;
            }
            let sub_text = read_text_bounded(sub_resp, MAX_MANIFEST_BYTES).await?;
            M3u8Pack::parse_media_playlist(&sub_text, &best_variant.url)?
        } else {
            M3u8Pack::parse_media_playlist(&manifest_text, &task.url)?
        };

        const MAX_SEGMENTS: usize = 25_000;
        const MAX_INIT_SEGMENT_BYTES: usize = 16 * 1024 * 1024;
        const MAX_MEDIA_SEGMENT_BYTES: usize = 64 * 1024 * 1024;
        const MAX_AES_KEY_BYTES: usize = 64;

        let total_segments = playlist.segments.len();
        if total_segments == 0 {
            return Err("M3U8 playlist contains 0 media segments".to_string());
        }
        if total_segments > MAX_SEGMENTS {
            return Err(format!(
                "M3U8 playlist exceeded {} segment limit (got {})",
                MAX_SEGMENTS, total_segments
            ));
        }

        let safe_name = crate::sanitizer::Sanitizer::sanitize_filename(&task.filename);
        let target_file = task.save_dir.join(&safe_name);
        let temp_dir = task.save_dir.join(format!(".tmp_{}", task.id));
        tokio::fs::create_dir_all(&temp_dir)
            .await
            .map_err(|e| format!("Failed to create segment temp dir: {}", e))?;

        let mut segment_files = Vec::new();
        let key_cache: Arc<tokio::sync::Mutex<std::collections::HashMap<String, [u8; 16]>>> =
            Arc::new(tokio::sync::Mutex::new(std::collections::HashMap::new()));
        let key_locks: Arc<
            tokio::sync::Mutex<std::collections::HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
        > = Arc::new(tokio::sync::Mutex::new(std::collections::HashMap::new()));

        // 1. Download initialization segment if present (#EXT-X-MAP)
        if let Some(ref init_url) = playlist.init_segment_url {
            let init_path = temp_dir.join("init.mp4");
            let init_exists = tokio::fs::metadata(&init_path)
                .await
                .is_ok_and(|m| m.len() > 0);
            if !init_exists {
                validate_nested_http_url(&task.url, init_url)?;
                let init_resp = apply_task_headers_for_url(client.get(init_url), &task, init_url)
                    .send()
                    .await
                    .map_err(|e| format!("Init segment download failed: {}", e))?;
                if !init_resp.status().is_success() {
                    return Err(format!(
                        "M3U8 init segment returned HTTP {}",
                        init_resp.status().as_u16()
                    ));
                }
                if let Ok(base) = url::Url::parse(init_url) {
                    crate::security::validate_redirect_target(&base, init_resp.url(), false)?;
                }
                let init_bytes =
                    read_bytes_bounded(init_resp, MAX_INIT_SEGMENT_BYTES, "M3U8 init segment")
                        .await?;
                tokio::fs::write(&init_path, init_bytes)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            segment_files.push(init_path);
        }

        // 2. Download all media segments in parallel (up to 32 concurrent connections)
        use futures_util::stream::{self, StreamExt};
        let concurrency = (task.config.max_connections.clamp(1, 32)) as usize;
        let active_conns = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let total_downloaded = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let completed_count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let last_telem_ms = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let start_inst = std::time::Instant::now();

        struct ActiveConnGuard(Arc<std::sync::atomic::AtomicU32>);
        impl Drop for ActiveConnGuard {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::AcqRel);
            }
        }

        let results: Vec<Result<(usize, PathBuf), String>> =
            stream::iter(playlist.segments.iter().cloned().enumerate())
                .map(|(i, seg)| {
                    let client = client.clone();
                    let task = task.clone();
                    let temp_dir = temp_dir.clone();
                    let key_cache = key_cache.clone();
                    let key_locks = key_locks.clone();
                    let active_conns = active_conns.clone();
                    let total_downloaded = total_downloaded.clone();
                    let completed_count = completed_count.clone();
                    let last_telem_ms = last_telem_ms.clone();
                    let telemetry_cb = telemetry_cb.clone();
                    async move {
                        if task.cancelled.load(Ordering::Relaxed) {
                            return Err("Download cancelled by user".to_string());
                        }
                        let seg_file_path = temp_dir.join(format!("seg_{:05}.chunk", i));
                        if let Ok(meta) = tokio::fs::metadata(&seg_file_path).await {
                            if meta.len() > 0 {
                                total_downloaded.fetch_add(meta.len(), Ordering::Relaxed);
                                completed_count.fetch_add(1, Ordering::Relaxed);
                                return Ok((i, seg_file_path));
                            }
                        }

                        active_conns.fetch_add(1, Ordering::AcqRel);
                        let _active_guard = ActiveConnGuard(active_conns.clone());

                        let mut last_err = String::new();
                        let mut raw_bytes_opt = None;
                        for attempt in 0..3u32 {
                            if task.cancelled.load(Ordering::Relaxed) {
                                return Err("Download cancelled by user".to_string());
                            }
                            validate_nested_http_url(&task.url, &seg.url)?;
                            let req =
                                apply_task_headers_for_url(client.get(&seg.url), &task, &seg.url);

                            match req.send().await {
                                Ok(resp) if resp.status().is_success() => {
                                    if let Ok(base) = url::Url::parse(&seg.url) {
                                        crate::security::validate_redirect_target(
                                            &base,
                                            resp.url(),
                                            false,
                                        )?;
                                    }
                                    match read_bytes_bounded(
                                        resp,
                                        MAX_MEDIA_SEGMENT_BYTES,
                                        "M3U8 media segment",
                                    )
                                    .await
                                    {
                                        Ok(b) => {
                                            raw_bytes_opt = Some(b);
                                            break;
                                        }
                                        Err(e) if e.contains("exceeded") => {
                                            return Err(format!("Segment #{}: {}", i + 1, e));
                                        }
                                        Err(e) => {
                                            last_err =
                                                format!("Segment #{} read error: {}", i + 1, e);
                                        }
                                    }
                                }
                                Ok(resp) => {
                                    last_err = format!(
                                        "Segment #{} returned HTTP {}",
                                        i + 1,
                                        resp.status().as_u16()
                                    );
                                }
                                Err(e) => {
                                    last_err = format!("Segment #{} failed: {}", i + 1, e);
                                }
                            }
                            if attempt < 2 {
                                tokio::time::sleep(std::time::Duration::from_millis(
                                    250 * (attempt as u64 + 1),
                                ))
                                .await;
                            }
                        }

                        let raw_bytes = raw_bytes_opt.ok_or(last_err)?;
                        if let Some(ref lim) = task.limiter {
                            lim.acquire(raw_bytes.len() as u64).await;
                        }

                        let final_bytes = if let Some(ref key_url) = seg.key_url {
                            // Deduplicate concurrent AES key fetches per URL with retry/backoff.
                            let per_key_lock = {
                                let mut locks = key_locks.lock().await;
                                locks
                                    .entry(key_url.clone())
                                    .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
                                    .clone()
                            };
                            let _key_guard = per_key_lock.lock().await;
                            let cached_key = {
                                let guard = key_cache.lock().await;
                                guard.get(key_url).copied()
                            };
                            let key_bytes = if let Some(cached) = cached_key {
                                cached
                            } else {
                                validate_nested_http_url(&task.url, key_url)?;
                                let safe_key_url = crate::observability::redact_secrets(key_url);
                                let mut key_err = String::new();
                                let mut fetched_key = None;
                                for attempt in 0..3u32 {
                                    match apply_task_headers_for_url(
                                        client.get(key_url),
                                        &task,
                                        key_url,
                                    )
                                    .send()
                                    .await
                                    {
                                        Ok(k_resp) if k_resp.status().is_success() => {
                                            if let Ok(base) = url::Url::parse(key_url) {
                                                crate::security::validate_redirect_target(
                                                    &base,
                                                    k_resp.url(),
                                                    false,
                                                )?;
                                            }
                                            match read_bytes_bounded(
                                                k_resp,
                                                MAX_AES_KEY_BYTES,
                                                "HLS AES-128 key",
                                            )
                                            .await
                                            {
                                                Ok(k_data) if k_data.len() == 16 => {
                                                    let mut arr = [0u8; 16];
                                                    arr.copy_from_slice(&k_data);
                                                    fetched_key = Some(arr);
                                                    break;
                                                }
                                                Ok(k_data) => {
                                                    return Err(format!(
                                                        "Invalid AES-128 key length {} from {}",
                                                        k_data.len(),
                                                        safe_key_url
                                                    ));
                                                }
                                                Err(e) => key_err = e,
                                            }
                                        }
                                        Ok(k_resp) => {
                                            key_err = format!(
                                                "HLS key {} returned HTTP {}",
                                                safe_key_url,
                                                k_resp.status().as_u16()
                                            );
                                        }
                                        Err(e) => {
                                            key_err = format!(
                                                "Failed to fetch HLS key from {}: {}",
                                                safe_key_url, e
                                            );
                                        }
                                    }
                                    if attempt < 2 {
                                        tokio::time::sleep(std::time::Duration::from_millis(
                                            250 * (attempt as u64 + 1),
                                        ))
                                        .await;
                                    }
                                }
                                let arr = fetched_key.ok_or(key_err)?;
                                let mut guard = key_cache.lock().await;
                                guard.insert(key_url.clone(), arr);
                                arr
                            };

                            let iv = seg.iv.unwrap_or_else(|| {
                                crate::packs::remux::sequence_to_iv(seg.sequence_number)
                            });
                            crate::packs::remux::decrypt_aes128_segment(
                                &raw_bytes, &key_bytes, &iv,
                            )?
                        } else {
                            raw_bytes.to_vec()
                        };

                        let part_seg_path = temp_dir.join(format!("seg_{:05}.part", i));
                        tokio::fs::write(&part_seg_path, &final_bytes)
                            .await
                            .map_err(|e| format!("Write error on segment #{}: {}", i + 1, e))?;
                        tokio::fs::rename(&part_seg_path, &seg_file_path)
                            .await
                            .map_err(|e| format!("Rename error on segment #{}: {}", i + 1, e))?;

                        let dl_now = total_downloaded
                            .fetch_add(final_bytes.len() as u64, Ordering::Relaxed)
                            + final_bytes.len() as u64;
                        let done_now = completed_count.fetch_add(1, Ordering::Relaxed) + 1;

                        if let Some(ref cb) = telemetry_cb {
                            let now_ms = start_inst.elapsed().as_millis() as u64;
                            let prev_ms = last_telem_ms.load(Ordering::Relaxed);
                            if done_now == total_segments
                                || (now_ms.saturating_sub(prev_ms) >= 250
                                    && last_telem_ms
                                        .compare_exchange(
                                            prev_ms,
                                            now_ms,
                                            Ordering::Relaxed,
                                            Ordering::Relaxed,
                                        )
                                        .is_ok())
                            {
                                let live = active_conns.load(Ordering::Acquire);
                                let elapsed_secs = start_inst.elapsed().as_secs_f64().max(0.1);
                                let bps = ((dl_now as f64 / elapsed_secs) * 8.0) as u64;
                                let pct = (done_now as f64 / total_segments as f64) * 100.0;
                                let eta = if done_now > 0 {
                                    let per_seg = elapsed_secs / done_now as f64;
                                    Some(
                                        ((total_segments.saturating_sub(done_now)) as f64 * per_seg)
                                            .ceil() as u64,
                                    )
                                } else {
                                    None
                                };

                                cb(AdaptiveTelemetry {
                                    download_id: task.id.to_string(),
                                    total_bytes: None,
                                    downloaded_bytes: dl_now,
                                    progress_pct: pct,
                                    instant_throughput_bps: bps,
                                    rolling_throughput_bps: bps,
                                    upload_throughput_bps: 0,
                                    uploaded_bytes: 0,
                                    active_connections: live,
                                    target_connections: concurrency as u32,
                                    live_workers: live,
                                    max_allowed_connections: 32,
                                    mode: AccelerationMode::Optimizing,
                                    eta_seconds: eta,
                                    decision_reason: format!(
                                        "M3U8 {}-way Parallel Chunk {}/{}",
                                        live, done_now, total_segments
                                    ),
                                    phase: Some("Downloading".to_string()),
                                    workers: Vec::new(),
                                    updated_at: Utc::now(),
                                    ..Default::default()
                                });
                            }
                        }

                        Ok((i, seg_file_path))
                    }
                })
                .buffer_unordered(concurrency)
                .collect()
                .await;

        let mut indexed_paths = Vec::with_capacity(total_segments);
        for res in results {
            match res {
                Ok(pair) => indexed_paths.push(pair),
                Err(e) => {
                    // Keep partial segment chunks in temp_dir for resume on retry.
                    return Err(e);
                }
            }
        }
        indexed_paths.sort_by_key(|(idx, _)| *idx);
        for (_, path) in indexed_paths {
            segment_files.push(path);
        }

        let target_ext = target_file
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("mp4");

        // Inspect first segment bytes to determine container format (fMP4 vs MPEG-TS)
        let is_ts_stream = if let Some(first_seg) = segment_files.first() {
            if let Ok(mut f) = tokio::fs::File::open(first_seg).await {
                use tokio::io::AsyncReadExt;
                let mut header = [0u8; 4];
                if f.read_exact(&mut header).await.is_ok() {
                    header[0] == 0x47 // MPEG-TS sync byte
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            false
        };

        let remux_res = if is_ts_stream || target_ext == "ts" {
            let out_ts = target_file.with_extension("ts");
            crate::packs::remux::NativeRemuxer::remux_segments(&segment_files, &out_ts).await
        } else {
            let final_mp4 = target_file.with_extension("mp4");
            crate::packs::remux::NativeRemuxer::remux_segments(&segment_files, &final_mp4).await
        };

        let _ = tokio::fs::remove_dir_all(&temp_dir).await;
        let out = remux_res?;
        let _ = crate::security::apply_mark_of_the_web(&out, Some(&task.url));
        Ok(out)
    }
}
