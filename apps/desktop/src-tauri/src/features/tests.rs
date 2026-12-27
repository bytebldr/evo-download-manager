    use super::*;
    use chrono::{Local, TimeZone};
    use edm_store::QueueRecord;

    #[test]
    fn test_queue_schedule_normal_window() {
        let q = QueueRecord {
            id: "work".into(),
            name: "Work".into(),
            max_concurrent: 3,
            speed_limit_bytes_per_sec: None,
            schedule_start: Some("09:00".into()),
            schedule_stop: Some("17:00".into()),
            schedule_days: Some("Mon,Tue,Wed,Thu,Fri".into()),
            post_action: "none".into(),
        };

        // Monday 12:00
        let mon_noon = Local.with_ymd_and_hms(2026, 11, 2, 12, 0, 0).unwrap();
        assert!(is_queue_active_at_time(&q, mon_noon));

        // Monday 20:00 (outside window)
        let mon_night = Local.with_ymd_and_hms(2026, 11, 2, 20, 0, 0).unwrap();
        assert!(!is_queue_active_at_time(&q, mon_night));

        // Sunday 12:00 (wrong day)
        let sun_noon = Local.with_ymd_and_hms(2026, 11, 1, 12, 0, 0).unwrap();
        assert!(!is_queue_active_at_time(&q, sun_noon));
    }

    #[test]
    fn test_queue_schedule_cross_midnight() {
        let q = QueueRecord {
            id: "night".into(),
            name: "Nightly".into(),
            max_concurrent: 5,
            speed_limit_bytes_per_sec: None,
            schedule_start: Some("22:00".into()),
            schedule_stop: Some("06:00".into()),
            schedule_days: None,
            post_action: "sleep".into(),
        };

        // 23:30 (active)
        let late_night = Local.with_ymd_and_hms(2026, 11, 2, 23, 30, 0).unwrap();
        assert!(is_queue_active_at_time(&q, late_night));

        // 03:00 (active next morning)
        let early_morn = Local.with_ymd_and_hms(2026, 11, 3, 3, 0, 0).unwrap();
        assert!(is_queue_active_at_time(&q, early_morn));

        // 12:00 noon (inactive)
        let noon = Local.with_ymd_and_hms(2026, 11, 3, 12, 0, 0).unwrap();
        assert!(!is_queue_active_at_time(&q, noon));
    }

    #[test]
    fn test_file_checksum_verification() {
        let temp_dir = std::env::temp_dir();
        let test_file = temp_dir.join("edm_checksum_test.txt");
        let content = b"EDM Download Manager Safe Checksum Test 123";
        std::fs::write(&test_file, content).unwrap();

        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(content);
        let expected_sha256 = hex::encode(hasher.finalize());

        let res = verify_file_checksum(&test_file, &expected_sha256, "sha256").unwrap();
        assert!(res.verified);
        assert_eq!(res.actual_hash, expected_sha256);

        let bad_res =
            verify_file_checksum(&test_file, "00000000000000000000000000000000", "sha256").unwrap();
        assert!(!bad_res.verified);

        let _ = std::fs::remove_file(&test_file);
    }

    #[test]
    fn test_power_countdown_lifecycle() {
        let ctrl = PowerCountdownController::new();
        assert!(!ctrl.status().active);
        ctrl.cancel();
        assert_eq!(ctrl.status().seconds_remaining, 0);
    }
