use edm_core::adaptive::{AdaptiveEngine, AdaptiveTelemetry};
use edm_store::Store;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct PendingAddDownload {
    pub url: String,
    pub filename: Option<String>,
    pub size: Option<u64>,
    pub cookies: Option<String>,
    pub referrer: Option<String>,
    pub user_agent: Option<String>,
}

#[derive(Clone)]
pub struct ActiveTaskHandle {
    pub cancelled: Arc<AtomicBool>,
    pub telemetry: Arc<Mutex<Option<AdaptiveTelemetry>>>,
}

#[derive(Clone)]
pub struct AppState {
    pub store: Store,
    pub engine: Arc<AdaptiveEngine>,
    pub tasks: Arc<Mutex<HashMap<String, ActiveTaskHandle>>>,
    pub rt_handle: tokio::runtime::Handle,
    pub ws_manager: Arc<crate::ws_server::WsManager>,
    pub tray_handle: Arc<Mutex<Option<tauri::tray::TrayIcon>>>,
    pub app_handle: Arc<Mutex<Option<tauri::AppHandle>>>,
    pub app_ready: Arc<tokio::sync::Notify>,
    pub pending_add_downloads: Arc<Mutex<VecDeque<PendingAddDownload>>>,
    pub lifecycle: Arc<crate::lifecycle::LifecycleManager>,
    pub power_countdown: Arc<crate::features::PowerCountdownController>,
    pub global_limiter: Arc<edm_core::TokenBucketLimiter>,
}
