use clap::{ArgAction, Parser, Subcommand};
use edm_core::adaptive::{AdaptiveConfig, AdaptiveDownloadTask, AdaptiveEngine, AdaptiveTelemetry};
use edm_core::security::SafeDnsResolver;
use edm_core::{PackExecutor, Probe, TokenBucketLimiter};
use edm_ipc::{is_private_or_loopback_host, sanitize_filename};
use edm_store::Store;
use reqwest::Client;
use std::io::{stdout, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tracing::Level;
use tracing_subscriber::FmtSubscriber;
use uuid::Uuid;

#[derive(Parser, Debug)]
#[command(author, version, about = "EDM Headless CLI")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Probe a remote URL and inspect server headers/capabilities
    Probe {
        url: String,
        #[arg(long)]
        cookie: Vec<String>,
        #[arg(short = 'H', long = "header")]
        headers: Vec<String>,
        #[arg(long)]
        referer: Option<String>,
        #[arg(long)]
        user_agent: Option<String>,
        #[arg(long)]
        proxy: Option<String>,
    },
    /// Download a file using the adaptive engine and protocol packs
    Download {
        url: String,
        #[arg(short, long, default_value = ".")]
        output_dir: PathBuf,
        #[arg(short, long)]
        filename: Option<String>,
        #[arg(short, long, default_value_t = 8)]
        connections: u32,
        #[arg(long, action = ArgAction::SetTrue, conflicts_with = "no_adaptive")]
        adaptive: bool,
        #[arg(long = "no-adaptive", action = ArgAction::SetTrue)]
        no_adaptive: bool,
        #[arg(long)]
        cookie: Vec<String>,
        #[arg(short = 'H', long = "header")]
        headers: Vec<String>,
        #[arg(long)]
        referer: Option<String>,
        #[arg(long)]
        user_agent: Option<String>,
        #[arg(long)]
        proxy: Option<String>,
        /// Maximum download speed in bytes/sec (supports K, M, G suffixes)
        #[arg(long)]
        limit_rate: Option<String>,
    },
    /// Compare two files and report sizes, SHA-256 hashes, and differing byte ranges
    Verify {
        file_a: PathBuf,
        file_b: PathBuf,
        #[arg(short, long)]
        chunk_size: Option<u64>,
    },
}

#[derive(Debug, Default, PartialEq, Eq)]
struct RequestHeaders {
    cookies: Option<String>,
    referer: Option<String>,
    user_agent: Option<String>,
    extra_headers: Vec<(String, String)>,
}

fn cli_store_path() -> PathBuf {
    let base = {
        #[cfg(windows)]
        {
            std::env::var("LOCALAPPDATA")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .map(|d| PathBuf::from(d).join("EDM"))
                .unwrap_or_else(|| std::env::temp_dir().join("EDM"))
        }
        #[cfg(target_os = "macos")]
        {
            std::env::var("HOME")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .map(|h| {
                    PathBuf::from(h)
                        .join("Library")
                        .join("Application Support")
                        .join("EDM")
                })
                .unwrap_or_else(|| std::env::temp_dir().join("edm"))
        }
        #[cfg(all(not(windows), not(target_os = "macos")))]
        {
            std::env::var("XDG_DATA_HOME")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .map(|d| PathBuf::from(d).join("edm"))
                .or_else(|| {
                    std::env::var("HOME")
                        .ok()
                        .filter(|s| !s.trim().is_empty())
                        .map(|h| PathBuf::from(h).join(".local").join("share").join("edm"))
                })
                .unwrap_or_else(|| std::env::temp_dir().join("edm"))
        }
    };
    let _ = std::fs::create_dir_all(&base);
    base.join("cli-store.db")
}

