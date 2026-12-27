//! Phase 4: Headless Engine Daemon API
//! Binds strictly to 127.0.0.1, requires per-launch Bearer token authentication,
//! rejects cross-origin requests, and supports client reattach across UI restarts.

use edm_store::Store;
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use uuid::Uuid;

pub const DAEMON_API_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub api_version: u32,
    pub pid: u32,
    pub active_downloads: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonRequest {
    pub method: String,
    #[serde(default)]
    pub params: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonResponse {
    pub ok: bool,
    pub result: Option<serde_json::Value>,
    pub error: Option<String>,
}

pub struct HeadlessDaemon {
    pub addr: SocketAddr,
    pub auth_token: String,
    shutdown_tx: Option<tokio::sync::oneshot::Sender<()>>,
}

impl HeadlessDaemon {
    pub async fn start(store: Store) -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| format!("Failed to bind daemon on 127.0.0.1: {}", e))?;
        let addr = listener
            .local_addr()
            .map_err(|e| format!("Failed to read daemon addr: {}", e))?;
        let auth_token = Uuid::new_v4().to_string();
        let token_arc = Arc::new(auth_token.clone());
        let store_arc = Arc::new(store);
        let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut shutdown_rx => break,
                    accept_res = listener.accept() => {
                        let Ok((stream, _peer)) = accept_res else { break; };
                        let tok = token_arc.clone();
                        let st = store_arc.clone();
                        tokio::spawn(async move {
                            let _ = handle_connection(stream, &tok, &st).await;
                        });
                    }
                }
            }
        });

        Ok(Self {
            addr,
            auth_token,
            shutdown_tx: Some(shutdown_tx),
        })
    }

    pub fn stop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
    }
}

impl Drop for HeadlessDaemon {
    fn drop(&mut self) {
        self.stop();
    }
}

fn is_allowed_origin(origin: &str) -> bool {
    let Ok(parsed) = url::Url::parse(origin.trim()) else {
        return false;
    };
    match (parsed.scheme(), parsed.host_str()) {
        ("http", Some("127.0.0.1")) | ("http", Some("localhost")) | ("http", Some("[::1]")) => {
            true
        }
        ("tauri", Some("localhost")) | ("https", Some("tauri.localhost")) => true,
        _ => false,
    }
}

fn ct_eq(a: &str, b: &str) -> bool {
    let (ab, bb) = (a.as_bytes(), b.as_bytes());
    let mut diff = ab.len() ^ bb.len();
    for (&x, &y) in ab.iter().zip(bb.iter()) {
        diff |= (x ^ y) as usize;
    }
    diff == 0
}

async fn handle_connection(
    mut stream: tokio::net::TcpStream,
    expected_token: &str,
    store: &Store,
) -> std::io::Result<()> {
    let (reader, mut writer) = stream.split();
    let mut buf_reader = BufReader::new(reader);

    let mut request_line = String::new();
    if buf_reader.read_line(&mut request_line).await? == 0 {
        return Ok(());
    }

    let mut content_length: usize = 0;
    let mut auth_header: Option<String> = None;
    let mut origin_header: Option<String> = None;

    loop {
        let mut line = String::new();
        let n = buf_reader.read_line(&mut line).await?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "content-length" {
                content_length = val.parse().unwrap_or(0).min(1024 * 1024);
            } else if key == "authorization" {
                auth_header = Some(val);
            } else if key == "origin" {
                origin_header = Some(val);
            }
        }
    }

    if let Some(ref origin) = origin_header {
        if !is_allowed_origin(origin) {
            return write_http_json(
                &mut writer,
                403,
                &DaemonResponse {
                    ok: false,
                    result: None,
                    error: Some("Cross-origin request rejected".into()),
                },
            )
            .await;
        }
    }

    let expected_bearer = format!("Bearer {}", expected_token);
    if !auth_header
        .as_deref()
        .is_some_and(|got| ct_eq(got, &expected_bearer))
    {
        return write_http_json(
            &mut writer,
            401,
            &DaemonResponse {
                ok: false,
                result: None,
                error: Some("Unauthorized: missing or invalid Bearer token".into()),
            },
        )
        .await;
    }

    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        use tokio::io::AsyncReadExt;
        buf_reader.read_exact(&mut body).await?;
    }

    let req: DaemonRequest = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(e) => {
            return write_http_json(
                &mut writer,
                400,
                &DaemonResponse {
                    ok: false,
                    result: None,
                    error: Some(format!("Invalid JSON request: {}", e)),
                },
            )
            .await;
        }
    };

    let resp = dispatch_request(&req, store);
    write_http_json(&mut writer, 200, &resp).await
}

fn dispatch_request(req: &DaemonRequest, store: &Store) -> DaemonResponse {
    match req.method.as_str() {
        "status" | "reattach" => {
            let downloads = store.list_all_downloads().unwrap_or_default();
            let active = downloads
                .iter()
                .filter(|d| d.state == edm_ipc::DownloadState::Downloading)
                .count();
            DaemonResponse {
                ok: true,
                result: Some(serde_json::json!(DaemonStatus {
                    api_version: DAEMON_API_VERSION,
                    pid: std::process::id(),
                    active_downloads: active,
                })),
                error: None,
            }
        }
        "list_downloads" => {
            let downloads = store.list_all_downloads().unwrap_or_default();
            DaemonResponse {
                ok: true,
                result: Some(serde_json::to_value(downloads).unwrap_or(serde_json::Value::Null)),
                error: None,
            }
        }
        other => DaemonResponse {
            ok: false,
            result: None,
            error: Some(format!("Unknown daemon method '{}'", other)),
        },
    }
}

async fn write_http_json<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    status_code: u16,
    payload: &DaemonResponse,
) -> std::io::Result<()> {
    let body = serde_json::to_string(payload).unwrap_or_else(|_| "{}".into());
    let status_text = match status_code {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        _ => "Error",
    };
    let resp = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        status_code,
        status_text,
        body.len(),
        body
    );
    writer.write_all(resp.as_bytes()).await?;
    writer.flush().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[tokio::test]
    async fn test_daemon_auth_cross_origin_and_reattach() {
        let tmp = TempDir::new().unwrap();
        let store = Store::open(&tmp.path().join("daemon.sqlite")).unwrap();
        let mut daemon = HeadlessDaemon::start(store).await.unwrap();
        let url = format!("http://{}", daemon.addr);
        let client = reqwest::Client::new();

        // 1. Unauthenticated rejected (401)
        let unauth = client
            .post(&url)
            .body(r#"{"method":"status"}"#)
            .send()
            .await
            .unwrap();
        assert_eq!(unauth.status().as_u16(), 401);

        // 2. Cross-origin rejected (403)
        let cross = client
            .post(&url)
            .header("Origin", "https://evil.example")
            .header("Authorization", format!("Bearer {}", daemon.auth_token))
            .body(r#"{"method":"status"}"#)
            .send()
            .await
            .unwrap();
        assert_eq!(cross.status().as_u16(), 403);

        // 3. Authenticated reattach succeeds (200)
        let ok = client
            .post(&url)
            .header("Authorization", format!("Bearer {}", daemon.auth_token))
            .body(r#"{"method":"reattach"}"#)
            .send()
            .await
            .unwrap();
        assert_eq!(ok.status().as_u16(), 200);
        let body: DaemonResponse = serde_json::from_str(&ok.text().await.unwrap()).unwrap();
        assert!(body.ok);
        assert_eq!(body.result.unwrap()["api_version"], DAEMON_API_VERSION);

        daemon.stop();
    }
}
