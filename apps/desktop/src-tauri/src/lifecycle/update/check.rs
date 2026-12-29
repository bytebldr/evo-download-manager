use super::super::types::UpdateCheckResult;
use super::{append_update_log, build_update_client, is_newer_version};

#[derive(serde::Deserialize, Debug)]
struct GhAsset {
    name: String,
    size: u64,
    browser_download_url: String,
}

#[derive(serde::Deserialize, Debug)]
struct GhRelease {
    tag_name: String,
    name: Option<String>,
    body: Option<String>,
    published_at: Option<String>,
    html_url: String,
    assets: Vec<GhAsset>,
}

pub async fn check_for_updates() -> Result<UpdateCheckResult, String> {
    let current_version = env!("CARGO_PKG_VERSION");
    let api_url = "https://api.github.com/repos/bytebldr/evo-download-manager/releases/latest";

    let ua = format!("EDM/{} (Windows; x86_64)", current_version);
    let client = build_update_client(&ua, std::time::Duration::from_secs(12))?;

    // Attempt 1: Official GitHub Releases API
    let api_failure: String = match client
        .get(api_url)
        .header("Accept", "application/vnd.github.v3+json")
        .send()
        .await
    {
        Ok(res) if res.status().is_success() => match res.text().await {
            Ok(body) => match serde_json::from_str::<GhRelease>(&body) {
                Ok(release) => {
                    let raw_tag = release.tag_name.trim();
                    let latest_version = raw_tag.trim_start_matches('v').trim_start_matches('V');
                    let update_available = is_newer_version(latest_version, current_version);

                    let setup_asset = release
                        .assets
                        .iter()
                        .find(|a| {
                            a.name.ends_with(".exe") && a.name.to_lowercase().contains("setup")
                        })
                        .or_else(|| release.assets.iter().find(|a| a.name.ends_with(".exe")));

                    let download_url = setup_asset.map(|a| a.browser_download_url.clone());
                    let asset_name = setup_asset.map(|a| a.name.clone());
                    let asset_size = setup_asset.map(|a| a.size).unwrap_or(0);

                    return Ok(UpdateCheckResult {
                        current_version: current_version.to_string(),
                        latest_version: latest_version.to_string(),
                        update_available,
                        release_name: release.name.unwrap_or_else(|| release.tag_name.clone()),
                        release_notes: release.body.unwrap_or_default(),
                        published_at: release.published_at.unwrap_or_default(),
                        download_url,
                        asset_name,
                        asset_size,
                        html_url: release.html_url,
                    });
                }
                Err(e) => format!("invalid release JSON: {}", e),
            },
            Err(e) => format!("failed reading release response: {}", e),
        },
        Ok(res) => format!("GitHub API returned HTTP {}", res.status()),
        Err(e) => format!("GitHub API request failed: {}", e),
    };

    // Attempt 2: Resilient zero-rate-limit redirect fallback
    let redirect_res = client
        .get("https://github.com/bytebldr/evo-download-manager/releases/latest")
        .send()
        .await
        .map_err(|e| format!("Failed to reach update server ({}): {}", api_failure, e))?;

    let final_url = redirect_res.url().to_string();
    if let Some(pos) = final_url.rfind("/tag/") {
        let raw_tag = final_url[pos + 5..].trim().trim_end_matches('/');
        let latest_version = raw_tag.trim_start_matches('v').trim_start_matches('V');
        let update_available = is_newer_version(latest_version, current_version);
        let exe_name = format!("EDM_{}_x64-setup.exe", latest_version);
        let download_url = format!(
            "https://github.com/bytebldr/evo-download-manager/releases/download/{}/{}",
            raw_tag, exe_name
        );

        return Ok(UpdateCheckResult {
            current_version: current_version.to_string(),
            latest_version: latest_version.to_string(),
            update_available,
            release_name: format!("EDM v{}", latest_version),
            release_notes: format!("Stable release v{} available on GitHub.", latest_version),
            published_at: String::new(),
            download_url: Some(download_url),
            asset_name: Some(exe_name),
            asset_size: 0,
            html_url: final_url,
        });
    }

    Err(format!(
        "Unable to determine latest release ({}; fallback landed on {})",
        api_failure, final_url
    ))
}

