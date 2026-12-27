use axum::{
    body::Body,
    extract::State,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use bytes::Bytes;
use edm_core::adaptive::{AdaptiveConfig, AdaptiveDownloadTask, AdaptiveEngine, AdaptiveTelemetry};
use edm_core::engine::{DownloadTask, Engine};
use edm_store::Store;
use futures_util::stream;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::TempDir;
use tokio::sync::Semaphore;
use uuid::Uuid;

#[derive(Clone)]
pub struct TestServerConfig {
    pub file_size: u64,
    pub max_simultaneous_connections: Option<usize>,
    pub per_connection_bps: Option<u64>,
    pub total_bandwidth_bps: Option<u64>,
    pub inject_429_above_active: Option<usize>,
    pub inject_503_every_n_requests: Option<usize>,
    pub inject_reset_every_n_requests: Option<usize>,
}

impl Default for TestServerConfig {
    fn default() -> Self {
        Self {
            file_size: 32 * 1024 * 1024,
            max_simultaneous_connections: None,
            per_connection_bps: None,
            total_bandwidth_bps: None,
            inject_429_above_active: None,
            inject_503_every_n_requests: None,
            inject_reset_every_n_requests: None,
        }
    }
}

#[derive(Clone)]
struct ServerState {
    cfg: TestServerConfig,
    conn_sem: Option<Arc<Semaphore>>,
    active_requests: Arc<AtomicUsize>,
    total_requests: Arc<AtomicUsize>,
    global_bucket: Arc<tokio::sync::Mutex<(f64, Instant)>>,
    payload_chunk: Bytes,
}

impl ServerState {
    fn new(cfg: TestServerConfig) -> Self {
        let conn_sem = cfg
            .max_simultaneous_connections
            .map(|n| Arc::new(Semaphore::new(n.max(1))));
        let chunk_size = 64 * 1024;
        let mut buf = Vec::with_capacity(chunk_size);
        for i in 0..chunk_size {
            buf.push(((i.wrapping_mul(31) ^ 0x5A) & 0xFF) as u8);
        }
        Self {
            cfg,
            conn_sem,
            active_requests: Arc::new(AtomicUsize::new(0)),
            total_requests: Arc::new(AtomicUsize::new(0)),
            global_bucket: Arc::new(tokio::sync::Mutex::new((1024.0 * 1024.0, Instant::now()))),
            payload_chunk: Bytes::from(buf),
        }
    }

    async fn acquire_global_bw(&self, bytes: usize) {
        let Some(limit) = self.cfg.total_bandwidth_bps else {
            return;
        };
        if limit == 0 {
            return;
        }
        loop {
            let wait = {
                let mut g = self.global_bucket.lock().await;
                let now = Instant::now();
                let elapsed = now.duration_since(g.1).as_secs_f64();
                g.1 = now;
                g.0 = (g.0 + elapsed * (limit as f64)).min(limit as f64);
                if g.0 >= bytes as f64 {
                    g.0 -= bytes as f64;
                    None
                } else {
                    let needed = bytes as f64 - g.0;
                    Some(Duration::from_secs_f64(needed / limit as f64))
                }
            };
            if let Some(d) = wait {
                tokio::time::sleep(d).await;
            } else {
                return;
            }
        }
    }
}

struct ActiveGuard(Arc<AtomicUsize>);
impl Drop for ActiveGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

async fn handle_file(State(state): State<ServerState>, headers: HeaderMap) -> Response {
    let req_num = state.total_requests.fetch_add(1, Ordering::Relaxed) + 1;
    let cur_active = state.active_requests.fetch_add(1, Ordering::Relaxed) + 1;
    let _active_guard = ActiveGuard(state.active_requests.clone());

    if let Some(thresh) = state.cfg.inject_429_above_active {
        if cur_active > thresh {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                [(header::RETRY_AFTER, "1")],
                "Too Many Requests",
            )
                .into_response();
        }
    }

    if let Some(every_n) = state.cfg.inject_503_every_n_requests {
        if every_n > 0 && req_num % every_n == 0 {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                [(header::RETRY_AFTER, "1")],
                "Service Unavailable",
            )
                .into_response();
        }
    }

    let _sem_permit = if let Some(ref sem) = state.conn_sem {
        match sem.clone().acquire_owned().await {
            Ok(p) => Some(p),
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        }
    } else {
        None
    };

    let total = state.cfg.file_size;
    let (start, end, is_range) = if let Some(range_val) = headers.get(header::RANGE) {
        let s = range_val.to_str().unwrap_or("");
        if let Some(spec) = s.strip_prefix("bytes=") {
            let mut parts = spec.split('-');
            let st = parts
                .next()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            let en = parts
                .next()
                .and_then(|v| {
                    if v.is_empty() {
                        None
                    } else {
                        v.parse::<u64>().ok()
                    }
                })
                .unwrap_or(total - 1)
                .min(total - 1);
            (st, en, true)
        } else {
            (0, total - 1, false)
        }
    } else {
        (0, total - 1, false)
    };

    if start > end || start >= total {
        return StatusCode::RANGE_NOT_SATISFIABLE.into_response();
    }

    let len = end - start + 1;
    let reset_early = state
        .cfg
        .inject_reset_every_n_requests
        .map(|n| n > 0 && req_num % n == 0)
        .unwrap_or(false);

    let mut resp_headers = HeaderMap::new();
    resp_headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    resp_headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&len.to_string()).unwrap(),
    );
    resp_headers.insert(
        header::ETAG,
        HeaderValue::from_static("\"harness-etag-v1\""),
    );
    if is_range {
        resp_headers.insert(
            header::CONTENT_RANGE,
            HeaderValue::from_str(&format!("bytes {}-{}/{}", start, end, total)).unwrap(),
        );
    }

    let status = if is_range {
        StatusCode::PARTIAL_CONTENT
    } else {
        StatusCode::OK
    };

    let state_clone = state.clone();
    let body_stream = stream::unfold(
        (start, end, _sem_permit, Some(_active_guard), 0u64),
        move |(cur, end_pos, permit, active_g, sent_so_far)| {
            let st = state_clone.clone();
            async move {
                if cur > end_pos {
                    drop(permit);
                    drop(active_g);
                    return None;
                }
                if reset_early && sent_so_far >= 256 * 1024 {
                    drop(permit);
                    drop(active_g);
                    let err: Result<Bytes, std::io::Error> = Err(std::io::Error::new(
                        std::io::ErrorKind::ConnectionReset,
                        "simulated reset",
                    ));
                    return Some((err, (end_pos + 1, end_pos, None, None, sent_so_far)));
                }
                let rem = (end_pos - cur + 1) as usize;
                let take = rem.min(st.payload_chunk.len());
                if let Some(per_conn_bps) = st.cfg.per_connection_bps {
                    if per_conn_bps > 0 {
                        tokio::time::sleep(Duration::from_secs_f64(
                            take as f64 / per_conn_bps as f64,
                        ))
                        .await;
                    }
                }
                st.acquire_global_bw(take).await;
                let chunk = st.payload_chunk.slice(0..take);
                Some((
                    Ok::<Bytes, std::io::Error>(chunk),
                    (
                        cur + take as u64,
                        end_pos,
                        permit,
                        active_g,
                        sent_so_far + take as u64,
                    ),
                ))
            }
        },
    );

    (status, resp_headers, Body::from_stream(body_stream)).into_response()
}

