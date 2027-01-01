use super::super::platform;
use super::super::types::OtaProgress;
use super::check::verify_release_sha256;
use super::launch::launch_installer_windows;
use super::{
    append_update_log, build_update_client, extract_version_from_release_url, get_update_dir,
    is_newer_version, kill_zombie_update_processes, set_latest_installer_path,
};
use crate::AppState;
use std::path::Path;
use tauri::{AppHandle, Emitter, State};
use tracing::info;

const MAX_INSTALLER_BYTES: u64 = 250 * 1024 * 1024;

pub async fn install_update(
    app: AppHandle,
    state: State<'_, AppState>,
    download_url: String,
) -> Result<(), String> {
    let trimmed = download_url.trim();
    let parsed_update_url = url::Url::parse(trimmed)
        .map_err(|e| format!("Security violation: invalid update download URL: {}", e))?;
    if !trimmed.starts_with("https://github.com/bytebldr/evo-download-manager/releases/download/")
        || parsed_update_url.query().is_some()
        || parsed_update_url.fragment().is_some()
        || parsed_update_url.path().contains("..")
    {
        return Err("Security violation: Update download URL must originate from official bytebldr/evo-download-manager GitHub releases".into());
    }

    let target_version = extract_version_from_release_url(trimmed).ok_or_else(|| {
        "Security violation: could not parse release version from update download URL".to_string()
    })?;
    let current_ver = env!("CARGO_PKG_VERSION").to_string();
    if !is_newer_version(&target_version, &current_ver) {
        return Err(format!(
            "Refusing update to v{}: not newer than installed v{}",
            target_version, current_ver
        ));
    }

    // Sweep and terminate any lingering zombie update processes before downloading
    kill_zombie_update_processes();

    let updates_base = get_update_dir();
    let pid = std::process::id();
    let timestamp = chrono::Utc::now().timestamp_millis();
    let run_dir = updates_base.join(format!("run_{}_{}", pid, timestamp));
    let _ = std::fs::create_dir_all(&run_dir);
    let installer_path = run_dir.join("EDM_Setup.exe");
    set_latest_installer_path(installer_path.clone());

    append_update_log(&format!(
        "Starting download of update asset from: {} to: {}",
        trimmed,
        installer_path.display()
    ));

    let client = build_update_client("EDM-OTA-Updater", std::time::Duration::from_secs(300))?;

    let res = client
        .get(trimmed)
        .send()
        .await
        .map_err(|e| format!("Failed to download update installer: {}", e))?;

    if !res.status().is_success() {
        return Err(format!("Download failed with HTTP {}", res.status()));
    }

    let total_bytes = res.content_length().unwrap_or(0);
    if !(1_000_000..=MAX_INSTALLER_BYTES).contains(&total_bytes) {
        return Err(format!(
            "Invalid installer package size ({} bytes) received from release server",
            total_bytes
        ));
    }

    use futures_util::StreamExt;
    use sha2::{Digest, Sha256};
    let mut stream = res.bytes_stream();
    let mut file = tokio::fs::File::create(&installer_path)
        .await
        .map_err(|e| format!("Failed to create destination file: {}", e))?;

    let mut downloaded: u64 = 0;
    let mut hasher = Sha256::new();
    use tokio::io::AsyncWriteExt;

    while let Some(chunk_result) = stream.next().await {
        let chunk = chunk_result.map_err(|e| format!("Download stream error: {}", e))?;
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        if downloaded > MAX_INSTALLER_BYTES {
            drop(file);
            let _ = tokio::fs::remove_file(&installer_path).await;
            return Err(format!(
                "Update installer exceeded {} byte safety cap; aborting download",
                MAX_INSTALLER_BYTES
            ));
        }
        hasher.update(&chunk);
        file.write_all(&chunk)
            .await
            .map_err(|e| format!("File write error: {}", e))?;

        let percent = (downloaded as f64 / total_bytes as f64) * 100.0;

        let _ = app.emit(
            "ota-progress",
            OtaProgress {
                downloaded_bytes: downloaded,
                total_bytes,
                percent,
                status: "downloading".to_string(),
            },
        );
    }

    file.flush()
        .await
        .map_err(|e| format!("File flush error: {}", e))?;
    drop(file);

    if downloaded != total_bytes {
        let _ = tokio::fs::remove_file(&installer_path).await;
        return Err(format!(
            "Incomplete update download: expected {} bytes but only received {} bytes. Aborting installation.",
            total_bytes, downloaded
        ));
    }

    let actual_sha256 = hex::encode(hasher.finalize());
    if let Err(e) = verify_release_sha256(&client, trimmed, &actual_sha256).await {
        let _ = tokio::fs::remove_file(&installer_path).await;
        append_update_log(&format!("ERROR: {}", e));
        return Err(e);
    }

    info!(
        "OTA update package downloaded ({} bytes). Current version: v{}, target: v{}, installer: {}",
        downloaded,
        current_ver,
        target_version,
        installer_path.display()
    );

    append_update_log(&format!(
        "OTA package download verified. Bytes: {}, Current version: v{}, Target: v{}, Path: {}",
        downloaded,
        current_ver,
        target_version,
        installer_path.display()
    ));

    let _ = app.emit(
        "ota-progress",
        OtaProgress {
            downloaded_bytes: downloaded,
            total_bytes: downloaded,
            percent: 100.0,
            status: "ready".to_string(),
        },
    );

    // Save target pending update version in store for post-update verification on next boot
    let _ = state
        .store
        .set_setting("pending_update_version", &target_version);
    let _ = state.store.checkpoint();

    // Verify installer file on disk
    let metadata = std::fs::metadata(&installer_path).map_err(|e| {
        let msg = format!("Failed to read installer metadata: {}", e);
        append_update_log(&format!("ERROR: {}", msg));
        msg
    })?;
    let file_size = metadata.len();
    if file_size < 1_000_000 {
        let msg = format!(
            "Installer package on disk is incomplete ({} bytes)",
            file_size
        );
        append_update_log(&format!("ERROR: {}", msg));
        return Err(msg);
    }
    append_update_log(&format!(
        "Installer verified on disk: {} (size: {} bytes)",
        installer_path.display(),
        file_size
    ));

    // Pre-flight file lock validation & sibling termination
    append_update_log("Terminating sibling EDM processes...");
    let _ = platform::terminate_sibling_instances();

    // Detached handoff to updater package with silent headless flags
    append_update_log(&format!(
        "Handing off execution to update package: {}",
        installer_path.display()
    ));
    launch_installer_windows(&installer_path)?;

    // Gracefully shut down current instance to prevent file locks
    append_update_log("Initiating graceful shutdown of current instance for update replacement...");
    crate::trigger_graceful_quit(app, state.inner().clone());

    Ok(())
}

