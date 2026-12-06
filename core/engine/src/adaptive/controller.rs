use std::collections::VecDeque;
use std::time::{Duration, Instant};
use tracing::debug;

use super::types::{
    AccelerationMode, AccelerationProfile, AdaptiveConfig, AdaptiveDecision, BottleneckClass,
    ControllerPhase, TransportProtocol,
};

pub const CONNECTION_STEPS: &[u32] = &[1, 4, 8, 12, 16, 24, 32, 48, 64];

const HTTP2_DEFAULT_MAX_CONNECTIONS: u32 = 16;
const TRANSIENT_ERROR_WINDOW: Duration = Duration::from_secs(10);
const TRANSIENT_ERROR_THRESHOLD: usize = 3;
const RTT_BUFFERBLOAT_FLOOR: Duration = Duration::from_millis(30);
const RTT_BUFFERBLOAT_MULTIPLIER: f64 = 2.5;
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

fn cut_rate_limit(current: u32, min_allowed: u32) -> u32 {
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

pub fn smooth_step_up(
    current: u32,
    max: u32,
    _gain_delta: f64,
    _rtt_elevated: bool,
    _rolling_bps: f64,
) -> u32 {
    if current >= max {
        return max;
    }
    current.saturating_add(1).min(max)
}

pub fn smooth_step_down(current: u32, min: u32) -> u32 {
    if current <= min {
        return min;
    }
    let step = (current / 6).max(1);
    current.saturating_sub(step).max(min)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReprobeDirection {
    Up,
    Down,
}

#[derive(Debug)]
pub struct AdaptiveController {
    config: AdaptiveConfig,
    protocol: TransportProtocol,
    http2_cap: u32,
    stable_target: u32,
    current_connections: u32,
    mode: AccelerationMode,
    phase: ControllerPhase,
    started_at: Instant,
    last_adjustment: Instant,
    window_started_at: Instant,
    window_bytes: u64,
    window_secs: f64,
    rolling_throughput_bps: f64,
    peak_throughput_bps: f64,
    peak_windows: VecDeque<f64>,
    step_history: VecDeque<(u32, f64)>,
    knee_history: Vec<(u32, f64)>,
    ramp_fail_streak: u32,
    search_target_knee: Option<u32>,
    probe_waiting_warmup: bool,
    probe_started_at: Instant,
    baseline_rtt: Option<Duration>,
    rtt_high_streak: u32,
    collapse_streak: u32,
    held_baseline_bps: f64,
    held_peak_bps: f64,
    last_reprobe_at: Instant,
    reprobe_dir: ReprobeDirection,
    reprobe_from: u32,
    reprobe_confirm_windows: u32,
    reprobe_window_sum_bps: f64,
    limited_until: Option<Instant>,
    transient_errors: VecDeque<Instant>,
    consecutive_connect_resets: u32,
    is_resumable_range: bool,
    status_reason: String,
    bottleneck: BottleneckClass,
    last_slope: f64,
    last_fair_bps: f64,
    last_median_conn_bps: f64,
    last_warm_lanes: u32,
    last_guard_fired: Option<String>,
    server_cap: Option<(u32, Instant)>,
    best_goodput_bps: f64,
    best_connections: u32,
    decision_log: VecDeque<String>,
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

    fn effective_ceiling(&self, sample: &ControllerSample, now: Instant) -> u32 {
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

    fn prune_transient_errors(&mut self, now: Instant) {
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

    fn push_decision_log(&mut self, now: Instant, sample: &ControllerSample) {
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

    fn compute_slope(&self) -> f64 {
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

    fn best_knee_connections(&self, min_allowed: u32) -> u32 {
        let threshold = self.config.tuning.knee_fraction * self.peak_throughput_bps;
        for &(n, t) in &self.knee_history {
            if t >= threshold {
                return n.max(min_allowed);
            }
        }
        self.best_connections.max(min_allowed)
    }

    fn update_peak(&mut self, ewma_bps: f64) {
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

    /// Evaluates current throughput sample and makes an adaptive scaling decision
    pub fn evaluate_sample(
        &mut self,
        bytes_transferred: u64,
        sample_duration: Duration,
        active_error_count: u32,
        has_http_429: bool,
        retry_after: Option<Duration>,
    ) -> AdaptiveDecision {
        self.evaluate_sample_with_context(
            bytes_transferred,
            sample_duration,
            active_error_count,
            has_http_429,
            retry_after,
            None,
            false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_sample_with_context(
        &mut self,
        bytes_transferred: u64,
        sample_duration: Duration,
        active_error_count: u32,
        has_http_429: bool,
        retry_after: Option<Duration>,
        sample_rtt: Option<Duration>,
        gate_contended: bool,
    ) -> AdaptiveDecision {
        self.evaluate_sample_with_context_at(
            Instant::now(),
            bytes_transferred,
            sample_duration,
            active_error_count,
            has_http_429,
            retry_after,
            sample_rtt,
            gate_contended,
        )
    }

    /// Evaluates throughput sample at an explicit timestamp (supports testing simulation)
    pub fn evaluate_sample_at(
        &mut self,
        now: Instant,
        bytes_transferred: u64,
        sample_duration: Duration,
        active_error_count: u32,
        has_http_429: bool,
        retry_after: Option<Duration>,
    ) -> AdaptiveDecision {
        self.evaluate_sample_with_context_at(
            now,
            bytes_transferred,
            sample_duration,
            active_error_count,
            has_http_429,
            retry_after,
            None,
            false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_sample_with_context_at(
        &mut self,
        now: Instant,
        bytes_transferred: u64,
        sample_duration: Duration,
        active_error_count: u32,
        has_http_429: bool,
        retry_after: Option<Duration>,
        sample_rtt: Option<Duration>,
        gate_contended: bool,
    ) -> AdaptiveDecision {
        self.evaluate_sample_window_at(
            now,
            ControllerSample {
                bytes_transferred,
                sample_duration,
                active_error_count,
                has_http_429,
                retry_after,
                sample_rtt,
                gate_contended,
                probe_warm: true,
                ..Default::default()
            },
        )
    }

    pub fn evaluate_sample_window(&mut self, sample: ControllerSample) -> AdaptiveDecision {
        self.evaluate_sample_window_at(Instant::now(), sample)
    }

    pub fn evaluate_sample_window_at(
        &mut self,
        now: Instant,
        sample: ControllerSample,
    ) -> AdaptiveDecision {
        self.last_guard_fired = None;
        self.last_warm_lanes = sample.warm_lanes;
        self.last_median_conn_bps = sample.median_conn_bps;

        let secs = sample.sample_duration.as_secs_f64().max(0.001);
        let instant_bps = (sample.bytes_transferred as f64 / secs) * 8.0;
        let alpha = (secs * 0.35).clamp(0.15, 0.45);
        if self.rolling_throughput_bps == 0.0 {
            self.rolling_throughput_bps = instant_bps;
        } else {
            self.rolling_throughput_bps =
                alpha * instant_bps + (1.0 - alpha) * self.rolling_throughput_bps;
        }

        if let Some(rtt) = sample.sample_rtt {
            if self.current_connections <= 2 || self.baseline_rtt.is_none() {
                let floored = rtt.max(RTT_BUFFERBLOAT_FLOOR);
                self.baseline_rtt = Some(match self.baseline_rtt {
                    Some(b) => b.min(floored),
                    None => floored,
                });
            }
        }

        if !self.is_resumable_range {
            self.phase = ControllerPhase::FallbackSingleStream;
            self.mode = AccelerationMode::FallbackSingleStream;
            self.bottleneck = BottleneckClass::Unknown;
            let reason = "Single stream fallback enforced (server non-resumable)".to_string();
            self.status_reason = reason.clone();
            self.push_decision_log(now, &sample);
            return AdaptiveDecision::FallbackSingleStream { reason };
        }

        // Expire TTL server_cap if needed
        let _ = self.server_cap_at(now);
        let ceiling = self.effective_ceiling(&sample, now);
        let min_allowed = self.config.min_connections.clamp(1, ceiling);

        self.prune_transient_errors(now);
        let transient_count = self.transient_errors.len();

        // 1. Explicit server cap evidence: HTTP 429 or >=2 immediate connect resets on N+1
        if sample.immediate_connect_reset {
            self.consecutive_connect_resets = self.consecutive_connect_resets.saturating_add(1);
        } else {
            self.consecutive_connect_resets = 0;
        }

        if sample.has_http_429 || self.consecutive_connect_resets >= 2 {
            let from = self.current_connections;
            let cap_val = from.saturating_sub(1).max(min_allowed);
            let ttl = Duration::from_secs(self.config.tuning.server_cap_ttl_secs);
            self.server_cap = Some((cap_val, now + ttl));
            let to = cut_rate_limit(from, min_allowed).min(cap_val);
            self.stable_target = to;
            self.current_connections = to;
            self.mode = AccelerationMode::Limited;
            self.phase = ControllerPhase::Limited;
            self.bottleneck = BottleneckClass::ServerConnLimit;
            self.last_guard_fired = Some(
                if sample.has_http_429 {
                    "http_429"
                } else {
                    "connect_reset_cap"
                }
                .into(),
            );
            self.probe_waiting_warmup = false;
            self.last_adjustment = now;
            self.transient_errors.clear();
            self.consecutive_connect_resets = 0;

            let backoff = sample
                .retry_after
                .unwrap_or_else(|| Duration::from_secs(15))
                .clamp(Duration::from_secs(5), Duration::from_secs(120));
            self.limited_until = Some(now + backoff);

            let reason = format!(
                "Server connection cap {} learned (TTL {}s); backing off {} -> {}",
                cap_val,
                ttl.as_secs(),
                from,
                to
            );
            self.status_reason = reason.clone();
            self.push_decision_log(now, &sample);
            if sample.has_http_429 {
                return AdaptiveDecision::LimitRate {
                    retry_after: sample.retry_after,
                    reason,
                };
            }
            return AdaptiveDecision::ScaleDown { from, to, reason };
        }

        // 2. Genuine network/server error burst -> 25% cut
        if sample.active_error_count > 0 || transient_count >= TRANSIENT_ERROR_THRESHOLD {
            let from = self.current_connections;
            let to = cut_rate_limit(from, min_allowed);
            self.stable_target = to;
            self.current_connections = to;
            self.mode = AccelerationMode::Limited;
            self.phase = ControllerPhase::Limited;
            self.last_guard_fired = Some("error_burst".into());
            self.probe_waiting_warmup = false;
            self.last_adjustment = now;
            self.transient_errors.clear();
            let backoff = self
                .config
                .cooldown_duration
                .clamp(Duration::from_secs(5), Duration::from_secs(60));
            self.limited_until = Some(now + backoff);

            let reason = format!(
                "Network/server error burst (active={}, transient={}); stepping down {} -> {}",
                sample.active_error_count, transient_count, from, to
            );
            self.status_reason = reason.clone();
            self.push_decision_log(now, &sample);
            return AdaptiveDecision::ScaleDown { from, to, reason };
        }

        // 3. Recover from Limited backoff
        if self.phase == ControllerPhase::Limited {
            if let Some(until) = self.limited_until {
                if now < until {
                    let rem = until.saturating_duration_since(now).as_secs_f64();
                    let reason = format!(
                        "Rate-limit/error backoff active for {:.0}s at {} streams",
                        rem, self.current_connections
                    );
                    self.status_reason = reason.clone();
                    self.push_decision_log(now, &sample);
                    return AdaptiveDecision::HoldStable {
                        connections: self.current_connections,
                        reason,
                    };
                }
            }
            self.limited_until = None;
            self.last_adjustment = now;
            self.window_started_at = now;
            self.window_bytes = 0;
            self.window_secs = 0.0;
            self.ramp_fail_streak = 0;
            self.phase = if self.config.auto_scale {
                self.mode = AccelerationMode::Optimizing;
                ControllerPhase::Ramp
            } else {
                self.mode = AccelerationMode::Stable;
                ControllerPhase::Hold
            };
        }

        if !self.config.auto_scale {
            self.phase = ControllerPhase::Hold;
            self.mode = AccelerationMode::Stable;
            let reason = format!(
                "Fixed concurrency held at {} streams",
                self.current_connections
            );
            self.status_reason = reason.clone();
            self.push_decision_log(now, &sample);
            return AdaptiveDecision::HoldStable {
                connections: self.current_connections,
                reason,
            };
        }

        // 4. Local-limit guards (disk backpressure, user limiter, host gate contention): hold N
        if sample.disk_backpressured {
            self.bottleneck = BottleneckClass::LocalDiskLimited;
            self.last_guard_fired = Some("disk_backpressure".into());
            let reason = format!(
                "Local disk writer backpressure; holding {} streams",
                self.current_connections
            );
            self.status_reason = reason.clone();
            self.push_decision_log(now, &sample);
            return AdaptiveDecision::HoldStable {
                connections: self.current_connections,
                reason,
            };
        }

        if sample.user_limiter_active {
            self.bottleneck = BottleneckClass::UserLimited;
            self.last_guard_fired = Some("user_limiter".into());
            let reason = format!(
                "User bandwidth limit active; holding {} streams",
                self.current_connections
            );
            self.status_reason = reason.clone();
            self.push_decision_log(now, &sample);
            return AdaptiveDecision::HoldStable {
                connections: self.current_connections,
                reason,
            };
        }

        if sample.gate_contended {
            self.bottleneck = BottleneckClass::HostGateLimited;
            self.last_guard_fired = Some("host_gate".into());
            let reason = format!(
                "Host concurrency gate contended; holding {} streams",
                self.current_connections
            );
            self.status_reason = reason.clone();
            self.push_decision_log(now, &sample);
            return AdaptiveDecision::HoldStable {
                connections: self.current_connections,
                reason,
            };
        }

        // Clamp down if global budget or ceiling shrank below current_connections
        if self.current_connections > ceiling {
            let from = self.current_connections;
            self.current_connections = ceiling;
            self.stable_target = self.stable_target.min(ceiling);
            let reason = format!("Ceiling reduced; stepping down {} -> {}", from, ceiling);
            self.status_reason = reason.clone();
            self.push_decision_log(now, &sample);
            return AdaptiveDecision::ScaleDown {
                from,
                to: ceiling,
                reason,
            };
        }

        // Advisory RTT check (pauses ramp if elevated for 3 windows; never reduces N)
        let mut rtt_paused = false;
        if let (Some(rtt), Some(base_rtt)) = (sample.sample_rtt, self.baseline_rtt) {
            if rtt.as_secs_f64() > base_rtt.as_secs_f64() * RTT_BUFFERBLOAT_MULTIPLIER {
                self.rtt_high_streak = self.rtt_high_streak.saturating_add(1);
            } else {
                self.rtt_high_streak = 0;
            }
            if self.rtt_high_streak >= 3 {
                rtt_paused = true;
                self.last_guard_fired = Some("advisory_rtt".into());
            }
        }

        // 5. Phase State Machine
        match self.phase {
            ControllerPhase::Ramp => {
                if self.probe_waiting_warmup {
                    if sample.probe_failed {
                        let from = self.current_connections;
                        let to = from.saturating_sub(1).max(min_allowed);
                        self.current_connections = to;
                        self.probe_waiting_warmup = false;
                        self.window_bytes = 0;
                        self.window_secs = 0.0;
                        self.window_started_at = now;
                        self.ramp_fail_streak = self.ramp_fail_streak.saturating_add(1);
                        let reason = format!(
                            "Probe lane failed during warmup; reverting {} -> {}",
                            from, to
                        );
                        self.status_reason = reason.clone();
                        self.push_decision_log(now, &sample);
                        return AdaptiveDecision::ScaleDown { from, to, reason };
                    }
                    let wait_elapsed = now
                        .saturating_duration_since(self.probe_started_at)
                        .as_secs_f64();
                    if !sample.probe_warm && wait_elapsed < self.config.tuning.max_warmup_wait_secs
                    {
                        let reason = format!(
                            "Waiting for lane {} warmup ({:.1}s / {:.1}s)",
                            self.current_connections,
                            wait_elapsed,
                            self.config.tuning.max_warmup_wait_secs
                        );
                        self.status_reason = reason.clone();
                        self.push_decision_log(now, &sample);
                        return AdaptiveDecision::HoldStable {
                            connections: self.current_connections,
                            reason,
                        };
                    }
                    // Warmup complete: reset window accumulator so measurement is warm-only
                    self.probe_waiting_warmup = false;
                    self.window_bytes = 0;
                    self.window_secs = 0.0;
                    self.window_started_at = now;
                    let reason = format!(
                        "Lane {} warm; starting {:.1}s measurement window",
                        self.current_connections, self.config.tuning.window_secs
                    );
                    self.status_reason = reason.clone();
                    self.push_decision_log(now, &sample);
                    return AdaptiveDecision::HoldStable {
                        connections: self.current_connections,
                        reason,
                    };
                }

                self.window_bytes = self.window_bytes.saturating_add(sample.bytes_transferred);
                self.window_secs += secs;

                if self.window_secs < self.config.tuning.window_secs {
                    let reason = format!(
                        "Measuring N={} ({:.1}s / {:.1}s)",
                        self.current_connections, self.window_secs, self.config.tuning.window_secs
                    );
                    self.status_reason = reason.clone();
                    self.push_decision_log(now, &sample);
                    return AdaptiveDecision::HoldStable {
                        connections: self.current_connections,
                        reason,
                    };
                }

                let window_bps = (self.window_bytes as f64 / self.window_secs.max(0.001)) * 8.0;
                self.window_bytes = 0;
                self.window_secs = 0.0;
                self.window_started_at = now;

                // Update EWMA and peak using settled window
                let ewma_bps = if self.rolling_throughput_bps == 0.0 {
                    window_bps
                } else {
                    0.5 * window_bps + 0.5 * self.rolling_throughput_bps
                };
                self.rolling_throughput_bps = ewma_bps;
                self.update_peak(ewma_bps);

                let n = self.current_connections;
                if ewma_bps > self.best_goodput_bps {
                    self.best_goodput_bps = ewma_bps;
                    self.best_connections = n;
                }
                if self.step_history.len() >= self.config.tuning.slope_steps.max(2) {
                    self.step_history.pop_front();
                }
                self.step_history.push_back((n, ewma_bps));
                if let Some(last) = self.knee_history.iter_mut().find(|(kn, _)| *kn == n) {
                    last.1 = ewma_bps;
                } else {
                    self.knee_history.push((n, ewma_bps));
                }

                let fair_share = ewma_bps / (n.max(1) as f64);
                let slope = self.compute_slope();
                self.last_fair_bps = fair_share;
                self.last_slope = slope;

                let continue_threshold = self.config.tuning.ramp_continue_ratio * fair_share;
                let should_continue = n == 1 || slope >= continue_threshold;

                if should_continue {
                    self.ramp_fail_streak = 0;
                    self.bottleneck = BottleneckClass::ServerPerConnThrottle;
                    if rtt_paused {
                        let reason =
                            format!("Advisory RTT elevated; pausing ramp at {} streams", n);
                        self.status_reason = reason.clone();
                        self.push_decision_log(now, &sample);
                        return AdaptiveDecision::HoldStable {
                            connections: n,
                            reason,
                        };
                    }
                    if n < ceiling {
                        let to = n
                            .saturating_add(self.config.tuning.ramp_step.max(1))
                            .min(ceiling);
                        self.stable_target = to;
                        self.current_connections = to;
                        self.probe_waiting_warmup = true;
                        self.probe_started_at = now;
                        self.last_adjustment = now;
                        let reason = format!(
                            "Linear ramp {} -> {} (slope {:.2} Mbps >= {:.2} Mbps fair-share threshold)",
                            n,
                            to,
                            slope / 1_000_000.0,
                            continue_threshold / 1_000_000.0
                        );
                        self.status_reason = reason.clone();
                        self.push_decision_log(now, &sample);
                        AdaptiveDecision::ScaleUp {
                            from: n,
                            to,
                            reason,
                        }
                    } else {
                        self.phase = ControllerPhase::Hold;
                        self.mode = AccelerationMode::Stable;
                        self.stable_target = n;
                        self.held_baseline_bps = ewma_bps;
                        self.held_peak_bps = self.peak_throughput_bps;
                        self.last_reprobe_at = now;
                        let reason = format!("Reached ramp ceiling ({} streams); entering Hold", n);
                        self.status_reason = reason.clone();
                        self.push_decision_log(now, &sample);
                        AdaptiveDecision::HoldStable {
                            connections: n,
                            reason,
                        }
                    }
                } else {
                    self.ramp_fail_streak = self.ramp_fail_streak.saturating_add(1);
                    self.bottleneck = BottleneckClass::LinkSaturated;
                    if self.ramp_fail_streak < self.config.tuning.ramp_fail_confirm && n < ceiling {
                        let to = n.saturating_add(1).min(ceiling);
                        self.current_connections = to;
                        self.probe_waiting_warmup = true;
                        self.probe_started_at = now;
                        self.last_adjustment = now;
                        let reason = format!(
                            "Slope below threshold ({:.2} < {:.2} Mbps, fail {}/{}); confirming at {} -> {}",
                            slope / 1_000_000.0,
                            continue_threshold / 1_000_000.0,
                            self.ramp_fail_streak,
                            self.config.tuning.ramp_fail_confirm,
                            n,
                            to
                        );
                        self.status_reason = reason.clone();
                        self.push_decision_log(now, &sample);
                        return AdaptiveDecision::ScaleUp {
                            from: n,
                            to,
                            reason,
                        };
                    }

                    // Stop ramping and settle at knee
                    let knee = self.best_knee_connections(min_allowed).min(n);
                    self.search_target_knee = Some(knee);
                    self.phase = ControllerPhase::Search;
                    if knee < n {
                        let to = n.saturating_sub(1).max(knee);
                        self.current_connections = to;
                        self.stable_target = to;
                        self.last_adjustment = now;
                        let reason = format!(
                            "Link saturated; stepping down {} -> {} toward knee {}",
                            n, to, knee
                        );
                        self.status_reason = reason.clone();
                        self.push_decision_log(now, &sample);
                        AdaptiveDecision::ScaleDown {
                            from: n,
                            to,
                            reason,
                        }
                    } else {
                        self.phase = ControllerPhase::Hold;
                        self.mode = AccelerationMode::Stable;
                        self.stable_target = knee;
                        self.held_baseline_bps = ewma_bps;
                        self.held_peak_bps = self.peak_throughput_bps;
                        self.last_reprobe_at = now;
                        let reason = format!("Settled at knee {} streams", knee);
                        self.status_reason = reason.clone();
                        self.push_decision_log(now, &sample);
                        AdaptiveDecision::HoldStable {
                            connections: knee,
                            reason,
                        }
                    }
                }
            }
            ControllerPhase::Search => {
                let knee = self.search_target_knee.unwrap_or(self.current_connections);
                let n = self.current_connections;
                if n > knee {
                    let to = n.saturating_sub(1).max(knee);
                    self.current_connections = to;
                    self.stable_target = to;
                    self.last_adjustment = now;
                    let reason = format!("Settling toward knee {}: {} -> {}", knee, n, to);
                    self.status_reason = reason.clone();
                    self.push_decision_log(now, &sample);
                    return AdaptiveDecision::ScaleDown {
                        from: n,
                        to,
                        reason,
                    };
                }
                self.phase = ControllerPhase::Hold;
                self.mode = AccelerationMode::Stable;
                self.stable_target = n;
                self.held_baseline_bps = self.rolling_throughput_bps;
                self.held_peak_bps = self.peak_throughput_bps.max(self.rolling_throughput_bps);
                self.last_reprobe_at = now;
                let reason = format!("Entered Hold at knee {} streams", n);
                self.status_reason = reason.clone();
                self.push_decision_log(now, &sample);
                AdaptiveDecision::HoldStable {
                    connections: n,
                    reason,
                }
            }
            ControllerPhase::Hold => {
                self.window_bytes = self.window_bytes.saturating_add(sample.bytes_transferred);
                self.window_secs += secs;
                if self.window_secs < self.config.tuning.window_secs {
                    return AdaptiveDecision::HoldStable {
                        connections: self.current_connections,
                        reason: self.status_reason.clone(),
                    };
                }
                let window_bps = (self.window_bytes as f64 / self.window_secs.max(0.001)) * 8.0;
                self.window_bytes = 0;
                self.window_secs = 0.0;
                self.rolling_throughput_bps = 0.4 * window_bps + 0.6 * self.rolling_throughput_bps;

                // Collapse check: < collapse_ratio * held_baseline for decision_confirm_windows
                if self.held_baseline_bps > 0.0
                    && self.rolling_throughput_bps
                        < self.config.tuning.collapse_ratio * self.held_baseline_bps
                {
                    self.collapse_streak = self.collapse_streak.saturating_add(1);
                    if self.collapse_streak >= self.config.tuning.decision_confirm_windows {
                        self.collapse_streak = 0;
                        let from = self.current_connections;
                        let to = smooth_step_down(from, min_allowed);
                        self.current_connections = to;
                        self.stable_target = to;
                        self.phase = ControllerPhase::Ramp;
                        self.mode = AccelerationMode::Optimizing;
                        self.ramp_fail_streak = 0;
                        self.step_history.clear();
                        let reason = format!(
                            "Throughput collapsed ({:.2} < {:.2} Mbps); stepping down {} -> {} and re-ramping",
                            self.rolling_throughput_bps / 1_000_000.0,
                            (self.config.tuning.collapse_ratio * self.held_baseline_bps) / 1_000_000.0,
                            from,
                            to
                        );
                        self.status_reason = reason.clone();
                        self.push_decision_log(now, &sample);
                        return AdaptiveDecision::ScaleDown { from, to, reason };
                    }
                } else {
                    self.collapse_streak = 0;
                }

                // Periodic reprobe
                let reprobe_interval =
                    Duration::from_secs(self.config.tuning.reprobe_interval_secs);
                if now.saturating_duration_since(self.last_reprobe_at) >= reprobe_interval {
                    let n = self.current_connections;
                    let try_up = self.reprobe_dir == ReprobeDirection::Up && n < ceiling;
                    if try_up {
                        self.reprobe_from = n;
                        self.reprobe_confirm_windows = 0;
                        self.reprobe_window_sum_bps = 0.0;
                        self.phase = ControllerPhase::Reprobe;
                        self.mode = AccelerationMode::Optimizing;
                        let to = n.saturating_add(1).min(ceiling);
                        self.current_connections = to;
                        self.probe_waiting_warmup = true;
                        self.probe_started_at = now;
                        self.last_reprobe_at = now;
                        self.reprobe_dir = ReprobeDirection::Down;
                        let reason = format!("Hold reprobe: testing N+1 ({} -> {})", n, to);
                        self.status_reason = reason.clone();
                        self.push_decision_log(now, &sample);
                        return AdaptiveDecision::ScaleUp {
                            from: n,
                            to,
                            reason,
                        };
                    } else if n > min_allowed {
                        self.reprobe_from = n;
                        self.reprobe_confirm_windows = 0;
                        self.reprobe_window_sum_bps = 0.0;
                        self.phase = ControllerPhase::Reprobe;
                        self.mode = AccelerationMode::Optimizing;
                        let to = n.saturating_sub(1).max(min_allowed);
                        self.current_connections = to;
                        self.last_reprobe_at = now;
                        self.reprobe_dir = ReprobeDirection::Up;
                        let reason = format!("Hold reprobe: testing N-1 ({} -> {})", n, to);
                        self.status_reason = reason.clone();
                        self.push_decision_log(now, &sample);
                        return AdaptiveDecision::ScaleDown {
                            from: n,
                            to,
                            reason,
                        };
                    } else {
                        self.reprobe_dir = ReprobeDirection::Up;
                        self.last_reprobe_at = now;
                    }
                }

                let reason = format!(
                    "Holding knee at {} streams ({:.2} Mbps)",
                    self.current_connections,
                    self.rolling_throughput_bps / 1_000_000.0
                );
                self.status_reason = reason.clone();
                self.push_decision_log(now, &sample);
                AdaptiveDecision::HoldStable {
                    connections: self.current_connections,
                    reason,
                }
            }
            ControllerPhase::Reprobe => {
                if self.probe_waiting_warmup {
                    let wait_elapsed = now
                        .saturating_duration_since(self.probe_started_at)
                        .as_secs_f64();
                    if !sample.probe_warm && wait_elapsed < self.config.tuning.max_warmup_wait_secs
                    {
                        return AdaptiveDecision::HoldStable {
                            connections: self.current_connections,
                            reason: "Reprobe waiting for warmup".into(),
                        };
                    }
                    self.probe_waiting_warmup = false;
                    self.window_bytes = 0;
                    self.window_secs = 0.0;
                    return AdaptiveDecision::HoldStable {
                        connections: self.current_connections,
                        reason: "Reprobe warm; measuring".into(),
                    };
                }

                self.window_bytes = self.window_bytes.saturating_add(sample.bytes_transferred);
                self.window_secs += secs;
                if self.window_secs < self.config.tuning.window_secs {
                    return AdaptiveDecision::HoldStable {
                        connections: self.current_connections,
                        reason: "Reprobe measuring window".into(),
                    };
                }

                let window_bps = (self.window_bytes as f64 / self.window_secs.max(0.001)) * 8.0;
                self.window_bytes = 0;
                self.window_secs = 0.0;
                self.reprobe_confirm_windows = self.reprobe_confirm_windows.saturating_add(1);
                self.reprobe_window_sum_bps += window_bps;

                if self.reprobe_confirm_windows < self.config.tuning.decision_confirm_windows {
                    return AdaptiveDecision::HoldStable {
                        connections: self.current_connections,
                        reason: format!(
                            "Reprobe confirming ({}/{})",
                            self.reprobe_confirm_windows,
                            self.config.tuning.decision_confirm_windows
                        ),
                    };
                }

                let avg_bps = self.reprobe_window_sum_bps / (self.reprobe_confirm_windows as f64);
                self.phase = ControllerPhase::Hold;
                self.mode = AccelerationMode::Stable;
                self.last_reprobe_at = now;

                if self.current_connections > self.reprobe_from {
                    // Tested N+1: commit only if >= +5% gain
                    if avg_bps >= self.held_baseline_bps * 1.05 {
                        self.stable_target = self.current_connections;
                        self.held_baseline_bps = avg_bps;
                        self.held_peak_bps = self.held_peak_bps.max(avg_bps);
                        self.update_peak(avg_bps);
                        let reason = format!(
                            "Reprobe N+1 succeeded ({:.2} >= 1.05 * {:.2} Mbps); holding {}",
                            avg_bps / 1_000_000.0,
                            self.held_baseline_bps / 1_000_000.0,
                            self.current_connections
                        );
                        self.status_reason = reason.clone();
                        self.push_decision_log(now, &sample);
                        AdaptiveDecision::HoldStable {
                            connections: self.current_connections,
                            reason,
                        }
                    } else {
                        let from = self.current_connections;
                        let to = self.reprobe_from;
                        self.current_connections = to;
                        self.stable_target = to;
                        let reason = format!("Reprobe N+1 no gain; reverting {} -> {}", from, to);
                        self.status_reason = reason.clone();
                        self.push_decision_log(now, &sample);
                        AdaptiveDecision::ScaleDown { from, to, reason }
                    }
                } else {
                    // Tested N-1: commit only if still >= knee_fraction * held_peak_bps (prevents ratcheting)
                    let min_knee = self.config.tuning.knee_fraction * self.held_peak_bps;
                    if avg_bps >= min_knee && avg_bps >= self.held_baseline_bps * 0.97 {
                        self.stable_target = self.current_connections;
                        self.held_baseline_bps = avg_bps;
                        let reason = format!(
                            "Reprobe N-1 retained >=95% peak ({:.2} Mbps); holding {}",
                            avg_bps / 1_000_000.0,
                            self.current_connections
                        );
                        self.status_reason = reason.clone();
                        self.push_decision_log(now, &sample);
                        AdaptiveDecision::HoldStable {
                            connections: self.current_connections,
                            reason,
                        }
                    } else {
                        let from = self.current_connections;
                        let to = self.reprobe_from;
                        self.current_connections = to;
                        self.stable_target = to;
                        let reason = format!(
                            "Reprobe N-1 dropped below knee; restoring {} -> {}",
                            from, to
                        );
                        self.status_reason = reason.clone();
                        self.push_decision_log(now, &sample);
                        AdaptiveDecision::ScaleUp { from, to, reason }
                    }
                }
            }
            ControllerPhase::Limited | ControllerPhase::FallbackSingleStream => {
                AdaptiveDecision::HoldStable {
                    connections: self.current_connections,
                    reason: self.status_reason.clone(),
                }
            }
        }
    }
}

#[cfg(test)]
#[cfg(test)]
mod tests {
    use super::*;

    struct NetSim {
        link_cap_bps: f64,
        per_conn_cap_bps: f64,
        server_limit: u32,
        noise_pct: f64,
        warmup_delay: Duration,
    }

    impl NetSim {
        fn throughput_bps(&self, n: u32, step: usize) -> f64 {
            let eff_n = n.min(self.server_limit).max(1) as f64;
            let raw = self.link_cap_bps.min(eff_n * self.per_conn_cap_bps);
            if self.noise_pct <= 0.0 {
                return raw;
            }
            // Deterministic pseudo-noise in [-noise_pct, +noise_pct]
            let phase = ((step * 7 + 3) % 11) as f64 / 5.0 - 1.0;
            raw * (1.0 + phase * self.noise_pct)
        }
    }

    fn run_sim(
        sim: &NetSim,
        total_secs: u64,
        file_size: Option<u64>,
        mirror_total_cap: Option<u32>,
    ) -> (AdaptiveController, Vec<u32>) {
        let mut ctrl = AdaptiveController::new(AdaptiveConfig::default(), true);
        let mut now = Instant::now();
        let tick = Duration::from_millis(500);
        let ticks = (total_secs * 1000) / 500;
        let mut targets = vec![ctrl.current_connections()];
        let mut last_scale_at = now;

        for i in 0..ticks {
            now += tick;
            let n = ctrl.current_connections();
            let hit_429 = n > sim.server_limit;
            let warm = now.saturating_duration_since(last_scale_at) >= sim.warmup_delay;
            let bps = if hit_429 {
                0.0
            } else {
                sim.throughput_bps(n, i as usize)
            };
            let bytes = ((bps / 8.0) * 0.5) as u64;

            let dec = ctrl.evaluate_sample_window_at(
                now,
                ControllerSample {
                    bytes_transferred: bytes,
                    sample_duration: tick,
                    has_http_429: hit_429,
                    retry_after: if hit_429 {
                        Some(Duration::from_secs(5))
                    } else {
                        None
                    },
                    probe_warm: warm,
                    warm_lanes: if warm { n } else { n.saturating_sub(1) },
                    active_workers: n,
                    open_workers: n,
                    file_size,
                    mirror_total_cap,
                    ..Default::default()
                },
            );
            match dec {
                AdaptiveDecision::ScaleUp { from, to, .. } => {
                    assert_eq!(
                        to,
                        from + 1,
                        "Ramp step must be +1 (got {} -> {})",
                        from,
                        to
                    );
                    last_scale_at = now;
                    targets.push(to);
                }
                AdaptiveDecision::ScaleDown { to, .. } => {
                    last_scale_at = now;
                    targets.push(to);
                }
                _ => {}
            }
        }
        (ctrl, targets)
    }

    #[test]
    fn test_sim_10mbps_link_1mbps_per_conn_settles_around_10() {
        let sim = NetSim {
            link_cap_bps: 10.0 * 8_000_000.0,
            per_conn_cap_bps: 1.0 * 8_000_000.0,
            server_limit: 64,
            noise_pct: 0.0,
            warmup_delay: Duration::from_secs(1),
        };
        let (ctrl, targets) = run_sim(&sim, 90, None, None);
        assert_eq!(&targets[..5], &[1, 2, 3, 4, 5]);
        assert!(
            (9..=12).contains(&ctrl.current_connections()),
            "Expected ~10-11, got {}",
            ctrl.current_connections()
        );
    }

    #[test]
    fn test_sim_100mbps_link_1mbps_per_conn_ramps_toward_64() {
        let sim = NetSim {
            link_cap_bps: 100.0 * 8_000_000.0,
            per_conn_cap_bps: 1.0 * 8_000_000.0,
            server_limit: 64,
            noise_pct: 0.0,
            warmup_delay: Duration::from_secs(1),
        };
        let (ctrl, _targets) = run_sim(&sim, 220, None, None);
        assert!(
            ctrl.current_connections() >= 55,
            "Expected ramp toward 64, got {}",
            ctrl.current_connections()
        );
    }

    #[test]
    fn test_sim_10mbps_link_5mbps_per_conn_settles_at_2_to_3() {
        let sim = NetSim {
            link_cap_bps: 10.0 * 8_000_000.0,
            per_conn_cap_bps: 5.0 * 8_000_000.0,
            server_limit: 64,
            noise_pct: 0.0,
            warmup_delay: Duration::from_secs(1),
        };
        let (ctrl, _) = run_sim(&sim, 40, None, None);
        assert!(
            (2..=3).contains(&ctrl.current_connections()),
            "Expected 2-3, got {}",
            ctrl.current_connections()
        );
    }

    #[test]
    fn test_sim_server_limit_8_429_caps_with_ttl() {
        let sim = NetSim {
            link_cap_bps: 100.0 * 8_000_000.0,
            per_conn_cap_bps: 5.0 * 8_000_000.0,
            server_limit: 8,
            noise_pct: 0.0,
            warmup_delay: Duration::from_secs(1),
        };
        let (mut ctrl, _) = run_sim(&sim, 50, None, None);
        assert!(
            ctrl.current_connections() <= 8,
            "Expected <= 8 after 429 cap, got {}",
            ctrl.current_connections()
        );
        assert!(ctrl.learned_server_cap().is_some());
        let future = Instant::now() + Duration::from_secs(400);
        assert!(ctrl.server_cap_at(future).is_none());
    }

    #[test]
    fn test_sim_mirrors_raise_usable_n_to_12() {
        let sim = NetSim {
            link_cap_bps: 100.0 * 8_000_000.0,
            per_conn_cap_bps: 2.0 * 8_000_000.0,
            server_limit: 64,
            noise_pct: 0.0,
            warmup_delay: Duration::from_secs(1),
        };
        let (ctrl, _) = run_sim(&sim, 60, None, Some(12));
        assert_eq!(ctrl.current_connections(), 12);
    }

    #[test]
    fn test_sim_noisy_10pct_no_flapping_after_settle() {
        let sim = NetSim {
            link_cap_bps: 10.0 * 8_000_000.0,
            per_conn_cap_bps: 1.0 * 8_000_000.0,
            server_limit: 64,
            noise_pct: 0.10,
            warmup_delay: Duration::from_secs(1),
        };
        let (ctrl, targets) = run_sim(&sim, 120, None, None);
        assert!(
            (8..=13).contains(&ctrl.current_connections()),
            "Noisy settle out of range: {} (targets={:?})",
            ctrl.current_connections(),
            targets
        );
    }

    #[test]
    fn test_slow_warmup_2s_does_not_set_server_cap() {
        let sim = NetSim {
            link_cap_bps: 50.0 * 8_000_000.0,
            per_conn_cap_bps: 2.0 * 8_000_000.0,
            server_limit: 64,
            noise_pct: 0.0,
            warmup_delay: Duration::from_secs(2),
        };
        let (ctrl, _) = run_sim(&sim, 40, None, None);
        assert!(ctrl.learned_server_cap().is_none());
        assert!(ctrl.current_connections() >= 4);
    }

    #[test]
    fn test_disk_writer_backpressure_holds_n() {
        let mut ctrl = AdaptiveController::new(AdaptiveConfig::default(), true);
        let now = Instant::now() + Duration::from_secs(2);
        let dec = ctrl.evaluate_sample_window_at(
            now,
            ControllerSample {
                bytes_transferred: 1_000_000,
                sample_duration: Duration::from_secs(2),
                disk_backpressured: true,
                probe_warm: true,
                ..Default::default()
            },
        );
        assert!(matches!(
            dec,
            AdaptiveDecision::HoldStable { connections: 1, .. }
        ));
        assert_eq!(ctrl.bottleneck(), BottleneckClass::LocalDiskLimited);
    }

    #[test]
    fn test_small_file_2mib_caps_ramp_ceiling() {
        let sim = NetSim {
            link_cap_bps: 100.0 * 8_000_000.0,
            per_conn_cap_bps: 2.0 * 8_000_000.0,
            server_limit: 64,
            noise_pct: 0.0,
            warmup_delay: Duration::from_secs(1),
        };
        // 2 MiB / 256 KiB = 8 max useful lanes
        let (ctrl, _) = run_sim(&sim, 60, Some(2 * 1024 * 1024), None);
        assert!(ctrl.current_connections() <= 8);
    }

    #[test]
    fn test_user_limiter_holds_connections() {
        let mut ctrl = AdaptiveController::new(AdaptiveConfig::default(), true);
        let now = Instant::now() + Duration::from_secs(2);
        let dec = ctrl.evaluate_sample_window_at(
            now,
            ControllerSample {
                bytes_transferred: 500_000,
                sample_duration: Duration::from_secs(2),
                user_limiter_active: true,
                probe_warm: true,
                ..Default::default()
            },
        );
        assert!(matches!(
            dec,
            AdaptiveDecision::HoldStable { connections: 1, .. }
        ));
        assert_eq!(ctrl.bottleneck(), BottleneckClass::UserLimited);
    }

    #[test]
    fn test_controller_profile_scaling() {
        let mut cfg_cons = AdaptiveConfig::default();
        cfg_cons.profile = AccelerationProfile::Conservative;
        let cons = AdaptiveController::new(cfg_cons, true);

        let mut cfg_agg = AdaptiveConfig::default();
        cfg_agg.profile = AccelerationProfile::Aggressive;
        let agg = AdaptiveController::new(cfg_agg, true);

        assert!(cons.effective_gain_threshold() >= 0.12);
        assert!(agg.effective_gain_threshold() <= 0.05);
    }
}
