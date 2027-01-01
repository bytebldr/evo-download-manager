use super::*;
use crate::adaptive::types::AdaptiveDecision;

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
                assert!(
                    to > from && to <= from.saturating_add(from.min(8)).max(from + 1),
                    "Ramp step out of bounds (got {} -> {})",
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
    assert!(
        targets.len() >= 2 && targets[0] == 1 && targets[1] > targets[0],
        "Expected ramp up from 1, got {:?}",
        targets
    );
    assert!(
        (9..=16).contains(&ctrl.current_connections()),
        "Expected ~10-16, got {}",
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
    let cfg_cons = AdaptiveConfig {
        profile: AccelerationProfile::Conservative,
        ..Default::default()
    };
    let cons = AdaptiveController::new(cfg_cons, true);

    let cfg_agg = AdaptiveConfig {
        profile: AccelerationProfile::Aggressive,
        ..Default::default()
    };
    let agg = AdaptiveController::new(cfg_agg, true);

    assert!(cons.effective_gain_threshold() >= 0.12);
    assert!(agg.effective_gain_threshold() <= 0.05);
}

#[test]
fn test_slow_start_doubles_then_refines_linearly_and_conservative_stays_plus_one() {
    let mut balanced = AdaptiveController::new(AdaptiveConfig::default(), true);
    let mut now = Instant::now();
    // Initial window at N=1 -> strong gain starts slow-start (1 -> 2)
    let d1 = balanced.evaluate_sample_window_at(
        now + Duration::from_secs(2),
        ControllerSample {
            bytes_transferred: 2_000_000,
            sample_duration: Duration::from_secs(2),
            probe_warm: true,
            active_workers: 1,
            ..Default::default()
        },
    );
    assert!(matches!(
        d1,
        AdaptiveDecision::ScaleUp { from: 1, to: 2, .. }
    ));

    // Mark lane 2 warm, then measure >= +20% gain -> slow-start jump (2 -> 4)
    now += Duration::from_secs(3);
    let _ = balanced.evaluate_sample_window_at(
        now,
        ControllerSample {
            bytes_transferred: 100_000,
            sample_duration: Duration::from_millis(500),
            probe_warm: true,
            active_workers: 2,
            ..Default::default()
        },
    );
    let d2 = balanced.evaluate_sample_window_at(
        now + Duration::from_secs(2),
        ControllerSample {
            bytes_transferred: 4_000_000,
            sample_duration: Duration::from_secs(2),
            probe_warm: true,
            active_workers: 2,
            ..Default::default()
        },
    );
    assert!(matches!(
        d2,
        AdaptiveDecision::ScaleUp { from: 2, to: 4, .. }
    ));

    // Moderate gain (+10% over best) switches back to linear +1 (4 -> 5)
    now += Duration::from_secs(3);
    let _ = balanced.evaluate_sample_window_at(
        now,
        ControllerSample {
            bytes_transferred: 100_000,
            sample_duration: Duration::from_millis(500),
            probe_warm: true,
            active_workers: 4,
            ..Default::default()
        },
    );
    let d3 = balanced.evaluate_sample_window_at(
        now + Duration::from_secs(2),
        ControllerSample {
            bytes_transferred: 4_400_000,
            sample_duration: Duration::from_secs(2),
            probe_warm: true,
            active_workers: 4,
            ..Default::default()
        },
    );
    assert!(matches!(
        d3,
        AdaptiveDecision::ScaleUp { from: 4, to: 5, .. }
    ));

    // Conservative profile stays strictly +1 even on huge gain
    let cfg_cons = AdaptiveConfig {
        profile: AccelerationProfile::Conservative,
        ..Default::default()
    };
    let mut cons = AdaptiveController::new(cfg_cons, true);
    let mut t = Instant::now();
    let _ = cons.evaluate_sample_window_at(
        t + Duration::from_secs(2),
        ControllerSample {
            bytes_transferred: 2_000_000,
            sample_duration: Duration::from_secs(2),
            probe_warm: true,
            active_workers: 1,
            ..Default::default()
        },
    );
    t += Duration::from_secs(3);
    let _ = cons.evaluate_sample_window_at(
        t,
        ControllerSample {
            bytes_transferred: 100_000,
            sample_duration: Duration::from_millis(500),
            probe_warm: true,
            active_workers: 2,
            ..Default::default()
        },
    );
    let dc = cons.evaluate_sample_window_at(
        t + Duration::from_secs(2),
        ControllerSample {
            bytes_transferred: 5_000_000,
            sample_duration: Duration::from_secs(2),
            probe_warm: true,
            active_workers: 2,
            ..Default::default()
        },
    );
    assert!(matches!(
        dc,
        AdaptiveDecision::ScaleUp { from: 2, to: 3, .. }
    ));
}

#[test]
fn test_sync_resumed_connections_prevents_collapse_to_single_stream() {
    let cfg = AdaptiveConfig {
        auto_scale: true,
        min_connections: 1,
        max_connections: 32,
        max_connections_per_host: 32,
        ..Default::default()
    };
    let mut ctrl = AdaptiveController::new(cfg, true);
    ctrl.sync_resumed_connections(16);
    assert_eq!(ctrl.current_connections(), 16);
    assert_eq!(ctrl.stable_target(), 16);

    let mut t = Instant::now();
    // Warmup completion clears accumulator without counting cold handshake window
    let _ = ctrl.evaluate_sample_window_at(
        t + Duration::from_secs(1),
        ControllerSample {
            bytes_transferred: 500_000,
            sample_duration: Duration::from_secs(1),
            probe_warm: true,
            active_workers: 16,
            ..Default::default()
        },
    );
    t += Duration::from_secs(3);
    // Steady 10 MB/s (80 Mbps) across the 16 resumed workers
    let _ = ctrl.evaluate_sample_window_at(
        t,
        ControllerSample {
            bytes_transferred: 20_000_000,
            sample_duration: Duration::from_secs(2),
            probe_warm: true,
            active_workers: 16,
            ..Default::default()
        },
    );
    // Must stay at >= 16 streams instead of attributing 10 MB/s to N=1 and draining to 1
    assert!(
        ctrl.current_connections() >= 16,
        "Expected >= 16 connections after resume, got {}",
        ctrl.current_connections()
    );
    assert!(
        ctrl.stable_target() >= 16,
        "Expected stable_target >= 16 after resume, got {}",
        ctrl.stable_target()
    );
}
