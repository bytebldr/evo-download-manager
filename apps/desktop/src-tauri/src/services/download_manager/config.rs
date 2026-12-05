use std::path::{Path, PathBuf};

use edm_core::adaptive::types::TorrentPowerConfig;
use edm_core::adaptive::AdaptiveConfig;
use reqwest::Client;

use crate::state::AppState;

/// Resolved execution settings derived from `app_settings` and per-download overrides.
pub(super) struct ExecutionConfig {
    pub adaptive: AdaptiveConfig,
    pub proxy: Option<reqwest::Proxy>,
    pub req_timeout_secs: u64,
    pub max_active_downloads: usize,
    pub torrent_power: Option<TorrentPowerConfig>,
}

impl ExecutionConfig {
    /// Build a configured `reqwest::Client` using the resolved timeout and proxy.
    pub fn build_http_client(&self) -> Client {
        let mut builder = Client::builder()
            .timeout(std::time::Duration::from_secs(self.req_timeout_secs))
            .redirect(reqwest::redirect::Policy::limited(15))
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/135.0.0.0 Safari/537.36 Edg/135.0.0.0");
        if let Some(ref p) = self.proxy {
            builder = builder.proxy(p.clone());
        }
        builder.build().unwrap_or_default()
    }
}

/// Load `app_settings` JSON from the persistent store, if present and valid.
pub(super) fn load_app_settings(state: &AppState) -> Option<serde_json::Value> {
    state
        .store
        .get_setting("app_settings")
        .ok()
        .flatten()
        .and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok())
}

/// Read the configured maximum active downloads (minimum 1, default 3).
pub(super) fn read_max_active_downloads(settings_val: Option<&serde_json::Value>) -> usize {
    settings_val
        .and_then(|v| v.get("downloads"))
        .and_then(|d| d.get("maxActiveDownloads"))
        .and_then(|m| m.as_u64())
        .unwrap_or(3)
        .max(1) as usize
}

