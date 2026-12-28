use std::path::{Path, PathBuf};

use super::conflicts::{guard_restricted_system_dir, resolve_filename_conflict};

pub(crate) fn classify_category(filename: &str, is_p2p: bool, is_stream: bool) -> &'static str {
    let ext = filename
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();

    if is_p2p || ext == "torrent" {
        "Compressed"
    } else if is_stream
        || matches!(
            ext.as_str(),
            "mp4"
                | "mkv"
                | "webm"
                | "avi"
                | "mov"
                | "flv"
                | "wmv"
                | "m4v"
                | "ts"
                | "mts"
                | "m2ts"
                | "vob"
                | "ogv"
                | "3gp"
                | "3g2"
                | "rm"
                | "rmvb"
                | "divx"
                | "asf"
        )
    {
        "Video"
    } else if matches!(
        ext.as_str(),
        "mp3"
            | "flac"
            | "wav"
            | "aac"
            | "ogg"
            | "m4a"
            | "wma"
            | "opus"
            | "aiff"
            | "alac"
            | "mid"
            | "midi"
            | "ape"
            | "ac3"
            | "dts"
            | "amr"
    ) {
        "Music"
    } else if matches!(
        ext.as_str(),
        "jpg"
            | "jpeg"
            | "png"
            | "gif"
            | "webp"
            | "avif"
            | "svg"
            | "bmp"
            | "ico"
            | "tiff"
            | "tif"
            | "psd"
            | "ai"
            | "raw"
            | "cr2"
            | "nef"
            | "heic"
            | "heif"
            | "dng"
    ) {
        "Pictures"
    } else if matches!(
        ext.as_str(),
        "pdf"
            | "doc"
            | "docx"
            | "xls"
            | "xlsx"
            | "ppt"
            | "pptx"
            | "txt"
            | "rtf"
            | "odt"
            | "ods"
            | "odp"
            | "csv"
            | "tsv"
            | "md"
            | "epub"
            | "mobi"
            | "azw3"
            | "djvu"
            | "pages"
            | "numbers"
            | "key"
    ) {
        "Documents"
    } else if matches!(
        ext.as_str(),
        "zip"
            | "rar"
            | "7z"
            | "tar"
            | "gz"
            | "bz2"
            | "xz"
            | "zst"
            | "lz4"
            | "iso"
            | "dmg"
            | "img"
            | "vhd"
            | "vhdx"
            | "tgz"
            | "tbz2"
            | "txz"
            | "cab"
            | "cpio"
            | "z"
            | "lzma"
            | "pkg"
            | "deb"
            | "rpm"
            | "wim"
    ) {
        "Compressed"
    } else {
        "Programs"
    }
}

fn canonical_category_from_rule(id: &str, name: &str) -> &'static str {
    let key = if !id.trim().is_empty() { id } else { name };
    if key.eq_ignore_ascii_case("video") {
        "Video"
    } else if key.eq_ignore_ascii_case("audio") || key.eq_ignore_ascii_case("music") {
        "Music"
    } else if key.eq_ignore_ascii_case("pictures") || key.eq_ignore_ascii_case("images") {
        "Pictures"
    } else if key.eq_ignore_ascii_case("documents") {
        "Documents"
    } else if key.eq_ignore_ascii_case("archives") || key.eq_ignore_ascii_case("compressed") {
        "Compressed"
    } else {
        "Programs"
    }
}

fn ensure_single_edm_dir(base: &Path) -> PathBuf {
    let s = base.to_string_lossy();
    let trimmed = s.trim_end_matches(['\\', '/']);
    if trimmed
        .rsplit(['\\', '/'])
        .next()
        .map(|seg| seg.eq_ignore_ascii_case("EDM"))
        .unwrap_or(false)
    {
        PathBuf::from(trimmed)
    } else {
        PathBuf::from(trimmed).join("EDM")
    }
}

fn fixed_edm_subfolder(category: &str) -> &'static str {
    match category {
        "Video" => "Video",
        "Music" => "Audio",
        "Pictures" => "Pictures",
        "Documents" => "Documents",
        "Compressed" => "Archives",
        _ => "Programs",
    }
}

