//! Shared pure helpers reused across `edm-ipc`, `edm-nmh`, `edm-core`, and desktop crates
//! without pulling heavy networking or BitTorrent dependencies into the Native Messaging Host.

const RESERVED_WINDOWS_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Cleans and sanitizes a filename for Windows file systems:
/// - Strips path separators (`/`, `\`) and `..`
/// - Removes Unicode bidi overrides, zero-width characters, and BOM
/// - Replaces invalid characters (`<`, `>`, `:`, `"`, `/`, `\`, `|`, `?`, `*`) and control chars
/// - Prefixes reserved Windows device names (CON, PRN, AUX, NUL, COM1-9, LPT1-9)
/// - Strips trailing spaces and periods
/// - Enforces maximum filename length (255 bytes on a UTF-8 char boundary)
pub fn sanitize_filename(raw_name: &str) -> String {
    let trimmed = raw_name.trim();
    if trimmed.is_empty() {
        return "download".to_string();
    }

    let normalized = trimmed.replace('\\', "/");
    let last_segment = normalized
        .split('/')
        .rfind(|s| !s.is_empty() && *s != "..")
        .unwrap_or("download");

    let mut cleaned: String = last_segment
        .chars()
        .filter(|&c| {
            !matches!(
                c,
                '\u{202A}'..='\u{202E}'
                    | '\u{2066}'..='\u{2069}'
                    | '\u{200B}'..='\u{200F}'
                    | '\u{FEFF}'
            )
        })
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if (c as u32) < 32 || c == '\x7f' => '_',
            c => c,
        })
        .collect();

    while cleaned.ends_with('.') || cleaned.ends_with(' ') {
        cleaned.pop();
    }

    if cleaned.is_empty() {
        cleaned = "download".to_string();
    }

    let stem = match cleaned.find('.') {
        Some(idx) => &cleaned[..idx],
        None => &cleaned,
    }
    .trim_end_matches(['.', ' ']);

    if RESERVED_WINDOWS_NAMES
        .iter()
        .any(|&res| stem.eq_ignore_ascii_case(res))
    {
        cleaned = format!("_{}", cleaned);
    }

    if cleaned.len() > 255 {
        let mut end_idx = 255;
        while !cleaned.is_char_boundary(end_idx) && end_idx > 0 {
            end_idx -= 1;
        }
        cleaned.truncate(end_idx);
        while cleaned.ends_with('.') || cleaned.ends_with(' ') {
            cleaned.pop();
        }
    }

    cleaned
}

fn is_non_public_ipv4(v4: std::net::Ipv4Addr) -> bool {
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

/// Checks whether a hostname or literal IP targets loopback, private, link-local,
/// CGNAT (`100.64.0.0/10`), ULA (`fc00::/7`), or cloud metadata endpoints.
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
            std::net::IpAddr::V4(v4) => is_non_public_ipv4(v4),
            std::net::IpAddr::V6(v6) => {
                let mapped_private = v6.to_ipv4_mapped().is_some_and(is_non_public_ipv4);
                v6.is_loopback()
                    || v6.is_unspecified()
                    || v6.is_multicast()
                    || (v6.segments()[0] & 0xfe00) == 0xfc00
                    || (v6.segments()[0] & 0xffc0) == 0xfe80
                    || mapped_private
            }
        };
    }
    false
}

/// Returns the canonical EDM category name for a file extension (with or without leading `.`).
pub fn category_for_extension(ext: &str) -> &'static str {
    let clean = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    match clean.as_str() {
        "mp4" | "mkv" | "webm" | "avi" | "mov" | "flv" | "wmv" | "m4v" | "ts" | "mts" | "m2ts"
        | "vob" | "ogv" | "3gp" | "3g2" => "Video",
        "mp3" | "flac" | "wav" | "aac" | "ogg" | "m4a" | "wma" | "opus" | "aiff" | "alac" => {
            "Music"
        }
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "avif" | "svg" | "bmp" | "ico" | "tiff"
        | "tif" => "Pictures",
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" | "lz4" | "iso" | "dmg"
        | "img" | "vhd" | "vhdx" | "tgz" | "tbz2" | "txz" | "cab" | "cpio" | "z" | "lzma"
        | "pkg" | "deb" | "rpm" | "wim" | "torrent" => "Compressed",
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "rtf" | "odt"
        | "ods" | "odp" | "csv" | "tsv" | "md" | "epub" | "mobi" => "Documents",
        _ => "Programs",
    }
}

