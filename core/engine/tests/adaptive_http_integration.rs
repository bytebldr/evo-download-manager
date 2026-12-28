use axum::{
    body::Body,
    extract::State,
    http::{header, HeaderMap, StatusCode},
    response::Response,
    routing::get,
    Router,
};
use bytes::Bytes;
use edm_core::adaptive::{AdaptiveConfig, AdaptiveDownloadTask, AdaptiveEngine, AdaptiveTelemetry};
use edm_store::Store;
use sha2::{Digest, Sha256};
use std::net::SocketAddr;
use std::sync::{
    atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering},
    Arc, Mutex,
};
use std::time::Duration;
use tempfile::tempdir;
use tokio::net::TcpListener;
use uuid::Uuid;

#[derive(Clone)]
struct MockServerState {
    payload: Arc<Vec<u8>>,
    etag: Arc<Mutex<String>>,
    support_range: Arc<AtomicBool>,
    max_conns_before_429: Option<u32>,
    active_conns: Arc<AtomicU32>,
    per_conn_delay_ms: u64,
}

async fn handle_file(State(state): State<MockServerState>, headers: HeaderMap) -> Response {
    let cur = state.active_conns.fetch_add(1, Ordering::AcqRel) + 1;
    struct ConnGuard(Arc<AtomicU32>);
    impl Drop for ConnGuard {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::AcqRel);
        }
    }
    let _guard = ConnGuard(state.active_conns.clone());

    if let Some(limit) = state.max_conns_before_429 {
        if cur > limit {
            return Response::builder()
                .status(StatusCode::TOO_MANY_REQUESTS)
                .header("Retry-After", "1")
                .body(Body::empty())
                .unwrap();
        }
    }

    if state.per_conn_delay_ms > 0 {
        tokio::time::sleep(Duration::from_millis(state.per_conn_delay_ms)).await;
    }

    let etag = state.etag.lock().unwrap().clone();
    let total = state.payload.len();

    if state.support_range.load(Ordering::Relaxed) {
        if let Some(range_hdr) = headers.get(header::RANGE).and_then(|v| v.to_str().ok()) {
            if let Some(spec) = range_hdr.strip_prefix("bytes=") {
                let mut parts = spec.split('-');
                if let (Some(s_str), Some(e_str)) = (parts.next(), parts.next()) {
                    if let Ok(start) = s_str.parse::<usize>() {
                        let end = e_str
                            .parse::<usize>()
                            .unwrap_or_else(|_| total.saturating_sub(1))
                            .min(total.saturating_sub(1));
                        if start <= end && start < total {
                            let slice = Bytes::copy_from_slice(&state.payload[start..=end]);
                            let cr = format!("bytes {}-{}/{}", start, end, total);
                            return Response::builder()
                                .status(StatusCode::PARTIAL_CONTENT)
                                .header(header::CONTENT_LENGTH, slice.len())
                                .header(header::CONTENT_RANGE, cr)
                                .header(header::ACCEPT_RANGES, "bytes")
                                .header(header::ETAG, etag)
                                .body(Body::from(slice))
                                .unwrap();
                        }
                    }
                }
            }
        }
    }

    let full = Bytes::copy_from_slice(&state.payload);
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_LENGTH, full.len())
        .header(
            header::ACCEPT_RANGES,
            if state.support_range.load(Ordering::Relaxed) {
                "bytes"
            } else {
                "none"
            },
        )
        .header(header::ETAG, etag)
        .body(Body::from(full))
        .unwrap()
}

async fn spawn_server(state: MockServerState) -> SocketAddr {
    let app = Router::new()
        .route("/file.bin", get(handle_file).head(handle_file))
        .with_state(state);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    addr
}

fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

#[tokio::test]
async fn test_http_integration_linear_ramp_and_hash_verified() {
    let dir = tempdir().unwrap();
    let store = Store::open(dir.path().join("test.db")).unwrap();
    let engine = AdaptiveEngine::new(store).with_allow_loopback(true);

    let payload: Vec<u8> = (0..(4 * 1024 * 1024)).map(|i| (i % 251) as u8).collect();
    let expected_hash = sha256_hex(&payload);

    let state = MockServerState {
        payload: Arc::new(payload),
        etag: Arc::new(Mutex::new("\"v1\"".to_string())),
        support_range: Arc::new(AtomicBool::new(true)),
        max_conns_before_429: None,
        active_conns: Arc::new(AtomicU32::new(0)),
        per_conn_delay_ms: 20,
    };
    let addr = spawn_server(state).await;

    let telemetry_seen: Arc<Mutex<Vec<AdaptiveTelemetry>>> = Arc::new(Mutex::new(Vec::new()));
    let t_clone = telemetry_seen.clone();

    let mut cfg = AdaptiveConfig::default();
    cfg.tuning.warmup_secs = 0.2;
    cfg.tuning.window_secs = 0.3;
    cfg.sample_interval = Duration::from_millis(100);

    let task = AdaptiveDownloadTask {
        id: Uuid::new_v4(),
        url: format!("http://{}/file.bin", addr),
        filename: "file.bin".to_string(),
        save_dir: dir.path().to_path_buf(),
        config: cfg,
        expected_hash: Some(("sha256".to_string(), expected_hash.clone())),
        ..Default::default()
    };

    let out = engine
        .download(
            task,
            Some(Arc::new(move |t| {
                t_clone.lock().unwrap().push(t);
            })),
        )
        .await
        .expect("download should succeed");

    let actual_bytes = std::fs::read(&out).unwrap();
    assert_eq!(sha256_hex(&actual_bytes), expected_hash);

    let logs = telemetry_seen.lock().unwrap();
    let last = logs.last().expect("telemetry emitted");
    assert!(
        !last.decision_log.is_empty(),
        "decision_log must be populated"
    );
}

