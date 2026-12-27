use bytes::{Bytes, BytesMut};
use reqwest::header::{
    ACCEPT_ENCODING, AUTHORIZATION, COOKIE, IF_RANGE, LOCATION, RANGE, REFERER, USER_AGENT,
};
use reqwest::Response;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::time::timeout;
use tracing::error;
use url::Url;

use super::helpers::{epoch_ms_now, is_disk_full, origin_key, wait_for_cancel};
use super::{AdaptiveWorker, AdaptiveWorkerEvent, FlushOutcome, MAX_REDIRECTS};
use crate::adaptive::pipeline_writer::PipelinedWriterTx;
use crate::adaptive::types::WorkerStatus;
use reqwest::Client;
use std::sync::atomic::AtomicU64;
use std::time::Instant;
use tokio::sync::mpsc;

impl AdaptiveWorker {
    pub(super) fn claim_write_window(&self, desired_len: usize) -> Option<(u64, usize, bool)> {
        if desired_len == 0 {
            return None;
        }
        loop {
            let cur_pos = self.pos.load(Ordering::SeqCst);
            let cur_end = self.end.load(Ordering::SeqCst);
            if cur_pos > cur_end {
                return None;
            }
            let avail = cur_end.saturating_sub(cur_pos).saturating_add(1);
            let want = (desired_len as u64).min(avail) as usize;
            if want == 0 {
                return None;
            }
            let next_pos = cur_pos.saturating_add(want as u64);
            if self
                .pos
                .compare_exchange_weak(cur_pos, next_pos, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                // Re-check `end` after advancing `pos` under SeqCst to stay linearizable
                // with `WorkScheduler::claim_next_range` shrinking `end`.
                let post_end = self.end.load(Ordering::SeqCst);
                if next_pos.saturating_sub(1) > post_end {
                    let clamped_len = if cur_pos <= post_end {
                        (post_end.saturating_sub(cur_pos).saturating_add(1)).min(want as u64)
                            as usize
                    } else {
                        0
                    };
                    self.pos
                        .store(cur_pos.saturating_add(clamped_len as u64), Ordering::SeqCst);
                    if clamped_len == 0 {
                        return None;
                    }
                    return Some((cur_pos, clamped_len, true));
                }
                let hit_boundary = next_pos > post_end;
                return Some((cur_pos, want, hit_boundary));
            }
        }
    }

