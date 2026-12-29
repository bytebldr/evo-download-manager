//! Phase 3 Observability:
//! - Central secret redaction for logs, URLs, headers, and diagnostic exports
//! - In-memory ring buffer for recent redacted log lines
//! - Diagnostic bundle ZIP exporter (manifest, redacted logs, telemetry history, probe, settings)

use serde::Serialize;
use std::collections::VecDeque;
use std::io::{self, Write};
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use crate::adaptive::AdaptiveTelemetry;
use crate::packs::FeaturePackManager;

const MAX_LOG_LINES: usize = 500;
static LOG_RING: OnceLock<Mutex<VecDeque<String>>> = OnceLock::new();

fn ring() -> &'static Mutex<VecDeque<String>> {
    LOG_RING.get_or_init(|| Mutex::new(VecDeque::with_capacity(MAX_LOG_LINES)))
}

/// Records a log line into the in-memory diagnostic ring buffer after redacting secrets.
pub fn record_diagnostic_log(line: &str) {
    let redacted = redact_secrets(line);
    let mut guard = ring().lock().unwrap_or_else(|p| p.into_inner());
    if guard.len() >= MAX_LOG_LINES {
        guard.pop_front();
    }
    guard.push_back(redacted);
}

pub fn recent_redacted_logs() -> Vec<String> {
    ring()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .iter()
        .cloned()
        .collect()
}

/// Central redaction layer: strips Bearer tokens, GitHub/HuggingFace tokens,
/// Cookie/Authorization headers, and signed-URL query strings.
pub fn redact_secrets(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    // 1. Strip userinfo (user:pass@) and query strings on http(s)/ftp/sftp URLs
    const SCHEMES: &[&str] = &["http://", "https://", "ftp://", "sftp://"];
    while let Some((pos, scheme_len)) = SCHEMES
        .iter()
        .filter_map(|s| rest.find(s).map(|p| (p, s.len())))
        .min_by_key(|&(p, _)| p)
    {
        out.push_str(&rest[..pos]);
        let after_scheme = &rest[pos..];
        let end = after_scheme
            .find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == '>' || c == ')')
            .unwrap_or(after_scheme.len());
        let url_slice = &after_scheme[..end];
        let (path_and_auth, has_query) = match url_slice.find('?') {
            Some(q_idx) => (&url_slice[..q_idx], true),
            None => (url_slice, false),
        };
        let authority_part = &path_and_auth[scheme_len..];
        let authority_end = authority_part.find('/').unwrap_or(authority_part.len());
        if let Some(at_idx) = authority_part[..authority_end].rfind('@') {
            out.push_str(&path_and_auth[..scheme_len]);
            out.push_str("[REDACTED]@");
            out.push_str(&path_and_auth[scheme_len + at_idx + 1..]);
        } else {
            out.push_str(path_and_auth);
        }
        if has_query {
            out.push_str("?[REDACTED_QUERY]");
        }
        rest = &after_scheme[end..];
    }
    out.push_str(rest);

    // 2. Redact known token prefixes and header patterns (ASCII case-insensitive)
    let mut cleaned = out;
    for prefix in [
        "Bearer ",
        "ghp_",
        "github_pat_",
        "hf_",
        "Cookie:",
        "Set-Cookie:",
        "Authorization:",
        "Proxy-Authorization:",
        "X-Api-Key:",
        "X-Auth-Token:",
        "x-edm-token:",
        "x-edm-token=",
        "--rpc-secret=",
    ] {
        cleaned = redact_token_prefix(&cleaned, prefix);
    }
    redact_user_paths(&cleaned)
}

