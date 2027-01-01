use super::YtDlpPack;
use std::path::PathBuf;

pub const YT_DLP_PINNED_VERSION: &str = "2026.12.12";
#[cfg(windows)]
const YT_DLP_PINNED_SHA256: &str =
    "4ecf269cf8d492df9a1e5c8b52658a2b531bb18cb7739045229707fa3d8c76b6";

impl YtDlpPack {
    pub fn pinned_version() -> &'static str {
        YT_DLP_PINNED_VERSION
    }

    fn edm_tools_dir() -> Option<PathBuf> {
        #[cfg(windows)]
        {
            std::env::var("LOCALAPPDATA")
                .ok()
                .map(|d| PathBuf::from(d).join("EDM").join("tools"))
        }
        #[cfg(not(windows))]
        {
            std::env::var("XDG_DATA_HOME")
                .ok()
                .filter(|d| !d.trim().is_empty())
                .map(PathBuf::from)
                .or_else(|| {
                    std::env::var("HOME")
                        .ok()
                        .map(|h| PathBuf::from(h).join(".local").join("share"))
                })
                .map(|base| base.join("edm").join("tools"))
        }
    }

    pub fn locate_node() -> Option<PathBuf> {
        let bin_name = if cfg!(windows) { "node.exe" } else { "node" };
        if let Ok(path_var) = std::env::var("PATH") {
            for entry in std::env::split_paths(&path_var) {
                let candidate = entry.join(bin_name);
                if candidate.exists() {
                    return Some(candidate);
                }
            }
        }
        #[cfg(windows)]
        {
            let common_paths = [
                r"C:\Program Files\nodejs\node.exe",
                r"C:\Program Files (x86)\nodejs\node.exe",
            ];
            for p in &common_paths {
                let pb = PathBuf::from(p);
                if pb.exists() {
                    return Some(pb);
                }
            }
        }
        None
    }

    /// Detect yt-dlp binary location across Windows and Unix tool directories and PATH.
    pub fn locate_binary() -> Option<PathBuf> {
        let bin_name = if cfg!(windows) {
            "yt-dlp.exe"
        } else {
            "yt-dlp"
        };
        if let Some(tools_dir) = Self::edm_tools_dir() {
            let p = tools_dir.join(bin_name);
            if p.exists() {
                return Some(p);
            }
        }

        #[cfg(windows)]
        if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
            let py_dir = PathBuf::from(&local_app_data)
                .join("Programs")
                .join("Python");
            if py_dir.exists() {
                if let Ok(entries) = std::fs::read_dir(py_dir) {
                    for entry in entries.flatten() {
                        let candidate = entry.path().join("Scripts").join("yt-dlp.exe");
                        if candidate.exists() {
                            return Some(candidate);
                        }
                    }
                }
            }
        }

        #[cfg(not(windows))]
        if let Ok(home) = std::env::var("HOME") {
            let candidate = PathBuf::from(home)
                .join(".local")
                .join("bin")
                .join("yt-dlp");
            if candidate.exists() {
                return Some(candidate);
            }
        }

        if let Ok(path_var) = std::env::var("PATH") {
            for entry in std::env::split_paths(&path_var) {
                let candidate = entry.join(bin_name);
                if candidate.exists() {
                    return Some(candidate);
                }
            }
        }

        None
    }

    /// Opt-in check for the latest upstream yt-dlp release tag and SHA-256 asset checksum URL.
    /// Does not modify application OTA keys or automatically install unverified binaries.
    pub async fn check_latest_upstream_release(
        client: &reqwest::Client,
    ) -> Result<(String, Option<String>), String> {
        let resp = client
            .get("https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest")
            .header(reqwest::header::USER_AGENT, "EDM-Engine/1.0")
            .send()
            .await
            .map_err(|e| format!("Failed to query yt-dlp release API: {}", e))?;
        if !resp.status().is_success() {
            return Err(format!(
                "yt-dlp release API returned HTTP {}",
                resp.status()
            ));
        }
        let body = crate::packs::executor::read_text_bounded(resp, 4 * 1024 * 1024).await?;
        let val: serde_json::Value = serde_json::from_str(&body)
            .map_err(|e| format!("Failed to parse yt-dlp release JSON: {}", e))?;
        let tag = val["tag_name"]
            .as_str()
            .ok_or_else(|| "yt-dlp release missing tag_name".to_string())?
            .to_string();
        let sums_url = val["assets"].as_array().and_then(|arr| {
            arr.iter()
                .find(|a| a["name"].as_str() == Some("SHA2-256SUMS"))
                .and_then(|a| a["browser_download_url"].as_str())
                .map(str::to_string)
        });
        Ok((tag, sums_url))
    }

    /// Ensure yt-dlp binary is available; on Windows auto-bootstraps the pinned, SHA-256 verified binary.
    pub async fn ensure_binary() -> Option<PathBuf> {
        if let Some(p) = Self::locate_binary() {
            return Some(p);
        }

        #[cfg(windows)]
        {
            const MAX_YTDLP_BYTES: usize = 50 * 1024 * 1024;

            if let Some(tools_dir) = Self::edm_tools_dir() {
                let target_exe = tools_dir.join("yt-dlp.exe");
                if target_exe.exists() {
                    return Some(target_exe);
                }

                if tokio::fs::create_dir_all(&tools_dir).await.is_ok() {
                    use futures_util::StreamExt;
                    use sha2::{Digest, Sha256};

                    let download_url = format!(
                        "https://github.com/yt-dlp/yt-dlp/releases/download/{}/yt-dlp.exe",
                        YT_DLP_PINNED_VERSION
                    );
                    let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
                        if attempt.previous().len() >= 5 {
                            return attempt.error("Too many redirects");
                        }
                        if attempt.url().scheme() != "https" {
                            return attempt.error("Blocked non-HTTPS redirect for yt-dlp download");
                        }
                        if attempt
                            .url()
                            .host_str()
                            .is_some_and(crate::security::is_private_or_loopback_host)
                        {
                            return attempt.error("Blocked SSRF redirect for yt-dlp download");
                        }
                        attempt.follow()
                    });
                    let client = reqwest::Client::builder()
                        .timeout(std::time::Duration::from_secs(60))
                        .dns_resolver(std::sync::Arc::new(crate::security::SafeDnsResolver {
                            allow_loopback: false,
                        }))
                        .redirect(redirect_policy)
                        .user_agent("EDM-Tools-Bootstrap/1.0")
                        .build();
                    if let Ok(client) = client {
                        if let Ok(resp) = client.get(&download_url).send().await {
                            if resp.status().is_success() {
                                let mut stream = resp.bytes_stream();
                                let mut buf = Vec::new();
                                let mut hasher = Sha256::new();
                                let mut ok = true;
                                while let Some(chunk) = stream.next().await {
                                    match chunk {
                                        Ok(bytes) => {
                                            if buf.len().saturating_add(bytes.len())
                                                > MAX_YTDLP_BYTES
                                            {
                                                tracing::warn!("yt-dlp download exceeded 50 MiB limit; aborting");
                                                ok = false;
                                                break;
                                            }
                                            hasher.update(&bytes);
                                            buf.extend_from_slice(&bytes);
                                        }
                                        Err(_) => {
                                            ok = false;
                                            break;
                                        }
                                    }
                                }
                                if ok && !buf.is_empty() {
                                    let digest = hex::encode(hasher.finalize());
                                    if digest.eq_ignore_ascii_case(YT_DLP_PINNED_SHA256) {
                                        let tmp_exe = tools_dir.join("yt-dlp.tmp");
                                        if tokio::fs::write(&tmp_exe, &buf).await.is_ok() {
                                            if tokio::fs::rename(&tmp_exe, &target_exe)
                                                .await
                                                .is_err()
                                            {
                                                let _ = tokio::fs::remove_file(&tmp_exe).await;
                                            } else if target_exe.exists() {
                                                return Some(target_exe);
                                            }
                                        }
                                    } else {
                                        tracing::error!(
                                            "yt-dlp SHA-256 mismatch! expected={} got={}",
                                            YT_DLP_PINNED_SHA256,
                                            digest
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        #[cfg(not(windows))]
        {
            tracing::info!(
                "yt-dlp binary not found on PATH or ~/.local/bin; automatic bootstrap is Windows-only"
            );
        }

        Self::locate_binary()
    }

    /// Detect ffmpeg binary location across EDM tools, WinGet (Windows), and PATH.
    pub fn locate_ffmpeg() -> Option<PathBuf> {
        let bin_name = if cfg!(windows) {
            "ffmpeg.exe"
        } else {
            "ffmpeg"
        };
        if let Some(tools_dir) = Self::edm_tools_dir() {
            let p = tools_dir.join(bin_name);
            if p.exists() {
                return Some(p);
            }
        }

        #[cfg(windows)]
        if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
            let winget_dir = PathBuf::from(&local_app_data)
                .join("Microsoft")
                .join("WinGet")
                .join("Packages");
            if winget_dir.exists() {
                if let Ok(entries) = std::fs::read_dir(&winget_dir) {
                    for entry in entries.flatten() {
                        let name = entry.file_name().to_string_lossy().to_lowercase();
                        if name.contains("ffmpeg") {
                            let candidate_bin = entry.path().join("ffmpeg.exe");
                            if candidate_bin.exists() {
                                return Some(candidate_bin);
                            }
                            if let Ok(subentries) = std::fs::read_dir(entry.path()) {
                                for sub in subentries.flatten() {
                                    let c1 = sub.path().join("bin").join("ffmpeg.exe");
                                    if c1.exists() {
                                        return Some(c1);
                                    }
                                    let c2 = sub.path().join("ffmpeg.exe");
                                    if c2.exists() {
                                        return Some(c2);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        if let Ok(path_var) = std::env::var("PATH") {
            for entry in std::env::split_paths(&path_var) {
                let candidate = entry.join(bin_name);
                if candidate.exists() {
                    return Some(candidate);
                }
            }
        }

        #[cfg(windows)]
        {
            let common_paths = [
                r"C:\ffmpeg\bin\ffmpeg.exe",
                r"C:\Program Files\ffmpeg\bin\ffmpeg.exe",
            ];
            for p in &common_paths {
                let pb = PathBuf::from(p);
                if pb.exists() {
                    return Some(pb);
                }
            }
        }

        None
    }
}
