use super::launcher::{find_edm_exe, get_last_wake_stats, is_ws_server_ready};
use edm_ipc::{BrowserDiagnostic, DiagnosticsReport};
use std::env;
use std::fs;
use std::path::PathBuf;

#[cfg(windows)]
pub fn repair_registration() -> Result<String, String> {
    use windows_registry::CURRENT_USER;

    let app_dir = match env::var("LOCALAPPDATA") {
        Ok(dir) => PathBuf::from(dir).join("EDM"),
        Err(_) => env::temp_dir().join("EDM"),
    };
    let _ = fs::create_dir_all(&app_dir);

    let current_exe = env::current_exe().map_err(|e| e.to_string())?;
    let current_dir = current_exe.parent().unwrap_or(&app_dir);

    let nmh_path = if current_exe.file_name().and_then(|s| s.to_str()) == Some("edm-nmh.exe") {
        current_exe.clone()
    } else {
        let candidates = [
            current_dir.join("edm-nmh.exe"),
            current_dir.join("resources").join("edm-nmh.exe"),
            app_dir.join("edm-nmh.exe"),
        ];
        candidates
            .iter()
            .find(|p| p.exists() && p.is_file())
            .cloned()
            .unwrap_or_else(|| current_dir.join("edm-nmh.exe"))
    };

    let manifest_path = app_dir.join("com.edm.nmh.json");
    let manifest_json = serde_json::json!({
        "name": "com.edm.nmh",
        "description": "EDM Native Messaging Host for Edge, Chrome and Brave",
        "path": nmh_path.to_string_lossy(),
        "type": "stdio",
        "allowed_origins": edm_ipc::extensions::allowed_chromium_origins()
    });
    let content = serde_json::to_string_pretty(&manifest_json).map_err(|e| e.to_string())?;
    fs::write(&manifest_path, content).map_err(|e| e.to_string())?;

    let ff_manifest_path = app_dir.join("com.edm.nmh.firefox.json");
    let ff_manifest_json = serde_json::json!({
        "name": "com.edm.nmh",
        "description": "EDM Native Messaging Host for Mozilla Firefox",
        "path": nmh_path.to_string_lossy(),
        "type": "stdio",
        "allowed_extensions": edm_ipc::extensions::allowed_firefox_ids()
    });
    let ff_content = serde_json::to_string_pretty(&ff_manifest_json).map_err(|e| e.to_string())?;
    fs::write(&ff_manifest_path, ff_content).map_err(|e| e.to_string())?;

    let chromium_keys = [
        r"Software\Google\Chrome\NativeMessagingHosts\com.edm.nmh",
        r"Software\Microsoft\Edge\NativeMessagingHosts\com.edm.nmh",
        r"Software\BraveSoftware\Brave-Browser\NativeMessagingHosts\com.edm.nmh",
    ];

    let manifest_str = manifest_path.to_string_lossy().to_string();
    for subkey in &chromium_keys {
        CURRENT_USER
            .create(subkey)
            .map_err(|e| format!("Failed to create {}: {}", subkey, e))?
            .set_string("", &manifest_str)
            .map_err(|e| format!("Failed to write {}: {}", subkey, e))?;
    }

    let ff_manifest_str = ff_manifest_path.to_string_lossy().to_string();
    let ff_subkey = r"Software\Mozilla\NativeMessagingHosts\com.edm.nmh";
    CURRENT_USER
        .create(ff_subkey)
        .map_err(|e| format!("Failed to create {}: {}", ff_subkey, e))?
        .set_string("", &ff_manifest_str)
        .map_err(|e| format!("Failed to write {}: {}", ff_subkey, e))?;

    if let Some(app_exe) = find_edm_exe() {
        if let Ok(edm_key) = CURRENT_USER.create(r"Software\EDM") {
            let _ = edm_key.set_string("AppPath", app_exe.to_string_lossy());
            if let Some(parent) = app_exe.parent() {
                let _ = edm_key.set_string("InstallDir", parent.to_string_lossy());
            }
            let _ = edm_key.set_string("NmhPath", nmh_path.to_string_lossy());
            let _ = edm_key.set_string("Version", env!("CARGO_PKG_VERSION"));
        }
    }

    tracing::info!("Repair registration completed successfully");
    Ok("Native Messaging registration repaired successfully".to_string())
}

#[cfg(not(windows))]
pub fn repair_registration() -> Result<String, String> {
    Ok("Not applicable on non-Windows".to_string())
}

