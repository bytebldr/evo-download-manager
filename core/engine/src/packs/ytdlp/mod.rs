//! yt-dlp Video & Audio Extractor Feature Pack (Native Rust Implementation)
//! Features: YouTube and supported-site video/audio extraction, format listing, stream metadata

use serde::{Deserialize, Serialize};

fn parse_size_str(s: &str) -> u64 {
    let s = s.trim();
    if s.is_empty() || s == "N/A" || s == "Unknown" {
        return 0;
    }
    let clean = s.trim_start_matches('~').trim();
    let (num_part, multiplier) = if clean.ends_with("GiB") {
        (
            clean.trim_end_matches("GiB").trim(),
            1024.0 * 1024.0 * 1024.0,
        )
    } else if clean.ends_with("GB") {
        (
            clean.trim_end_matches("GB").trim(),
            1000.0 * 1000.0 * 1000.0,
        )
    } else if clean.ends_with("MiB") {
        (clean.trim_end_matches("MiB").trim(), 1024.0 * 1024.0)
    } else if clean.ends_with("MB") {
        (clean.trim_end_matches("MB").trim(), 1000.0 * 1000.0)
    } else if clean.ends_with("KiB") {
        (clean.trim_end_matches("KiB").trim(), 1024.0)
    } else if clean.ends_with("KB") {
        (clean.trim_end_matches("KB").trim(), 1000.0)
    } else if clean.ends_with('B') {
        (clean.trim_end_matches('B').trim(), 1.0)
    } else {
        (clean, 1.0)
    };

    num_part
        .parse::<f64>()
        .map(|n| (n * multiplier) as u64)
        .unwrap_or(0)
}

fn parse_speed_str(s: &str) -> u64 {
    let s = s.trim();
    if s.is_empty() || s == "N/A" || s == "Unknown" {
        return 0;
    }
    let clean = s.trim_end_matches("/s").trim();
    parse_size_str(clean).saturating_mul(8)
}

