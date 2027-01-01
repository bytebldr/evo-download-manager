use super::*;
use axum::{extract::State, routing::post, Json, Router};
use edm_ipc::DownloadState;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::sync::Arc;

#[test]
fn test_aria2_can_handle_routing_scores() {
    assert_eq!(
        Aria2Pack::can_handle("https://example.com/ubuntu.iso.metalink", 0),
        90
    );
    assert_eq!(
        Aria2Pack::can_handle("https://example.com/ubuntu.meta4", 0),
        90
    );
    assert_eq!(Aria2Pack::can_handle("https://example.com/file.bin", 2), 90);
    assert_eq!(Aria2Pack::can_handle("https://example.com/file.bin", 0), 10);
    assert_eq!(Aria2Pack::can_handle("magnet:?xt=urn:btih:abc", 0), 0);
}

#[test]
fn test_aria2_state_and_error_mapping() {
    assert_eq!(
        Aria2Pack::map_aria2_state("active"),
        DownloadState::Downloading
    );
    assert_eq!(Aria2Pack::map_aria2_state("waiting"), DownloadState::Queued);
    assert_eq!(Aria2Pack::map_aria2_state("paused"), DownloadState::Paused);
    assert_eq!(
        Aria2Pack::map_aria2_state("complete"),
        DownloadState::Completed
    );
    assert_eq!(Aria2Pack::map_aria2_state("error"), DownloadState::Failed);
    assert_eq!(
        Aria2Pack::map_aria2_state("removed"),
        DownloadState::Cancelled
    );

    assert!(Aria2Pack::translate_aria2_error(Some("9"), None).contains("disk space"));
    assert!(Aria2Pack::translate_aria2_error(Some("3"), None).contains("404"));
}

#[test]
fn test_aria2_mirror_cookie_isolation() {
    let mirrors = vec![
        "https://cdn.example.com/same-origin.bin".to_string(),
        "https://other.example.org/cross-origin.bin".to_string(),
    ];
    let isolated =
        Aria2Pack::filter_mirrors_for_auth("https://cdn.example.com/file.bin", &mirrors, true);
    assert_eq!(
        isolated,
        vec![
            "https://cdn.example.com/file.bin",
            "https://cdn.example.com/same-origin.bin"
        ]
    );

    let public =
        Aria2Pack::filter_mirrors_for_auth("https://cdn.example.com/file.bin", &mirrors, false);
    assert_eq!(public.len(), 3);
}

#[tokio::test]
async fn test_aria2_rpc_client_mock_server() {
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_clone = calls.clone();

    let app =
            Router::new()
                .route(
                    "/jsonrpc",
                    post(
                        move |State(c): State<Arc<AtomicUsize>>,
                              Json(req): Json<serde_json::Value>| async move {
                            c.fetch_add(1, Ordering::Relaxed);
                            let method = req["method"].as_str().unwrap_or("");
                            let result = match method {
                                "aria2.addUri" => serde_json::json!("2089b05ecca3d829"),
                                "aria2.tellStatus" => serde_json::json!({
                                    "gid": "2089b05ecca3d829",
                                    "status": "complete",
                                    "totalLength": "1048576",
                                    "completedLength": "1048576",
                                    "downloadSpeed": "524288",
                                    "connections": "8"
                                }),
                                _ => serde_json::json!("OK"),
                            };
                            Json(serde_json::json!({
                                "jsonrpc": "2.0",
                                "id": req["id"],
                                "result": result
                            }))
                        },
                    ),
                )
                .with_state(calls_clone);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let rpc = Aria2RpcClient::new(format!("http://{}/jsonrpc", addr), "test-secret".into());
    let gid = rpc
        .add_uri(
            &[
                "https://mirror1.example/a.iso".into(),
                "https://mirror2.example/a.iso".into(),
            ],
            serde_json::json!({"max-connection-per-server": "16"}),
        )
        .await
        .unwrap();
    assert_eq!(gid, "2089b05ecca3d829");

    let st = rpc.tell_status(&gid).await.unwrap();
    assert_eq!(st.status, "complete");
    assert_eq!(st.connections, "8");
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    srv.abort();
}