fn build_safe_client(proxy_url: Option<&str>) -> Result<Client, Box<dyn std::error::Error>> {
    let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 10 {
            return attempt.error("Too many redirects");
        }
        let next = attempt.url();
        if !matches!(next.scheme(), "http" | "https") {
            return attempt.error("Blocked redirect to non-HTTP scheme");
        }
        if let Some(prev) = attempt.previous().last() {
            if prev.scheme() == "https" && next.scheme() == "http" {
                return attempt.error("Blocked HTTPS-to-HTTP downgrade redirect");
            }
        }
        if let Some(host) = next.host_str() {
            if is_private_or_loopback_host(host) {
                return attempt.error("Blocked redirect to private or loopback host");
            }
        }
        attempt.follow()
    });

    let mut builder = Client::builder()
        .dns_resolver(Arc::new(SafeDnsResolver {
            allow_loopback: false,
        }))
        .redirect(redirect_policy)
        .connect_timeout(std::time::Duration::from_secs(15));

    if let Some(proxy) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
        builder = builder.proxy(reqwest::Proxy::all(proxy)?);
    }

    Ok(builder.build()?)
}

fn parse_header_flag(raw: &str) -> Result<(String, String), String> {
    if raw.contains(['\r', '\n', '\0']) {
        return Err("Header must not contain control characters (CR/LF/NUL)".into());
    }
    let (name, value) = raw
        .split_once(':')
        .ok_or_else(|| format!("Invalid header '{}' (expected 'Name: Value')", raw))?;
    let name = name.trim();
    let value = value.trim();
    if name.is_empty() {
        return Err(format!("Header name is empty in '{}'", raw));
    }
    Ok((name.to_string(), value.to_string()))
}

fn collect_request_headers(
    cookies: &[String],
    raw_headers: &[String],
    referer: Option<String>,
    user_agent: Option<String>,
) -> Result<RequestHeaders, String> {
    let mut cookie_parts: Vec<String> = Vec::new();
    for c in cookies {
        if c.contains(['\r', '\n', '\0']) {
            return Err("Cookie must not contain control characters (CR/LF/NUL)".into());
        }
        let trimmed = c.trim();
        if !trimmed.is_empty() {
            cookie_parts.push(trimmed.to_string());
        }
    }

    let mut out = RequestHeaders {
        referer: referer.filter(|s| !s.trim().is_empty()),
        user_agent: user_agent.filter(|s| !s.trim().is_empty()),
        ..RequestHeaders::default()
    };

    for raw in raw_headers {
        let (name, value) = parse_header_flag(raw)?;
        if name.eq_ignore_ascii_case("cookie") {
            if !value.is_empty() {
                cookie_parts.push(value);
            }
        } else if name.eq_ignore_ascii_case("referer") {
            if out.referer.is_none() && !value.is_empty() {
                out.referer = Some(value);
            }
        } else if name.eq_ignore_ascii_case("user-agent") {
            if out.user_agent.is_none() && !value.is_empty() {
                out.user_agent = Some(value);
            }
        } else {
            out.extra_headers.push((name, value));
        }
    }

    if !cookie_parts.is_empty() {
        out.cookies = Some(cookie_parts.join("; "));
    }
    Ok(out)
}

fn parse_rate_bps(raw: &str) -> Result<u64, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Rate limit cannot be empty".into());
    }
    let (digits, mult) = match trimmed.as_bytes().last().copied() {
        Some(b'k' | b'K') => (&trimmed[..trimmed.len() - 1], 1024u64),
        Some(b'm' | b'M') => (&trimmed[..trimmed.len() - 1], 1024u64 * 1024),
        Some(b'g' | b'G') => (&trimmed[..trimmed.len() - 1], 1024u64 * 1024 * 1024),
        _ => (trimmed, 1u64),
    };
    let num: u64 = digits
        .trim()
        .parse()
        .map_err(|_| format!("Invalid --limit-rate value '{}'", raw))?;
    num.checked_mul(mult)
        .ok_or_else(|| format!("--limit-rate value '{}' overflows u64", raw))
}

