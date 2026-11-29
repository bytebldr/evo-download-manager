//! aria2 Mirror & Metalink Feature Pack
//! Runs `aria2c` strictly as an isolated external child process over localhost JSON-RPC
//! (never linked in-process; GPL-2.0 compliant process boundary).

use crate::adaptive::{
    AccelerationMode, AdaptiveConfig, AdaptiveDownloadTask, AdaptiveEngine, AdaptiveTelemetry,
    TelemetryCallback, TransportProtocol, WorkerStatus, WorkerTelemetry,
};
use chrono::Utc;
use edm_ipc::DownloadState;
use edm_store::Store;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::process::Child;
use tokio::sync::Mutex;
use uuid::Uuid;

pub const ARIA2_VERSION_BADGE: &str = "1.37.0 (External GPL-2.0 Process)";
pub const ARIA2_MAX_CONNS_PER_SERVER: u32 = 16;
pub const ARIA2_LICENSE_NOTICE: &str = "aria2 is licensed under the GNU General Public License v2.0 (GPL-2.0). EDM invokes aria2c strictly as a separate external process over localhost JSON-RPC and does not link aria2 code.";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Aria2Status {
    pub gid: String,
    pub status: String,
    #[serde(rename = "totalLength", default)]
    pub total_length: String,
    #[serde(rename = "completedLength", default)]
    pub completed_length: String,
    #[serde(rename = "downloadSpeed", default)]
    pub download_speed: String,
    #[serde(default)]
    pub connections: String,
    #[serde(rename = "errorCode", default)]
    pub error_code: Option<String>,
    #[serde(rename = "errorMessage", default)]
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineComparisonReport {
    pub url: String,
    pub adaptive_mb_per_sec: f64,
    pub adaptive_elapsed_ms: u128,
    pub adaptive_connections: u32,
    pub aria2_mb_per_sec: f64,
    pub aria2_elapsed_ms: u128,
    pub aria2_connections: u32,
}

#[cfg(windows)]
struct WinJobGuard(isize);

#[cfg(windows)]
impl WinJobGuard {
    fn attach(child: &Child) -> Option<Self> {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job == 0 {
                return None;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const std::ffi::c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if ok == 0 {
                CloseHandle(job);
                return None;
            }
            let proc_handle = child.raw_handle()? as isize;
            if AssignProcessToJobObject(job, proc_handle) == 0 {
                CloseHandle(job);
                return None;
            }
            Some(Self(job))
        }
    }
}

#[cfg(windows)]
impl Drop for WinJobGuard {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }
}

pub struct Aria2Daemon {
    binary_path: PathBuf,
    session_file: PathBuf,
    port: u16,
    secret: String,
    child: Option<Child>,
    #[cfg(windows)]
    _job: Option<WinJobGuard>,
}

impl Aria2Daemon {
    pub fn new(binary_path: PathBuf, session_file: PathBuf) -> Self {
        Self {
            binary_path,
            session_file,
            port: 0,
            secret: Uuid::new_v4().to_string(),
            child: None,
            #[cfg(windows)]
            _job: None,
        }
    }

    pub fn rpc_endpoint(&self) -> String {
        format!("http://127.0.0.1:{}/jsonrpc", self.port)
    }

    pub fn secret(&self) -> &str {
        &self.secret
    }

    pub fn is_running(&mut self) -> bool {
        if let Some(ref mut ch) = self.child {
            matches!(ch.try_wait(), Ok(None))
        } else {
            false
        }
    }

    pub fn ensure_running(&mut self) -> Result<(), String> {
        if self.is_running() {
            return Ok(());
        }
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("Failed to bind ephemeral port for aria2c: {}", e))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("Failed to read ephemeral port: {}", e))?
            .port();
        drop(listener);

        let mut args = vec![
            "--enable-rpc=true".to_string(),
            "--rpc-listen-all=false".to_string(),
            format!("--rpc-listen-port={}", port),
            format!("--rpc-secret={}", self.secret),
            "--continue=true".to_string(),
            format!("--save-session={}", self.session_file.to_string_lossy()),
            format!("--max-connection-per-server={}", ARIA2_MAX_CONNS_PER_SERVER),
            "--file-allocation=none".to_string(),
        ];

        if self.session_file.exists() {
            args.push(format!(
                "--input-file={}",
                self.session_file.to_string_lossy()
            ));
        }

        let mut cmd = super::process::configure_hidden_command(&self.binary_path, &args);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        let child = cmd
            .spawn()
            .map_err(|e| format!("Failed to spawn aria2c ({:?}): {}", self.binary_path, e))?;

        #[cfg(windows)]
        {
            self._job = WinJobGuard::attach(&child);
        }

        self.port = port;
        self.child = Some(child);
        Ok(())
    }

    pub fn shutdown(&mut self) {
        if let Some(mut ch) = self.child.take() {
            let _ = ch.start_kill();
        }
        #[cfg(windows)]
        {
            self._job = None;
        }
    }
}

impl Drop for Aria2Daemon {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[derive(Clone)]
pub struct Aria2RpcClient {
    client: Client,
    endpoint: String,
    secret: String,
}

impl Aria2RpcClient {
    pub fn new(endpoint: String, secret: String) -> Self {
        let client = Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            client,
            endpoint,
            secret,
        }
    }

