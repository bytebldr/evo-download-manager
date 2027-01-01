use std::collections::VecDeque;
use std::time::{Duration, Instant};
use tracing::debug;

use super::types::{
    AccelerationMode, AccelerationProfile, AdaptiveConfig, BottleneckClass, ControllerPhase,
    TransportProtocol,
};

pub const CONNECTION_STEPS: &[u32] = &[1, 4, 8, 12, 16, 24, 32, 48, 64];

pub(super) const HTTP2_DEFAULT_MAX_CONNECTIONS: u32 = 16;
const TRANSIENT_ERROR_WINDOW: Duration = Duration::from_secs(10);
pub(super) const TRANSIENT_ERROR_THRESHOLD: usize = 3;
pub(super) const RTT_BUFFERBLOAT_FLOOR: Duration = Duration::from_millis(30);
pub(super) const RTT_BUFFERBLOAT_MULTIPLIER: f64 = 2.5;
const DECISION_LOG_CAP: usize = 64;

/// Pure telemetry window input for `AdaptiveController`.
#[derive(Debug, Clone, Default)]
pub struct ControllerSample {
    pub bytes_transferred: u64,
    pub sample_duration: Duration,
    pub active_error_count: u32,
    pub has_http_429: bool,
    pub retry_after: Option<Duration>,
    pub sample_rtt: Option<Duration>,
    pub gate_contended: bool,
    pub open_workers: u32,
    pub active_workers: u32,
    pub user_limiter_active: bool,
    pub disk_backpressured: bool,
    pub probe_warm: bool,
    pub probe_failed: bool,
    pub warm_lanes: u32,
    pub median_conn_bps: f64,
    pub file_size: Option<u64>,
    pub global_budget_share: Option<u32>,
    pub mirror_total_cap: Option<u32>,
    pub immediate_connect_reset: bool,
}

pub(super) fn cut_rate_limit(current: u32, min_allowed: u32) -> u32 {
    if current <= min_allowed {
        return min_allowed;
    }
    let reduced = if current <= 8 {
        current.saturating_sub(1)
    } else {
        ((current as f64) * 0.75).floor() as u32
    };
    reduced.min(current.saturating_sub(1)).max(min_allowed)
}

pub fn next_step_up(current: u32, max: u32) -> u32 {
    current.saturating_add(1).min(max)
}

pub fn next_step_down(current: u32, min: u32) -> u32 {
    current.saturating_sub(1).max(min)
}

