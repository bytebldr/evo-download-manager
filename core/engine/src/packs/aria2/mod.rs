//! aria2 Mirror & Metalink Feature Pack
//! Runs `aria2c` strictly as an isolated external child process over localhost JSON-RPC
//! (never linked in-process; GPL-2.0 compliant process boundary).

mod pack;
pub use pack::Aria2Pack;

use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Child;
use uuid::Uuid;

pub const ARIA2_VERSION_BADGE: &str = "Auto-detected (External GPL-2.0 Process)";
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Aria2VersionInfo {
    pub version: String,
    #[serde(rename = "enabledFeatures", default)]
    pub enabled_features: Vec<String>,
}

pub struct Aria2Daemon {
    binary_path: PathBuf,
    session_file: PathBuf,
    conf_file: Option<PathBuf>,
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
            conf_file: None,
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

    fn write_secret_conf(&self) -> Result<PathBuf, String> {
        if self.secret.contains(['\r', '\n', '\0']) {
            return Err("Refusing to write aria2 rpc-secret containing control characters".into());
        }
        let dir = self
            .session_file
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Failed to create aria2 conf dir {:?}: {}", dir, e))?;
        let conf_path = dir.join(format!(".edm_aria2_{}.conf", Uuid::new_v4()));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        use std::io::Write;
        let mut file = opts
            .open(&conf_path)
            .map_err(|e| format!("Failed to create aria2 secret conf: {}", e))?;
        writeln!(file, "rpc-secret={}", self.secret)
            .map_err(|e| format!("Failed to write aria2 secret conf: {}", e))?;
        Ok(conf_path)
    }

    pub fn cleanup_secret_conf(&mut self) {
        if let Some(path) = self.conf_file.take() {
            let _ = std::fs::remove_file(path);
        }
    }

    pub fn ensure_running(&mut self) -> Result<(), String> {
        if self.is_running() {
            return Ok(());
        }
        self.cleanup_secret_conf();
        let conf_path = self.write_secret_conf()?;

        // Windows aria2c lacks listener fd inheritance or stdout port reporting, so retry ephemeral
        // port binding on immediate spawn/exit races.
        let mut last_err = String::new();
        for _attempt in 0..3 {
            let listener = TcpListener::bind("127.0.0.1:0")
                .map_err(|e| format!("Failed to bind ephemeral port for aria2c: {}", e))?;
            let port = listener
                .local_addr()
                .map_err(|e| format!("Failed to read ephemeral port: {}", e))?
                .port();
            drop(listener);

            let mut args = vec![
                format!("--conf-path={}", conf_path.to_string_lossy()),
                "--enable-rpc=true".to_string(),
                "--rpc-listen-all=false".to_string(),
                format!("--rpc-listen-port={}", port),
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

            match cmd.spawn() {
                Ok(mut child) => {
                    if let Ok(Some(status)) = child.try_wait() {
                        last_err = format!("aria2c exited immediately with status {}", status);
                        continue;
                    }
                    #[cfg(windows)]
                    {
                        self._job = WinJobGuard::attach(&child);
                    }
                    self.port = port;
                    self.conf_file = Some(conf_path);
                    self.child = Some(child);
                    return Ok(());
                }
                Err(e) => {
                    last_err = format!("Failed to spawn aria2c ({:?}): {}", self.binary_path, e);
                }
            }
        }
        let _ = std::fs::remove_file(&conf_path);
        Err(last_err)
    }

    pub async fn shutdown_graceful(&mut self, rpc: &Aria2RpcClient) {
        if self.is_running() && self.port != 0 {
            let _ = rpc.save_session().await;
            let _ = rpc.shutdown().await;
            if let Some(ref mut ch) = self.child {
                let _ = tokio::time::timeout(Duration::from_secs(2), ch.wait()).await;
            }
        }
        self.shutdown();
    }

    pub fn shutdown(&mut self) {
        if let Some(mut ch) = self.child.take() {
            let _ = ch.start_kill();
        }
        self.cleanup_secret_conf();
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

    pub async fn get_version(&self) -> Result<Aria2VersionInfo, String> {
        self.call("aria2.getVersion", Vec::new()).await
    }

    pub async fn add_uri(
        &self,
        uris: &[String],
        options: serde_json::Value,
    ) -> Result<String, String> {
        self.call("aria2.addUri", vec![serde_json::json!(uris), options])
            .await
    }

    pub async fn add_metalink(
        &self,
        metalink_base64: &str,
        options: serde_json::Value,
    ) -> Result<Vec<String>, String> {
        self.call(
            "aria2.addMetalink",
            vec![serde_json::json!(metalink_base64), options],
        )
        .await
    }

    pub async fn save_session(&self) -> Result<String, String> {
        self.call("aria2.saveSession", Vec::new()).await
    }

    pub async fn shutdown(&self) -> Result<String, String> {
        self.call("aria2.shutdown", Vec::new()).await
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

#[cfg(test)]
mod tests;
