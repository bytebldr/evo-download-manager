use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Notify, Semaphore};

use super::host_gate::HostConcurrencyGate;
use super::types::{TransportProtocol, WorkerStatus};
use crate::limiter::TokenBucketLimiter;

mod helpers;
mod io;
mod run;

pub(crate) use helpers::{epoch_ms_now, normalize_etag, origin_key, protocol_from_version};
pub use helpers::{parse_content_range, parse_retry_after};
pub use run::WorkerLimits;

pub(super) const WRITE_STAGING_THRESHOLD: usize = 128 * 1024; // 128 KiB coalescing buffer (halves peak RAM at 64 workers)
pub(super) const MAX_STAGING_AGE: Duration = Duration::from_millis(150);
pub(super) const SUSTAINED_PROGRESS_RESET_BYTES: u64 = 256 * 1024; // 256 KiB resets retry counter
pub(super) const MAX_RETRY_AFTER_SECS: u64 = 120;
pub(super) const MAX_REDIRECTS: usize = 10;

pub enum AdaptiveWorkerEvent {
    Progress {
        idx: u32,
        bytes_read: u64,
        range_start: u64,
        range_end: u64,
    },
    ProtocolDetected {
        idx: u32,
        protocol: TransportProtocol,
    },
    TtfbMeasured {
        idx: u32,
        ttfb: Duration,
    },
    FirstByte {
        idx: u32,
    },
    ServerIgnoredRange {
        idx: u32,
    },
    ETagChanged {
        idx: u32,
        old_etag: String,
        new_etag: String,
    },
    LastModifiedChanged {
        idx: u32,
        old_last_modified: String,
        new_last_modified: String,
    },
    RateLimited {
        idx: u32,
        status_code: u16,
        retry_after: Option<Duration>,
    },
    TransientError {
        idx: u32,
    },
    Stalled {
        idx: u32,
    },
    Done {
        idx: u32,
    },
    Failed {
        idx: u32,
        reason: String,
    },
}

pub(super) enum FlushOutcome {
    Continue,
    HitBoundary,
    RetryableError,
    FatalDiskFull,
}

#[derive(Clone)]

pub struct AdaptiveWorker {
    pub idx: u32,
    pub url: String,
    pub start: u64,
    pub end: Arc<AtomicU64>,
    pub pos: Arc<AtomicU64>,
    pub bytes_downloaded: Arc<AtomicU64>,
    pub last_activity_ms: Arc<AtomicU64>,
    pub first_byte_latency_ms: Arc<AtomicU64>,
    pub first_byte_at_ms: Arc<AtomicU64>,
    pub last_bytes_epoch_ms: Arc<AtomicU64>,
    pub status: Arc<AtomicU8>,
    pub retry_count: Arc<AtomicU32>,
    pub speed_bps: Arc<AtomicU64>,
    pub last_snapshot_bytes: Arc<AtomicU64>,
    pub last_snapshot_ms: Arc<AtomicU64>,
    pub http_version_code: Arc<AtomicU8>,
    pub last_status_code: Arc<AtomicU32>,
    pub longest_chunk_gap_ms: Arc<AtomicU64>,
    pub disk_write_wait_ms: Arc<AtomicU64>,
    pub even_limiter: Arc<TokenBucketLimiter>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub total_size: Option<u64>,
    pub cancelled: Arc<AtomicBool>,
    pub cancel_notify: Arc<Notify>,
    pub is_reconnecting: Arc<AtomicBool>,
    pub is_writing_disk: Arc<AtomicBool>,
    pub paused_until_ms: Arc<AtomicU64>,
    pub host_semaphore: Option<Arc<Semaphore>>,
    pub host_gate: Option<Arc<HostConcurrencyGate>>,
    pub spawn_delay: Duration,
    pub is_hedged: bool,
    pub mirror_id: usize,
    pub cookies: Option<String>,
    pub referer: Option<String>,
    pub user_agent: Option<String>,
    pub extra_headers: Vec<(String, String)>,
}

