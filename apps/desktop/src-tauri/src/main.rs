// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use edm_core::adaptive::AdaptiveEngine;
use edm_ipc::DownloadState;
use edm_store::Store;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::Manager;
use uuid::Uuid;

pub mod commands;
pub mod features;
pub mod lifecycle;
pub mod os;
pub mod services;
pub mod state;
pub mod updater;
pub mod websocket;
pub mod ws_server;

pub use commands::*;
pub use os::*;
pub use services::*;
pub use state::*;
pub use websocket::*;

fn init_logging() {
    let log_dir = match std::env::var("APPDATA") {
        Ok(dir) => PathBuf::from(dir).join("EDM").join("logs"),
        Err(_) => ws_server::app_data_dir().join("logs"),
    };
    let _ = std::fs::create_dir_all(&log_dir);

    let file_appender = tracing_appender::rolling::daily(&log_dir, "edm.log");
    let (non_blocking, _guard) = tracing_appender::non_blocking(file_appender);
    Box::leak(Box::new(_guard));

    let subscriber = tracing_subscriber::fmt()
        .with_writer(non_blocking)
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive(tracing::Level::INFO.into()),
        )
        .finish();

    let _ = tracing::subscriber::set_global_default(subscriber);

    // Register panic hook
    std::panic::set_hook(Box::new(|info| {
        let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
            s.to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            format!("{:?}", info)
        };
        tracing::error!("PANIC DETECTED: {} at {:?}", msg, info.location());
    }));
}

fn lock_unpoisoned<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| {
        tracing::warn!("Mutex poisoned; recovering inner state");
        e.into_inner()
    })
}

fn get_db_path() -> PathBuf {
    let p = ws_server::app_data_dir();
    if let Err(e) = std::fs::create_dir_all(&p) {
        tracing::warn!("Failed to create app data directory {:?}: {}", p, e);
    }
    p.join("store.db")
}

fn show_fatal_db_error(msg: &str) {
    #[cfg(windows)]
    unsafe {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "user32")]
        extern "system" {
            fn MessageBoxW(
                hwnd: *mut std::ffi::c_void,
                text: *const u16,
                caption: *const u16,
                utype: u32,
            ) -> i32;
        }
        let text: Vec<u16> = std::ffi::OsStr::new(msg)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let caption: Vec<u16> = std::ffi::OsStr::new("EDM Database Error")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), caption.as_ptr(), 0x10);
    }
    eprintln!("{}", msg);
}

fn open_persistent_store() -> Store {
    let path = get_db_path();
    match Store::open(&path) {
        Ok(s) => s,
        Err(first_err) => {
            tracing::warn!(
                "Initial open of persistent store at {:?} failed ({}); retrying once...",
                path,
                first_err
            );
            std::thread::sleep(std::time::Duration::from_millis(250));
            match Store::open(&path) {
                Ok(s) => s,
                Err(e) => {
                    tracing::error!(
                        "Failed to open persistent store at {:?}: {}; refusing silent in-memory fallback to protect user data",
                        path,
                        e
                    );
                    show_fatal_db_error(&format!(
                        "EDM could not open its database at:\n{}\n\nYour existing file was left untouched.\nError: {}",
                        path.display(),
                        e
                    ));
                    std::process::exit(1);
                }
            }
        }
    }
}

static LAST_FLYOUT_BLUR_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LAST_FLYOUT_OPEN_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn epoch_ms_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

mod tray;
use tray::toggle_tray_flyout;