#[tokio::test]
async fn test_http_integration_rejects_mismatched_mirror_and_uses_valid_mirror() {
    let dir = tempdir().unwrap();
    let store = Store::open(dir.path().join("test_mirrors.db")).unwrap();
    let engine = AdaptiveEngine::new(store).with_allow_loopback(true);

    let payload: Vec<u8> = (0..(2 * 1024 * 1024)).map(|i| (i % 199) as u8).collect();
    let expected_hash = sha256_hex(&payload);

    let primary_state = MockServerState {
        payload: Arc::new(payload.clone()),
        etag: Arc::new(Mutex::new("\"p1\"".to_string())),
        support_range: Arc::new(AtomicBool::new(true)),
        max_conns_before_429: Some(4),
        active_conns: Arc::new(AtomicU32::new(0)),
        per_conn_delay_ms: 10,
    };
    let good_mirror_state = MockServerState {
        payload: Arc::new(payload),
        etag: Arc::new(Mutex::new("\"m-good\"".to_string())),
        support_range: Arc::new(AtomicBool::new(true)),
        max_conns_before_429: None,
        active_conns: Arc::new(AtomicU32::new(0)),
        per_conn_delay_ms: 10,
    };
    let bad_mirror_state = MockServerState {
        payload: Arc::new(vec![0u8; 1024]), // mismatched Content-Length!
        etag: Arc::new(Mutex::new("\"m-bad\"".to_string())),
        support_range: Arc::new(AtomicBool::new(true)),
        max_conns_before_429: None,
        active_conns: Arc::new(AtomicU32::new(0)),
        per_conn_delay_ms: 0,
    };

    let p_addr = spawn_server(primary_state).await;
    let good_addr = spawn_server(good_mirror_state).await;
    let bad_addr = spawn_server(bad_mirror_state).await;

    let mut cfg = AdaptiveConfig::default();
    cfg.tuning.warmup_secs = 0.2;
    cfg.tuning.window_secs = 0.3;
    cfg.sample_interval = Duration::from_millis(100);

    let task = AdaptiveDownloadTask {
        id: Uuid::new_v4(),
        url: format!("http://{}/file.bin", p_addr),
        filename: "mirrored.bin".to_string(),
        save_dir: dir.path().to_path_buf(),
        config: cfg,
        mirror_urls: vec![
            format!("http://{}/file.bin", bad_addr),
            format!("http://{}/file.bin", good_addr),
        ],
        expected_hash: Some(("sha256".to_string(), expected_hash.clone())),
        ..Default::default()
    };

    let out = engine
        .download(task, None)
        .await
        .expect("mirrored download should succeed");
    let actual_bytes = std::fs::read(&out).unwrap();
    assert_eq!(sha256_hex(&actual_bytes), expected_hash);
}

#[tokio::test]
async fn test_http_integration_server_ignored_range_fallback() {
    let dir = tempdir().unwrap();
    let store = Store::open(dir.path().join("test_norange.db")).unwrap();
    let engine = AdaptiveEngine::new(store).with_allow_loopback(true);

    let payload: Vec<u8> = (0..(512 * 1024)).map(|i| (i % 173) as u8).collect();
    let expected_hash = sha256_hex(&payload);

    let state = MockServerState {
        payload: Arc::new(payload),
        etag: Arc::new(Mutex::new("\"nr\"".to_string())),
        support_range: Arc::new(AtomicBool::new(false)),
        max_conns_before_429: None,
        active_conns: Arc::new(AtomicU32::new(0)),
        per_conn_delay_ms: 0,
    };
    let addr = spawn_server(state).await;

    let task = AdaptiveDownloadTask {
        id: Uuid::new_v4(),
        url: format!("http://{}/file.bin", addr),
        filename: "norange.bin".to_string(),
        save_dir: dir.path().to_path_buf(),
        config: AdaptiveConfig::default(),
        ..Default::default()
    };

    let out = engine
        .download(task, None)
        .await
        .expect("fallback download should succeed");
    let actual_bytes = std::fs::read(&out).unwrap();
    assert_eq!(sha256_hex(&actual_bytes), expected_hash);
}

