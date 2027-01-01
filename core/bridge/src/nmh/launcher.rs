use super::win_lock;
use crate::config;
use chrono::Utc;
use edm_ipc::AppReply;
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Ensure WebView2Loader.dll is co-located with the target executable.
/// Tauri/wry on Windows dynamically loads this DLL; without it, Windows PE loader
/// displays "System Error: The code execution cannot proceed because WebView2Loader.dll was not found."
fn ensure_webview2_loader(exe: &Path) {
    let parent = match exe.parent() {
        Some(p) => p,
        None => return,
    };
    let target_dll = parent.join("WebView2Loader.dll");
    if target_dll.exists() && target_dll.metadata().map(|m| m.len()).unwrap_or(0) > 1000 {
        return;
    }

    let mut candidate_sources = Vec::new();

    // 1. Check nested Tauri release bundle in exe's parent tree
    candidate_sources.push(parent.join(r"_up_\_up_\_up_\target\release\WebView2Loader.dll"));
    candidate_sources.push(parent.join(r"resources\WebView2Loader.dll"));
    candidate_sources.push(parent.join(r"resources\target\release\WebView2Loader.dll"));

    // 2. Check %LOCALAPPDATA%\EDM\_up_... and %LOCALAPPDATA%\EDM
    if let Ok(local) = env::var("LOCALAPPDATA") {
        candidate_sources.push(
            PathBuf::from(&local)
                .join("EDM")
                .join("_up_")
                .join("_up_")
                .join("_up_")
                .join("target")
                .join("release")
                .join("WebView2Loader.dll"),
        );
        candidate_sources.push(
            PathBuf::from(&local)
                .join("EDM")
                .join("resources")
                .join("WebView2Loader.dll"),
        );
        candidate_sources.push(PathBuf::from(&local).join("EDM").join("WebView2Loader.dll"));
    }

    // 3. Check current helper executable directory (canonical when running from target/release or install dir)
    if let Ok(cur_exe) = env::current_exe() {
        if let Some(cur_parent) = cur_exe.parent() {
            candidate_sources.push(cur_parent.join("WebView2Loader.dll"));
            candidate_sources.push(cur_parent.join(r"resources\WebView2Loader.dll"));
            candidate_sources
                .push(cur_parent.join(r"_up_\_up_\_up_\target\release\WebView2Loader.dll"));
        }
    }

    // 4. Check HKCU\Software\EDM InstallDir
    #[cfg(windows)]
    {
        use windows_registry::CURRENT_USER;
        if let Ok(key) = CURRENT_USER.open(r"Software\EDM") {
            if let Ok(idir) = key.get_string("InstallDir") {
                candidate_sources.push(PathBuf::from(&idir).join("WebView2Loader.dll"));
                candidate_sources.push(PathBuf::from(&idir).join(r"resources\WebView2Loader.dll"));
                candidate_sources.push(
                    PathBuf::from(&idir).join(r"_up_\_up_\_up_\target\release\WebView2Loader.dll"),
                );
            }
        }
    }

    for src in candidate_sources {
        if src != target_dll
            && src.exists()
            && src.metadata().map(|m| m.len()).unwrap_or(0) > 1000
            && fs::copy(&src, &target_dll).is_ok()
        {
            tracing::info!("Co-located WebView2Loader.dll to {}", target_dll.display());
            return;
        }
    }
}

