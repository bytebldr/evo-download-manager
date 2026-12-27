use edm_store::{DownloadRecord, SegmentRecord};
use std::collections::HashMap;
use std::time::Instant;

use super::MirrorLaneState;
use crate::adaptive::range_set::RangeSet;
use crate::adaptive::scheduler::WorkScheduler;
use crate::adaptive::worker::{epoch_ms_now, normalize_etag};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use uuid::Uuid;

pub(super) async fn await_checkpoint(handle: &mut Option<tokio::task::JoinHandle<()>>) {
    if let Some(jh) = handle.take() {
        let _ = jh.await;
    }
}

pub(super) fn build_checkpoint_segments(
    download_id: Uuid,
    range_set: &RangeSet,
    scheduler: &WorkScheduler,
    total_size: Option<u64>,
    is_pause: bool,
) -> Vec<SegmentRecord> {
    let mut records = Vec::new();
    let mut next_idx = 0u32;

    for &(r_start, r_end) in range_set.ranges() {
        records.push(SegmentRecord {
            download_id,
            idx: next_idx,
            start: r_start,
            end: r_end,
            pos: r_end.saturating_add(1),
            state: "completed".to_string(),
            retries: 0,
        });
        next_idx += 1;
    }

    let mut pending_ranges = RangeSet::new();
    for (ps, pe) in scheduler.pending_ranges_snapshot() {
        if ps <= pe {
            pending_ranges.add(ps, pe);
        }
    }
    for w in &scheduler.workers {
        if w.is_hedged {
            continue;
        }
        let w_pos = w.pos.load(Ordering::Relaxed);
        let w_end = w.end.load(Ordering::Relaxed);
        if w_pos <= w_end {
            pending_ranges.add(w_pos, w_end);
            records.push(SegmentRecord {
                download_id,
                idx: next_idx,
                start: w_pos,
                end: w_end,
                pos: w_pos,
                state: if is_pause {
                    "paused".to_string()
                } else {
                    format!("{:?}", w.get_status()).to_lowercase()
                },
                retries: w.retry_count.load(Ordering::Relaxed),
            });
            next_idx += 1;
        }
    }

    if is_pause {
        if let Some(tot) = total_size {
            let mut covered_or_queued = range_set.clone();
            for &(ps, pe) in pending_ranges.ranges() {
                covered_or_queued.add(ps, pe);
            }
            for (gap_start, gap_end) in covered_or_queued.missing_ranges(tot) {
                records.push(SegmentRecord {
                    download_id,
                    idx: next_idx,
                    start: gap_start,
                    end: gap_end,
                    pos: gap_start,
                    state: "paused".to_string(),
                    retries: 0,
                });
                next_idx += 1;
            }
        }
    }

    records
}

pub(super) fn pick_best_mirror(
    mirrors: &mut [MirrorLaneState],
    scheduler: &WorkScheduler,
    max_per_download: u32,
) -> usize {
    let now = Instant::now();
    let primary_rate = mirrors
        .first()
        .map(|m| m.rate_ewma_bps)
        .filter(|&r| r > 0.0)
        .unwrap_or(1_000_000.0);

    let mut best_idx = 0usize;
    let mut best_score = -1.0_f64;

    for (i, m) in mirrors.iter_mut().enumerate() {
        if let Some(q) = m.quarantined_until {
            if now < q {
                continue;
            }
            m.quarantined_until = None;
        }
        let cap = m.effective_cap(max_per_download, now);
        let active = scheduler.active_lanes_for_mirror(m.id);
        if active >= cap {
            continue;
        }
        let per_lane = if m.rate_ewma_bps > 0.0 {
            m.rate_ewma_bps
        } else {
            primary_rate
        };
        let spare_ratio = 1.0 - (active as f64 / cap.max(1) as f64);
        let score = per_lane * spare_ratio;
        if score > best_score {
            best_score = score;
            best_idx = i;
        }
    }
    best_idx
}