/// Resolve `AdaptiveConfig`, proxy, and request timeout from `app_settings` and per-download overrides.
pub(super) fn resolve_adaptive_and_network(
    settings_val: Option<&serde_json::Value>,
    max_connections: Option<u32>,
) -> (AdaptiveConfig, Option<reqwest::Proxy>, u64) {
    let mut adaptive = AdaptiveConfig::default();
    let mut auto_adaptive_streams = true;
    let mut settings_ceiling = adaptive.max_connections.clamp(1, 64);
    let mut single_stream_setting = false;

    let mut proxy: Option<reqwest::Proxy> = None;
    let mut req_timeout_secs = 45u64;

    if let Some(settings) = settings_val {
        if let Some(dl) = settings.get("downloads") {
            let has_auto_flag = dl.get("autoAdaptiveStreams").is_some();
            if let Some(auto_flag) = dl.get("autoAdaptiveStreams").and_then(|v| v.as_bool()) {
                auto_adaptive_streams = auto_flag;
            }
            if let Some(seg) = dl.get("segmentedDownloads").and_then(|v| v.as_str()) {
                if seg == "disabled" {
                    single_stream_setting = true;
                }
            }
            if let Some(conns) = dl.get("maxConnectionsPerFile").and_then(|v| v.as_u64()) {
                let raw = conns as u32;
                // Migrate legacy un-migrated SQLite settings (6 without autoAdaptiveStreams) to ceiling 32
                settings_ceiling = if !has_auto_flag && raw == 6 {
                    32
                } else {
                    raw.clamp(1, 64)
                };
            }
            if let Some(min_mb) = dl
                .get("minFileSizeForSegmentationMb")
                .and_then(|v| v.as_u64())
            {
                adaptive.min_chunk_size = min_mb.max(1) * 1024 * 1024;
            }
            if let Some(retries) = dl.get("maxRetries").and_then(|v| v.as_u64()) {
                adaptive.max_worker_retries = (retries.clamp(1, 20)) as u32;
            }
        }
        if let Some(net) = settings.get("network") {
            if let Some(t) = net.get("connectionTimeoutSeconds").and_then(|v| v.as_u64()) {
                if t > 0 {
                    req_timeout_secs = t;
                }
            }
            let proxy_mode = net
                .get("proxyMode")
                .and_then(|v| v.as_str())
                .unwrap_or("system");
            if proxy_mode == "manual" {
                let proto = net
                    .get("proxyProtocol")
                    .and_then(|v| v.as_str())
                    .unwrap_or("http");
                let host = net.get("proxyHost").and_then(|v| v.as_str()).unwrap_or("");
                let port = net
                    .get("proxyPort")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(8080);
                if !host.trim().is_empty() {
                    let p_url = format!("{}://{}:{}", proto, host.trim(), port);
                    if let Ok(p) = reqwest::Proxy::all(&p_url) {
                        proxy = Some(p);
                    }
                }
            }
        }
    }

    match max_connections {
        // Explicit Single-Stream Compatibility override
        Some(1) => {
            adaptive.auto_scale = false;
            adaptive.initial_connections = 1;
            adaptive.min_connections = 1;
            adaptive.max_connections = 1;
        }
        // Explicit Auto (Adaptive) mode from UI
        Some(0) => {
            let ceiling = settings_ceiling.clamp(1, 64);
            if ceiling == 1 {
                adaptive.auto_scale = false;
                adaptive.initial_connections = 1;
                adaptive.min_connections = 1;
                adaptive.max_connections = 1;
            } else {
                adaptive.auto_scale = true;
                adaptive.initial_connections = 8.min(ceiling);
                adaptive.min_connections = 1;
                adaptive.max_connections = ceiling;
            }
        }
        // Per-download upper ceiling override (e.g. 16, 32, 64)
        Some(conns) => {
            let ceiling = conns.clamp(1, 64);
            adaptive.auto_scale = auto_adaptive_streams && !single_stream_setting;
            adaptive.min_connections = if adaptive.auto_scale { 1 } else { ceiling };
            adaptive.initial_connections = if adaptive.auto_scale {
                8.min(ceiling)
            } else {
                ceiling
            };
            adaptive.max_connections = ceiling;
        }
        // Default / background tasks: inherit global settings
        None => {
            if single_stream_setting || settings_ceiling == 1 {
                adaptive.auto_scale = false;
                adaptive.initial_connections = 1;
                adaptive.min_connections = 1;
                adaptive.max_connections = 1;
            } else if auto_adaptive_streams {
                adaptive.auto_scale = true;
                adaptive.initial_connections = 8.min(settings_ceiling);
                adaptive.min_connections = 1;
                adaptive.max_connections = settings_ceiling;
            } else {
                adaptive.auto_scale = false;
                adaptive.initial_connections = settings_ceiling;
                adaptive.min_connections = settings_ceiling;
                adaptive.max_connections = settings_ceiling;
            }
        }
    }

    adaptive.max_connections_per_host = adaptive.max_connections;
    adaptive.request_timeout = std::time::Duration::from_secs(req_timeout_secs.max(5));
    (adaptive, proxy, req_timeout_secs)
}

/// Build `AdaptiveConfig`, proxy, timeout, concurrency, and torrent power settings.
pub(super) fn build_execution_config(
    state: &AppState,
    settings_val: Option<&serde_json::Value>,
    max_connections: Option<u32>,
    is_p2p_or_torrent: bool,
) -> ExecutionConfig {
    let (adaptive, proxy, req_timeout_secs) =
        resolve_adaptive_and_network(settings_val, max_connections);

    let torrent_power = if is_p2p_or_torrent {
        state
            .store
            .get_setting("torrent_power_defaults")
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str::<TorrentPowerConfig>(&s).ok())
    } else {
        None
    };

    ExecutionConfig {
        adaptive,
        proxy,
        req_timeout_secs,
        max_active_downloads: read_max_active_downloads(settings_val),
        torrent_power,
    }
}

