use crate::config;
use crate::nmh;
use chrono::Utc;
use edm_ipc::{
    category_for_extension, is_private_or_loopback_host, is_safe_to_open_directly,
    sanitize_filename, AppReply, Cookie, DownloadOverview, DownloadState, ExtensionMessage,
    PROTOCOL_VERSION,
};
use edm_store::{DownloadRecord, Store};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use uuid::Uuid;

const DEFAULT_MIN_CAPTURE_BYTES: u64 = 1_048_576;

fn get_db_path() -> PathBuf {
    let dir = config::app_data_dir();
    let _ = fs::create_dir_all(&dir);
    dir.join("store.db")
}

pub fn open_store() -> Result<Store, String> {
    let path = get_db_path();
    Store::open(&path).map_err(|e| format!("Failed to open store at {}: {}", path.display(), e))
}

fn lock_store<'a>(
    store: &'a Arc<Mutex<Store>>,
) -> Result<std::sync::MutexGuard<'a, Store>, Box<AppReply>> {
    store.lock().map_err(|e| {
        tracing::error!("Store mutex poisoned: {}", e);
        Box::new(AppReply::Error {
            message: "Internal state lock error".into(),
        })
    })
}

fn load_app_settings(store: &Store) -> Option<serde_json::Value> {
    store
        .get_setting("app_settings")
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
}

fn read_min_size_from_settings(parsed: Option<&serde_json::Value>) -> u64 {
    parsed
        .and_then(|v| {
            v.get("browser")
                .and_then(|b| b.get("minSize").or_else(|| b.get("minFileSize")))
                .or_else(|| v.get("downloads").and_then(|d| d.get("minSize")))
                .and_then(|n| n.as_u64())
        })
        .unwrap_or(DEFAULT_MIN_CAPTURE_BYTES)
}

fn default_downloads_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(profile) = env::var("USERPROFILE") {
            if !profile.trim().is_empty() {
                return PathBuf::from(profile).join("Downloads");
            }
        }
        config::app_data_dir().join("Downloads")
    }
    #[cfg(not(windows))]
    {
        if let Ok(xdg_dl) = env::var("XDG_DOWNLOAD_DIR") {
            if !xdg_dl.trim().is_empty() {
                return PathBuf::from(xdg_dl);
            }
        }
        if let Ok(home) = env::var("HOME") {
            if !home.trim().is_empty() {
                return PathBuf::from(home).join("Downloads");
            }
        }
        config::app_data_dir().join("Downloads")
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

fn resolve_bridge_destination(
    settings: Option<&serde_json::Value>,
    clean_name: &str,
) -> (PathBuf, String) {
    let ext = clean_name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();

    let configured_default_dir = settings
        .and_then(|v| v.get("downloads"))
        .and_then(|d| d.get("defaultDirectory"))
        .and_then(|s| s.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);

    let base_dir = configured_default_dir.unwrap_or_else(default_downloads_dir);

    let folder_mode = settings
        .and_then(|v| v.get("storage"))
        .and_then(|s| s.get("folderMode"))
        .and_then(|m| m.as_str())
        .unwrap_or("fixed");
    let allow_category_redirect =
        !folder_mode.eq_ignore_ascii_case("none") && !folder_mode.eq_ignore_ascii_case("flat");

    let mut matched_category: Option<&'static str> = None;
    let mut matched_dir: Option<PathBuf> = None;

    if !ext.is_empty() {
        if let Some(cats) = settings
            .and_then(|v| v.get("categories"))
            .and_then(|c| c.as_array())
        {
            for cat in cats {
                let enabled = cat.get("enabled").and_then(|e| e.as_bool()).unwrap_or(true);
                if !enabled {
                    continue;
                }
                let matches_ext = cat
                    .get("extensions")
                    .and_then(|e| e.as_array())
                    .is_some_and(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str())
                            .any(|e| e.trim().trim_start_matches('.').eq_ignore_ascii_case(&ext))
                    });
                if matches_ext {
                    let id = cat.get("id").and_then(|v| v.as_str()).unwrap_or("");
                    let name = cat.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    matched_category = Some(canonical_category_from_rule(id, name));
                    if allow_category_redirect {
                        if let Some(dest) = cat
                            .get("destinationDirectory")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                        {
                            matched_dir = Some(PathBuf::from(dest));
                        }
                    }
                    break;
                }
            }
        }
    }

    let category = matched_category.unwrap_or_else(|| category_for_extension(&ext));
    let save_dir = matched_dir.unwrap_or(base_dir);
    (save_dir, category.to_string())
}