#[tokio::test]
async fn test_http_integration_cancel_and_resume() {
    let dir = tempdir().unwrap();
    let store = Store::open(dir.path().join("test_resume.db")).unwrap();
    let engine = AdaptiveEngine::new(store).with_allow_loopback(true);

    let payload: Vec<u8> = (0..(3 * 1024 * 1024)).map(|i| (i % 131) as u8).collect();
    let expected_hash = sha256_hex(&payload);

    let state = MockServerState {
        payload: Arc::new(payload),
        etag: Arc::new(Mutex::new("\"res1\"".to_string())),
        support_range: Arc::new(AtomicBool::new(true)),
        max_conns_before_429: None,
        active_conns: Arc::new(AtomicU32::new(0)),
        per_conn_delay_ms: 25,
    };
    let addr = spawn_server(state).await;

    let id = Uuid::new_v4();
    let cancelled = Arc::new(AtomicBool::new(false));
    let cancel_trigger = cancelled.clone();
    let hit_count = Arc::new(AtomicUsize::new(0));
    let hits = hit_count.clone();

    let cfg = AdaptiveConfig {
        sample_interval: Duration::from_millis(10),
        ..Default::default()
    };

    let task1 = AdaptiveDownloadTask {
        id,
        url: format!("http://{}/file.bin", addr),
        filename: "resume.bin".to_string(),
        save_dir: dir.path().to_path_buf(),
        config: cfg.clone(),
        cancelled: cancelled.clone(),
        ..Default::default()
    };

    let res1 = engine
        .download(
            task1,
            Some(Arc::new(move |_t| {
                if hits.fetch_add(1, Ordering::Relaxed) == 0 {
                    cancel_trigger.store(true, Ordering::SeqCst);
                }
            })),
        )
        .await;
    assert!(res1.is_err(), "first run should cancel");

    let task2 = AdaptiveDownloadTask {
        id,
        url: format!("http://{}/file.bin", addr),
        filename: "resume.bin".to_string(),
        save_dir: dir.path().to_path_buf(),
        config: cfg,
        ..Default::default()
    };

    let out = engine
        .download(task2, None)
        .await
        .expect("resume should succeed");
    let actual_bytes = std::fs::read(&out).unwrap();
    assert_eq!(sha256_hex(&actual_bytes), expected_hash);
}

#[tokio::test]
async fn test_even_mode_vs_off_and_sha256_on_10mbps_10conns() {
    let dir = tempdir().unwrap();
    let store = Store::open(dir.path().join("test_even.db")).unwrap();
    let engine = AdaptiveEngine::new(store).with_allow_loopback(true);

    let size_bytes = 20 * 1024 * 1024; // 20 MiB
    let payload: Vec<u8> = (0..size_bytes).map(|i| (i % 251) as u8).collect();
    let expected_hash = sha256_hex(&payload);

    let state = MockServerState {
        payload: Arc::new(payload),
        etag: Arc::new(Mutex::new("\"even\"".to_string())),
        support_range: Arc::new(AtomicBool::new(true)),
        max_conns_before_429: None,
        active_conns: Arc::new(AtomicU32::new(0)),
        per_conn_delay_ms: 0,
    };
    let addr = spawn_server(state).await;

    let cfg_off = AdaptiveConfig {
        auto_scale: false,
        initial_connections: 10,
        min_connections: 10,
        max_connections: 10,
        even_mode: false,
        ..Default::default()
    };

    let limiter_off = Some(edm_core::TokenBucketLimiter::new(10 * 1024 * 1024));
    let t0 = std::time::Instant::now();
    let out_off = engine
        .download(
            AdaptiveDownloadTask {
                id: Uuid::new_v4(),
                url: format!("http://{}/file.bin", addr),
                filename: "even_off.bin".to_string(),
                save_dir: dir.path().to_path_buf(),
                config: cfg_off.clone(),
                limiter: limiter_off,
                ..Default::default()
            },
            None,
        )
        .await
        .expect("even_off download should succeed");
    let elapsed_off = t0.elapsed().as_secs_f64();
    assert_eq!(sha256_hex(&std::fs::read(&out_off).unwrap()), expected_hash);

    let mut cfg_on = cfg_off;
    cfg_on.even_mode = true;
    let limiter_on = Some(edm_core::TokenBucketLimiter::new(10 * 1024 * 1024));
    let t1 = std::time::Instant::now();
    let out_on = engine
        .download(
            AdaptiveDownloadTask {
                id: Uuid::new_v4(),
                url: format!("http://{}/file.bin", addr),
                filename: "even_on.bin".to_string(),
                save_dir: dir.path().to_path_buf(),
                config: cfg_on,
                limiter: limiter_on,
                ..Default::default()
            },
            None,
        )
        .await
        .expect("even_on download should succeed");
    let elapsed_on = t1.elapsed().as_secs_f64();
    assert_eq!(sha256_hex(&std::fs::read(&out_on).unwrap()), expected_hash);

    let mb_off = (size_bytes as f64 / (1024.0 * 1024.0)) / elapsed_off;
    let mb_on = (size_bytes as f64 / (1024.0 * 1024.0)) / elapsed_on;
    println!(
        "Even mode benchmark (20 MiB @ 10 MB/s, 10 conns): off={:.2} MB/s ({:.2}s), on={:.2} MB/s ({:.2}s)",
        mb_off, elapsed_off, mb_on, elapsed_on
    );
    // Allow headroom for scheduling jitter on shared 2-vCPU CI runners while still catching regressions.
    assert!(
        mb_on >= mb_off * 0.60,
        "Even mode speed ({:.2} MB/s) dropped >40% vs off ({:.2} MB/s)",
        mb_on,
        mb_off
    );
}

