use super::YtDlpPack;
use std::path::PathBuf;

impl YtDlpPack {
    pub fn locate_node() -> Option<PathBuf> {
        if let Ok(path_var) = std::env::var("PATH") {
            for entry in std::env::split_paths(&path_var) {
                let candidate = entry.join("node.exe");
                if candidate.exists() {
                    return Some(candidate);
                }
                #[cfg(not(windows))]
                {
                    let unix_candidate = entry.join("node");
                    if unix_candidate.exists() {
                        return Some(unix_candidate);
                    }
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

    /// Detect yt-dlp binary location (prioritizing local Python/EDM tools directories)
    pub fn locate_binary() -> Option<PathBuf> {
        if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
            let p = PathBuf::from(&local_app_data)
                .join("EDM")
                .join("tools")
                .join("yt-dlp.exe");
            if p.exists() {
                return Some(p);
            }

            // Check standard Python Scripts directory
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

        if let Ok(path_var) = std::env::var("PATH") {
            for entry in std::env::split_paths(&path_var) {
                let candidate = entry.join("yt-dlp.exe");
                if candidate.exists() {
                    return Some(candidate);
                }
                #[cfg(not(windows))]
                {
                    let unix_candidate = entry.join("yt-dlp");
                    if unix_candidate.exists() {
                        return Some(unix_candidate);
                    }
                }
            }
        }

        None
    }

    /// Ensure yt-dlp binary is available, auto-bootstrapping to %LOCALAPPDATA%\EDM\tools\yt-dlp.exe if missing
    pub async fn ensure_binary() -> Option<PathBuf> {
        if let Some(p) = Self::locate_binary() {
            return Some(p);
        }

        #[cfg(windows)]
        {
            const YT_DLP_PINNED_VERSION: &str = "2026.12.12";
            const YT_DLP_PINNED_SHA256: &str =
                "4ecf269cf8d492df9a1e5c8b52658a2b531bb18cb7739045229707fa3d8c76b6";
            const MAX_YTDLP_BYTES: usize = 50 * 1024 * 1024;

            if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
                let tools_dir = PathBuf::from(&local_app_data).join("EDM").join("tools");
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

        Self::locate_binary()
    }

    /// Detect ffmpeg binary location (prioritizing local EDM tools, WinGet, and PATH)
    pub fn locate_ffmpeg() -> Option<PathBuf> {
        if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
            let p = PathBuf::from(&local_app_data)
                .join("EDM")
                .join("tools")
                .join("ffmpeg.exe");
            if p.exists() {
                return Some(p);
            }

            // Check WinGet Packages (e.g. Gyan.FFmpeg)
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
                let candidate = entry.join("ffmpeg.exe");
                if candidate.exists() {
                    return Some(candidate);
                }
                #[cfg(not(windows))]
                {
                    let unix_candidate = entry.join("ffmpeg");
                    if unix_candidate.exists() {
                        return Some(unix_candidate);
                    }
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
