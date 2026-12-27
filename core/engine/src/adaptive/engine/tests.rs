    use super::helpers::{build_checkpoint_segments, redact_headers};
    use super::*;
    use super::helpers::should_invalidate_resume;
    use crate::adaptive::range_set::RangeSet;
    use crate::adaptive::scheduler::WorkScheduler;
    use chrono::Utc;
    use edm_ipc::DownloadState;
    use edm_store::DownloadRecord;

    fn sample_record(
        etag: Option<&str>,
        last_modified: Option<&str>,
        size_total: Option<u64>,
    ) -> DownloadRecord {
        DownloadRecord {
            id: Uuid::new_v4(),
            url: "https://example.com/archive.bin".into(),
            final_url: None,
            filename: "archive.bin".into(),
            save_dir: "C:\\Downloads".into(),
            category: "General".into(),
            state: DownloadState::Paused,
            size_total,
            size_done: 512,
            resumable: true,
            etag: etag.map(str::to_string),
            last_modified: last_modified.map(str::to_string),
            content_type: None,
            referer: None,
            user_agent: None,
            connections: 4,
            created_at: Utc::now(),
            error_msg: None,
        }
    }

    #[test]
    fn test_should_invalidate_resume_on_validator_mismatch_or_missing_file() {
        let rec = sample_record(
            Some("\"abc123\""),
            Some("Wed, 21 Oct 2015 07:28:00 GMT"),
            Some(1024),
        );

        assert!(!should_invalidate_resume(
            &rec,
            Some("W/\"abc123\""),
            Some("Wed, 21 Oct 2015 07:28:00 GMT"),
            Some(1024),
            true,
        ));

        assert!(should_invalidate_resume(
            &rec,
            Some("\"abc123\""),
            Some("Wed, 21 Oct 2015 07:28:00 GMT"),
            Some(1024),
            false,
        ));

        assert!(should_invalidate_resume(
            &rec,
            Some("\"def456\""),
            Some("Wed, 21 Oct 2015 07:28:00 GMT"),
            Some(1024),
            true,
        ));

        assert!(should_invalidate_resume(
            &rec,
            Some("\"abc123\""),
            Some("Thu, 22 Oct 2015 07:28:00 GMT"),
            Some(1024),
            true,
        ));

        assert!(should_invalidate_resume(
            &rec,
            Some("\"abc123\""),
            Some("Wed, 21 Oct 2015 07:28:00 GMT"),
            Some(2048),
            true,
        ));

        let rec_no_etag = sample_record(None, None, Some(1024));
        // Fail closed when no comparable validator exists on the saved record.
        assert!(should_invalidate_resume(
            &rec_no_etag,
            Some("\"new-etag\""),
            Some("Wed, 21 Oct 2015 07:28:00 GMT"),
            Some(1024),
            true,
        ));
    }

    #[test]
    fn test_is_unexpected_html_response() {
        assert!(is_unexpected_html_response(
            "https://example.com/archive.zip",
            "archive.zip",
            Some("text/html; charset=utf-8")
        ));
        assert!(is_unexpected_html_response(
            "https://example.com/installer.exe?token=abc",
            "download.bin",
            Some("text/html")
        ));
        assert!(!is_unexpected_html_response(
            "https://example.com/index.html",
            "index.html",
            Some("text/html; charset=utf-8")
        ));
        assert!(!is_unexpected_html_response(
            "https://example.com/archive.zip",
            "archive.zip",
            Some("application/zip")
        ));
    }

    #[test]
    fn test_redact_headers_hides_secrets() {
        let mut h = HashMap::new();
        h.insert("Set-Cookie".to_string(), "session=secret123".to_string());
        h.insert("Authorization".to_string(), "Bearer tok".to_string());
        h.insert(
            "Content-Type".to_string(),
            "application/octet-stream".to_string(),
        );
        let r = redact_headers(&h);
        assert_eq!(r.get("Set-Cookie"), Some(&"[REDACTED]"));
        assert_eq!(r.get("Authorization"), Some(&"[REDACTED]"));
        assert_eq!(r.get("Content-Type"), Some(&"application/octet-stream"));
    }

    #[test]
    fn test_build_checkpoint_segments_preserves_completed_and_active_ranges() {
        use super::super::worker::AdaptiveWorker;

        let id = Uuid::new_v4();
        let mut rs = RangeSet::new();
        rs.add(0, 999);
        rs.add(2000, 2499);

        let mut sched = WorkScheduler::new(512, Duration::from_secs(5), 3);
        let w1 = Arc::new(AdaptiveWorker::new(
            1,
            "http://localhost/file".into(),
            2000,
            2999,
            2500,
            None,
            None,
            None,
            None,
        ));
        let w_hedged = Arc::new(
            AdaptiveWorker::new(
                2,
                "http://localhost/file".into(),
                2500,
                2999,
                2500,
                None,
                None,
                None,
                None,
            )
            .with_hedged(true),
        );
        sched.workers.push(w1);
        sched.workers.push(w_hedged);

        let segs = build_checkpoint_segments(id, &rs, &sched, Some(4000), true);
        // Sequential idx 0..=3: [0..999] completed, [2000..2499] completed, [2500..2999] paused, [1000..1999] & [3000..3999] gaps
        assert_eq!(segs.len(), 5);
        for (i, seg) in segs.iter().enumerate() {
            assert_eq!(seg.idx, i as u32);
        }
        assert_eq!((segs[0].start, segs[0].end, segs[0].pos), (0, 999, 1000));
        assert_eq!(
            (segs[1].start, segs[1].end, segs[1].pos),
            (2000, 2499, 2500)
        );
        assert_eq!(
            (segs[2].start, segs[2].end, segs[2].pos),
            (2500, 2999, 2500)
        );
        assert_eq!(
            (segs[3].start, segs[3].end, segs[3].pos),
            (1000, 1999, 1000)
        );
        assert_eq!(
            (segs[4].start, segs[4].end, segs[4].pos),
            (3000, 3999, 3000)
        );
    }
