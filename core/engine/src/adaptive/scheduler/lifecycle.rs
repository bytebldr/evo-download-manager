use reqwest::Client;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tracing::info;

use super::super::pipeline_writer::PipelinedWriterTx;
use super::super::types::{WorkerStatus, WorkerTelemetry};
use super::super::worker::AdaptiveWorker;
use super::super::worker::AdaptiveWorkerEvent;
use super::{WorkScheduler, WorkerRuntime};
use crate::limiter::TokenBucketLimiter;

impl WorkScheduler {
    pub fn on_worker_finished(&mut self, idx: u32) -> bool {
        // Case 1: `idx` itself is a hedged worker that finished first
        if let Some(victim_idx) = self.runtime.get(&idx).and_then(|rt| rt.hedged_for) {
            if let Some(victim) = self.workers.iter().find(|w| w.idx == victim_idx) {
                let s = victim.get_status();
                if s != WorkerStatus::Completed && s != WorkerStatus::Failed {
                    victim.cancel();
                    victim.set_status(WorkerStatus::Completed);
                    self.hedged_requests_won = self.hedged_requests_won.saturating_add(1);
                    return true;
                }
            }
            return false;
        }

        // Case 2: `idx` is a primary victim whose hedged twin is still running -> cancel twin
        let twin_indices: Vec<u32> = self
            .runtime
            .iter()
            .filter_map(|(&h_idx, rt)| (rt.hedged_for == Some(idx)).then_some(h_idx))
            .collect();

        for h_idx in twin_indices {
            if let Some(twin) = self.workers.iter().find(|w| w.idx == h_idx) {
                twin.cancel();
                twin.set_status(WorkerStatus::Completed);
            }
            if let Some(rt) = self.runtime.get_mut(&h_idx) {
                if let Some(abort) = rt.abort_handle.take() {
                    abort.abort();
                }
            }
        }
        false
    }

    /// Clears hedge pairing when a worker fails without cancelling the surviving twin/primary
    /// or incrementing `hedged_requests_won`.
    pub fn on_worker_failed(&mut self, idx: u32) {
        if let Some(rt) = self.runtime.get_mut(&idx) {
            rt.hedged_for = None;
        }
        for rt in self.runtime.values_mut() {
            if rt.hedged_for == Some(idx) {
                rt.hedged_for = None;
            }
        }
    }

    /// Returns `true` when active workers exceed `target` (e.g. after `ScaleDown`).
    pub fn should_retire_worker(&self, target: u32) -> bool {
        self.active_count() > target.max(1)
    }

    /// Signals excess speculative hedged workers to cancel gracefully (`ScaleDown` / `LimitRate`)
    /// and lowers `target_connections` so non-hedged workers wind down naturally upon completing
    /// their current ranges without ever stranding unowned byte ranges.
    pub fn retire_excess_workers(&mut self, target: u32) -> u32 {
        let clamped_target = target.max(1);
        self.target_connections = clamped_target;
        let active = self.active_count();
        if active <= clamped_target {
            return 0;
        }
        let excess = (active - clamped_target) as usize;

        // Only cancel duplicate hedged workers immediately; non-hedged workers keep their
        // exclusive byte ranges and retire naturally when they finish without replacement.
        let mut candidates: Vec<(u64, u32)> = self
            .workers
            .iter()
            .filter_map(|w| {
                if !w.is_hedged || w.cancelled.load(Ordering::Relaxed) {
                    return None;
                }
                let s = w.get_status();
                if s == WorkerStatus::Completed || s == WorkerStatus::Failed {
                    return None;
                }
                Some((w.bytes_downloaded.load(Ordering::Relaxed), w.idx))
            })
            .collect();

        candidates.sort_unstable();

        let mut retired = 0u32;
        for (_, idx) in candidates.into_iter().take(excess) {
            if let Some(w) = self.workers.iter().find(|w| w.idx == idx) {
                w.cancel();
                retired += 1;
            }
        }
        retired
    }

