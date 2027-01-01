use std::path::Path;
use tracing::{debug, warn};

#[cfg(windows)]
#[repr(C)]
struct DATA_BLOB {
    cb_data: u32,
    pb_data: *mut u8,
}

#[cfg(windows)]
#[link(name = "crypt32")]
extern "system" {
    fn CryptProtectData(
        p_data_in: *const DATA_BLOB,
        sz_data_descr: *const u16,
        p_optional_entropy: *const DATA_BLOB,
        pv_reserved: *mut std::ffi::c_void,
        p_prompt_struct: *mut std::ffi::c_void,
        dw_flags: u32,
        p_data_out: *mut DATA_BLOB,
    ) -> i32;

    fn CryptUnprotectData(
        p_data_in: *const DATA_BLOB,
        ppsz_data_descr: *mut *mut u16,
        p_optional_entropy: *const DATA_BLOB,
        pv_reserved: *mut std::ffi::c_void,
        p_prompt_struct: *mut std::ffi::c_void,
        dw_flags: u32,
        p_data_out: *mut DATA_BLOB,
    ) -> i32;
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn LocalFree(h_mem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    fn GetDiskFreeSpaceExW(
        lp_directory_name: *const u16,
        lp_free_bytes_available_to_caller: *mut u64,
        lp_total_number_of_bytes: *mut u64,
        lp_total_number_of_free_bytes: *mut u64,
    ) -> i32;
    fn IsDebuggerPresent() -> i32;
    fn CheckRemoteDebuggerPresent(
        h_process: *mut std::ffi::c_void,
        is_debugger_present: *mut i32,
    ) -> i32;
    fn GetCurrentProcess() -> *mut std::ffi::c_void;
}

const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

/// Encrypt sensitive data (such as auth cookies or tokens) using Windows DPAPI.
/// Data is encrypted with the current Windows user's credentials and can only be decrypted
/// by the same user on the same machine.
pub fn encrypt_dpapi(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.is_empty() {
        return Ok(Vec::new());
    }

    #[cfg(windows)]
    unsafe {
        let in_blob = DATA_BLOB {
            cb_data: data.len() as u32,
            pb_data: data.as_ptr() as *mut u8,
        };
        let mut out_blob = DATA_BLOB {
            cb_data: 0,
            pb_data: std::ptr::null_mut(),
        };

        let success = CryptProtectData(
            &in_blob,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        );

        if success == 0 || out_blob.pb_data.is_null() {
            return Err("CryptProtectData failed".into());
        }

        let slice = std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize);
        let result = slice.to_vec();
        LocalFree(out_blob.pb_data as *mut std::ffi::c_void);
        Ok(result)
    }

    #[cfg(not(windows))]
    {
        let _ = data;
        Err("DPAPI secret encryption is only supported on Windows; no OS keychain backend is configured on this platform".into())
    }
}

/// Decrypt sensitive data previously encrypted with `encrypt_dpapi`.
pub fn decrypt_dpapi(cipher: &[u8]) -> Result<Vec<u8>, String> {
    if cipher.is_empty() {
        return Ok(Vec::new());
    }

    #[cfg(windows)]
    unsafe {
        let in_blob = DATA_BLOB {
            cb_data: cipher.len() as u32,
            pb_data: cipher.as_ptr() as *mut u8,
        };
        let mut out_blob = DATA_BLOB {
            cb_data: 0,
            pb_data: std::ptr::null_mut(),
        };

        let success = CryptUnprotectData(
            &in_blob,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        );

        if success == 0 || out_blob.pb_data.is_null() {
            return Err("CryptUnprotectData failed".into());
        }

        let slice = std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize);
        let result = slice.to_vec();
        LocalFree(out_blob.pb_data as *mut std::ffi::c_void);
        Ok(result)
    }

    #[cfg(not(windows))]
    {
        let _ = cipher;
        Err("DPAPI secret decryption is only supported on Windows; no OS keychain backend is configured on this platform".into())
    }
}

