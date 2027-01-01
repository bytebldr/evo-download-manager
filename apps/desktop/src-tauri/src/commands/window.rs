use edm_ipc::DownloadState;
use std::sync::atomic::Ordering;
use tauri::{command, Manager, State};

use crate::state::AppState;

pub static IS_QUITTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn should_trim_memory_on_tray(state: &AppState) -> bool {
    state
        .store
        .get_setting("edm_automation_config")
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .and_then(|v| v.get("trimMemoryOnTray").and_then(|b| b.as_bool()))
        .unwrap_or(true)
}

#[command]
pub fn app_minimize(window: tauri::WebviewWindow, state: State<'_, AppState>) {
    let _ = window.minimize();
    if should_trim_memory_on_tray(&state) {
        let _ = state.store.shrink_memory();
        crate::os::trim_process_working_set();
    }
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
        if should_trim_memory_on_tray(&state) {
            crate::os::trim_process_working_set();
        }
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
        if should_trim_memory_on_tray(&state) {
            let _ = state.store.shrink_memory();
            crate::os::trim_process_working_set();
        }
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
    if IS_QUITTING.swap(true, Ordering::SeqCst) {
        return;
    }

    // Spawn graceful shutdown off the UI thread so active workers can flush and exit cleanly.
    std::thread::spawn(move || {
        let task_handles = {
            let tasks = state.tasks.lock().unwrap_or_else(|e| e.into_inner());
            tasks.values().cloned().collect::<Vec<_>>()
        };
        for h in task_handles {
            h.cancelled.store(true, Ordering::SeqCst);
        }

        // Wait up to 4.5s for active workers to flush partial files and persist segment positions.
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(4500);
        while std::time::Instant::now() < deadline {
            let remaining = state.tasks.lock().map(|m| m.len()).unwrap_or(0);
            if remaining == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }

        match state.store.list_all_downloads() {
            Ok(records) => {
                for r in records {
                    if matches!(
                        r.state,
                        DownloadState::Downloading
                            | DownloadState::Probing
                            | DownloadState::Verifying
                    ) {
                        if let Err(e) =
                            state
                                .store
                                .update_download_state(r.id, DownloadState::Paused, None)
                        {
                            tracing::error!(
                                "Failed to mark task {} Paused during graceful quit: {}",
                                r.id,
                                e
                            );
                        }
                    }
                }
            }
            Err(e) => {
                tracing::error!("Failed to enumerate downloads during graceful quit: {}", e);
            }
        }
        if let Err(e) = state.store.checkpoint() {
            tracing::error!("SQLite WAL checkpoint failed during graceful quit: {}", e);
        }

        app_handle.exit(0);
        // Hard safety exit only if Tauri event loop stays wedged after cleanup completed.
        std::thread::sleep(std::time::Duration::from_secs(2));
        std::process::exit(0);
    });
}
