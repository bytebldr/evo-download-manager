use edm_ipc::DownloadState;
use std::sync::atomic::Ordering;
use tauri::{command, Manager, State};

use crate::state::AppState;

pub static IS_QUITTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[command]
pub fn app_minimize(window: tauri::WebviewWindow) {
    let _ = window.minimize();
    crate::os::trim_process_working_set();
}

#[command]
pub fn app_toggle_maximize(window: tauri::WebviewWindow) {
    if let Ok(is_max) = window.is_maximized() {
        if is_max {
            let _ = window.unmaximize();
        } else {
            let _ = window.maximize();
        }
    } else {
        let _ = window.maximize();
    }
}

#[command]
pub async fn app_close(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    if crate::lifecycle::RuntimeMode::from_args(&args).is_lifecycle_wizard() {
        std::process::exit(0);
    }

    if window.label() != "main" {
        let _ = window.destroy();
        crate::os::trim_process_working_set();
        return Ok(());
    }

    let close_to_tray = if let Ok(Some(json_str)) = state.store.get_setting("app_settings") {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&json_str) {
            val.get("general")
                .and_then(|g| g.get("minimizeToTray"))
                .and_then(|m| m.as_bool())
                .unwrap_or(true)
        } else {
            true
        }
    } else {
        true
    };

    if close_to_tray {
        tracing::info!("Destroying main window on close-to-tray to reclaim WebView2 RAM");
        let _ = window.destroy();
        let active_count = {
            let tasks = state.tasks.lock().unwrap_or_else(|e| e.into_inner());
            tasks
                .values()
                .filter(|h| !h.cancelled.load(Ordering::Relaxed))
                .count()
        };
        state
            .lifecycle
            .check_lifecycle_step(active_count, false)
            .await;
        crate::os::trim_process_working_set();
    } else {
        trigger_graceful_quit(window.app_handle().clone(), state.inner().clone());
    }
    Ok(())
}

#[command]
pub fn take_pending_add_download(
    state: State<'_, AppState>,
) -> Option<crate::state::PendingAddDownload> {
    state
        .pending_add_downloads
        .lock()
        .ok()
        .and_then(|mut q| q.pop_front())
}

#[command]
pub fn app_start_dragging(window: tauri::WebviewWindow) {
    let _ = window.start_dragging();
}

pub fn trigger_graceful_quit(app_handle: tauri::AppHandle, state: AppState) {
    IS_QUITTING.store(true, Ordering::SeqCst);
    std::thread::spawn(|| {
        // Give active writers/DB checkpoints up to 2.5s to flush cleanly before force-exiting.
        std::thread::sleep(std::time::Duration::from_millis(2500));
        std::process::exit(0);
    });

    let task_handles = {
        let tasks = state.tasks.lock().unwrap_or_else(|e| e.into_inner());
        tasks.values().cloned().collect::<Vec<_>>()
    };
    for h in task_handles {
        h.cancelled.store(true, Ordering::SeqCst);
    }

    // Wait briefly for active download workers to flush buffers and persist segment positions.
    std::thread::sleep(std::time::Duration::from_millis(400));

    if let Ok(records) = state.store.list_all_downloads() {
        for r in records {
            if matches!(
                r.state,
                DownloadState::Downloading | DownloadState::Probing | DownloadState::Verifying
            ) {
                let _ = state
                    .store
                    .update_download_state(r.id, DownloadState::Paused, None);
            }
        }
    }
    let _ = state.store.checkpoint();

    app_handle.exit(0);
}