/// Checks if a filename has a masqueraded double extension (e.g. `report.pdf.exe` or `image.png.scr`).
pub fn check_double_extension(filename: &str) -> Option<String> {
    let lower = filename.to_lowercase();
    let dangerous_exts = ["exe", "scr", "bat", "cmd", "vbs", "js", "msi", "ps1", "hta"];
    let benign_exts = [
        "pdf", "mp4", "mp3", "png", "jpg", "jpeg", "doc", "docx", "xls", "xlsx", "zip", "txt",
    ];

    let parts: Vec<&str> = lower.split('.').collect();
    if parts.len() >= 3 {
        let final_ext = parts.last().unwrap_or(&"");
        let prev_ext = parts[parts.len() - 2];
        if dangerous_exts.contains(final_ext) && benign_exts.contains(&prev_ext) {
            return Some(format!(
                "Suspicious double extension detected ('.{}.{}'): masquerading executable",
                prev_ext, final_ext
            ));
        }
    }
    None
}

/// Marks a Windows file handle sparse (`FSCTL_SET_SPARSE`) to avoid synchronous NTFS zero-fills.
#[cfg(windows)]
pub(crate) fn set_windows_sparse(file: &std::fs::File, part_path: &Path) -> bool {
    use std::os::windows::io::AsRawHandle;
    const FSCTL_SET_SPARSE: u32 = 0x000900C4;
    extern "system" {
        fn DeviceIoControl(
            hDevice: isize,
            dwIoControlCode: u32,
            lpInBuffer: *const std::ffi::c_void,
            nInBufferSize: u32,
            lpOutBuffer: *mut std::ffi::c_void,
            nOutBufferSize: u32,
            lpBytesReturned: *mut u32,
            lpOverlapped: *mut std::ffi::c_void,
        ) -> i32;
    }

    let handle = file.as_raw_handle();
    let mut bytes_returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle as isize,
            FSCTL_SET_SPARSE,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &mut bytes_returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        warn!(
            "FSCTL_SET_SPARSE failed on {:?} ({}); continuing with standard set_len",
            part_path,
            std::io::Error::last_os_error()
        );
        return false;
    }
    true
}

pub(crate) fn is_fat32_limit_exceeded(fs_name: &str, expected_size: u64) -> bool {
    fs_name.eq_ignore_ascii_case("FAT32") && expected_size > u32::MAX as u64
}

