mod link_refresh;
mod media_probe;
mod verify_and_schedule;

pub use link_refresh::validate_and_refresh_link;
pub use media_probe::probe_media;
pub use verify_and_schedule::{is_queue_active_at_time, verify_file_checksum};

use edm_ipc::MediaVariant;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tracing::info;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaProbeResult {
    pub variants: Vec<MediaVariant>,
    pub is_drm: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChecksumResult {
    pub verified: bool,
    pub actual_hash: String,
    pub algo: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateCheckResult {
    pub is_duplicate: bool,
    pub existing_id: Option<String>,
    pub existing_filename: Option<String>,
    pub existing_state: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PowerCountdownInfo {
    pub active: bool,
    pub action: String,
    pub seconds_remaining: u32,
}

pub struct PowerCountdownController {
    pub active: Arc<AtomicBool>,
    pub action: Arc<Mutex<String>>,
    pub seconds_remaining: Arc<Mutex<u32>>,
}

impl Default for PowerCountdownController {
    fn default() -> Self {
        Self::new()
    }
}

impl PowerCountdownController {
    pub fn new() -> Self {
        Self {
            active: Arc::new(AtomicBool::new(false)),
            action: Arc::new(Mutex::new("none".to_string())),
            seconds_remaining: Arc::new(Mutex::new(60)),
        }
    }

    pub fn start_countdown(
        &self,
        action: &str,
        ws_manager: Arc<crate::ws_server::WsManager>,
        app_handle: Option<tauri::AppHandle>,
    ) {
        if self.active.load(Ordering::Relaxed) {
            return;
        }

        self.active.store(true, Ordering::Relaxed);
        *self.action.lock().unwrap_or_else(|e| e.into_inner()) = action.to_string();
        *self
            .seconds_remaining
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = 60;

        let active_flag = self.active.clone();
        let action_str = action.to_string();
        let seconds_var = self.seconds_remaining.clone();

        tokio::spawn(async move {
            info!(
                "Power action countdown started: {} (60 seconds)",
                action_str
            );
            for sec in (0..=60).rev() {
                if !active_flag.load(Ordering::Relaxed) {
                    info!("Power action countdown cancelled by user");
                    ws_manager.broadcast_power_countdown("none", 0).await;
                    return;
                }

                *seconds_var.lock().unwrap_or_else(|e| e.into_inner()) = sec;
                ws_manager.broadcast_power_countdown(&action_str, sec).await;

                if let Some(ref handle) = app_handle {
                    use tauri::Emitter;
                    let _ = handle.emit(
                        "power_countdown",
                        PowerCountdownInfo {
                            active: true,
                            action: action_str.clone(),
                            seconds_remaining: sec,
                        },
                    );
                }

                if sec == 0 {
                    break;
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }

            if active_flag.load(Ordering::Relaxed) {
                info!("Executing system power action: {}", action_str);
                active_flag.store(false, Ordering::Relaxed);
                let _ = execute_system_power_action(&action_str);
            }
        });
    }

    pub fn cancel(&self) {
        self.active.store(false, Ordering::Relaxed);
        *self
            .seconds_remaining
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = 0;
    }

    pub fn status(&self) -> PowerCountdownInfo {
        let active = self.active.load(Ordering::Relaxed);
        let action = self
            .action
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let sec = *self
            .seconds_remaining
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        PowerCountdownInfo {
            active,
            action,
            seconds_remaining: if active { sec } else { 0 },
        }
    }
}

/// Executes Win32 power management operations safely
pub fn execute_system_power_action(action: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        #[link(name = "powrprof")]
        extern "system" {
            fn SetSuspendState(hibernate: i32, force_critical: i32, disable_wake_event: i32)
                -> i32;
        }

        #[link(name = "advapi32")]
        extern "system" {
            fn InitiateSystemShutdownExW(
                lp_machine_name: *const u16,
                lp_message: *const u16,
                dw_timeout: u32,
                b_force_apps_closed: i32,
                b_reboot_after_shutdown: i32,
                dw_reason: u32,
            ) -> i32;
        }

        match action.to_lowercase().as_str() {
            "sleep" => unsafe {
                let ret = SetSuspendState(0, 0, 0);
                if ret != 0 {
                    Ok(())
                } else {
                    Err("SetSuspendState failed".into())
                }
            },
            "hibernate" => unsafe {
                let ret = SetSuspendState(1, 0, 0);
                if ret != 0 {
                    Ok(())
                } else {
                    Err("SetSuspendState hibernate failed".into())
                }
            },
            "shutdown" => unsafe {
                let msg: Vec<u16> = "EDM - All Downloads Completed. Shutting down.\0"
                    .encode_utf16()
                    .collect();
                let ret = InitiateSystemShutdownExW(
                    std::ptr::null(),
                    msg.as_ptr(),
                    0,
                    0, // b_force_apps_closed = 0 so unsaved user apps are never killed
                    0,
                    0x80000000, // SHTDN_REASON_FLAG_PLANNED
                );
                if ret != 0 {
                    Ok(())
                } else {
                    Err("InitiateSystemShutdownExW failed".into())
                }
            },
            _ => Ok(()),
        }
    }

    #[cfg(not(windows))]
    {
        let _ = action;
        Ok(())
    }
}

// Validates a new URL and performs the 1 MiB overlap verification before resuming an expired link

#[cfg(test)]
mod tests;
