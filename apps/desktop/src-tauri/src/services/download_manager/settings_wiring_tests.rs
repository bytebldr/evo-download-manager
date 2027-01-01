use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use edm_core::adaptive::AdaptiveEngine;
use edm_core::routing::{DomainProxyRule, RequestOverride};
use edm_ipc::DownloadState;
use edm_store::{DownloadRecord, Store};
use uuid::Uuid;

use crate::state::AppState;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("{prefix}_{}", Uuid::new_v4()));
        let _ = std::fs::create_dir_all(&dir);
        Self(dir)
    }
    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn make_state(dir: &std::path::Path) -> AppState {
    let db_path = dir.join("wiring.db");
    let store = Store::open(&db_path).expect("open store");
    let engine = Arc::new(AdaptiveEngine::new(store.clone()));
    let (tx_c, _rx_c) = tokio::sync::mpsc::channel(16);
    let (tx_a, _rx_a) = tokio::sync::mpsc::channel(16);
    let (tx_r, _rx_r) = tokio::sync::mpsc::channel(16);
    let (tx_p, _rx_p) = tokio::sync::mpsc::channel(16);
    let ws_manager = Arc::new(crate::ws_server::WsManager::new(
        "test-token".into(),
        crate::ws_server::EXTENSION_ID.into(),
        store.clone(),
        tx_c,
        tx_a,
        tx_r,
        tx_p,
    ));
    let lifecycle = Arc::new(crate::lifecycle::LifecycleManager::new(
        store.clone(),
        ws_manager.clone(),
    ));
    AppState {
        store,
        engine,
        tasks: Arc::new(Mutex::new(HashMap::new())),
        rt_handle: tokio::runtime::Handle::current(),
        ws_manager,
        tray_handle: Arc::new(Mutex::new(None)),
        app_handle: Arc::new(Mutex::new(None)),
        app_ready: Arc::new(tokio::sync::Notify::new()),
        pending_add_downloads: Arc::new(Mutex::new(VecDeque::new())),
        lifecycle,
        power_countdown: Arc::new(crate::features::PowerCountdownController::new()),
        global_limiter: Arc::new(edm_core::TokenBucketLimiter::new(0)),
    }
}

#[tokio::test]
async fn settings_wiring_proxy_mode_direct_sets_no_proxy() {
    let tmp = TempDirGuard::new("edm_wiring_direct");
    let state = make_state(tmp.path());
    let settings = serde_json::json!({
        "network": { "proxyMode": "direct" }
    });
    let cfg =
        super::config::build_execution_config(&state, Some(&settings), None, false, None).unwrap();
    assert!(cfg.no_proxy);
    assert!(cfg.proxy_url.is_none());
}

#[test]
fn settings_wiring_folder_mode_none_preserves_explicit_save_dir() {
    let settings = serde_json::json!({
        "storage": { "folderMode": "none" },
        "downloads": { "defaultDirectory": "C:\\Fallback" }
    });
    let explicit = PathBuf::from("D:\\CustomDownloads");
    let (_name, save_path, _cat) = super::config::resolve_destination(
        Some(&settings),
        "https://example.com/setup.exe",
        Some("setup.exe"),
        None,
        Some(&explicit),
        (false, false, false),
    )
    .expect("resolve_destination");
    assert_eq!(save_path, explicit);
}

#[tokio::test]
async fn settings_wiring_domain_proxy_rule_resolves_matching_url() {
    let tmp = TempDirGuard::new("edm_wiring_proxy");
    let state = make_state(tmp.path());
    let rules = vec![
        DomainProxyRule {
            id: "r1".into(),
            pattern: "*.github.com".into(),
            proxy_url: "socks5://127.0.0.1:1080".into(),
            enabled: true,
        },
        DomainProxyRule {
            id: "r2".into(),
            pattern: "disabled.example.com".into(),
            proxy_url: "http://127.0.0.1:8888".into(),
            enabled: false,
        },
    ];
    state
        .store
        .set_setting(
            "routing_domain_proxy_rules",
            &serde_json::to_string(&rules).unwrap(),
        )
        .unwrap();

    assert_eq!(
        super::config::resolve_domain_proxy_rule(&state, "https://objects.github.com/a.zip"),
        Some("socks5://127.0.0.1:1080".into())
    );
    assert_eq!(
        super::config::resolve_domain_proxy_rule(&state, "https://disabled.example.com/a.zip"),
        None
    );
}

