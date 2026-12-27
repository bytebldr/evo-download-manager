use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use edm_core::adaptive::{AdaptiveConfig, AdaptiveDownloadTask, AdaptiveEngine};
use edm_store::Store;
use sha2::{Digest, Sha256};
use tokio::net::TcpListener;
use uuid::Uuid;

fn make_payload(len: usize) -> Vec<u8> {
    (0..len).map(|i| ((i * 31 + 17) % 251) as u8).collect()
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

#[derive(Clone)]
struct FaultState {
    data: Arc<Vec<u8>>,
    etag: String,
    req_count: Arc<AtomicUsize>,
    ignore_range_after: Option<usize>,
    slow_first_hits: Option<(usize, Duration)>,
    fail_503_count: usize,
}

async fn serve_file(State(st): State<FaultState>, headers: HeaderMap) -> Response {
    let hit = st.req_count.fetch_add(1, Ordering::SeqCst) + 1;

    if hit <= st.fail_503_count {
        return (StatusCode::SERVICE_UNAVAILABLE, "transient 503").into_response();
    }

    if let Some((limit, delay)) = st.slow_first_hits {
        if hit <= limit {
            tokio::time::sleep(delay).await;
        }
    }

    let total = st.data.len();
    let force_200 = st
        .ignore_range_after
        .is_some_and(|after| hit > after);

    if !force_200 {
        if let Some(range_val) = headers.get(header::RANGE).and_then(|v| v.to_str().ok()) {
            if let Some(spec) = range_val.strip_prefix("bytes=") {
                let mut parts = spec.split('-');
                let start = parts.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
                let end = parts
                    .next()
                    .and_then(|s| if s.is_empty() { None } else { s.parse::<usize>().ok() })
                    .unwrap_or(total.saturating_sub(1))
                    .min(total.saturating_sub(1));
                if start <= end && start < total {
                    let slice = st.data[start..=end].to_vec();
                    return Response::builder()
                        .status(StatusCode::PARTIAL_CONTENT)
                        .header(header::CONTENT_LENGTH, slice.len())
                        .header(
                            header::CONTENT_RANGE,
                            format!("bytes {start}-{end}/{total}"),
                        )
                        .header(header::ACCEPT_RANGES, "bytes")
                        .header(header::ETAG, &st.etag)
                        .body(Body::from(slice))
                        .unwrap();
                }
            }
        }
    }

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_LENGTH, total)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::ETAG, &st.etag)
        .body(Body::from(st.data.as_ref().clone()))
        .unwrap()
}

async fn spawn_server(st: FaultState) -> String {
    let app = Router::new()
        .route("/file.bin", get(serve_file).head(serve_file))
        .with_state(st);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}/file.bin")
}

#[tokio::test]
async fn fault_transient_503_recovers_with_exact_sha256() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open(&tmp.path().join("edm.db")).unwrap();
    let engine = AdaptiveEngine::new(store).with_allow_loopback(true);
    let data = Arc::new(make_payload(256 * 1024));
    let url = spawn_server(FaultState {
        data: data.clone(),
        etag: r#""strong-503""#.into(),
        req_count: Arc::new(AtomicUsize::new(0)),
        ignore_range_after: None,
        slow_first_hits: None,
        fail_503_count: 2,
    })
    .await;

    let t0 = Instant::now();
    let out = engine
        .download(
            AdaptiveDownloadTask {
                id: Uuid::new_v4(),
                url,
                filename: "recovered.bin".into(),
                save_dir: tmp.path().to_path_buf(),
                config: AdaptiveConfig {
                    max_connections: 4,
                    request_timeout: Duration::from_secs(10),
                    ..Default::default()
                },
                ..Default::default()
            },
            None,
        )
        .await
        .expect("should recover from 2 transient 503 responses");

    let elapsed = t0.elapsed();
    let got = std::fs::read(&out).unwrap();
    assert_eq!(got.len(), data.len());
    assert_eq!(sha256_hex(&got), sha256_hex(&data));
    println!("[diag] transient_503_recovery elapsed_ms={}", elapsed.as_millis());
}

#[tokio::test]
async fn fault_slow_requests_jitter_completes_without_corruption() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open(&tmp.path().join("edm.db")).unwrap();
    let engine = AdaptiveEngine::new(store).with_allow_loopback(true);
    let data = Arc::new(make_payload(512 * 1024));
    let url = spawn_server(FaultState {
        data: data.clone(),
        etag: r#""strong-jitter""#.into(),
        req_count: Arc::new(AtomicUsize::new(0)),
        ignore_range_after: None,
        slow_first_hits: Some((3, Duration::from_millis(180))),
        fail_503_count: 0,
    })
    .await;

    let t0 = Instant::now();
    let out = engine
        .download(
            AdaptiveDownloadTask {
                id: Uuid::new_v4(),
                url,
                filename: "jitter.bin".into(),
                save_dir: tmp.path().to_path_buf(),
                config: AdaptiveConfig {
                    max_connections: 4,
                    request_timeout: Duration::from_secs(10),
                    ..Default::default()
                },
                ..Default::default()
            },
            None,
        )
        .await
        .expect("jitter download should succeed");

    let elapsed = t0.elapsed();
    let got = std::fs::read(&out).unwrap();
    assert_eq!(sha256_hex(&got), sha256_hex(&data));
    assert!(elapsed < Duration::from_secs(10), "unexpected stall: {elapsed:?}");
    println!("[diag] slow_jitter elapsed_ms={}", elapsed.as_millis());
}

#[tokio::test]
async fn fault_redirect_to_private_host_fails_closed() {
    use edm_core::security::validate_redirect_target;
    use url::Url;

    let origin = Url::parse("https://cdn.example.com/asset.zip").unwrap();
    for bad in [
        "http://cdn.example.com/asset.zip",
        "https://127.0.0.1/admin",
        "https://169.254.169.254/latest/meta-data",
        "https://100.64.0.1/internal",
        "https://[::ffff:127.0.0.1]/secret",
    ] {
        let next = Url::parse(bad).unwrap();
        assert!(
            validate_redirect_target(&origin, &next, false).is_err(),
            "Expected redirect to '{bad}' to be blocked"
        );
    }
}