pub(super) async fn verify_release_sha256(
    client: &reqwest::Client,
    download_url: &str,
    actual_sha256: &str,
) -> Result<(), String> {
    let (base_url, asset_name) = match download_url.rsplit_once('/') {
        Some((b, a)) if !a.is_empty() => (b, a),
        _ => return Err("Invalid update download URL: missing asset filename".into()),
    };

    let candidate_urls = [
        format!("{}.sha256", download_url),
        format!("{}/SHA256SUMS", base_url),
        format!("{}/SHA256SUMS.txt", base_url),
    ];

    for checksum_url in &candidate_urls {
        let Ok(resp) = client.get(checksum_url).send().await else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        use futures_util::StreamExt;
        const MAX_CHECKSUM_BYTES: usize = 1024 * 1024;
        let mut buf = Vec::new();
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| {
                format!(
                    "Failed to read release checksums from {}: {}",
                    checksum_url, e
                )
            })?;
            if buf.len().saturating_add(chunk.len()) > MAX_CHECKSUM_BYTES {
                return Err(format!(
                    "Release checksum file {} exceeded {} byte limit",
                    checksum_url, MAX_CHECKSUM_BYTES
                ));
            }
            buf.extend_from_slice(&chunk);
        }
        let body = String::from_utf8_lossy(&buf).into_owned();

        let allow_bare = checksum_url.ends_with(".sha256");
        let Some(expected) = parse_sha256_for_asset(&body, asset_name, allow_bare) else {
            append_update_log(&format!(
                "Checksum file {} did not contain an entry for {}; checking next candidate",
                checksum_url, asset_name
            ));
            continue;
        };

        if !expected.eq_ignore_ascii_case(actual_sha256) {
            return Err(format!(
                "Security violation: SHA-256 mismatch for {} (expected {}, got {})",
                asset_name, expected, actual_sha256
            ));
        }

        append_update_log(&format!(
            "SHA-256 verified against {} ({})",
            checksum_url, actual_sha256
        ));
        return Ok(());
    }

    Err(format!(
        "Security violation: no SHA256SUMS asset published for {} (computed SHA-256: {}); refusing unverified update",
        asset_name, actual_sha256
    ))
}

fn parse_sha256_for_asset(content: &str, asset_name: &str, allow_bare_hash: bool) -> Option<String> {
    let is_hex64 = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let first = parts.next()?;
        if !is_hex64(first) {
            continue;
        }
        match parts.next() {
            None if allow_bare_hash => return Some(first.to_ascii_lowercase()),
            None => continue,
            Some(file_part) => {
                let clean_name = file_part.trim_start_matches('*');
                if clean_name == asset_name || clean_name.rsplit('/').next() == Some(asset_name) {
                    return Some(first.to_ascii_lowercase());
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::parse_sha256_for_asset;

    #[test]
    fn parse_sha256_requires_filename_in_multi_asset_manifest() {
        let hash = "a".repeat(64);
        let bare = format!("{}\n", hash);
        assert_eq!(
            parse_sha256_for_asset(&bare, "EDM_0.2.6_x64-setup.exe", true),
            Some(hash.clone())
        );
        assert_eq!(
            parse_sha256_for_asset(&bare, "EDM_0.2.6_x64-setup.exe", false),
            None
        );
        let manifest = format!("{} *dist/EDM_0.2.6_x64-setup.exe\n", hash);
        assert_eq!(
            parse_sha256_for_asset(&manifest, "EDM_0.2.6_x64-setup.exe", false),
            Some(hash)
        );
        assert_eq!(
            parse_sha256_for_asset(&manifest, "other.exe", false),
            None
        );
    }
}
