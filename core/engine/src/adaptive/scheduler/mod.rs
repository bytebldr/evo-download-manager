use reqwest::Client;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, Semaphore};
use tokio::task::{AbortHandle, JoinHandle};

use super::host_gate::HostConcurrencyGate;
use super::pipeline_writer::PipelinedWriterTx;
use super::types::WorkerTelemetry;
use super::worker::{AdaptiveWorker, AdaptiveWorkerEvent};
use crate::limiter::TokenBucketLimiter;

pub(super) const MIN_TAIL_CHUNK_BYTES: u64 = 64 * 1024; // 64 KiB micro-chunk
pub(super) const STEAL_MIN_VICTIM_ETA_SECS: f64 = 3.0; // Avoid splitting warm sockets finishing in <3s
pub(super) const HEDGE_MIN_VICTIM_ETA_SECS: f64 = 1.0; // Hedge stragglers with >=1s ETA or stalled
pub(super) const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug)]
pub(super) struct SnapshotState {
    pub(super) last_bytes: u64,
    pub(super) last_ms: u64,
    pub(super) smoothed_bps: f64,
}

#[derive(Debug)]
pub(super) struct WorkerRuntime {
    pub(super) join_handle: Option<JoinHandle<()>>,
    pub(super) abort_handle: Option<AbortHandle>,
    pub(super) last_progress_at: Instant,
    pub(super) last_observed_pos: u64,
    pub(super) last_observed_bytes: u64,
    pub(super) hedged_for: Option<u32>,
}

pub struct WorkScheduler {
    pub workers: Vec<Arc<AdaptiveWorker>>,
    pub(super) next_idx: u32,
    pub(super) min_chunk_size: u64,
    pub(super) stall_timeout: Duration,
    pub(super) request_timeout: Duration,
    pub(super) max_retries: u32,
    pub(super) target_connections: u32,
    pub(super) enable_hedged_requests: bool,
    pub(super) max_hedged_workers: u32,
    pub(super) hedged_requests_won: u32,
    pub(super) started_at: Instant,
    pub(super) last_modified: Option<String>,
    pub(super) total_size: Option<u64>,
    pub(super) paused_until_ms: Arc<AtomicU64>,
    pub(super) host_semaphore: Option<Arc<Semaphore>>,
    pub(super) host_gate: Option<Arc<HostConcurrencyGate>>,
    pub(super) runtime: HashMap<u32, WorkerRuntime>,
    pub(super) snapshots: Mutex<HashMap<u32, SnapshotState>>,
    pub(super) archived_workers: BTreeMap<u32, WorkerTelemetry>,
    pub(super) pending_ranges: BTreeMap<u64, u64>,
    pub(super) worker_mirrors: HashMap<u32, usize>,
    pub(super) segment_cooldowns: HashMap<u64, Instant>,
    pub(super) extra_headers: Vec<(String, String)>,
    pub(super) extra_headers_origin: Option<(String, String, Option<u16>)>,
}

impl WorkScheduler {
    pub fn new(min_chunk_size: u64, stall_timeout: Duration, max_retries: u32) -> Self {
        Self {
            workers: Vec::new(),
            next_idx: 0,
            min_chunk_size,
            stall_timeout,
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
            max_retries,
            target_connections: 64,
            enable_hedged_requests: true,
            max_hedged_workers: 2,
            hedged_requests_won: 0,
            started_at: Instant::now(),
            last_modified: None,
            total_size: None,
            paused_until_ms: Arc::new(AtomicU64::new(0)),
            host_semaphore: None,
            host_gate: None,
            runtime: HashMap::new(),
            snapshots: Mutex::new(HashMap::new()),
            archived_workers: BTreeMap::new(),
            pending_ranges: BTreeMap::new(),
            worker_mirrors: HashMap::new(),
            segment_cooldowns: HashMap::new(),
            extra_headers: Vec::new(),
            extra_headers_origin: None,
        }
    }

    /// Registers custom request headers scoped strictly to `origin_url`'s origin.
    pub fn set_extra_headers(&mut self, origin_url: &str, headers: Vec<(String, String)>) {
        self.extra_headers = headers;
        self.extra_headers_origin = url::Url::parse(origin_url)
            .ok()
            .map(|u| super::worker::origin_key(&u));
    }

