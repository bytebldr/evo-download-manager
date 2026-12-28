//! Safe, opt-in post-download archive extraction using system `tar.exe` / `tar`.
//! Zero idle memory overhead: runs only when a download completes and the user enables it.

use std::path::{Path, PathBuf};
use std::time::Duration;

const SUPPORTED_SUFFIXES: &[&str] = &[
    ".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.bz2", ".tbz2", ".tar", ".zip", ".7z",
];

pub fn is_supported_archive(path: &Path) -> bool {
    let lower = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    SUPPORTED_SUFFIXES.iter().any(|s| lower.ends_with(s))
}

/// Computes a clean destination subfolder named after the archive (e.g. `foo.tar.gz` -> `foo`).
pub fn archive_destination_dir(archive_path: &Path) -> PathBuf {
    let name = archive_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("extracted");
    let lower = name.to_ascii_lowercase();
    let stem = SUPPORTED_SUFFIXES
        .iter()
        .find(|s| lower.ends_with(*s))
        .map(|s| &name[..name.len() - s.len()])
        .unwrap_or(name);
    let trimmed_stem = stem.trim();
    // Reject dot-component stems (e.g. `...zip` -> `..`) that would escape the downloads folder.
    let safe_stem = if trimmed_stem.is_empty()
        || trimmed_stem == "."
        || trimmed_stem == ".."
        || trimmed_stem.contains(['/', '\\'])
    {
        "extracted"
    } else {
        trimmed_stem
    };
    archive_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(safe_stem)
}

/// Rejects Zip-Slip / path-traversal archive member names before extraction.
pub fn is_safe_archive_entry(entry: &str) -> bool {
    let trimmed = entry.trim();
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.starts_with('/') || trimmed.starts_with('\\') {
        return false;
    }
    // Block Windows drive-qualified paths such as "C:\foo" or "C:/foo".
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return false;
    }
    !trimmed.split(['/', '\\']).any(|seg| seg == "..")
}

/// Extracts `archive_path` into a dedicated subfolder after verifying all member paths are safe.
pub async fn extract_archive_safely(
    archive_path: &Path,
    delete_after: bool,
) -> Result<PathBuf, String> {
    if !is_supported_archive(archive_path) {
        return Err("Unsupported archive format".into());
    }
    if !archive_path.is_file() {
        return Err("Archive file not found".into());
    }

    let tar_bin = if cfg!(windows) { "tar.exe" } else { "tar" };

    // Pre-flight verbose listing to block Zip-Slip paths AND symlink/hardlink entries.
    const MAX_ARCHIVE_ENTRIES: usize = 50_000;
    const MAX_EXTRACTED_BYTES: u64 = 10 * 1024 * 1024 * 1024; // 10 GiB quota
    let mut list_cmd = tokio::process::Command::new(tar_bin);
    list_cmd.arg("-tvf").arg(archive_path).kill_on_drop(true);
    #[cfg(windows)]
    list_cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    let list_out = tokio::time::timeout(Duration::from_secs(30), list_cmd.output())
        .await
        .map_err(|_| "Archive listing timed out".to_string())?
        .map_err(|e| format!("Failed to inspect archive: {}", e))?;
    if !list_out.status.success() {
        return Err(format!(
            "Failed to inspect archive (exit {:?})",
            list_out.status.code()
        ));
    }
    let listing = String::from_utf8_lossy(&list_out.stdout);
    let mut entry_count = 0usize;
    let mut total_uncompressed = 0u64;
    for line in listing.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        entry_count += 1;
        if entry_count > MAX_ARCHIVE_ENTRIES {
            return Err("Archive exceeds maximum allowed entry count (50,000)".into());
        }
        // Reject symlink ('l') and hardlink ('h') entries in `tar -tvf` output.
        if let Some(first_ch) = trimmed.chars().next() {
            if matches!(first_ch, 'l' | 'h' | 'b' | 'c' | 'p') {
                return Err(format!(
                    "Blocked unsafe archive link/special entry: {}",
                    trimmed
                ));
            }
        }
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        if let Some(size_tok) = tokens.get(4) {
            if let Ok(sz) = size_tok.parse::<u64>() {
                total_uncompressed = total_uncompressed.saturating_add(sz);
                if total_uncompressed > MAX_EXTRACTED_BYTES {
                    return Err("Archive exceeds maximum allowed extracted size (10 GiB)".into());
                }
            }
        }
        // Validate the full entry path after the first 8 whitespace columns (handles spaces in filenames).
        let name_part = {
            let mut rest = trimmed;
            let mut skipped = 0usize;
            while skipped < 8 {
                let ws_idx = rest.find(char::is_whitespace);
                if let Some(i) = ws_idx {
                    rest = rest[i..].trim_start();
                    skipped += 1;
                } else {
                    break;
                }
            }
            if skipped == 8 && !rest.is_empty() {
                rest
            } else {
                tokens.last().copied().unwrap_or("")
            }
        };
        if !name_part.is_empty() && !is_safe_archive_entry(name_part) {
            return Err(format!("Blocked unsafe archive entry path: {}", name_part));
        }
    }

    let parent_dir = archive_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()
        .map_err(|e| format!("Failed to resolve download directory: {}", e))?;
    let dest_dir = archive_destination_dir(archive_path);
    tokio::fs::create_dir_all(&dest_dir)
        .await
        .map_err(|e| format!("Failed to create extract folder: {}", e))?;
    let canonical_dest = dest_dir
        .canonicalize()
        .map_err(|e| format!("Failed to resolve extract folder: {}", e))?;
    if !canonical_dest.starts_with(&parent_dir) || canonical_dest == parent_dir {
        return Err("Blocked archive extraction outside download directory".into());
    }

    let mut ext_cmd = tokio::process::Command::new(tar_bin);
    ext_cmd
        .arg("-xf")
        .arg(archive_path)
        .arg("-C")
        .arg(&canonical_dest)
        .kill_on_drop(true);
    #[cfg(windows)]
    ext_cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    let status = tokio::time::timeout(Duration::from_secs(180), ext_cmd.status())
        .await
        .map_err(|_| "Archive extraction timed out".to_string())?
        .map_err(|e| format!("Failed to extract archive: {}", e))?;
    if !status.success() {
        return Err(format!(
            "Archive extraction failed (exit {:?})",
            status.code()
        ));
    }

    if delete_after {
        let _ = crate::os::files::send_to_recycle_bin(archive_path);
    }

    Ok(dest_dir)
}