impl AdaptiveWorker {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        idx: u32,
        url: String,
        start: u64,
        end: u64,
        pos: u64,
        etag: Option<String>,
        cookies: Option<String>,
        referer: Option<String>,
        user_agent: Option<String>,
    ) -> Self {
        let now = epoch_ms_now();
        Self {
            idx,
            url,
            start,
            end: Arc::new(AtomicU64::new(end)),
            pos: Arc::new(AtomicU64::new(pos)),
            bytes_downloaded: Arc::new(AtomicU64::new(0)),
            last_activity_ms: Arc::new(AtomicU64::new(now)),
            first_byte_latency_ms: Arc::new(AtomicU64::new(u64::MAX)),
            first_byte_at_ms: Arc::new(AtomicU64::new(0)),
            last_bytes_epoch_ms: Arc::new(AtomicU64::new(0)),
            status: Arc::new(AtomicU8::new(0)), // 0 = Connecting
            retry_count: Arc::new(AtomicU32::new(0)),
            speed_bps: Arc::new(AtomicU64::new(0)),
            last_snapshot_bytes: Arc::new(AtomicU64::new(0)),
            last_snapshot_ms: Arc::new(AtomicU64::new(now)),
            http_version_code: Arc::new(AtomicU8::new(0)),
            last_status_code: Arc::new(AtomicU32::new(0)),
            longest_chunk_gap_ms: Arc::new(AtomicU64::new(0)),
            disk_write_wait_ms: Arc::new(AtomicU64::new(0)),
            even_limiter: Arc::new(TokenBucketLimiter::with_burst(0, 100)),
            etag,
            last_modified: None,
            total_size: None,
            cancelled: Arc::new(AtomicBool::new(false)),
            cancel_notify: Arc::new(Notify::new()),
            is_reconnecting: Arc::new(AtomicBool::new(false)),
            is_writing_disk: Arc::new(AtomicBool::new(false)),
            paused_until_ms: Arc::new(AtomicU64::new(0)),
            host_semaphore: None,
            host_gate: None,
            spawn_delay: Duration::ZERO,
            is_hedged: false,
            mirror_id: 0,
            cookies,
            referer,
            user_agent,
            extra_headers: Vec::new(),
        }
    }

    pub fn with_extra_headers(mut self, extra_headers: Vec<(String, String)>) -> Self {
        self.extra_headers = extra_headers;
        self
    }

    pub fn with_last_modified(mut self, last_modified: Option<String>) -> Self {
        self.last_modified = last_modified;
        self
    }

    pub fn with_total_size(mut self, total_size: Option<u64>) -> Self {
        self.total_size = total_size;
        self
    }

    pub fn with_paused_until(mut self, paused_until_ms: Arc<AtomicU64>) -> Self {
        self.paused_until_ms = paused_until_ms;
        self
    }

    pub fn with_host_semaphore(mut self, host_semaphore: Option<Arc<Semaphore>>) -> Self {
        self.host_semaphore = host_semaphore;
        self
    }

    pub fn with_host_gate(mut self, host_gate: Option<Arc<HostConcurrencyGate>>) -> Self {
        self.host_gate = host_gate;
        self
    }

    pub fn with_mirror_id(mut self, mirror_id: usize) -> Self {
        self.mirror_id = mirror_id;
        self
    }

    pub fn with_spawn_delay(mut self, delay: Duration) -> Self {
        self.spawn_delay = delay;
        self
    }

    pub fn with_hedged(mut self, is_hedged: bool) -> Self {
        self.is_hedged = is_hedged;
        self
    }

    /// Marks this worker cancelled and wakes any waiting `Notify` listeners immediately.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.cancel_notify.notify_waiters();
    }

    pub fn get_status(&self) -> WorkerStatus {
        let base = match self.status.load(Ordering::Relaxed) {
            0 => WorkerStatus::Connecting,
            1 => WorkerStatus::Downloading,
            2 => WorkerStatus::Stalled,
            3 => WorkerStatus::Completed,
            _ => WorkerStatus::Failed,
        };
        if self.is_reconnecting.load(Ordering::Relaxed)
            && matches!(base, WorkerStatus::Connecting | WorkerStatus::Downloading)
        {
            WorkerStatus::Stalled
        } else {
            base
        }
    }

    pub fn set_status(&self, status: WorkerStatus) {
        let val = match status {
            WorkerStatus::Connecting => 0,
            WorkerStatus::Downloading => 1,
            WorkerStatus::Stalled => 2,
            WorkerStatus::Completed => 3,
            WorkerStatus::Failed => 4,
        };
        self.status.store(val, Ordering::Relaxed);
    }

    pub fn remaining_bytes(&self) -> u64 {
        let pos = self.pos.load(Ordering::Relaxed);
        let end = self.end.load(Ordering::Relaxed);
        if end >= pos {
            end.saturating_sub(pos).saturating_add(1)
        } else {
            0
        }
    }

    pub fn mark_activity(&self) {
        self.last_activity_ms
            .store(epoch_ms_now(), Ordering::Relaxed);
    }

    pub fn is_stalled(&self, timeout_secs: u64) -> bool {
        if self.get_status() == WorkerStatus::Completed
            || self.get_status() == WorkerStatus::Failed
            || self.is_reconnecting.load(Ordering::Relaxed)
        {
            return false;
        }
        let now = epoch_ms_now();
        let last = self.last_activity_ms.load(Ordering::Relaxed);
        now.saturating_sub(last) > (timeout_secs * 1000)
    }
}

#[cfg(test)]
mod tests;