/// Classify a download into a canonical category name from its filename and target flags.
pub(super) fn classify_category(filename: &str, is_p2p: bool, is_stream: bool) -> &'static str {
    let ext = filename
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();

    if is_p2p || ext == "torrent" {
        "Compressed"
    } else if is_stream
        || matches!(
            ext.as_str(),
            "mp4"
                | "mkv"
                | "webm"
                | "avi"
                | "mov"
                | "flv"
                | "wmv"
                | "m4v"
                | "ts"
                | "mts"
                | "m2ts"
                | "vob"
                | "ogv"
                | "3gp"
                | "3g2"
                | "rm"
                | "rmvb"
                | "divx"
                | "asf"
        )
    {
        "Video"
    } else if matches!(
        ext.as_str(),
        "mp3"
            | "flac"
            | "wav"
            | "aac"
            | "ogg"
            | "m4a"
            | "wma"
            | "opus"
            | "aiff"
            | "alac"
            | "mid"
            | "midi"
            | "ape"
            | "ac3"
            | "dts"
            | "amr"
    ) {
        "Music"
    } else if matches!(
        ext.as_str(),
        "jpg"
            | "jpeg"
            | "png"
            | "gif"
            | "webp"
            | "avif"
            | "svg"
            | "bmp"
            | "ico"
            | "tiff"
            | "tif"
            | "psd"
            | "ai"
            | "raw"
            | "cr2"
            | "nef"
            | "heic"
            | "heif"
            | "dng"
    ) {
        "Pictures"
    } else if matches!(
        ext.as_str(),
        "pdf"
            | "doc"
            | "docx"
            | "xls"
            | "xlsx"
            | "ppt"
            | "pptx"
            | "txt"
            | "rtf"
            | "odt"
            | "ods"
            | "odp"
            | "csv"
            | "tsv"
            | "md"
            | "epub"
            | "mobi"
            | "azw3"
            | "djvu"
            | "pages"
            | "numbers"
            | "key"
    ) {
        "Documents"
    } else if matches!(
        ext.as_str(),
        "zip"
            | "rar"
            | "7z"
            | "tar"
            | "gz"
            | "bz2"
            | "xz"
            | "zst"
            | "lz4"
            | "iso"
            | "dmg"
            | "img"
            | "vhd"
            | "vhdx"
            | "tgz"
            | "tbz2"
            | "txz"
            | "cab"
            | "cpio"
            | "z"
            | "lzma"
            | "pkg"
            | "deb"
            | "rpm"
            | "wim"
    ) {
        "Compressed"
    } else {
        "Programs"
    }
}

fn canonical_category_from_rule(id: &str, name: &str) -> &'static str {
    let key = if !id.trim().is_empty() { id } else { name };
    if key.eq_ignore_ascii_case("video") {
        "Video"
    } else if key.eq_ignore_ascii_case("audio") || key.eq_ignore_ascii_case("music") {
        "Music"
    } else if key.eq_ignore_ascii_case("pictures") || key.eq_ignore_ascii_case("images") {
        "Pictures"
    } else if key.eq_ignore_ascii_case("documents") {
        "Documents"
    } else if key.eq_ignore_ascii_case("archives") || key.eq_ignore_ascii_case("compressed") {
        "Compressed"
    } else {
        "Programs"
    }
}

fn ensure_single_edm_dir(base: &Path) -> PathBuf {
    let s = base.to_string_lossy();
    let trimmed = s.trim_end_matches(['\\', '/']);
    if trimmed
        .rsplit(['\\', '/'])
        .next()
        .map(|seg| seg.eq_ignore_ascii_case("EDM"))
        .unwrap_or(false)
    {
        PathBuf::from(trimmed)
    } else {
        PathBuf::from(trimmed).join("EDM")
    }
}

