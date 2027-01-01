// EDM Runtime Asset Resilience & Cryptographic Self-Healing Engine
// Automatically validates and self-heals critical runtime dependencies (WebView2Loader.dll)

use std::path::Path;

const PINNED_WV2_SHA256: &str = "86545B66CDB0603BC26B626FB9AD610CB6E71F28D468F5EA66DF23B03DDA96D5";

/// Validates whether a file on disk is an authentic, non-corrupted WebView2Loader.dll (> 1000 bytes + SHA-256).
pub fn is_valid_webview2_dll(path: &Path) -> bool {
    if let Ok(data) = std::fs::read(path) {
        if data.len() > 1000 {
            use sha2::{Digest, Sha256};
            let mut hasher = Sha256::new();
            hasher.update(&data);
            let hash = hex::encode(hasher.finalize());
            return hash.eq_ignore_ascii_case(PINNED_WV2_SHA256);
        }
    }
    false
}

/// Restores WebView2Loader.dll into `dir` from the verified bundled resource copy
/// (avoiding duplicate `include_bytes!` embedding in the executable).
pub fn self_heal_dll_in_dir(dir: &Path) {
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        let dll_path = dir.join("WebView2Loader.dll");
        if is_valid_webview2_dll(&dll_path) {
            return;
        }

        let mut candidates = Vec::new();
        if let Ok(exe_path) = std::env::current_exe() {
            if let Some(exe_dir) = exe_path.parent() {
                candidates.push(exe_dir.join("WebView2Loader.dll"));
                candidates.push(exe_dir.join("resources").join("WebView2Loader.dll"));
                candidates.push(
                    exe_dir
                        .join("resources")
                        .join("assets")
                        .join("vendor")
                        .join("win-x64")
                        .join("WebView2Loader.dll"),
                );
            }
        }
        if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
            let edm_dir = std::path::PathBuf::from(local_app_data).join("EDM");
            candidates.push(edm_dir.join("WebView2Loader.dll"));
            candidates.push(edm_dir.join("resources").join("WebView2Loader.dll"));
        }

        let Some(source) = candidates
            .into_iter()
            .find(|c| c != &dll_path && is_valid_webview2_dll(c))
        else {
            tracing::warn!(
                target = "edm::assets",
                "No valid bundled WebView2Loader.dll (>1000 bytes + matching SHA-256) found to restore {}",
                dir.display()
            );
            return;
        };

        let _ = std::fs::create_dir_all(dir);
        let pid = std::process::id();
        let tmp_path = dir.join(format!("WebView2Loader.dll.tmp.{}", pid));
        if std::fs::copy(&source, &tmp_path).is_ok() {
            if let Err(e) = std::fs::rename(&tmp_path, &dll_path) {
                let _ = std::fs::remove_file(&tmp_path);
                tracing::warn!(
                    target = "edm::assets",
                    "Failed to replace WebView2Loader.dll in {}: {}",
                    dir.display(),
                    e
                );
            } else {
                tracing::info!(
                    target = "edm::assets",
                    "Restored verified WebView2Loader.dll in {} from {}",
                    dir.display(),
                    source.display()
                );
            }
        }
    }
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    {
        let _ = dir;
    }
}

/// Guarantees that essential runtime dependencies exist in both the application execution directory
/// and the canonical installation path (%LOCALAPPDATA%\EDM).
pub fn ensure_runtime_environment() {
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        // 1. Ensure co-located next to current executable
        if let Ok(exe_path) = std::env::current_exe() {
            if let Some(exe_dir) = exe_path.parent() {
                self_heal_dll_in_dir(exe_dir);
            }
        }

        // 2. Ensure present in %LOCALAPPDATA%\EDM ($INSTDIR)
        if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
            let edm_dir = std::path::PathBuf::from(local_app_data).join("EDM");
            self_heal_dll_in_dir(&edm_dir);
        }

        // 3. Cap WebView2 V8 heap & disable unused Chromium subsystems (keep GPU compositing & native occlusion throttling)
        if std::env::var_os("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").is_none() {
            std::env::set_var(
                "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
                "--disk-cache-size=524288 --media-cache-size=524288 --renderer-process-limit=1 --disable-background-networking --disable-component-update --disable-sync --disable-extensions --no-pings --disable-features=BackForwardCache,Translate,OptimizationHints,MediaRouter,DialMediaRouteProvider,InterestFeedContentSuggestions --js-flags=--max-old-space-size=48",
            );
        }

        // 4. Ensure EDM's Windows 11 system tray icon is promoted (not hidden in overflow)
        std::thread::spawn(promote_windows_tray_icon);
    }
}

