use super::{Aria2Daemon, Aria2RpcClient, EngineComparisonReport, ARIA2_MAX_CONNS_PER_SERVER};
use crate::adaptive::{
    AccelerationMode, AdaptiveConfig, AdaptiveDownloadTask, AdaptiveEngine, AdaptiveTelemetry,
    TelemetryCallback, TransportProtocol, WorkerStatus, WorkerTelemetry,
};
use chrono::Utc;
use edm_ipc::DownloadState;
use edm_store::Store;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use uuid::Uuid;

pub struct Aria2Pack;

impl Aria2Pack {
    /// Priority score for routing:
    /// - High (90) for `.meta4` / `.metalink` or multiple mirror URLs
    /// - Low (10) for a single HTTP/HTTPS URL (keeps core AdaptiveEngine as default)
    /// - 0 for unsupported schemes
    pub fn can_handle(url: &str, mirror_count: usize) -> u8 {
        let lower = url.trim().to_ascii_lowercase();
        let clean = lower.split('?').next().unwrap_or("");
        if clean.ends_with(".meta4") || clean.ends_with(".metalink") || mirror_count > 0 {
            return 90;
        }
        if lower.starts_with("http://") || lower.starts_with("https://") {
            return 10;
        }
        0
    }

    pub fn map_aria2_state(status: &str) -> DownloadState {
        match status {
            "active" => DownloadState::Downloading,
            "waiting" => DownloadState::Queued,
            "paused" => DownloadState::Paused,
            "complete" => DownloadState::Completed,
            "error" => DownloadState::Failed,
            "removed" => DownloadState::Paused,
            _ => DownloadState::Queued,
        }
    }

    pub fn translate_aria2_error(code: Option<&str>, msg: Option<&str>) -> String {
        let detail = msg.unwrap_or("Unknown error");
        match code.unwrap_or("") {
            "1" => format!("aria2 unknown error: {}", detail),
            "2" => "aria2 connection timed out".to_string(),
            "3" => "aria2 resource not found (404)".to_string(),
            "4" => "aria2 saw too many resource-not-found errors".to_string(),
            "9" => "aria2 insufficient disk space".to_string(),
            "12" => "aria2 duplicate download already in progress".to_string(),
            "22" => format!("aria2 HTTP server error: {}", detail),
            "24" => "aria2 HTTP authorization failed".to_string(),
            other if !other.is_empty() => format!("aria2 error ({}): {}", other, detail),
            _ => detail.to_string(),
        }
    }

