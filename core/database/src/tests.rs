use super::*;

#[test]
fn test_store_creation_and_migration() {
    let store = Store::open_in_memory().expect("failed to open in memory store");
    let id = Uuid::new_v4();
    let record = DownloadRecord {
        id,
        url: "https://example.com/file.iso".into(),
        final_url: None,
        filename: "file.iso".into(),
        save_dir: "C:\\Downloads".into(),
        category: "Programs".into(),
        state: DownloadState::Created,
        size_total: Some(1048576),
        size_done: 0,
        resumable: true,
        etag: Some("\"etag123\"".into()),
        last_modified: None,
        content_type: Some("application/octet-stream".into()),
        referer: None,
        user_agent: None,
        connections: 8,
        created_at: Utc::now(),
        error_msg: None,
    };

    store
        .insert_download(&record)
        .expect("insert download failed");
    store
        .update_download_state(id, DownloadState::Downloading, None)
        .expect("state update failed");

    // History test
    store
        .add_to_history(&record, Utc::now())
        .expect("add history failed");
    let hist = store.list_history(None, None).expect("list history failed");
    assert_eq!(hist.len(), 1);
    assert_eq!(hist[0].filename, "file.iso");

    let csv = store.export_history_csv().expect("export csv failed");
    assert!(csv.contains("file.iso"));

    // Queue test
    let queues = store.list_queues().expect("list queues failed");
    assert!(queues.iter().any(|q| q.id == "default"));

    let custom_q = QueueRecord {
        id: "work".into(),
        name: "Work Queue".into(),
        max_concurrent: 2,
        speed_limit_bytes_per_sec: Some(2_000_000),
        schedule_start: Some("09:00".into()),
        schedule_stop: Some("18:00".into()),
        schedule_days: Some("Mon,Tue,Wed,Thu,Fri".into()),
        post_action: "none".into(),
    };
    store.upsert_queue(&custom_q).expect("upsert queue failed");
    let updated_queues = store.list_queues().expect("list queues failed");
    assert_eq!(updated_queues.len(), 2);

    // Encrypted cookies test
    store
        .save_encrypted_cookies(id, b"encrypted_blob")
        .expect("save cookies failed");
    let loaded_blob = store.get_encrypted_cookies(id).expect("get cookies failed");
    assert_eq!(loaded_blob, Some(b"encrypted_blob".to_vec()));
    store
        .purge_encrypted_cookies(id)
        .expect("purge cookies failed");
    assert_eq!(
        store.get_encrypted_cookies(id).expect("get cookies failed"),
        None
    );

    // Duplicate test
    let dup = store
        .find_duplicate("https://example.com/file.iso", "other.iso", None)
        .expect("find dup failed");
    assert!(dup.is_some());
}