pub async fn start_test_server(cfg: TestServerConfig) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let state = ServerState::new(cfg);
    let app = Router::new()
        .route("/file.bin", get(handle_file))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (addr, handle)
}

#[derive(Debug, Clone)]
struct RunMetrics {
    elapsed_ms: u128,
    mb_per_sec: f64,
    avg_efficiency: f64,
    retries: u32,
    protocol: String,
}

async fn run_standard_engine(url: &str, connections: u32, file_size: u64) -> RunMetrics {
    let tmp = TempDir::new().unwrap();
    let store = Store::open(&tmp.path().join("db.sqlite")).unwrap();
    let engine = Engine::new(store);
    let task = DownloadTask {
        id: Uuid::new_v4(),
        url: url.to_string(),
        filename: format!("std_{}.bin", connections),
        save_dir: tmp.path().to_path_buf(),
        connections,
        cancelled: Arc::new(std::sync::atomic::AtomicBool::new(false)),
    };
    let t0 = Instant::now();
    let _path = engine
        .download(task, None)
        .await
        .expect("standard engine failed");
    let elapsed = t0.elapsed();
    let mb_per_sec = (file_size as f64 / (1024.0 * 1024.0)) / elapsed.as_secs_f64().max(0.0001);
    RunMetrics {
        elapsed_ms: elapsed.as_millis(),
        mb_per_sec,
        avg_efficiency: 1.0,
        retries: 0,
        protocol: "HTTP/1.1".to_string(),
    }
}