pub(super) fn apply_limit_rate(
    paused_until_ms: &AtomicU64,
    scheduler: &mut WorkScheduler,
    target: u32,
    retry_after: Option<Duration>,
) {
    let pause_dur = retry_after
        .unwrap_or_else(|| Duration::from_secs(5))
        .clamp(Duration::from_secs(1), Duration::from_secs(120));
    let until = epoch_ms_now().saturating_add(pause_dur.as_millis() as u64);
    paused_until_ms.fetch_max(until, Ordering::SeqCst);
    scheduler.set_target_connections(target);
    scheduler.retire_excess_workers(target);
}

pub(crate) fn has_expiry_query_params(url_str: &str) -> bool {
    let lower = url_str.to_ascii_lowercase();
    lower.contains("expires=")
        || lower.contains("x-amz-expires=")
        || lower.contains("signature=")
        || lower.contains("x-goog-signature=")
        || lower.contains("key-pair-id=")
        || lower.contains("token=")
        || lower.contains("sig=")
}

pub(crate) fn is_unexpected_html_response(
    url: &str,
    filename: &str,
    content_type: Option<&str>,
) -> bool {
    let Some(ct) = content_type else {
        return false;
    };
    let ct_lower = ct.trim().to_ascii_lowercase();
    let is_html_ct =
        ct_lower.starts_with("text/html") || ct_lower.starts_with("application/xhtml+xml");
    if !is_html_ct {
        return false;
    }

    let extract_ext = |s: &str| -> Option<String> {
        let clean = s
            .split('?')
            .next()
            .unwrap_or(s)
            .split('#')
            .next()
            .unwrap_or(s);
        let name = clean.rsplit('/').next().unwrap_or(clean);
        let (_, ext) = name.rsplit_once('.')?;
        let ext_lower = ext.trim().to_ascii_lowercase();
        if ext_lower.is_empty() || ext_lower.len() > 16 {
            None
        } else {
            Some(ext_lower)
        }
    };

    let html_exts = ["html", "htm", "xhtml", "mhtml", "php", "asp", "aspx", "jsp"];
    let non_html_exts = [
        "zip",
        "rar",
        "7z",
        "tar",
        "gz",
        "bz2",
        "xz",
        "zst",
        "iso",
        "img",
        "dmg",
        "exe",
        "msi",
        "msix",
        "appx",
        "deb",
        "rpm",
        "apk",
        "pkg",
        "appimage",
        "bin",
        "mp4",
        "mkv",
        "avi",
        "mov",
        "webm",
        "flv",
        "wmv",
        "m4v",
        "ts",
        "mp3",
        "flac",
        "wav",
        "aac",
        "ogg",
        "m4a",
        "opus",
        "pdf",
        "doc",
        "docx",
        "xls",
        "xlsx",
        "ppt",
        "pptx",
        "png",
        "jpg",
        "jpeg",
        "gif",
        "webp",
        "avif",
        "svg",
        "wasm",
        "dll",
        "so",
        "dylib",
        "jar",
        "torrent",
        "safetensors",
        "gguf",
        "onnx",
        "pt",
        "pth",
    ];

    if let Some(ext) = extract_ext(filename) {
        if html_exts.contains(&ext.as_str()) {
            return false;
        }
        if filename != "download.bin" && non_html_exts.contains(&ext.as_str()) {
            return true;
        }
    }

    if let Some(url_ext) = extract_ext(url) {
        if html_exts.contains(&url_ext.as_str()) {
            return false;
        }
        if non_html_exts.contains(&url_ext.as_str()) {
            return true;
        }
    }

    false
}

pub(super) fn redact_headers(headers: &HashMap<String, String>) -> HashMap<&str, &str> {
    headers
        .iter()
        .map(|(k, v)| {
            let kl = k.to_ascii_lowercase();
            let is_sensitive = matches!(
                kl.as_str(),
                "set-cookie"
                    | "cookie"
                    | "authorization"
                    | "proxy-authorization"
                    | "x-amz-security-token"
                    | "x-api-key"
                    | "x-auth-token"
            );
            if is_sensitive {
                (k.as_str(), "[REDACTED]")
            } else {
                (k.as_str(), v.as_str())
            }
        })
        .collect()
}