fn redact_user_paths(input: &str) -> String {
    let mut out = input.to_string();
    for (marker, seps) in [
        (
            "\\Users\\",
            ['\\', '/', '"', '\'', ' ', '\r', '\n', ',', ';', ')'],
        ),
        (
            "\\\\Users\\\\",
            ['\\', '/', '"', '\'', ' ', '\r', '\n', ',', ';', ')'],
        ),
        (
            "/Users/",
            ['/', '\\', '"', '\'', ' ', '\r', '\n', ',', ';', ')'],
        ),
        (
            "/home/",
            ['/', '\\', '"', '\'', ' ', '\r', '\n', ',', ';', ')'],
        ),
    ] {
        let lower_marker = marker.to_ascii_lowercase();
        let mut rebuilt = String::with_capacity(out.len());
        let mut cursor = 0;
        let lower = out.to_ascii_lowercase();
        while let Some(rel) = lower[cursor..].find(&lower_marker) {
            let idx = cursor + rel;
            rebuilt.push_str(&out[cursor..idx]);
            rebuilt.push_str(&out[idx..idx + marker.len()]);
            let name_start = idx + marker.len();
            let name_end = out[name_start..]
                .find(|c: char| seps.contains(&c))
                .map(|r| name_start + r)
                .unwrap_or(out.len());
            if name_end > name_start {
                rebuilt.push_str("[USER]");
                cursor = name_end;
            } else {
                cursor = name_start;
            }
        }
        rebuilt.push_str(&out[cursor..]);
        out = rebuilt;
    }
    out
}

fn redact_token_prefix(input: &str, prefix: &str) -> String {
    let lower_input = input.to_ascii_lowercase();
    let lower_prefix = prefix.to_ascii_lowercase();
    let mut result = String::with_capacity(input.len());
    let mut cursor = 0;
    while let Some(rel) = lower_input[cursor..].find(&lower_prefix) {
        let idx = cursor + rel;
        result.push_str(&input[cursor..idx]);
        result.push_str(&input[idx..idx + prefix.len()]);
        let val_start = idx + prefix.len();
        let val_slice = &input[val_start..];
        let val_end = if prefix.ends_with(':') || prefix.ends_with(' ') {
            val_slice
                .find(['\n', '\r', '"', '\''])
                .unwrap_or(val_slice.len())
        } else {
            val_slice
                .find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ',' || c == '&')
                .unwrap_or(val_slice.len())
        };
        result.push_str("[REDACTED]");
        cursor = val_start + val_end;
    }
    result.push_str(&input[cursor..]);
    result
}

#[derive(Debug, Clone, Serialize)]
pub struct DiagnosticBundleInput {
    pub app_version: String,
    pub engine_version: String,
    pub os_info: String,
    pub telemetry_history: Vec<AdaptiveTelemetry>,
    pub probe_summary: serde_json::Value,
    pub settings_summary: serde_json::Value,
    pub extra_logs: Vec<String>,
}