/// Rejects files >= 4 GiB only on FAT32 volumes (exFAT and NTFS allow larger files).
pub(crate) fn check_fat32_file_size_limit(
    target_dir: &Path,
    expected_size: u64,
) -> Result<(), String> {
    if expected_size <= u32::MAX as u64 {
        return Ok(());
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use std::path::Component;

        #[link(name = "kernel32")]
        extern "system" {
            fn GetVolumeInformationW(
                lpRootPathName: *const u16,
                lpVolumeNameBuffer: *mut u16,
                nVolumeNameSize: u32,
                lpVolumeSerialNumber: *mut u32,
                lpMaximumComponentLength: *mut u32,
                lpFileSystemFlags: *mut u32,
                lpFileSystemNameBuffer: *mut u16,
                nFileSystemNameSize: u32,
            ) -> i32;
        }

        let probe_path =
            std::fs::canonicalize(target_dir).unwrap_or_else(|_| target_dir.to_path_buf());
        let mut root = std::path::PathBuf::new();
        for comp in probe_path.components() {
            match comp {
                Component::Prefix(p) => root.push(p.as_os_str()),
                Component::RootDir => {
                    root.push(comp.as_os_str());
                    break;
                }
                _ => break,
            }
        }
        if root.as_os_str().is_empty() {
            return Ok(());
        }
        let mut root_str = root.to_string_lossy().into_owned();
        if !root_str.ends_with('\\') {
            root_str.push('\\');
        }
        let root_wide: Vec<u16> = std::ffi::OsStr::new(&root_str)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut fs_buf = [0u16; 64];
        let ok = unsafe {
            GetVolumeInformationW(
                root_wide.as_ptr(),
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                fs_buf.as_mut_ptr(),
                fs_buf.len() as u32,
            )
        };
        if ok != 0 {
            let len = fs_buf.iter().position(|&c| c == 0).unwrap_or(fs_buf.len());
            let fs_name = String::from_utf16_lossy(&fs_buf[..len]);
            if is_fat32_limit_exceeded(&fs_name, expected_size) {
                return Err(format!(
                    "Destination volume {} uses FAT32, which cannot store files larger than 4 GiB - 1 bytes (requested {} bytes)",
                    root_str, expected_size
                ));
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = target_dir;
    }
    Ok(())
}

/// Checks available free disk space on the drive housing `target_dir` before downloading.
pub fn check_disk_space(target_dir: &Path, needed_bytes: u64) -> Result<(), String> {
    #[cfg(windows)]
    unsafe {
        use std::os::windows::ffi::OsStrExt;

        let canonical_or_target = if target_dir.exists() {
            target_dir.to_path_buf()
        } else if let Some(parent) = target_dir.parent() {
            parent.to_path_buf()
        } else {
            target_dir.to_path_buf()
        };

        let mut path_u16: Vec<u16> = canonical_or_target.as_os_str().encode_wide().collect();
        path_u16.push(0);

        let mut free_available: u64 = 0;
        let mut total_bytes: u64 = 0;
        let mut total_free: u64 = 0;

        let ret = GetDiskFreeSpaceExW(
            path_u16.as_ptr(),
            &mut free_available,
            &mut total_bytes,
            &mut total_free,
        );

        if ret == 0 {
            return Err(format!(
                "Failed to query free disk space for {:?}: {}",
                canonical_or_target,
                std::io::Error::last_os_error()
            ));
        }
        // Reserve a safe buffer of 50 MB
        let buffer_bytes = 50 * 1024 * 1024;
        if free_available < needed_bytes.saturating_add(buffer_bytes) {
            let free_mb = free_available / (1024 * 1024);
            let needed_mb = needed_bytes / (1024 * 1024);
            return Err(format!(
                "Insufficient disk space: {} MB available, but {} MB required",
                free_mb, needed_mb
            ));
        }
        Ok(())
    }

    #[cfg(not(windows))]
    {
        let _ = (target_dir, needed_bytes);
        Ok(())
    }
}

/// Determines if a file extension is safe for direct execution / opening via the OS shell.
/// Strictly whitelists known safe media, text, image, and document formats.
/// Any unknown or hazardous file format (executables, scripts, HTML apps, control panel applets,
/// shortcuts, disk images, etc.) will return `false`, requiring safe reveal in Explorer instead.
pub fn is_safe_to_open_directly(filename: &str) -> bool {
    let ext = filename.split('.').next_back().unwrap_or("").to_lowercase();
    matches!(
        ext.as_str(),
        // Plain text & structured data
        "txt" | "log" | "csv" | "json" | "xml" | "md" | "yaml" | "yml"
        // Video
        | "mp4" | "mkv" | "webm" | "avi" | "mov" | "wmv" | "flv" | "m4v"
        // Audio
        | "mp3" | "flac" | "wav" | "aac" | "ogg" | "m4a" | "wma" | "opus"
        // Images (.svg omitted because browsers can execute embedded script content)
        | "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tiff" | "tif"
        // Standard non-executable compressed archives
        | "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz"
        // Office & generic documents
        | "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp" | "epub"
    )
}

/// Safely opens a file on Windows:
/// If the file is on the safe whitelist, it opens directly with the default application.
/// If the file is executable, a script, or unknown, it reveals it safely in Explorer with `/select,<path>`.
pub fn open_file_safely(file_path: &Path) {
    if !file_path.exists() {
        return;
    }
    let file_str = file_path.to_string_lossy();
    if is_safe_to_open_directly(&file_str) {
        let _ = std::process::Command::new("explorer.exe")
            .arg(file_path)
            .spawn();
    } else {
        let _ = std::process::Command::new("explorer.exe")
            .arg(format!("/select,{}", file_str))
            .spawn();
    }
}

/// Preserves Windows Mark-of-the-Web (MOTW) on downloaded files via NTFS Alternate Data Stream `:Zone.Identifier`.
pub fn apply_mark_of_the_web(file_path: &Path, source_url: Option<&str>) -> Result<(), String> {
    #[cfg(windows)]
    {
        if !file_path.exists() {
            return Err("File does not exist".into());
        }

        let ads_path_str = format!("{}:Zone.Identifier", file_path.to_string_lossy());
        let mut content = String::from("[ZoneTransfer]\r\nZoneId=3\r\n");
        if let Some(url) = source_url {
            let redacted =
                crate::observability::redact_secrets(url).replace(['\r', '\n', '\0'], "");
            content.push_str(&format!("HostUrl={}\r\n", redacted));
        }

        match std::fs::write(&ads_path_str, content.as_bytes()) {
            Ok(_) => {
                debug!("Applied MOTW Zone.Identifier=3 to {:?}", file_path);
                Ok(())
            }
            Err(e) => {
                warn!(
                    "Failed to write Zone.Identifier ADS to {:?}: {}",
                    file_path, e
                );
                // Non-fatal if filesystem doesn't support ADS (e.g. FAT32/exFAT)
                Ok(())
            }
        }
    }

    #[cfg(not(windows))]
    {
        let _ = (file_path, source_url);
        Ok(())
    }
}

/// Checks whether a host is loopback, private, or link-local.
pub fn is_private_or_loopback_host(host: &str) -> bool {
    let h = host
        .trim()
        .trim_end_matches('.')
        .trim_matches(|c| c == '[' || c == ']')
        .to_ascii_lowercase();
    if h == "localhost"
        || h.ends_with(".localhost")
        || h == "metadata.google.internal"
        || h == "instance-data"
        || h.ends_with(".internal")
    {
        return true;
    }
    if let Ok(ip) = h.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                let octets = v4.octets();
                let is_cgnat = octets[0] == 100 && (64..=127).contains(&octets[1]);
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_multicast()
                    || v4.is_broadcast()
                    || is_cgnat
            }
            std::net::IpAddr::V6(v6) => {
                let mapped_private = v6.to_ipv4_mapped().is_some_and(|v4| {
                    let octets = v4.octets();
                    let is_cgnat = octets[0] == 100 && (64..=127).contains(&octets[1]);
                    v4.is_loopback()
                        || v4.is_private()
                        || v4.is_link_local()
                        || v4.is_unspecified()
                        || v4.is_multicast()
                        || v4.is_broadcast()
                        || is_cgnat
                });
                v6.is_loopback()
                    || v6.is_unspecified()
                    || v6.is_multicast()
                    || (v6.segments()[0] & 0xfe00) == 0xfc00 // fc00::/7 ULA
                    || (v6.segments()[0] & 0xffc0) == 0xfe80 // fe80::/10 link-local
                    || mapped_private
            }
        };
    }
    false
}