fn main() {
    #[cfg(windows)]
    crate::os::assets::ensure_runtime_environment();

    let t_boot = std::time::Instant::now();
    let args: Vec<String> = std::env::args().collect();
    if args
        .iter()
        .any(|a| a == "--clean-uninstall" || a == "--purge-data")
    {
        #[cfg(windows)]
        crate::commands::system::perform_silent_uninstallation();
        return;
    }

    init_logging();
    let redacted_args: Vec<&str> = args
        .iter()
        .map(|a| a.split('?').next().unwrap_or(a.as_str()))
        .collect();
    tracing::info!("EDM starting up. Args: {:?}", redacted_args);

    #[cfg(windows)]
    set_app_user_model_id();

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .expect("Failed to initialize Tokio runtime");

    let rt_handle = rt.handle().clone();

    let t_db = std::time::Instant::now();
    let store = open_persistent_store();
    tracing::info!("[PERF] Persistent store opened in {:?}", t_db.elapsed());
    let engine = Arc::new(AdaptiveEngine::new(store.clone()));

    let token = ws_server::get_or_create_token();
    let (create_task_tx, mut create_task_rx) =
        tokio::sync::mpsc::channel::<ws_server::CreateTaskCommand>(64);
    let (action_tx, mut action_rx) = tokio::sync::mpsc::channel::<ws_server::ActionCommand>(64);
    let (refresh_task_tx, mut refresh_task_rx) =
        tokio::sync::mpsc::channel::<ws_server::RefreshTaskCommand>(64);
    let (probe_media_tx, mut probe_media_rx) =
        tokio::sync::mpsc::channel::<ws_server::ProbeMediaCommand>(64);

    let ws_manager = Arc::new(ws_server::WsManager::new(
        token,
        ws_server::EXTENSION_ID.to_string(),
        store.clone(),
        create_task_tx,
        action_tx,
        refresh_task_tx,
        probe_media_tx,
    ));

    let lifecycle = Arc::new(lifecycle::LifecycleManager::new(
        store.clone(),
        ws_manager.clone(),
    ));

    let power_countdown = Arc::new(features::PowerCountdownController::new());
    let startup_speed_limit = store
        .get_setting("app_settings")
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .and_then(|v| {
            v.get("downloads")
                .and_then(|d| d.get("globalSpeedLimitBytesPerSecond"))
                .or_else(|| {
                    v.get("network")
                        .and_then(|n| n.get("globalSpeedLimitBytesPerSecond"))
                })
                .and_then(|n| n.as_u64())
        })
        .unwrap_or(0);
    let global_limiter = Arc::new(edm_core::TokenBucketLimiter::new(startup_speed_limit));

    // Startup crash recovery: Reset interrupted 'Downloading', 'Probing', or 'Verifying' tasks to 'Paused'
    if let Ok(records) = store.list_all_downloads() {
        let mut recovered = 0usize;
        for r in records {
            if r.state == DownloadState::Downloading
                || r.state == DownloadState::Probing
                || r.state == DownloadState::Verifying
            {
                let _ = store.update_download_state(
                    r.id,
                    DownloadState::Paused,
                    Some("Interrupted (power/app closed) — ready to resume"),
                );
                recovered += 1;
            }
        }
        if recovered > 0 {
            tracing::info!(
                "Recovered {} interrupted download(s) to Paused state",
                recovered
            );
        }
    }

    let app_state = AppState {
        store,
        engine,
        tasks: Arc::new(Mutex::new(HashMap::new())),
        rt_handle: rt_handle.clone(),
        ws_manager: ws_manager.clone(),
        tray_handle: Arc::new(Mutex::new(None)),
        app_handle: Arc::new(Mutex::new(None)),
        app_ready: Arc::new(tokio::sync::Notify::new()),
        pending_add_downloads: Arc::new(Mutex::new(std::collections::VecDeque::new())),
        lifecycle: lifecycle.clone(),
        power_countdown,
        global_limiter,
    };

    let runtime_mode = lifecycle::RuntimeMode::from_args(&args);

    // Fast-path: Start WebSocket Server on 127.0.0.1:14370 FIRST (except in lifecycle wizard modes)
    if !runtime_mode.is_lifecycle_wizard() {
        let ws_mgr_srv = ws_manager.clone();
        let t_ws = t_boot;
        rt_handle.spawn(async move {
            ws_mgr_srv.sync_from_store().await;
            tracing::info!("[PERF] Port 14370 ready in {:?}", t_ws.elapsed());
            ws_server::start_ws_server(ws_mgr_srv).await;
        });

        spawn_extension_bridge(app_state.clone(), rt_handle.clone());
        services::download_manager::spawn_missing_file_reconciler(
            app_state.clone(),
            rt_handle.clone(),
        );
    }

    // Register Native Messaging Host and provision extension files immediately on boot (normal mode only)
    #[cfg(windows)]
    if !runtime_mode.is_lifecycle_wizard() {
        register_native_messaging_host();
        let _ = prepare_extension_files_internal();
    }

    // Background Queue Scheduler loop (evaluates every 10 seconds, normal mode only)
    if !runtime_mode.is_lifecycle_wizard() {
        let queue_state = app_state.clone();
        rt_handle.spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(10));
            loop {
                interval.tick().await;
                services::download_manager::try_start_next_queued(&queue_state);
            }
        });
    }

    // Register OS suspend/resume notifications (S3 and Modern Standby on Windows; no-op elsewhere).
    const SLEEP_PAUSE_REASON: &str = "Paused during system sleep — will resume on wake";
    let suspended_ids: Arc<Mutex<Vec<Uuid>>> = Arc::new(Mutex::new(Vec::new()));
    let power_state = app_state.clone();
    let _suspend_resume_guard = if !runtime_mode.is_lifecycle_wizard() {
        lifecycle::platform::register_suspend_resume_notifications(move |event| match event {
            lifecycle::platform::PowerEvent::Suspend => {
                let mut paused_now = Vec::new();
                {
                    let tasks = lock_unpoisoned(&power_state.tasks);
                    for (id_str, handle) in tasks.iter() {
                        if !handle.cancelled.load(Ordering::Relaxed) {
                            handle.cancelled.store(true, Ordering::SeqCst);
                            if let Ok(uid) = Uuid::parse_str(id_str) {
                                paused_now.push(uid);
                            }
                        }
                    }
                }
                for uid in &paused_now {
                    if let Err(e) = power_state.store.update_download_state(
                        *uid,
                        DownloadState::Paused,
                        Some(SLEEP_PAUSE_REASON),
                    ) {
                        tracing::error!("Failed to mark task {} paused on suspend: {}", uid, e);
                    }
                }
                if !paused_now.is_empty() {
                    let mut saved = lock_unpoisoned(&suspended_ids);
                    for uid in paused_now {
                        if !saved.contains(&uid) {
                            saved.push(uid);
                        }
                    }
                    tracing::info!("System suspending: paused {} active task(s)", saved.len());
                }
                if let Err(e) = power_state.store.checkpoint() {
                    tracing::error!("SQLite checkpoint failed on system suspend: {}", e);
                }
            }
            lifecycle::platform::PowerEvent::Resume => {
                let to_resume: Vec<Uuid> = {
                    let mut saved = lock_unpoisoned(&suspended_ids);
                    std::mem::take(&mut *saved)
                };
                if to_resume.is_empty() {
                    return;
                }
                tracing::info!(
                    "System resumed: waiting 3s for network before restoring {} task(s)",
                    to_resume.len()
                );
                let resume_state = power_state.clone();
                power_state.rt_handle.spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                    let mut requeued = 0usize;
                    for uid in to_resume {
                        // Only auto-resume tasks still paused by suspend (respect manual user pause/cancel).
                        if let Ok(Some(rec)) = resume_state.store.get_download(uid) {
                            if rec.state == DownloadState::Paused
                                && rec.error_msg.as_deref() == Some(SLEEP_PAUSE_REASON)
                            {
                                if let Err(e) = resume_state.store.update_download_state(
                                    uid,
                                    DownloadState::Queued,
                                    None,
                                ) {
                                    tracing::error!(
                                        "Failed to requeue task {} after resume: {}",
                                        uid,
                                        e
                                    );
                                } else {
                                    requeued += 1;
                                }
                            }
                        }
                    }
                    if requeued > 0 {
                        tracing::info!("Requeued {} task(s) after system wake", requeued);
                        services::download_manager::try_start_next_queued(&resume_state);
                    }
                });
            }
        })
    } else {
        None
    };

    // Background lifecycle monitoring loop (checks every 15 seconds, normal mode only)
    if !runtime_mode.is_lifecycle_wizard() {
        let lc_monitor = lifecycle.clone();
        let tasks_monitor = app_state.tasks.clone();
        rt_handle.spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(15));
            loop {
                interval.tick().await;
                let active_count = {
                    let mut count = 0;
                    if let Ok(tasks) = tasks_monitor.lock() {
                        for handle in tasks.values() {
                            if !handle.cancelled.load(Ordering::Relaxed) {
                                count += 1;
                            }
                        }
                    }
                    count
                };
                lc_monitor.check_lifecycle_step(active_count, false).await;
            }
        });
    }

    // Inbound WebSocket Task Creator Loop
    let create_state = app_state.clone();
    rt_handle.spawn(async move {
        while let Some(cmd) = create_task_rx.recv().await {
            let trimmed_url = cmd.url.trim().to_ascii_lowercase();
            if trimmed_url.starts_with("file:")
                || !(trimmed_url.starts_with("http://")
                    || trimmed_url.starts_with("https://")
                    || trimmed_url.starts_with("ftp://")
                    || trimmed_url.starts_with("ftps://")
                    || trimmed_url.starts_with("sftp://")
                    || trimmed_url.starts_with("magnet:")
                    || trimmed_url.starts_with("ed2k://"))
            {
                let _ = cmd.resp_tx.send(Err(
                    "Security violation: local paths and unsupported schemes are rejected from browser clients".to_string(),
                ));
                continue;
            }
            let cookie_header = if !cmd.cookies.is_empty() {
                Some(
                    cmd.cookies
                        .iter()
                        .map(|c| format!("{}={}", c.name, c.value))
                        .collect::<Vec<_>>()
                        .join("; "),
                )
            } else {
                None
            };
            let id = Uuid::new_v4();
            if services::extension_bridge::should_ask_before_download(&create_state) {
                let prompted = services::extension_bridge::emit_prompt_add_download_async(
                    &create_state,
                    &cmd.url,
                    cmd.filename.as_deref(),
                    None,
                    cookie_header.as_deref(),
                    cmd.referrer.as_deref(),
                    cmd.user_agent.as_deref(),
                )
                .await;
                if prompted {
                    let _ = cmd.resp_tx.send(Ok(None));
                } else {
                    let _ = cmd.resp_tx.send(Err(
                        "Failed to open Add Download confirmation window".to_string(),
                    ));
                }
                continue;
            }
            let res = execute_download(
                &create_state,
                id,
                cmd.url,
                cmd.filename,
                None,
                None,
                None,
                cookie_header,
                cmd.referrer,
                cmd.user_agent,
            );
            let _ = cmd.resp_tx.send(res.map(|(u, _)| Some(u.to_string())));
        }
    });

    // Inbound WebSocket Task Actions Loop
    let action_state = app_state.clone();
    rt_handle.spawn(async move {
        while let Some(cmd) = action_rx.recv().await {
            let res = match cmd.action.as_str() {
                "pause" => {
                    if let Ok(id_uuid) = Uuid::parse_str(&cmd.id) {
                        {
                            let mut tasks = lock_unpoisoned(&action_state.tasks);
                            if let Some(t) = tasks.remove(&cmd.id) {
                                t.cancelled.store(true, Ordering::Relaxed);
                            }
                        }
                        if let Err(e) = action_state.store.update_download_state(
                            id_uuid,
                            DownloadState::Paused,
                            None,
                        ) {
                            Err(format!("Failed to pause task: {}", e))
                        } else {
                            let (done, total) = action_state
                                .store
                                .get_download(id_uuid)
                                .ok()
                                .flatten()
                                .map(|r| (r.size_done, r.size_total))
                                .unwrap_or((0, None));
                            action_state
                                .ws_manager
                                .update_task_progress(&cmd.id, done, total, 0, "paused")
                                .await;
                            services::download_manager::try_start_next_queued(&action_state);
                            Ok(())
                        }
                    } else {
                        Err("Invalid task id".into())
                    }
                }
                "resume" => {
                    if let Ok(id_uuid) = Uuid::parse_str(&cmd.id) {
                        match action_state.store.get_download(id_uuid) {
                            Ok(Some(_)) => {
                                if let Err(e) = action_state.store.update_download_state(
                                    id_uuid,
                                    DownloadState::Queued,
                                    None,
                                ) {
                                    Err(format!("Failed to resume task: {}", e))
                                } else {
                                    services::download_manager::try_start_next_queued(
                                        &action_state,
                                    );
                                    Ok(())
                                }
                            }
                            Ok(None) => Err("Task not found".into()),
                            Err(e) => Err(format!("Database error: {}", e)),
                        }
                    } else {
                        Err("Invalid task id".into())
                    }
                }
                "cancel" => {
                    if let Ok(id_uuid) = Uuid::parse_str(&cmd.id) {
                        {
                            let mut tasks = lock_unpoisoned(&action_state.tasks);
                            if let Some(t) = tasks.remove(&cmd.id) {
                                t.cancelled.store(true, Ordering::Relaxed);
                            }
                        }
                        if let Err(e) = action_state.store.update_download_state(
                            id_uuid,
                            DownloadState::Cancelled,
                            Some("Cancelled by user"),
                        ) {
                            Err(format!("Failed to cancel task: {}", e))
                        } else {
                            let (done, total) = action_state
                                .store
                                .get_download(id_uuid)
                                .ok()
                                .flatten()
                                .map(|r| (r.size_done, r.size_total))
                                .unwrap_or((0, None));
                            action_state
                                .ws_manager
                                .update_task_progress(&cmd.id, done, total, 0, "cancelled")
                                .await;
                            services::download_manager::try_start_next_queued(&action_state);
                            Ok(())
                        }
                    } else {
                        Err("Invalid task id".into())
                    }
                }
                "remove" => {
                    let delete_file = if cmd.delete_file {
                        true
                    } else {
                        action_state
                            .store
                            .get_setting("app_settings")
                            .ok()
                            .flatten()
                            .and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok())
                            .and_then(|v| {
                                v.get("general")
                                    .and_then(|g| g.get("deletePreference"))
                                    .or_else(|| v.get("deletePreference"))
                                    .and_then(|p| p.as_str())
                                    .map(|p| p == "delete_file")
                            })
                            .unwrap_or(false)
                    };
                    remove_download_task(&action_state, &cmd.id, delete_file).await
                }
                "open_file" => {
                    let live_tasks = action_state.ws_manager.get_live_tasks();
                    let live = live_tasks.read().await;
                    if let Some(t) = live.get(&cmd.id) {
                        ws_server::secure_open_file(&t.save_dir, &t.filename, &t.status)
                    } else if let Ok(id_uuid) = Uuid::parse_str(&cmd.id) {
                        match action_state.store.get_download(id_uuid) {
                            Ok(Some(r)) => {
                                let status = match r.state {
                                    DownloadState::Completed => "completed",
                                    _ => "downloading",
                                };
                                ws_server::secure_open_file(
                                    &PathBuf::from(r.save_dir),
                                    &r.filename,
                                    status,
                                )
                            }
                            Ok(None) => Err("Task not found".into()),
                            Err(e) => Err(format!("Database error: {}", e)),
                        }
                    } else {
                        Err("Task not found".into())
                    }
                }
                "open_folder" => {
                    let live_tasks = action_state.ws_manager.get_live_tasks();
                    let live = live_tasks.read().await;
                    if let Some(t) = live.get(&cmd.id) {
                        ws_server::secure_open_folder(&t.save_dir, &t.filename)
                    } else if let Ok(id_uuid) = Uuid::parse_str(&cmd.id) {
                        match action_state.store.get_download(id_uuid) {
                            Ok(Some(r)) => ws_server::secure_open_folder(
                                &PathBuf::from(r.save_dir),
                                &r.filename,
                            ),
                            Ok(None) => Err("Task not found".into()),
                            Err(e) => Err(format!("Database error: {}", e)),
                        }
                    } else {
                        Err("Task not found".into())
                    }
                }
                _ => Err("Unsupported action".into()),
            };
            let _ = cmd.resp_tx.send(res);
        }
    });

    // Inbound WebSocket Task Refresh Loop
    let refresh_state = app_state.clone();
    rt_handle.spawn(async move {
        while let Some(cmd) = refresh_task_rx.recv().await {
            if let Ok(id_uuid) = Uuid::parse_str(&cmd.task_id) {
                let res = features::validate_and_refresh_link(
                    &refresh_state.store,
                    id_uuid,
                    &cmd.new_url,
                    cmd.headers.as_ref(),
                )
                .await;
                match res {
                    Ok(task) => {
                        let exec_res = execute_download(
                            &refresh_state,
                            task.id,
                            task.url,
                            Some(task.filename),
                            Some(PathBuf::from(task.save_dir)),
                            Some(task.connections),
                            task.size_total,
                            None,
                            task.referer,
                            task.user_agent,
                        )
                        .map(|_| ());
                        let _ = cmd.resp_tx.send(exec_res);
                    }
                    Err(e) => {
                        let _ = cmd.resp_tx.send(Err(e));
                    }
                }
            } else {
                let _ = cmd.resp_tx.send(Err("Invalid task UUID".into()));
            }
        }
    });

    // Inbound WebSocket Media Prober Loop
    rt_handle.spawn(async move {
        while let Some(cmd) = probe_media_rx.recv().await {
            let res = features::probe_media(&cmd.media_url).await;
            let _ = cmd.resp_tx.send(res.map(|r| (r.variants, r.is_drm)));
        }
    });

    // Helper to inspect CLI targets (magnet links, .torrent files, or URLs) from cold start or single-instance wake
    fn handle_cli_arguments(app: &tauri::AppHandle, args: &[String]) {
        let state = app.state::<AppState>();
        for arg in args {
            let trimmed = arg.trim().trim_matches('"');
            if trimmed.starts_with('-') || trimmed.is_empty() || trimmed.ends_with(".exe") {
                continue;
            }

            let lower = trimmed.to_ascii_lowercase();
            let is_magnet = lower.starts_with("magnet:");
            let is_torrent = lower.split('?').next().unwrap_or("").ends_with(".torrent")
                || std::path::Path::new(trimmed)
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("torrent"));
            let is_url = lower.starts_with("http://") || lower.starts_with("https://");

            if is_magnet || is_torrent || is_url {
                tracing::info!("Received CLI download target: {}", trimmed);
                let id = Uuid::new_v4();
                let target_url = trimmed.to_string();
                let state_ref = state.inner().clone();
                state.rt_handle.spawn(async move {
                    let _ = services::download_manager::execute_download(
                        &state_ref, id, target_url, None, None, None, None, None, None, None,
                    );
                });

                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.show();
                    let _ = win.unminimize();
                    let _ = win.set_focus();
                }
                break;
            }
        }
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            let is_autostart = argv.iter().any(|arg| arg == "--autostart");
            let is_background = argv.iter().any(|arg| arg == "--background" || arg == "--listener-only");
            let show_window = argv.iter().any(|arg| arg == "--show-window");

            let state = app.state::<AppState>();
            let lc = state.lifecycle.clone();

            if !is_autostart && (!is_background || show_window) {
                state.rt_handle.spawn(async move {
                    lc.record_wake(true).await;
                });
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.unminimize();
                    let _ = win.show();
                    let _ = win.set_focus();
                }
            } else {
                state.rt_handle.spawn(async move {
                    lc.record_wake(false).await;
                });
            }

            handle_cli_arguments(app, &argv);
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--autostart"]),
        ))
        .setup(|app| {
            let app_state_ref = app.state::<AppState>();
            app_state_ref.lifecycle.set_app_handle(app.handle().clone());
            *lock_unpoisoned(&app_state_ref.app_handle) = Some(app.handle().clone());
            app_state_ref.app_ready.notify_waiters();

            // Post-update verification: check if previous OTA update actually reached target version
            if let Ok(Some(pending)) = app_state_ref.store.get_setting("pending_update_version") {
                if !pending.is_empty() {
                    let _ = app_state_ref.store.set_setting("pending_update_version", "");
                    let current = env!("CARGO_PKG_VERSION");
                    if updater::parse_version(&pending).is_some()
                        && updater::is_newer_version(&pending, current)
                    {
                        tracing::warn!(
                            "Post-update verification WARNING: running v{} is still older than target v{}",
                            current,
                            pending
                        );
                    } else {
                        tracing::info!(
                            "Post-update verification: running v{}, previous target '{}'",
                            current,
                            pending
                        );
                    }
                }
            }

            let args: Vec<String> = std::env::args().collect();
            let runtime_mode = lifecycle::RuntimeMode::from_args(&args);
            let is_autostart_boot = args.iter().any(|arg| arg == "--autostart");
            let is_background_boot = args.iter().any(|arg| arg == "--background" || arg == "--listener-only");
            let show_window = args.iter().any(|arg| arg == "--show-window");

            if let Some(window) = app.get_webview_window("main") {
                if let Ok(icon) =
                    tauri::image::Image::from_bytes(include_bytes!("../icons/128x128.png"))
                {
                    let _ = window.set_icon(icon);
                }

                if let Some(hash) = runtime_mode.hash_route() {
                    // Modern lifecycle wizard mode (Setup, Repair, Update, Uninstall): fixed 680×440 non-resizable, centred
                    let _ = window.set_size(tauri::Size::Logical(tauri::LogicalSize {
                        width: 680.0,
                        height: 440.0,
                    }));
                    let _ = window.set_resizable(false);
                    let _ = window.center();
                    let _ = window.show();
                    let _ = window.eval(format!("window.location.hash = '{}'", hash));
                    tracing::info!("EDM launched in {:?} mode ({})", runtime_mode, hash);
                } else if (is_autostart_boot || is_background_boot) && !show_window {
                    tracing::info!(
                        "EDM started in background mode; destroying main webview to conserve RAM"
                    );
                    let _ = window.destroy();
                    crate::os::trim_process_working_set();
                } else {
                    let _ = window.set_resizable(true);
                    let _ = window.set_min_size(Some(tauri::Size::Logical(tauri::LogicalSize {
                        width: 950.0,
                        height: 660.0,
                    })));
                    let _ = window.set_size(tauri::Size::Logical(tauri::LogicalSize {
                        width: 950.0,
                        height: 660.0,
                    }));
                    let _ = window.center();
                    let _ = window.show();
                    let _ = window.set_focus();
                    tracing::info!(
                        "Main desktop window successfully loaded: {:?}",
                        window.url()
                    );
                }
            }

            handle_cli_arguments(&app.handle().clone(), &args);

            // Tray Icon Setup (only in normal app mode, NOT in lifecycle wizard mode)
            if !runtime_mode.is_lifecycle_wizard() {
                let open_i = MenuItem::with_id(app, "open", "Open EDM", true, None::<&str>)?;
                let pause_all_i = MenuItem::with_id(app, "pause_all", "Pause all", true, None::<&str>)?;
                let resume_all_i =
                    MenuItem::with_id(app, "resume_all", "Resume all", true, None::<&str>)?;
                let settings_i = MenuItem::with_id(app, "settings", "Settings", true, None::<&str>)?;
                let quit_i = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;

                let tray_menu = Menu::with_items(
                    app,
                    &[&open_i, &pause_all_i, &resume_all_i, &settings_i, &quit_i],
                )?;

                let tray_icon_bytes = include_bytes!("../icons/icon.ico");
                let icon_img = tauri::image::Image::from_bytes(tray_icon_bytes).map_err(|e| {
                    tauri::Error::Anyhow(anyhow::anyhow!("Failed to parse icon.ico: {}", e))
                })?;

                let tray = TrayIconBuilder::new()
                    .icon(icon_img)
                    .tooltip("EDM — Evo Download Manager")
                    .menu(&tray_menu)
                    .show_menu_on_left_click(false)
                    .on_menu_event(move |app, event| match event.id.as_ref() {
                        "open" => {
                            let state = app.state::<AppState>();
                            let lc = state.lifecycle.clone();
                            state.rt_handle.spawn(async move {
                                lc.record_wake(true).await;
                            });
                        }
                        "pause_all" => {
                            let state = app.state::<AppState>();
                            let tasks = lock_unpoisoned(&state.tasks);
                            for handle in tasks.values() {
                                handle.cancelled.store(true, Ordering::SeqCst);
                            }
                        }
                        "resume_all" => {
                            let state = app.state::<AppState>();
                            if let Ok(records) = state.store.list_all_downloads() {
                                for r in records {
                                    if r.state == DownloadState::Paused {
                                        let _ = state.store.update_download_state(
                                            r.id,
                                            DownloadState::Queued,
                                            None,
                                        );
                                    }
                                }
                                services::download_manager::try_start_next_queued(&state);
                            }
                        }
                        "settings" => {
                            let state = app.state::<AppState>();
                            let lc = state.lifecycle.clone();
                            let app_cb = app.clone();
                            state.rt_handle.spawn(async move {
                                lc.record_wake(true).await;
                                if let Some(win) = app_cb.get_webview_window("main") {
                                    let _ = win.eval("window.location.hash = '#settings'");
                                }
                            });
                        }
                        "quit" => {
                            let state = app.state::<AppState>();
                            if let Err(e) = state.store.checkpoint() {
                                tracing::error!("SQLite checkpoint failed on tray quit: {}", e);
                            }
                            trigger_graceful_quit(app.clone(), state.inner().clone());
                        }
                        _ => {}
                    })
                    .on_tray_icon_event(|tray, event| match event {
                        TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            rect,
                            ..
                        } => {
                            let app = tray.app_handle().clone();
                            let app_cb = app.clone();
                            let _ = app.run_on_main_thread(move || {
                                toggle_tray_flyout(&app_cb, rect);
                            });
                        }
                        TrayIconEvent::DoubleClick {
                            button: MouseButton::Left,
                            ..
                        } => {
                            if let Some(flyout) = tray.app_handle().get_webview_window("tray-flyout") {
                                let _ = flyout.destroy();
                                crate::os::trim_process_working_set();
                            }
                            let state = tray.app_handle().state::<AppState>();
                            let lc = state.lifecycle.clone();
                            state.rt_handle.spawn(async move {
                                lc.record_wake(true).await;
                            });
                        }
                        _ => {}
                    })
                    .build(app)?;

                *lock_unpoisoned(&app_state_ref.tray_handle) = Some(tray.clone());
                *lock_unpoisoned(&app_state_ref.app_handle) = Some(app.handle().clone());

                // Background dynamic tray tooltip ticker (every 2 seconds; only updates on change)
                let ticker_tasks = app_state_ref.tasks.clone();
                let ticker_tray = tray.clone();
                app_state_ref.rt_handle.spawn(async move {
                    let mut interval = tokio::time::interval(std::time::Duration::from_secs(2));
                    let mut last_tooltip = String::new();
                    loop {
                        interval.tick().await;
                        let (active_count, agg_bps) = {
                            let mut count = 0;
                            let mut speed = 0u64;
                            if let Ok(tasks) = ticker_tasks.lock() {
                                for h in tasks.values() {
                                    if !h.cancelled.load(Ordering::Relaxed) {
                                        count += 1;
                                        if let Ok(lock) = h.telemetry.lock() {
                                            if let Some(ref telem) = *lock {
                                                speed += telem.rolling_throughput_bps;
                                            }
                                        }
                                    }
                                }
                            }
                            (count, speed)
                        };

                        let tooltip = if active_count == 0 {
                            "EDM — No active downloads".to_string()
                        } else {
                            let mbps = (agg_bps as f64) / (8.0 * 1024.0 * 1024.0);
                            format!("EDM — {} downloading ({:.1} MB/s)", active_count, mbps)
                        };

                        if tooltip != last_tooltip {
                            let _ = ticker_tray.set_tooltip(Some(&tooltip));
                            last_tooltip = tooltip;
                        }
                    }
                });

                // Background queue schedule evaluator (every 30 seconds)
                let sched_app_handle = app.handle().clone();
                app_state_ref.rt_handle.spawn(async move {
                    let mut interval = tokio::time::interval(std::time::Duration::from_secs(30));
                    loop {
                        interval.tick().await;
                        let sched_state = sched_app_handle.state::<AppState>();
                        if let Ok(Some(raw)) = sched_state.store.get_setting("edm_queues") {
                            if let Ok(queues) = serde_json::from_str::<Vec<commands::scheduler::ScheduledQueue>>(&raw) {
                                let now = chrono::Local::now();
                                let active_windows = queues
                                    .iter()
                                    .filter(|q| q.enabled && q.schedule.enabled && q.schedule.is_within_window(now))
                                    .count();
                                if active_windows > 0 {
                                    tracing::debug!("Scheduler tick: {} scheduled queue window(s) active; checking queued downloads", active_windows);
                                    services::download_manager::try_start_next_queued(&sched_state);
                                }
                            }
                        }
                    }
                });
            }

            // Initialize theme and palette in ws_manager from store
            if let Ok(Some(settings_str)) = app_state_ref.store.get_setting("app_settings") {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&settings_str) {
                    let theme = val
                        .get("general")
                        .and_then(|g| g.get("theme"))
                        .and_then(|v| v.as_str())
                        .map(String::from);
                    let palette = val
                        .get("general")
                        .and_then(|g| g.get("palette"))
                        .and_then(|v| v.as_str())
                        .map(String::from);
                    let font_family = val
                        .get("general")
                        .and_then(|g| g.get("fontFamily"))
                        .and_then(|v| v.as_str())
                        .map(String::from);
                    let ws_mgr = app_state_ref.ws_manager.clone();
                    app_state_ref.rt_handle.spawn(async move {
                        ws_mgr.update_theme_palette(theme, palette).await;
                        ws_mgr.update_font_family(font_family).await;
                    });
                }
            }

            Ok(())
        })
        .manage(app_state)
        .invoke_handler(tauri::generate_handler![
            probe_url,
            inspect_torrent_files,
            start_download,
            pause_download,
            resume_download,
            cancel_download,
            delete_download,
            list_downloads,
            list_active_downloads,
            open_file_path,
            open_dir_path,
            get_download_telemetry,
            get_feature_packs,
            get_settings,
            save_settings,
            set_speed_limit,
            get_extension_token,
            app_minimize,
            app_toggle_maximize,
            app_close,
            app_start_dragging,
            updater::get_app_version,
            updater::check_for_updates,
            updater::install_update,
            updater::open_installer_folder,
            wake_engine,
            get_browser_diagnostics,
            repair_native_host_registration,
            detect_installed_browsers,
            prepare_extension_files,
            get_extension_folder_path,
            remove_extension_folder,
            open_browser_url,
            get_firefox_xpi_url,
            is_wizard_completed,
            set_wizard_completed,
            detect_antivirus_products,
            get_system_downloads_dir,
            get_system_user_dirs,
            send_system_notification,
            select_download_directory,
            select_torrent_file,
            get_disk_free_space,
            refresh_download_link,
            expand_batch_urls,
            add_batch_downloads,
            check_duplicate_download,
            verify_file_checksum,
            get_history,
            clear_history,
            export_history_csv,
            get_queues,
            list_queues,
            save_queue,
            delete_queue,
            evaluate_queue_schedules,
            parse_batch_import_text,
            probe_media_streams,
            cancel_power_countdown,
            get_power_countdown_status,
            probe_media_page,
            get_default_install_dir,
            perform_native_installation,
            check_existing_installation,
            perform_native_uninstallation,
            perform_native_repair,
            launch_main_app,
            get_routing_policies,
            save_domain_proxy_rules,
            save_category_policies,
            update_task_request_override,
            get_automation_config,
            save_automation_config,
            test_automation_webhook,
            trim_idle_webview_memory,
            take_pending_add_download,
            export_diagnostic_bundle
        ])
        .build(tauri::generate_context!())
        .expect("error while building EDM desktop application")
        .run(|_app_handle, event| {
            if let tauri::RunEvent::ExitRequested { api, .. } = event {
                if IS_QUITTING.load(Ordering::SeqCst) {
                    return;
                }
                let args: Vec<String> = std::env::args().collect();
                if lifecycle::RuntimeMode::from_args(&args).is_lifecycle_wizard() {
                    return;
                }
                api.prevent_exit();
            }
        });
}

#[cfg(test)]
mod tests;
