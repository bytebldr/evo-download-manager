mod common;

use common::{start_test_server, TestServerConfig};
use edm_core::adaptive::{AdaptiveConfig, AdaptiveDownloadTask, AdaptiveEngine};
use edm_core::reliability::{
    check_duplicate_download, run_preflight_checks, DiskKind, NetworkStateMonitor, RefreshPolicy,
};
use edm_store::Store;
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;
use uuid::Uuid;

#[test]
fn test_preflight_insufficient_disk_space_and_path_limit() {
    let tmp = TempDir::new().unwrap();
    let err = run_preflight_checks(tmp.path(), "huge.bin", Some(u64::MAX / 2))
        .expect_err("Should fail on insufficient disk space");
    assert!(
        err.to_lowercase().contains("space") || err.to_lowercase().contains("disk"),
        "Unexpected error: {}",
        err
    );

    #[cfg(windows)]
    {
        let long_name = format!("{}.bin", "a".repeat(260));
        let path_err = run_preflight_checks(tmp.path(), &long_name, Some(1024))
            .expect_err("Should fail on Windows 255-char path limit");
        assert!(path_err.contains("255"), "Unexpected error: {}", path_err);
    }

    let ok = run_preflight_checks(tmp.path(), "small.bin", Some(1024)).unwrap();
    assert!(matches!(
        ok.disk_kind,
        DiskKind::Ssd | DiskKind::Hdd | DiskKind::Unknown
    ));
}

#[test]
fn test_refresh_policy_caps_attempts() {
    let policy = RefreshPolicy::new(3);
    assert_eq!(policy.try_consume_attempt(), Some(1));
    assert_eq!(policy.try_consume_attempt(), Some(2));
    assert_eq!(policy.try_consume_attempt(), Some(3));
    assert_eq!(policy.try_consume_attempt(), None);
    assert_eq!(policy.attempts_used(), 3);
}

#[tokio::test]
async fn test_network_monitor_pause_and_resume() {
    let mon = NetworkStateMonitor::new(false);
    let cancelled = Arc::new(AtomicBool::new(false));
    let mon_clone = mon.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(80)).await;
        mon_clone.set_online(true);
    });
    assert!(mon.wait_until_online(&cancelled).await);
    assert!(mon.is_online());
}

#[tokio::test]
async fn test_crash_mid_write_resume_and_duplicate_detection() {
    let cfg = TestServerConfig {
        file_size: 8 * 1024 * 1024,
        per_connection_bps: Some(2 * 1024 * 1024),
        ..Default::default()
    };
    let (addr, srv) = start_test_server(cfg.clone()).await;
    let url = format!("http://{}/file.bin", addr);

    let tmp = TempDir::new().unwrap();
    let store = Store::open(&tmp.path().join("db.sqlite")).unwrap();
    let engine = AdaptiveEngine::new(store.clone()).with_allow_loopback(true);

    let id = Uuid::new_v4();
    let cancel1 = Arc::new(AtomicBool::new(false));
    let c_trig = cancel1.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(250)).await;
        c_trig.store(true, Ordering::Relaxed);
    });

    let task1 = AdaptiveDownloadTask {
        id,
        url: url.clone(),
        filename: "crash_resume.bin".into(),
        save_dir: tmp.path().to_path_buf(),
        config: AdaptiveConfig {
            initial_connections: 4,
            max_connections: 8,
            ..Default::default()
        },
        cancelled: cancel1,
        ..Default::default()
    };
    let res1 = engine.download(task1, None).await;
    assert!(res1.is_err(), "First run should be cancelled mid-download");

    // Resume same download ID
    let task2 = AdaptiveDownloadTask {
        id,
        url: url.clone(),
        filename: "crash_resume.bin".into(),
        save_dir: tmp.path().to_path_buf(),
        config: AdaptiveConfig {
            initial_connections: 4,
            max_connections: 8,
            ..Default::default()
        },
        cancelled: Arc::new(AtomicBool::new(false)),
        ..Default::default()
    };
    let final_path = engine
        .download(task2, None)
        .await
        .expect("Resumed download should succeed");
    assert_eq!(std::fs::metadata(&final_path).unwrap().len(), cfg.file_size);

    // Verify deterministic payload hash matches expected bytes
    let data = std::fs::read(&final_path).unwrap();
    let mut hasher = Sha256::new();
    hasher.update(&data);
    let got_hash = hex::encode(hasher.finalize());

    let chunk_size = 64 * 1024usize;
    let mut chunk = Vec::with_capacity(chunk_size);
    for i in 0..chunk_size {
        chunk.push(((i.wrapping_mul(31) ^ 0x5A) & 0xFF) as u8);
    }
    let mut exp_hasher = Sha256::new();
    let mut rem = cfg.file_size as usize;
    while rem > 0 {
        let take = rem.min(chunk_size);
        exp_hasher.update(&chunk[..take]);
        rem -= take;
    }
    let exp_hash = hex::encode(exp_hasher.finalize());
    assert_eq!(
        got_hash, exp_hash,
        "Resumed file hash must match server bytes"
    );

    // Duplicate detection check
    let dup = check_duplicate_download(&store, &url, Some(cfg.file_size));
    assert!(dup.is_duplicate_url);
    assert_eq!(dup.existing_download_id, Some(id));

    srv.abort();
}