    /// Inserts `[start, end]` into the pending range queue, coalescing adjacent/overlapping ranges.
    pub fn return_range(&mut self, start: u64, end: u64) {
        if start > end {
            return;
        }
        let mut new_start = start;
        let mut new_end = end;
        let keys: Vec<u64> = self.pending_ranges.keys().copied().collect();
        for k in keys {
            if let Some(&v) = self.pending_ranges.get(&k) {
                if v.saturating_add(1) >= new_start && k <= new_end.saturating_add(1) {
                    self.pending_ranges.remove(&k);
                    new_start = new_start.min(k);
                    new_end = new_end.max(v);
                }
            }
        }
        self.pending_ranges.insert(new_start, new_end);
    }

    /// Pops a proportional share of the front pending range based on `remaining_slots`,
    /// ensuring workers divide remaining work evenly instead of taking small fixed chunks.
    pub fn pop_proportional_chunk(
        &mut self,
        remaining_slots: u32,
        min_chunk: u64,
    ) -> Option<(u64, u64)> {
        let (&start, &end) = self.pending_ranges.iter().next()?;
        let len = end.saturating_sub(start).saturating_add(1);
        let slots = (remaining_slots as u64).max(1);
        let share = (len / slots).max(min_chunk.max(64 * 1024)).min(len);
        self.pop_pending_chunk(share)
    }

    /// Pops up to `chunk_bytes` from the front of the pending range queue.
    pub fn pop_pending_chunk(&mut self, chunk_bytes: u64) -> Option<(u64, u64)> {
        let (&start, &end) = self.pending_ranges.iter().next()?;
        self.pending_ranges.remove(&start);
        let len = end.saturating_sub(start).saturating_add(1);
        let take = chunk_bytes.max(1);
        if len > take {
            let chunk_end = start.saturating_add(take).saturating_sub(1);
            self.pending_ranges.insert(chunk_end.saturating_add(1), end);
            Some((start, chunk_end))
        } else {
            Some((start, end))
        }
    }

    pub fn pending_ranges_snapshot(&self) -> Vec<(u64, u64)> {
        self.pending_ranges.iter().map(|(&s, &e)| (s, e)).collect()
    }

    pub fn has_pending_ranges(&self) -> bool {
        !self.pending_ranges.is_empty()
    }

    pub fn clear_pending_ranges(&mut self) {
        self.pending_ranges.clear();
    }

    pub fn dynamic_chunk_bytes(
        lane_rate_bps: f64,
        chunk_target_secs: u64,
        min_chunk: u64,
        max_chunk: u64,
    ) -> u64 {
        let lo = min_chunk.max(64 * 1024);
        let hi = max_chunk.max(lo);
        if lane_rate_bps <= 0.0 {
            return (1024 * 1024).clamp(lo, hi);
        }
        let bytes_per_sec = (lane_rate_bps / 8.0).max(1.0) as u64;
        let raw = bytes_per_sec.saturating_mul(chunk_target_secs.max(1));
        let aligned = raw.div_ceil(65536) * 65536;
        aligned.clamp(lo, hi)
    }

    /// Configures download-wide validators, host concurrency semaphore, pause clock, and request timeout
    /// applied to every spawned worker.
    pub fn set_download_context(
        &mut self,
        last_modified: Option<String>,
        total_size: Option<u64>,
        paused_until_ms: Arc<AtomicU64>,
        host_semaphore: Option<Arc<Semaphore>>,
        request_timeout: Duration,
    ) {
        self.last_modified = last_modified;
        self.total_size = total_size;
        self.paused_until_ms = paused_until_ms;
        self.host_semaphore = host_semaphore;
        self.request_timeout = request_timeout;
    }

    pub fn set_target_connections(&mut self, target: u32) {
        self.target_connections = target.max(1);
    }

    pub fn target_connections(&self) -> u32 {
        self.target_connections
    }

    pub fn set_tail_hedging(&mut self, enabled: bool, max_hedged_workers: u32) {
        self.enable_hedged_requests = enabled;
        self.max_hedged_workers = max_hedged_workers;
    }

    pub fn set_request_timeout(&mut self, timeout: Duration) {
        self.request_timeout = timeout;
    }

    pub fn set_paused_until(&mut self, paused_until_ms: Arc<AtomicU64>) {
        self.paused_until_ms = paused_until_ms;
    }

    pub fn set_host_semaphore(&mut self, semaphore: Option<Arc<Semaphore>>) {
        self.host_semaphore = semaphore;
    }

