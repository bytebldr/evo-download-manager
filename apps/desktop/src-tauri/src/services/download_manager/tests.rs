use super::*;
use axum::{
    extract::State as AxumState,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::get,
    Router,
};
use edm_core::adaptive::AdaptiveEngine;
use edm_store::Store;
use std::path::Path;
use std::sync::atomic::AtomicUsize;

fn make_test_state(db_path: &Path, save_dir: &Path) -> AppState {
    let store = Store::open(db_path).expect("open store");
    let settings = serde_json::json!({
        "downloads": {
            "maxActiveDownloads": 1,
            "defaultDirectory": save_dir.to_string_lossy().to_string(),
            "autoAdaptiveStreams": true,
            "maxConnectionsPerFile": 4
        },
        "storage": {
            "folderMode": "none",
            "filenameConflictPolicy": "overwrite"
        },
        "notifications": {
            "downloadCompleted": false
        }
    });
    store
        .set_setting("app_settings", &settings.to_string())
        .expect("set settings");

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
        pending_add_downloads: Arc::new(Mutex::new(std::collections::VecDeque::new())),
        lifecycle,
        power_countdown: Arc::new(crate::features::PowerCountdownController::new()),
        global_limiter: Arc::new(edm_core::TokenBucketLimiter::new(0)),
    }
}

#[derive(Clone)]
struct TestServerState {
    payload: Arc<Vec<u8>>,
    req_count: Arc<AtomicUsize>,
}

async fn serve_file(
    AxumState(srv): AxumState<TestServerState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    srv.req_count.fetch_add(1, Ordering::Relaxed);
    let total = srv.payload.len();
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
            if start <= end && start < total {
                let slice = srv.payload[start..=end].to_vec();
                let cr = format!("bytes {}-{}/{}", start, end, total);
                return (
                    StatusCode::PARTIAL_CONTENT,
                    [
                        (axum::http::header::CONTENT_RANGE, cr),
                        (axum::http::header::ACCEPT_RANGES, "bytes".to_string()),
                        (axum::http::header::ETAG, "\"test-etag-1\"".to_string()),
                    ],
                    slice,
                )
                    .into_response();
            }
        }
    }
    (
        StatusCode::OK,
        [
            (axum::http::header::ACCEPT_RANGES, "bytes".to_string()),
            (axum::http::header::ETAG, "\"test-etag-1\"".to_string()),
        ],
        srv.payload.as_ref().clone(),
    )
        .into_response()
}

async fn serve_cookie_file(
    AxumState(srv): AxumState<TestServerState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let cookie_ok = headers
        .get(axum::http::header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|c| c.contains("session=secret123"));
    if !cookie_ok {
        return (StatusCode::UNAUTHORIZED, "Missing or invalid cookie").into_response();
    }
    serve_file(AxumState(srv), headers).await.into_response()
}