pub fn find_edm_exe() -> Option<PathBuf> {
    let current_exe = env::current_exe().ok()?;
    let dir = current_exe.parent()?;

    let exe_names = ["edm-desktop-app.exe", "EDM.exe", "edm.exe"];

    // 1. Registry HKCU\Software\EDM (authoritative installation record)
    #[cfg(windows)]
    {
        use windows_registry::CURRENT_USER;
        if let Ok(key) = CURRENT_USER.open(r"Software\EDM") {
            // First check AppPath
            if let Ok(app_path) = key.get_string("AppPath") {
                let p = PathBuf::from(&app_path);
                if p.exists() && p.is_file() {
                    let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    if exe_names
                        .iter()
                        .any(|name| name.eq_ignore_ascii_case(fname))
                    {
                        ensure_webview2_loader(&p);
                        return Some(p);
                    }
                }
            }
            // Next check InstallDir
            if let Ok(install_dir) = key.get_string("InstallDir") {
                let idir = PathBuf::from(install_dir);
                for name in &exe_names {
                    let p = idir.join(name);
                    if p.exists() && p.is_file() {
                        ensure_webview2_loader(&p);
                        return Some(p);
                    }
                }
            }
        }
    }

    // 2. Same directory as current helper executable (canonical when edm-nmh is co-located)
    for name in &exe_names {
        let p = dir.join(name);
        if p.exists() && p.is_file() {
            ensure_webview2_loader(&p);
            return Some(p);
        }
    }

    // 3. Parent directory of current helper executable
    if let Some(parent) = dir.parent() {
        for name in &exe_names {
            let p = parent.join(name);
            if p.exists() && p.is_file() {
                ensure_webview2_loader(&p);
                return Some(p);
            }
        }
    }

    // 4. Standard Tauri user install locations (%LOCALAPPDATA%\EDM, %LOCALAPPDATA%\Programs\EDM)
    if let Ok(local_app_data) = env::var("LOCALAPPDATA") {
        let base = PathBuf::from(&local_app_data);
        let check_dirs = [base.join("EDM"), base.join("Programs").join("EDM")];
        for cdir in &check_dirs {
            for name in &exe_names {
                let p = cdir.join(name);
                if p.exists() && p.is_file() {
                    ensure_webview2_loader(&p);
                    return Some(p);
                }
            }
        }
    }

    // 5. Per-machine install (%ProgramFiles%\EDM, %ProgramFiles(x86)%\EDM)
    if let Ok(prog_files) = env::var("ProgramFiles") {
        let base = PathBuf::from(prog_files).join("EDM");
        for name in &exe_names {
            let p = base.join(name);
            if p.exists() && p.is_file() {
                ensure_webview2_loader(&p);
                return Some(p);
            }
        }
    }
    if let Ok(prog_files_x86) = env::var("ProgramFiles(x86)") {
        let base = PathBuf::from(prog_files_x86).join("EDM");
        for name in &exe_names {
            let p = base.join(name);
            if p.exists() && p.is_file() {
                ensure_webview2_loader(&p);
                return Some(p);
            }
        }
    }

    None
}

pub fn launch_detached(exe: &PathBuf, show_window: bool) -> Option<u32> {
    ensure_webview2_loader(exe);
    let dir = exe.parent().unwrap_or(exe.as_path());
    let arg = if show_window {
        "--show-window"
    } else {
        "--background"
    };

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x00000008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x00000200;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x01000000;

        // For GUI applications (Tauri / WebView2), do NOT pass CREATE_NO_WINDOW as it breaks
        // Chromium/WebView2 thread and message dispatch initialization. Include
        // CREATE_BREAKAWAY_FROM_JOB so Firefox's NMH Job Object does not kill EDM on host exit.
        let build_cmd = |flags: u32| {
            let mut cmd = std::process::Command::new(exe);
            cmd.arg(arg)
                .current_dir(dir)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .creation_flags(flags);
            cmd
        };

        let breakaway_flags =
            DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB;
        match build_cmd(breakaway_flags).spawn() {
            Ok(child) => {
                let pid = child.id();
                tracing::info!(
                    "Successfully spawned EDM desktop detached with job breakaway (PID: {}) at {}",
                    pid,
                    exe.display()
                );
                return Some(pid);
            }
            Err(e) => {
                tracing::warn!(
                    "Job-breakaway spawn of {} failed ({}). Retrying without breakaway...",
                    exe.display(),
                    e
                );
            }
        }

        let base_flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
        match build_cmd(base_flags).spawn() {
            Ok(child) => {
                let pid = child.id();
                tracing::info!(
                    "Successfully spawned EDM desktop detached (PID: {}) at {}",
                    pid,
                    exe.display()
                );
                return Some(pid);
            }
            Err(e) => {
                tracing::warn!(
                    "Direct detached spawn of {} failed: {}. Falling back to cmd start...",
                    exe.display(),
                    e
                );
            }
        }

        // Do not fall back to `cmd.exe /c start` because CRT quoting does not escape cmd metacharacters.
        tracing::error!("Failed to spawn EDM desktop directly at {}", exe.display());
        None
    }

    #[cfg(not(windows))]
    {
        let mut cmd = std::process::Command::new(exe);
        cmd.arg(arg)
            .current_dir(dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        match cmd.spawn() {
            Ok(child) => {
                let pid = child.id();
                tracing::info!("Spawned EDM desktop (PID: {})", pid);
                Some(pid)
            }
            Err(e) => {
                tracing::error!("Failed to spawn EDM desktop: {}", e);
                None
            }
        }
    }
}