fn validate_add_download_url(
    raw_url: &str,
    allow_magnet: bool,
    label: &str,
) -> Result<url::Url, String> {
    let parsed = url::Url::parse(raw_url)
        .map_err(|_| format!("Security violation: Invalid {} format", label))?;

    let scheme = parsed.scheme();
    if allow_magnet && scheme == "magnet" {
        let has_bt_xt = parsed.query_pairs().any(|(k, v)| {
            k.eq_ignore_ascii_case("xt") && {
                let lower = v.to_ascii_lowercase();
                lower.starts_with("urn:btih:") || lower.starts_with("urn:btmh:")
            }
        });
        if !has_bt_xt {
            return Err(
                "Security violation: Magnet URI is missing a valid BitTorrent xt hash".into(),
            );
        }
        return Ok(parsed);
    }

    if !matches!(scheme, "http" | "https" | "ftp" | "ftps" | "sftp") {
        return Err(format!(
            "Security violation: {} scheme '{}' is not permitted",
            label, scheme
        ));
    }

    let host = parsed
        .host_str()
        .ok_or_else(|| format!("Security violation: {} is missing a host", label))?;
    if is_private_or_loopback_host(host) {
        return Err(format!(
            "Security violation: {} targets private or loopback host",
            label
        ));
    }

    Ok(parsed)
}

fn derive_filename_from_url(parsed: &url::Url) -> String {
    if parsed.scheme() == "magnet" {
        if let Some((_, dn)) = parsed
            .query_pairs()
            .find(|(k, v)| k.eq_ignore_ascii_case("dn") && !v.trim().is_empty())
        {
            return dn.into_owned();
        }
        return "magnet.torrent".into();
    }
    parsed
        .path_segments()
        .and_then(|mut segs| segs.rfind(|s| !s.is_empty()))
        .unwrap_or("download.bin")
        .to_string()
}

fn format_cookies_header(cookies: &[Cookie]) -> Option<String> {
    let clean = |s: &str| s.replace(['\r', '\n', '\0'], "");
    let joined: Vec<String> = cookies
        .iter()
        .filter_map(|c| {
            let name = clean(c.name.trim());
            if name.is_empty() {
                return None;
            }
            Some(format!("{}={}", name, clean(&c.value)))
        })
        .collect();
    if joined.is_empty() {
        None
    } else {
        Some(joined.join("; "))
    }
}

#[cfg(windows)]
fn encrypt_dpapi(data: &[u8]) -> Result<Vec<u8>, String> {
    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }
    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(
            p_data_in: *const DataBlob,
            sz_data_descr: *const u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut std::ffi::c_void,
            p_prompt_struct: *mut std::ffi::c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(h_mem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    }
    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

    if data.is_empty() {
        return Ok(Vec::new());
    }
    let in_blob = DataBlob {
        cb_data: data.len() as u32,
        pb_data: data.as_ptr() as *mut u8,
    };
    let mut out_blob = DataBlob {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };
    unsafe {
        let ok = CryptProtectData(
            &in_blob,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        );
        if ok == 0 || out_blob.pb_data.is_null() {
            return Err("CryptProtectData failed".into());
        }
        let encrypted =
            std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize).to_vec();
        LocalFree(out_blob.pb_data as *mut std::ffi::c_void);
        Ok(encrypted)
    }
}

#[cfg(not(windows))]
fn encrypt_dpapi(_data: &[u8]) -> Result<Vec<u8>, String> {
    Err("DPAPI secret encryption is only supported on Windows; start EDM desktop to forward cookies".into())
}

fn open_path_with_os(target: &Path, reveal: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let mut cmd = std::process::Command::new("explorer.exe");
        if reveal {
            let target_str = target.to_string_lossy();
            if target_str.contains('"') {
                return Err("Refusing to open path containing quotes".into());
            }
            cmd.raw_arg(format!("/select,\"{}\"", target_str));
        } else {
            cmd.arg(target);
        }
        cmd.creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open path with explorer.exe: {}", e))
    }
    #[cfg(target_os = "macos")]
    {
        let mut cmd = std::process::Command::new("open");
        if reveal {
            cmd.arg("-R");
        }
        cmd.arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open path with open: {}", e))
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let to_open = if reveal && target.is_file() {
            target.parent().unwrap_or(target)
        } else {
            target
        };
        std::process::Command::new("xdg-open")
            .arg(to_open)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open path with xdg-open: {}", e))
    }
}