    /// Checks for stalled workers using monotonic `Instant` timers, aborts hung Tokio tasks,
    /// and respawns a replacement worker for the uncompleted `[pos..=end]` range up to `max_retries`.
    /// Skips cancelled workers and workers currently blocked on disk backpressure (`is_writing_disk`).
    /// In tail phase, stall sensitivity is accelerated to 2s to prevent tail hangs.
    pub fn check_stalled_workers_adaptive(
        &mut self,
        client: &Client,
        writer: &PipelinedWriterTx,
        limiter: Option<TokenBucketLimiter>,
        event_tx: &mpsc::Sender<AdaptiveWorkerEvent>,
        is_tail_phase: bool,
    ) {
        let now = Instant::now();
        let active_workers_count = self
            .workers
            .iter()
            .filter(|w| {
                let s = w.get_status();
                s != WorkerStatus::Completed
                    && s != WorkerStatus::Failed
                    && !w.cancelled.load(Ordering::Relaxed)
            })
            .count();

        let other_receiving = active_workers_count > 1
            && self.workers.iter().any(|w| {
                let s = w.get_status();
                s != WorkerStatus::Completed
                    && s != WorkerStatus::Failed
                    && !w.cancelled.load(Ordering::Relaxed)
                    && self.runtime.get(&w.idx).is_some_and(|rt| {
                        now.saturating_duration_since(rt.last_progress_at) < Duration::from_secs(3)
                    })
            });

        let timeout_secs = if other_receiving {
            3
        } else if is_tail_phase {
            self.stall_timeout.as_secs().clamp(4, 10)
        } else {
            self.stall_timeout.as_secs().max(10)
        };
        let timeout_dur = Duration::from_secs(timeout_secs);

        let mut stalled_indices: Vec<u32> = Vec::new();

        for w in &self.workers {
            let status = w.get_status();
            if status == WorkerStatus::Completed
                || status == WorkerStatus::Failed
                || w.cancelled.load(Ordering::SeqCst)
            {
                continue;
            }

            let cur_pos = w.pos.load(Ordering::Relaxed);
            let cur_bytes = w.bytes_downloaded.load(Ordering::Relaxed);
            let rt = self.runtime.entry(w.idx).or_insert_with(|| WorkerRuntime {
                join_handle: None,
                abort_handle: None,
                last_progress_at: now,
                last_observed_pos: cur_pos,
                last_observed_bytes: cur_bytes,
                hedged_for: None,
            });

            if w.is_writing_disk.load(Ordering::Acquire) {
                // Bound disk-write stall exemption to 60s so a wedged storage device fails cleanly
                if now.saturating_duration_since(rt.last_progress_at) <= Duration::from_secs(60) {
                    continue;
                }
            }

            // Require >= 4 KiB progress to reset stall timer so 31 B/s trickle sockets trigger recovery
            if cur_pos.saturating_sub(rt.last_observed_pos) >= 4096
                || cur_bytes.saturating_sub(rt.last_observed_bytes) >= 4096
            {
                rt.last_observed_pos = cur_pos;
                rt.last_observed_bytes = cur_bytes;
                rt.last_progress_at = now;
                continue;
            }

            if now.saturating_duration_since(rt.last_progress_at) > timeout_dur {
                if let Some(&cool_until) = self.segment_cooldowns.get(&w.start) {
                    if now < cool_until {
                        continue;
                    }
                }
                stalled_indices.push(w.idx);
            }
        }

        for idx in stalled_indices {
            let Some(pos_in_vec) = self.workers.iter().position(|w| w.idx == idx) else {
                continue;
            };
            let w = self.workers[pos_in_vec].clone();
            self.segment_cooldowns
                .insert(w.start, now + Duration::from_secs(10));
            w.is_reconnecting.store(true, Ordering::Release);

            w.cancel();
            if let Some(rt) = self.runtime.get_mut(&idx) {
                if let Some(abort) = rt.abort_handle.take() {
                    abort.abort();
                }
            }

            let cur_pos = w.pos.load(Ordering::SeqCst);
            let cur_end = w.end.load(Ordering::SeqCst);
            if cur_pos > cur_end {
                w.set_status(WorkerStatus::Completed);
                continue;
            }

            // If a hedged worker stalled, simply retire it without spawning a retry loop
            if w.is_hedged {
                w.set_status(WorkerStatus::Failed);
                continue;
            }

            let prev_retries = w.retry_count.fetch_add(1, Ordering::Relaxed);
            if prev_retries >= self.max_retries {
                w.set_status(WorkerStatus::Failed);
                let _ = event_tx.try_send(AdaptiveWorkerEvent::Failed {
                    idx: w.idx,
                    reason: format!(
                        "Worker {} stalled after {} retry attempts",
                        w.idx, prev_retries
                    ),
                });
                continue;
            }

            info!(
                "Stall detected on Worker {} at pos {} (timeout: {}s, tail: {}). Aborting hung task and respawning (attempt {}/{}).",
                w.idx,
                cur_pos,
                timeout_secs,
                is_tail_phase,
                prev_retries + 1,
                self.max_retries
            );

            w.set_status(WorkerStatus::Stalled);
            let _ = event_tx.try_send(AdaptiveWorkerEvent::Stalled { idx: w.idx });

            // Retire the aborted worker slot before spawning the clean replacement
            self.workers.remove(pos_in_vec);
            self.runtime.remove(&idx);
            self.snapshots
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&idx);

            self.spawn_worker_internal(
                w.url.clone(),
                w.start,
                cur_end,
                cur_pos,
                w.etag.clone(),
                w.cookies.clone(),
                w.referer.clone(),
                w.user_agent.clone(),
                client.clone(),
                writer.clone(),
                limiter.clone(),
                event_tx.clone(),
                prev_retries + 1,
                None,
            );
        }
    }

    /// Checks for stalled workers and aborts/respawns hung tasks.
    pub fn check_stalled_workers(
        &mut self,
        client: &Client,
        writer: &PipelinedWriterTx,
        limiter: Option<TokenBucketLimiter>,
        event_tx: &mpsc::Sender<AdaptiveWorkerEvent>,
    ) {
        self.check_stalled_workers_adaptive(client, writer, limiter, event_tx, false);
    }

    pub(super) fn archive_worker_if_transferred(&mut self, w: &AdaptiveWorker) {
        let bytes = w.bytes_downloaded.load(Ordering::Relaxed);
        if bytes == 0 {
            return;
        }
        let status = match w.get_status() {
            WorkerStatus::Connecting | WorkerStatus::Downloading | WorkerStatus::Stalled => {
                WorkerStatus::Completed
            }
            other => other,
        };
        let fbl_raw = w.first_byte_latency_ms.load(Ordering::Relaxed);
        self.archived_workers.insert(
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
        // Keep archived_workers strictly bounded on long downloads with many chunk replacements.
        if self.archived_workers.len() > 32 {
            if let Some((&evict_idx, _)) = self
                .archived_workers
                .iter()
                .min_by_key(|(_, wt)| wt.bytes_downloaded)
            {
                self.archived_workers.remove(&evict_idx);
            }
        }
    }

    /// Prunes a specific worker by `idx` (e.g. a failed worker after its transient error
    /// has been recorded) from `workers` and runtime maps.
    pub fn prune_worker(&mut self, idx: u32) -> bool {
        if let Some(w) = self.workers.iter().find(|w| w.idx == idx).cloned() {
            self.archive_worker_if_transferred(&w);
        }
        let before = self.workers.len();
        self.workers.retain(|w| w.idx != idx);
        let removed = self.workers.len() < before;
        if removed {
            self.runtime.remove(&idx);
            self.snapshots
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&idx);
        }
        removed
    }

    /// Prunes finished (`Completed` / `Failed` / `cancelled`) workers from `workers` and runtime maps
    /// once their downloaded byte ranges have been folded into `RangeSet`.
    pub fn prune_finished_workers(&mut self) -> usize {
        let before = self.workers.len();
        let mut removed_ids = Vec::new();
        let mut to_archive = Vec::new();
        self.workers.retain(|w| {
            let s = w.get_status();
            let keep = s != WorkerStatus::Completed
                && s != WorkerStatus::Failed
                && !w.cancelled.load(Ordering::Relaxed);
            if !keep {
                removed_ids.push(w.idx);
                to_archive.push(w.clone());
            }
            keep
        });

        for w in &to_archive {
            self.archive_worker_if_transferred(w);
        }

        if !removed_ids.is_empty() {
            let mut snaps = self.snapshots.lock().unwrap_or_else(|p| p.into_inner());
            for idx in &removed_ids {
                self.runtime.remove(idx);
                self.worker_mirrors.remove(idx);
                snaps.remove(idx);
            }
        }

        before.saturating_sub(self.workers.len())
    }
}