pub fn terminate_stale_edm_instance(pid: Option<u32>) {
    #[cfg(windows)]
    if let Some(target_pid) = pid {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let pid_str = target_pid.to_string();
        let _ = std::process::Command::new("taskkill")
            .args(["/F", "/PID", &pid_str, "/T"])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    #[cfg(not(windows))]
    let _ = pid;
}

fn is_edm_token_probe_response(raw: &str) -> bool {
    let Some((status_line, _)) = raw.split_once("\r\n") else {
        return false;
    };
    let is_http = status_line.starts_with("HTTP/1.1 ") || status_line.starts_with("HTTP/1.0 ");
    if !is_http {
        return false;
    }
    let code = status_line.split_whitespace().nth(1);
    let body = raw.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or(raw);
    match code {
        Some("200") => body.contains("\"extension_id\"") && body.contains("\"token\""),
        Some("403") => body.contains("Forbidden Origin") || body.contains("Invalid Host Header"),
        _ => false,
    }
}

pub fn is_ws_server_ready() -> bool {
    use std::net::{SocketAddr, TcpStream};
    if let Ok(addr) = config::WS_ADDR.parse::<SocketAddr>() {
        if let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(400)) {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
            let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
            if stream
                .write_all(
                    b"GET /token HTTP/1.1\r\nHost: 127.0.0.1:14370\r\nConnection: close\r\n\r\n",
                )
                .is_err()
            {
                return false;
            }
            let mut buf = [0u8; 512];
            let mut total = 0usize;
            while total < buf.len() {
                match stream.read(&mut buf[total..]) {
                    Ok(0) => break,
                    Ok(n) => {
                        total += n;
                        let partial = String::from_utf8_lossy(&buf[..total]);
                        if is_edm_token_probe_response(&partial) {
                            return true;
                        }
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) =>
                    {
                        break;
                    }
                    Err(_) => return false,
                }
            }
            if total == 0 {
                return false;
            }
            let response = String::from_utf8_lossy(&buf[..total]);
            return is_edm_token_probe_response(&response);
        }
    }
    false
}

pub(super) fn get_last_wake_stats() -> (Option<String>, Option<String>, Option<u64>) {
    let p = config::app_data_dir().join("last_wake.json");
    if let Ok(content) = fs::read_to_string(&p) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) {
            let err = v
                .get("error")
                .and_then(|e| e.as_str())
                .map(|s| s.to_string());
            let ts = v
                .get("timestamp")
                .and_then(|t| t.as_str())
                .map(|s| s.to_string());
            let ms = v.get("time_to_ready_ms").and_then(|m| m.as_u64());
            return (err, ts, ms);
        }
    }
    (None, None, None)
}

fn record_wake_result(
    ok: bool,
    error: Option<&str>,
    time_to_ready_ms: Option<u64>,
    exe_path: Option<&PathBuf>,
) {
    let p = config::app_data_dir();
    let _ = fs::create_dir_all(&p);
    let target = p.join("last_wake.json");
    let payload = serde_json::json!({
        "timestamp": Utc::now().to_rfc3339(),
        "ok": ok,
        "error": error,
        "time_to_ready_ms": time_to_ready_ms,
        "exe_path": exe_path.map(|p| p.to_string_lossy().to_string())
    });
    if let Ok(json_str) = serde_json::to_string_pretty(&payload) {
        let _ = fs::write(&target, json_str);
    }
}