fn fixed_edm_subfolder(category: &str) -> &'static str {
    match category {
        "Video" => "Video",
        "Music" => "Audio",
        "Pictures" => "Pictures",
        "Documents" => "Documents",
        "Compressed" => "Archives",
        _ => "Programs",
    }
}

/// Resolve sanitized filename, destination directory (with category routing + security guard),
/// conflict policy handling, and final category.
pub(super) fn resolve_destination(
    settings_val: Option<&serde_json::Value>,
    url: &str,
    filename: Option<&str>,
    suggested_filename: Option<&str>,
    save_dir: Option<&PathBuf>,
    is_p2p: bool,
    is_stream: bool,
    is_resuming: bool,
) -> Result<(String, PathBuf, &'static str), String> {
    let raw_name = match filename {
        Some(f) if !f.trim().is_empty() && f != "download" && f != "download.bin" => f.to_string(),
        _ => {
            if let Some(suggested) = suggested_filename {
                suggested.to_string()
            } else {
                extract_filename_from_url(url)
            }
        }
    };
    let clean_name = edm_core::sanitizer::Sanitizer::sanitize_filename(&raw_name);

    let default_downloads_path = std::env::var("USERPROFILE")
        .map(|p| PathBuf::from(p).join("Downloads"))
        .unwrap_or_else(|_| std::env::temp_dir());

    let configured_default_dir = settings_val
        .and_then(|v| v.get("downloads"))
        .and_then(|d| d.get("defaultDirectory"))
        .and_then(|s| s.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);

    let mut save_path = save_dir
        .cloned()
        .or_else(|| configured_default_dir.clone())
        .unwrap_or_else(|| default_downloads_path.clone());

    let ext = clean_name
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let resolved_category =
        resolve_category_with_settings(settings_val, &clean_name, &ext, is_p2p, is_stream);

    let is_default_save_dir = save_dir.is_none()
        || save_path == default_downloads_path
        || configured_default_dir
            .as_ref()
            .map(|d| d == &save_path)
            .unwrap_or(false);

    if is_default_save_dir {
        if let Some(target) = resolve_category_dir(
            settings_val,
            &ext,
            resolved_category,
            &default_downloads_path,
        ) {
            let _ = std::fs::create_dir_all(&target);
            save_path = target;
        }
    }

    let _ = std::fs::create_dir_all(&save_path);
    guard_restricted_system_dir(&save_path)?;

    let conflict_policy = settings_val
        .and_then(|v| v.get("storage"))
        .and_then(|s| s.get("filenameConflictPolicy"))
        .and_then(|p| p.as_str())
        .unwrap_or("ask");

    let final_clean_name =
        resolve_filename_conflict(&save_path, clean_name, conflict_policy, is_resuming)?;

    if let Some(warn_msg) = edm_core::security::check_double_extension(&final_clean_name) {
        tracing::warn!("[SECURITY] {}", warn_msg);
    }

    let final_ext = final_clean_name
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let final_category = resolve_category_with_settings(
        settings_val,
        &final_clean_name,
        &final_ext,
        is_p2p,
        is_stream,
    );
    Ok((final_clean_name, save_path, final_category))
}

fn extract_filename_from_url(url: &str) -> String {
    let path_part = url
        .split('/')
        .next_back()
        .unwrap_or("download.bin")
        .split('?')
        .next()
        .unwrap_or("download.bin");
    if path_part.is_empty() || path_part == "download" || path_part == "download.bin" {
        if let Ok(parsed) = url::Url::parse(url) {
            for (k, v) in parsed.query_pairs() {
                if (k == "filename" || k == "file" || k == "title" || k == "name")
                    && !v.trim().is_empty()
                {
                    return v.to_string();
                }
            }
        }
        "download.bin".to_string()
    } else {
        path_part.to_string()
    }
}