pub(super) struct VerifiedInstaller {
    pub(super) lock_handle: std::fs::File,
    pub(super) is_signed: bool,
}

pub(super) fn verify_installer_integrity(
    installer_path: &Path,
) -> Result<VerifiedInstaller, String> {
    use std::io::Read;

    let meta = std::fs::metadata(installer_path)
        .map_err(|e| format!("Installer metadata error: {}", e))?;
    if !meta.is_file() || !(1_000_000..=MAX_INSTALLER_BYTES).contains(&meta.len()) {
        return Err(format!("Invalid installer file size: {} bytes", meta.len()));
    }

    // Hold FILE_SHARE_READ across header read, WinVerifyTrust, AND ShellExecuteW to close the TOCTOU window.
    #[cfg(windows)]
    let mut f = {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(installer_path)
            .map_err(|e| format!("Failed to open installer for integrity check: {}", e))?
    };
    #[cfg(not(windows))]
    let mut f = std::fs::File::open(installer_path)
        .map_err(|e| format!("Failed to open installer for integrity check: {}", e))?;
    let mut magic = [0u8; 2];
    f.read_exact(&mut magic)
        .map_err(|e| format!("Failed to read installer header: {}", e))?;
    if &magic != b"MZ" {
        return Err("Security violation: Installer is not a valid Windows PE executable".into());
    }

    #[cfg(windows)]
    let is_signed = {
        use std::os::windows::ffi::OsStrExt;

        #[repr(C)]
        struct Guid {
            data1: u32,
            data2: u16,
            data3: u16,
            data4: [u8; 8],
        }

        #[repr(C)]
        struct WINTRUST_FILE_INFO {
            cb_struct: u32,
            pcwsz_file_path: *const u16,
            h_file: *mut std::ffi::c_void,
            pg_known_subject: *mut Guid,
        }

        #[repr(C)]
        struct WINTRUST_DATA {
            cb_struct: u32,
            p_policy_callback_data: *mut std::ffi::c_void,
            p_sip_client_data: *mut std::ffi::c_void,
            dw_ui_choice: u32,
            fdw_revocation_checks: u32,
            dw_union_choice: u32,
            p_file: *mut WINTRUST_FILE_INFO,
            dw_state_action: u32,
            h_wv_data: *mut std::ffi::c_void,
            pwsz_url_reference: *const u16,
            dw_prov_flags: u32,
            dw_ui_context: u32,
            p_signature_settings: *mut std::ffi::c_void,
        }

        #[link(name = "wintrust")]
        extern "system" {
            fn WinVerifyTrust(
                hwnd: *mut std::ffi::c_void,
                pgActionID: *mut Guid,
                pWVTData: *mut WINTRUST_DATA,
            ) -> i32;
        }

        const WTD_UI_NONE: u32 = 2;
        const WTD_REVOKE_WHOLECHAIN: u32 = 1;
        const WTD_CHOICE_FILE: u32 = 1;
        const WTD_STATEACTION_VERIFY: u32 = 1;
        const WTD_STATEACTION_CLOSE: u32 = 2;
        const WTD_CACHE_ONLY_URL_RETRIEVAL: u32 = 0x0000_1000;
        const TRUST_E_NOSIGNATURE: i32 = 0x800B_0100u32 as i32;
        const CERT_E_REVOCATION_FAILURE: i32 = 0x800B_010Eu32 as i32;
        const CRYPT_E_REVOCATION_OFFLINE: i32 = 0x8009_2013u32 as i32;
        const CERT_E_REVOKED: i32 = 0x800B_010Cu32 as i32;

        let path_wide: Vec<u16> = installer_path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let run_wvt = |prov_flags: u32| -> i32 {
            let mut action_guid = Guid {
                data1: 0x00AAC56B,
                data2: 0xCD44,
                data3: 0x11d0,
                data4: [0x8C, 0xC2, 0x00, 0xC0, 0x4F, 0xC2, 0x95, 0xEE],
            };
            let mut file_info = WINTRUST_FILE_INFO {
                cb_struct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
                pcwsz_file_path: path_wide.as_ptr(),
                h_file: std::ptr::null_mut(),
                pg_known_subject: std::ptr::null_mut(),
            };
            let mut trust_data = WINTRUST_DATA {
                cb_struct: std::mem::size_of::<WINTRUST_DATA>() as u32,
                p_policy_callback_data: std::ptr::null_mut(),
                p_sip_client_data: std::ptr::null_mut(),
                dw_ui_choice: WTD_UI_NONE,
                fdw_revocation_checks: WTD_REVOKE_WHOLECHAIN,
                dw_union_choice: WTD_CHOICE_FILE,
                p_file: &mut file_info,
                dw_state_action: WTD_STATEACTION_VERIFY,
                h_wv_data: std::ptr::null_mut(),
                pwsz_url_reference: std::ptr::null(),
                dw_prov_flags: prov_flags,
                dw_ui_context: 0,
                p_signature_settings: std::ptr::null_mut(),
            };
            let status = unsafe {
                WinVerifyTrust(
                    -1isize as *mut std::ffi::c_void,
                    &mut action_guid,
                    &mut trust_data,
                )
            };
            trust_data.dw_state_action = WTD_STATEACTION_CLOSE;
            unsafe {
                WinVerifyTrust(
                    -1isize as *mut std::ffi::c_void,
                    &mut action_guid,
                    &mut trust_data,
                );
            }
            status
        };

        let mut status = run_wvt(0);
        // On offline/unreachable CRL/OCSP, retry with cache-only revocation check (never bypass CERT_E_REVOKED).
        if matches!(
            status,
            CERT_E_REVOCATION_FAILURE | CRYPT_E_REVOCATION_OFFLINE
        ) {
            append_update_log(
                "Warning: Revocation server unreachable; retrying WinVerifyTrust with cached CRL/OCSP only.",
            );
            status = run_wvt(WTD_CACHE_ONLY_URL_RETRIEVAL);
        }

        if status == 0 {
            append_update_log("Authenticode signature verified.");
            true
        } else if status == TRUST_E_NOSIGNATURE {
            append_update_log(
                "Warning: Installer has no Authenticode signature; PE and SHA-256 checks passed (runas elevation disabled).",
            );
            false
        } else if status == CERT_E_REVOKED {
            return Err(
                "Security violation: Installer signing certificate has been revoked".into(),
            );
        } else {
            return Err(format!(
                "Security violation: Authenticode verification failed (0x{:08X})",
                status as u32
            ));
        }
    };
    #[cfg(not(windows))]
    let is_signed = false;

    Ok(VerifiedInstaller {
        lock_handle: f,
        is_signed,
    })
}
