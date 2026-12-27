use reqwest::Client;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tokio::sync::mpsc;
use tracing::info;

use super::super::pipeline_writer::PipelinedWriterTx;
use super::super::types::WorkerStatus;
use super::super::worker::{AdaptiveWorker, AdaptiveWorkerEvent};
use crate::limiter::TokenBucketLimiter;
use super::{
    WorkScheduler, HEDGE_MIN_VICTIM_ETA_SECS, MIN_TAIL_CHUNK_BYTES, STEAL_MIN_VICTIM_ETA_SECS,
};

impl WorkScheduler {
    pub fn claim_next_range(&self, victim_idx: u32, min_chunk: u64) -> Option<(u64, u64)> {
        let target = self.workers.iter().find(|w| w.idx == victim_idx)?;
        let status = target.get_status();
        if status == WorkerStatus::Completed
            || status == WorkerStatus::Failed
            || target.cancelled.load(Ordering::Relaxed)
        {
            return None;
        }

        let cur_end = target.end.load(Ordering::SeqCst);
        let cur_pos = target.pos.load(Ordering::SeqCst);

        if cur_end <= cur_pos {
            return None;
        }
        let remaining = cur_end.saturating_sub(cur_pos).saturating_add(1);
        let min_split_total = min_chunk.saturating_mul(2);
        if remaining < min_split_total {
            return None;
        }

        let stolen_len = remaining / 2;
        if stolen_len < min_chunk || remaining.saturating_sub(stolen_len) < min_chunk {
            return None;
        }

        // Steal from tail: victim keeps [cur_pos ..= cur_end - stolen_len], thief gets [new_end + 1 ..= cur_end]
        let new_target_end = cur_end - stolen_len;

        if target
            .end
            .compare_exchange(cur_end, new_target_end, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return None;
        }

        // Verify victim hasn't already crossed the new end boundary while CAS was executing
        let active_pos = target.pos.load(Ordering::SeqCst);
        if active_pos > new_target_end {
            let _ = target.end.compare_exchange(
                new_target_end,
                cur_end,
                Ordering::SeqCst,
                Ordering::SeqCst,
            );
            return None;
        }

        Some((new_target_end + 1, cur_end))
    }

    fn victim_worth_splitting(&self, victim: &AdaptiveWorker, rem: u64, min_eta_secs: f64) -> bool {
        let status = victim.get_status();
        if status == WorkerStatus::Stalled {
            return true;
        }
        let speed_bytes_sec = victim.speed_bps.load(Ordering::Relaxed) / 8;
        if speed_bytes_sec > 0 {
            let eta_secs = rem as f64 / speed_bytes_sec as f64;
            return eta_secs >= min_eta_secs;
        }
        // Speed not yet measured (e.g. Connecting / early warmup): allow steal if worker has
        // been idle >= 500ms or remaining work exceeds min_chunk_size
        let idle_ms = self
            .runtime
            .get(&victim.idx)
            .map(|rt| rt.last_progress_at.elapsed().as_millis() as u64)
            .unwrap_or(500);
        idle_ms >= 500 || rem >= self.min_chunk_size
    }