#[test]
fn test_open_sets_user_version_and_backs_up_unversioned_db() {
    let dir = std::env::temp_dir().join(format!("edm_store_mig_{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("store.db");
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE legacy_note (k TEXT PRIMARY KEY); INSERT INTO legacy_note VALUES ('ok');",
        )
        .unwrap();
    }

    let store = Store::open(&db_path).expect("migrate legacy db");
    let ver: i64 = store
        .lock_conn()
        .unwrap()
        .query_row("PRAGMA user_version;", [], |r| r.get(0))
        .unwrap();
    assert_eq!(ver, SCHEMA_VERSION);
    let backup = db_path.with_extension(format!("pre-v{}.bak", SCHEMA_VERSION));
    assert!(
        backup.exists(),
        "expected pre-migration backup {:?}",
        backup
    );

    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_list_history_escapes_like_wildcards() {
    let store = Store::open_in_memory().expect("failed to open in memory store");
    let make_rec = |name: &str| DownloadRecord {
        id: Uuid::new_v4(),
        url: format!("https://example.com/{}", name),
        final_url: None,
        filename: name.into(),
        save_dir: "C:\\Downloads".into(),
        category: "Programs".into(),
        state: DownloadState::Completed,
        size_total: Some(100),
        size_done: 100,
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

    store
        .add_to_history(&make_rec("100%_real.zip"), Utc::now())
        .unwrap();
    store
        .add_to_history(&make_rec("1000xreal.zip"), Utc::now())
        .unwrap();

    let matched = store.list_history(None, Some("100%_")).unwrap();
    assert_eq!(matched.len(), 1);
    assert_eq!(matched[0].filename, "100%_real.zip");
}

#[test]
fn test_pause_stale_downloading_tasks_and_validators() {
    let store = Store::open_in_memory().expect("failed to open in memory store");
    let make_rec = |state: DownloadState, etag: Option<&str>| DownloadRecord {
        id: Uuid::new_v4(),
        url: "https://example.com/file.bin".into(),
        final_url: None,
        filename: "file.bin".into(),
        save_dir: "C:\\Downloads".into(),
        category: "General".into(),
        state,
        size_total: Some(1024),
        size_done: 256,
        resumable: true,
        etag: etag.map(str::to_string),
        last_modified: None,
        content_type: None,
        referer: None,
        user_agent: None,
        connections: 4,
        created_at: Utc::now(),
        error_msg: None,
    };

    let dl1 = make_rec(DownloadState::Downloading, Some("\"e1\""));
    let dl2 = make_rec(DownloadState::Downloading, None);
    let dl_done = make_rec(DownloadState::Completed, Some("\"e2\""));
    store.insert_download(&dl1).unwrap();
    store.insert_download(&dl2).unwrap();
    store.insert_download(&dl_done).unwrap();

    let paused_count = store.pause_stale_downloading_tasks().unwrap();
    assert_eq!(paused_count, 2);

    let all = store.list_all_downloads().unwrap();
    for rec in &all {
        if rec.id == dl1.id || rec.id == dl2.id {
            assert_eq!(rec.state, DownloadState::Paused);
            assert_eq!(
                rec.error_msg.as_deref(),
                Some("Interrupted (power/app closed) — ready to resume")
            );
        } else if rec.id == dl_done.id {
            assert_eq!(rec.state, DownloadState::Completed);
            assert_eq!(rec.error_msg, None);
        }
    }

    // Validator update and segment deletion
    store
        .save_segment_positions(&[SegmentRecord {
            download_id: dl1.id,
            idx: 0,
            start: 0,
            end: 1023,
            pos: 256,
            state: "paused".into(),
            retries: 0,
        }])
        .unwrap();
    assert_eq!(store.get_segments(dl1.id).unwrap().len(), 1);

    store
        .update_download_validators(
            dl1.id,
            Some("\"e1-new\""),
            Some("Wed, 21 Oct 2015 07:28:00 GMT"),
            Some(2048),
        )
        .unwrap();
    let updated = store
        .list_all_downloads()
        .unwrap()
        .into_iter()
        .find(|r| r.id == dl1.id)
        .unwrap();
    assert_eq!(updated.etag.as_deref(), Some("\"e1-new\""));
    assert_eq!(
        updated.last_modified.as_deref(),
        Some("Wed, 21 Oct 2015 07:28:00 GMT")
    );
    assert_eq!(updated.size_total, Some(2048));

    store.delete_segments(dl1.id).unwrap();
    assert!(store.get_segments(dl1.id).unwrap().is_empty());
}

#[test]
fn test_save_segment_positions_updates_bounds_and_prunes_stale_indices() {
    let store = Store::open_in_memory().expect("failed to open in memory store");
    let id = Uuid::new_v4();
    let record = DownloadRecord {
        id,
        url: "https://example.com/archive.bin".into(),
        final_url: None,
        filename: "archive.bin".into(),
        save_dir: "C:\\Downloads".into(),
        category: "General".into(),
        state: DownloadState::Downloading,
        size_total: Some(1000),
        size_done: 0,
        resumable: true,
        etag: None,
        last_modified: None,
        content_type: None,
        referer: None,
        user_agent: None,
        connections: 3,
        created_at: Utc::now(),
        error_msg: None,
    };
    store.insert_download(&record).unwrap();

    // Initial 3 segments
    store
        .save_segment_positions(&[
            SegmentRecord {
                download_id: id,
                idx: 0,
                start: 0,
                end: 299,
                pos: 100,
                state: "downloading".into(),
                retries: 0,
            },
            SegmentRecord {
                download_id: id,
                idx: 1,
                start: 300,
                end: 599,
                pos: 400,
                state: "downloading".into(),
                retries: 1,
            },
            SegmentRecord {
                download_id: id,
                idx: 2,
                start: 600,
                end: 999,
                pos: 700,
                state: "downloading".into(),
                retries: 0,
            },
        ])
        .unwrap();

    // Consolidated into 2 segments with updated start/end/pos
    store
        .save_segment_positions(&[
            SegmentRecord {
                download_id: id,
                idx: 0,
                start: 0,
                end: 499,
                pos: 500,
                state: "completed".into(),
                retries: 0,
            },
            SegmentRecord {
                download_id: id,
                idx: 1,
                start: 500,
                end: 999,
                pos: 750,
                state: "paused".into(),
                retries: 2,
            },
        ])
        .unwrap();

    let segs = store.get_segments(id).unwrap();
    assert_eq!(segs.len(), 2);
    assert_eq!((segs[0].start, segs[0].end, segs[0].pos), (0, 499, 500));
    assert_eq!(
        (segs[1].start, segs[1].end, segs[1].pos, segs[1].retries),
        (500, 999, 750, 2)
    );
}

#[test]
fn test_completed_at_and_telemetry_snapshot_persist_across_reopen() {
    let temp_dir = std::env::temp_dir().join(format!("edm_db_telem_{}", Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let db_path = temp_dir.join("test.db");
    let id = Uuid::new_v4();

    let first_completed_at = {
        let store = Store::open(&db_path).unwrap();
        let rec = DownloadRecord {
            id,
            url: "https://example.com/file.bin".into(),
            final_url: None,
            filename: "file.bin".into(),
            save_dir: "C:\\Downloads".into(),
            category: "General".into(),
            state: DownloadState::Downloading,
            size_total: Some(2048),
            size_done: 1024,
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
        store.insert_download(&rec).unwrap();
        assert!(store.get_completed_at(id).unwrap().is_none());

        let snap = PersistedDownloadTelemetry {
            elapsed_seconds: 42,
            peak_speed_bps: 15_000_000,
            speed_history: vec![5_000_000, 12_000_000, 15_000_000],
            upload_history: vec![0, 100, 50],
            uploaded_bytes: 150,
        };
        store.set_download_telemetry_snapshot(id, &snap).unwrap();
        store
            .update_download_state(id, DownloadState::Completed, None)
            .unwrap();
        let ts1 = store
            .get_completed_at(id)
            .unwrap()
            .expect("completed_at set");

        std::thread::sleep(std::time::Duration::from_millis(20));
        store
            .update_download_state(id, DownloadState::Completed, None)
            .unwrap();
        let ts2 = store.get_completed_at(id).unwrap().unwrap();
        assert_eq!(ts1, ts2, "completed_at must not drift on repeated updates");
        ts1
    };

    // Reopen database from disk to verify persistence across app restart.
    let reopened = Store::open(&db_path).unwrap();
    assert_eq!(
        reopened.get_completed_at(id).unwrap(),
        Some(first_completed_at)
    );
    let loaded = reopened
        .get_download_telemetry_snapshot(id)
        .unwrap()
        .expect("snapshot persisted");
    assert_eq!(loaded.elapsed_seconds, 42);
    assert_eq!(loaded.peak_speed_bps, 15_000_000);
    assert_eq!(
        loaded.speed_history,
        vec![5_000_000, 12_000_000, 15_000_000]
    );
    assert_eq!(loaded.upload_history, vec![0, 100, 50]);
    assert_eq!(loaded.uploaded_bytes, 150);

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_get_download_and_requeue_download() {
    let store = Store::open_in_memory().expect("failed to open in memory store");
    let id = Uuid::new_v4();
    let missing_id = Uuid::new_v4();
    assert!(store.get_download(missing_id).unwrap().is_none());

    let record = DownloadRecord {
        id,
        url: "https://example.com/pkg.tar.gz".into(),
        final_url: Some("https://cdn.example.com/pkg.tar.gz".into()),
        filename: "pkg.tar.gz".into(),
        save_dir: "C:\\Downloads".into(),
        category: "Compressed".into(),
        state: DownloadState::Failed,
        size_total: Some(4096),
        size_done: 512,
        resumable: true,
        etag: Some("\"etag-v1\"".into()),
        last_modified: None,
        content_type: Some("application/gzip".into()),
        referer: Some("https://example.com/".into()),
        user_agent: Some("EDM".into()),
        connections: 6,
        created_at: Utc::now(),
        error_msg: Some("network error".into()),
    };
    store.insert_download(&record).unwrap();
    store
        .update_download_state(id, DownloadState::Failed, Some("network error"))
        .unwrap();

    let fetched = store.get_download(id).unwrap().expect("record found");
    assert_eq!(fetched.id, id);
    assert_eq!(fetched.filename, "pkg.tar.gz");
    assert_eq!(fetched.state, DownloadState::Failed);
    assert_eq!(fetched.connections, 6);
    assert_eq!(fetched.error_msg.as_deref(), Some("network error"));

    store.requeue_download(id).unwrap();
    let requeued = store.get_download(id).unwrap().expect("record found");
    assert_eq!(requeued.state, DownloadState::Queued);
    assert_eq!(requeued.connections, 0);
    assert_eq!(requeued.error_msg, None);
}