fn resolve_category_with_settings(
    settings_val: Option<&serde_json::Value>,
    clean_name: &str,
    ext: &str,
    is_p2p: bool,
    is_stream: bool,
) -> &'static str {
    if is_p2p || ext == "torrent" {
        return "Compressed";
    }
    if is_stream {
        return "Video";
    }
    if let Some(cats) = settings_val
        .and_then(|v| v.get("categories"))
        .and_then(|c| c.as_array())
    {
        for cat in cats {
            if !cat.get("enabled").and_then(|e| e.as_bool()).unwrap_or(true) {
                continue;
            }
            let matches = cat
                .get("extensions")
                .and_then(|exts| exts.as_array())
                .map(|arr| {
                    arr.iter().any(|e| {
                        e.as_str()
                            .map(|s| s.trim_start_matches('.').eq_ignore_ascii_case(ext))
                            .unwrap_or(false)
                    })
                })
                .unwrap_or(false);
            if matches {
                let id = cat.get("id").and_then(|i| i.as_str()).unwrap_or("");
                let name = cat.get("name").and_then(|n| n.as_str()).unwrap_or("");
                return canonical_category_from_rule(id, name);
            }
        }
    }
    classify_category(clean_name, is_p2p, is_stream)
}

fn resolve_category_dir(
    settings_val: Option<&serde_json::Value>,
    ext: &str,
    category: &str,
    default_downloads_path: &Path,
) -> Option<PathBuf> {
    let folder_mode = settings_val
        .and_then(|v| v.get("storage"))
        .and_then(|s| s.get("folderMode"))
        .and_then(|m| m.as_str())
        .unwrap_or("fixed");

    if folder_mode == "fixed" {
        let base_dir = settings_val
            .and_then(|v| v.get("downloads"))
            .and_then(|d| d.get("defaultDirectory"))
            .and_then(|s| s.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| default_downloads_path.to_path_buf());
        let edm_root = ensure_single_edm_dir(&base_dir);
        for sub in [
            "Programs",
            "Video",
            "Audio",
            "Pictures",
            "Documents",
            "Archives",
        ] {
            let _ = std::fs::create_dir_all(edm_root.join(sub));
        }
        return Some(edm_root.join(fixed_edm_subfolder(category)));
    }

    let mut routed_path: Option<PathBuf> = None;

    if let Some(settings) = settings_val {
        if let Some(cats) = settings.get("categories").and_then(|c| c.as_array()) {
            // 1. Prefer exact extension match in enabled user categories
            for cat in cats {
                if !cat.get("enabled").and_then(|e| e.as_bool()).unwrap_or(true) {
                    continue;
                }
                let matches = cat
                    .get("extensions")
                    .and_then(|exts| exts.as_array())
                    .map(|arr| {
                        arr.iter().any(|e| {
                            e.as_str()
                                .map(|s| s.trim_start_matches('.').eq_ignore_ascii_case(ext))
                                .unwrap_or(false)
                        })
                    })
                    .unwrap_or(false);

                if matches {
                    if let Some(dest) = cat.get("destinationDirectory").and_then(|d| d.as_str()) {
                        if !dest.trim().is_empty() {
                            routed_path = Some(PathBuf::from(dest.trim()));
                            break;
                        }
                    }
                }
            }

            // 2. Fallback to matching category ID/name (e.g. Compressed -> archives, Music -> audio)
            if routed_path.is_none() {
                for cat in cats {
                    if !cat.get("enabled").and_then(|e| e.as_bool()).unwrap_or(true) {
                        continue;
                    }
                    let id = cat.get("id").and_then(|i| i.as_str()).unwrap_or("");
                    let name = cat.get("name").and_then(|n| n.as_str()).unwrap_or("");
                    if canonical_category_from_rule(id, name).eq_ignore_ascii_case(category) {
                        if let Some(dest) = cat.get("destinationDirectory").and_then(|d| d.as_str())
                        {
                            if !dest.trim().is_empty() {
                                routed_path = Some(PathBuf::from(dest.trim()));
                                break;
                            }
                        }
                    }
                }
            }
        }
    }

    if routed_path.is_none() {
        let dirs = crate::os::get_system_user_dirs_internal();
        routed_path = Some(match category {
            "Video" => PathBuf::from(dirs.videos),
            "Music" => PathBuf::from(dirs.music),
            "Pictures" => PathBuf::from(dirs.pictures),
            "Documents" => PathBuf::from(dirs.documents),
            "Compressed" => PathBuf::from(dirs.downloads).join("Archives"),
            _ => PathBuf::from(dirs.downloads).join("Programs"),
        });
    }

    routed_path
}

