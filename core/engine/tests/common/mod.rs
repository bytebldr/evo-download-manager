use axum::{
    body::Body,
    extract::State,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use bytes::Bytes;
use futures_util::stream;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;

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
    let active_guard = ActiveGuard(state.active_requests.clone());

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
        (start, end, _sem_permit, Some(active_guard), 0u64),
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