async fn run_adaptive_fixed_n(url: &str, connections: u32, file_size: u64) -> RunMetrics {
    let tmp = TempDir::new().unwrap();
    let store = Store::open(&tmp.path().join("db.sqlite")).unwrap();
    let engine = AdaptiveEngine::new(store).with_allow_loopback(true);
    let cfg = AdaptiveConfig {
        initial_connections: connections,
        min_connections: connections,
        max_connections: connections,
        max_connections_per_host: connections,
        auto_scale: false,
        ..Default::default()
    };
    let samples: Arc<Mutex<Vec<AdaptiveTelemetry>>> = Arc::new(Mutex::new(Vec::new()));
    let samples_cb = samples.clone();
    let cb: edm_core::adaptive::TelemetryCallback = Arc::new(move |t| {
        samples_cb.lock().unwrap().push(t);
    });
    let task = AdaptiveDownloadTask {
        id: Uuid::new_v4(),
        url: url.to_string(),
        filename: format!("adp_{}.bin", connections),
        save_dir: tmp.path().to_path_buf(),
        config: cfg,
        ..Default::default()
    };
    let t0 = Instant::now();
    let _path = engine
        .download(task, Some(cb))
        .await
        .expect("adaptive fixed-N failed");
    let elapsed = t0.elapsed();
    let mb_per_sec = (file_size as f64 / (1024.0 * 1024.0)) / elapsed.as_secs_f64().max(0.0001);
    let locked = samples.lock().unwrap();
    let effs: Vec<f64> = locked
        .iter()
        .filter(|t| t.open_workers > 0)
        .map(|t| t.efficiency)
        .collect();
    let avg_eff = if effs.is_empty() {
        1.0
    } else {
        effs.iter().sum::<f64>() / effs.len() as f64
    };
    let retries = locked.last().map(|t| t.total_retries).unwrap_or(0);
    let protocol = locked
        .last()
        .map(|t| t.negotiated_protocol.clone())
        .unwrap_or_default();
    RunMetrics {
        elapsed_ms: elapsed.as_millis(),
        mb_per_sec,
        avg_efficiency: avg_eff,
        retries,
        protocol,
    }
}

#[tokio::test]
async fn test_phase1_fixed_n_sweep() {
    let cfg = TestServerConfig {
        file_size: 32 * 1024 * 1024,
        ..Default::default()
    };
    let (addr, server_handle) = start_test_server(cfg.clone()).await;
    let url = format!("http://{}/file.bin", addr);

    let ns = [1u32, 2, 4, 8, 16, 32, 64];
    let runs = 3usize;

    let mut std_results: Vec<(u32, Vec<RunMetrics>)> = ns.iter().map(|&n| (n, vec![])).collect();
    let mut adp_results: Vec<(u32, Vec<RunMetrics>)> = ns.iter().map(|&n| (n, vec![])).collect();

    // Interleaved runs across N
    for _run in 0..runs {
        for (idx, &n) in ns.iter().enumerate() {
            std_results[idx]
                .1
                .push(run_standard_engine(&url, n, cfg.file_size).await);
            adp_results[idx]
                .1
                .push(run_adaptive_fixed_n(&url, n, cfg.file_size).await);
        }
    }

    println!("\n=== UNTHROTTLED SWEEP (32 MiB, 3 interleaved runs each) ===");
    println!(
        "{:<10} | {:>3} | {:>12} | {:>10} | {:>11} | {:>7} | {:<10}",
        "Engine", "N", "Avg Time(ms)", "Avg MB/s", "Active/Open", "Retries", "Proto"
    );
    println!("{}", "-".repeat(78));

    for (label, list) in [("Standard", &std_results), ("Adaptive", &adp_results)] {
        for (n, metrics) in list {
            let avg_ms =
                metrics.iter().map(|m| m.elapsed_ms as f64).sum::<f64>() / metrics.len() as f64;
            let avg_mb = metrics.iter().map(|m| m.mb_per_sec).sum::<f64>() / metrics.len() as f64;
            let avg_eff =
                metrics.iter().map(|m| m.avg_efficiency).sum::<f64>() / metrics.len() as f64;
            let avg_ret =
                metrics.iter().map(|m| m.retries as f64).sum::<f64>() / metrics.len() as f64;
            let proto = metrics.last().map(|m| m.protocol.as_str()).unwrap_or("");
            println!(
                "{:<10} | {:>3} | {:>12.1} | {:>10.1} | {:>11.2} | {:>7.1} | {:<10}",
                label, n, avg_ms, avg_mb, avg_eff, avg_ret, proto
            );
        }
    }

    server_handle.abort();
}