fn resolve_contained_existing(base_dir: &Path, rel_name: &str) -> Option<PathBuf> {
    if rel_name.is_empty()
        || Path::new(rel_name)
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return None;
    }
    let canonical_base = fs::canonicalize(base_dir).ok()?;
    let candidate = canonical_base.join(rel_name);
    let canonical_target = fs::canonicalize(&candidate).ok()?;
    if canonical_target.starts_with(&canonical_base) {
        Some(canonical_target)
    } else {
        None
    }
}

async fn forward_to_edm_desktop(msg: &ExtensionMessage) -> Option<AppReply> {
    if !nmh::is_ws_server_ready() {
        return None;
    }
    let token = config::get_ws_token()?;
    static HTTP_CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    let client = HTTP_CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_millis(1500))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    });
    let body = serde_json::to_string(msg).ok()?;
    for endpoint in &config::FORWARD_ENDPOINTS {
        if let Ok(resp) = client
            .post(*endpoint)
            .header("x-edm-token", &token)
            .header("Origin", config::FORWARD_ORIGIN)
            .header("Content-Type", "application/json")
            .body(body.clone())
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(bytes) = resp.bytes().await {
                    if let Ok(rep) = serde_json::from_slice::<AppReply>(&bytes) {
                        return Some(rep);
                    }
                }
            }
        }
    }
    None
}

pub async fn handle_message(msg: ExtensionMessage, store: &Arc<Mutex<Store>>) -> AppReply {
    handle_message_with_options(msg, store, false).await
}

