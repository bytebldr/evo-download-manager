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
            "removed" => DownloadState::Cancelled,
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

    pub fn detect_version() -> Option<String> {
        let bin = Self::find_aria2c_binary()?;
        let mut cmd = std::process::Command::new(&bin);
        cmd.arg("--version")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let output = cmd.output().ok()?;
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let first = text.lines().next()?.trim();
        let ver = first
            .strip_prefix("aria2 version ")
            .unwrap_or(first)
            .split_whitespace()
            .next()?;
        if ver.is_empty() {
            None
        } else {
            Some(ver.to_string())
        }
    }

    pub fn detect_version_cached() -> Option<String> {
        type VersionCache = (PathBuf, Option<std::time::SystemTime>, Option<String>);
        static CACHE: std::sync::OnceLock<std::sync::Mutex<Option<VersionCache>>> =
            std::sync::OnceLock::new();
        let bin = Self::find_aria2c_binary()?;
        let mtime = std::fs::metadata(&bin).ok().and_then(|m| m.modified().ok());
        let lock = CACHE.get_or_init(|| std::sync::Mutex::new(None));
        if let Ok(guard) = lock.lock() {
            if let Some((ref cached_bin, cached_mtime, ref ver)) = *guard {
                if cached_bin == &bin && cached_mtime == mtime {
                    return ver.clone();
                }
            }
        }
        let detected = Self::detect_version();
        if let Ok(mut guard) = lock.lock() {
            *guard = Some((bin, mtime, detected.clone()));
        }
        detected
    }

    /// Filter mirrors so origin `Cookie`/`Referer` headers are never leaked across origins.
    pub(crate) fn filter_mirrors_for_auth(
        primary_url: &str,
        mirror_urls: &[String],
        has_origin_auth: bool,
    ) -> Vec<String> {
        let mut uris = vec![primary_url.to_string()];
        for m in mirror_urls {
            let trimmed = m.trim();
            if trimmed.is_empty() || trimmed == primary_url {
                continue;
            }
            if has_origin_auth && !crate::packs::executor::is_same_origin(primary_url, trimmed) {
                tracing::warn!(
                    "Omitting cross-origin aria2 mirror {} because Cookie/Referer headers are set",
                    crate::observability::redact_secrets(trimmed)
                );
                continue;
            }
            uris.push(trimmed.to_string());
        }
        uris
    }

    fn base64_encode(input: &[u8]) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
        for chunk in input.chunks(3) {
            let b0 = chunk[0] as u32;
            let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
            let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
            let triple = (b0 << 16) | (b1 << 8) | b2;
            out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
            out.push(if chunk.len() > 1 {
                TABLE[((triple >> 6) & 0x3f) as usize] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                TABLE[(triple & 0x3f) as usize] as char
            } else {
                '='
            });
        }
        out
    }

    async fn load_metalink_bytes(task: &AdaptiveDownloadTask) -> Result<Vec<u8>, String> {
        const MAX_METALINK_BYTES: usize = 4 * 1024 * 1024;
        let trimmed = task.url.trim();
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(20))
                .dns_resolver(Arc::new(crate::security::SafeDnsResolver {
                    allow_loopback: false,
                }))
                .redirect(reqwest::redirect::Policy::custom(|attempt| {
                    if attempt.previous().len() >= 10 {
                        return attempt.error("Too many redirects");
                    }
                    let next = attempt.url();
                    if next.scheme() != "http" && next.scheme() != "https" {
                        return attempt.error("Blocked non-HTTP Metalink redirect");
                    }
                    if let Some(prev) = attempt.previous().last() {
                        if let Err(msg) =
                            crate::security::validate_redirect_target(prev, next, false)
                        {
                            return attempt.error(msg);
                        }
                    }
                    attempt.follow()
                }))
                .build()
                .map_err(|e| format!("Failed to build HTTP client for Metalink fetch: {}", e))?;
            let mut req = client.get(trimmed);
            if let Some(ref ua) = task.user_agent {
                if !ua.contains(['\r', '\n', '\0']) {
                    req = req.header("User-Agent", ua);
                }
            }
            if let Some(ref c) = task.cookies {
                if !c.contains(['\r', '\n', '\0']) {
                    req = req.header("Cookie", c);
                }
            }
            if let Some(ref r) = task.referer {
                if !r.contains(['\r', '\n', '\0']) {
                    req = req.header("Referer", r);
                }
            }
            let resp = req
                .send()
                .await
                .map_err(|e| format!("Failed to fetch Metalink manifest: {}", e))?;
            if !resp.status().is_success() {
                return Err(format!("Metalink fetch returned HTTP {}", resp.status()));
            }
            if let Ok(base) = url::Url::parse(trimmed) {
                crate::security::validate_redirect_target(&base, resp.url(), false)?;
            }
            crate::packs::executor::read_bytes_bounded(resp, MAX_METALINK_BYTES, "Metalink").await
        } else {
            let path = if trimmed.starts_with("file://") {
                url::Url::parse(trimmed)
                    .ok()
                    .and_then(|u| u.to_file_path().ok())
                    .ok_or_else(|| "Invalid Metalink file:// URL".to_string())?
            } else {
                PathBuf::from(trimmed)
            };
            let meta = tokio::fs::metadata(&path)
                .await
                .map_err(|e| format!("Failed to stat Metalink file {:?}: {}", path, e))?;
            if meta.len() > MAX_METALINK_BYTES as u64 {
                return Err("Metalink file exceeded 4 MiB limit".into());
            }
            tokio::fs::read(&path)
                .await
                .map_err(|e| format!("Failed to read Metalink file {:?}: {}", path, e))
        }
    }

    pub async fn execute(
        task: AdaptiveDownloadTask,
        store: Option<Store>,
        telemetry_cb: Option<TelemetryCallback>,
    ) -> Result<PathBuf, String> {
        let bin = Self::find_aria2c_binary().ok_or_else(|| {
            "aria2c binary not found in application directory or PATH".to_string()
        })?;
        let safe_name = crate::sanitizer::Sanitizer::sanitize_filename(&task.filename);
        let session_file = task
            .save_dir
            .join(format!(".edm_aria2_{}.session", task.id));
        let daemon = Arc::new(Mutex::new(Aria2Daemon::new(bin, session_file.clone())));
        let (endpoint, secret) = {
            let mut guard = daemon.lock().await;
            guard.ensure_running()?;
            (guard.rpc_endpoint(), guard.secret().to_string())
        };

        let rpc = Aria2RpcClient::new(endpoint, secret);

        // Poll aria2.getVersion for RPC readiness instead of a blind sleep.
        let ready_deadline = Instant::now() + Duration::from_secs(5);
        let mut rpc_ready = false;
        while Instant::now() < ready_deadline {
            if task.cancelled.load(Ordering::Relaxed) {
                daemon.lock().await.shutdown_graceful(&rpc).await;
                let _ = std::fs::remove_file(&session_file);
                return Err("Download paused/cancelled by user".to_string());
            }
            if !daemon.lock().await.is_running() {
                daemon.lock().await.shutdown();
                let _ = std::fs::remove_file(&session_file);
                return Err("aria2c exited before RPC became ready".to_string());
            }
            if rpc.get_version().await.is_ok() {
                rpc_ready = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        // Delete temp secret conf as soon as startup/readiness concludes.
        daemon.lock().await.cleanup_secret_conf();
        if !rpc_ready {
            daemon.lock().await.shutdown();
            let _ = std::fs::remove_file(&session_file);
            return Err("Timed out waiting for aria2c JSON-RPC readiness".to_string());
        }

        let clean_path = task
            .url
            .trim()
            .split('?')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let is_metalink = clean_path.ends_with(".meta4") || clean_path.ends_with(".metalink");

        let has_origin_auth = task
            .cookies
            .as_deref()
            .is_some_and(|c| !c.trim().is_empty())
            || task
                .referer
                .as_deref()
                .is_some_and(|r| !r.trim().is_empty());

        let mut headers = Vec::new();
        if let Some(ref c) = task.cookies {
            if !c.contains(['\r', '\n', '\0']) {
                headers.push(format!("Cookie: {}", c));
            }
        }
        if let Some(ref r) = task.referer {
            if !r.contains(['\r', '\n', '\0']) {
                headers.push(format!("Referer: {}", r));
            }
        }
        if let Some(ref ua) = task.user_agent {
            if !ua.contains(['\r', '\n', '\0']) {
                headers.push(format!("User-Agent: {}", ua));
            }
        }

        let max_conns = task
            .config
            .max_connections
            .clamp(1, ARIA2_MAX_CONNS_PER_SERVER);
        let mut opts = serde_json::json!({
            "dir": task.save_dir.to_string_lossy(),
            "max-connection-per-server": max_conns.to_string(),
            "split": max_conns.to_string(),
        });
        if !is_metalink {
            opts["out"] = serde_json::json!(safe_name);
        }
        if !headers.is_empty() && !is_metalink {
            opts["header"] = serde_json::json!(headers);
        }

        let gid_res = if is_metalink {
            match Self::load_metalink_bytes(&task).await {
                Ok(bytes) => {
                    let b64 = Self::base64_encode(&bytes);
                    rpc.add_metalink(&b64, opts).await.and_then(|gids| {
                        gids.into_iter()
                            .next()
                            .ok_or_else(|| "aria2.addMetalink returned no GID".to_string())
                    })
                }
                Err(e) => Err(e),
            }
        } else {
            let uris = Self::filter_mirrors_for_auth(&task.url, &task.mirror_urls, has_origin_auth);
            rpc.add_uri(&uris, opts).await
        };

        let gid = match gid_res {
            Ok(g) => g,
            Err(e) => {
                daemon.lock().await.shutdown_graceful(&rpc).await;
                let _ = std::fs::remove_file(&session_file);
                return Err(e);
            }
        };
        if let Some(ref s) = store {
            let _ = s.set_aria2_gid(task.id, &gid);
        }

        let result: Result<PathBuf, String> = loop {
            if task.cancelled.load(Ordering::Relaxed) {
                let _ = rpc.pause(&gid).await;
                let _ = rpc.save_session().await;
                break Err("Download paused/cancelled by user".to_string());
            }

            let st = match rpc.tell_status(&gid).await {
                Ok(s) => s,
                Err(e) => break Err(e),
            };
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
                    let out = task.save_dir.join(&safe_name);
                    let _ = crate::security::apply_mark_of_the_web(&out, Some(&task.url));
                    break Ok(out);
                }
                DownloadState::Failed => {
                    break Err(Self::translate_aria2_error(
                        st.error_code.as_deref(),
                        st.error_message.as_deref(),
                    ));
                }
                DownloadState::Cancelled => {
                    break Err("aria2 download was removed".to_string());
                }
                _ => {}
            }

            tokio::time::sleep(Duration::from_secs(1)).await;
        };

        daemon.lock().await.shutdown_graceful(&rpc).await;
        // Remove ephemeral per-task session file once completed/failed; keep only on pause/cancel.
        if !task.cancelled.load(Ordering::Relaxed) {
            let _ = std::fs::remove_file(&session_file);
        }
        result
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