pub fn wake_desktop(show_window: bool) -> AppReply {
    let start = Instant::now();
    tracing::info!("Wake request received (show_window: {})", show_window);

    #[cfg(windows)]
    let _lock = win_lock::NamedLock::acquire(r"Local\EDM_Wake_Lock", 25000);

    if is_ws_server_ready() {
        tracing::info!(
            "WebSocket server is already ready (elapsed: {:?})",
            start.elapsed()
        );
        if show_window {
            if let Some(exe) = find_edm_exe() {
                launch_detached(&exe, true);
            }
        }
        let token = config::get_ws_token();
        record_wake_result(
            true,
            None,
            Some(start.elapsed().as_millis() as u64),
            find_edm_exe().as_ref(),
        );
        return AppReply::WakeResult {
            ok: true,
            status: "ready".into(),
            token,
            error: None,
        };
    }

    let exe = match find_edm_exe() {
        Some(p) => {
            tracing::info!(
                "Found EDM executable at {} (elapsed: {:?})",
                p.display(),
                start.elapsed()
            );
            p
        }
        None => {
            tracing::error!("EDM executable not found in any candidate or registry location!");
            record_wake_result(false, Some("EDM executable not found"), None, None);
            return AppReply::WakeResult {
                ok: false,
                status: "error".into(),
                token: None,
                error: Some("EDM executable not found".into()),
            };
        }
    };

    let launch_start = Instant::now();
    let mut child_pid = launch_detached(&exe, show_window);
    tracing::info!(
        "Launched detached process for {} in {:?}",
        exe.display(),
        launch_start.elapsed()
    );

    // Cold start allowance up to 20 seconds with zombie self-healing recovery
    let mut ready = false;
    let wake_start = Instant::now();
    let mut healed = false;
    while wake_start.elapsed() < Duration::from_secs(20) {
        if is_ws_server_ready() {
            ready = true;
            break;
        }
        // Do not kill the freshly spawned child_pid during slow cold starts; only terminate pre-existing zombies.
        if !healed && wake_start.elapsed() >= Duration::from_secs(4) {
            healed = true;
            if child_pid.is_none() {
                tracing::warn!(
                    "Port 14370 not ready after 4s with no active child; terminating stale EDM instance and re-launching..."
                );
                terminate_stale_edm_instance(None);
                std::thread::sleep(Duration::from_millis(400));
                child_pid = launch_detached(&exe, show_window);
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    if ready {
        let ready_ms = start.elapsed().as_millis() as u64;
        tracing::info!("EDM WebSocket port 14370 ready in {} ms", ready_ms);
        record_wake_result(true, None, Some(ready_ms), Some(&exe));
        let token = config::get_ws_token();
        AppReply::WakeResult {
            ok: true,
            status: "ready".into(),
            token,
            error: None,
        }
    } else {
        tracing::error!("Timeout (20s) waiting for EDM WebSocket server to initialize");
        record_wake_result(
            false,
            Some("Timeout waiting for EDM desktop to initialize"),
            None,
            Some(&exe),
        );
        AppReply::WakeResult {
            ok: false,
            status: "error".into(),
            token: None,
            error: Some("Timeout waiting for EDM desktop to initialize".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_edm_token_probe_response() {
        assert!(is_edm_token_probe_response(
            "HTTP/1.1 403 Forbidden\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nForbidden Origin"
        ));
        assert!(is_edm_token_probe_response(
            "HTTP/1.1 403 Forbidden\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nInvalid Host Header"
        ));
        assert!(is_edm_token_probe_response(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"token\":\"abc\",\"extension_id\":\"xyz\"}"
        ));
        assert!(!is_edm_token_probe_response(
            "HTTP/1.1 403 Forbidden\r\nContent-Type: text/plain\r\n\r\nnginx"
        ));
        assert!(!is_edm_token_probe_response(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n<h1>Other App</h1>"
        ));
        assert!(!is_edm_token_probe_response("SSH-2.0-OpenSSH_9.0"));
        assert!(!is_edm_token_probe_response(""));
    }
}
