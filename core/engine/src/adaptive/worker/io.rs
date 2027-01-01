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
                for (name, value) in &self.extra_headers {
                    if let Some((hn, hv)) =
                        crate::adaptive::engine::parse_safe_extra_header(name, value)
                    {
                        req = req.header(hn, hv);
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{http::HeaderMap, http::StatusCode, routing::get, Router};
    use std::sync::{Arc, Mutex};

    #[tokio::test]
    async fn extra_headers_stripped_stickily_on_cross_origin_redirect_bounce() {
        type RedirectLogEntry = (String, Option<String>, Option<String>, Option<String>);
        let log: Arc<Mutex<Vec<RedirectLogEntry>>> = Arc::new(Mutex::new(Vec::new()));

        let listener_a = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr_a = listener_a.local_addr().unwrap();
        let listener_b = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr_b = listener_b.local_addr().unwrap();

        let log_a1 = log.clone();
        let log_a2 = log.clone();
        let app_a = Router::new()
            .route(
                "/start",
                get(move |headers: HeaderMap| {
                    let log = log_a1.clone();
                    async move {
                        log.lock().unwrap().push((
                            "A:/start".into(),
                            headers
                                .get("authorization")
                                .and_then(|v| v.to_str().ok())
                                .map(str::to_string),
                            headers
                                .get("x-custom-secret")
                                .and_then(|v| v.to_str().ok())
                                .map(str::to_string),
                            headers
                                .get("cookie")
                                .and_then(|v| v.to_str().ok())
                                .map(str::to_string),
                        ));
                        (
                            StatusCode::FOUND,
                            [(LOCATION, format!("http://{}/bounce", addr_b))],
                        )
                    }
                }),
            )
            .route(
                "/final",
                get(move |headers: HeaderMap| {
                    let log = log_a2.clone();
                    async move {
                        log.lock().unwrap().push((
                            "A:/final".into(),
                            headers
                                .get("authorization")
                                .and_then(|v| v.to_str().ok())
                                .map(str::to_string),
                            headers
                                .get("x-custom-secret")
                                .and_then(|v| v.to_str().ok())
                                .map(str::to_string),
                            headers
                                .get("cookie")
                                .and_then(|v| v.to_str().ok())
                                .map(str::to_string),
                        ));
                        (StatusCode::OK, "done")
                    }
                }),
            );

        let log_b = log.clone();
        let app_b = Router::new().route(
            "/bounce",
            get(move |headers: HeaderMap| {
                let log = log_b.clone();
                async move {
                    log.lock().unwrap().push((
                        "B:/bounce".into(),
                        headers
                            .get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .map(str::to_string),
                        headers
                            .get("x-custom-secret")
                            .and_then(|v| v.to_str().ok())
                            .map(str::to_string),
                        headers
                            .get("cookie")
                            .and_then(|v| v.to_str().ok())
                            .map(str::to_string),
                    ));
                    (
                        StatusCode::FOUND,
                        [(LOCATION, format!("http://{}/final", addr_a))],
                    )
                }
            }),
        );

        let srv_a = tokio::spawn(async move {
            let _ = axum::serve(listener_a, app_a).await;
        });
        let srv_b = tokio::spawn(async move {
            let _ = axum::serve(listener_b, app_b).await;
        });

        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let worker = AdaptiveWorker::new(
            0,
            format!("http://{}/start", addr_a),
            0,
            10,
            0,
            None,
            Some("sid=secret".into()),
            Some(format!("http://{}/page", addr_a)),
            None,
        )
        .with_extra_headers(vec![
            ("Authorization".into(), "Bearer top-secret".into()),
            ("X-Custom-Secret".into(), "xyz".into()),
            ("Bad-Header\r\nInjected".into(), "evil".into()),
        ]);

        let resp = worker
            .send_request_with_safe_redirects(&client, "bytes=0-10", None, Duration::from_secs(5))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        let recorded = log.lock().unwrap().clone();
        assert_eq!(recorded.len(), 3);
        assert_eq!(recorded[0].0, "A:/start");
        assert_eq!(recorded[0].1.as_deref(), Some("Bearer top-secret"));
        assert_eq!(recorded[0].2.as_deref(), Some("xyz"));
        assert_eq!(recorded[0].3.as_deref(), Some("sid=secret"));

        assert_eq!(recorded[1].0, "B:/bounce");
        assert_eq!(recorded[1].1, None);
        assert_eq!(recorded[1].2, None);
        assert_eq!(recorded[1].3, None);

        assert_eq!(recorded[2].0, "A:/final");
        assert_eq!(recorded[2].1, None);
        assert_eq!(recorded[2].2, None);
        assert_eq!(recorded[2].3, None);

        srv_a.abort();
        srv_b.abort();
    }
}