pub fn smooth_step_down(current: u32, min: u32) -> u32 {
    if current <= min {
        return min;
    }
    let step = (current / 6).max(1);
    current.saturating_sub(step).max(min)
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReprobeDirection {
    Up,
    Down,
}

#[derive(Debug)]
pub struct AdaptiveController {
    pub(super) config: AdaptiveConfig,
    pub(super) protocol: TransportProtocol,
    pub(super) http2_cap: u32,
    pub(super) stable_target: u32,
    pub(super) current_connections: u32,
    pub(super) mode: AccelerationMode,
    pub(super) phase: ControllerPhase,
    pub(super) started_at: Instant,
    pub(super) last_adjustment: Instant,
    pub(super) window_started_at: Instant,
    pub(super) window_bytes: u64,
    pub(super) window_secs: f64,
    pub(super) rolling_throughput_bps: f64,
    pub(super) peak_throughput_bps: f64,
    pub(super) peak_windows: VecDeque<f64>,
    pub(super) step_history: VecDeque<(u32, f64)>,
    pub(super) knee_history: Vec<(u32, f64)>,
    pub(super) ramp_fail_streak: u32,
    pub(super) search_target_knee: Option<u32>,
    pub(super) probe_waiting_warmup: bool,
    pub(super) probe_started_at: Instant,
    pub(super) baseline_rtt: Option<Duration>,
    pub(super) rtt_high_streak: u32,
    pub(super) collapse_streak: u32,
    pub(super) held_baseline_bps: f64,
    pub(super) held_peak_bps: f64,
    pub(super) last_reprobe_at: Instant,
    #[allow(dead_code)]
    pub(super) reprobe_dir: ReprobeDirection,
    pub(super) reprobe_from: u32,
    pub(super) reprobe_confirm_windows: u32,
    pub(super) reprobe_window_sum_bps: f64,
    pub(super) limited_until: Option<Instant>,
    pub(super) transient_errors: VecDeque<Instant>,
    pub(super) consecutive_connect_resets: u32,
    pub(super) is_resumable_range: bool,
    pub(super) status_reason: String,
    pub(super) bottleneck: BottleneckClass,
    pub(super) last_slope: f64,
    pub(super) last_fair_bps: f64,
    pub(super) last_median_conn_bps: f64,
    pub(super) last_warm_lanes: u32,
    pub(super) last_guard_fired: Option<String>,
    pub(super) server_cap: Option<(u32, Instant)>,
    pub(super) best_goodput_bps: f64,
    pub(super) best_connections: u32,
    pub(super) decision_log: VecDeque<String>,
}

impl AdaptiveController {
    pub fn new(config: AdaptiveConfig, is_resumable_range: bool) -> Self {
        let max_allowed = config
            .max_connections
            .min(config.max_connections_per_host)
            .min(config.tuning.max_connections_per_download)
            .max(1);
        let min_allowed = config.min_connections.clamp(1, max_allowed);
        let initial = if !is_resumable_range {
            1
        } else if !config.auto_scale {
            config.initial_connections.clamp(min_allowed, max_allowed)
        } else {
            min_allowed.max(1)
        };

        let mode = if !is_resumable_range {
            AccelerationMode::FallbackSingleStream
        } else if !config.auto_scale {
            AccelerationMode::Stable
        } else {
            AccelerationMode::Optimizing
        };

        let phase = if !is_resumable_range {
            ControllerPhase::FallbackSingleStream
        } else if !config.auto_scale {
            ControllerPhase::Hold
        } else {
            ControllerPhase::Ramp
        };

        let status_reason = if !is_resumable_range {
            "Server does not support HTTP Range requests; single stream mode active".into()
        } else if !config.auto_scale {
            format!("Fixed concurrency mode held at {} streams", initial)
        } else {
            format!("Starting linear ramp at {} stream", initial)
        };

        let now = Instant::now();
        Self {
            config,
            protocol: TransportProtocol::Http1,
            http2_cap: HTTP2_DEFAULT_MAX_CONNECTIONS,
            stable_target: initial,
            current_connections: initial,
            mode,
            phase,
            started_at: now,
            last_adjustment: now,
            window_started_at: now,
            window_bytes: 0,
            window_secs: 0.0,
            rolling_throughput_bps: 0.0,
            peak_throughput_bps: 0.0,
            peak_windows: VecDeque::with_capacity(12),
            step_history: VecDeque::with_capacity(8),
            knee_history: Vec::new(),
            ramp_fail_streak: 0,
            search_target_knee: None,
            probe_waiting_warmup: false,
            probe_started_at: now,
            baseline_rtt: None,
            rtt_high_streak: 0,
            collapse_streak: 0,
            held_baseline_bps: 0.0,
            held_peak_bps: 0.0,
            last_reprobe_at: now,
            reprobe_dir: ReprobeDirection::Up,
            reprobe_from: initial,
            reprobe_confirm_windows: 0,
            reprobe_window_sum_bps: 0.0,
            limited_until: None,
            transient_errors: VecDeque::new(),
            consecutive_connect_resets: 0,
            is_resumable_range,
            status_reason,
            bottleneck: BottleneckClass::Unknown,
            last_slope: 0.0,
            last_fair_bps: 0.0,
            last_median_conn_bps: 0.0,
            last_warm_lanes: 0,
            last_guard_fired: None,
            server_cap: None,
            best_goodput_bps: 0.0,
            best_connections: initial,
            decision_log: VecDeque::with_capacity(DECISION_LOG_CAP),
        }
    }

    pub fn learned_server_cap(&self) -> Option<u32> {
        self.server_cap.map(|(cap, _)| cap)
    }

    pub fn server_cap_at(&mut self, now: Instant) -> Option<(u32, u64)> {
        if let Some((cap, expires)) = self.server_cap {
            if now >= expires {
                self.server_cap = None;
                return None;
            }
            return Some((cap, expires.saturating_duration_since(now).as_secs()));
        }
        None
    }

    pub fn seed_server_cap(&mut self, cap: u32, ttl: Duration, now: Instant) {
        self.server_cap = Some((cap.max(1), now + ttl));
    }

    pub fn best_connections(&self) -> u32 {
        self.best_connections
    }

    pub fn best_goodput_bps(&self) -> f64 {
        self.best_goodput_bps
    }

    pub fn effective_gain_threshold(&self) -> f64 {
        match self.config.profile {
            AccelerationProfile::Conservative => self.config.throughput_gain_threshold.max(0.12),
            AccelerationProfile::Balanced => self.config.throughput_gain_threshold,
            AccelerationProfile::Aggressive => self.config.throughput_gain_threshold.min(0.05),
        }
    }

    pub fn mode(&self) -> AccelerationMode {
        self.mode
    }

    pub fn phase(&self) -> ControllerPhase {
        self.phase
    }

    pub fn bottleneck(&self) -> BottleneckClass {
        self.bottleneck
    }

    pub fn last_slope(&self) -> f64 {
        self.last_slope
    }

    pub fn last_fair_bps(&self) -> f64 {
        self.last_fair_bps
    }

    pub fn last_median_conn_bps(&self) -> f64 {
        self.last_median_conn_bps
    }

    pub fn last_warm_lanes(&self) -> u32 {
        self.last_warm_lanes
    }

    pub fn last_guard_fired(&self) -> Option<&str> {
        self.last_guard_fired.as_deref()
    }

    pub fn decision_log(&self) -> Vec<String> {
        self.decision_log.iter().cloned().collect()
    }

    pub fn protocol(&self) -> TransportProtocol {
        self.protocol
    }

    pub fn set_protocol(&mut self, protocol: TransportProtocol) {
        self.protocol = protocol;
        if !self.is_resumable_range || !self.config.auto_scale {
            return;
        }
        let max_allowed = self.effective_max_connections();
        if self.current_connections > max_allowed {
            self.current_connections = max_allowed;
            self.stable_target = self.stable_target.min(max_allowed);
            self.status_reason = format!(
                "{} multiplexing active; capping connections at {}",
                protocol.as_str(),
                max_allowed
            );
        }
    }

    pub fn stable_target(&self) -> u32 {
        self.stable_target
    }

    pub fn current_connections(&self) -> u32 {
        self.current_connections
    }

    pub fn effective_max_connections(&self) -> u32 {
        let mut base_max = self
            .config
            .max_connections
            .min(self.config.max_connections_per_host)
            .min(self.config.tuning.max_connections_per_download)
            .max(1);
        if let Some((cap, _)) = self.server_cap {
            base_max = base_max.min(cap.max(1));
        }
        if !self.is_resumable_range {
            return 1;
        }
        if !self.config.auto_scale {
            return self.stable_target.clamp(1, base_max);
        }
        match self.protocol {
            TransportProtocol::Http1 => base_max,
            TransportProtocol::Http2 | TransportProtocol::Http3 => base_max.min(self.http2_cap),
        }
    }

    pub(super) fn effective_ceiling(&self, sample: &ControllerSample, now: Instant) -> u32 {
        let mut ceil = self
            .config
            .max_connections
            .min(self.config.max_connections_per_host)
            .min(self.config.tuning.max_connections_per_download)
            .max(1);
        if let Some((cap, expires)) = self.server_cap {
            if now < expires {
                ceil = ceil.min(cap.max(1));
            }
        }
        if let Some(m_cap) = sample.mirror_total_cap {
            ceil = ceil.min(m_cap.max(1));
        }
        if let Some(g_share) = sample.global_budget_share {
            ceil = ceil.min(g_share.max(1));
        }
        if let Some(size) = sample.file_size {
            let min_chunk = self.config.tuning.min_chunk_bytes.max(64 * 1024);
            let max_useful = (size / min_chunk).max(1).min(u32::MAX as u64) as u32;
            ceil = ceil.min(max_useful);
        }
        if self.protocol != TransportProtocol::Http1 {
            ceil = ceil.min(self.http2_cap);
        }
        ceil.max(1)
    }

    pub fn rolling_throughput_bps(&self) -> u64 {
        self.rolling_throughput_bps.max(0.0) as u64
    }

    pub fn status_reason(&self) -> &str {
        &self.status_reason
    }

    pub fn record_transient_error(&mut self) {
        self.record_transient_error_at(Instant::now());
    }

    pub fn record_transient_error_at(&mut self, now: Instant) {
        self.prune_transient_errors(now);
        self.transient_errors.push_back(now);
    }

    pub fn recent_transient_error_count(&self, now: Instant) -> u32 {
        self.transient_errors
            .iter()
            .filter(|&&ts| now.saturating_duration_since(ts) <= TRANSIENT_ERROR_WINDOW)
            .count() as u32
    }

    pub(super) fn prune_transient_errors(&mut self, now: Instant) {
        while let Some(&front) = self.transient_errors.front() {
            if now.saturating_duration_since(front) > TRANSIENT_ERROR_WINDOW {
                self.transient_errors.pop_front();
            } else {
                break;
            }
        }
    }

    pub fn force_single_stream(&mut self) {
        self.is_resumable_range = false;
        self.stable_target = 1;
        self.current_connections = 1;
        self.mode = AccelerationMode::FallbackSingleStream;
        self.phase = ControllerPhase::FallbackSingleStream;
        self.limited_until = None;
        self.probe_waiting_warmup = false;
        self.status_reason = "Server ignored HTTP Range; single stream fallback active".into();
    }

    /// Align controller concurrency with workers spawned on resume so measurement windows
    /// never attribute N-worker throughput to N=1 and collapse back to a single stream.
    pub fn sync_resumed_connections(&mut self, active_workers: u32) {
        if !self.is_resumable_range || !self.config.auto_scale {
            return;
        }
        let max_allowed = self.effective_max_connections();
        let min_allowed = self.config.min_connections.clamp(1, max_allowed);
        let n = active_workers.clamp(min_allowed, max_allowed);
        self.current_connections = n;
        self.stable_target = n;
        self.best_connections = n;
        self.best_goodput_bps = 0.0;
        self.probe_waiting_warmup = true;
        self.probe_started_at = Instant::now();
        self.window_bytes = 0;
        self.window_secs = 0.0;
        self.ramp_fail_streak = 0;
        self.status_reason = format!("Resuming with {} active streams", n);
    }

    pub(super) fn push_decision_log(&mut self, now: Instant, sample: &ControllerSample) {
        let elapsed = now.saturating_duration_since(self.started_at).as_secs_f64();
        let cap_str = match self.server_cap_at(now) {
            Some((c, ttl)) => format!("{}(ttl {}s)", c, ttl),
            None => "none".to_string(),
        };
        let line = format!(
            "t={:.1}s N={} target={} phase={} T={:.2}Mbps peak={:.2}Mbps slope={:.2}Mbps fair={:.2}Mbps median_conn={:.2}Mbps warm_lanes={} bottleneck={} guard={} global_share={} server_cap={} reason=\"{}\"",
            elapsed,
            sample.active_workers.max(1),
            self.current_connections,
            self.phase.as_str(),
            self.rolling_throughput_bps / 1_000_000.0,
            self.peak_throughput_bps / 1_000_000.0,
            self.last_slope / 1_000_000.0,
            self.last_fair_bps / 1_000_000.0,
            self.last_median_conn_bps / 1_000_000.0,
            self.last_warm_lanes,
            self.bottleneck.as_str(),
            self.last_guard_fired.as_deref().unwrap_or("none"),
            sample.global_budget_share.unwrap_or(self.config.tuning.max_connections_per_download),
            cap_str,
            self.status_reason
        );
        debug!("{}", line);
        if self.decision_log.len() >= DECISION_LOG_CAP {
            self.decision_log.pop_front();
        }
        self.decision_log.push_back(line);
    }

    pub(super) fn compute_slope(&self) -> f64 {
        let len = self.step_history.len();
        if len < 2 {
            return self.step_history.back().map(|&(_, t)| t).unwrap_or(0.0);
        }
        if len < self.config.tuning.slope_steps.max(2) {
            let (_, prev_t) = self.step_history[len - 2];
            let (_, curr_t) = self.step_history[len - 1];
            return curr_t - prev_t;
        }
        let n_f = len as f64;
        let mean_x: f64 = self
            .step_history
            .iter()
            .map(|&(n, _)| n as f64)
            .sum::<f64>()
            / n_f;
        let mean_y: f64 = self.step_history.iter().map(|&(_, t)| t).sum::<f64>() / n_f;
        let mut num = 0.0;
        let mut den = 0.0;
        for &(n, t) in &self.step_history {
            let dx = (n as f64) - mean_x;
            let dy = t - mean_y;
            num += dx * dy;
            den += dx * dx;
        }
        if den > 0.0 {
            num / den
        } else {
            0.0
        }
    }

    #[allow(dead_code)]
    fn best_knee_connections(&self, min_allowed: u32) -> u32 {
        let threshold = self.config.tuning.knee_fraction * self.peak_throughput_bps;
        for &(n, t) in &self.knee_history {
            if t >= threshold {
                return n.max(min_allowed);
            }
        }
        self.best_connections.max(min_allowed)
    }

    pub(super) fn update_peak(&mut self, ewma_bps: f64) {
        if self.peak_windows.len() >= 10 {
            self.peak_windows.pop_front();
        }
        self.peak_windows.push_back(ewma_bps);
        self.peak_throughput_bps = self
            .peak_windows
            .iter()
            .copied()
            .fold(0.0_f64, f64::max)
            .max(ewma_bps);
    }
}

mod evaluate;

#[cfg(test)]
mod tests;
