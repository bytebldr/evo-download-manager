use reqwest::Client;
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tokio::sync::mpsc;

use super::super::pipeline_writer::PipelinedWriterTx;
use super::super::types::{WorkerStatus, WorkerTelemetry};
use super::super::worker::AdaptiveWorker;
use super::super::worker::AdaptiveWorkerEvent;
use super::{SnapshotState, WorkScheduler};
use crate::limiter::TokenBucketLimiter;

impl WorkScheduler {
    pub fn active_count(&self) -> u32 {
        self.workers
            .iter()
            .filter(|w| {
                if w.cancelled.load(Ordering::Relaxed) {
                    return false;
                }
                let s = w.get_status();
                s == WorkerStatus::Connecting
                    || s == WorkerStatus::Downloading
                    || s == WorkerStatus::Stalled
            })
            .count() as u32
    }

    /// Returns `(open_workers, active_workers)` where `open_workers` are non-cancelled
    /// Connecting/Downloading/Stalled workers and `active_workers` received bytes within `window_ms`.
    pub fn open_and_active_counts(&self, now_ms: u64, window_ms: u64) -> (u32, u32) {
        let mut open = 0u32;
        let mut active = 0u32;
        for w in &self.workers {
            if w.cancelled.load(Ordering::Relaxed) {
                continue;
            }
            let s = w.get_status();
            if s == WorkerStatus::Connecting
                || s == WorkerStatus::Downloading
                || s == WorkerStatus::Stalled
            {
                open += 1;
                let last_b = w.last_bytes_epoch_ms.load(Ordering::Relaxed);
                if last_b > 0 && now_ms.saturating_sub(last_b) <= window_ms {
                    active += 1;
                }
            }
        }
        (open, active)
    }

    pub fn total_retries(&self) -> u32 {
        let archived: u32 = self.archived_workers.values().map(|w| w.retry_count).sum();
        let live: u32 = self
            .workers
            .iter()
            .map(|w| w.retry_count.load(Ordering::Relaxed))
            .sum();
        archived.saturating_add(live)
    }

    pub fn active_error_count(&self) -> u32 {
        self.workers
            .iter()
            .filter(|w| w.get_status() == WorkerStatus::Failed)
            .count() as u32
    }

    pub fn disk_blocked_count(&self) -> u32 {
        self.workers
            .iter()
            .filter(|w| {
                !w.cancelled.load(Ordering::Relaxed) && w.is_writing_disk.load(Ordering::Relaxed)
            })
            .count() as u32
    }

    /// Returns `(idx, speed_bps, mirror_id)` for active workers that have received their first byte
    /// and been delivering for at least `warmup_ms`.
    pub fn warm_lane_rates(&self, now_ms: u64, warmup_ms: u64) -> Vec<(u32, f64, usize)> {
        self.workers
            .iter()
            .filter_map(|w| {
                if w.cancelled.load(Ordering::Relaxed) || w.is_hedged {
                    return None;
                }
                let s = w.get_status();
                if s != WorkerStatus::Downloading && s != WorkerStatus::Connecting {
                    return None;
                }
                let fb = w.first_byte_at_ms.load(Ordering::Relaxed);
                if fb == 0 || now_ms.saturating_sub(fb) < warmup_ms {
                    return None;
                }
                let bps = w.speed_bps.load(Ordering::Relaxed) as f64;
                let mirror_id = self.worker_mirror(w.idx);
                Some((w.idx, bps, mirror_id))
            })
            .collect()
    }

    /// Checks whether a probe worker has warmed up (received first byte and delivered for >= `warmup_ms`,
    /// or completed >= 64 KiB).
    pub fn is_worker_warm_or_done(&self, idx: u32, now_ms: u64, warmup_ms: u64) -> Option<bool> {
        let w = self.workers.iter().find(|w| w.idx == idx)?;
        let s = w.get_status();
        if s == WorkerStatus::Failed || w.cancelled.load(Ordering::Relaxed) {
            return Some(false);
        }
        if s == WorkerStatus::Completed {
            return Some(w.bytes_downloaded.load(Ordering::Relaxed) >= 64 * 1024);
        }
        let fb = w.first_byte_at_ms.load(Ordering::Relaxed);
        if fb > 0 && now_ms.saturating_sub(fb) >= warmup_ms {
            Some(true)
        } else {
            None
        }
    }

    /// Closes a specific worker cleanly, returning any uncompleted `[pos..=end]` range
    /// to `pending_ranges` before cancelling it.
    pub fn close_worker_and_requeue(&mut self, idx: u32) -> bool {
        let Some(w) = self.workers.iter().find(|w| w.idx == idx).cloned() else {
            return false;
        };
        let pos = w.pos.load(Ordering::SeqCst);
        let end = w.end.load(Ordering::SeqCst);
        w.end.store(pos.saturating_sub(1), Ordering::SeqCst);
        w.cancel();
        if pos <= end {
            self.return_range(pos, end);
        }
        true
    }