#[tokio::test]
async fn settings_wiring_task_request_override_applies_valid_and_rejects_ssrf() {
    let tmp = TempDirGuard::new("edm_wiring_override");
    let state = make_state(tmp.path());
    let id = Uuid::new_v4();
    let key = format!("task_request_override_{id}");

    let valid = RequestOverride {
        url: Some("https://mirror.example.com/file.bin".into()),
        headers: vec![
            ("Referer".into(), "https://example.com".into()),
            ("User-Agent".into(), "EDM-Test/1.0".into()),
            ("Authorization".into(), "Bearer secret-token".into()),
            ("X-Custom".into(), "abc".into()),
        ],
        proxy_url: Some("http://127.0.0.1:8080".into()),
    };
    state
        .store
        .set_setting(&key, &serde_json::to_string(&valid).unwrap())
        .unwrap();

    let mut url = "https://origin.example.com/file.bin".to_string();
    let mut cookies = None;
    let mut referer = None;
    let mut ua = None;
    let mut proxy = None;
    let mut extra_headers = Vec::new();
    super::config::apply_task_request_override(
        &state,
        id,
        super::config::TaskRequestFields {
            url: &mut url,
            cookies: &mut cookies,
            referer: &mut referer,
            user_agent: &mut ua,
            proxy_url: &mut proxy,
            extra_headers: &mut extra_headers,
        },
    );
    assert_eq!(url, "https://mirror.example.com/file.bin");
    assert_eq!(referer.as_deref(), Some("https://example.com"));
    assert_eq!(ua.as_deref(), Some("EDM-Test/1.0"));
    assert_eq!(proxy.as_deref(), Some("http://127.0.0.1:8080"));
    assert_eq!(
        extra_headers,
        vec![
            (
                "Authorization".to_string(),
                "Bearer secret-token".to_string()
            ),
            ("X-Custom".to_string(), "abc".to_string()),
        ]
    );

    // SSRF override must be ignored
    let ssrf = RequestOverride {
        url: Some("http://169.254.169.254/latest/meta-data".into()),
        headers: vec![],
        proxy_url: None,
    };
    state
        .store
        .set_setting(&key, &serde_json::to_string(&ssrf).unwrap())
        .unwrap();
    let mut url2 = "https://safe.example.com/file.bin".to_string();
    super::config::apply_task_request_override(
        &state,
        id,
        super::config::TaskRequestFields {
            url: &mut url2,
            cookies: &mut cookies,
            referer: &mut referer,
            user_agent: &mut ua,
            proxy_url: &mut proxy,
            extra_headers: &mut extra_headers,
        },
    );
    assert_eq!(url2, "https://safe.example.com/file.bin");
}

#[test]
fn telemetry_error_classification_avoids_false_link_expired() {
    let (state, _, _, _) =
        super::telemetry::classify_execution_result(Err("Segment #404 failed".into()));
    assert_eq!(state, DownloadState::Failed);

    let (state2, _, _, _) = super::telemetry::classify_execution_result(Err(
        "Server returned HTTP 404 Not Found".into(),
    ));
    assert_eq!(state2, DownloadState::LinkExpired);

    let (state3, _, _, _) = super::telemetry::classify_execution_result(Err(
        "Upstream cancelled job unexpectedly".into(),
    ));
    assert_eq!(state3, DownloadState::Failed);

    let (state4, _, _, _) =
        super::telemetry::classify_execution_result(Err("Download cancelled by user".into()));
    assert_eq!(state4, DownloadState::Paused);
}

#[test]
fn db_wal_concurrent_writes_and_reads_do_not_busy_fail() {
    let tmp = TempDirGuard::new("edm_wal_stress");
    let store = Store::open(tmp.path().join("wal_stress.db")).unwrap();
    let ids: Vec<Uuid> = (0..8)
        .map(|i| {
            let id = Uuid::new_v4();
            store
                .insert_download(&DownloadRecord {
                    id,
                    url: format!("https://example.com/f{i}.bin"),
                    final_url: None,
                    filename: format!("f{i}.bin"),
                    save_dir: tmp.path().to_string_lossy().to_string(),
                    category: "Other".into(),
                    state: DownloadState::Downloading,
                    size_total: Some(1_000_000),
                    size_done: 0,
                    resumable: true,
                    etag: None,
                    last_modified: None,
                    content_type: None,
                    referer: None,
                    user_agent: None,
                    connections: 4,
                    created_at: Utc::now(),
                    error_msg: None,
                })
                .unwrap();
            id
        })
        .collect();

    let t0 = Instant::now();
    let mut handles = Vec::new();
    for (idx, id) in ids.into_iter().enumerate() {
        let s = store.clone();
        handles.push(std::thread::spawn(move || {
            for step in 1..=25u64 {
                s.update_download_size_and_progress(id, step * 10_000, Some(1_000_000))
                    .unwrap_or_else(|e| panic!("writer {idx} step {step} failed: {e}"));
                if step % 5 == 0 {
                    let _ = s.list_all_downloads().expect("concurrent read failed");
                }
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    let elapsed = t0.elapsed();
    assert!(
        elapsed < Duration::from_secs(10),
        "WAL stress took too long: {elapsed:?}"
    );
    let all = store.list_all_downloads().unwrap();
    assert_eq!(all.len(), 8);
    println!(
        "[diag] wal_concurrent_stress writers=8 ops=240 elapsed_ms={}",
        elapsed.as_millis()
    );
}