fn parse_eta_secs(s: &str) -> Option<u64> {
    let s = s.trim();
    if s.is_empty() || s == "NA" || s == "Unknown" || s == "N/A" {
        return None;
    }
    if let Ok(secs) = s.parse::<u64>() {
        return Some(secs);
    }
    let parts: Vec<&str> = s.split(':').collect();
    match parts.len() {
        2 => {
            let m = parts[0].parse::<u64>().ok()?;
            let sec = parts[1].parse::<u64>().ok()?;
            Some(m * 60 + sec)
        }
        3 => {
            let h = parts[0].parse::<u64>().ok()?;
            let m = parts[1].parse::<u64>().ok()?;
            let sec = parts[2].parse::<u64>().ok()?;
            Some(h * 3600 + m * 60 + sec)
        }
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaFormat {
    pub format_id: String,
    pub ext: String,
    pub resolution: Option<String>,
    pub fps: Option<f64>,
    pub filesize: Option<u64>,
    pub url: Option<String>,
    pub vcodec: Option<String>,
    pub acodec: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaMetadata {
    pub title: String,
    pub uploader: Option<String>,
    pub duration: Option<f64>,
    pub thumbnail: Option<String>,
    pub webpage_url: String,
    pub formats: Vec<MediaFormat>,
    pub best_video_url: Option<String>,
    pub best_audio_url: Option<String>,
}

/// Short-lived Netscape cookie file for passing cookies to `yt-dlp --cookies` without leaking them on argv.
pub(super) struct TempCookieFile {
    path: std::path::PathBuf,
}

impl TempCookieFile {
    pub(super) fn from_header(cookie_header: &str, target_url: &str) -> Result<Self, String> {
        if cookie_header.contains(['\r', '\n', '\0']) {
            return Err("Rejected cookie header containing control characters".into());
        }
        let parsed = url::Url::parse(target_url)
            .map_err(|e| format!("Invalid URL for cookie scoping: {}", e))?;
        let domain = parsed
            .host_str()
            .ok_or_else(|| "Target URL missing host for cookie scoping".to_string())?;
        let is_secure = if parsed.scheme().eq_ignore_ascii_case("https") {
            "TRUE"
        } else {
            "FALSE"
        };
        let path =
            std::env::temp_dir().join(format!(".edm_ytdlp_{}.cookies", uuid::Uuid::new_v4()));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        use std::io::Write;
        let mut file = opts
            .open(&path)
            .map_err(|e| format!("Failed to create temporary cookie file: {}", e))?;
        writeln!(file, "# Netscape HTTP Cookie File")
            .map_err(|e| format!("Failed to write temporary cookie file: {}", e))?;
        for pair in cookie_header.split(';') {
            let trimmed = pair.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some((name, value)) = trimmed.split_once('=') {
                let n = name.trim();
                let v = value.trim();
                if !n.is_empty() && !n.contains('\t') && !v.contains('\t') {
                    writeln!(file, "{}\tFALSE\t/\t{}\t0\t{}\t{}", domain, is_secure, n, v)
                        .map_err(|e| format!("Failed to write cookie entry: {}", e))?;
                }
            }
        }
        Ok(Self { path })
    }

    pub(super) fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Drop for TempCookieFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

pub struct YtDlpPack;

impl YtDlpPack {
    /// Re-extract a fresh direct media URL when an upstream signed stream URL expires (HTTP 403/410).
    pub async fn refresh_url(source_url: &str, cookies: Option<&str>) -> Result<String, String> {
        let meta = Self::extract_info_with_cookies(source_url, cookies).await?;
        meta.best_video_url
            .or(meta.best_audio_url)
            .or_else(|| {
                meta.formats
                    .into_iter()
                    .find_map(|f| f.url.filter(|u| !u.trim().is_empty()))
            })
            .ok_or_else(|| "yt-dlp refresh returned no playable stream URLs".to_string())
    }
}

mod download;
mod extract;
mod locate;

pub use locate::YT_DLP_PINNED_VERSION;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_size_strings_across_units() {
        assert_eq!(parse_size_str("N/A"), 0);
        assert_eq!(parse_size_str("Unknown"), 0);
        assert_eq!(parse_size_str("512B"), 512);
        assert_eq!(parse_size_str("10KiB"), 10 * 1024);
        assert_eq!(parse_size_str("~2.0MiB"), 2 * 1024 * 1024);
        assert_eq!(parse_size_str("1.5MB"), 1_500_000);
    }

    #[test]
    fn parses_speed_strings_to_bits_per_sec() {
        assert_eq!(parse_speed_str("N/A"), 0);
        assert_eq!(parse_speed_str("1.00MiB/s"), 1024 * 1024 * 8);
        assert_eq!(parse_speed_str("500.00KiB/s"), 500 * 1024 * 8);
    }

    #[test]
    fn parses_eta_formats() {
        assert_eq!(parse_eta_secs("NA"), None);
        assert_eq!(parse_eta_secs("42"), Some(42));
        assert_eq!(parse_eta_secs("02:15"), Some(135));
        assert_eq!(parse_eta_secs("01:02:03"), Some(3723));
    }

    #[test]
    fn temp_cookie_file_scopes_domain_and_cleans_up_on_drop() {
        let guard = TempCookieFile::from_header("sid=abc; pref=1", "https://example.com/watch")
            .expect("cookie file created");
        let path = guard.path().to_path_buf();
        let contents = std::fs::read_to_string(&path).unwrap();
        assert!(contents.starts_with("# Netscape HTTP Cookie File"));
        assert!(contents.contains("example.com\tFALSE\t/\tTRUE\t0\tsid\tabc"));
        assert!(contents.contains("example.com\tFALSE\t/\tTRUE\t0\tpref\t1"));
        drop(guard);
        assert!(!path.exists());

        assert!(TempCookieFile::from_header("sid=abc\r\nEvil: 1", "https://example.com").is_err());
    }
}
