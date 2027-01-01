//! Production-Grade Multi-Protocol Feature Pack Executor
//! Orchestrates downloads for HTTP, BitTorrent, FTP, eD2k, M3U8, FFmpeg, yt-dlp, GitHub, and Hugging Face

use super::bittorrent::BitTorrentPack;
use super::ed2k::Ed2kPack;
use crate::adaptive::{AdaptiveDownloadTask, AdaptiveEngine, TelemetryCallback};
use reqwest::Client;
use std::path::PathBuf;
use std::sync::Arc;

pub struct PackExecutor;

pub(crate) fn is_same_origin(base_url: &str, target_url: &str) -> bool {
    match (url::Url::parse(base_url), url::Url::parse(target_url)) {
        (Ok(a), Ok(b)) => {
            a.scheme().eq_ignore_ascii_case(b.scheme())
                && a.host_str().map(|h| h.to_ascii_lowercase())
                    == b.host_str().map(|h| h.to_ascii_lowercase())
                && a.port_or_known_default() == b.port_or_known_default()
        }
        _ => false,
    }
}

pub(crate) fn validate_nested_http_url(base_url: &str, target_url: &str) -> Result<(), String> {
    let safe_target = crate::observability::redact_secrets(target_url);
    let target = url::Url::parse(target_url)
        .map_err(|e| format!("Invalid nested URL '{}': {}", safe_target, e))?;
    if target.scheme() != "http" && target.scheme() != "https" {
        return Err(format!(
            "Blocked non-HTTP nested URL scheme '{}'",
            target.scheme()
        ));
    }
    if let Ok(base) = url::Url::parse(base_url) {
        crate::security::validate_redirect_target(&base, &target, false)?;
    }
    Ok(())
}

pub(super) fn apply_task_headers_for_url(
    mut req: reqwest::RequestBuilder,
    task: &AdaptiveDownloadTask,
    target_url: &str,
) -> reqwest::RequestBuilder {
    if let Some(ref ua) = task.user_agent {
        req = req.header("User-Agent", ua);
    }
    if is_same_origin(&task.url, target_url) {
        if let Some(ref cookies) = task.cookies {
            req = req.header("Cookie", cookies);
        }
        if let Some(ref referer) = task.referer {
            req = req.header("Referer", referer);
        }
        for (name, value) in &task.extra_headers {
            if let Some((hn, hv)) = crate::adaptive::engine::parse_safe_extra_header(name, value) {
                req = req.header(hn, hv);
            }
        }
    }
    req
}

pub(crate) async fn read_bytes_bounded(
    resp: reqwest::Response,
    max_bytes: usize,
    label: &str,
) -> Result<Vec<u8>, String> {
    use futures_util::StreamExt;
    if let Some(cl) = resp.content_length() {
        if cl > max_bytes as u64 {
            return Err(format!("{} exceeded {} byte limit", label, max_bytes));
        }
    }
    let mut buf = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|e| format!("Failed reading {} body: {}", label, e))?;
        if buf.len().saturating_add(bytes.len()) > max_bytes {
            return Err(format!("{} exceeded {} byte limit", label, max_bytes));
        }
        buf.extend_from_slice(&bytes);
    }
    Ok(buf)
}

pub(crate) async fn read_text_bounded(
    resp: reqwest::Response,
    max_bytes: usize,
) -> Result<String, String> {
    let buf = read_bytes_bounded(resp, max_bytes, "Manifest").await?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

impl PackExecutor {
    /// Execute a download using the appropriate feature pack pipeline through the AdaptiveWrapper
    pub async fn execute(
        task: AdaptiveDownloadTask,
        engine: Arc<AdaptiveEngine>,
        client: Client,
        telemetry_cb: Option<TelemetryCallback>,
    ) -> Result<PathBuf, String> {
        crate::adaptive_wrapper::AdaptiveWrapper::execute(task, engine, client, telemetry_cb).await
    }

    pub async fn execute_aria2(
        task: AdaptiveDownloadTask,
        telemetry_cb: Option<TelemetryCallback>,
    ) -> Result<PathBuf, String> {
        super::aria2::Aria2Pack::execute(task, None, telemetry_cb).await
    }

    /// M3U8 / DASH Pack: Parse playlist or .mpd manifest, download segments, and transmux to MP4
    pub(crate) async fn execute_bittorrent(
        task: AdaptiveDownloadTask,
        telemetry_cb: Option<TelemetryCallback>,
    ) -> Result<PathBuf, String> {
        let power = task.torrent_power.clone();
        BitTorrentPack::download_in_process_with_power(task, telemetry_cb, power).await
    }

    /// eD2k Pack: eD2k link resolver
    pub(crate) async fn execute_ed2k(
        task: AdaptiveDownloadTask,
        _telemetry_cb: Option<TelemetryCallback>,
    ) -> Result<PathBuf, String> {
        let _ed2k = Ed2kPack::parse_link(&task.url)?;
        Err(format!(
            "eD2k/Kad P2P protocol transfer is not supported in EDM v{}. Please use HTTP/HTTPS, FTP, HLS/DASH, or BitTorrent/Magnet.",
            env!("CARGO_PKG_VERSION")
        ))
    }
}

mod ftp;
mod m3u8;
mod ytdlp;
