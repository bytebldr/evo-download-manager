use std::process::Stdio;
use std::time::{Duration, Instant};

use edm_core::routing::RequestOverride;
use edm_core::sanitizer::Sanitizer;
use edm_core::security::is_safe_to_open_directly;

#[tokio::test]
async fn noisy_stderr_drain_does_not_deadlock() {
    // Emit >128 KiB to stderr (exceeds default 64 KiB OS pipe buffer) and verify concurrent drain exits fast.
    #[cfg(windows)]
    let mut cmd = {
        let mut c = tokio::process::Command::new("powershell");
        c.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "$line = 'X' * 1024; 1..160 | ForEach-Object { [Console]::Error.WriteLine($line) }",
        ]);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = tokio::process::Command::new("sh");
        c.args([
            "-c",
            "i=0; while [ $i -lt 160 ]; do printf '%1024s\\n' '' >&2; i=$((i+1)); done",
        ]);
        c
    };

    cmd.stdout(Stdio::null()).stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("spawn noisy stderr stub");
    let stderr = child.stderr.take().unwrap();
    let drain = tokio::spawn(async move {
        use tokio::io::AsyncReadExt;
        let mut r = stderr;
        let mut buf = [0u8; 4096];
        let mut total = 0usize;
        while let Ok(n) = r.read(&mut buf).await {
            if n == 0 {
                break;
            }
            total += n;
        }
        total
    });

    let t0 = Instant::now();
    let status = tokio::time::timeout(Duration::from_secs(10), child.wait())
        .await
        .expect("timed out — stderr pipe likely deadlocked")
        .expect("wait failed");
    let drained_bytes = drain.await.unwrap();
    assert!(status.success());
    assert!(
        drained_bytes >= 128 * 1024,
        "expected >=128 KiB drained, got {drained_bytes}"
    );
    println!(
        "[diag] noisy_stderr_drain bytes={drained_bytes} elapsed_ms={}",
        t0.elapsed().as_millis()
    );
}

#[test]
fn sanitizer_and_safe_open_block_traversal_and_executables() {
    let cleaned = Sanitizer::sanitize_filename("../../evil:payload?.exe");
    assert!(!cleaned.contains(".."));
    assert!(!cleaned.contains('/'));
    assert!(!cleaned.contains('\\'));
    assert!(!is_safe_to_open_directly(&cleaned));
    assert!(!is_safe_to_open_directly("invoice.pdf.exe"));
    assert!(!is_safe_to_open_directly("script.ps1"));
    assert!(!is_safe_to_open_directly("page.svg"));
    assert!(is_safe_to_open_directly("movie.mp4"));
    assert!(is_safe_to_open_directly("archive.zip"));
}

#[test]
fn request_override_blocks_crlf_and_ssrf_matrix() {
    for bad_url in [
        "http://127.0.0.1:8080/x",
        "http://localhost/x",
        "http://169.254.169.254/latest/meta-data",
        "http://100.64.0.1/x",
        "file:///etc/passwd",
        "https://example.com/\r\nX-Injected: 1",
    ] {
        let ov = RequestOverride {
            url: Some(bad_url.into()),
            headers: vec![],
            proxy_url: None,
        };
        assert!(
            ov.validate().is_err(),
            "Expected '{bad_url}' to be rejected"
        );
    }

    let crlf_hdr = RequestOverride {
        url: None,
        headers: vec![("Referer".into(), "https://example.com\r\nX-Evil: 1".into())],
        proxy_url: None,
    };
    assert!(crlf_hdr.validate().is_err());
}

#[tokio::test]
async fn ed2k_returns_unsupported_error_with_current_version() {
    use edm_core::adaptive::{AdaptiveDownloadTask, AdaptiveEngine};
    use edm_core::packs::PackExecutor;
    use edm_store::Store;

    let dir = tempfile::tempdir().unwrap();
    let store = Store::open_in_memory().unwrap();
    let engine = std::sync::Arc::new(AdaptiveEngine::new(store));
    let task = AdaptiveDownloadTask {
        url: "ed2k://|file|sample.bin|1024|0123456789ABCDEF0123456789ABCDEF|/".into(),
        filename: "sample.bin".into(),
        save_dir: dir.path().to_path_buf(),
        ..Default::default()
    };
    let err = PackExecutor::execute(task, engine, reqwest::Client::new(), None)
        .await
        .expect_err("ed2k must return unsupported error");
    assert!(
        err.contains(env!("CARGO_PKG_VERSION")),
        "expected current version in ed2k error, got: {err}"
    );
}