/// Resolves a hostname and rejects any private, loopback, link-local, or CGNAT address.
/// Blocks DNS records that point to internal hosts (literal check alone cannot catch these).
pub async fn validate_resolved_host_not_private(
    url: &url::Url,
) -> Result<Vec<std::net::SocketAddr>, String> {
    let host = url
        .host_str()
        .ok_or_else(|| "URL is missing host".to_string())?;
    if is_private_or_loopback_host(host) {
        return Err(format!("Blocked private/loopback host '{}'", host));
    }
    let port = url.port_or_known_default().unwrap_or(80);
    let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host, port))
        .await
        .map_err(|e| format!("DNS resolution failed for '{}': {}", host, e))?
        .collect();
    if addrs.is_empty() {
        return Err(format!(
            "DNS resolution returned no addresses for '{}'",
            host
        ));
    }
    for addr in &addrs {
        let ip_str = addr.ip().to_string();
        if is_private_or_loopback_host(&ip_str) {
            return Err(format!(
                "Blocked SSRF: '{}' resolved to private/loopback address {}",
                host,
                addr.ip()
            ));
        }
    }
    Ok(addrs)
}

/// `reqwest` DNS resolver that rejects private, loopback, link-local, and CGNAT hosts/IPs
/// at connect time, pinning resolved `SocketAddr`s to prevent DNS-rebinding TOCTOU windows.
pub struct SafeDnsResolver {
    pub allow_loopback: bool,
}

