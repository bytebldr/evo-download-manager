use std::path::PathBuf;
use tauri::{command, State};

use crate::os::*;
use crate::state::AppState;

#[command]
pub async fn wake_engine(
    state: State<'_, AppState>,
    show_window: Option<bool>,
) -> Result<(), String> {
    state
        .lifecycle
        .record_wake(show_window.unwrap_or(false))
        .await;
    Ok(())
}

#[command]
pub fn get_system_downloads_dir() -> String {
    get_system_downloads_dir_internal()
}

#[command]
pub fn get_system_user_dirs() -> SystemUserDirs {
    get_system_user_dirs_internal()
}

#[command]
pub async fn send_system_notification(
    title: String,
    message: String,
    path: Option<String>,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        send_system_notification_internal(&title, &message, path.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[command]
pub async fn select_download_directory(
    default_path: Option<String>,
) -> Result<Option<String>, String> {
    select_download_directory_internal(default_path).await
}

#[command]
pub async fn select_torrent_file() -> Result<Option<String>, String> {
    select_torrent_file_internal().await
}

#[command]
pub fn get_disk_free_space(path: Option<String>) -> Result<serde_json::Value, String> {
    get_disk_free_space_internal(path)
}

pub use crate::lifecycle::{ExistingInstallationInfo, RepairReport};

#[command]
pub fn get_default_install_dir() -> String {
    crate::lifecycle::get_default_install_dir()
}

#[command]
pub async fn perform_native_installation(
    target_dir: String,
    create_desktop_shortcut: bool,
    start_on_boot: bool,
    enable_browser_integration: bool,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        crate::lifecycle::perform_native_installation(crate::lifecycle::InstallOptions {
            target_dir,
            create_desktop_shortcut,
            start_on_boot,
            enable_browser_integration,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[command]
pub fn check_existing_installation() -> ExistingInstallationInfo {
    crate::lifecycle::check_existing_installation()
}

#[command]
pub async fn perform_native_uninstallation(purge_user_data: bool) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        crate::lifecycle::perform_native_uninstallation(purge_user_data)
    })
    .await
    .map_err(|e| e.to_string())?
}

pub fn perform_silent_uninstallation() {
    crate::lifecycle::perform_silent_uninstallation();
}

#[command]
pub async fn perform_native_repair(
    repair_browser: bool,
    repair_shortcuts: bool,
    verify_binaries: bool,
) -> Result<RepairReport, String> {
    crate::lifecycle::perform_native_repair(crate::lifecycle::RepairPlan {
        repair_browser,
        repair_shortcuts,
        verify_binaries,
    })
}

#[command]
pub fn launch_main_app() -> Result<(), String> {
    let install_dir = PathBuf::from(crate::lifecycle::get_default_install_dir());
    let edm_exe = install_dir.join("EDM.exe");
    let target = if edm_exe.exists() {
        edm_exe
    } else {
        std::env::current_exe().map_err(|e| e.to_string())?
    };

    let _ = std::process::Command::new(target)
        .args(["--show-window"])
        .spawn()
        .map_err(|e| format!("Failed to spawn EDM: {}", e))?;

    std::process::exit(0);
}

fn current_peak_rss_bytes() -> Option<u64> {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct ProcessMemoryCounters {
            cb: u32,
            page_fault_count: u32,
            peak_working_set_size: usize,
            working_set_size: usize,
            quota_peak_paged_pool_usage: usize,
            quota_paged_pool_usage: usize,
            quota_peak_non_paged_pool_usage: usize,
            quota_non_paged_pool_usage: usize,
            pagefile_usage: usize,
            peak_pagefile_usage: usize,
        }

        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> *mut std::ffi::c_void;
            fn K32GetProcessMemoryInfo(
                process: *mut std::ffi::c_void,
                ppsmem_counters: *mut ProcessMemoryCounters,
                cb: u32,
            ) -> i32;
        }

        let mut counters: ProcessMemoryCounters = unsafe { std::mem::zeroed() };
        counters.cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
        let ok =
            unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
        (ok != 0).then_some(counters.peak_working_set_size as u64)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Exports a redacted diagnostic ZIP bundle under `%LOCALAPPDATA%\EDM\diagnostics\`.
#[command]
pub fn export_diagnostic_bundle(state: State<'_, AppState>) -> Result<String, String> {
    let diag_dir = match std::env::var("LOCALAPPDATA") {
        Ok(dir) => PathBuf::from(dir).join("EDM").join("diagnostics"),
        Err(_) => std::env::temp_dir().join("EDM").join("diagnostics"),
    };
    let ts = chrono::Utc::now().format("%Y%m%d_%H%M%S");
    let out_path = diag_dir.join(format!("edm-diagnostics-{}.zip", ts));

    let telemetry_history = state
        .tasks
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .values()
        .filter_map(|h| {
            h.telemetry
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone()
        })
        .collect();

    let settings_summary = state
        .store
        .get_setting("app_settings")
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .unwrap_or_else(|| serde_json::json!({}));

    let peak_rss = current_peak_rss_bytes();
    let input = edm_core::observability::DiagnosticBundleInput {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        engine_version: env!("CARGO_PKG_VERSION").to_string(),
        os_info: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        telemetry_history,
        probe_summary: serde_json::json!({
            "peak_rss_bytes": peak_rss,
        }),
        settings_summary,
        extra_logs: vec![format!("peak_rss_bytes={:?}", peak_rss)],
    };

    edm_core::observability::export_diagnostic_bundle(&out_path, &input)
        .map_err(|e| format!("Failed to export diagnostic bundle: {}", e))?;
    Ok(out_path.to_string_lossy().into_owned())
}
