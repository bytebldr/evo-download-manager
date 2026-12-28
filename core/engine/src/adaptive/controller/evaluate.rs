use std::time::{Duration, Instant};

use super::super::types::{
    AccelerationMode, AccelerationProfile, AdaptiveDecision, BottleneckClass, ControllerPhase,
};
use super::{
    cut_rate_limit, smooth_step_down, AdaptiveController, ControllerSample, RTT_BUFFERBLOAT_FLOOR,
    RTT_BUFFERBLOAT_MULTIPLIER, TRANSIENT_ERROR_THRESHOLD,
};

impl AdaptiveController {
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
                        if self.ramp_fail_streak >= self.config.tuning.ramp_fail_confirm {
                            let knee = self.best_connections.clamp(min_allowed, to);
                            self.search_target_knee = Some(knee);
                            self.phase = ControllerPhase::Search;
                            self.mode = AccelerationMode::Stable;
                            self.stable_target = knee;
                            let reason = format!(
                                "Probe lane failed {}x during warmup; settling toward knee {} ({} -> {})",
                                self.ramp_fail_streak, knee, from, to
                            );
                            self.status_reason = reason.clone();
                            self.push_decision_log(now, &sample);
                            return AdaptiveDecision::ScaleDown { from, to, reason };
                        }
                        let reason = format!(
                            "Probe lane failed during warmup (fail {}/{}); reverting {} -> {}",
                            self.ramp_fail_streak, self.config.tuning.ramp_fail_confirm, from, to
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

                // Record settled window throughput cleanly without double-EWMA distortion
                let ewma_bps = window_bps;
                self.rolling_throughput_bps = ewma_bps;
                self.update_peak(ewma_bps);

                let n = self.current_connections;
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

                let gain_ratio = self
                    .effective_gain_threshold()
                    .max(self.config.tuning.ramp_continue_ratio);
                let beat_threshold = self.best_goodput_bps * (1.0 + gain_ratio);
                let should_continue =
                    n == 1 || self.best_goodput_bps <= 0.0 || ewma_bps >= beat_threshold;
                let prev_best_n = self.best_connections.max(1) as f64;
                let conn_ratio = (n as f64 - prev_best_n) / prev_best_n;
                let throughput_ratio = if self.best_goodput_bps > 0.0 {
                    (ewma_bps - self.best_goodput_bps) / self.best_goodput_bps
                } else {
                    0.0
                };
                // Stay in slow-start when scaling efficiency >= 80% (proportional goodput growth).
                let strong_gain = n == 1
                    || (self.best_goodput_bps > 0.0
                        && throughput_ratio >= 0.05
                        && conn_ratio > 0.0
                        && throughput_ratio >= 0.80 * conn_ratio);
                if should_continue && ewma_bps > self.best_goodput_bps {
                    self.best_goodput_bps = ewma_bps;
                    self.best_connections = n;
                }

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
                        // TCP-style slow-start on strong gain (except Conservative profile), then linear +1 refine.
                        let step = if strong_gain
                            && self.config.profile != AccelerationProfile::Conservative
                        {
                            n.min(4).max(self.config.tuning.ramp_step.max(1))
                        } else {
                            self.config.tuning.ramp_step.max(1)
                        };
                        let to = n.saturating_add(step).min(ceiling);
                        self.stable_target = to;
                        self.current_connections = to;
                        self.probe_waiting_warmup = true;
                        self.probe_started_at = now;
                        self.last_adjustment = now;
                        let reason = format!(
                            "{} {} -> {} ({:.2} Mbps >= {:.2} Mbps)",
                            if step > 1 {
                                "Slow-start ramp"
                            } else {
                                "Linear ramp"
                            },
                            n,
                            to,
                            ewma_bps / 1_000_000.0,
                            beat_threshold / 1_000_000.0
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
                            "Did not beat best by 3% ({:.2} < {:.2} Mbps, fail {}/{}); confirming {} -> {}",
                            ewma_bps / 1_000_000.0,
                            beat_threshold / 1_000_000.0,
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

                    // Stop ramping after 4 additions in a row without 3% gain; return to best_connections
                    let knee = self.best_connections.clamp(min_allowed, n);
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
                    if n < ceiling {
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
                        let reason = format!("Hold reprobe: testing N+1 ({} -> {})", n, to);
                        self.status_reason = reason.clone();
                        self.push_decision_log(now, &sample);
                        return AdaptiveDecision::ScaleUp {
                            from: n,
                            to,
                            reason,
                        };
                    } else {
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
                        let prev_baseline = self.held_baseline_bps;
                        self.stable_target = self.current_connections;
                        self.held_baseline_bps = avg_bps;
                        self.held_peak_bps = self.held_peak_bps.max(avg_bps);
                        self.update_peak(avg_bps);
                        let reason = format!(
                            "Reprobe N+1 succeeded ({:.2} >= 1.05 * {:.2} Mbps); holding {}",
                            avg_bps / 1_000_000.0,
                            prev_baseline / 1_000_000.0,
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