/// Ensures EDM's Windows 11 system tray icon is pinned visible in the taskbar
/// (`HKCU\Control Panel\NotifyIconSettings\<id>\IsPromoted = 1`) via `windows-registry`.
#[cfg(windows)]
pub fn promote_windows_tray_icon() {
    use windows_registry::CURRENT_USER;
    let base_path = r"Control Panel\NotifyIconSettings";
    let Ok(base) = CURRENT_USER.open(base_path) else {
        return;
    };
    let Ok(subkeys) = base.keys() else {
        return;
    };
    for name in subkeys {
        let Ok(entry) = CURRENT_USER
            .options()
            .read()
            .write()
            .open(format!(r"{}\{}", base_path, name))
        else {
            continue;
        };
        let Ok(exe) = entry.get_string("ExecutablePath") else {
            continue;
        };
        let lower = exe.to_ascii_lowercase();
        if lower.ends_with(r"\edm.exe") || lower.ends_with(r"\edm-desktop-app.exe") {
            let cur = entry.get_u32("IsPromoted").unwrap_or(0);
            if cur != 1 {
                if let Err(e) = entry.set_u32("IsPromoted", 1) {
                    tracing::debug!(
                        target = "edm::assets",
                        "Failed to promote tray icon {}: {}",
                        name,
                        e
                    );
                }
            }
        }
    }
}

/// Schedules a delayed working-set trim on a background thread so transient
/// WebView2 startup/JIT pages are reclaimed right after a window renders.
pub fn schedule_working_set_trim(delay_ms: u64) {
    #[cfg(windows)]
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
        trim_process_working_set();
    });
}

#[cfg(windows)]
#[repr(C)]
struct ProcessEntry32W {
    dw_size: u32,
    cnt_usage: u32,
    th32_process_id: u32,
    th32_default_heap_id: usize,
    th32_module_id: u32,
    cnt_threads: u32,
    th32_parent_process_id: u32,
    pc_pri_class_base: i32,
    dw_flags: u32,
    sz_exe_file: [u16; 260],
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> *mut std::ffi::c_void;
    fn GetCurrentProcessId() -> u32;
    fn SetProcessWorkingSetSize(
        h_process: *mut std::ffi::c_void,
        dw_minimum_working_set_size: usize,
        dw_maximum_working_set_size: usize,
    ) -> i32;
    fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> *mut std::ffi::c_void;
    fn Process32FirstW(h_snapshot: *mut std::ffi::c_void, lppe: *mut ProcessEntry32W) -> i32;
    fn Process32NextW(h_snapshot: *mut std::ffi::c_void, lppe: *mut ProcessEntry32W) -> i32;
    fn OpenProcess(
        dw_desired_access: u32,
        b_inherit_handle: i32,
        dw_process_id: u32,
    ) -> *mut std::ffi::c_void;
    fn TerminateProcess(h_process: *mut std::ffi::c_void, u_exit_code: u32) -> i32;
    fn CloseHandle(h_object: *mut std::ffi::c_void) -> i32;
}

/// Iterates running Windows processes via one shared `CreateToolhelp32Snapshot` helper.
#[cfg(windows)]
fn for_each_process(mut f: impl FnMut(u32, u32, &str)) -> Result<(), String> {
    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap.is_null() || snap as isize == -1 {
        return Err("Failed to create process snapshot".to_string());
    }
    let mut pe: ProcessEntry32W = unsafe { std::mem::zeroed() };
    pe.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;
    if unsafe { Process32FirstW(snap, &mut pe) } != 0 {
        loop {
            let len = pe
                .sz_exe_file
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(pe.sz_exe_file.len());
            let name = String::from_utf16_lossy(&pe.sz_exe_file[..len]);
            f(pe.th32_process_id, pe.th32_parent_process_id, &name);
            if unsafe { Process32NextW(snap, &mut pe) } == 0 {
                break;
            }
        }
    }
    let _ = unsafe { CloseHandle(snap) };
    Ok(())
}

/// Terminates non-self Windows processes matching any exact lowercase executable name.
#[cfg(windows)]
pub(crate) fn terminate_processes_by_name(
    target_names: &[&str],
) -> Result<Vec<(String, u32)>, String> {
    const PROCESS_TERMINATE: u32 = 0x0001;
    let current_pid = unsafe { GetCurrentProcessId() };
    let mut terminated = Vec::new();
    for_each_process(|pid, _ppid, raw_name| {
        if pid == 0 || pid == current_pid {
            return;
        }
        let name = raw_name.to_lowercase();
        if target_names.iter().any(|&t| t == name) {
            let proc_handle = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) };
            if !proc_handle.is_null() {
                let _ = unsafe { TerminateProcess(proc_handle, 0) };
                let _ = unsafe { CloseHandle(proc_handle) };
                terminated.push((name, pid));
            }
        }
    })?;
    Ok(terminated)
}

/// Asks the Windows memory manager to trim unused working-set pages from the
/// current process AND its child WebView2 processes, reclaiming memory after
/// windows are destroyed, minimized, or transitioning into idle/background states.
pub fn trim_process_working_set() -> bool {
    #[cfg(windows)]
    {
        const PROCESS_SET_QUOTA: u32 = 0x0100;
        const PROCESS_QUERY_INFORMATION: u32 = 0x0400;

        let self_ok =
            unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) } != 0;
        let my_pid = unsafe { GetCurrentProcessId() };
        let _ = for_each_process(|pid, ppid, _name| {
            if ppid == my_pid {
                let h_child =
                    unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_QUERY_INFORMATION, 0, pid) };
                if !h_child.is_null() {
                    let _ = unsafe { SetProcessWorkingSetSize(h_child, usize::MAX, usize::MAX) };
                    let _ = unsafe { CloseHandle(h_child) };
                }
            }
        });
        self_ok
    }
    #[cfg(not(windows))]
    {
        false
    }
}