#[tokio::test]
async fn test_stalled_connection_replaced_within_5s() {
    use axum::response::IntoResponse;
    let dir = tempdir().unwrap();
    let store = Store::open(dir.path().join("test_stall.db")).unwrap();
    let engine = AdaptiveEngine::new(store).with_allow_loopback(true);

    let size_bytes = 4 * 1024 * 1024;
    let payload: Arc<Vec<u8>> = Arc::new((0..size_bytes).map(|i| (i % 199) as u8).collect());
    let expected_hash = sha256_hex(&payload);
    let stall_once = Arc::new(AtomicBool::new(true));

    let payload_c = payload.clone();
    let stall_c = stall_once.clone();
    let app = axum::Router::new().route(
        "/stall.bin",
        axum::routing::get(move |headers: axum::http::HeaderMap| {
            let payload = payload_c.clone();
            let stall_once = stall_c.clone();
            async move {
                let total = payload.len();
                if let Some(range_hdr) = headers
                    .get(axum::http::header::RANGE)
                    .and_then(|v| v.to_str().ok())
                {
                    if let Some(spec) = range_hdr.strip_prefix("bytes=") {
                        let mut parts = spec.split('-');
                        let start = parts
                            .next()
                            .and_then(|s| s.parse::<usize>().ok())
                            .unwrap_or(0);
                        let end = parts
                            .next()
                            .and_then(|s| {
                                if s.is_empty() {
                                    None
                                } else {
                                    s.parse::<usize>().ok()
                                }
                            })
                            .unwrap_or(total - 1)
                            .min(total - 1);
                        // Stall the second connection's first range request for 15s
                        if start > 0 && stall_once.swap(false, Ordering::SeqCst) {
                            tokio::time::sleep(Duration::from_secs(15)).await;
                        }
                        let slice = payload[start..=end].to_vec();
                        let cr = format!("bytes {}-{}/{}", start, end, total);
                        return (
                            axum::http::StatusCode::PARTIAL_CONTENT,
                            [
                                (axum::http::header::CONTENT_RANGE, cr),
                                (axum::http::header::ACCEPT_RANGES, "bytes".to_string()),
                                (axum::http::header::ETAG, "\"stall\"".to_string()),
                            ],
                            slice,
                        )
                            .into_response();
                    }
                }
                (
                    axum::http::StatusCode::OK,
                    [
                        (axum::http::header::ACCEPT_RANGES, "bytes".to_string()),
                        (axum::http::header::ETAG, "\"stall\"".to_string()),
                    ],
                    payload.as_ref().clone(),
                )
                    .into_response()
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let cfg = AdaptiveConfig {
        auto_scale: false,
        initial_connections: 4,
        min_connections: 4,
        max_connections: 4,
        ..Default::default()
    };

    let t0 = std::time::Instant::now();
    let out = engine
        .download(
            AdaptiveDownloadTask {
                id: Uuid::new_v4(),
                url: format!("http://{}/stall.bin", addr),
                filename: "stall.bin".to_string(),
                save_dir: dir.path().to_path_buf(),
                config: cfg,
                ..Default::default()
            },
            None,
        )
        .await
        .expect("stalled connection should be replaced and download should succeed");
    let elapsed = t0.elapsed();
    assert!(
        elapsed < Duration::from_secs(7),
        "Expected stalled connection replacement within ~5s, took {:?}",
        elapsed
    );
    assert_eq!(sha256_hex(&std::fs::read(&out).unwrap()), expected_hash);
}