/// Strict whitelist of extensions safe to open directly via the OS shell.
/// Executables, scripts, HTML/SVG, shortcuts, and disk images return `false`.
pub fn is_safe_to_open_directly(filename: &str) -> bool {
    let Some((_, ext)) = filename.rsplit_once('.') else {
        return false;
    };
    let clean = ext.trim().to_ascii_lowercase();
    matches!(
        clean.as_str(),
        "txt"
            | "log"
            | "csv"
            | "json"
            | "xml"
            | "md"
            | "yaml"
            | "yml"
            | "mp4"
            | "mkv"
            | "webm"
            | "avi"
            | "mov"
            | "wmv"
            | "flv"
            | "m4v"
            | "mp3"
            | "flac"
            | "wav"
            | "aac"
            | "ogg"
            | "m4a"
            | "wma"
            | "opus"
            | "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "bmp"
            | "ico"
            | "tiff"
            | "tif"
            | "zip"
            | "rar"
            | "7z"
            | "tar"
            | "gz"
            | "bz2"
            | "xz"
            | "pdf"
            | "doc"
            | "docx"
            | "xls"
            | "xlsx"
            | "ppt"
            | "pptx"
            | "odt"
            | "ods"
            | "odp"
            | "epub"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sanitize_filename_edge_cases() {
        assert_eq!(sanitize_filename("CON.txt"), "_CON.txt");
        assert_eq!(sanitize_filename("../../evil.exe"), "evil.exe");
        assert_eq!(sanitize_filename("..\\..\\Windows\\cmd.exe"), "cmd.exe");
        assert_eq!(
            sanitize_filename("invoice\u{202E}gpj.exe"),
            "invoicegpj.exe"
        );
        assert_eq!(sanitize_filename("file:name?.mp4"), "file_name_.mp4");
        assert_eq!(sanitize_filename("trailing...   "), "trailing");
        assert_eq!(sanitize_filename("   "), "download");
        assert!(sanitize_filename(&"x".repeat(400)).len() <= 255);
    }

    #[test]
    fn test_is_private_or_loopback_host() {
        assert!(is_private_or_loopback_host("localhost"));
        assert!(is_private_or_loopback_host("sub.localhost."));
        assert!(is_private_or_loopback_host("127.0.0.1"));
        assert!(is_private_or_loopback_host("100.64.0.1"));
        assert!(is_private_or_loopback_host("169.254.169.254"));
        assert!(is_private_or_loopback_host("[::1]"));
        assert!(is_private_or_loopback_host("fc00::1"));
        assert!(is_private_or_loopback_host("::ffff:127.0.0.1"));
        assert!(is_private_or_loopback_host("metadata.google.internal"));
        assert!(!is_private_or_loopback_host("example.com"));
        assert!(!is_private_or_loopback_host("1.1.1.1"));
        assert!(!is_private_or_loopback_host("100.128.0.1"));
    }

    #[test]
    fn test_category_for_extension() {
        assert_eq!(category_for_extension(".MP4"), "Video");
        assert_eq!(category_for_extension("flac"), "Music");
        assert_eq!(category_for_extension("png"), "Pictures");
        assert_eq!(category_for_extension("torrent"), "Compressed");
        assert_eq!(category_for_extension("pdf"), "Documents");
        assert_eq!(category_for_extension("exe"), "Programs");
        assert_eq!(category_for_extension(""), "Programs");
    }

    #[test]
    fn test_is_safe_to_open_directly() {
        assert!(is_safe_to_open_directly("report.pdf"));
        assert!(is_safe_to_open_directly("photo.png"));
        assert!(!is_safe_to_open_directly("vector.svg"));
        assert!(!is_safe_to_open_directly("setup.exe"));
        assert!(!is_safe_to_open_directly("README"));
    }
}