    pub fn verify_binary_sha256(path: &Path, expected_hex: &str) -> Result<bool, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("Failed to read {:?}: {}", path, e))?;
        let digest = Sha256::digest(&bytes);
        let got = hex::encode(digest);
        Ok(got.eq_ignore_ascii_case(expected_hex.trim()))
    }

    pub fn find_aria2c_binary() -> Option<PathBuf> {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let candidate = dir.join(if cfg!(windows) {
                    "aria2c.exe"
                } else {
                    "aria2c"
                });
                if candidate.exists() {
                    return Some(candidate);
                }
            }
        }
        let name = if cfg!(windows) {
            "aria2c.exe"
        } else {
            "aria2c"
        };
        if let Ok(path_var) = std::env::var("PATH") {
            for entry in std::env::split_paths(&path_var) {
                let cand = entry.join(name);
                if cand.exists() {
                    return Some(cand);
                }
            }
        }
        None
    }

    pub async fn execute(
        task: AdaptiveDownloadTask,
        store: Option<Store>,
        telemetry_cb: Option<TelemetryCallback>,
    ) -> Result<PathBuf, String> {
        let bin = Self::find_aria2c_binary().ok_or_else(|| {
            "aria2c binary not found in application directory or PATH".to_string()
        })?;
        let session_file = task
            .save_dir
            .join(format!(".edm_aria2_{}.session", task.id));
        let daemon = Arc::new(Mutex::new(Aria2Daemon::new(bin, session_file)));
        let (endpoint, secret) = {
            let mut guard = daemon.lock().await;
            guard.ensure_running()?;
            (guard.rpc_endpoint(), guard.secret().to_string())
        };

        // Brief wait for RPC socket readiness
        tokio::time::sleep(Duration::from_millis(250)).await;
        let rpc = Aria2RpcClient::new(endpoint, secret);

        let mut uris = vec![task.url.clone()];
        for m in &task.mirror_urls {
            if !m.trim().is_empty() {
                uris.push(m.clone());
            }
        }

        let mut headers = Vec::new();
        if let Some(ref c) = task.cookies {
            if !c.contains('\r') && !c.contains('\n') {
                headers.push(format!("Cookie: {}", c));
            }
        }
        if let Some(ref r) = task.referer {
            if !r.contains('\r') && !r.contains('\n') {
                headers.push(format!("Referer: {}", r));
            }
        }
        if let Some(ref ua) = task.user_agent {
            if !ua.contains('\r') && !ua.contains('\n') {
                headers.push(format!("User-Agent: {}", ua));
            }
        }

        let max_conns = task
            .config
            .max_connections
            .clamp(1, ARIA2_MAX_CONNS_PER_SERVER);
        let mut opts = serde_json::json!({
            "dir": task.save_dir.to_string_lossy(),
            "out": task.filename,
            "max-connection-per-server": max_conns.to_string(),
            "split": max_conns.to_string(),
        });
        if !headers.is_empty() {
            opts["header"] = serde_json::json!(headers);
        }

        let gid = rpc.add_uri(&uris, opts).await?;
        if let Some(ref s) = store {
            let _ = s.set_aria2_gid(task.id, &gid);
        }

        loop {
            if task.cancelled.load(Ordering::Relaxed) {
                let _ = rpc.pause(&gid).await;
                return Err("Download paused/cancelled by user".to_string());
            }

            let st = rpc.tell_status(&gid).await?;
            let total: u64 = st.total_length.parse().unwrap_or(0);
            let done: u64 = st.completed_length.parse().unwrap_or(0);
            let speed_bytes: u64 = st.download_speed.parse().unwrap_or(0);
            let conns: u32 = st.connections.parse().unwrap_or(1);

            if let Some(ref cb) = telemetry_cb {
                let pct = if total > 0 {
                    ((done as f64 / total as f64) * 100.0).min(100.0)
                } else {
                    0.0
                };
                cb(AdaptiveTelemetry {
                    download_id: task.id.to_string(),
                    total_bytes: if total > 0 { Some(total) } else { None },
                    downloaded_bytes: done,
                    progress_pct: pct,
                    instant_throughput_bps: speed_bytes * 8,
                    rolling_throughput_bps: speed_bytes * 8,
                    aggregate_goodput_bytes_per_sec: speed_bytes,
                    active_connections: conns,
                    open_workers: conns,
                    active_workers: conns,
                    efficiency: if conns > 0 { 1.0 } else { 0.0 },
                    target_connections: conns,
                    live_workers: conns,
                    max_allowed_connections: ARIA2_MAX_CONNS_PER_SERVER,
                    mode: AccelerationMode::Stable,
                    decision_reason: format!("aria2 RPC ({}) gid={}", st.status, gid),
                    workers: vec![WorkerTelemetry {
                        idx: 0,
                        start: 0,
                        end: total.saturating_sub(1),
                        pos: done,
                        bytes_downloaded: done,
                        speed_bps: speed_bytes * 8,
                        bytes_per_sec: speed_bytes,
                        status: if st.status == "complete" {
                            WorkerStatus::Completed
                        } else {
                            WorkerStatus::Downloading
                        },
                        ..Default::default()
                    }],
                    updated_at: Utc::now(),
                    negotiated_protocol: TransportProtocol::Http1.as_str().to_string(),
                    ..Default::default()
                });
            }

            match Self::map_aria2_state(&st.status) {
                DownloadState::Completed => {
                    let safe_name = crate::sanitizer::Sanitizer::sanitize_filename(&task.filename);
                    let out = task.save_dir.join(safe_name);
                    let _ = crate::security::apply_mark_of_the_web(&out, Some(&task.url));
                    return Ok(out);
                }
                DownloadState::Failed => {
                    return Err(Self::translate_aria2_error(
                        st.error_code.as_deref(),
                        st.error_message.as_deref(),
                    ));
                }
                _ => {}
            }

            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    /// Side-by-side benchmark comparing EDM's AdaptiveEngine against Aria2Pack on the same URL.
    pub async fn compare_engines(
        url: &str,
        save_dir: &Path,
        store: Store,
    ) -> Result<EngineComparisonReport, String> {
        let adaptive_engine = AdaptiveEngine::new(store.clone());
        let t0 = Instant::now();
        let adaptive_conns = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let ac_cb = adaptive_conns.clone();
        let adaptive_path = adaptive_engine
            .download(
                AdaptiveDownloadTask {
                    id: Uuid::new_v4(),
                    url: url.to_string(),
                    filename: "compare_adaptive.bin".to_string(),
                    save_dir: save_dir.to_path_buf(),
                    config: AdaptiveConfig::default(),
                    ..Default::default()
                },
                Some(Arc::new(move |t| {
                    ac_cb.store(t.active_connections, Ordering::Relaxed);
                })),
            )
            .await?;
        let adaptive_elapsed = t0.elapsed();
        let size = std::fs::metadata(&adaptive_path)
            .map(|m| m.len())
            .unwrap_or(0);
        let adaptive_mbps =
            (size as f64 / (1024.0 * 1024.0)) / adaptive_elapsed.as_secs_f64().max(0.001);

        let t1 = Instant::now();
        let aria2_conns = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let a2_cb = aria2_conns.clone();
        let _aria2_path = Self::execute(
            AdaptiveDownloadTask {
                id: Uuid::new_v4(),
                url: url.to_string(),
                filename: "compare_aria2.bin".to_string(),
                save_dir: save_dir.to_path_buf(),
                config: AdaptiveConfig {
                    max_connections: ARIA2_MAX_CONNS_PER_SERVER,
                    ..Default::default()
                },
                ..Default::default()
            },
            Some(store),
            Some(Arc::new(move |t| {
                a2_cb.store(t.active_connections, Ordering::Relaxed);
            })),
        )
        .await?;
        let aria2_elapsed = t1.elapsed();
        let aria2_mbps = (size as f64 / (1024.0 * 1024.0)) / aria2_elapsed.as_secs_f64().max(0.001);

        Ok(EngineComparisonReport {
            url: url.to_string(),
            adaptive_mb_per_sec: adaptive_mbps,
            adaptive_elapsed_ms: adaptive_elapsed.as_millis(),
            adaptive_connections: adaptive_conns.load(Ordering::Relaxed),
            aria2_mb_per_sec: aria2_mbps,
            aria2_elapsed_ms: aria2_elapsed.as_millis(),
            aria2_connections: aria2_conns.load(Ordering::Relaxed),
        })
    }
}