/// Resolve sanitized filename, destination directory (with category routing + security guard),
/// conflict policy handling, and final category.
pub(crate) fn resolve_destination(
    settings_val: Option<&serde_json::Value>,
    url: &str,
    filename: Option<&str>,
    suggested_filename: Option<&str>,
    save_dir: Option<&PathBuf>,
    flags: (bool, bool, bool),
) -> Result<(String, PathBuf, &'static str), String> {
    let (is_p2p, is_stream, is_resuming) = flags;
    let raw_name = match filename {
        Some(f) if !f.trim().is_empty() && f != "download" && f != "download.bin" => f.to_string(),
        _ => {
            if let Some(suggested) = suggested_filename {
                suggested.to_string()
            } else {
                extract_filename_from_url(url)
            }
        }
    };
    let clean_name = edm_core::sanitizer::Sanitizer::sanitize_filename(&raw_name);

    let default_downloads_path = std::env::var("USERPROFILE")
        .map(|p| PathBuf::from(p).join("Downloads"))
        .unwrap_or_else(|_| std::env::temp_dir());

    let configured_default_dir = settings_val
        .and_then(|v| v.get("downloads"))
        .and_then(|d| d.get("defaultDirectory"))
        .and_then(|s| s.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);

    let mut save_path = save_dir
        .cloned()
        .or_else(|| configured_default_dir.clone())
        .unwrap_or_else(|| default_downloads_path.clone());

    let ext = clean_name
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let resolved_category =
        resolve_category_with_settings(settings_val, &clean_name, &ext, is_p2p, is_stream);

    let is_default_save_dir = save_dir.is_none()
        || save_path == default_downloads_path
        || configured_default_dir
            .as_ref()
            .map(|d| d == &save_path)
            .unwrap_or(false);

    if is_default_save_dir {
        if let Some(target) = resolve_category_dir(
            settings_val,
            &ext,
            resolved_category,
            &default_downloads_path,
        ) {
            let _ = std::fs::create_dir_all(&target);
            save_path = target;
        }
    }

    let _ = std::fs::create_dir_all(&save_path);
    guard_restricted_system_dir(&save_path)?;

    let conflict_policy = settings_val
        .and_then(|v| v.get("storage"))
        .and_then(|s| s.get("filenameConflictPolicy"))
        .and_then(|p| p.as_str())
        .unwrap_or("ask");

    let final_clean_name =
        resolve_filename_conflict(&save_path, clean_name, conflict_policy, is_resuming)?;

    if let Some(warn_msg) = edm_core::security::check_double_extension(&final_clean_name) {
        tracing::warn!("[SECURITY] {}", warn_msg);
    }

    let final_ext = final_clean_name
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let final_category = resolve_category_with_settings(
        settings_val,
        &final_clean_name,
        &final_ext,
        is_p2p,
        is_stream,
    );
    Ok((final_clean_name, save_path, final_category))
}

fn extract_filename_from_url(url: &str) -> String {
    let path_part = url
        .split('/')
        .next_back()
        .unwrap_or("download.bin")
        .split('?')
        .next()
        .unwrap_or("download.bin");
    if path_part.is_empty() || path_part == "download" || path_part == "download.bin" {
        if let Ok(parsed) = url::Url::parse(url) {
            for (k, v) in parsed.query_pairs() {
                if (k == "filename" || k == "file" || k == "title" || k == "name")
                    && !v.trim().is_empty()
                {
                    return v.to_string();
                }
            }
        }
        "download.bin".to_string()
    } else {
        path_part.to_string()
    }
}