fn guard_restricted_system_dir(save_path: &Path) -> Result<(), String> {
    let path_str = save_path.to_string_lossy().to_lowercase();
    if path_str.contains(r"\windows\system32")
        || path_str.contains(r"\windows\syswow64")
        || path_str.contains(r"\start menu\programs\startup")
        || path_str.contains(r"\microsoft\windows\start menu")
    {
        return Err(
            "Security violation: Target download directory is a restricted Windows system location"
                .into(),
        );
    }
    Ok(())
}

fn auto_rename(save_path: &Path, clean_name: String) -> String {
    let resolved_path = edm_core::sanitizer::Sanitizer::resolve_duplicate(save_path, &clean_name);
    resolved_path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or(clean_name)
}

fn resolve_filename_conflict(
    save_path: &Path,
    clean_name: String,
    conflict_policy: &str,
    is_resuming: bool,
) -> Result<String, String> {
    let target_file_path = save_path.join(&clean_name);
    if is_resuming || !target_file_path.exists() {
        return Ok(clean_name);
    }

    match conflict_policy {
        "overwrite" => Ok(clean_name),
        "skip" => Err(
            "Download skipped: target file already exists in destination (conflict policy: skip)"
                .into(),
        ),
        "rename" => Ok(auto_rename(save_path, clean_name)),
        _ => {
            #[cfg(windows)]
            {
                use std::ffi::OsStr;
                use std::os::windows::ffi::OsStrExt;
                #[link(name = "user32")]
                extern "system" {
                    fn MessageBoxW(
                        hWnd: *mut std::ffi::c_void,
                        lpText: *const u16,
                        lpCaption: *const u16,
                        uType: u32,
                    ) -> i32;
                }
                const MB_YESNOCANCEL: u32 = 0x00000003;
                const MB_ICONQUESTION: u32 = 0x00000020;
                const IDYES: i32 = 6;
                const IDNO: i32 = 7;

                let prompt_text = format!(
                    "File Conflict Detected:\n\nA file named '{}' already exists in the destination folder:\n{}\n\n• Click [Yes] to OVERWRITE the existing file.\n• Click [No] to AUTO-RENAME to avoid collision.\n• Click [Cancel] to abort this download.",
                    clean_name,
                    save_path.display()
                );
                let caption = "EDM - File Collision Conflict";

                let w_text: Vec<u16> = OsStr::new(&prompt_text)
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
                let w_cap: Vec<u16> = OsStr::new(caption)
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();

                let ret = unsafe {
                    MessageBoxW(
                        std::ptr::null_mut(),
                        w_text.as_ptr(),
                        w_cap.as_ptr(),
                        MB_YESNOCANCEL | MB_ICONQUESTION,
                    )
                };

                match ret {
                    IDYES => Ok(clean_name),
                    IDNO => Ok(auto_rename(save_path, clean_name)),
                    _ => Err("Download cancelled by user (file collision)".into()),
                }
            }
            #[cfg(not(windows))]
            {
                Ok(auto_rename(save_path, clean_name))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_default_auto_adaptive_starts_at_8_with_ceiling_32() {
        let (cfg, _, _) = resolve_adaptive_and_network(None, None);
        assert!(cfg.auto_scale);
        assert_eq!(cfg.initial_connections, 8);
        assert_eq!(cfg.min_connections, 1);
        assert_eq!(cfg.max_connections, 64);
        assert_eq!(cfg.max_connections_per_host, 64);
    }

    #[test]
    fn test_legacy_settings_6_streams_migrates_to_auto_32() {
        let legacy = json!({
            "downloads": {
                "maxConnectionsPerFile": 6
            }
        });
        let (cfg, _, _) = resolve_adaptive_and_network(Some(&legacy), None);
        assert!(cfg.auto_scale);
        assert_eq!(cfg.initial_connections, 8);
        assert_eq!(cfg.max_connections, 32);
        assert_eq!(cfg.max_connections_per_host, 32);
    }

    #[test]
    fn test_explicit_auto_0_and_64_max_and_single_stream_1() {
        let settings = json!({
            "downloads": {
                "autoAdaptiveStreams": true,
                "maxConnectionsPerFile": 48
            }
        });

        let (auto_cfg, _, _) = resolve_adaptive_and_network(Some(&settings), Some(0));
        assert!(auto_cfg.auto_scale);
        assert_eq!(auto_cfg.initial_connections, 8);
        assert_eq!(auto_cfg.max_connections, 48);

        let (cap64_cfg, _, _) = resolve_adaptive_and_network(Some(&settings), Some(64));
        assert!(cap64_cfg.auto_scale);
        assert_eq!(cap64_cfg.initial_connections, 8);
        assert_eq!(cap64_cfg.max_connections, 64);
        assert_eq!(cap64_cfg.max_connections_per_host, 64);

        let (single_cfg, _, _) = resolve_adaptive_and_network(Some(&settings), Some(1));
        assert!(!single_cfg.auto_scale);
        assert_eq!(single_cfg.initial_connections, 1);
        assert_eq!(single_cfg.min_connections, 1);
        assert_eq!(single_cfg.max_connections, 1);
        assert_eq!(single_cfg.max_connections_per_host, 1);
    }

    #[test]
    fn test_extension_classification_and_fixed_edm_routing() {
        assert_eq!(classify_category("setup.exe", false, false), "Programs");
        assert_eq!(classify_category("firmware.bin", false, false), "Programs");
        assert_eq!(
            classify_category("archive.tar.gz", false, false),
            "Compressed"
        );
        assert_eq!(
            classify_category("installer.dmg", false, false),
            "Compressed"
        );
        assert_eq!(classify_category("ubuntu.iso", false, false), "Compressed");
        assert_eq!(classify_category("movie.mkv", false, false), "Video");
        assert_eq!(classify_category("song.flac", false, false), "Music");
        assert_eq!(classify_category("photo.webp", false, false), "Pictures");
        assert_eq!(classify_category("report.pdf", false, false), "Documents");

        let tmp = std::env::temp_dir().join("edm_fixed_route_test");
        let _ = std::fs::remove_dir_all(&tmp);
        let settings = json!({
            "downloads": { "defaultDirectory": tmp.to_string_lossy() },
            "storage": { "folderMode": "fixed", "filenameConflictPolicy": "rename" }
        });

        let (name_arch, dir_arch, cat_arch) = resolve_destination(
            Some(&settings),
            "https://example.com/pkg.7z",
            Some("pkg.7z"),
            None,
            None,
            false,
            false,
            false,
        )
        .unwrap();
        assert_eq!(name_arch, "pkg.7z");
        assert_eq!(cat_arch, "Compressed");
        assert_eq!(dir_arch, tmp.join("EDM").join("Archives"));

        let (_, dir_prog, cat_prog) = resolve_destination(
            Some(&settings),
            "https://example.com/app.bin",
            Some("app.bin"),
            None,
            None,
            false,
            false,
            false,
        )
        .unwrap();
        assert_eq!(cat_prog, "Programs");
        assert_eq!(dir_prog, tmp.join("EDM").join("Programs"));
        assert!(tmp.join("EDM").join("Video").is_dir());
        assert!(tmp.join("EDM").join("Audio").is_dir());
        assert!(tmp.join("EDM").join("Pictures").is_dir());
        assert!(tmp.join("EDM").join("Documents").is_dir());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
