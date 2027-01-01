use super::manager::{is_valid_loopback_host, WsManager};
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tracing::warn;

pub async fn handle_http_token_request(
    mut stream: TcpStream,
    peer_addr: SocketAddr,
    manager: Arc<WsManager>,
) {
    let mut buf = [0u8; 2048];
    let n = match tokio::time::timeout(std::time::Duration::from_secs(5), stream.read(&mut buf))
        .await
    {
        Ok(Ok(read_bytes)) if read_bytes > 0 => read_bytes,
        _ => return,
    };
    let request_str = String::from_utf8_lossy(&buf[..n]);

    let mut origin: Option<String> = None;
    let mut host: Option<String> = None;
    for line in request_str.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("origin:") {
            origin = Some(line[7..].trim().trim_end_matches('/').to_string());
        } else if lower.starts_with("host:") {
            host = Some(line[5..].trim().to_string());
        }
    }

    // Guard 1: DNS rebinding defense on Host header
    let port = stream.local_addr().map(|a| a.port()).unwrap_or(14370);
    if !is_valid_loopback_host(host.as_deref(), port) {
        warn!(
            "Invalid Host header on /token from {}: {:?}",
            peer_addr, host
        );
        let resp = "HTTP/1.1 403 Forbidden\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nInvalid Host Header";
        let _ = stream.write_all(resp.as_bytes()).await;
        return;
    }

    // Handle Firefox XPI direct install endpoint
    if request_str.starts_with("GET /firefox.xpi") {
        let mut sec_fetch_site: Option<String> = None;
        for line in request_str.lines() {
            if line.to_ascii_lowercase().starts_with("sec-fetch-site:") {
                sec_fetch_site = Some(line[15..].trim().to_ascii_lowercase());
            }
        }
        let origin_allowed = match origin.as_deref() {
            Some(o) => {
                let trimmed = o.trim().trim_end_matches('/');
                let is_chrome = trimmed
                    .strip_prefix("chrome-extension://")
                    .map(|rest| {
                        let ext_id = rest.split('/').next().unwrap_or(rest);
                        edm_ipc::extensions::CHROMIUM_ALLOWED_IDS.contains(&ext_id)
                    })
                    .unwrap_or(false);
                let is_tauri = trimmed == "tauri://localhost"
                    || trimmed == "http://tauri.localhost"
                    || trimmed == "https://tauri.localhost";
                is_chrome || is_tauri
            }
            None => sec_fetch_site.as_deref() != Some("cross-site"),
        };
        if !origin_allowed {
            warn!(
                "Forbidden origin '{:?}' (sec-fetch-site={:?}) on GET /firefox.xpi from {}",
                origin, sec_fetch_site, peer_addr
            );
            let resp = "HTTP/1.1 403 Forbidden\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nForbidden Origin";
            let _ = stream.write_all(resp.as_bytes()).await;
            return;
        }
        let xpi_candidates = [
            #[cfg(debug_assertions)]
            std::path::PathBuf::from("extension/dist/edm-firefox.xpi"),
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("resources").join("firefox.xpi")))
                .unwrap_or_default(),
        ];
        for candidate in &xpi_candidates {
            if candidate.exists() {
                if let Ok(bytes) = tokio::fs::read(candidate).await {
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/x-xpinstall\r\nContent-Disposition: attachment; filename=\"edm-firefox.xpi\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        bytes.len()
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                    let _ = stream.write_all(&bytes).await;
                    return;
                }
            }
        }
        let redirect_url =
            "https://github.com/bytebldr/evo-download-manager/releases/latest/download/edm-firefox.xpi";
        let resp = format!(
            "HTTP/1.1 302 Found\r\nLocation: {}\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nRedirecting to Firefox XPI",
            redirect_url
        );
        let _ = stream.write_all(resp.as_bytes()).await;
        return;
    }

    // Guard 2: Strict Origin & Extension Identity Requirement
    // Only allowlisted Chromium extensions may fetch /token over HTTP.
    // Firefox retrieves tokens exclusively over Native Messaging (edm-nmh.exe) because
    // moz-extension:// UUID origins and X-EDM-Extension-Id headers are self-declared.
    let is_forbidden = if let Some(ref o) = origin {
        let trimmed = o.trim().trim_end_matches('/');
        if let Some(rest) = trimmed.strip_prefix("chrome-extension://") {
            let ext_id = rest.split('/').next().unwrap_or(rest);
            !edm_ipc::extensions::CHROMIUM_ALLOWED_IDS.contains(&ext_id)
        } else {
            true
        }
    } else {
        true
    };

    let ac_origin = if let Some(ref o) = origin {
        if !is_forbidden {
            o.as_str()
        } else {
            "null"
        }
    } else {
        ""
    };

    if request_str.starts_with("OPTIONS") {
        let allow_preflight_origin = origin.as_deref().and_then(|o| {
            let trimmed = o.trim().trim_end_matches('/');
            if let Some(rest) = trimmed.strip_prefix("chrome-extension://") {
                let ext_id = rest.split('/').next().unwrap_or(rest);
                if edm_ipc::extensions::CHROMIUM_ALLOWED_IDS.contains(&ext_id) {
                    Some(o)
                } else {
                    None
                }
            } else {
                None
            }
        });
        if allow_preflight_origin.is_none() {
            warn!(
                "Forbidden origin '{:?}' on HTTP OPTIONS /token preflight from {}",
                origin, peer_addr
            );
        }
        let resp = format!(
            "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: {}\r\nAccess-Control-Allow-Methods: GET, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type, Authorization, X-EDM-Token, X-EDM-Extension-Id\r\nAccess-Control-Max-Age: 86400\r\nConnection: close\r\n\r\n",
            allow_preflight_origin.unwrap_or("null")
        );
        let _ = stream.write_all(resp.as_bytes()).await;
        return;
    }

    if is_forbidden {
        warn!(
            "Forbidden origin '{:?}' on HTTP /token request from {}",
            origin, peer_addr
        );
        let resp = "HTTP/1.1 403 Forbidden\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nForbidden Origin";
        let _ = stream.write_all(resp.as_bytes()).await;
        return;
    }

    let body = serde_json::json!({
        "token": manager.get_token(),
        "extension_id": manager.allowed_extension_id
    })
    .to_string();

    let mut resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
        body.len()
    );
    if !ac_origin.is_empty() {
        resp.push_str(&format!("Access-Control-Allow-Origin: {}\r\n", ac_origin));
    }
    resp.push_str("Connection: close\r\n\r\n");
    resp.push_str(&body);
    let _ = stream.write_all(resp.as_bytes()).await;
}