fn derive_filename(url: &str, explicit: Option<&str>, probed: Option<&str>) -> String {
    if let Some(name) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        return sanitize_filename(name);
    }
    if let Some(name) = probed.map(str::trim).filter(|s| !s.is_empty()) {
        return sanitize_filename(name);
    }
    if let Ok(parsed) = reqwest::Url::parse(url) {
        if parsed.scheme() == "magnet" {
            if let Some((_, dn)) = parsed
                .query_pairs()
                .find(|(k, v)| k.eq_ignore_ascii_case("dn") && !v.trim().is_empty())
            {
                return sanitize_filename(&dn);
            }
            return "magnet.torrent".into();
        }
        if let Some(seg) = parsed
            .path_segments()
            .and_then(|mut s| s.rfind(|p| !p.is_empty()))
        {
            let clean = sanitize_filename(seg);
            if !clean.is_empty() {
                return clean;
            }
        }
    }
    "download".into()
}

fn find_resumable_task_id(store: &Store, url: &str, filename: &str, save_dir: &Path) -> Uuid {
    let save_dir_str = save_dir.to_string_lossy();
    if let Ok(records) = store.list_all_downloads() {
        if let Some(existing) = records.into_iter().find(|r| {
            r.url == url
                && r.filename == filename
                && r.save_dir == save_dir_str.as_ref()
                && !r.state.is_terminal()
        }) {
            return existing.id;
        }
    }
    Uuid::new_v4()
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let subscriber = FmtSubscriber::builder()
        .with_max_level(Level::WARN)
        .finish();
    let _ = tracing::subscriber::set_global_default(subscriber);

    let cli = Cli::parse();
    match cli.command {
        Commands::Probe {
            url,
            cookie,
            headers,
            referer,
            user_agent,
            proxy,
        } => {
            let hdrs = collect_request_headers(&cookie, &headers, referer, user_agent)?;
            let client = build_safe_client(proxy.as_deref())?;
            println!("Probing {} ...", url);
            let result = Probe::probe_url_with_headers(
                &client,
                &url,
                hdrs.cookies.as_deref(),
                hdrs.referer.as_deref(),
                hdrs.user_agent.as_deref(),
            )
            .await?;
            println!("{:#?}", result);
        }
        Commands::Download {
            url,
            output_dir,
            filename,
            connections,
            adaptive: _,
            no_adaptive,
            cookie,
            headers,
            referer,
            user_agent,
            proxy,
            limit_rate,
        } => {
            let use_adaptive = !no_adaptive;
            let hdrs = collect_request_headers(&cookie, &headers, referer, user_agent)?;
            let proxy_url = proxy
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let client = build_safe_client(proxy_url.as_deref())?;
            let limiter = match limit_rate {
                Some(ref raw) => {
                    let bps = parse_rate_bps(raw)?;
                    (bps > 0).then(|| TokenBucketLimiter::new(bps))
                }
                None => None,
            };

            let probed_name = if filename.is_none()
                && (url.starts_with("http://") || url.starts_with("https://"))
            {
                match Probe::probe_url_with_headers(
                    &client,
                    &url,
                    hdrs.cookies.as_deref(),
                    hdrs.referer.as_deref(),
                    hdrs.user_agent.as_deref(),
                )
                .await
                {
                    Ok(res) => res.filename,
                    Err(e) => {
                        tracing::warn!(
                            "Pre-flight probe failed (continuing via pack executor): {}",
                            e
                        );
                        None
                    }
                }
            } else {
                None
            };
            let resolved_filename =
                derive_filename(&url, filename.as_deref(), probed_name.as_deref());

            let store_path = cli_store_path();
            let store = Store::open(&store_path)?;
            let task_id = find_resumable_task_id(&store, &url, &resolved_filename, &output_dir);
            let engine = Arc::new(AdaptiveEngine::new(store));
            let clamped = connections.clamp(1, 64);

            let config = if use_adaptive {
                AdaptiveConfig {
                    max_connections: clamped,
                    max_connections_per_host: clamped,
                    ..AdaptiveConfig::default()
                }
            } else {
                AdaptiveConfig {
                    auto_scale: false,
                    initial_connections: clamped,
                    min_connections: clamped,
                    max_connections: clamped,
                    max_connections_per_host: clamped,
                    ..AdaptiveConfig::default()
                }
            };

            let task = AdaptiveDownloadTask {
                id: task_id,
                url: url.clone(),
                filename: resolved_filename,
                save_dir: output_dir,
                config,
                limiter,
                cancelled: Arc::new(AtomicBool::new(false)),
                cookies: hdrs.cookies,
                referer: hdrs.referer,
                user_agent: hdrs.user_agent,
                extra_headers: hdrs.extra_headers,
                proxy_url,
                selected_files: None,
                torrent_power: None,
                ..Default::default()
            };

            let telemetry_cb = Arc::new(|telem: AdaptiveTelemetry| {
                let speed_mbps = telem.instant_throughput_bps as f64 / 1_000_000.0;
                let speed_mbs = speed_mbps / 8.0;
                let eta_str = telem
                    .eta_seconds
                    .map(|s| format!("{}s", s))
                    .unwrap_or_else(|| "--".into());

                print!(
                    "\rProgress: {:>5.1}% | Speed: {:>5.1} MB/s | Streams: {:>2} [{}/{}] | ETA: {:>4} | {}",
                    telem.progress_pct,
                    speed_mbs,
                    telem.active_connections,
                    telem.phase.as_deref().unwrap_or(telem.mode.as_str()),
                    telem.bottleneck.as_str(),
                    eta_str,
                    telem.decision_reason
                );
                let _ = stdout().flush();
            });

            if use_adaptive {
                println!("Starting Adaptive Download for {}", url);
            } else {
                println!(
                    "Starting Fixed-Concurrency Download ({} streams) for {}",
                    clamped, url
                );
            }
            let saved_path =
                PackExecutor::execute(task, engine, client, Some(telemetry_cb)).await?;
            println!("\nDownloaded successfully to: {:?}", saved_path);
        }
        Commands::Verify {
            file_a,
            file_b,
            chunk_size,
        } => {
            let report = edm_core::compare_files(&file_a, &file_b, chunk_size, &[])?;
            print!("{}", report.format_summary());
            if !report.is_identical {
                std::process::exit(1);
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use edm_ipc::DownloadState;
    use edm_store::DownloadRecord;

    #[test]
    fn parses_valid_subcommands_and_rejects_unknown() {
        assert!(Cli::try_parse_from(["edm", "probe", "https://example.com/a.bin"]).is_ok());
        assert!(Cli::try_parse_from([
            "edm",
            "download",
            "https://example.com/a.bin",
            "-c",
            "16",
            "-o",
            "."
        ])
        .is_ok());
        assert!(Cli::try_parse_from(["edm", "verify", "a.bin", "b.bin"]).is_ok());
        assert!(Cli::try_parse_from(["edm", "nope"]).is_err());
        assert!(Cli::try_parse_from(["edm", "download"]).is_err());
    }

    #[test]
    fn parses_adaptive_and_request_option_flags() {
        let cli = Cli::try_parse_from([
            "edm",
            "download",
            "https://example.com/archive.tar.gz",
            "-f",
            "custom.tar.gz",
            "--no-adaptive",
            "--cookie",
            "sid=abc",
            "-H",
            "Authorization: Bearer tok",
            "--referer",
            "https://example.com/",
            "--user-agent",
            "EDM-CLI/1",
            "--proxy",
            "http://127.0.0.1:8080",
            "--limit-rate",
            "2M",
        ])
        .expect("parse flags");

        match cli.command {
            Commands::Download {
                filename,
                no_adaptive,
                cookie,
                headers,
                referer,
                user_agent,
                proxy,
                limit_rate,
                ..
            } => {
                assert_eq!(filename.as_deref(), Some("custom.tar.gz"));
                assert!(no_adaptive);
                assert_eq!(cookie, vec!["sid=abc"]);
                assert_eq!(headers, vec!["Authorization: Bearer tok"]);
                assert_eq!(referer.as_deref(), Some("https://example.com/"));
                assert_eq!(user_agent.as_deref(), Some("EDM-CLI/1"));
                assert_eq!(proxy.as_deref(), Some("http://127.0.0.1:8080"));
                assert_eq!(limit_rate.as_deref(), Some("2M"));
            }
            _ => panic!("expected Download"),
        }

        assert!(Cli::try_parse_from([
            "edm",
            "download",
            "https://example.com/a.bin",
            "--adaptive",
            "--no-adaptive",
        ])
        .is_err());
        assert!(Cli::try_parse_from([
            "edm",
            "download",
            "https://example.com/a.bin",
            "--adaptive",
        ])
        .is_ok());
    }

    #[test]
    fn derives_filename_from_explicit_probe_url_and_magnet() {
        assert_eq!(
            derive_filename(
                "https://example.com/a.bin",
                Some("../evil.zip"),
                Some("probed.bin")
            ),
            "evil.zip"
        );
        assert_eq!(
            derive_filename("https://example.com/a.bin", None, Some("real.iso")),
            "real.iso"
        );
        assert_eq!(
            derive_filename("https://example.com/files/setup.exe?token=1", None, None),
            "setup.exe"
        );
        let dummy_btih = "0".repeat(40);
        assert_eq!(
            derive_filename(
                &format!("magnet:?xt=urn:btih:{}&dn=distro.iso", dummy_btih),
                None,
                None
            ),
            "distro.iso"
        );
        assert_eq!(
            derive_filename("https://example.com/", None, None),
            "download"
        );
    }

    #[test]
    fn collects_headers_and_parses_rates() {
        let hdrs = collect_request_headers(
            &["a=1".into()],
            &[
                "Cookie: b=2".into(),
                "Referer: https://ref.example/".into(),
                "User-Agent: UA/1".into(),
                "Authorization: Bearer secret".into(),
            ],
            None,
            None,
        )
        .expect("collect headers");
        assert_eq!(hdrs.cookies.as_deref(), Some("a=1; b=2"));
        assert_eq!(hdrs.referer.as_deref(), Some("https://ref.example/"));
        assert_eq!(hdrs.user_agent.as_deref(), Some("UA/1"));
        assert_eq!(
            hdrs.extra_headers,
            vec![("Authorization".into(), "Bearer secret".into())]
        );
        assert!(parse_header_flag("BadHeader\r\nX-Inject: 1").is_err());

        assert_eq!(parse_rate_bps("512").unwrap(), 512);
        assert_eq!(parse_rate_bps("10K").unwrap(), 10 * 1024);
        assert_eq!(parse_rate_bps("2M").unwrap(), 2 * 1024 * 1024);
        assert_eq!(parse_rate_bps("1g").unwrap(), 1024 * 1024 * 1024);
        assert!(parse_rate_bps("abc").is_err());
    }

    #[test]
    fn reuses_unfinished_download_id_for_resume() {
        let store = Store::open_in_memory().unwrap();
        let existing_id = Uuid::new_v4();
        let dir = PathBuf::from("out");
        store
            .insert_download(&DownloadRecord {
                id: existing_id,
                url: "https://example.com/file.iso".into(),
                final_url: None,
                filename: "file.iso".into(),
                save_dir: "out".into(),
                category: "Compressed".into(),
                state: DownloadState::Paused,
                size_total: Some(1000),
                size_done: 200,
                resumable: true,
                etag: None,
                last_modified: None,
                content_type: None,
                referer: None,
                user_agent: None,
                connections: 1,
                created_at: "2026-01-01T00:00:00Z".parse().expect("valid timestamp"),
                error_msg: None,
            })
            .unwrap();
        assert_eq!(
            find_resumable_task_id(&store, "https://example.com/file.iso", "file.iso", &dir),
            existing_id
        );
        store
            .update_download_state(existing_id, DownloadState::Completed, None)
            .unwrap();
        assert_ne!(
            find_resumable_task_id(&store, "https://example.com/file.iso", "file.iso", &dir),
            existing_id
        );
    }
}