/// Writes a diagnostic ZIP bundle to `output_zip_path` with all secrets redacted.
pub fn export_diagnostic_bundle(
    output_zip_path: &Path,
    input: &DiagnosticBundleInput,
) -> io::Result<()> {
    let manifest = serde_json::json!({
        "app_version": input.app_version,
        "engine_version": input.engine_version,
        "os_info": input.os_info,
        "packs": FeaturePackManager::list_all_packs(),
    });

    let mut logs = recent_redacted_logs();
    for line in &input.extra_logs {
        logs.push(redact_secrets(line));
    }

    let manifest_bytes =
        redact_secrets(&serde_json::to_string_pretty(&manifest).unwrap_or_default()).into_bytes();
    let logs_bytes = logs.join("\n").into_bytes();
    let telem_bytes =
        redact_secrets(&serde_json::to_string_pretty(&input.telemetry_history).unwrap_or_default())
            .into_bytes();
    let probe_bytes =
        redact_secrets(&serde_json::to_string_pretty(&input.probe_summary).unwrap_or_default())
            .into_bytes();
    let settings_bytes =
        redact_secrets(&serde_json::to_string_pretty(&input.settings_summary).unwrap_or_default())
            .into_bytes();

    let entries: Vec<(&str, &[u8])> = vec![
        ("manifest.json", &manifest_bytes),
        ("logs.txt", &logs_bytes),
        ("telemetry_history.json", &telem_bytes),
        ("probe_results.json", &probe_bytes),
        ("settings.json", &settings_bytes),
    ];

    write_stored_zip(output_zip_path, &entries)
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Minimal pure-Rust ZIP (STORED method) writer with zero external crate dependencies.
fn write_stored_zip(path: &Path, entries: &[(&str, &[u8])]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = std::fs::File::create(path)?;
    let mut central_dir = Vec::new();
    let mut offset = 0u32;

    for &(name, data) in entries {
        let name_bytes = name.as_bytes();
        let crc = crc32_ieee(data);
        let size = data.len() as u32;

        // Local file header (30 bytes + name)
        file.write_all(&0x0403_4B50u32.to_le_bytes())?;
        file.write_all(&20u16.to_le_bytes())?; // version needed
        file.write_all(&0u16.to_le_bytes())?; // flags
        file.write_all(&0u16.to_le_bytes())?; // compression: 0 = STORED
        file.write_all(&0u16.to_le_bytes())?; // mod time
        file.write_all(&0u16.to_le_bytes())?; // mod date
        file.write_all(&crc.to_le_bytes())?;
        file.write_all(&size.to_le_bytes())?;
        file.write_all(&size.to_le_bytes())?;
        file.write_all(&(name_bytes.len() as u16).to_le_bytes())?;
        file.write_all(&0u16.to_le_bytes())?; // extra len
        file.write_all(name_bytes)?;
        file.write_all(data)?;

        // Central directory header (46 bytes + name)
        central_dir.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        central_dir.extend_from_slice(&20u16.to_le_bytes());
        central_dir.extend_from_slice(&20u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&crc.to_le_bytes());
        central_dir.extend_from_slice(&size.to_le_bytes());
        central_dir.extend_from_slice(&size.to_le_bytes());
        central_dir.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u32.to_le_bytes());
        central_dir.extend_from_slice(&offset.to_le_bytes());
        central_dir.extend_from_slice(name_bytes);

        offset = offset
            .saturating_add(30)
            .saturating_add(name_bytes.len() as u32)
            .saturating_add(size);
    }

    let cd_size = central_dir.len() as u32;
    let cd_offset = offset;
    file.write_all(&central_dir)?;

    // End of central directory (22 bytes)
    file.write_all(&0x0605_4B50u32.to_le_bytes())?;
    file.write_all(&0u16.to_le_bytes())?;
    file.write_all(&0u16.to_le_bytes())?;
    file.write_all(&(entries.len() as u16).to_le_bytes())?;
    file.write_all(&(entries.len() as u16).to_le_bytes())?;
    file.write_all(&cd_size.to_le_bytes())?;
    file.write_all(&cd_offset.to_le_bytes())?;
    file.write_all(&0u16.to_le_bytes())?;
    file.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_redaction_strips_all_secret_patterns() {
        let raw = "GET https://cdn.example.com/file.bin?X-Amz-Signature=deadbeef12345 \
                   Authorization: Bearer super_secret_jwt \
                   Cookie: session=xyz987 \
                   ghp_1234567890abcdef \
                   hf_abcdef123456 \
                   --rpc-secret=mysecret";
        let redacted = redact_secrets(raw);
        assert!(
            !redacted.contains("deadbeef12345"),
            "Signed URL leaked: {}",
            redacted
        );
        assert!(
            !redacted.contains("super_secret_jwt"),
            "Bearer leaked: {}",
            redacted
        );
        assert!(
            !redacted.contains("session=xyz987"),
            "Cookie leaked: {}",
            redacted
        );
        assert!(
            !redacted.contains("1234567890abcdef"),
            "GitHub token leaked: {}",
            redacted
        );
        assert!(
            !redacted.contains("abcdef123456"),
            "HF token leaked: {}",
            redacted
        );
        assert!(
            !redacted.contains("mysecret"),
            "RPC secret leaked: {}",
            redacted
        );
        assert!(redacted.contains("[REDACTED]"));
        assert!(redacted.contains("[REDACTED_QUERY]"));
    }

    #[test]
    fn test_export_diagnostic_bundle_redacts_secrets_in_zip() {
        let tmp = TempDir::new().unwrap();
        let zip_path = tmp.path().join("diag.zip");
        let input = DiagnosticBundleInput {
            app_version: "0.1.4".into(),
            engine_version: "0.1.4".into(),
            os_info: std::env::consts::OS.into(),
            telemetry_history: vec![AdaptiveTelemetry::default()],
            probe_summary: serde_json::json!({
                "url": "https://s3.example.com/a.bin?X-Amz-Signature=leak_me_not"
            }),
            settings_summary: serde_json::json!({
                "hf_token": "hf_secret_token_999",
                "gh_token": "ghp_secret_token_888"
            }),
            extra_logs: vec!["Authorization: Bearer secret_bearer_777".into()],
        };
        export_diagnostic_bundle(&zip_path, &input).unwrap();
        let raw_zip = std::fs::read(&zip_path).unwrap();
        // ZIP magic PK\x03\x04
        assert_eq!(&raw_zip[0..4], b"PK\x03\x04");
        let zip_text = String::from_utf8_lossy(&raw_zip);
        assert!(!zip_text.contains("leak_me_not"));
        assert!(!zip_text.contains("hf_secret_token_999"));
        assert!(!zip_text.contains("ghp_secret_token_888"));
        assert!(!zip_text.contains("secret_bearer_777"));
    }

    #[test]
    fn test_redaction_handles_url_order_userinfo_and_ftp_sftp() {
        let raw = "first=https://secret.example.com/a?sig=first_sig \
                   second=http://user:hunter2@plain.example.com/b?tok=second_sig \
                   third=ftp://alice:ftppass@ftp.example.com/c?k=ftp_sig \
                   fourth=sftp://bob:sftppass@sftp.example.com/d";
        let redacted = redact_secrets(raw);
        for leak in [
            "first_sig",
            "hunter2",
            "second_sig",
            "ftppass",
            "ftp_sig",
            "sftppass",
        ] {
            assert!(!redacted.contains(leak), "leaked '{leak}' in: {redacted}");
        }
        assert!(redacted.contains("https://secret.example.com/a?[REDACTED_QUERY]"));
        assert!(redacted.contains("http://[REDACTED]@plain.example.com/b?[REDACTED_QUERY]"));
        assert!(redacted.contains("ftp://[REDACTED]@ftp.example.com/c?[REDACTED_QUERY]"));
        assert!(redacted.contains("sftp://[REDACTED]@sftp.example.com/d"));
    }

    #[test]
    fn test_redaction_case_insensitive_headers_and_user_paths() {
        let raw = "BEARER top_secret_b\n\
                   PROXY-AUTHORIZATION: Basic dXNlcjpwYXNz\n\
                   X-API-KEY: api_secret_123\n\
                   X-Auth-Token: auth_secret_456\n\
                   x-edm-token: edm_tok_789\n\
                   path=C:\\Users\\Alice\\Downloads\\file.zip\n\
                   json=\"C:\\\\Users\\\\Bob\\\\doc.pdf\"\n\
                   nix=/home/charlie/a.bin";
        let redacted = redact_secrets(raw);
        for leak in [
            "top_secret_b",
            "dXNlcjpwYXNz",
            "api_secret_123",
            "auth_secret_456",
            "edm_tok_789",
            "Alice",
            "Bob",
            "charlie",
        ] {
            assert!(!redacted.contains(leak), "leaked '{leak}' in: {redacted}");
        }
        assert!(redacted.contains("\\Users\\[USER]\\Downloads\\file.zip"));
        assert!(redacted.contains("\\\\Users\\\\[USER]\\\\doc.pdf"));
        assert!(redacted.contains("/home/[USER]/a.bin"));
    }
}