/// Returns `true` when saved segments must be discarded and restarted from byte 0.
pub(crate) fn should_invalidate_resume(
    existing: &DownloadRecord,
    probe_etag: Option<&str>,
    probe_last_modified: Option<&str>,
    total_size: Option<u64>,
    partial_or_target_exists: bool,
) -> bool {
    if !partial_or_target_exists {
        return true;
    }

    let is_strong_etag = |tag: &str| -> bool {
        let t = tag.trim();
        !t.is_empty() && !t.starts_with("W/") && !t.starts_with("w/")
    };

    if let (Some(old_etag), Some(new_etag)) = (existing.etag.as_deref(), probe_etag) {
        if is_strong_etag(old_etag) && is_strong_etag(new_etag) {
            let old_norm = normalize_etag(old_etag);
            let new_norm = normalize_etag(new_etag);
            if !old_norm.is_empty() && !new_norm.is_empty() && old_norm != new_norm {
                return true;
            }
        }
    }

    if let (Some(old_lm), Some(new_lm)) = (existing.last_modified.as_deref(), probe_last_modified) {
        let old_trim = old_lm.trim();
        let new_trim = new_lm.trim();
        if !old_trim.is_empty() && !new_trim.is_empty() && old_trim != new_trim {
            return true;
        }
    }

    if let (Some(old_size), Some(new_size)) = (existing.size_total, total_size) {
        if old_size != new_size {
            return true;
        }
    }

    // Require at least one comparable strong validator (strong ETag or Last-Modified) per RFC 9110 §8.8.3.
    let has_etag_pair = existing.etag.as_deref().is_some_and(is_strong_etag)
        && probe_etag.is_some_and(is_strong_etag);
    let has_lm_pair = existing
        .last_modified
        .as_deref()
        .is_some_and(|l| !l.trim().is_empty())
        && probe_last_modified.is_some_and(|l| !l.trim().is_empty());
    if !has_etag_pair && !has_lm_pair {
        return true;
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use edm_ipc::DownloadState;

    #[test]
    fn weak_etag_invalidates_resume_without_last_modified() {
        let rec = DownloadRecord {
            id: Uuid::new_v4(),
            url: "https://cdn.example.com/a.bin".into(),
            final_url: None,
            filename: "a.bin".into(),
            save_dir: ".".into(),
            category: "Other".into(),
            state: DownloadState::Paused,
            size_total: Some(1024),
            size_done: 512,
            resumable: true,
            etag: Some(r#"W/"abc123""#.into()),
            last_modified: None,
            content_type: None,
            referer: None,
            user_agent: None,
            connections: 4,
            created_at: Utc::now(),
            error_msg: None,
        };
        assert!(should_invalidate_resume(
            &rec,
            Some(r#"W/"abc123""#),
            None,
            Some(1024),
            true
        ));
    }

    #[test]
    fn strong_matching_etag_allows_resume() {
        let rec = DownloadRecord {
            id: Uuid::new_v4(),
            url: "https://cdn.example.com/a.bin".into(),
            final_url: None,
            filename: "a.bin".into(),
            save_dir: ".".into(),
            category: "Other".into(),
            state: DownloadState::Paused,
            size_total: Some(1024),
            size_done: 512,
            resumable: true,
            etag: Some(r#""abc123""#.into()),
            last_modified: None,
            content_type: None,
            referer: None,
            user_agent: None,
            connections: 4,
            created_at: Utc::now(),
            error_msg: None,
        };
        assert!(!should_invalidate_resume(
            &rec,
            Some(r#""abc123""#),
            None,
            Some(1024),
            true
        ));
    }
}