pub async fn handle_message_with_options(
    msg: ExtensionMessage,
    store: &Arc<Mutex<Store>>,
    skip_forward: bool,
) -> AppReply {
    // Skip forwarding when handling a request on the bridge's own HTTP listener to prevent self-recursion.
    if !skip_forward {
        match &msg {
            ExtensionMessage::GetStatus
            | ExtensionMessage::ListDownloads { .. }
            | ExtensionMessage::GetDownload { .. }
            | ExtensionMessage::PauseDownload { .. }
            | ExtensionMessage::ResumeDownload { .. }
            | ExtensionMessage::CancelDownload { .. }
            | ExtensionMessage::RetryDownload { .. } => {
                if let Some(forwarded) = forward_to_edm_desktop(&msg).await {
                    return forwarded;
                }
            }
            ExtensionMessage::AddDownload { .. } => {
                if let Some(forwarded) = forward_to_edm_desktop(&msg).await {
                    return forwarded;
                }
                // Wake desktop off the async worker thread so the "Add Download" prompt isn't bypassed.
                let _ = tokio::task::spawn_blocking(|| nmh::wake_desktop(false)).await;
                for _ in 0..6 {
                    tokio::time::sleep(Duration::from_millis(400)).await;
                    if let Some(forwarded) = forward_to_edm_desktop(&msg).await {
                        return forwarded;
                    }
                }
                let ask_before_download = lock_store(store)
                    .ok()
                    .and_then(|s| load_app_settings(&s))
                    .and_then(|v| {
                        v.get("downloads")
                            .and_then(|d| d.get("askBeforeDownload"))
                            .and_then(|b| b.as_bool())
                    })
                    .unwrap_or(true);
                if ask_before_download {
                    return AppReply::Error {
                        message: "EDM desktop is still starting up; please retry download".into(),
                    };
                }
            }
            _ => {}
        }
    }

    match msg {
        ExtensionMessage::Wake { show_window } => {
            tokio::task::spawn_blocking(move || nmh::wake_desktop(show_window))
                .await
                .unwrap_or_else(|e| AppReply::WakeResult {
                    ok: false,
                    status: "error".into(),
                    token: None,
                    error: Some(format!("Wake task panicked: {}", e)),
                })
        }

        ExtensionMessage::GetDiagnostics { extension_id } => {
            tracing::info!(
                "Collecting diagnostics for extension_id: {:?}",
                extension_id
            );
            AppReply::Diagnostics {
                report: nmh::collect_diagnostics(extension_id),
            }
        }

        ExtensionMessage::RepairRegistration => {
            tracing::info!("Repairing Native Messaging registration");
            match nmh::repair_registration() {
                Ok(msg) => AppReply::RepairResult {
                    ok: true,
                    message: msg,
                },
                Err(err) => AppReply::RepairResult {
                    ok: false,
                    message: err,
                },
            }
        }

        ExtensionMessage::GetToken => match config::get_ws_token() {
            Some(token) => AppReply::Token { token },
            None => AppReply::Error {
                message: "WebSocket auth token not initialized".into(),
            },
        },

        ExtensionMessage::Ping => AppReply::Pong,

        ExtensionMessage::Hello { protocol, .. } => {
            if protocol != edm_ipc::PROTOCOL_VERSION {
                return AppReply::Error {
                    message: format!(
                        "Protocol version mismatch: got {}, expected {}",
                        protocol,
                        edm_ipc::PROTOCOL_VERSION
                    ),
                };
            }
            let default_exts = || {
                vec![
                    "zip", "iso", "exe", "msi", "7z", "tar", "gz", "mp4", "mkv", "pdf",
                ]
                .into_iter()
                .map(String::from)
                .collect::<Vec<_>>()
            };
            let parsed = lock_store(store).ok().and_then(|s| load_app_settings(&s));

            let excluded_domains = parsed
                .as_ref()
                .and_then(|v| v.get("browser"))
                .and_then(|b| b.get("excludedDomains"))
                .and_then(|d| d.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::trim))
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();

            let mut take_over_extensions = parsed
                .as_ref()
                .and_then(|v| v.get("categories"))
                .and_then(|c| c.as_array())
                .map(|cats| {
                    let mut exts = Vec::new();
                    for cat in cats {
                        let enabled = cat.get("enabled").and_then(|e| e.as_bool()).unwrap_or(true);
                        if !enabled {
                            continue;
                        }
                        if let Some(arr) = cat.get("extensions").and_then(|e| e.as_array()) {
                            for ext in arr {
                                if let Some(s) = ext.as_str() {
                                    let clean =
                                        s.trim().trim_start_matches('.').to_ascii_lowercase();
                                    if !clean.is_empty() && !exts.contains(&clean) {
                                        exts.push(clean);
                                    }
                                }
                            }
                        }
                    }
                    exts
                })
                .unwrap_or_default();

            if take_over_extensions.is_empty() {
                take_over_extensions = default_exts();
            }

            AppReply::Settings {
                min_size: read_min_size_from_settings(parsed.as_ref()),
                take_over_extensions,
                excluded_domains,
            }
        }

        ExtensionMessage::GetStatus => {
            let s = match lock_store(store) {
                Ok(guard) => guard,
                Err(reply) => return *reply,
            };
            let downloads = match s.list_all_downloads() {
                Ok(rows) => rows,
                Err(e) => {
                    return AppReply::Error {
                        message: format!("Failed to read downloads from database: {}", e),
                    };
                }
            };
            let active = downloads
                .iter()
                .filter(|d| d.state == DownloadState::Downloading)
                .count();
            let queued = downloads
                .iter()
                .filter(|d| d.state == DownloadState::Queued)
                .count();
            let completed = downloads
                .iter()
                .filter(|d| d.state == DownloadState::Completed)
                .count();

            let is_running = nmh::is_ws_server_ready();
            let token = if is_running {
                config::get_ws_token()
            } else {
                None
            };

            AppReply::Status {
                status: if is_running {
                    "running".into()
                } else {
                    "asleep".into()
                },
                version: env!("CARGO_PKG_VERSION").into(),
                protocol: PROTOCOL_VERSION,
                active_downloads: active,
                queued_tasks: queued,
                completed_tasks: completed,
                aggregate_speed_bps: 0,
                running: is_running,
                port: Some(config::WS_PORT),
                token,
            }
        }

        ExtensionMessage::ListDownloads { filter } => {
            let s = match lock_store(store) {
                Ok(guard) => guard,
                Err(reply) => return *reply,
            };
            let records = match s.list_all_downloads() {
                Ok(rows) => rows,
                Err(e) => {
                    return AppReply::Error {
                        message: format!("Failed to list downloads from database: {}", e),
                    };
                }
            };
            let meta_map = match s.list_all_downloads_meta() {
                Ok(map) => map,
                Err(e) => {
                    return AppReply::Error {
                        message: format!("Failed to load download metadata from database: {}", e),
                    };
                }
            };

            let filter_lower = filter.unwrap_or_else(|| "all".into()).to_lowercase();
            let mut overviews = Vec::new();
            let mut active_count = 0;
            let mut queued_count = 0;
            let mut completed_count = 0;

            for r in records {
                let is_active = r.state == DownloadState::Downloading;
                let is_queued = r.state == DownloadState::Queued;
                let is_completed = r.state == DownloadState::Completed;

                if is_active {
                    active_count += 1;
                }
                if is_queued {
                    queued_count += 1;
                }
                if is_completed {
                    completed_count += 1;
                }

                let matches_filter = match filter_lower.as_str() {
                    "active" => is_active || is_queued,
                    "completed" => is_completed,
                    "failed" => {
                        r.state == DownloadState::Failed || r.state == DownloadState::Cancelled
                    }
                    _ => true,
                };

                if matches_filter {
                    let effective_done = if is_completed && r.size_total.unwrap_or(0) > 0 {
                        r.size_total.unwrap()
                    } else {
                        r.size_done
                    };
                    let (completed_at, snap) = meta_map.get(&r.id).cloned().unwrap_or((None, None));
                    overviews.push(DownloadOverview {
                        id: r.id,
                        url: r.url,
                        filename: r.filename,
                        save_dir: r.save_dir,
                        category: r.category,
                        state: r.state,
                        size_total: r.size_total,
                        size_done: effective_done,
                        resumable: r.resumable,
                        speed_bytes_per_sec: 0,
                        connections: r.connections,
                        created_at: r.created_at,
                        completed_at,
                        error_msg: r.error_msg,
                        eta_seconds: None,
                        elapsed_seconds: snap.as_ref().map(|t| t.elapsed_seconds),
                        peak_speed_bps: snap.as_ref().map(|t| t.peak_speed_bps),
                        speed_history: snap.as_ref().and_then(|t| {
                            (!t.speed_history.is_empty()).then(|| t.speed_history.clone())
                        }),
                        upload_history: snap.as_ref().and_then(|t| {
                            (!t.upload_history.is_empty()).then(|| t.upload_history.clone())
                        }),
                        uploaded_bytes: snap.as_ref().map(|t| t.uploaded_bytes),
                        scan_status: s.get_scan_status(r.id).ok().flatten(),
                    });
                }
            }

            AppReply::DownloadList {
                downloads: overviews,
                active_count,
                queued_count,
                completed_count,
                aggregate_speed_bps: 0,
            }
        }

        ExtensionMessage::GetDownload { id } => {
            let s = match lock_store(store) {
                Ok(guard) => guard,
                Err(reply) => return *reply,
            };
            let r = match s.get_download(id) {
                Ok(Some(rec)) => rec,
                Ok(None) => {
                    return AppReply::Error {
                        message: format!("Download task {} not found", id),
                    };
                }
                Err(e) => {
                    return AppReply::Error {
                        message: format!("Failed to fetch download {}: {}", id, e),
                    };
                }
            };
            let is_comp = r.state == DownloadState::Completed;
            let effective_done = if is_comp && r.size_total.unwrap_or(0) > 0 {
                r.size_total.unwrap()
            } else {
                r.size_done
            };
            let snap = s.get_download_telemetry_snapshot(r.id).ok().flatten();
            AppReply::DownloadDetail {
                download: DownloadOverview {
                    id: r.id,
                    url: r.url,
                    filename: r.filename,
                    save_dir: r.save_dir,
                    category: r.category,
                    state: r.state,
                    size_total: r.size_total,
                    size_done: effective_done,
                    resumable: r.resumable,
                    speed_bytes_per_sec: 0,
                    connections: r.connections,
                    created_at: r.created_at,
                    completed_at: s.get_completed_at(r.id).ok().flatten(),
                    error_msg: r.error_msg,
                    eta_seconds: None,
                    elapsed_seconds: snap.as_ref().map(|t| t.elapsed_seconds),
                    peak_speed_bps: snap.as_ref().map(|t| t.peak_speed_bps),
                    speed_history: snap.as_ref().and_then(|t| {
                        (!t.speed_history.is_empty()).then(|| t.speed_history.clone())
                    }),
                    upload_history: snap.as_ref().and_then(|t| {
                        (!t.upload_history.is_empty()).then(|| t.upload_history.clone())
                    }),
                    uploaded_bytes: snap.as_ref().map(|t| t.uploaded_bytes),
                    scan_status: s.get_scan_status(r.id).ok().flatten(),
                },
            }
        }

        ExtensionMessage::AddDownload {
            url,
            final_url,
            filename,
            size,
            referrer,
            user_agent,
            cookies,
            ..
        } => {
            let parsed_url = match validate_add_download_url(&url, true, "download URL") {
                Ok(u) => u,
                Err(message) => return AppReply::Error { message },
            };

            if let Some(ref fu) = final_url {
                if let Err(message) = validate_add_download_url(fu, false, "final redirect URL") {
                    return AppReply::Error { message };
                }
            }

            let cookie_header = format_cookies_header(&cookies);
            let encrypted_cookies = if let Some(ref hdr) = cookie_header {
                match encrypt_dpapi(hdr.as_bytes()) {
                    Ok(blob) => Some(blob),
                    Err(e) => {
                        tracing::warn!(
                            "Refusing to persist download with unencrypted cookies: {}",
                            e
                        );
                        return AppReply::Error {
                            message: format!("Cannot securely store download cookies while desktop is asleep: {}", e),
                        };
                    }
                }
            } else {
                None
            };

            let id = Uuid::new_v4();
            let raw_name = filename
                .filter(|f| !f.trim().is_empty())
                .unwrap_or_else(|| derive_filename_from_url(&parsed_url));
            let clean_name = sanitize_filename(&raw_name);

            let s = match lock_store(store) {
                Ok(guard) => guard,
                Err(reply) => return *reply,
            };
            let settings = load_app_settings(&s);
            let (save_dir_path, category) =
                resolve_bridge_destination(settings.as_ref(), &clean_name);

            let record = DownloadRecord {
                id,
                url,
                final_url,
                filename: clean_name,
                save_dir: save_dir_path.to_string_lossy().into_owned(),
                category,
                state: DownloadState::Queued,
                size_total: size,
                size_done: 0,
                resumable: true,
                etag: None,
                last_modified: None,
                content_type: None,
                referer: referrer,
                user_agent,
                connections: 0,
                created_at: Utc::now(),
                error_msg: None,
            };

            if let Err(e) = s.insert_download(&record) {
                tracing::error!("Failed to insert download {}: {}", id, e);
                return AppReply::Error {
                    message: format!("Database error inserting download: {}", e),
                };
            }
            if let Some(blob) = encrypted_cookies {
                if let Err(e) = s.save_encrypted_cookies(id, &blob) {
                    tracing::error!("Failed to save encrypted cookies for {}: {}", id, e);
                    let _ = s.delete_download(id);
                    return AppReply::Error {
                        message: format!("Database error storing encrypted cookies: {}", e),
                    };
                }
            }

            AppReply::Accepted { id }
        }

        ExtensionMessage::PauseDownload { id } => {
            let s = match lock_store(store) {
                Ok(guard) => guard,
                Err(reply) => return *reply,
            };
            if let Err(e) = s.update_download_state(id, DownloadState::Paused, None) {
                return AppReply::Error {
                    message: format!("Failed to pause download {}: {}", id, e),
                };
            }
            AppReply::Success {
                action: "pause".into(),
                id: Some(id),
            }
        }

        ExtensionMessage::ResumeDownload { id } => {
            let s = match lock_store(store) {
                Ok(guard) => guard,
                Err(reply) => return *reply,
            };
            if let Err(e) = s.update_download_state(id, DownloadState::Queued, None) {
                return AppReply::Error {
                    message: format!("Failed to resume download {}: {}", id, e),
                };
            }
            AppReply::Success {
                action: "resume".into(),
                id: Some(id),
            }
        }

        ExtensionMessage::CancelDownload { id } => {
            let s = match lock_store(store) {
                Ok(guard) => guard,
                Err(reply) => return *reply,
            };
            if let Err(e) =
                s.update_download_state(id, DownloadState::Cancelled, Some("Cancelled by user"))
            {
                return AppReply::Error {
                    message: format!("Failed to cancel download {}: {}", id, e),
                };
            }
            AppReply::Success {
                action: "cancel".into(),
                id: Some(id),
            }
        }

        ExtensionMessage::RetryDownload { id } => {
            let s = match lock_store(store) {
                Ok(guard) => guard,
                Err(reply) => return *reply,
            };
            if let Err(e) = s.requeue_download(id) {
                return AppReply::Error {
                    message: format!("Failed to retry download {}: {}", id, e),
                };
            }
            AppReply::Success {
                action: "retry".into(),
                id: Some(id),
            }
        }

        ExtensionMessage::OpenDownloadedFile { id } => {
            let s = match lock_store(store) {
                Ok(guard) => guard,
                Err(reply) => return *reply,
            };
            let r = match s.get_download(id) {
                Ok(Some(rec)) => rec,
                Ok(None) => {
                    return AppReply::Error {
                        message: format!("Download task {} not found", id),
                    };
                }
                Err(e) => {
                    return AppReply::Error {
                        message: format!("Failed to fetch download {}: {}", id, e),
                    };
                }
            };
            if r.state != DownloadState::Completed {
                return AppReply::Error {
                    message: "Cannot open file before download is completed".into(),
                };
            }
            let Some(file_path) = resolve_contained_existing(Path::new(&r.save_dir), &r.filename)
            else {
                return AppReply::Error {
                    message: "Downloaded file not found in destination directory".into(),
                };
            };
            let reveal = !is_safe_to_open_directly(&r.filename);
            if let Err(e) = open_path_with_os(&file_path, reveal) {
                return AppReply::Error { message: e };
            }
            AppReply::Success {
                action: "open_file".into(),
                id: Some(id),
            }
        }

        ExtensionMessage::OpenDownloadFolder { id } => {
            let s = match lock_store(store) {
                Ok(guard) => guard,
                Err(reply) => return *reply,
            };
            let r = match s.get_download(id) {
                Ok(Some(rec)) => rec,
                Ok(None) => {
                    return AppReply::Error {
                        message: format!("Download task {} not found", id),
                    };
                }
                Err(e) => {
                    return AppReply::Error {
                        message: format!("Failed to fetch download {}: {}", id, e),
                    };
                }
            };
            let base_dir = Path::new(&r.save_dir);
            let open_res =
                if let Some(file_path) = resolve_contained_existing(base_dir, &r.filename) {
                    open_path_with_os(&file_path, true)
                } else if let Ok(canonical_dir) = fs::canonicalize(base_dir) {
                    open_path_with_os(&canonical_dir, false)
                } else {
                    Err("Download destination folder does not exist".into())
                };
            if let Err(e) = open_res {
                return AppReply::Error { message: e };
            }
            AppReply::Success {
                action: "open_folder".into(),
                id: Some(id),
            }
        }

        ExtensionMessage::RemoveDownloadHistory { id, delete_file } => {
            let delete_on_disk = delete_file.unwrap_or(false);
            let s = match lock_store(store) {
                Ok(guard) => guard,
                Err(reply) => return *reply,
            };
            let maybe_record = match s.get_download(id) {
                Ok(rec) => rec,
                Err(e) => {
                    return AppReply::Error {
                        message: format!("Failed to fetch download {}: {}", id, e),
                    };
                }
            };
            if let Err(e) = s.delete_download(id) {
                return AppReply::Error {
                    message: format!("Failed to remove download {}: {}", id, e),
                };
            }
            if delete_on_disk {
                if let Some(r) = maybe_record {
                    let base_dir = PathBuf::from(&r.save_dir);
                    for name in [r.filename.clone(), format!("{}.edmpart", r.filename)] {
                        if let Some(target_file) = resolve_contained_existing(&base_dir, &name) {
                            if let Err(e) = fs::remove_file(&target_file) {
                                if e.kind() != std::io::ErrorKind::NotFound {
                                    return AppReply::Error {
                                        message: format!(
                                            "Removed DB record but failed to delete {}: {}",
                                            target_file.display(),
                                            e
                                        ),
                                    };
                                }
                            }
                        }
                    }
                }
            }
            AppReply::Success {
                action: "remove_history".into(),
                id: Some(id),
            }
        }

        _ => AppReply::Error {
            message: "Unsupported message type".into(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_store() -> Arc<Mutex<Store>> {
        Arc::new(Mutex::new(
            Store::open_in_memory().expect("in-memory store"),
        ))
    }

    #[test]
    fn validates_allowed_and_blocked_download_urls() {
        assert!(validate_add_download_url("https://example.com/a.iso", true, "URL").is_ok());
        assert!(validate_add_download_url("ftp://ftp.example.com/pub/a.tar", true, "URL").is_ok());
        assert!(validate_add_download_url("ftps://ftp.example.com/a.tar", true, "URL").is_ok());
        assert!(validate_add_download_url("sftp://host.example.com/a.tar", true, "URL").is_ok());
        assert!(validate_add_download_url(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=linux.iso",
            true,
            "URL"
        )
        .is_ok());

        assert!(validate_add_download_url("file:///etc/passwd", true, "URL").is_err());
        assert!(validate_add_download_url("javascript:alert(1)", true, "URL").is_err());
        assert!(validate_add_download_url("https://127.0.0.1/secret", true, "URL").is_err());
        assert!(validate_add_download_url("ftp://192.168.1.1/file", true, "URL").is_err());
        assert!(validate_add_download_url("magnet:?dn=missing-xt", true, "URL").is_err());
        assert!(validate_add_download_url(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567",
            false,
            "final URL"
        )
        .is_err());
    }

    #[test]
    fn reads_min_size_and_save_dir_from_app_settings() {
        let settings = serde_json::json!({
            "browser": { "minSize": 2048 },
            "downloads": { "defaultDirectory": "D:\\EDM-Default" },
            "storage": { "folderMode": "auto" },
            "categories": [
                {
                    "id": "video",
                    "name": "Video",
                    "enabled": true,
                    "extensions": ["mp4", ".mkv"],
                    "destinationDirectory": "E:\\Videos"
                }
            ]
        });
        assert_eq!(read_min_size_from_settings(Some(&settings)), 2048);
        assert_eq!(read_min_size_from_settings(None), DEFAULT_MIN_CAPTURE_BYTES);

        let (dir_vid, cat_vid) = resolve_bridge_destination(Some(&settings), "movie.mkv");
        assert_eq!(dir_vid, PathBuf::from("E:\\Videos"));
        assert_eq!(cat_vid, "Video");

        let (dir_doc, cat_doc) = resolve_bridge_destination(Some(&settings), "notes.pdf");
        assert_eq!(dir_doc, PathBuf::from("D:\\EDM-Default"));
        assert_eq!(cat_doc, "Documents");

        let flat_settings = serde_json::json!({
            "downloads": { "defaultDirectory": "D:\\Flat" },
            "storage": { "folderMode": "flat" },
            "categories": [
                {
                    "id": "video",
                    "name": "Video",
                    "enabled": true,
                    "extensions": ["mp4"],
                    "destinationDirectory": "E:\\Videos"
                }
            ]
        });
        let (dir_flat, cat_flat) = resolve_bridge_destination(Some(&flat_settings), "clip.mp4");
        assert_eq!(dir_flat, PathBuf::from("D:\\Flat"));
        assert_eq!(cat_flat, "Video");
    }

    #[tokio::test]
    async fn retry_download_requeues_with_zero_connections() {
        let store = test_store();
        let id = Uuid::new_v4();
        {
            let s = store.lock().unwrap();
            s.insert_download(&DownloadRecord {
                id,
                url: "https://example.com/file.bin".into(),
                final_url: None,
                filename: "file.bin".into(),
                save_dir: "D:\\Downloads".into(),
                category: "Programs".into(),
                state: DownloadState::Failed,
                size_total: Some(100),
                size_done: 10,
                resumable: true,
                etag: None,
                last_modified: None,
                content_type: None,
                referer: None,
                user_agent: None,
                connections: 8,
                created_at: Utc::now(),
                error_msg: Some("timeout".into()),
            })
            .unwrap();
            s.update_download_state(id, DownloadState::Failed, Some("timeout"))
                .unwrap();
        }

        let reply =
            handle_message_with_options(ExtensionMessage::RetryDownload { id }, &store, true).await;
        assert!(matches!(reply, AppReply::Success { .. }));

        let rec = store.lock().unwrap().get_download(id).unwrap().unwrap();
        assert_eq!(rec.state, DownloadState::Queued);
        assert_eq!(rec.connections, 0);
        assert_eq!(rec.error_msg, None);
    }

    #[tokio::test]
    async fn add_download_accepts_magnet_and_derives_dn_filename() {
        let store = test_store();
        let reply = handle_message_with_options(
            ExtensionMessage::AddDownload {
                url: "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=ubuntu.iso"
                    .into(),
                final_url: None,
                referrer: None,
                user_agent: None,
                cookies: Vec::new(),
                filename: None,
                mime: None,
                size: None,
                tab_url: None,
                source: None,
            },
            &store,
            true,
        )
        .await;
        let AppReply::Accepted { id } = reply else {
            panic!("expected Accepted, got {:?}", reply);
        };
        let rec = store.lock().unwrap().get_download(id).unwrap().unwrap();
        assert_eq!(rec.filename, "ubuntu.iso");
        assert_eq!(rec.state, DownloadState::Queued);
        assert_eq!(rec.connections, 0);
    }
}
