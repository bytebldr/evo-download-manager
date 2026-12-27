mod handlers;
mod loop_runner;

pub use handlers::handle_extension_message;
pub use loop_runner::spawn_extension_bridge;

use edm_ipc::AppReply;

use crate::state::AppState;

pub(super) fn build_extension_settings_reply(store: &edm_store::Store) -> AppReply {
    let default_exts = || {
        vec![
            "zip", "iso", "exe", "msi", "7z", "tar", "gz", "mp4", "mkv", "pdf",
        ]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>()
    };

    let parsed = store
        .get_setting("app_settings")
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());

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
                            let clean = s.trim().trim_start_matches('.').to_ascii_lowercase();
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
        min_size: 1048576,
        take_over_extensions,
        excluded_domains,
    }
}

pub fn should_ask_before_download(state: &AppState) -> bool {
    state
        .store
        .get_setting("app_settings")
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| {
            v.get("downloads")
                .and_then(|d| d.get("askBeforeDownload"))
                .and_then(|b| b.as_bool())
                .or_else(|| {
                    v.get("browser")
                        .and_then(|b| b.get("confirmCapturedUrls"))
                        .and_then(|c| c.as_bool())
                })
        })
        .unwrap_or(true)
}

pub fn emit_prompt_add_download(
    state: &AppState,
    url: &str,
    filename: Option<&str>,
    size: Option<u64>,
) -> bool {
    emit_prompt_add_download_with_context(state, url, filename, size, None, None, None)
}

pub fn emit_prompt_add_download_with_context(
    state: &AppState,
    url: &str,
    filename: Option<&str>,
    size: Option<u64>,
    cookies: Option<&str>,
    referrer: Option<&str>,
    user_agent: Option<&str>,
) -> bool {
    let handle_opt = state.app_handle.lock().ok().and_then(|g| g.clone());
    if let Some(handle) = handle_opt {
        use tauri::{Emitter, Manager};

        let pending = crate::state::PendingAddDownload {
            url: url.to_string(),
            filename: filename.map(str::to_string),
            size,
            cookies: cookies.map(str::to_string),
            referrer: referrer.map(str::to_string),
            user_agent: user_agent.map(str::to_string),
        };
        if let Ok(mut queue) = state.pending_add_downloads.lock() {
            if queue.len() >= 16 {
                queue.pop_front();
            }
            queue.push_back(pending.clone());
        }

        if let Some(existing) = handle.get_webview_window("add-download") {
            let _ = existing.show();
            let _ = existing.unminimize();
            let _ = existing.set_focus();
            let _ = handle.emit_to("add-download", "prompt-add-download", &pending);
            return true;
        }

        let mut serializer = url::form_urlencoded::Serializer::new(String::new());
        serializer.append_pair("url", url);
        if let Some(fname) = filename {
            if !fname.is_empty() {
                serializer.append_pair("filename", fname);
            }
        }
        if let Some(sz) = size {
            serializer.append_pair("size", &sz.to_string());
        }
        let query = serializer.finish();
        let target_url = format!("index.html?{}#add-download", query);

        let builder = tauri::WebviewWindowBuilder::new(
            &handle,
            "add-download",
            tauri::WebviewUrl::App(target_url.into()),
        )
        .title("Add Download")
        .inner_size(540.0, 430.0)
        .center()
        .decorations(false)
        .transparent(true)
        .resizable(false)
        .always_on_top(true)
        .focused(true)
        .visible(true);

        match builder.build() {
            Ok(win) => {
                let _ = win.set_focus();
                return true;
            }
            Err(e) => {
                tracing::error!("Failed to build add-download popup window: {}", e);
                return false;
            }
        }
    }
    false
}

/// Waits briefly for `state.app_handle` during early startup and dispatches WebView2 creation onto the main thread.
pub async fn emit_prompt_add_download_async(
    state: &AppState,
    url: &str,
    filename: Option<&str>,
    size: Option<u64>,
    cookies: Option<&str>,
    referrer: Option<&str>,
    user_agent: Option<&str>,
) -> bool {
    let mut handle_opt = state.app_handle.lock().ok().and_then(|g| g.clone());
    if handle_opt.is_none() {
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            state.app_ready.notified(),
        )
        .await;
        handle_opt = state.app_handle.lock().ok().and_then(|g| g.clone());
    }

    let Some(handle) = handle_opt else {
        return false;
    };

    let state_clone = state.clone();
    let url_owned = url.to_string();
    let filename_owned = filename.map(str::to_string);
    let cookies_owned = cookies.map(str::to_string);
    let referrer_owned = referrer.map(str::to_string);
    let user_agent_owned = user_agent.map(str::to_string);
    let (tx, rx) = tokio::sync::oneshot::channel();

    if handle
        .run_on_main_thread(move || {
            let ok = emit_prompt_add_download_with_context(
                &state_clone,
                &url_owned,
                filename_owned.as_deref(),
                size,
                cookies_owned.as_deref(),
                referrer_owned.as_deref(),
                user_agent_owned.as_deref(),
            );
            let _ = tx.send(ok);
        })
        .is_err()
    {
        return false;
    }

    tokio::time::timeout(std::time::Duration::from_secs(3), rx)
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or(false)
}