    /// Closes the slowest active non-hedged worker (preferring warm workers) and returns its
    /// remaining range to `pending_ranges`.
    pub fn close_slowest_worker_and_requeue(&mut self) -> Option<u32> {
        let mut slowest: Option<(u64, u32)> = None;
        for w in &self.workers {
            if w.cancelled.load(Ordering::Relaxed) || w.is_hedged {
                continue;
            }
            let s = w.get_status();
            if s == WorkerStatus::Completed || s == WorkerStatus::Failed {
                continue;
            }
            let spd = w.speed_bps.load(Ordering::Relaxed);
            match slowest {
                None => slowest = Some((spd, w.idx)),
                Some((best_spd, _)) if spd < best_spd => slowest = Some((spd, w.idx)),
                _ => {}
            }
        }
        let (_, idx) = slowest?;
        if self.close_worker_and_requeue(idx) {
            Some(idx)
        } else {
            None
        }
    }

    pub fn worker_mirror(&self, idx: u32) -> usize {
        self.worker_mirrors.get(&idx).copied().unwrap_or(0)
    }

    pub fn active_lanes_for_mirror(&self, mirror_id: usize) -> u32 {
        self.workers
            .iter()
            .filter(|w| {
                !w.cancelled.load(Ordering::Relaxed)
                    && self.worker_mirror(w.idx) == mirror_id
                    && matches!(
                        w.get_status(),
                        WorkerStatus::Connecting
                            | WorkerStatus::Downloading
                            | WorkerStatus::Stalled
                    )
            })
            .count() as u32
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn_worker_on_mirror(
        &mut self,
        url: String,
        mirror_id: usize,
        start: u64,
        end: u64,
        etag: Option<String>,
        cookies: Option<String>,
        referer: Option<String>,
        user_agent: Option<String>,
        client: Client,
        writer: PipelinedWriterTx,
        limiter: Option<TokenBucketLimiter>,
        event_tx: mpsc::Sender<AdaptiveWorkerEvent>,
    ) -> Arc<AdaptiveWorker> {
        let w = self.spawn_worker(
            url, start, end, etag, cookies, referer, user_agent, client, writer, limiter, event_tx,
        );
        self.worker_mirrors.insert(w.idx, mirror_id);
        w
    }

    pub fn cancel_all(&self) {
        for w in &self.workers {
            w.cancel();
        }
    }

    pub fn abort_all(&mut self) {
        self.cancel_all();
        for rt in self.runtime.values_mut() {
            if let Some(abort) = rt.abort_handle.take() {
                abort.abort();
            }
        }
    }

    pub fn cancel_all_except(&self, keep_idx: u32) {
        for w in &self.workers {
            if w.idx != keep_idx {
                w.cancel();
            }
        }
    }

    /// Awaits all spawned worker tasks to finish after cancellation or completion,
    /// providing a clean join barrier before flushing/closing the writer or persisting state.
    pub async fn join_all(&mut self) {
        let mut handles = Vec::new();
        for rt in self.runtime.values_mut() {
            if let Some(jh) = rt.join_handle.take() {
                handles.push(jh);
            }
        }
        for jh in handles {
            let _ = jh.await;
        }
    }

    fn top_archived_workers(&self) -> BTreeMap<u32, WorkerTelemetry> {
        let mut archived: Vec<WorkerTelemetry> = self.archived_workers.values().cloned().collect();
        if archived.len() > 16 {
            archived.select_nth_unstable_by_key(15, |a| std::cmp::Reverse(a.bytes_downloaded));
            archived.truncate(16);
        }
        archived.into_iter().map(|w| (w.idx, w)).collect()
    }

    pub fn set_even_mode_cap(&self, cap_bytes_per_sec: u64) {
        for w in &self.workers {
            w.even_limiter.set_limit(cap_bytes_per_sec);
        }
    }

    /// Returns a monotonic, read-safe telemetry snapshot without dropping bytes on `delta_t == 0`.
    /// Shows live workers while active so archived/replaced rows never bury active streams.
    pub fn get_telemetry_snapshot(&self) -> Vec<WorkerTelemetry> {
        let now_ms = self.elapsed_ms();
        let mut snaps = self.snapshots.lock().unwrap_or_else(|p| p.into_inner());
        let mut merged = if self.workers.is_empty() {
            self.top_archived_workers()
        } else {
            BTreeMap::new()
        };

        for w in &self.workers {
            let start = w.start;
            let end = w.end.load(Ordering::Relaxed);
            let pos = w.pos.load(Ordering::Relaxed);
            let bytes = w.bytes_downloaded.load(Ordering::Relaxed);

            let state = snaps.entry(w.idx).or_insert(SnapshotState {
                last_bytes: bytes,
                last_ms: now_ms,
                smoothed_bps: 0.0,
            });

            let delta_bytes = bytes.saturating_sub(state.last_bytes);
            let delta_t = now_ms.saturating_sub(state.last_ms);
            let speed_bps =
                if let Some(instant_bps) = delta_bytes.saturating_mul(8000).checked_div(delta_t) {
                    state.last_bytes = bytes;
                    state.last_ms = now_ms;
                    // 2s moving average (EWMA over 250ms samples) for UI stability; raw 250ms sample stays in debug log
                    let alpha = ((delta_t as f64) / 2000.0).clamp(0.05, 0.5);
                    if state.smoothed_bps == 0.0 {
                        state.smoothed_bps = instant_bps as f64;
                    } else {
                        state.smoothed_bps =
                            alpha * (instant_bps as f64) + (1.0 - alpha) * state.smoothed_bps;
                    }
                    let avg_bps = state.smoothed_bps.round() as u64;
                    w.speed_bps.store(avg_bps, Ordering::Relaxed);
                    avg_bps
                } else {
                    // Read-safe on rapid calls within the same millisecond: keep last_bytes intact
                    w.speed_bps.load(Ordering::Relaxed)
                };

            let fbl_raw = w.first_byte_latency_ms.load(Ordering::Relaxed);
            let http_version = match w.http_version_code.load(Ordering::Relaxed) {
                1 => "HTTP/1.1".to_string(),
                2 => "HTTP/2".to_string(),
                3 => "HTTP/3".to_string(),
                _ => "unknown".to_string(),
            };
            let raw_status = w.last_status_code.load(Ordering::Relaxed);
            let last_status_code = if raw_status == 0 {
                None
            } else {
                Some(raw_status as u16)
            };
            let longest_chunk_gap_ms = w.longest_chunk_gap_ms.load(Ordering::Relaxed);
            let disk_write_wait_ms = w.disk_write_wait_ms.load(Ordering::Relaxed);
            let retry_count = w.retry_count.load(Ordering::Relaxed);

            tracing::debug!(
                target: "edm_core::adaptive::conn_telemetry",
                worker_id = w.idx,
                range_start = start,
                range_end = end,
                pos = pos,
                bytes_window = delta_bytes,
                window_ms = delta_t,
                http_version = %http_version,
                ttfb_ms = ?(if fbl_raw == u64::MAX { None } else { Some(fbl_raw) }),
                longest_gap_ms = longest_chunk_gap_ms,
                reconnects = retry_count,
                status = ?last_status_code,
                disk_wait_ms = disk_write_wait_ms,
                "conn telemetry"
            );

            merged.insert(
                w.idx,
                WorkerTelemetry {
                    idx: w.idx,
                    start,
                    end,
                    pos,
                    bytes_downloaded: bytes,
                    speed_bps,
                    bytes_per_sec: speed_bps / 8,
                    first_byte_latency_ms: if fbl_raw == u64::MAX {
                        None
                    } else {
                        Some(fbl_raw)
                    },
                    last_byte_at_ms: w.last_bytes_epoch_ms.load(Ordering::Relaxed),
                    status: w.get_status(),
                    retry_count,
                    http_version,
                    last_status_code,
                    longest_chunk_gap_ms,
                    disk_write_wait_ms,
                    bytes_last_250ms: delta_bytes,
                },
            );
        }

        merged.into_values().collect()
    }

    /// Returns the final telemetry snapshot on download completion, preserving all workers
    /// that actually transferred data (including mid-download scaled and completed workers).
    pub fn get_final_telemetry_snapshot(&self) -> Vec<WorkerTelemetry> {
        let mut merged = self.top_archived_workers();

        for w in &self.workers {
            let bytes = w.bytes_downloaded.load(Ordering::Relaxed);
            if bytes == 0 && !merged.is_empty() {
                continue;
            }
            let status = match w.get_status() {
                WorkerStatus::Failed => WorkerStatus::Failed,
                _ => WorkerStatus::Completed,
            };
            let fbl_raw = w.first_byte_latency_ms.load(Ordering::Relaxed);
            merged.insert(
                w.idx,
                WorkerTelemetry {
                    idx: w.idx,
                    start: w.start,
                    end: w.end.load(Ordering::Relaxed),
                    pos: w.pos.load(Ordering::Relaxed),
                    bytes_downloaded: bytes,
                    speed_bps: 0,
                    bytes_per_sec: 0,
                    first_byte_latency_ms: if fbl_raw == u64::MAX {
                        None
                    } else {
                        Some(fbl_raw)
                    },
                    last_byte_at_ms: w.last_bytes_epoch_ms.load(Ordering::Relaxed),
                    status,
                    retry_count: w.retry_count.load(Ordering::Relaxed),
                    ..Default::default()
                },
            );
        }

        let transferred: Vec<WorkerTelemetry> = merged
            .values()
            .filter(|w| w.bytes_downloaded > 0)
            .cloned()
            .collect();
        if transferred.is_empty() {
            merged.into_values().collect()
        } else {
            transferred
        }
    }
}