    pub(super) async fn flush_staging(
        &self,
        staging: &mut BytesMut,
        writer: &PipelinedWriterTx,
        event_tx: &mpsc::Sender<AdaptiveWorkerEvent>,
    ) -> FlushOutcome {
        if staging.is_empty() {
            return FlushOutcome::Continue;
        }

        let buf: Bytes = staging.split().freeze();
        let Some((write_offset, allowed, hit_boundary)) = self.claim_write_window(buf.len()) else {
            return FlushOutcome::HitBoundary;
        };

        let payload = if allowed < buf.len() {
            buf.slice(0..allowed)
        } else {
            buf
        };

        struct PosRollbackGuard<'a> {
            pos: &'a AtomicU64,
            old: u64,
            next: u64,
            committed: bool,
        }
        impl Drop for PosRollbackGuard<'_> {
            fn drop(&mut self) {
                if !self.committed {
                    let _ = self.pos.compare_exchange(
                        self.next,
                        self.old,
                        Ordering::SeqCst,
                        Ordering::SeqCst,
                    );
                }
            }
        }
        let mut rollback_guard = PosRollbackGuard {
            pos: &self.pos,
            old: write_offset,
            next: write_offset.saturating_add(allowed as u64),
            committed: false,
        };

        self.is_writing_disk.store(true, Ordering::Release);
        let disk_wait_start = Instant::now();
        let write_res = writer.write_bytes_at(write_offset, payload).await;
        self.disk_write_wait_ms.fetch_add(
            disk_wait_start.elapsed().as_millis() as u64,
            Ordering::Relaxed,
        );
        self.is_writing_disk.store(false, Ordering::Release);
        self.mark_activity();

        if let Err(e) = write_res {
            error!("Worker {} disk write error: {}", self.idx, e);
            if is_disk_full(&e) {
                self.set_status(WorkerStatus::Failed);
                let _ = event_tx
                    .send(AdaptiveWorkerEvent::Failed {
                        idx: self.idx,
                        reason: "Insufficient disk space: Disk is full".into(),
                    })
                    .await;
                return FlushOutcome::FatalDiskFull;
            }
            return FlushOutcome::RetryableError;
        }
        rollback_guard.committed = true;

        self.bytes_downloaded
            .fetch_add(allowed as u64, Ordering::Relaxed);
        let now_ms = epoch_ms_now();
        if self
            .first_byte_at_ms
            .compare_exchange(0, now_ms, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            let _ = event_tx
                .send(AdaptiveWorkerEvent::FirstByte { idx: self.idx })
                .await;
        }
        self.mark_activity();

        let _ = event_tx
            .send(AdaptiveWorkerEvent::Progress {
                idx: self.idx,
                bytes_read: allowed as u64,
                range_start: write_offset,
                range_end: write_offset
                    .saturating_add(allowed as u64)
                    .saturating_sub(1),
            })
            .await;

        if hit_boundary {
            FlushOutcome::HitBoundary
        } else {
            FlushOutcome::Continue
        }
    }

    pub(super) async fn send_request_with_safe_redirects(
        &self,
        client: &Client,
        range_header: &str,
        if_range: Option<&str>,
        request_timeout: Duration,
    ) -> Result<Option<Response>, String> {
        let initial_url = Url::parse(&self.url).map_err(|e| format!("Invalid URL: {}", e))?;
        let initial_origin = origin_key(&initial_url);
        let mut current_url = initial_url;
        let mut crossed_origin = false;

        for _hop in 0..=MAX_REDIRECTS {
            if self.cancelled.load(Ordering::Relaxed) {
                return Ok(None);
            }

            let mut req = client
                .get(current_url.as_str())
                .header(ACCEPT_ENCODING, "identity")
                .header(reqwest::header::ACCEPT, "*/*")
                .header(reqwest::header::ACCEPT_LANGUAGE, "en-US,en;q=0.9")
                .header(RANGE, range_header);

            if let Some(ir) = if_range {
                req = req.header(IF_RANGE, ir);
            }

            // Strip sensitive headers permanently after any cross-origin hop (prevents A -> B -> A leak).
            if origin_key(&current_url) != initial_origin {
                crossed_origin = true;
            }
            if !crossed_origin {
                if let Some(ref cookie_str) = self.cookies {
                    if !cookie_str.contains('\r') && !cookie_str.contains('\n') {
                        req = req.header(COOKIE, cookie_str.as_str());
                    }
                }
                if let Some(ref ref_str) = self.referer {
                    if !ref_str.contains('\r') && !ref_str.contains('\n') {
                        req = req.header(REFERER, ref_str.as_str());
                    }
                }
            }

            if let Some(ref ua_str) = self.user_agent {
                if !ua_str.contains('\r') && !ua_str.contains('\n') {
                    req = req.header(USER_AGENT, ua_str.as_str());
                }
            }

            let resp_res = tokio::select! {
                _ = wait_for_cancel(&self.cancelled, &self.cancel_notify) => return Ok(None),
                res = timeout(request_timeout, req.send()) => res,
            };

            let resp = match resp_res {
                Ok(Ok(r)) => r,
                Ok(Err(e)) => return Err(format!("connection error: {}", e)),
                Err(_) => return Err(format!("request timed out after {:?}", request_timeout)),
            };

            if resp.status().is_redirection() {
                let Some(loc) = resp.headers().get(LOCATION).and_then(|v| v.to_str().ok()) else {
                    return Ok(Some(resp));
                };
                let next_url = current_url
                    .join(loc)
                    .map_err(|e| format!("Invalid redirect Location '{}': {}", loc, e))?;
                let scheme = next_url.scheme();
                if scheme != "http" && scheme != "https" {
                    return Err(format!("Blocked unsafe redirect scheme '{}'", scheme));
                }
                crate::security::validate_redirect_target(&current_url, &next_url, false)?;
                // Explicit drop of AUTHORIZATION if any client middleware attached it
                let _ = AUTHORIZATION;
                current_url = next_url;
                continue;
            }

            return Ok(Some(resp));
        }

        Err(format!("Exceeded {} redirect hops", MAX_REDIRECTS))
    }

}
