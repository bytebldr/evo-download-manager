//! On-demand post-download Mark of the Web and antivirus scanning.
//! Designed for zero idle memory overhead: nothing stays resident when no scan is running.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use edm_store::Store;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::ws_server::WsManager;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AntivirusProduct {
    pub name: String,
    pub is_defender: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanMode {
    Off,
    MotwOnly,
    Auto,
    Defender,
}

impl ScanMode {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("off") | Some("none") => Self::Off,
            Some("auto") => Self::Auto,
            Some("defender") => Self::Defender,
            _ => Self::MotwOnly,
        }
    }
}

/// Bit 0x1000 of Windows Security Center `productState` indicates the AV engine is enabled.
fn is_av_product_enabled(product_state: u32) -> bool {
    (product_state & 0x1000) != 0
}

fn is_defender_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("windows defender") || lower.contains("microsoft defender")
}

/// Maps `MpCmdRun.exe` exit status + file existence to a fail-closed scan status.
/// Never returns "clean" on error, missing binary, or timeout.
pub fn classify_mpcmdrun_result(exit_code: Option<i32>, file_exists: bool) -> &'static str {
    match exit_code {
        Some(0) if file_exists => "clean",
        Some(2) if !file_exists => "quarantined",
        Some(2) => "threat_detected",
        _ => "not_scanned",
    }
}

/// On-demand detection of registered antivirus products via Windows Security Center (`root/SecurityCenter2`).
/// Never polled in the background to keep idle memory at zero.
pub async fn detect_antivirus_products_internal() -> Vec<AntivirusProduct> {
    #[cfg(windows)]
    {
        let res = tokio::time::timeout(
            Duration::from_secs(5),
            tokio::task::spawn_blocking(|| {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x08000000;
                let script = "Get-CimInstance -Namespace root/SecurityCenter2 -ClassName AntiVirusProduct -ErrorAction SilentlyContinue | Select-Object displayName,productState | ConvertTo-Json -Compress";
                let out = std::process::Command::new("powershell")
                    .args(["-NoProfile", "-NonInteractive", "-Command", script])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
                    .ok()?;
                if !out.status.success() {
                    return None;
                }
                let text = String::from_utf8_lossy(&out.stdout);
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    return None;
                }
                let val: serde_json::Value = serde_json::from_str(trimmed).ok()?;
                let items = match val {
                    serde_json::Value::Array(arr) => arr,
                    obj @ serde_json::Value::Object(_) => vec![obj],
                    _ => Vec::new(),
                };
                let mut products = Vec::new();
                for item in items {
                    let Some(name) = item.get("displayName").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let state = item
                        .get("productState")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u32;
                    products.push(AntivirusProduct {
                        name: name.to_string(),
                        is_defender: is_defender_name(name),
                        enabled: is_av_product_enabled(state),
                    });
                }
                Some(products)
            }),
        )
        .await;
        res.ok().and_then(|r| r.ok()).flatten().unwrap_or_default()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Parses a numeric dot-separated Defender platform version directory name (e.g. `4.18.26020.1`).
#[cfg(any(windows, test))]
fn parse_platform_version(name: &str) -> Vec<u64> {
    name.split('.')
        .map(|part| part.parse::<u64>().unwrap_or(0))
        .collect()
}

#[cfg(windows)]
fn locate_mpcmdrun() -> Option<PathBuf> {
    if let Ok(program_data) = std::env::var("ProgramData") {
        let platform_dir = PathBuf::from(program_data)
            .join("Microsoft")
            .join("Windows Defender")
            .join("Platform");
        if let Ok(entries) = std::fs::read_dir(&platform_dir) {
            let mut candidates: Vec<(Vec<u64>, PathBuf)> = entries
                .flatten()
                .filter_map(|e| {
                    let exe = e.path().join("MpCmdRun.exe");
                    if !exe.exists() {
                        return None;
                    }
                    let ver = parse_platform_version(&e.file_name().to_string_lossy());
                    Some((ver, exe))
                })
                .collect();
            candidates.sort_by(|a, b| a.0.cmp(&b.0));
            if let Some((_, latest)) = candidates.pop() {
                return Some(latest);
            }
        }
    }
    if let Ok(program_files) = std::env::var("ProgramFiles") {
        let p = PathBuf::from(program_files)
            .join("Windows Defender")
            .join("MpCmdRun.exe");
        if p.exists() {
            return Some(p);
        }
    }
    None
}

async fn run_defender_scan(file_path: &Path) -> &'static str {
    #[cfg(windows)]
    {
        let Some(mpcmdrun) = locate_mpcmdrun() else {
            return "not_scanned";
        };
        let path_owned = file_path.to_path_buf();
        let mut cmd = tokio::process::Command::new(mpcmdrun);
        cmd.arg("-Scan")
            .arg("-ScanType")
            .arg("3")
            .arg("-File")
            .arg(&path_owned)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(0x08000000); // CREATE_NO_WINDOW

        let status = match tokio::time::timeout(Duration::from_secs(120), cmd.status()).await {
            Ok(Ok(s)) => s.code(),
            _ => return "not_scanned",
        };
        classify_mpcmdrun_result(status, path_owned.exists())
    }
    #[cfg(not(windows))]
    {
        let _ = file_path;
        "not_scanned"
    }
}

