use std::path::Path;

pub(super) fn guard_restricted_system_dir(save_path: &Path) -> Result<(), String> {
    // Normalize separators, resolve `..`/`.` lexically, and canonicalize when path exists
    // so forward slashes, traversal segments, or junctions cannot bypass the guard.
    let resolved = save_path
        .canonicalize()
        .unwrap_or_else(|_| save_path.to_path_buf());
    let mut parts: Vec<String> = Vec::new();
    for comp in resolved.components() {
        match comp {
            std::path::Component::ParentDir => {
                parts.pop();
            }
            std::path::Component::CurDir => {}
            other => parts.push(other.as_os_str().to_string_lossy().to_ascii_lowercase()),
        }
    }
    let normalized = parts.join("\\");
    if normalized.contains(r"\windows\system32")
        || normalized.contains(r"\windows\syswow64")
        || normalized.contains(r"\start menu\programs\startup")
        || normalized.contains(r"\microsoft\windows\start menu")
    {
        return Err(
            "Security violation: Target download directory is a restricted Windows system location"
                .into(),
        );
    }
    Ok(())
}

fn auto_rename(save_path: &Path, clean_name: String) -> String {
    let resolved_path = edm_core::sanitizer::Sanitizer::resolve_duplicate(save_path, &clean_name);
    let mut candidate = resolved_path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or(clean_name);
    // Also skip names whose `.edmpart` partial file already exists so concurrent starts never collide.
    let (stem, ext) = match candidate.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{}", e)),
        None => (candidate.clone(), String::new()),
    };
    let mut counter = 1u32;
    while counter < 10_000
        && (save_path.join(&candidate).exists()
            || save_path.join(format!("{}.edmpart", candidate)).exists())
    {
        candidate = format!("{} ({}){}", stem, counter, ext);
        counter += 1;
    }
    candidate
}

pub(super) fn resolve_filename_conflict(
    save_path: &Path,
    clean_name: String,
    conflict_policy: &str,
    is_resuming: bool,
) -> Result<String, String> {
    let target_file_path = save_path.join(&clean_name);
    if is_resuming || !target_file_path.exists() {
        return Ok(clean_name);
    }

    match conflict_policy {
        "overwrite" => Ok(clean_name),
        "skip" => Err(
            "Download skipped: target file already exists in destination (conflict policy: skip)"
                .into(),
        ),
        "rename" => Ok(auto_rename(save_path, clean_name)),
        _ => {
            #[cfg(windows)]
            {
                use std::ffi::OsStr;
                use std::os::windows::ffi::OsStrExt;
                #[link(name = "user32")]
                extern "system" {
                    fn MessageBoxW(
                        hWnd: *mut std::ffi::c_void,
                        lpText: *const u16,
                        lpCaption: *const u16,
                        uType: u32,
                    ) -> i32;
                }
                const MB_YESNOCANCEL: u32 = 0x00000003;
                const MB_ICONQUESTION: u32 = 0x00000020;
                const IDYES: i32 = 6;
                const IDNO: i32 = 7;

                let prompt_text = format!(
                    "File Conflict Detected:\n\nA file named '{}' already exists in the destination folder:\n{}\n\n• Click [Yes] to OVERWRITE the existing file.\n• Click [No] to AUTO-RENAME to avoid collision.\n• Click [Cancel] to abort this download.",
                    clean_name,
                    save_path.display()
                );
                let caption = "EDM - File Collision Conflict";

                let w_text: Vec<u16> = OsStr::new(&prompt_text)
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
                let w_cap: Vec<u16> = OsStr::new(caption)
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();

                let ret = unsafe {
                    MessageBoxW(
                        std::ptr::null_mut(),
                        w_text.as_ptr(),
                        w_cap.as_ptr(),
                        MB_YESNOCANCEL | MB_ICONQUESTION,
                    )
                };

                match ret {
                    IDYES => Ok(clean_name),
                    IDNO => Ok(auto_rename(save_path, clean_name)),
                    _ => Err("Download cancelled by user (file collision)".into()),
                }
            }
            #[cfg(not(windows))]
            {
                Ok(auto_rename(save_path, clean_name))
            }
        }
    }
}