#[tokio::test]
async fn test_phase2_per_connection_throttled_scaling() {
    // 512 KiB/s per connection on a 12 MiB file:
    // N=1 -> ~0.5 MB/s (~24s if full, so use 6 MiB or 1 MiB/s per conn on 8 MiB -> N=1 ~8s, N=8 ~1s, N=16 ~0.5s, N=32 ~0.25s, N=64 ~0.13s)
    // Use 1 MiB/s per connection on 16 MiB file for clear scaling across N=4, 8, 16, 32, 64
    let cfg = TestServerConfig {
        file_size: 16 * 1024 * 1024,
        per_connection_bps: Some(1024 * 1024),
        ..Default::default()
    };
    let (addr, server_handle) = start_test_server(cfg.clone()).await;
    let url = format!("http://{}/file.bin", addr);

    let ns = [4u32, 8, 16, 32, 64];
    println!("\n=== PER-CONNECTION THROTTLED SCALING (16 MiB, 1 MiB/s per conn) ===");
    println!(
        "{:<10} | {:>3} | {:>12} | {:>10} | {:>11}",
        "Engine", "N", "Time(ms)", "MB/s", "Active/Open"
    );
    println!("{}", "-".repeat(58));

    let mut std_16_mbps = 0.0;
    let mut std_32_mbps = 0.0;
    let mut adp_16_mbps = 0.0;
    let mut adp_32_mbps = 0.0;

    for &n in &ns {
        let m_std = run_standard_engine(&url, n, cfg.file_size).await;
        println!(
            "{:<10} | {:>3} | {:>12} | {:>10.1} | {:>11.2}",
            "Standard", n, m_std.elapsed_ms, m_std.mb_per_sec, m_std.avg_efficiency
        );
        if n == 16 {
            std_16_mbps = m_std.mb_per_sec;
        }
        if n == 32 {
            std_32_mbps = m_std.mb_per_sec;
        }

        let m_adp = run_adaptive_fixed_n(&url, n, cfg.file_size).await;
        println!(
            "{:<10} | {:>3} | {:>12} | {:>10.1} | {:>11.2}",
            "Adaptive", n, m_adp.elapsed_ms, m_adp.mb_per_sec, m_adp.avg_efficiency
        );
        if n == 16 {
            adp_16_mbps = m_adp.mb_per_sec;
        }
        if n == 32 {
            adp_32_mbps = m_adp.mb_per_sec;
        }
    }

    assert!(
        std_32_mbps >= std_16_mbps * 0.9,
        "Standard N=32 ({:.1} MB/s) should not be meaningfully slower than N=16 ({:.1} MB/s)",
        std_32_mbps,
        std_16_mbps
    );
    assert!(
        adp_32_mbps >= adp_16_mbps * 0.9,
        "Adaptive N=32 ({:.1} MB/s) should not be meaningfully slower than N=16 ({:.1} MB/s)",
        adp_32_mbps,
        adp_16_mbps
    );

    server_handle.abort();
}