/// Applies Mark of the Web (unless `mode == Off`) and spawns a short-lived scan task when enabled.
/// Exits immediately after updating SQLite + WebSocket so idle memory stays unchanged.
pub fn spawn_post_download_scan(
    id: Uuid,
    ws_id: String,
    full_path: PathBuf,
    url: String,
    store: Store,
    ws_mgr: Arc<WsManager>,
) {
    let raw_mode = store
        .get_setting("app_settings")
        .ok()
        .flatten()
        .and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok())
        .and_then(|v| {
            v.get("security")
                .and_then(|s| s.get("scanMode"))
                .and_then(|m| m.as_str())
                .map(String::from)
        });
    let mode = ScanMode::parse(raw_mode.as_deref());

    if mode != ScanMode::Off {
        let _ = edm_core::security::apply_mark_of_the_web(&full_path, Some(&url));
    }

    if mode == ScanMode::Off || mode == ScanMode::MotwOnly || full_path.is_dir() {
        let status = if full_path.is_dir() {
            "skipped_directory"
        } else {
            "not_scanned"
        };
        let _ = store.set_scan_status(id, status);
        tokio::spawn(async move {
            ws_mgr.update_task_scan_status(&ws_id, status).await;
            ws_mgr.broadcast_snapshot().await;
        });
        return;
    }

    let _ = store.set_scan_status(id, "scanning");
    tokio::spawn(async move {
        ws_mgr.update_task_scan_status(&ws_id, "scanning").await;
        ws_mgr.broadcast_snapshot().await;

        let should_run_defender = match mode {
            ScanMode::Defender => true,
            ScanMode::Auto => {
                let avs = detect_antivirus_products_internal().await;
                let has_active_third_party = avs.iter().any(|p| p.enabled && !p.is_defender);
                let has_active_defender = avs.iter().any(|p| p.enabled && p.is_defender);
                // If a 3rd-party AV is actively managing protection, don't force a Defender double-scan.
                !has_active_third_party && (has_active_defender || avs.is_empty())
            }
            _ => false,
        };

        let final_status = if should_run_defender {
            run_defender_scan(&full_path).await
        } else {
            "not_scanned"
        };

        let _ = store.set_scan_status(id, final_status);
        ws_mgr.update_task_scan_status(&ws_id, final_status).await;
        ws_mgr.broadcast_snapshot().await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_scan_mode_parsing_and_default() {
        assert_eq!(ScanMode::parse(None), ScanMode::MotwOnly);
        assert_eq!(ScanMode::parse(Some("off")), ScanMode::Off);
        assert_eq!(ScanMode::parse(Some("auto")), ScanMode::Auto);
        assert_eq!(ScanMode::parse(Some("defender")), ScanMode::Defender);
        assert_eq!(ScanMode::parse(Some("unknown")), ScanMode::MotwOnly);
    }

    #[test]
    fn test_mpcmdrun_result_fails_closed() {
        assert_eq!(classify_mpcmdrun_result(Some(0), true), "clean");
        assert_eq!(classify_mpcmdrun_result(Some(2), false), "quarantined");
        assert_eq!(classify_mpcmdrun_result(Some(2), true), "threat_detected");
        assert_eq!(classify_mpcmdrun_result(Some(1), true), "not_scanned");
        assert_eq!(classify_mpcmdrun_result(None, true), "not_scanned");
    }

    #[test]
    fn test_av_enabled_bit_decoding() {
        assert!(is_av_product_enabled(0x61100)); // typical enabled Defender state
        assert!(!is_av_product_enabled(0x60100)); // disabled state
    }

    #[test]
    fn test_platform_version_sorts_numerically() {
        assert!(parse_platform_version("4.18.26020.1") > parse_platform_version("4.18.9999.1"));
        assert!(parse_platform_version("4.18.10.2") > parse_platform_version("4.18.9.10"));
    }
}
