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
    let safe_stem = if stem.trim().is_empty() {
        "extracted"
    } else {
        stem.trim()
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
    !trimmed
        .split(['/', '\\'])
        .any(|seg| seg == "..")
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

    // Pre-flight listing to block Zip-Slip entries before writing anything to disk.
    let mut list_cmd = tokio::process::Command::new(tar_bin);
    list_cmd.arg("-tf").arg(archive_path);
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
    for line in listing.lines() {
        if !is_safe_archive_entry(line) {
            return Err(format!("Blocked unsafe archive entry path: {}", line.trim()));
        }
    }

    let dest_dir = archive_destination_dir(archive_path);
    tokio::fs::create_dir_all(&dest_dir)
        .await
        .map_err(|e| format!("Failed to create extract folder: {}", e))?;

    let mut ext_cmd = tokio::process::Command::new(tar_bin);
    ext_cmd
        .arg("-xf")
        .arg(archive_path)
        .arg("-C")
        .arg(&dest_dir);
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
