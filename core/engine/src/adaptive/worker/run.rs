use bytes::BytesMut;
use futures_util::StreamExt;
use reqwest::header::{LAST_MODIFIED, RETRY_AFTER};
use reqwest::StatusCode;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tokio::time::timeout;
use tracing::{debug, warn};

use super::helpers::{
    epoch_ms_now, jittered_backoff, normalize_etag, parse_content_range, parse_retry_after,
    protocol_from_version, sleep_or_cancel, wait_for_cancel,
};
use super::{
    AdaptiveWorker, AdaptiveWorkerEvent, FlushOutcome, MAX_STAGING_AGE,
    SUSTAINED_PROGRESS_RESET_BYTES, WRITE_STAGING_THRESHOLD,
};
use crate::adaptive::host_gate::HostPermit;
use crate::adaptive::pipeline_writer::PipelinedWriterTx;
use crate::adaptive::types::{TransportProtocol, WorkerStatus};
use crate::limiter::TokenBucketLimiter;
use reqwest::Client;
use tokio::sync::mpsc;

pub struct WorkerLimits {
    pub stall_timeout: Duration,
    pub request_timeout: Duration,
    pub max_retries: u32,
}

impl AdaptiveWorker {
    pub async fn run(
        &self,
        client: Client,
        writer: PipelinedWriterTx,
        limiter: Option<TokenBucketLimiter>,
        event_tx: mpsc::Sender<AdaptiveWorkerEvent>,
        limits: WorkerLimits,
    ) {
        let WorkerLimits {
            stall_timeout,
            request_timeout,
            max_retries,
        } = limits;
        let mut retries = 0u32;
        let mut expected_etag = self.etag.clone();
        let mut expected_last_modified = self.last_modified.clone();
        let mut reported_protocol = false;
        let mut received_200_full_stream = false;

        if !self.spawn_delay.is_zero()
            && sleep_or_cancel(&self.cancelled, &self.cancel_notify, self.spawn_delay).await
        {
            return;
        }

        while retries < max_retries && !self.cancelled.load(Ordering::Relaxed) {
            // Respect host-wide rate-limit pause window before acquiring semaphore or connecting
            let paused_until = self.paused_until_ms.load(Ordering::Relaxed);
            let now_ms = epoch_ms_now();
            if paused_until > now_ms {
                let wait = Duration::from_millis((paused_until - now_ms).min(120_000));
                if sleep_or_cancel(&self.cancelled, &self.cancel_notify, wait).await {
                    return;
                }
            }

            let current_pos = self.pos.load(Ordering::SeqCst);
            let current_end = self.end.load(Ordering::SeqCst);

            if current_pos > current_end {
                self.set_status(WorkerStatus::Completed);
                let _ = event_tx
                    .send(AdaptiveWorkerEvent::Done { idx: self.idx })
                    .await;
                return;
            }

            enum AcquiredPermit {
                Gate(#[allow(dead_code)] HostPermit),
                Sem(#[allow(dead_code)] tokio::sync::OwnedSemaphorePermit),
            }
            let _host_permit = if let Some(ref gate) = self.host_gate {
                match gate
                    .acquire_with_notify(&self.cancelled, &self.cancel_notify, request_timeout)
                    .await
                {
                    Some(p) => Some(AcquiredPermit::Gate(p)),
                    None => {
                        if !self.cancelled.load(Ordering::Relaxed) {
                            self.set_status(WorkerStatus::Failed);
                            let _ = event_tx
                                .send(AdaptiveWorkerEvent::Failed {
                                    idx: self.idx,
                                    reason: "Host concurrency gate acquire timeout".to_string(),
                                })
                                .await;
                        }
                        return;
                    }
                }
            } else if let Some(ref sem) = self.host_semaphore {
                tokio::select! {
                    _ = wait_for_cancel(&self.cancelled, &self.cancel_notify) => return,
                    permit_res = sem.clone().acquire_owned() => match permit_res {
                        Ok(p) => Some(AcquiredPermit::Sem(p)),
                        Err(_) => return,
                    }
                }
            } else {
                None
            };

            self.set_status(WorkerStatus::Connecting);
            self.mark_activity();

            debug!(
                "AdaptiveWorker {} connecting for bytes {}-{} (attempt {})",
                self.idx,
                current_pos,
                current_end,
                retries + 1
            );

            let range_header = format!("bytes={}-{}", current_pos, current_end);
            // RFC 9110 §13.1.5: If-Range requires a strong ETag (weak `W/` ETags MUST NOT be sent);
            // fall back to Last-Modified when ETag is absent or weak.
            let strong_etag = self.etag.as_deref().and_then(|tag| {
                let trimmed = tag.trim();
                if trimmed.is_empty() || trimmed.starts_with("W/") || trimmed.starts_with("w/") {
                    None
                } else {
                    Some(trimmed)
                }
            });
            let if_range = strong_etag.or(expected_last_modified.as_deref());

            let ttfb_start = Instant::now();
            let resp = match self
                .send_request_with_safe_redirects(&client, &range_header, if_range, request_timeout)
                .await
            {
                Ok(Some(r)) => {
                    let ttfb = ttfb_start.elapsed();
                    let ttfb_ms = ttfb.as_millis() as u64;
                    let _ = self.first_byte_latency_ms.compare_exchange(
                        u64::MAX,
                        ttfb_ms,
                        Ordering::Relaxed,
                        Ordering::Relaxed,
                    );
                    let _ = event_tx
                        .send(AdaptiveWorkerEvent::TtfbMeasured {
                            idx: self.idx,
                            ttfb,
                        })
                        .await;
                    r
                }
                Ok(None) => return,
                Err(err_str) => {
                    warn!("Worker {} {}", self.idx, err_str);
                    let _ = event_tx
                        .send(AdaptiveWorkerEvent::TransientError { idx: self.idx })
                        .await;
                    retries += 1;
                    self.retry_count.store(retries, Ordering::Relaxed);
                    drop(_host_permit);
                    if sleep_or_cancel(
                        &self.cancelled,
                        &self.cancel_notify,
                        jittered_backoff(self.idx, retries),
                    )
                    .await
                    {
                        return;
                    }
                    continue;
                }
            };

            let proto = protocol_from_version(resp.version());
            self.http_version_code.store(
                match proto {
                    TransportProtocol::Http1 => 1,
                    TransportProtocol::Http2 => 2,
                    TransportProtocol::Http3 => 3,
                },
                Ordering::Relaxed,
            );
            if !reported_protocol {
                reported_protocol = true;
                let _ = event_tx
                    .send(AdaptiveWorkerEvent::ProtocolDetected {
                        idx: self.idx,
                        protocol: proto,
                    })
                    .await;
            }

            let status = resp.status();
            self.last_status_code
                .store(status.as_u16() as u32, Ordering::Relaxed);

            // Fail fast on expired links (401/403/410) and permanent 4xx (400/404/416)
            if status == StatusCode::UNAUTHORIZED
                || status == StatusCode::FORBIDDEN
                || status == StatusCode::GONE
            {
                let err_msg = format!(
                    "Download link expired (HTTP {}). Please refresh URL to resume.",
                    status.as_u16()
                );
                warn!(
                    "Worker {} encountered HTTP {}: {}",
                    self.idx, status, err_msg
                );
                self.set_status(WorkerStatus::Failed);
                let _ = event_tx
                    .send(AdaptiveWorkerEvent::Failed {
                        idx: self.idx,
                        reason: err_msg,
                    })
                    .await;
                return;
            }

            if status == StatusCode::BAD_REQUEST
                || status == StatusCode::NOT_FOUND
                || status == StatusCode::RANGE_NOT_SATISFIABLE
            {
                let err_msg = format!("Permanent HTTP {} error", status.as_u16());
                warn!("Worker {} encountered {}: failing fast", self.idx, err_msg);
                self.set_status(WorkerStatus::Failed);
                let _ = event_tx
                    .send(AdaptiveWorkerEvent::Failed {
                        idx: self.idx,
                        reason: err_msg,
                    })
                    .await;
                return;
            }

            // Handle HTTP 429 Too Many Requests & 503 Service Unavailable with Retry-After
            if status == StatusCode::TOO_MANY_REQUESTS || status == StatusCode::SERVICE_UNAVAILABLE
            {
                let retry_after = resp
                    .headers()
                    .get(RETRY_AFTER)
                    .and_then(|v| v.to_str().ok())
                    .and_then(parse_retry_after);

                let _ = event_tx
                    .send(AdaptiveWorkerEvent::RateLimited {
                        idx: self.idx,
                        status_code: status.as_u16(),
                        retry_after,
                    })
                    .await;

                retries += 1;
                self.retry_count.store(retries, Ordering::Relaxed);
                if retries >= max_retries {
                    let err_msg = format!(
                        "HTTP {} Rate Limited / Unavailable by Host",
                        status.as_u16()
                    );
                    self.set_status(WorkerStatus::Failed);
                    let _ = event_tx
                        .send(AdaptiveWorkerEvent::Failed {
                            idx: self.idx,
                            reason: err_msg,
                        })
                        .await;
                    return;
                }

                let wait_duration =
                    retry_after.unwrap_or_else(|| jittered_backoff(self.idx, retries));
                drop(_host_permit);
                if sleep_or_cancel(&self.cancelled, &self.cancel_notify, wait_duration).await {
                    return;
                }
                continue;
            }

            if !status.is_success() && status != StatusCode::PARTIAL_CONTENT {
                warn!("Worker {} received HTTP status {}", self.idx, status);
                let _ = event_tx
                    .send(AdaptiveWorkerEvent::TransientError { idx: self.idx })
                    .await;
                retries += 1;
                self.retry_count.store(retries, Ordering::Relaxed);
                if retries >= max_retries {
                    let err_msg = format!("HTTP Error Status {}", status);
                    self.set_status(WorkerStatus::Failed);
                    let _ = event_tx
                        .send(AdaptiveWorkerEvent::Failed {
                            idx: self.idx,
                            reason: err_msg,
                        })
                        .await;
                    return;
                }
                drop(_host_permit);
                if sleep_or_cancel(
                    &self.cancelled,
                    &self.cancel_notify,
                    jittered_backoff(self.idx, retries),
                )
                .await
                {
                    return;
                }
                continue;
            }

            if let Some(ce) = resp
                .headers()
                .get(reqwest::header::CONTENT_ENCODING)
                .and_then(|v| v.to_str().ok())
            {
                let ce_norm = ce.trim().to_ascii_lowercase();
                if !ce_norm.is_empty() && ce_norm != "identity" {
                    let err_msg = format!(
                        "Server returned compressed Content-Encoding '{}' on ranged transfer",
                        ce
                    );
                    warn!("Worker {} aborting: {}", self.idx, err_msg);
                    self.set_status(WorkerStatus::Failed);
                    let _ = event_tx
                        .send(AdaptiveWorkerEvent::Failed {
                            idx: self.idx,
                            reason: err_msg,
                        })
                        .await;
                    return;
                }
            }

            if let Some(ct) = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
            {
                if crate::adaptive::engine::is_unexpected_html_response(&self.url, "", Some(ct)) {
                    let err_msg = format!(
                        "Server returned an HTML error/challenge page ({}) instead of the expected file",
                        ct
                    );
                    warn!("Worker {} aborting: {}", self.idx, err_msg);
                    self.set_status(WorkerStatus::Failed);
                    let _ = event_tx
                        .send(AdaptiveWorkerEvent::Failed {
                            idx: self.idx,
                            reason: err_msg,
                        })
                        .await;
                    return;
                }
            }

            // RFC 9110 §8.8.3: only strong ETags are valid for mid-download HTTP 206 stitching.
            let is_strong_etag = |tag: &str| {
                let t = tag.trim();
                !t.is_empty() && !t.starts_with("W/") && !t.starts_with("w/")
            };
            let resp_etag_header = resp
                .headers()
                .get(reqwest::header::ETAG)
                .and_then(|v| v.to_str().ok());

            if let Some(resp_etag) = resp_etag_header.filter(|e| is_strong_etag(e)) {
                let norm_resp = normalize_etag(resp_etag);
                if let Some(ref expected) = expected_etag {
                    if is_strong_etag(expected) {
                        let norm_exp = normalize_etag(expected);
                        if !norm_resp.is_empty() && !norm_exp.is_empty() && norm_resp != norm_exp {
                            warn!(
                                "Worker {}: Server ETag changed from '{}' to '{}'. Aborting worker.",
                                self.idx, norm_exp, norm_resp
                            );
                            self.set_status(WorkerStatus::Failed);
                            let _ = event_tx
                                .send(AdaptiveWorkerEvent::ETagChanged {
                                    idx: self.idx,
                                    old_etag: expected.trim().to_string(),
                                    new_etag: resp_etag.trim().to_string(),
                                })
                                .await;
                            return;
                        }
                    }
                } else if !norm_resp.is_empty() && status == StatusCode::PARTIAL_CONTENT {
                    // Track first observed strong ETag on 206 when HEAD omitted one.
                    expected_etag = Some(resp_etag.trim().to_string());
                }
            } else if status == StatusCode::PARTIAL_CONTENT {
                if let Some(resp_lm) = resp
                    .headers()
                    .get(LAST_MODIFIED)
                    .and_then(|v| v.to_str().ok())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    if let Some(ref expected_lm) = expected_last_modified {
                        if resp_lm != expected_lm.trim() {
                            warn!(
                                "Worker {}: Server Last-Modified changed from '{}' to '{}'. Aborting worker.",
                                self.idx, expected_lm, resp_lm
                            );
                            self.set_status(WorkerStatus::Failed);
                            let _ = event_tx
                                .send(AdaptiveWorkerEvent::LastModifiedChanged {
                                    idx: self.idx,
                                    old_last_modified: expected_lm.clone(),
                                    new_last_modified: resp_lm.to_string(),
                                })
                                .await;
                            return;
                        }
                    } else {
                        expected_last_modified = Some(resp_lm.to_string());
                    }
                }
            }

            // Handle server returning 200 OK (ignoring Range)
            // Never append or overwrite from a 200 response to a ranged request.
            if status == StatusCode::OK {
                if self.start > 0 || current_pos > 0 {
                    warn!(
                        "Worker {}: Server returned 200 OK instead of 206 Partial Content for range start {}. Aborting to prevent overwrite.",
                        self.idx, current_pos
                    );
                    self.set_status(WorkerStatus::Failed);
                    let _ = event_tx
                        .send(AdaptiveWorkerEvent::ServerIgnoredRange { idx: self.idx })
                        .await;
                    return;
                } else if received_200_full_stream {
                    let err_msg = "Non-resumable server (HTTP 200 OK) interrupted mid-transfer; cannot resume without Range support".to_string();
                    warn!("Worker {}: {}", self.idx, err_msg);
                    self.set_status(WorkerStatus::Failed);
                    let _ = event_tx
                        .send(AdaptiveWorkerEvent::Failed {
                            idx: self.idx,
                            reason: err_msg,
                        })
                        .await;
                    return;
                } else {
                    received_200_full_stream = true;
                    warn!(
                        "Worker 0: Server returned 200 OK. Resetting offset to 0 and expanding to full body stream."
                    );
                    self.pos.store(0, Ordering::SeqCst);
                    if let Some(content_len) = resp.content_length() {
                        if content_len > 0 {
                            self.end.store(content_len - 1, Ordering::SeqCst);
                        }
                    }
                    let _ = event_tx
                        .send(AdaptiveWorkerEvent::ServerIgnoredRange { idx: self.idx })
                        .await;
                }
            }

            // Validate Content-Range header (must be present and match request start) for 206
            if status == StatusCode::PARTIAL_CONTENT {
                let Some(cr_str) = resp
                    .headers()
                    .get(reqwest::header::CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                else {
                    warn!(
                        "Worker {}: 206 Partial Content missing Content-Range header; retrying.",
                        self.idx
                    );
                    retries += 1;
                    self.retry_count.store(retries, Ordering::Relaxed);
                    drop(_host_permit);
                    if sleep_or_cancel(
                        &self.cancelled,
                        &self.cancel_notify,
                        jittered_backoff(self.idx, retries),
                    )
                    .await
                    {
                        return;
                    }
                    continue;
                };
                let Some((cr_start, cr_end, cr_total)) = parse_content_range(cr_str) else {
                    warn!(
                        "Worker {}: 206 Partial Content has malformed Content-Range '{}'; retrying.",
                        self.idx, cr_str
                    );
                    retries += 1;
                    self.retry_count.store(retries, Ordering::Relaxed);
                    drop(_host_permit);
                    if sleep_or_cancel(
                        &self.cancelled,
                        &self.cancel_notify,
                        jittered_backoff(self.idx, retries),
                    )
                    .await
                    {
                        return;
                    }
                    continue;
                };
                {
                    if let (Some(expected_total), Some(actual_total)) = (self.total_size, cr_total)
                    {
                        if expected_total != actual_total {
                            let err_msg = format!(
                                "Content-Range total size mismatch (expected {}, got {})",
                                expected_total, actual_total
                            );
                            warn!("Worker {}: {}", self.idx, err_msg);
                            self.set_status(WorkerStatus::Failed);
                            let _ = event_tx
                                .send(AdaptiveWorkerEvent::Failed {
                                    idx: self.idx,
                                    reason: err_msg,
                                })
                                .await;
                            return;
                        }
                    }
                    if cr_start != current_pos {
                        warn!(
                            "Worker {}: Content-Range start mismatch (expected {}, got {}). Retrying.",
                            self.idx, current_pos, cr_start
                        );
                        retries += 1;
                        self.retry_count.store(retries, Ordering::Relaxed);
                        drop(_host_permit);
                        if sleep_or_cancel(
                            &self.cancelled,
                            &self.cancel_notify,
                            jittered_backoff(self.idx, retries),
                        )
                        .await
                        {
                            return;
                        }
                        continue;
                    }
                    if cr_end < current_end {
                        debug!(
                            "Worker {}: Server truncated range end to {}.",
                            self.idx, cr_end
                        );
                        self.end.fetch_min(cr_end, Ordering::SeqCst);
                    }
                }
            }

            self.set_status(WorkerStatus::Downloading);
            self.is_reconnecting.store(false, Ordering::Relaxed);
            let mut stream = resp.bytes_stream();
            // Allocate staging buffer lazily so connecting/stalled workers hold 0 bytes.
            let mut staging = BytesMut::new();
            let mut staging_since = Instant::now();
            let mut last_chunk_at = Instant::now();
            let mut attempt_bytes = 0u64;
            let mut read_failed = false;

            while !self.cancelled.load(Ordering::Relaxed) {
                let chunk_result = tokio::select! {
                    _ = wait_for_cancel(&self.cancelled, &self.cancel_notify) => None,
                    res = timeout(stall_timeout, stream.next()) => match res {
                        Ok(Some(Ok(bytes))) => Some(bytes),
                        Ok(Some(Err(e))) => {
                            warn!("Worker {} read error: {}", self.idx, e);
                            read_failed = true;
                            None
                        }
                        Ok(None) => None, // EOF
                        Err(_) => {
                            warn!("Worker {} stalled (no data for {:?})", self.idx, stall_timeout);
                            self.set_status(WorkerStatus::Stalled);
                            let _ = event_tx
                                .send(AdaptiveWorkerEvent::Stalled { idx: self.idx })
                                .await;
                            read_failed = true;
                            None
                        }
                    }
                };

                let Some(next_chunk) = chunk_result else {
                    break;
                };

                if next_chunk.is_empty() {
                    continue;
                }

                let chunk_gap_ms = last_chunk_at.elapsed().as_millis() as u64;
                last_chunk_at = Instant::now();
                self.longest_chunk_gap_ms
                    .fetch_max(chunk_gap_ms, Ordering::Relaxed);

                let chunk_len = next_chunk.len() as u64;
                if let Some(ref lim) = limiter {
                    lim.acquire(chunk_len).await;
                }
                self.even_limiter.acquire(chunk_len).await;

                if staging.is_empty() {
                    staging_since = Instant::now();
                }
                staging.extend_from_slice(&next_chunk);
                attempt_bytes = attempt_bytes.saturating_add(chunk_len);
                self.last_bytes_epoch_ms
                    .store(epoch_ms_now(), Ordering::Relaxed);
                self.mark_activity();

                if attempt_bytes >= SUSTAINED_PROGRESS_RESET_BYTES && retries > 0 {
                    retries = 0;
                    self.retry_count.store(0, Ordering::Relaxed);
                }

                let cur_pos = self.pos.load(Ordering::SeqCst);
                let cur_end = self.end.load(Ordering::SeqCst);
                let reaches_end = cur_pos.saturating_add(staging.len() as u64) > cur_end;

                if staging.len() >= WRITE_STAGING_THRESHOLD
                    || reaches_end
                    || staging_since.elapsed() >= MAX_STAGING_AGE
                {
                    match self.flush_staging(&mut staging, &writer, &event_tx).await {
                        FlushOutcome::Continue => {}
                        FlushOutcome::HitBoundary => break,
                        FlushOutcome::RetryableError => {
                            read_failed = true;
                            break;
                        }
                        FlushOutcome::FatalDiskFull => return,
                    }
                }
            }

            // Flush any residual buffered bytes on stream end, error, or cancel
            if !staging.is_empty() {
                match self.flush_staging(&mut staging, &writer, &event_tx).await {
                    FlushOutcome::Continue | FlushOutcome::HitBoundary => {}
                    FlushOutcome::RetryableError => {
                        read_failed = true;
                    }
                    FlushOutcome::FatalDiskFull => return,
                }
            }

            if self.cancelled.load(Ordering::Relaxed) {
                return;
            }

            let pos_after = self.pos.load(Ordering::SeqCst);
            let end_after = self.end.load(Ordering::SeqCst);

            let is_completed = !read_failed && (pos_after > end_after || end_after >= u64::MAX - 2);

            if is_completed {
                self.set_status(WorkerStatus::Completed);
                let _ = event_tx
                    .send(AdaptiveWorkerEvent::Done { idx: self.idx })
                    .await;
                return;
            }

            let _ = event_tx
                .send(AdaptiveWorkerEvent::TransientError { idx: self.idx })
                .await;
            retries += 1;
            self.retry_count.store(retries, Ordering::Relaxed);
            drop(_host_permit);
            self.is_reconnecting.store(true, Ordering::Release);
            let aborted = sleep_or_cancel(
                &self.cancelled,
                &self.cancel_notify,
                jittered_backoff(self.idx, retries),
            )
            .await;
            self.is_reconnecting.store(false, Ordering::Release);
            if aborted {
                return;
            }
        }

        if self.cancelled.load(Ordering::Relaxed) {
            return;
        }

        self.set_status(WorkerStatus::Failed);
        let _ = event_tx
            .send(AdaptiveWorkerEvent::Failed {
                idx: self.idx,
                reason: format!("Worker {} exhausted {} retries", self.idx, retries),
            })
            .await;
    }
}
