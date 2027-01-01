use chrono::{DateTime, NaiveDateTime, Utc};
use reqwest::Version;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::Notify;
use url::Url;

use super::super::types::TransportProtocol;
use super::MAX_RETRY_AFTER_SECS;

pub fn parse_content_range(val: &str) -> Option<(u64, u64, Option<u64>)> {
    let val = val.trim();
    let lower = val.to_ascii_lowercase();
    if !lower.starts_with("bytes ") {
        return None;
    }
    let rest = val[6..].trim();
    let mut parts = rest.split('/');
    let range_str = parts.next()?.trim();
    let total_str = parts.next().map(|s| s.trim());

    let mut range_parts = range_str.split('-');
    let start_str = range_parts.next()?.trim();
    let end_str = range_parts.next()?.trim();

    let start = start_str.parse::<u64>().ok()?;
    let end = end_str.parse::<u64>().ok()?;
    let total = total_str.and_then(|s| {
        if s == "*" {
            None
        } else {
            s.parse::<u64>().ok()
        }
    });

    Some((start, end, total))
}

pub(crate) fn normalize_etag(etag: &str) -> &str {
    let s = etag.trim();
    let s = s
        .strip_prefix("W/")
        .or_else(|| s.strip_prefix("w/"))
        .unwrap_or(s);
    s.trim().trim_matches('"')
}

pub fn parse_retry_after(val: &str) -> Option<Duration> {
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(Duration::from_secs(secs.min(MAX_RETRY_AFTER_SECS)));
    }
    let parsed_utc: Option<DateTime<Utc>> = DateTime::parse_from_rfc2822(trimmed)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
        .or_else(|| {
            DateTime::parse_from_rfc3339(trimmed)
                .ok()
                .map(|dt| dt.with_timezone(&Utc))
        })
        .or_else(|| {
            // IMF-fixdate or asctime fallback without numeric tz offset
            NaiveDateTime::parse_from_str(trimmed, "%a, %d %b %Y %H:%M:%S GMT")
                .or_else(|_| NaiveDateTime::parse_from_str(trimmed, "%A, %d-%b-%y %H:%M:%S GMT"))
                .ok()
                .map(|ndt| DateTime::from_naive_utc_and_offset(ndt, Utc))
        });

    parsed_utc.map(|dt| {
        let delta = dt.signed_duration_since(Utc::now());
        if delta.num_seconds() <= 0 {
            Duration::from_secs(1)
        } else {
            Duration::from_secs((delta.num_seconds() as u64).min(MAX_RETRY_AFTER_SECS))
        }
    })
}

pub(crate) fn origin_key(url: &Url) -> (String, String, Option<u16>) {
    (
        url.scheme().to_ascii_lowercase(),
        url.host_str().unwrap_or_default().to_ascii_lowercase(),
        url.port_or_known_default(),
    )
}

pub(crate) fn protocol_from_version(version: Version) -> TransportProtocol {
    match version {
        Version::HTTP_2 => TransportProtocol::Http2,
        // Note: reqwest `http3`/`quinn` is not enabled in Cargo.toml, so HTTP/3 is currently unreachable.
        Version::HTTP_3 => TransportProtocol::Http3,
        _ => TransportProtocol::Http1,
    }
}

pub(crate) fn epoch_ms_now() -> u64 {
    Utc::now().timestamp_millis().max(0) as u64
}

pub(super) fn jittered_backoff(idx: u32, retries: u32) -> Duration {
    let base_ms = 400u64.saturating_mul(1u64 << retries.min(5)).min(20_000);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64)
        .unwrap_or(0);
    let mut seed = nanos
        ^ ((idx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
        ^ ((retries as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9));
    seed ^= seed >> 12;
    seed ^= seed << 25;
    seed ^= seed >> 27;
    let jitter_span = (base_ms / 2).max(1);
    let jitter_ms = seed.wrapping_mul(0x2545_F491_4F6C_DD1D) % jitter_span;
    Duration::from_millis((base_ms + jitter_ms).min(30_000))
}

pub(super) fn is_disk_full(err: &std::io::Error) -> bool {
    match err.raw_os_error() {
        // Disk full (112 Win / 28 Unix) plus fatal media/device removal & write-protect errors
        Some(112) | Some(28) | Some(19) | Some(20) | Some(21) | Some(3) | Some(1117)
        | Some(1167) => true,
        _ => {
            let msg = err.to_string().to_ascii_lowercase();
            msg.contains("disk is full")
                || msg.contains("no space left")
                || msg.contains("device is not ready")
                || msg.contains("device is not connected")
                || msg.contains("write protected")
        }
    }
}

pub(super) async fn wait_for_cancel(cancelled: &AtomicBool, cancel_notify: &Notify) {
    loop {
        let notified = cancel_notify.notified();
        tokio::pin!(notified);
        if cancelled.load(Ordering::Acquire) {
            return;
        }
        notified.await;
    }
}

pub(super) async fn sleep_or_cancel(
    cancelled: &AtomicBool,
    cancel_notify: &Notify,
    dur: Duration,
) -> bool {
    if dur.is_zero() {
        return cancelled.load(Ordering::Acquire);
    }
    tokio::select! {
        _ = wait_for_cancel(cancelled, cancel_notify) => true,
        _ = tokio::time::sleep(dur) => cancelled.load(Ordering::Acquire),
    }
}
