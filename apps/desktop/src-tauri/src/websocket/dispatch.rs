use super::manager::{is_valid_loopback_host, WsManager};
use super::types::*;
use futures_util::{SinkExt, StreamExt};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::sync::broadcast;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;
use tracing::{debug, warn};
use uuid::Uuid;

fn build_forbidden_response(msg: &str) -> ErrorResponse {
    tokio_tungstenite::tungstenite::http::Response::builder()
        .status(StatusCode::FORBIDDEN)
        .body(Some(msg.to_string()))
        .unwrap_or_else(|_| {
            tokio_tungstenite::tungstenite::http::Response::new(Some(msg.to_string()))
        })
}

pub async fn handle_ws_connection(
    stream: TcpStream,
    peer_addr: SocketAddr,
    manager: Arc<WsManager>,
) {
    debug!("Incoming WebSocket connection from {}", peer_addr);

    let mut origin_valid = false;
    let port = stream.local_addr().map(|a| a.port()).unwrap_or(14370);

    #[allow(clippy::result_large_err)]
    let callback = |req: &Request, resp: Response| -> Result<Response, ErrorResponse> {
        // Guard 1: Host header validation
        let host_val = req.headers().get("Host").and_then(|h| h.to_str().ok());
        if !is_valid_loopback_host(host_val, port) {
            return Err(build_forbidden_response("Invalid Host Header"));
        }

        // Guard 2: Origin header validation
        if let Some(origin) = req.headers().get("Origin") {
            if let Ok(origin_str) = origin.to_str() {
                if edm_ipc::extensions::is_allowed_origin(origin_str) {
                    origin_valid = true;
                    return Ok(resp);
                }
            }
        }
        Err(build_forbidden_response("Forbidden Origin"))
    };

    let ws_config = WebSocketConfig::default()
        .max_message_size(Some(MAX_WS_MESSAGE_SIZE))
        .max_frame_size(Some(MAX_WS_MESSAGE_SIZE));

    let ws_stream = match tokio::time::timeout(
        Duration::from_secs(5),
        tokio_tungstenite::accept_hdr_async_with_config(stream, callback, Some(ws_config)),
    )
    .await
    {
        Ok(Ok(ws)) => ws,
        Ok(Err(e)) => {
            warn!("Rejected WebSocket handshake from {}: {}", peer_addr, e);
            return;
        }
        Err(_) => {
            warn!("WebSocket handshake from {} timed out after 5s", peer_addr);
            return;
        }
    };

    if !origin_valid {
        warn!("Forbidden origin on WebSocket from {}", peer_addr);
        return;
    }

    let (mut ws_tx, mut ws_rx) = ws_stream.split();

    // Enforce first message MUST be: hello {token} within 5 seconds
    let hello_result = tokio::time::timeout(Duration::from_secs(5), ws_rx.next()).await;
    let (authenticated, auth_err, client_browser, client_version, client_ext_id) =
        match hello_result {
            Ok(Some(Ok(Message::Text(text)))) => {
                if text.len() > MAX_WS_MESSAGE_SIZE {
                    (false, "oversized_hello", None, None, None)
                } else if let Ok(InboundWsMessage::Hello {
                    token,
                    browser,
                    version,
                    extension_id,
                }) = serde_json::from_str::<InboundWsMessage>(&text)
                {
                    let token_ok = manager.verify_token_constant_time(&token);
                    let ext_ok = matches!(
                        extension_id.as_deref(),
                        Some(id) if edm_ipc::extensions::is_allowed_extension_id(id)
                    );
                    let reason = if !token_ok && !ext_ok {
                        "token_and_extension_id_mismatch"
                    } else if !token_ok {
                        "token_mismatch"
                    } else if !ext_ok {
                        "extension_id_mismatch"
                    } else {
                        ""
                    };
                    (token_ok && ext_ok, reason, browser, version, extension_id)
                } else {
                    (false, "invalid_hello_json", None, None, None)
                }
            }
            Ok(Some(Ok(_))) => (false, "non_text_frame", None, None, None),
            Ok(Some(Err(_))) => (false, "ws_read_error", None, None, None),
            Ok(None) => (false, "closed_before_hello", None, None, None),
            Err(_) => (false, "hello_timeout_5s", None, None, None),
        };

    if !authenticated {
        warn!(
            "WebSocket authentication failed from {} (reason: {}). Closing socket immediately.",
            peer_addr, auth_err
        );
        let _ = ws_tx.close().await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        return;
    }

    debug!("WebSocket authenticated successfully from {}", peer_addr);

    let client_id = Uuid::new_v4().to_string();
    let norm_browser = match client_browser.as_deref() {
        Some(b) if b.to_lowercase().contains("edge") || b.to_lowercase().contains("edg") => "edge",
        Some(b) if b.to_lowercase().contains("brave") => "brave",
        Some(b) if b.to_lowercase().contains("firefox") => "firefox",
        Some(b) if b.to_lowercase().contains("chrome") => "chrome",
        Some(b) => b,
        None => "chrome",
    }
    .to_string();

    let client_info = ConnectedClientInfo {
        client_id: client_id.clone(),
        browser: norm_browser,
        version: client_version.unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string()),
        extension_id: client_ext_id,
        connected_at_secs: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    };
    manager
        .connected_clients
        .write()
        .await
        .insert(client_id.clone(), client_info);

    // Reply with ready containing current app/extension version
    let Ok(ready_json) = serde_json::to_string(&OutboundWsMessage::Ready {
        extension_version: None,
    }) else {
        manager.connected_clients.write().await.remove(&client_id);
        return;
    };
    if ws_tx.send(Message::Text(ready_json.into())).await.is_err() {
        manager.connected_clients.write().await.remove(&client_id);
        return;
    }

    let mut rx_broadcast = manager.tx_broadcast.subscribe();
    let (tx_reply, mut rx_reply) = tokio::sync::mpsc::channel::<String>(16);
    let mut is_subscribed = false;

    loop {
        tokio::select! {
            // Asynchronous task replies (e.g., concurrent BatchAdd acks)
            Some(reply_json) = rx_reply.recv() => {
                if ws_tx.send(Message::Text(reply_json.into())).await.is_err() {
                    break;
                }
            }

            // Outbound broadcast
            msg_res = rx_broadcast.recv(), if is_subscribed => {
                match msg_res {
                    Ok(json) => {
                        if ws_tx.send(Message::Text(json.into())).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        debug!("WebSocket client lagged by {} messages; sending recovery snapshot", n);
                        let snapshot = manager.build_snapshot().await;
                        if let Ok(json) = serde_json::to_string(&snapshot) {
                            if ws_tx.send(Message::Text(json.into())).await.is_err() {
                                break;
                            }
                        }
                    }
                    Err(broadcast::error::RecvError::Closed) => {
                        break;
                    }
                }
            }

            // Inbound messages from extension
            ws_msg = ws_rx.next() => {
                match ws_msg {
                    Some(Ok(Message::Text(text))) => {
                        if text.len() > MAX_WS_MESSAGE_SIZE {
                            warn!("Oversized WebSocket message received ({} bytes) from {}", text.len(), peer_addr);
                            break;
                        }
                        match serde_json::from_str::<InboundWsMessage>(&text) {
                            Ok(InboundWsMessage::Ping) => {
                                if let Ok(pong) = serde_json::to_string(&OutboundWsMessage::Pong) {
                                    if ws_tx.send(Message::Text(pong.into())).await.is_err() {
                                        break;
                                    }
                                }
                            }
                            Ok(InboundWsMessage::Subscribe) => {
                                is_subscribed = true;
                                let snapshot = manager.build_snapshot().await;
                                if let Ok(json) = serde_json::to_string(&snapshot) {
                                    if ws_tx.send(Message::Text(json.into())).await.is_err() {
                                        break;
                                    }
                                }
                            }
                            Ok(InboundWsMessage::CreateTask { req_id, url, cookies, referrer, user_agent, filename }) => {
                                let (resp_tx, resp_rx) = tokio::sync::oneshot::channel();
                                let cmd = CreateTaskCommand {
                                    req_id: req_id.clone(),
                                    url,
                                    cookies,
                                    referrer,
                                    user_agent,
                                    filename,
                                    resp_tx,
                                };

                                let ack = if manager.tx_create_task.send(cmd).await.is_ok() {
                                    match tokio::time::timeout(Duration::from_secs(4), resp_rx).await {
                                        Ok(Ok(Ok(Some(task_id)))) => OutboundWsMessage::Ack {
                                            req_id,
                                            ok: true,
                                            id: Some(task_id),
                                            error: None,
                                        },
                                        Ok(Ok(Ok(None))) => OutboundWsMessage::Ack {
                                            req_id,
                                            ok: true,
                                            id: None,
                                            error: Some("pending_confirmation".into()),
                                        },
                                        Ok(Ok(Err(err))) => OutboundWsMessage::Ack {
                                            req_id,
                                            ok: false,
                                            id: None,
                                            error: Some(err),
                                        },
                                        _ => OutboundWsMessage::Ack {
                                            req_id,
                                            ok: false,
                                            id: None,
                                            error: Some("Timeout creating download task".into()),
                                        },
                                    }
                                } else {
                                    OutboundWsMessage::Ack {
                                        req_id,
                                        ok: false,
                                        id: None,
                                        error: Some("Internal task dispatcher unavailable".into()),
                                    }
                                };

                                if let Ok(json) = serde_json::to_string(&ack) {
                                    if ws_tx.send(Message::Text(json.into())).await.is_err() {
                                        break;
                                    }
                                }
                            }
                            Ok(InboundWsMessage::TaskAction { req_id, id, action, delete_file }) => {
                                let (resp_tx, resp_rx) = tokio::sync::oneshot::channel();
                                let cmd = ActionCommand {
                                    req_id: req_id.clone(),
                                    id,
                                    action,
                                    delete_file: delete_file.unwrap_or(false),
                                    resp_tx,
                                };
                                let ack = if manager.tx_action.send(cmd).await.is_ok() {
                                    match tokio::time::timeout(Duration::from_secs(3), resp_rx).await {
                                        Ok(Ok(Ok(()))) => {
                                            req_id.map(|rid| OutboundWsMessage::Ack {
                                                req_id: rid,
                                                ok: true,
                                                id: None,
                                                error: None,
                                            })
                                        }
                                        Ok(Ok(Err(err))) => {
                                            req_id.map(|rid| OutboundWsMessage::Ack {
                                                req_id: rid,
                                                ok: false,
                                                id: None,
                                                error: Some(err),
                                            })
                                        }
                                        _ => {
                                            req_id.map(|rid| OutboundWsMessage::Ack {
                                                req_id: rid,
                                                ok: false,
                                                id: None,
                                                error: Some("Timeout executing task action".into()),
                                            })
                                        }
                                    }
                                } else {
                                    req_id.map(|rid| OutboundWsMessage::Ack {
                                        req_id: rid,
                                        ok: false,
                                        id: None,
                                        error: Some("Internal task dispatcher unavailable".into()),
                                    })
                                };

                                if let Some(ack_msg) = ack {
                                    if let Ok(json) = serde_json::to_string(&ack_msg) {
                                        let _ = ws_tx.send(Message::Text(json.into())).await;
                                    }
                                }
                            }
                            Ok(InboundWsMessage::RefreshTask { req_id, task_id, new_url, headers }) => {
                                let (resp_tx, resp_rx) = tokio::sync::oneshot::channel();
                                let cmd = RefreshTaskCommand {
                                    req_id: req_id.clone(),
                                    task_id,
                                    new_url,
                                    headers,
                                    resp_tx,
                                };
                                let ack = if manager.tx_refresh_task.send(cmd).await.is_ok() {
                                    match tokio::time::timeout(Duration::from_secs(15), resp_rx).await {
                                        Ok(Ok(Ok(()))) => req_id
                                            .filter(|r| !r.is_empty())
                                            .map(|rid| OutboundWsMessage::Ack {
                                                req_id: rid,
                                                ok: true,
                                                id: None,
                                                error: None,
                                            }),
                                        Ok(Ok(Err(err))) => req_id
                                            .filter(|r| !r.is_empty())
                                            .map(|rid| OutboundWsMessage::Ack {
                                                req_id: rid,
                                                ok: false,
                                                id: None,
                                                error: Some(err),
                                            }),
                                        _ => req_id
                                            .filter(|r| !r.is_empty())
                                            .map(|rid| OutboundWsMessage::Ack {
                                                req_id: rid,
                                                ok: false,
                                                id: None,
                                                error: Some("Timeout verifying and refreshing link".into()),
                                            }),
                                    }
                                } else {
                                    req_id
                                        .filter(|r| !r.is_empty())
                                        .map(|rid| OutboundWsMessage::Ack {
                                            req_id: rid,
                                            ok: false,
                                            id: None,
                                            error: Some("Task refresh service unavailable".into()),
                                        })
                                };
                                if let Some(ack_msg) = ack {
                                    if let Ok(json) = serde_json::to_string(&ack_msg) {
                                        let _ = ws_tx.send(Message::Text(json.into())).await;
                                    }
                                }
                            }
                            Ok(InboundWsMessage::ProbeMedia { req_id, media_url }) => {
                                let (resp_tx, resp_rx) = tokio::sync::oneshot::channel();
                                let cmd = ProbeMediaCommand {
                                    req_id: req_id.clone(),
                                    media_url,
                                    resp_tx,
                                };
                                let reply = if manager.tx_probe_media.send(cmd).await.is_ok() {
                                    match tokio::time::timeout(Duration::from_secs(10), resp_rx).await {
                                        Ok(Ok(Ok((variants, is_drm)))) => OutboundWsMessage::MediaVariants {
                                            req_id,
                                            variants,
                                            is_drm,
                                        },
                                        Ok(Ok(Err(e))) => OutboundWsMessage::Ack {
                                            req_id,
                                            ok: false,
                                            id: None,
                                            error: Some(e),
                                        },
                                        _ => OutboundWsMessage::Ack {
                                            req_id,
                                            ok: false,
                                            id: None,
                                            error: Some("Media probe timed out".into()),
                                        },
                                    }
                                } else {
                                    OutboundWsMessage::Ack {
                                        req_id,
                                        ok: false,
                                        id: None,
                                        error: Some("Media probe worker unavailable".into()),
                                    }
                                };
                                if let Ok(json) = serde_json::to_string(&reply) {
                                    let _ = ws_tx.send(Message::Text(json.into())).await;
                                }
                            }
                            Ok(InboundWsMessage::BatchAdd { req_id, items }) => {
                                let mut pending_rxs = Vec::with_capacity(items.len());
                                let mut enqueue_failed = 0usize;
                                for (idx, item) in items.into_iter().enumerate() {
                                    let (resp_tx, resp_rx) = tokio::sync::oneshot::channel();
                                    let cmd = CreateTaskCommand {
                                        req_id: format!("{}_{}", req_id, idx),
                                        url: item.url,
                                        cookies: item.cookies,
                                        referrer: item.referrer,
                                        user_agent: item.user_agent,
                                        filename: item.filename,
                                        resp_tx,
                                    };
                                    if manager.tx_create_task.send(cmd).await.is_ok() {
                                        pending_rxs.push(resp_rx);
                                    } else {
                                        enqueue_failed += 1;
                                    }
                                }
                                let reply_tx = tx_reply.clone();
                                tokio::spawn(async move {
                                    let outcomes = futures_util::future::join_all(
                                        pending_rxs.into_iter().map(|rx| {
                                            tokio::time::timeout(Duration::from_secs(4), rx)
                                        }),
                                    )
                                    .await;
                                    let mut added = 0usize;
                                    let mut failed = enqueue_failed;
                                    for outcome in outcomes {
                                        if matches!(outcome, Ok(Ok(Ok(_)))) {
                                            added += 1;
                                        } else {
                                            failed += 1;
                                        }
                                    }
                                    let ack = OutboundWsMessage::Ack {
                                        req_id,
                                        ok: failed == 0,
                                        id: Some(format!("Added {} task(s)", added)),
                                        error: (failed > 0)
                                            .then(|| format!("{} task(s) failed to create", failed)),
                                    };
                                    if let Ok(json) = serde_json::to_string(&ack) {
                                        let _ = reply_tx.send(json).await;
                                    }
                                });
                            }
                            Ok(InboundWsMessage::Hello { .. }) => {
                                // Redundant hello ignored
                            }
                            Err(e) => {
                                warn!("Malformed JSON from extension {}: {}", peer_addr, e);
                                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
                                    if let Some(req_id) = val
                                        .get("req_id")
                                        .and_then(|v| v.as_str())
                                        .filter(|s| !s.is_empty())
                                    {
                                        let ack = OutboundWsMessage::Ack {
                                            req_id: req_id.to_string(),
                                            ok: false,
                                            id: None,
                                            error: Some("Malformed JSON message".into()),
                                        };
                                        if let Ok(json) = serde_json::to_string(&ack) {
                                            let _ = ws_tx.send(Message::Text(json.into())).await;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Some(Ok(Message::Ping(data))) => {
                        if ws_tx.send(Message::Pong(data)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => {
                        break;
                    }
                    _ => {}
                }
            }
        }
    }

    manager.connected_clients.write().await.remove(&client_id);
    debug!("WebSocket connection closed for {}", peer_addr);
}