#[tokio::test]
async fn m3u8_rejects_oversized_key_and_dash_rejects_bad_xml() {
    use axum::{body::Body, http::StatusCode, response::Response, routing::get, Router};
    use edm_core::adaptive::{AdaptiveDownloadTask, AdaptiveEngine};
    use edm_core::packs::{dash::parse_mpd, PackExecutor};
    use edm_store::Store;
    use tokio::net::TcpListener;

    assert!(parse_mpd("<not-mpd/>", "https://example.com/a.mpd").is_err());

    let app = Router::new()
        .route(
            "/list.m3u8",
            get(|headers: axum::http::HeaderMap| async move {
                let host = headers
                    .get(axum::http::header::HOST)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("127.0.0.1");
                let body = format!(
                    "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-KEY:METHOD=AES-128,URI=\"http://{host}/huge.key?tok=SECRET_KEY_TOK\"\n#EXTINF:1.0,\nhttp://{host}/seg.ts\n#EXT-X-ENDLIST\n"
                );
                Response::builder()
                    .status(StatusCode::OK)
                    .body(Body::from(body))
                    .unwrap()
            }),
        )
        .route(
            "/huge.key",
            get(|| async { (StatusCode::OK, vec![0xAAu8; 4096]) }),
        )
        .route(
            "/seg.ts",
            get(|| async { (StatusCode::OK, vec![0x47u8; 1024]) }),
        );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dir = tempfile::tempdir().unwrap();
    let store = Store::open_in_memory().unwrap();
    let engine = std::sync::Arc::new(AdaptiveEngine::new(store).with_allow_loopback(true));
    let task = AdaptiveDownloadTask {
        url: format!("http://{addr}/list.m3u8"),
        filename: "../../evil.ts".into(),
        save_dir: dir.path().to_path_buf(),
        ..Default::default()
    };
    let err = PackExecutor::execute(task, engine, reqwest::Client::new(), None)
        .await
        .expect_err("expected oversized AES key or SSRF rejection");
    assert!(
        !err.contains("SECRET_KEY_TOK"),
        "key URL query leaked: {err}"
    );
    assert!(!dir.path().join("../../evil.ts").exists());
}

#[tokio::test]
async fn bittorrent_rejects_bad_bencode_and_traversal_entries() {
    use edm_core::packs::BitTorrentPack;

    let dir = tempfile::tempdir().unwrap();
    let html_torrent = dir.path().join("fake.torrent");
    std::fs::write(&html_torrent, b"<html>login page</html>").unwrap();
    assert!(
        BitTorrentPack::inspect_torrent(&html_torrent.to_string_lossy(), dir.path())
            .await
            .is_err()
    );

    // Minimal bencoded multi-file torrent containing path traversal ["..", "evil.exe"]
    let traversal_torrent = dir.path().join("traversal.torrent");
    let pieces = [0u8; 20];
    let mut bencode = Vec::new();
    bencode.extend_from_slice(
        b"d4:infod5:filesld6:lengthi10e4:pathl2:..8:evil.exeeee4:name4:test12:piece lengthi16384e6:pieces20:",
    );
    bencode.extend_from_slice(&pieces);
    bencode.extend_from_slice(b"ee");
    std::fs::write(&traversal_torrent, &bencode).unwrap();

    if let Ok(info) =
        BitTorrentPack::inspect_torrent(&traversal_torrent.to_string_lossy(), dir.path()).await
    {
        for f in &info.files {
            assert!(
                !f.path.split(['/', '\\']).any(|seg| seg == ".."),
                "torrent inspection exposed traversal path: {}",
                f.path
            );
        }
    }
}