    async fn call<T: for<'de> Deserialize<'de>>(
        &self,
        method: &str,
        mut params: Vec<serde_json::Value>,
    ) -> Result<T, String> {
        let mut full_params = vec![serde_json::Value::String(format!("token:{}", self.secret))];
        full_params.append(&mut params);

        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": Uuid::new_v4().to_string(),
            "method": method,
            "params": full_params,
        });

        let resp = self
            .client
            .post(&self.endpoint)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string())
            .send()
            .await
            .map_err(|e| format!("aria2 RPC request failed ({}): {}", method, e))?;

        let text = resp
            .text()
            .await
            .map_err(|e| format!("aria2 RPC body read failed ({}): {}", method, e))?;
        let val: serde_json::Value = serde_json::from_str(&text)
            .map_err(|e| format!("aria2 RPC invalid JSON ({}): {}", method, e))?;

        if let Some(err) = val.get("error") {
            let msg = err
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("Unknown aria2 RPC error");
            return Err(format!("aria2 RPC error ({}): {}", method, msg));
        }

        serde_json::from_value(val["result"].clone())
            .map_err(|e| format!("aria2 RPC result decode failed ({}): {}", method, e))
    }

    pub async fn add_uri(
        &self,
        uris: &[String],
        options: serde_json::Value,
    ) -> Result<String, String> {
        self.call("aria2.addUri", vec![serde_json::json!(uris), options])
            .await
    }

    pub async fn tell_status(&self, gid: &str) -> Result<Aria2Status, String> {
        self.call("aria2.tellStatus", vec![serde_json::json!(gid)])
            .await
    }

    pub async fn pause(&self, gid: &str) -> Result<String, String> {
        self.call("aria2.pause", vec![serde_json::json!(gid)]).await
    }

    pub async fn unpause(&self, gid: &str) -> Result<String, String> {
        self.call("aria2.unpause", vec![serde_json::json!(gid)])
            .await
    }

    pub async fn remove(&self, gid: &str) -> Result<String, String> {
        self.call("aria2.remove", vec![serde_json::json!(gid)])
            .await
    }

    pub async fn change_global_option(&self, options: serde_json::Value) -> Result<String, String> {
        self.call("aria2.changeGlobalOption", vec![options]).await
    }
}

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
        let session_file = task.save_dir.join(".edm_aria2.session");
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
                    return Ok(task.save_dir.join(&task.filename));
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{extract::State, routing::post, Json, Router};
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn test_aria2_can_handle_routing_scores() {
        assert_eq!(
            Aria2Pack::can_handle("https://example.com/ubuntu.iso.metalink", 0),
            90
        );
        assert_eq!(
            Aria2Pack::can_handle("https://example.com/ubuntu.meta4", 0),
            90
        );
        assert_eq!(Aria2Pack::can_handle("https://example.com/file.bin", 2), 90);
        assert_eq!(Aria2Pack::can_handle("https://example.com/file.bin", 0), 10);
        assert_eq!(Aria2Pack::can_handle("magnet:?xt=urn:btih:abc", 0), 0);
    }

    #[test]
    fn test_aria2_state_and_error_mapping() {
        assert_eq!(
            Aria2Pack::map_aria2_state("active"),
            DownloadState::Downloading
        );
        assert_eq!(Aria2Pack::map_aria2_state("waiting"), DownloadState::Queued);
        assert_eq!(Aria2Pack::map_aria2_state("paused"), DownloadState::Paused);
        assert_eq!(
            Aria2Pack::map_aria2_state("complete"),
            DownloadState::Completed
        );
        assert_eq!(Aria2Pack::map_aria2_state("error"), DownloadState::Failed);

        assert!(Aria2Pack::translate_aria2_error(Some("9"), None).contains("disk space"));
        assert!(Aria2Pack::translate_aria2_error(Some("3"), None).contains("404"));
    }

    #[tokio::test]
    async fn test_aria2_rpc_client_mock_server() {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_clone = calls.clone();

        let app =
            Router::new()
                .route(
                    "/jsonrpc",
                    post(
                        move |State(c): State<Arc<AtomicUsize>>,
                              Json(req): Json<serde_json::Value>| async move {
                            c.fetch_add(1, Ordering::Relaxed);
                            let method = req["method"].as_str().unwrap_or("");
                            let result = match method {
                                "aria2.addUri" => serde_json::json!("2089b05ecca3d829"),
                                "aria2.tellStatus" => serde_json::json!({
                                    "gid": "2089b05ecca3d829",
                                    "status": "complete",
                                    "totalLength": "1048576",
                                    "completedLength": "1048576",
                                    "downloadSpeed": "524288",
                                    "connections": "8"
                                }),
                                _ => serde_json::json!("OK"),
                            };
                            Json(serde_json::json!({
                                "jsonrpc": "2.0",
                                "id": req["id"],
                                "result": result
                            }))
                        },
                    ),
                )
                .with_state(calls_clone);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let rpc = Aria2RpcClient::new(format!("http://{}/jsonrpc", addr), "test-secret".into());
        let gid = rpc
            .add_uri(
                &[
                    "https://mirror1.example/a.iso".into(),
                    "https://mirror2.example/a.iso".into(),
                ],
                serde_json::json!({"max-connection-per-server": "16"}),
            )
            .await
            .unwrap();
        assert_eq!(gid, "2089b05ecca3d829");

        let st = rpc.tell_status(&gid).await.unwrap();
        assert_eq!(st.status, "complete");
        assert_eq!(st.connections, "8");
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        srv.abort();
    }
}
