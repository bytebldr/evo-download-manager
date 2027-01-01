use super::install::verify_installer_integrity;
use super::{append_update_log, get_latest_installer_path, get_update_dir};
use std::path::{Path, PathBuf};

pub fn launch_installer_windows(installer_path: &Path) -> Result<(), String> {
    let verified = verify_installer_integrity(installer_path)?;
    // Keep the FILE_SHARE_READ handle open until after launch finishes to prevent TOCTOU swapping.
    let lock_guard = verified.lock_handle;

    #[cfg(windows)]
    let result = {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;

        let current_pid = std::process::id();
        let params_str = format!("/S /PID={} /R", current_pid);
        append_update_log(&format!(
            "Launching installer: {} with parameters: {}",
            installer_path.display(),
            params_str
        ));

        let path_wide: Vec<u16> = installer_path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let params_wide: Vec<u16> = OsStr::new(&params_str)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        extern "system" {
            fn ShellExecuteW(
                hwnd: *mut std::ffi::c_void,
                lpOperation: *const u16,
                lpFile: *const u16,
                lpParameters: *const u16,
                lpDirectory: *const u16,
                nShowCmd: i32,
            ) -> isize;
        }

        const SW_SHOWNORMAL: i32 = 1;
        let open_verb: Vec<u16> = OsStr::new("open")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let runas_verb: Vec<u16> = OsStr::new("runas")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let res = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                open_verb.as_ptr(),
                path_wide.as_ptr(),
                params_wide.as_ptr(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };

        if res > 32 {
            append_update_log("ShellExecuteW (open) succeeded");
            Ok(())
        } else if !verified.is_signed {
            let msg = format!(
                "ShellExecuteW (open) returned code {}; refusing UAC 'runas' elevation for unsigned installer",
                res
            );
            append_update_log(&msg);
            Err(msg)
        } else {
            append_update_log(&format!(
                "ShellExecuteW (open) returned code {}, trying runas for signed installer...",
                res
            ));

            let runas_res = unsafe {
                ShellExecuteW(
                    std::ptr::null_mut(),
                    runas_verb.as_ptr(),
                    path_wide.as_ptr(),
                    params_wide.as_ptr(),
                    std::ptr::null(),
                    SW_SHOWNORMAL,
                )
            };

            if runas_res > 32 {
                append_update_log("ShellExecuteW (runas) succeeded");
                Ok(())
            } else {
                append_update_log(&format!(
                    "ShellExecuteW (runas) returned code {}, trying Command spawn fallback...",
                    runas_res
                ));

                use std::os::windows::process::CommandExt;
                const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x01000000;
                const CREATE_NEW_PROCESS_GROUP: u32 = 0x00000200;

                let mut cmd = std::process::Command::new(installer_path);
                cmd.args(["/S", &format!("/PID={}", current_pid), "/R"]);
                cmd.creation_flags(CREATE_BREAKAWAY_FROM_JOB | CREATE_NEW_PROCESS_GROUP);
                cmd.spawn()
                    .map(|_| ())
                    .map_err(|e| format!("Detached process spawn error: {}", e))
            }
        }
    };

    #[cfg(not(windows))]
    let result = std::process::Command::new(installer_path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Process spawn error: {}", e));

    drop(lock_guard);
    result
}

pub fn launch_installer_detached(installer_path: &Path) -> Result<(), String> {
    launch_installer_windows(installer_path)
}

pub fn open_installer_folder() -> Result<(), String> {
    let updates_base = get_update_dir();
    let target_path = get_latest_installer_path().or_else(|| {
        if let Ok(entries) = std::fs::read_dir(&updates_base) {
            let mut runs: Vec<PathBuf> = entries
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| {
                    p.is_dir()
                        && p.file_name()
                            .and_then(|n| n.to_str())
                            .map(|n| n.starts_with("run_"))
                            .unwrap_or(false)
                })
                .collect();
            runs.sort_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
            runs.reverse();
            for r in runs {
                let exe = r.join("EDM_Setup.exe");
                if exe.exists() {
                    return Some(exe);
                }
            }
        }
        None
    });

    append_update_log(&format!(
        "Frontend requested open_installer_folder: target='{:?}' (base='{}')",
        target_path,
        updates_base.display()
    ));

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let mut cmd = std::process::Command::new("explorer");
        if let Some(ref path) = target_path {
            if path.exists() {
                let arg = format!("/select,\"{}\"", path.display());
                cmd.raw_arg(&arg);
            } else if let Some(parent) = path.parent() {
                cmd.arg(parent);
            } else {
                cmd.arg(&updates_base);
            }
        } else if updates_base.exists() {
            cmd.arg(&updates_base);
        } else {
            let temp_dir = std::env::temp_dir();
            cmd.arg(&temp_dir);
        }
        cmd.creation_flags(CREATE_NO_WINDOW);
        let _ = cmd
            .spawn()
            .map_err(|e| format!("Failed to open directory: {}", e))?;
        Ok(())
    }

    #[cfg(not(windows))]
    {
        let target_dir = target_path
            .as_ref()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or(updates_base);
        open::that(&target_dir).map_err(|e| format!("Failed to open directory: {}", e))?;
        Ok(())
    }
}