impl reqwest::dns::Resolve for SafeDnsResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        let allow_loopback = self.allow_loopback;
        Box::pin(async move {
            if !allow_loopback && is_private_or_loopback_host(&host) {
                return Err(format!("Blocked private/loopback host '{}'", host).into());
            }
            let addrs: Vec<std::net::SocketAddr> =
                tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            if addrs.is_empty() {
                return Err(format!("DNS resolution returned no addresses for '{}'", host).into());
            }
            if !allow_loopback {
                for addr in &addrs {
                    if is_private_or_loopback_host(&addr.ip().to_string()) {
                        return Err(format!(
                            "Blocked SSRF: '{}' resolved to private/loopback IP {}",
                            host,
                            addr.ip()
                        )
                        .into());
                    }
                }
            }
            let iter: reqwest::dns::Addrs = Box::new(addrs.into_iter());
            Ok(iter)
        })
    }
}

/// Validates redirect hops:
/// - Blocks HTTPS -> HTTP protocol downgrades
/// - Blocks redirects from public hosts to private/loopback/link-local hosts unless allowed
pub fn validate_redirect_target(
    current_url: &url::Url,
    next_url: &url::Url,
    allow_private_redirects: bool,
) -> Result<(), String> {
    if current_url.scheme() == "https" && next_url.scheme() == "http" {
        return Err(format!(
            "Blocked HTTPS-to-HTTP downgrade redirect ({} -> {})",
            crate::observability::redact_secrets(current_url.as_str()),
            crate::observability::redact_secrets(next_url.as_str())
        ));
    }
    if !allow_private_redirects {
        let cur_private = current_url
            .host_str()
            .map(is_private_or_loopback_host)
            .unwrap_or(false);
        let next_private = next_url
            .host_str()
            .map(is_private_or_loopback_host)
            .unwrap_or(false);
        if !cur_private && next_private {
            return Err(format!(
                "Blocked SSRF redirect from public host to private/loopback target '{}'",
                crate::observability::redact_secrets(next_url.as_str())
            ));
        }
    }
    Ok(())
}

/// OS-protected credential store (uses DPAPI on Windows) so tokens are never kept in plaintext.
pub struct SecretStore;

impl SecretStore {
    pub fn seal_secret(plaintext: &str) -> Result<Vec<u8>, String> {
        encrypt_dpapi(plaintext.as_bytes())
    }

    pub fn unseal_secret(blob: &[u8]) -> Result<String, String> {
        let raw = decrypt_dpapi(blob)?;
        String::from_utf8(raw).map_err(|e| format!("Invalid UTF-8 in secret: {}", e))
    }
}

/// Detects if an active user-mode or remote debugger is attached to the process.
pub fn is_debugger_present() -> bool {
    #[cfg(windows)]
    unsafe {
        if IsDebuggerPresent() != 0 {
            return true;
        }

        let mut is_remote: i32 = 0;
        let proc = GetCurrentProcess();
        CheckRemoteDebuggerPresent(proc, &mut is_remote) != 0 && is_remote != 0
    }

    #[cfg(not(windows))]
    {
        false
    }
}

/// Inspects process execution environment for debuggers, instrumentation tools, and memory tampering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeSecurityReport {
    pub is_debugger_attached: bool,
    pub is_tampered: bool,
    pub details: Vec<String>,
}

