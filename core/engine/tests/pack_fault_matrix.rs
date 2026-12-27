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
        c.args(["-c", "i=0; while [ $i -lt 160 ]; do printf '%1024s\\n' '' >&2; i=$((i+1)); done"]);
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
    assert!(drained_bytes >= 128 * 1024, "expected >=128 KiB drained, got {drained_bytes}");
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
        assert!(ov.validate().is_err(), "Expected '{bad_url}' to be rejected");
    }

    let crlf_hdr = RequestOverride {
        url: None,
        headers: vec![("Referer".into(), "https://example.com\r\nX-Evil: 1".into())],
        proxy_url: None,
    };
    assert!(crlf_hdr.validate().is_err());
}