    pub fn set_host_gate(&mut self, gate: Option<Arc<HostConcurrencyGate>>) {
        self.host_gate = gate;
    }

    pub fn hedged_requests_won(&self) -> u32 {
        self.hedged_requests_won
    }

    /// Monotonic elapsed milliseconds since this scheduler was created.
    pub fn elapsed_ms(&self) -> u64 {
        self.started_at.elapsed().as_millis() as u64
    }

    /// Spawns an initial worker for a byte range.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_worker(
        &mut self,
        url: String,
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
        self.spawn_worker_at(
            url, start, end, start, etag, cookies, referer, user_agent, client, writer, limiter,
            event_tx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn_worker_at(
        &mut self,
        url: String,
        start: u64,
        end: u64,
        pos: u64,
        etag: Option<String>,
        cookies: Option<String>,
        referer: Option<String>,
        user_agent: Option<String>,
        client: Client,
        writer: PipelinedWriterTx,
        limiter: Option<TokenBucketLimiter>,
        event_tx: mpsc::Sender<AdaptiveWorkerEvent>,
    ) -> Arc<AdaptiveWorker> {
        self.spawn_worker_internal(
            url, start, end, pos, etag, cookies, referer, user_agent, client, writer, limiter,
            event_tx, 0, None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn spawn_worker_internal(
        &mut self,
        url: String,
        start: u64,
        end: u64,
        pos: u64,
        etag: Option<String>,
        cookies: Option<String>,
        referer: Option<String>,
        user_agent: Option<String>,
        client: Client,
        writer: PipelinedWriterTx,
        limiter: Option<TokenBucketLimiter>,
        event_tx: mpsc::Sender<AdaptiveWorkerEvent>,
        initial_retries: u32,
        hedged_for: Option<u32>,
    ) -> Arc<AdaptiveWorker> {
        // Monotonic worker ID prevents ABA races from stale events queued on event_rx.
        let idx = self.next_idx;
        self.next_idx = self.next_idx.saturating_add(1);

        let worker_extra_headers = if !self.extra_headers.is_empty()
            && self.extra_headers_origin.as_ref().is_some_and(|orig| {
                url::Url::parse(&url)
                    .ok()
                    .map(|u| super::worker::origin_key(&u))
                    .as_ref()
                    == Some(orig)
            }) {
            self.extra_headers.clone()
        } else {
            Vec::new()
        };
        let initial_pos = pos.clamp(start, end.saturating_add(1));
        let worker = Arc::new(
            AdaptiveWorker::new(
                idx,
                url,
                start,
                end,
                initial_pos,
                etag,
                cookies,
                referer,
                user_agent,
            )
            .with_extra_headers(worker_extra_headers)
            .with_last_modified(self.last_modified.clone())
            .with_total_size(self.total_size)
            .with_paused_until(self.paused_until_ms.clone())
            .with_host_semaphore(self.host_semaphore.clone())
            .with_host_gate(self.host_gate.clone())
            .with_spawn_delay(Duration::ZERO)
            .with_hedged(hedged_for.is_some()),
        );
        if initial_retries > 0 {
            worker.retry_count.store(initial_retries, Ordering::Relaxed);
        }

        self.workers.push(worker.clone());

        let now = Instant::now();
        let now_ms = self.elapsed_ms();
        self.snapshots
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(
                idx,
                SnapshotState {
                    last_bytes: 0,
                    last_ms: now_ms,
                    smoothed_bps: 0.0,
                },
            );

        let w_clone = worker.clone();
        let stall = self.stall_timeout;
        let req_timeout = self.request_timeout;
        let retries = self.max_retries;

        let join_handle = tokio::spawn(async move {
            w_clone
                .run(
                    client,
                    writer,
                    limiter,
                    event_tx,
                    crate::adaptive::worker::WorkerLimits {
                        stall_timeout: stall,
                        request_timeout: req_timeout,
                        max_retries: retries,
                    },
                )
                .await;
        });
        let abort_handle = join_handle.abort_handle();

        self.runtime.insert(
            idx,
            WorkerRuntime {
                join_handle: Some(join_handle),
                abort_handle: Some(abort_handle),
                last_progress_at: now,
                last_observed_pos: initial_pos,
                last_observed_bytes: 0,
                hedged_for,
            },
        );

        worker
    }
}

mod lifecycle;
mod metrics;
mod stealing;

#[cfg(test)]
mod tests;