#[tokio::test]
async fn test_phase3_adaptive_convergence_and_integrity() {
    // 1. Server with 429 threshold above 12 concurrent connections + 16 MiB file
    let cfg = TestServerConfig {
        file_size: 16 * 1024 * 1024,
        inject_429_above_active: Some(12),
        ..Default::default()
    };
    let (addr, server_handle) = start_test_server(cfg.clone()).await;
    let url = format!("http://{}/file.bin", addr);

    let tmp = TempDir::new().unwrap();
    let store = Store::open(&tmp.path().join("db.sqlite")).unwrap();
    let engine = AdaptiveEngine::new(store).with_allow_loopback(true);
    let task = AdaptiveDownloadTask {
        id: Uuid::new_v4(),
        url: url.clone(),
        filename: "adaptive_429.bin".to_string(),
        save_dir: tmp.path().to_path_buf(),
        config: AdaptiveConfig {
            initial_connections: 4,
            max_connections: 64,
            max_connections_per_host: 64,
            auto_scale: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let path = engine
        .download(task, None)
        .await
        .expect("Adaptive download with 429 threshold should recover and complete");
    let meta = std::fs::metadata(&path).unwrap();
    assert_eq!(meta.len(), cfg.file_size);

    server_handle.abort();
}

#[tokio::test]
async fn test_high_speed_16_32_64_comparison() {
    // 1. High-speed server (4 MiB/s per connection, 64+ connections allowed, 64 MiB file)
    let cfg_fast = TestServerConfig {
        file_size: 64 * 1024 * 1024,
        per_connection_bps: Some(4 * 1024 * 1024),
        ..Default::default()
    };
    let (addr_fast, srv_fast) = start_test_server(cfg_fast.clone()).await;
    let url_fast = format!("http://{}/file.bin", addr_fast);

    println!("\n=== HIGH-SPEED 64+ CONN SERVER (64 MiB, 4 MiB/s per conn) ===");
    println!(
        "{:<10} | {:>3} | {:>10} | {:>10}",
        "Engine", "N", "Time(ms)", "MB/s"
    );
    println!("{}", "-".repeat(42));
    for &n in &[16u32, 32, 64] {
        let m_std = run_standard_engine(&url_fast, n, cfg_fast.file_size).await;
        println!(
            "{:<10} | {:>3} | {:>10} | {:>10.1}",
            "Standard", n, m_std.elapsed_ms, m_std.mb_per_sec
        );
        let m_adp = run_adaptive_fixed_n(&url_fast, n, cfg_fast.file_size).await;
        println!(
            "{:<10} | {:>3} | {:>10} | {:>10.1}",
            "Adaptive", n, m_adp.elapsed_ms, m_adp.mb_per_sec
        );
    }
    srv_fast.abort();

    // 2. Unthrottled large file (128 MiB)
    let cfg_unthrottled = TestServerConfig {
        file_size: 128 * 1024 * 1024,
        ..Default::default()
    };
    let (addr_un, srv_un) = start_test_server(cfg_unthrottled.clone()).await;
    let url_un = format!("http://{}/file.bin", addr_un);

    println!("\n=== UNTHROTTLED LARGE FILE (128 MiB) ===");
    println!(
        "{:<10} | {:>3} | {:>10} | {:>10}",
        "Engine", "N", "Time(ms)", "MB/s"
    );
    println!("{}", "-".repeat(42));
    for &n in &[16u32, 32, 64] {
        let m_std = run_standard_engine(&url_un, n, cfg_unthrottled.file_size).await;
        println!(
            "{:<10} | {:>3} | {:>10} | {:>10.1}",
            "Standard", n, m_std.elapsed_ms, m_std.mb_per_sec
        );
        let m_adp = run_adaptive_fixed_n(&url_un, n, cfg_unthrottled.file_size).await;
        println!(
            "{:<10} | {:>3} | {:>10} | {:>10.1}",
            "Adaptive", n, m_adp.elapsed_ms, m_adp.mb_per_sec
        );
    }
    srv_un.abort();
}