#[cfg(windows)]
pub fn collect_diagnostics(ext_id: Option<String>) -> DiagnosticsReport {
    use windows_registry::CURRENT_USER;

    let target_ext_id =
        ext_id.unwrap_or_else(|| edm_ipc::extensions::CHROMIUM_UNPACKED_ID.to_string());

    let browsers_meta = [
        (
            "edge",
            r"Software\Microsoft\Edge\NativeMessagingHosts\com.edm.nmh",
            false,
        ),
        (
            "chrome",
            r"Software\Google\Chrome\NativeMessagingHosts\com.edm.nmh",
            false,
        ),
        (
            "brave",
            r"Software\BraveSoftware\Brave-Browser\NativeMessagingHosts\com.edm.nmh",
            false,
        ),
        (
            "firefox",
            r"Software\Mozilla\NativeMessagingHosts\com.edm.nmh",
            true,
        ),
    ];

    let mut browser_diagnostics = Vec::new();

    for (name, subkey, is_firefox) in &browsers_meta {
        let mut diag = BrowserDiagnostic {
            browser: name.to_string(),
            registry_key: format!(r"HKCU\{}", subkey),
            helper_registered: false,
            manifest_path: None,
            manifest_exists: false,
            helper_path: None,
            helper_exists: false,
            origin_matched: false,
            error: None,
            connected_extension_id: None,
        };

        match CURRENT_USER.open(subkey) {
            Ok(key) => {
                diag.helper_registered = true;
                match key.get_string("") {
                    Ok(val) => {
                        diag.manifest_path = Some(val.clone());
                        let mpath = PathBuf::from(&val);
                        if mpath.exists() && mpath.is_file() {
                            diag.manifest_exists = true;
                            if let Ok(content) = fs::read_to_string(&mpath) {
                                if let Ok(json) =
                                    serde_json::from_str::<serde_json::Value>(&content)
                                {
                                    if let Some(hpath_str) =
                                        json.get("path").and_then(|v| v.as_str())
                                    {
                                        let hpath = PathBuf::from(hpath_str);
                                        let full_hpath = if hpath.is_relative() {
                                            mpath.parent().unwrap_or(&mpath).join(hpath)
                                        } else {
                                            hpath
                                        };
                                        diag.helper_path =
                                            Some(full_hpath.to_string_lossy().to_string());
                                        diag.helper_exists =
                                            full_hpath.exists() && full_hpath.is_file();
                                    }

                                    if *is_firefox {
                                        if let Some(exts) = json
                                            .get("allowed_extensions")
                                            .and_then(|v| v.as_array())
                                        {
                                            diag.origin_matched = exts.iter().any(|e| {
                                                e.as_str()
                                                    .map(|s| {
                                                        edm_ipc::extensions::FIREFOX_ALLOWED_IDS
                                                            .contains(&s)
                                                            || s == target_ext_id
                                                    })
                                                    .unwrap_or(false)
                                            });
                                        }
                                    } else if let Some(origins) =
                                        json.get("allowed_origins").and_then(|v| v.as_array())
                                    {
                                        diag.origin_matched = origins.iter().any(|o| {
                                            if let Some(s) = o.as_str() {
                                                edm_ipc::extensions::is_allowed_origin(s)
                                                    || s.contains(&target_ext_id)
                                            } else {
                                                false
                                            }
                                        });
                                    }
                                } else {
                                    diag.error = Some("Failed to parse manifest JSON".to_string());
                                }
                            } else {
                                diag.error = Some("Failed to read manifest file".to_string());
                            }
                        } else {
                            diag.error = Some(format!("Manifest file does not exist at {}", val));
                        }
                    }
                    Err(e) => {
                        diag.error = Some(format!("Registry (Default) value error: {}", e));
                    }
                }
            }
            Err(_) => {
                diag.error = Some("Registry key not registered".to_string());
            }
        }
        browser_diagnostics.push(diag);
    }

    let helper_path = env::current_exe()
        .ok()
        .map(|p| p.to_string_lossy().to_string());
    let app_exe = find_edm_exe();
    let app_installed = app_exe.is_some();
    let app_exe_path = app_exe.map(|p| p.to_string_lossy().to_string());
    let ws_port_ready = is_ws_server_ready();

    let (last_err, last_ts, ready_ms) = get_last_wake_stats();

    let connected_ext = if ws_port_ready {
        Some(target_ext_id.clone())
    } else {
        None
    };

    DiagnosticsReport {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        os: "Windows".to_string(),
        helper_path,
        app_exe_path,
        app_installed,
        ws_port_ready,
        time_to_ready_ms: ready_ms,
        last_wake_error: last_err,
        last_wake_timestamp: last_ts,
        browsers: browser_diagnostics,
        connected_extension_id: connected_ext,
    }
}

#[cfg(not(windows))]
pub fn collect_diagnostics(_ext_id: Option<String>) -> DiagnosticsReport {
    DiagnosticsReport {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        os: "Non-Windows".to_string(),
        helper_path: None,
        app_exe_path: None,
        app_installed: false,
        ws_port_ready: false,
        time_to_ready_ms: None,
        last_wake_error: None,
        last_wake_timestamp: None,
        browsers: vec![],
        connected_extension_id: None,
    }
}

