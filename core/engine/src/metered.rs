//! Phase 6: Metered / Cellular Mode & Data Usage Tracking

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeteredPolicy {
    pub is_metered: bool,
    pub daily_cap_bytes: Option<u64>,
    pub monthly_cap_bytes: Option<u64>,
    pub warn_above_bytes: Option<u64>,
    pub metered_max_connections: u32,
}

impl Default for MeteredPolicy {
    fn default() -> Self {
        Self {
            is_metered: false,
            daily_cap_bytes: None,
            monthly_cap_bytes: None,
            warn_above_bytes: Some(500 * 1024 * 1024), // 500 MiB warning threshold
            metered_max_connections: 4,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MeteredDecision {
    Allow {
        max_connections: u32,
    },
    WarnLargeDownload {
        size_bytes: u64,
        threshold_bytes: u64,
    },
    PauseCapReached {
        used_bytes: u64,
        cap_bytes: u64,
    },
}

#[derive(Clone, Default)]
pub struct DataUsageTracker {
    metered: Arc<AtomicBool>,
    daily_bytes: Arc<AtomicU64>,
    monthly_bytes: Arc<AtomicU64>,
}

impl DataUsageTracker {
    pub fn new(initially_metered: bool) -> Self {
        Self {
            metered: Arc::new(AtomicBool::new(initially_metered)),
            daily_bytes: Arc::new(AtomicU64::new(0)),
            monthly_bytes: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn set_metered(&self, metered: bool) {
        self.metered.store(metered, Ordering::Release);
    }

    pub fn is_metered(&self) -> bool {
        self.metered.load(Ordering::Acquire)
    }

    pub fn record_bytes(&self, bytes: u64) {
        self.daily_bytes.fetch_add(bytes, Ordering::Relaxed);
        self.monthly_bytes.fetch_add(bytes, Ordering::Relaxed);
    }

    pub fn daily_used_bytes(&self) -> u64 {
        self.daily_bytes.load(Ordering::Acquire)
    }

    pub fn monthly_used_bytes(&self) -> u64 {
        self.monthly_bytes.load(Ordering::Acquire)
    }

    pub fn reset_daily(&self) {
        self.daily_bytes.store(0, Ordering::Release);
    }

    pub fn reset_monthly(&self) {
        self.monthly_bytes.store(0, Ordering::Release);
    }

    pub fn evaluate_download(
        &self,
        policy: &MeteredPolicy,
        requested_size: Option<u64>,
        normal_max_connections: u32,
    ) -> MeteredDecision {
        let metered_active = policy.is_metered || self.is_metered();
        if !metered_active {
            return MeteredDecision::Allow {
                max_connections: normal_max_connections,
            };
        }

        if let Some(cap) = policy.daily_cap_bytes {
            let used = self.daily_used_bytes();
            if used >= cap {
                return MeteredDecision::PauseCapReached {
                    used_bytes: used,
                    cap_bytes: cap,
                };
            }
        }

        if let Some(cap) = policy.monthly_cap_bytes {
            let used = self.monthly_used_bytes();
            if used >= cap {
                return MeteredDecision::PauseCapReached {
                    used_bytes: used,
                    cap_bytes: cap,
                };
            }
        }

        if let (Some(sz), Some(warn_thresh)) = (requested_size, policy.warn_above_bytes) {
            if sz > warn_thresh {
                return MeteredDecision::WarnLargeDownload {
                    size_bytes: sz,
                    threshold_bytes: warn_thresh,
                };
            }
        }

        MeteredDecision::Allow {
            max_connections: normal_max_connections.min(policy.metered_max_connections.max(1)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_metered_mode_clamps_connections_warns_and_pauses_on_cap() {
        let tracker = DataUsageTracker::new(true);
        let policy = MeteredPolicy {
            is_metered: true,
            daily_cap_bytes: Some(1_000_000),
            monthly_cap_bytes: Some(10_000_000),
            warn_above_bytes: Some(500_000),
            metered_max_connections: 4,
        };

        assert_eq!(
            tracker.evaluate_download(&policy, Some(100_000), 64),
            MeteredDecision::Allow { max_connections: 4 }
        );
        assert_eq!(
            tracker.evaluate_download(&policy, Some(800_000), 64),
            MeteredDecision::WarnLargeDownload {
                size_bytes: 800_000,
                threshold_bytes: 500_000
            }
        );

        tracker.record_bytes(1_000_000);
        assert_eq!(
            tracker.evaluate_download(&policy, Some(100_000), 64),
            MeteredDecision::PauseCapReached {
                used_bytes: 1_000_000,
                cap_bytes: 1_000_000
            }
        );
    }
}