pub fn spawn_post_download_extract(full_path: PathBuf, store: edm_store::Store) {
    if !is_supported_archive(&full_path) {
        return;
    }
    let (enabled, delete_after) = store
        .get_setting("app_settings")
        .ok()
        .flatten()
        .and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok())
        .map(|v| {
            let d = v.get("downloads");
            let en = d
                .and_then(|x| x.get("autoExtractArchives"))
                .and_then(|b| b.as_bool())
                .unwrap_or(false);
            let del = d
                .and_then(|x| x.get("deleteArchiveAfterExtract"))
                .and_then(|b| b.as_bool())
                .unwrap_or(false);
            (en, del)
        })
        .unwrap_or((false, false));

    if !enabled {
        return;
    }

    tokio::spawn(async move {
        if let Err(err) = extract_archive_safely(&full_path, delete_after).await {
            tracing::warn!(
                "[ARCHIVE] Auto-extract skipped for {:?}: {}",
                full_path,
                err
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_supported_archives_and_stems() {
        assert!(is_supported_archive(Path::new("C:\\Downloads\\app.zip")));
        assert!(is_supported_archive(Path::new("C:\\Downloads\\src.tar.gz")));
        assert!(is_supported_archive(Path::new("C:\\Downloads\\data.7z")));
        assert!(!is_supported_archive(Path::new("C:\\Downloads\\video.mp4")));

        assert_eq!(
            archive_destination_dir(Path::new("C:\\Downloads\\src.tar.gz")),
            PathBuf::from("C:\\Downloads\\src")
        );
        assert_eq!(
            archive_destination_dir(Path::new("C:\\Downloads\\app.zip")),
            PathBuf::from("C:\\Downloads\\app")
        );
    }

    #[test]
    fn blocks_zip_slip_entries() {
        assert!(is_safe_archive_entry("folder/file.txt"));
        assert!(is_safe_archive_entry("a/b/c.bin"));
        assert!(!is_safe_archive_entry("../evil.exe"));
        assert!(!is_safe_archive_entry("folder/../../evil.exe"));
        assert!(!is_safe_archive_entry("/etc/passwd"));
        assert!(!is_safe_archive_entry("\\Windows\\System32\\cmd.exe"));
        assert!(!is_safe_archive_entry("C:\\temp\\evil.bat"));
    }
}
