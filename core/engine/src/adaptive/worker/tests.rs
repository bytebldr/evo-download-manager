    use super::*;
use chrono::Utc;

    #[test]
    fn test_parse_content_range() {
        assert_eq!(
            parse_content_range("bytes 0-1048575/67108864"),
            Some((0, 1048575, Some(67108864)))
        );
        assert_eq!(
            parse_content_range("bytes 5242880-10485759/10485760"),
            Some((5242880, 10485759, Some(10485760)))
        );
        assert_eq!(
            parse_content_range("bytes 100-200/*"),
            Some((100, 200, None))
        );
        assert_eq!(parse_content_range("invalid-header"), None);
        assert_eq!(parse_content_range("bytes invalid/100"), None);
    }

    #[test]
    fn test_normalize_weak_and_strong_etags() {
        assert_eq!(normalize_etag("W/\"abc123\""), "abc123");
        assert_eq!(normalize_etag("w/\"abc123\""), "abc123");
        assert_eq!(normalize_etag("\"abc123\""), "abc123");
        assert_eq!(normalize_etag("  W/\"xyz\" "), "xyz");
    }

    #[test]
    fn test_parse_retry_after_int_and_http_date() {
        assert_eq!(parse_retry_after("15"), Some(Duration::from_secs(15)));
        assert_eq!(parse_retry_after("999"), Some(Duration::from_secs(120)));

        let future = (Utc::now() + chrono::Duration::seconds(42)).to_rfc2822();
        let parsed = parse_retry_after(&future).expect("rfc2822 future");
        assert!(parsed >= Duration::from_secs(38) && parsed <= Duration::from_secs(45));

        let far_future = (Utc::now() + chrono::Duration::seconds(500)).to_rfc2822();
        assert_eq!(
            parse_retry_after(&far_future),
            Some(Duration::from_secs(120))
        );

        let past = "Wed, 21 Oct 2015 07:28:00 GMT";
        assert_eq!(parse_retry_after(past), Some(Duration::from_secs(1)));
    }

    #[test]
    fn test_claim_write_window_prevents_steal_race_and_underflow() {
        let w = AdaptiveWorker::new(
            0,
            "http://localhost/file".into(),
            0,
            999,
            0,
            None,
            None,
            None,
            None,
        );
        assert!(w.claim_write_window(0).is_none());

        let (off, len, hit) = w.claim_write_window(400).unwrap();
        assert_eq!((off, len, hit), (0, 400, false));
        assert_eq!(w.pos.load(Ordering::SeqCst), 400);

        // Simulate steal shrinking end to 499 while worker asks for 300 bytes
        w.end.store(499, Ordering::SeqCst);
        let (off2, len2, hit2) = w.claim_write_window(300).unwrap();
        assert_eq!((off2, len2, hit2), (400, 100, true));
        assert_eq!(w.pos.load(Ordering::SeqCst), 500);
        assert!(w.claim_write_window(10).is_none());
    }
