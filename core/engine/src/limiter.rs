use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

#[derive(Clone)]
pub struct TokenBucketLimiter {
    bytes_per_sec: Arc<AtomicU64>,
    burst_ms: u64,
    state: Arc<Mutex<BucketState>>,
}

struct BucketState {
    next_available: Instant,
}

impl TokenBucketLimiter {
    pub fn new(bytes_per_sec: u64) -> Self {
        Self::with_burst(bytes_per_sec, 1000)
    }

    pub fn with_burst(bytes_per_sec: u64, burst_ms: u64) -> Self {
        let burst = burst_ms.max(10);
        Self {
            bytes_per_sec: Arc::new(AtomicU64::new(bytes_per_sec)),
            burst_ms: burst,
            state: Arc::new(Mutex::new(BucketState {
                next_available: Instant::now() - Duration::from_millis(burst),
            })),
        }
    }

    pub fn set_limit(&self, bytes_per_sec: u64) {
        self.bytes_per_sec.store(bytes_per_sec, Ordering::Relaxed);
    }

    pub fn get_limit(&self) -> u64 {
        self.bytes_per_sec.load(Ordering::Relaxed)
    }

    /// Acquires permission to transmit `bytes` amount of data using fair FIFO time-slot
    /// reservation. Completely bypassed (zero locks) when `limit == 0`.
    pub async fn acquire(&self, bytes: u64) {
        let limit = self.bytes_per_sec.load(Ordering::Relaxed);
        if limit == 0 || bytes == 0 {
            return; // 0 = unlimited
        }

        let cost = Duration::from_secs_f64(bytes as f64 / limit as f64);
        let sleep_dur = {
            let mut state = self.state.lock().await;
            let now = Instant::now();
            let burst_floor = now - Duration::from_millis(self.burst_ms);
            let start_at = state.next_available.max(burst_floor);
            state.next_available = start_at + cost;
            state.next_available.saturating_duration_since(now)
        };

        if !sleep_dur.is_zero() {
            tokio::time::sleep(sleep_dur).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_token_bucket_limit() {
        let limiter = TokenBucketLimiter::new(1000); // 1000 bytes/sec
        let t0 = Instant::now();
        limiter.acquire(1000).await;
        // Immediate first burst
        assert!(t0.elapsed() < Duration::from_millis(50));

        // Second burst should throttle for ~1s
        limiter.acquire(1000).await;
        let elapsed = t0.elapsed();
        assert!(elapsed >= Duration::from_millis(900));
    }
}