    pub(super) fn find_best_steal_candidate(
        &self,
        min_remaining: u64,
        max_remaining: u64,
        min_eta_secs: Option<f64>,
    ) -> Option<(u32, u64)> {
        // Rank in consistent units: ETA (seconds) across workers with measured speed,
        // falling back to raw remaining bytes only when no eligible worker has a measured speed yet.
        let mut best_eta: Option<(u32, u64, f64)> = None;
        let mut best_rem: Option<(u32, u64)> = None;
        for w in &self.workers {
            let s = w.get_status();
            if s == WorkerStatus::Completed
                || s == WorkerStatus::Failed
                || w.is_hedged
                || w.cancelled.load(Ordering::Relaxed)
            {
                continue;
            }
            let rem = w.remaining_bytes();
            if rem < min_remaining || rem > max_remaining {
                continue;
            }
            if let Some(eta_gate) = min_eta_secs {
                if !self.victim_worth_splitting(w, rem, eta_gate) {
                    continue;
                }
            }
            let measured_speed = w.speed_bps.load(Ordering::Relaxed);
            if measured_speed > 0 {
                let eta_secs = (rem as f64) / ((measured_speed as f64 / 8.0).max(128.0));
                match best_eta {
                    None => best_eta = Some((w.idx, rem, eta_secs)),
                    Some((_, _, best_score)) if eta_secs > best_score => {
                        best_eta = Some((w.idx, rem, eta_secs))
                    }
                    _ => {}
                }
            } else {
                match best_rem {
                    None => best_rem = Some((w.idx, rem)),
                    Some((_, prev_rem)) if rem > prev_rem => best_rem = Some((w.idx, rem)),
                    _ => {}
                }
            }
        }
        best_eta.map(|(idx, rem, _)| (idx, rem)).or(best_rem)
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_stolen_worker(
        &mut self,
        victim_idx: u32,
        new_start: u64,
        new_end: u64,
        client: Client,
        writer: PipelinedWriterTx,
        limiter: Option<TokenBucketLimiter>,
        event_tx: mpsc::Sender<AdaptiveWorkerEvent>,
    ) -> Option<Arc<AdaptiveWorker>> {
        let target = self.workers.iter().find(|w| w.idx == victim_idx)?.clone();
        let new_worker = self.spawn_worker(
            target.url.clone(),
            new_start,
            new_end,
            target.etag.clone(),
            target.cookies.clone(),
            target.referer.clone(),
            target.user_agent.clone(),
            client,
            writer,
            limiter,
            event_tx,
        );
        Some(new_worker)
    }

    /// Computes a latency-aware minimum split size from measured worker TTFB and throughput,
    /// clamped to `[256 KiB, 4 MiB]`. Falls back to `self.min_chunk_size` when unmeasured.
    pub fn dynamic_min_split_bytes(&self) -> u64 {
        const MIN_SPLIT: u64 = 256 * 1024;
        const MAX_SPLIT: u64 = 4 * 1024 * 1024;
        let mut ttfb_sum_ms = 0u64;
        let mut ttfb_count = 0u64;
        let mut speed_sum_bps = 0u64;
        let mut speed_count = 0u64;

        for w in &self.workers {
            let ttfb = w.first_byte_latency_ms.load(Ordering::Relaxed);
            if ttfb > 0 && ttfb < u64::MAX {
                ttfb_sum_ms = ttfb_sum_ms.saturating_add(ttfb);
                ttfb_count += 1;
            }
            let spd = w.speed_bps.load(Ordering::Relaxed);
            if spd > 0 {
                speed_sum_bps = speed_sum_bps.saturating_add(spd);
                speed_count += 1;
            }
        }

        if ttfb_count == 0 || speed_count == 0 {
            return self.min_chunk_size.max(MIN_SPLIT);
        }

        let avg_ttfb_secs = (ttfb_sum_ms as f64 / ttfb_count as f64) / 1000.0;
        let avg_bytes_per_sec = (speed_sum_bps as f64 / speed_count as f64) / 8.0;
        // Require a split to hold at least ~3x handshake latency worth of data so fresh sockets pay off.
        let estimated = (avg_bytes_per_sec * avg_ttfb_secs * 3.0) as u64;
        estimated.clamp(MIN_SPLIT, MAX_SPLIT)
    }

    /// Attempts dynamic work stealing within the `target_connections` budget:
    /// splits the second half of the highest-ETA active segment using a latency-aware minimum split.
    pub fn try_steal_work(
        &mut self,
        client: Client,
        writer: PipelinedWriterTx,
        limiter: Option<TokenBucketLimiter>,
        event_tx: mpsc::Sender<AdaptiveWorkerEvent>,
    ) -> Option<Arc<AdaptiveWorker>> {
        if self.active_count() >= self.target_connections {
            return None;
        }

        let min_split = self.dynamic_min_split_bytes();
        let standard_min = min_split.saturating_mul(2);
        let candidate = self
            .find_best_steal_candidate(standard_min, u64::MAX, None)
            .map(|(idx, rem)| (idx, rem, min_split));

        let (victim_idx, _, split_min) = candidate?;
        let (new_start, new_end) = self.claim_next_range(victim_idx, split_min)?;

        info!(
            "Dynamic Work Steal: Worker {} split -> spawning Worker {} for {}-{} ({} KiB stolen)",
            victim_idx,
            self.next_idx,
            new_start,
            new_end,
            new_end.saturating_sub(new_start).saturating_add(1) / 1024
        );

        self.spawn_stolen_worker(
            victim_idx, new_start, new_end, client, writer, limiter, event_tx,
        )
    }

    /// Smart Tail Latency Sniper:
    /// Splits a straggling tail range (`<= max(tail_threshold_bytes, 2 * min_chunk_size)`)
    /// down to 64 KiB micro-chunks when victim ETA exceeds TLS handshake overhead (~750ms)
    /// and within `target_connections` budget.
    pub fn try_tail_snipe(
        &mut self,
        client: Client,
        writer: PipelinedWriterTx,
        limiter: Option<TokenBucketLimiter>,
        event_tx: mpsc::Sender<AdaptiveWorkerEvent>,
        tail_threshold_bytes: u64,
    ) -> Option<Arc<AdaptiveWorker>> {
        if self.active_count() >= self.target_connections {
            return None;
        }

        if let Some(ref gate) = self.host_gate {
            if gate.active_permits() >= gate.max_permits() {
                return None;
            }
        }
        let effective_threshold = tail_threshold_bytes.max(self.min_chunk_size.saturating_mul(2));
        let (victim_idx, rem) = self.find_best_steal_candidate(
            MIN_TAIL_CHUNK_BYTES * 2,
            effective_threshold,
            Some(STEAL_MIN_VICTIM_ETA_SECS),
        )?;

        let (new_start, new_end) = self.claim_next_range(victim_idx, MIN_TAIL_CHUNK_BYTES)?;

        info!(
            "Speculative Tail Latency Sniper: Worker {} straggling with {} KiB left -> Sniped tail range {}-{} ({} KiB) to fresh socket",
            victim_idx,
            rem / 1024,
            new_start,
            new_end,
            new_end.saturating_sub(new_start).saturating_add(1) / 1024
        );

        self.spawn_stolen_worker(
            victim_idx, new_start, new_end, client, writer, limiter, event_tx,
        )
    }

    fn active_hedged_count(&self) -> u32 {
        self.workers
            .iter()
            .filter(|w| {
                w.is_hedged && !w.cancelled.load(Ordering::Relaxed) && {
                    let s = w.get_status();
                    s == WorkerStatus::Connecting
                        || s == WorkerStatus::Downloading
                        || s == WorkerStatus::Stalled
                }
            })
            .count() as u32
    }

    fn is_worker_hedged(&self, victim_idx: u32) -> bool {
        self.runtime
            .values()
            .any(|rt| rt.hedged_for == Some(victim_idx))
            && self.workers.iter().any(|w| {
                let s = w.get_status();
                !w.cancelled.load(Ordering::Relaxed)
                    && (s == WorkerStatus::Connecting
                        || s == WorkerStatus::Downloading
                        || s == WorkerStatus::Stalled)
                    && self.runtime.get(&w.idx).and_then(|rt| rt.hedged_for) == Some(victim_idx)
            })
    }

    /// Speculative Tail Hedging:
    /// Races a duplicate request on a fresh socket for a straggling tail worker without killing
    /// the warm primary socket. Gated by `enable_hedged_requests`, `max_hedged_workers`,
    /// `target_connections + max_hedged_workers`, and victim ETA >= 1.0s.
    pub fn try_hedge_tail(
        &mut self,
        client: Client,
        writer: PipelinedWriterTx,
        limiter: Option<TokenBucketLimiter>,
        event_tx: mpsc::Sender<AdaptiveWorkerEvent>,
        tail_threshold_bytes: u64,
    ) -> Option<Arc<AdaptiveWorker>> {
        if !self.enable_hedged_requests || self.max_hedged_workers == 0 {
            return None;
        }
        if self.active_hedged_count() >= self.max_hedged_workers {
            return None;
        }
        if self.active_count()
            >= self
                .target_connections
                .saturating_add(self.max_hedged_workers)
        {
            return None;
        }

        if let Some(ref gate) = self.host_gate {
            if gate.active_permits() >= gate.max_permits() {
                return None;
            }
        }
        let effective_threshold = tail_threshold_bytes.max(self.min_chunk_size.saturating_mul(2));
        let mut best: Option<(u32, u64)> = None;

        for w in &self.workers {
            if w.is_hedged || w.cancelled.load(Ordering::Relaxed) {
                continue;
            }
            let s = w.get_status();
            if s == WorkerStatus::Completed || s == WorkerStatus::Failed {
                continue;
            }
            let rem = w.remaining_bytes();
            if rem == 0 || rem > effective_threshold {
                continue;
            }
            if self.is_worker_hedged(w.idx) {
                continue;
            }
            if !self.victim_worth_splitting(w, rem, HEDGE_MIN_VICTIM_ETA_SECS) {
                continue;
            }
            match best {
                None => best = Some((w.idx, rem)),
                Some((_, best_rem)) if rem > best_rem => best = Some((w.idx, rem)),
                _ => {}
            }
        }

        let (victim_idx, rem) = best?;
        let target = self.workers.iter().find(|w| w.idx == victim_idx)?.clone();
        let cur_pos = target.pos.load(Ordering::SeqCst);
        let cur_end = target.end.load(Ordering::SeqCst);
        if cur_pos > cur_end {
            return None;
        }

        info!(
            "Speculative Tail Hedge: Worker {} has {} KiB remaining -> hedging range {}-{} on Worker {}",
            victim_idx,
            rem / 1024,
            cur_pos,
            cur_end,
            self.next_idx
        );

        let hedge_worker = self.spawn_worker_internal(
            target.url.clone(),
            cur_pos,
            cur_end,
            cur_pos,
            target.etag.clone(),
            target.cookies.clone(),
            target.referer.clone(),
            target.user_agent.clone(),
            client,
            writer,
            limiter,
            event_tx,
            0,
            Some(victim_idx),
        );

        Some(hedge_worker)
    }

}