#[tokio::test]
async fn queue_three_files_with_max_concurrent_one_and_cookies() {
    ALLOW_LOOPBACK_IN_TESTS.store(true, Ordering::Relaxed);
    let temp_dir = std::env::temp_dir().join(format!("edm_queue_test_{}", Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let db_path = temp_dir.join("test.db");
    let save_dir = temp_dir.join("downloads");
    std::fs::create_dir_all(&save_dir).unwrap();

    let payload: Vec<u8> = (0..(2 * 1024 * 1024)).map(|i| (i % 251) as u8).collect();
    let srv_state = TestServerState {
        payload: Arc::new(payload),
        req_count: Arc::new(AtomicUsize::new(0)),
    };
    let app = Router::new()
        .route("/f1.bin", get(serve_file))
        .route("/f2.bin", get(serve_file))
        .route("/f3.bin", get(serve_cookie_file))
        .with_state(srv_state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let state = make_test_state(&db_path, &save_dir);
    let id1 = Uuid::new_v4();
    let id2 = Uuid::new_v4();
    let id3 = Uuid::new_v4();

    let r1 = execute_download(
        &state,
        id1,
        format!("http://{}/f1.bin", addr),
        Some("f1.bin".into()),
        Some(save_dir.clone()),
        None,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    let r2 = execute_download(
        &state,
        id2,
        format!("http://{}/f2.bin", addr),
        Some("f2.bin".into()),
        Some(save_dir.clone()),
        None,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    let r3 = execute_download(
        &state,
        id3,
        format!("http://{}/f3.bin", addr),
        Some("f3.bin".into()),
        Some(save_dir.clone()),
        None,
        None,
        Some("session=secret123".into()),
        None,
        None,
    )
    .unwrap();

    assert!(r1.1, "first should start immediately");
    assert!(!r2.1, "second should be queued");
    assert!(!r3.1, "third should be queued");

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let records = state.store.list_all_downloads().unwrap();
        let done_count = records
            .iter()
            .filter(|r| r.state == DownloadState::Completed)
            .count();
        let failed: Vec<_> = records
            .iter()
            .filter(|r| matches!(r.state, DownloadState::Failed | DownloadState::LinkExpired))
            .map(|r| (r.filename.clone(), r.state, r.error_msg.clone()))
            .collect();
        if !failed.is_empty() {
            panic!("Queued download failed: {:?}", failed);
        }
        if done_count == 3 {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            panic!(
                "Timed out waiting for queued downloads. States: {:?}",
                records
                    .iter()
                    .map(|r| (r.filename.clone(), r.state, r.error_msg.clone()))
                    .collect::<Vec<_>>()
            );
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }

    srv_handle.abort();
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[tokio::test]
async fn queue_expired_link_marks_link_expired_and_recovers_after_refresh() {
    ALLOW_LOOPBACK_IN_TESTS.store(true, Ordering::Relaxed);
    let temp_dir = std::env::temp_dir().join(format!("edm_exp_test_{}", Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let db_path = temp_dir.join("test.db");
    let save_dir = temp_dir.join("downloads");
    std::fs::create_dir_all(&save_dir).unwrap();

    let payload: Vec<u8> = (0..(2 * 1024 * 1024)).map(|i| (i % 251) as u8).collect();
    let srv_state = TestServerState {
        payload: Arc::new(payload.clone()),
        req_count: Arc::new(AtomicUsize::new(0)),
    };
    let app = Router::new()
        .route("/f1.bin", get(serve_file))
        .route(
            "/expired.bin",
            get(|| async { (StatusCode::GONE, "Link expired") }),
        )
        .route("/fresh.bin", get(serve_file))
        .with_state(srv_state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let state = make_test_state(&db_path, &save_dir);
    let id1 = Uuid::new_v4();
    let id2 = Uuid::new_v4();
    let id3 = Uuid::new_v4();

    execute_download(
        &state,
        id1,
        format!("http://{}/f1.bin", addr),
        Some("f1.bin".into()),
        Some(save_dir.clone()),
        None,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    execute_download(
        &state,
        id2,
        format!("http://{}/expired.bin", addr),
        Some("exp.bin".into()),
        Some(save_dir.clone()),
        None,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    execute_download(
        &state,
        id3,
        format!("http://{}/fresh.bin", addr),
        Some("f3.bin".into()),
        Some(save_dir.clone()),
        None,
        None,
        None,
        None,
        None,
    )
    .unwrap();

    // Wait for f1 and f3 to complete, and exp.bin to be marked LinkExpired (one failed task must not stop the queue)
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let records = state.store.list_all_downloads().unwrap();
        let s1 = records.iter().find(|r| r.id == id1).map(|r| r.state);
        let s2 = records.iter().find(|r| r.id == id2).map(|r| r.state);
        let s3 = records.iter().find(|r| r.id == id3).map(|r| r.state);
        if s1 == Some(DownloadState::Completed)
            && s2 == Some(DownloadState::LinkExpired)
            && s3 == Some(DownloadState::Completed)
        {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            panic!(
                "Timed out waiting for LinkExpired + queue continue: {:?}, {:?}, {:?}",
                s1, s2, s3
            );
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }

    // Refresh link for id2 and resume
    let refreshed_url = format!("http://{}/fresh.bin", addr);
    crate::features::validate_and_refresh_link(&state.store, id2, &refreshed_url, None)
        .await
        .expect("refresh link should succeed");
    try_start_next_queued(&state);

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let records = state.store.list_all_downloads().unwrap();
        let s2 = records.iter().find(|r| r.id == id2).map(|r| r.state);
        if s2 == Some(DownloadState::Completed) {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            panic!("Timed out waiting for refreshed task to complete: {:?}", s2);
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }

    let rec2 = state
        .store
        .list_all_downloads()
        .unwrap()
        .into_iter()
        .find(|r| r.id == id2)
        .unwrap();
    assert_eq!(
        std::fs::read(PathBuf::from(&rec2.save_dir).join(&rec2.filename)).unwrap(),
        payload
    );
    srv_handle.abort();
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[tokio::test]
async fn queue_survives_app_restart_with_cookies() {
    ALLOW_LOOPBACK_IN_TESTS.store(true, Ordering::Relaxed);
    let temp_dir = std::env::temp_dir().join(format!("edm_restart_test_{}", Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let db_path = temp_dir.join("test.db");
    let save_dir = temp_dir.join("downloads");
    std::fs::create_dir_all(&save_dir).unwrap();

    let payload: Vec<u8> = (0..(1024 * 1024)).map(|i| (i % 251) as u8).collect();
    let srv_state = TestServerState {
        payload: Arc::new(payload.clone()),
        req_count: Arc::new(AtomicUsize::new(0)),
    };
    let app = Router::new()
        .route("/cookie1.bin", get(serve_cookie_file))
        .route("/cookie2.bin", get(serve_cookie_file))
        .with_state(srv_state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let id1 = Uuid::new_v4();
    let id2 = Uuid::new_v4();
    {
        let state1 = make_test_state(&db_path, &save_dir);
        let r1 = execute_download_with_options(
            &state1,
            id1,
            format!("http://{}/cookie1.bin", addr),
            Some("c1.bin".into()),
            Some(save_dir.clone()),
            None,
            None,
            Some("session=secret123".into()),
            None,
            None,
            None,
            true,
        )
        .unwrap();
        let r2 = execute_download_with_options(
            &state1,
            id2,
            format!("http://{}/cookie2.bin", addr),
            Some("c2.bin".into()),
            Some(save_dir.clone()),
            None,
            None,
            Some("session=secret123".into()),
            None,
            None,
            None,
            true,
        )
        .unwrap();
        assert!(!r1.1 && !r2.1);
    }

    // Simulate app restart with a brand-new AppState pointing at the same SQLite DB
    let state2 = make_test_state(&db_path, &save_dir);
    try_start_next_queued(&state2);

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let records = state2.store.list_all_downloads().unwrap();
        let done_count = records
            .iter()
            .filter(|r| r.state == DownloadState::Completed)
            .count();
        let failed: Vec<_> = records
            .iter()
            .filter(|r| matches!(r.state, DownloadState::Failed | DownloadState::LinkExpired))
            .map(|r| (r.filename.clone(), r.state, r.error_msg.clone()))
            .collect();
        if !failed.is_empty() {
            panic!("Restarted queued download failed: {:?}", failed);
        }
        if done_count == 2 {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            panic!("Timed out waiting for restarted queued downloads");
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }

    let recs = state2.store.list_all_downloads().unwrap();
    let r1 = recs.iter().find(|r| r.id == id1).unwrap();
    let r2 = recs.iter().find(|r| r.id == id2).unwrap();
    assert_eq!(
        std::fs::read(PathBuf::from(&r1.save_dir).join(&r1.filename)).unwrap(),
        payload
    );
    assert_eq!(
        std::fs::read(PathBuf::from(&r2.save_dir).join(&r2.filename)).unwrap(),
        payload
    );
    srv_handle.abort();
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[tokio::test]
async fn reconcile_missing_files_removes_only_deleted_in_accessible_dir() {
    let temp_dir = std::env::temp_dir().join(format!("edm_reconcile_test_{}", Uuid::new_v4()));
    let accessible_dir = temp_dir.join("downloads");
    let disconnected_dir = temp_dir.join("unmounted_drive");
    std::fs::create_dir_all(&accessible_dir).unwrap();
    let db_path = temp_dir.join("test.db");

    let state = make_test_state(&db_path, &accessible_dir);

    let make_rec = |id: Uuid, name: &str, dir: &Path, st: DownloadState| DownloadRecord {
        id,
        url: format!("https://example.com/{}", name),
        final_url: None,
        filename: name.into(),
        save_dir: dir.to_string_lossy().to_string(),
        category: "General".into(),
        state: st,
        size_total: Some(12),
        size_done: 12,
        resumable: true,
        etag: None,
        last_modified: None,
        content_type: None,
        referer: None,
        user_agent: None,
        connections: 4,
        created_at: Utc::now(),
        error_msg: None,
    };

    let id_deleted = Uuid::new_v4();
    let id_present = Uuid::new_v4();
    let id_disconnected = Uuid::new_v4();
    let id_paused = Uuid::new_v4();

    std::fs::write(accessible_dir.join("present.bin"), b"hello world!").unwrap();
    state
        .store
        .insert_download(&make_rec(
            id_deleted,
            "deleted.bin",
            &accessible_dir,
            DownloadState::Completed,
        ))
        .unwrap();
    state
        .store
        .insert_download(&make_rec(
            id_present,
            "present.bin",
            &accessible_dir,
            DownloadState::Completed,
        ))
        .unwrap();
    state
        .store
        .insert_download(&make_rec(
            id_disconnected,
            "offline.bin",
            &disconnected_dir,
            DownloadState::Completed,
        ))
        .unwrap();
    state
        .store
        .insert_download(&make_rec(
            id_paused,
            "paused.bin",
            &accessible_dir,
            DownloadState::Paused,
        ))
        .unwrap();

    let removed = reconcile_missing_files(&state).await;
    assert_eq!(
        removed, 1,
        "only deleted.bin in accessible dir should be removed"
    );

    let remaining: Vec<Uuid> = state
        .store
        .list_all_downloads()
        .unwrap()
        .into_iter()
        .map(|r| r.id)
        .collect();
    assert!(!remaining.contains(&id_deleted));
    assert!(remaining.contains(&id_present));
    assert!(remaining.contains(&id_disconnected));
    assert!(remaining.contains(&id_paused));

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[tokio::test]
async fn queue_enforces_disabled_queue_and_category_concurrency_cap() {
    let temp_dir = std::env::temp_dir().join(format!("edm_qpol_test_{}", Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let db_path = temp_dir.join("test.db");
    let save_dir = temp_dir.join("downloads");
    std::fs::create_dir_all(&save_dir).unwrap();

    let state = make_test_state(&db_path, &save_dir);
    // Raise global cap to 4 so queue/category policies are what gate starts.
    let settings = serde_json::json!({
        "downloads": {
            "maxActiveDownloads": 4,
            "defaultDirectory": save_dir.to_string_lossy().to_string(),
        },
        "storage": { "folderMode": "none" }
    });
    state
        .store
        .set_setting("app_settings", &settings.to_string())
        .unwrap();

    let id_disabled = Uuid::new_v4();
    let id_cat_active = Uuid::new_v4();
    let id_cat_queued = Uuid::new_v4();

    let make_rec = |id: Uuid, name: &str, cat: &str, st: DownloadState| DownloadRecord {
        id,
        url: format!("https://example.com/{}", name),
        final_url: None,
        filename: name.into(),
        save_dir: save_dir.to_string_lossy().to_string(),
        category: cat.into(),
        state: st,
        size_total: Some(1024),
        size_done: 0,
        resumable: true,
        etag: None,
        last_modified: None,
        content_type: None,
        referer: None,
        user_agent: None,
        connections: 1,
        created_at: Utc::now(),
        error_msg: None,
    };

    state
        .store
        .insert_download(&make_rec(
            id_disabled,
            "paused_q.bin",
            "Programs",
            DownloadState::Queued,
        ))
        .unwrap();
    state
        .store
        .insert_download(&make_rec(
            id_cat_active,
            "active.mp4",
            "Video",
            DownloadState::Downloading,
        ))
        .unwrap();
    state
        .store
        .insert_download(&make_rec(
            id_cat_queued,
            "queued.mp4",
            "Video",
            DownloadState::Queued,
        ))
        .unwrap();
    state.tasks.lock().unwrap().insert(
        id_cat_active.to_string(),
        ActiveTaskHandle {
            cancelled: Arc::new(AtomicBool::new(false)),
            telemetry: Arc::new(Mutex::new(None)),
        },
    );

    let queues = serde_json::json!([{
        "id": "nightly",
        "name": "Nightly",
        "maxConcurrent": 2,
        "maxSpeedBps": null,
        "taskIds": [id_disabled.to_string()],
        "enabled": false,
        "schedule": { "enabled": false, "startHhmm": "00:00", "endHhmm": "23:59", "daysOfWeek": [] },
        "postAction": "sleep"
    }]);
    state
        .store
        .set_setting("edm_queues", &queues.to_string())
        .unwrap();

    let policies = serde_json::json!([{
        "category": "Video",
        "maxConcurrent": 1,
        "maxSpeedBps": 500000,
        "saveDir": null
    }]);
    state
        .store
        .set_setting("routing_category_policies", &policies.to_string())
        .unwrap();

    try_start_next_queued(&state);

    // Neither task should start: nightly queue is disabled and Video category cap (1) is full.
    assert_eq!(
        state
            .store
            .get_download(id_disabled)
            .unwrap()
            .unwrap()
            .state,
        DownloadState::Queued
    );
    assert_eq!(
        state
            .store
            .get_download(id_cat_queued)
            .unwrap()
            .unwrap()
            .state,
        DownloadState::Queued
    );

    let _ = std::fs::remove_dir_all(&temp_dir);
}