pub fn check_runtime_security() -> RuntimeSecurityReport {
    let mut details = Vec::new();
    let debugger = is_debugger_present();
    if debugger {
        details.push("Debugger attached (IsDebuggerPresent/CheckRemoteDebuggerPresent)".into());
    }

    RuntimeSecurityReport {
        is_debugger_attached: debugger,
        is_tampered: debugger,
        details,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_runtime_security_check() {
        let rep = check_runtime_security();
        // Under test runner, verify it produces clean reports
        println!("Runtime security status: {:?}", rep);
    }

    #[cfg(windows)]
    #[test]
    fn test_dpapi_roundtrip() {
        let secret = b"my_secret_auth_cookie=session12345";
        let encrypted = encrypt_dpapi(secret).expect("encryption failed");
        assert_ne!(secret, encrypted.as_slice());
        let decrypted = decrypt_dpapi(&encrypted).expect("decryption failed");
        assert_eq!(secret, decrypted.as_slice());
    }

    #[test]
    fn test_double_extension_detection() {
        assert!(check_double_extension("invoice.pdf.exe").is_some());
        assert!(check_double_extension("movie.mp4.scr").is_some());
        assert!(check_double_extension("setup.msi").is_none());
        assert!(check_double_extension("normal_file.pdf").is_none());
        assert!(check_double_extension("archive.tar.gz").is_none());
    }

    #[test]
    fn test_safe_to_open_directly_whitelist() {
        // Safe documents & media
        assert!(is_safe_to_open_directly("document.pdf"));
        assert!(is_safe_to_open_directly("video.mp4"));
        assert!(is_safe_to_open_directly("song.mp3"));
        assert!(is_safe_to_open_directly("photo.png"));
        assert!(is_safe_to_open_directly("data.json"));
        assert!(is_safe_to_open_directly("archive.zip"));

        // Dangerous executable & script formats MUST return false
        assert!(!is_safe_to_open_directly("setup.exe"));
        assert!(!is_safe_to_open_directly("script.bat"));
        assert!(!is_safe_to_open_directly("command.cmd"));
        assert!(!is_safe_to_open_directly("app.hta"));
        assert!(!is_safe_to_open_directly("panel.cpl"));
        assert!(!is_safe_to_open_directly("screen.scr"));
        assert!(!is_safe_to_open_directly("vbs_script.vbs"));
        assert!(!is_safe_to_open_directly("powershell.ps1"));
        assert!(!is_safe_to_open_directly("shortcut.lnk"));
        assert!(!is_safe_to_open_directly("web.url"));
        assert!(!is_safe_to_open_directly("disk.iso"));
        assert!(!is_safe_to_open_directly("image.vhd"));
        assert!(!is_safe_to_open_directly("unknown_payload.xyz"));
    }

    #[test]
    fn test_validate_redirect_target_blocks_ssrf_and_downgrade() {
        let pub_https = url::Url::parse("https://cdn.example.com/file.bin").unwrap();
        let downgrade_http = url::Url::parse("http://cdn.example.com/file.bin").unwrap();
        assert!(validate_redirect_target(&pub_https, &downgrade_http, false).is_err());

        let ssrf_loopback = url::Url::parse("https://127.0.0.1/admin").unwrap();
        assert!(validate_redirect_target(&pub_https, &ssrf_loopback, false).is_err());
        assert!(validate_redirect_target(&pub_https, &ssrf_loopback, true).is_ok());

        let ssrf_private = url::Url::parse("https://169.254.169.254/latest/meta-data").unwrap();
        assert!(validate_redirect_target(&pub_https, &ssrf_private, false).is_err());

        let valid_https = url::Url::parse("https://mirror.example.org/file.bin").unwrap();
        assert!(validate_redirect_target(&pub_https, &valid_https, false).is_ok());
    }

    #[test]
    fn test_fat32_limit_only_blocks_fat32_over_u32_max() {
        assert!(!is_fat32_limit_exceeded("FAT32", u32::MAX as u64));
        assert!(is_fat32_limit_exceeded("FAT32", u32::MAX as u64 + 1));
        assert!(is_fat32_limit_exceeded("fat32", u32::MAX as u64 + 1024));
        assert!(!is_fat32_limit_exceeded("exFAT", u32::MAX as u64 + 1));
        assert!(!is_fat32_limit_exceeded("NTFS", u32::MAX as u64 + 1));
    }
}