fn resolve_category_with_settings(
    settings_val: Option<&serde_json::Value>,
    clean_name: &str,
    ext: &str,
    is_p2p: bool,
    is_stream: bool,
) -> &'static str {
    if is_p2p || ext == "torrent" {
        return "Compressed";
    }
    if is_stream {
        return "Video";
    }
    if let Some(cats) = settings_val
        .and_then(|v| v.get("categories"))
        .and_then(|c| c.as_array())
    {
        for cat in cats {
            if !cat.get("enabled").and_then(|e| e.as_bool()).unwrap_or(true) {
                continue;
            }
            let matches = cat
                .get("extensions")
                .and_then(|exts| exts.as_array())
                .map(|arr| {
                    arr.iter().any(|e| {
                        e.as_str()
                            .map(|s| s.trim_start_matches('.').eq_ignore_ascii_case(ext))
                            .unwrap_or(false)
                    })
                })
                .unwrap_or(false);
            if matches {
                let id = cat.get("id").and_then(|i| i.as_str()).unwrap_or("");
                let name = cat.get("name").and_then(|n| n.as_str()).unwrap_or("");
                return canonical_category_from_rule(id, name);
            }
        }
    }
    classify_category(clean_name, is_p2p, is_stream)
}

fn resolve_category_dir(
    settings_val: Option<&serde_json::Value>,
    ext: &str,
    category: &str,
    default_downloads_path: &Path,
) -> Option<PathBuf> {
    let folder_mode = settings_val
        .and_then(|v| v.get("storage"))
        .and_then(|s| s.get("folderMode"))
        .and_then(|m| m.as_str())
        .unwrap_or("fixed");

    if folder_mode == "none" || folder_mode == "flat" {
        return None;
    }

    if folder_mode == "fixed" {
        let base_dir = settings_val
            .and_then(|v| v.get("downloads"))
            .and_then(|d| d.get("defaultDirectory"))
            .and_then(|s| s.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| default_downloads_path.to_path_buf());
        let edm_root = ensure_single_edm_dir(&base_dir);
        for sub in [
            "Programs",
            "Video",
            "Audio",
            "Pictures",
            "Documents",
            "Archives",
        ] {
            let _ = std::fs::create_dir_all(edm_root.join(sub));
        }
        return Some(edm_root.join(fixed_edm_subfolder(category)));
    }

    let mut routed_path: Option<PathBuf> = None;

    if let Some(settings) = settings_val {
        if let Some(cats) = settings.get("categories").and_then(|c| c.as_array()) {
            // 1. Prefer exact extension match in enabled user categories
            for cat in cats {
                if !cat.get("enabled").and_then(|e| e.as_bool()).unwrap_or(true) {
                    continue;
                }
                let matches = cat
                    .get("extensions")
                    .and_then(|exts| exts.as_array())
                    .map(|arr| {
                        arr.iter().any(|e| {
                            e.as_str()
                                .map(|s| s.trim_start_matches('.').eq_ignore_ascii_case(ext))
                                .unwrap_or(false)
                        })
                    })
                    .unwrap_or(false);

                if matches {
                    if let Some(dest) = cat.get("destinationDirectory").and_then(|d| d.as_str()) {
                        if !dest.trim().is_empty() {
                            routed_path = Some(PathBuf::from(dest.trim()));
                            break;
                        }
                    }
                }
            }

            // 2. Fallback to matching category ID/name (e.g. Compressed -> archives, Music -> audio)
            if routed_path.is_none() {
                for cat in cats {
                    if !cat.get("enabled").and_then(|e| e.as_bool()).unwrap_or(true) {
                        continue;
                    }
                    let id = cat.get("id").and_then(|i| i.as_str()).unwrap_or("");
                    let name = cat.get("name").and_then(|n| n.as_str()).unwrap_or("");
                    if canonical_category_from_rule(id, name).eq_ignore_ascii_case(category) {
                        if let Some(dest) = cat.get("destinationDirectory").and_then(|d| d.as_str())
                        {
                            if !dest.trim().is_empty() {
                                routed_path = Some(PathBuf::from(dest.trim()));
                                break;
                            }
                        }
                    }
                }
            }
        }
    }

    if routed_path.is_none() {
        let dirs = crate::os::get_system_user_dirs_internal();
        routed_path = Some(match category {
            "Video" => PathBuf::from(dirs.videos),
            "Music" => PathBuf::from(dirs.music),
            "Pictures" => PathBuf::from(dirs.pictures),
            "Documents" => PathBuf::from(dirs.documents),
            "Compressed" => PathBuf::from(dirs.downloads).join("Archives"),
            _ => PathBuf::from(dirs.downloads).join("Programs"),
        });
    }

    routed_path
}

