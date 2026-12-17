use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportProtocol {
    #[default]
    Http1,
    Http2,
    Http3,
}

impl TransportProtocol {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Http1 => "HTTP/1.1",
            Self::Http2 => "HTTP/2",
            Self::Http3 => "HTTP/3",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccelerationMode {
    Auto,
    Optimizing,
    Stable,
    Limited,
    FallbackSingleStream,
}

impl AccelerationMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Optimizing => "Optimizing",
            Self::Stable => "Stable",
            Self::Limited => "Limited",
            Self::FallbackSingleStream => "Single Stream",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccelerationProfile {
    Conservative,
    #[default]
    Balanced,
    Aggressive,
}

fn default_auto_scale() -> bool {
    true
}

fn default_request_timeout() -> Duration {
    Duration::from_secs(20)
}

fn default_enable_hedged_requests() -> bool {
    true
}

fn default_max_hedged_workers() -> u32 {
    2
}

/// Centralized tuning parameters for the linear-ramp adaptive engine.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AdaptiveTuning {
    pub max_connections_per_download: u32,
    pub ramp_step: u32,
    pub warmup_secs: f64,
    pub max_warmup_wait_secs: f64,
    pub window_secs: f64,
    pub decision_confirm_windows: u32,
    pub slope_steps: usize,
    pub ramp_continue_ratio: f64,
    pub ramp_fail_confirm: u32,
    pub knee_fraction: f64,
    pub reprobe_interval_secs: u64,
    pub server_cap_ttl_secs: u64,
    pub slow_lane_ratio: f64,
    pub replace_cooldown_secs: u64,
    pub chunk_target_secs: u64,
    pub min_chunk_bytes: u64,
    pub max_chunk_bytes: u64,
    pub collapse_ratio: f64,
}

impl Default for AdaptiveTuning {
    fn default() -> Self {
        Self {
            max_connections_per_download: 64,
            ramp_step: 1,
            warmup_secs: 1.0,
            max_warmup_wait_secs: 4.0,
            window_secs: 2.0,
            decision_confirm_windows: 2,
            slope_steps: 4,
            ramp_continue_ratio: 0.03,
            ramp_fail_confirm: 4,
            knee_fraction: 0.95,
            reprobe_interval_secs: 30,
            server_cap_ttl_secs: 300,
            slow_lane_ratio: 0.25,
            replace_cooldown_secs: 10,
            chunk_target_secs: 6,
            min_chunk_bytes: 1024 * 1024,      // 1 MiB minimum split
            max_chunk_bytes: 32 * 1024 * 1024, // 32 MiB
            collapse_ratio: 0.5,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BottleneckClass {
    ServerPerConnThrottle,
    LinkSaturated,
    ServerConnLimit,
    LocalDiskLimited,
    UserLimited,
    HostGateLimited,
    #[default]
    Unknown,
}

impl BottleneckClass {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ServerPerConnThrottle => "ServerPerConnThrottle",
            Self::LinkSaturated => "LinkSaturated",
            Self::ServerConnLimit => "ServerConnLimit",
            Self::LocalDiskLimited => "LocalDiskLimited",
            Self::UserLimited => "UserLimited",
            Self::HostGateLimited => "HostGateLimited",
            Self::Unknown => "Unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControllerPhase {
    #[default]
    Ramp,
    Search,
    Hold,
    Reprobe,
    Limited,
    FallbackSingleStream,
}

impl ControllerPhase {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ramp => "Ramp",
            Self::Search => "Search",
            Self::Hold => "Hold",
            Self::Reprobe => "Reprobe",
            Self::Limited => "Limited",
            Self::FallbackSingleStream => "FallbackSingleStream",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdaptiveConfig {
    pub initial_connections: u32,
    pub min_connections: u32,
    pub max_connections: u32,
    pub max_connections_per_host: u32,
    pub min_chunk_size: u64, // e.g. 1 MiB or 512 KiB
    pub sample_interval: Duration,
    pub cooldown_duration: Duration,
    pub throughput_gain_threshold: f64, // e.g. +8% (0.08)
    pub throughput_drop_threshold: f64, // e.g. -5% (-0.05)
    pub stall_timeout: Duration,        // e.g. 8s
    pub max_worker_retries: u32,
    #[serde(default = "default_auto_scale")]
    pub auto_scale: bool,
    #[serde(default = "default_request_timeout")]
    pub request_timeout: Duration,
    #[serde(default = "default_enable_hedged_requests")]
    pub enable_hedged_requests: bool,
    #[serde(default = "default_max_hedged_workers")]
    pub max_hedged_workers: u32,
    #[serde(default)]
    pub profile: AccelerationProfile,
    #[serde(default)]
    pub tuning: AdaptiveTuning,
    #[serde(default)]
    pub even_mode: bool,
}

impl Default for AdaptiveConfig {
    fn default() -> Self {
        Self {
            initial_connections: 1,
            min_connections: 1,
            max_connections: 64,
            max_connections_per_host: 64,
            min_chunk_size: 1024 * 1024, // 1 MiB minimum split
            sample_interval: Duration::from_millis(250),
            cooldown_duration: Duration::from_secs(2),
            throughput_gain_threshold: 0.08,
            throughput_drop_threshold: -0.15,
            stall_timeout: Duration::from_secs(8),
            max_worker_retries: 5,
            auto_scale: true,
            request_timeout: Duration::from_secs(20),
            enable_hedged_requests: true,
            max_hedged_workers: 2,
            profile: AccelerationProfile::Balanced,
            tuning: AdaptiveTuning::default(),
            even_mode: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerStatus {
    Connecting,
    Downloading,
    Stalled,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorkerTelemetry {
    pub idx: u32,
    pub start: u64,
    pub end: u64,
    pub pos: u64,
    pub bytes_downloaded: u64,
    pub speed_bps: u64,
    #[serde(default)]
    pub bytes_per_sec: u64,
    #[serde(default)]
    pub first_byte_latency_ms: Option<u64>,
    #[serde(default)]
    pub last_byte_at_ms: u64,
    pub status: WorkerStatus,
    pub retry_count: u32,
    #[serde(default)]
    pub http_version: String,
    #[serde(default)]
    pub last_status_code: Option<u16>,
    #[serde(default)]
    pub longest_chunk_gap_ms: u64,
    #[serde(default)]
    pub disk_write_wait_ms: u64,
    #[serde(default)]
    pub bytes_last_250ms: u64,
}

impl Default for WorkerStatus {
    fn default() -> Self {
        Self::Connecting
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdaptiveTelemetry {
    pub download_id: String,
    pub total_bytes: Option<u64>,
    pub downloaded_bytes: u64,
    pub progress_pct: f64,
    pub instant_throughput_bps: u64,
    pub rolling_throughput_bps: u64,
    #[serde(default)]
    pub aggregate_goodput_bytes_per_sec: u64,
    #[serde(default)]
    pub upload_throughput_bps: u64,
    #[serde(default)]
    pub uploaded_bytes: u64,
    pub active_connections: u32,
    #[serde(default)]
    pub open_workers: u32,
    #[serde(default)]
    pub active_workers: u32,
    #[serde(default)]
    pub efficiency: f64,
    #[serde(default)]
    pub target_connections: u32,
    #[serde(default)]
    pub live_workers: u32,
    pub max_allowed_connections: u32,
    pub mode: AccelerationMode,
    pub eta_seconds: Option<u64>,
    pub decision_reason: String,
    #[serde(default)]
    pub phase: Option<String>,
    pub workers: Vec<WorkerTelemetry>,
    #[serde(default)]
    pub completed_ranges: Vec<(u64, u64)>,
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub negotiated_protocol: String,
    #[serde(default)]
    pub hedged_requests_won: u32,
    #[serde(default)]
    pub coalesced_write_ops: u64,
    #[serde(default)]
    pub writer_channel_depth: usize,
    #[serde(default)]
    pub writer_channel_capacity: usize,
    #[serde(default)]
    pub writer_fill_ratio: f64,
    #[serde(default)]
    pub total_retries: u32,
    #[serde(default)]
    pub http_429_count: u32,
    #[serde(default)]
    pub http_503_count: u32,
    #[serde(default)]
    pub reset_count: u32,
    #[serde(default)]
    pub bottleneck: BottleneckClass,
    #[serde(default)]
    pub mirror_lanes: HashMap<String, u32>,
    #[serde(default)]
    pub server_cap: Option<u32>,
    #[serde(default)]
    pub server_cap_ttl_secs: Option<u64>,
    #[serde(default)]
    pub global_share: u32,
    #[serde(default)]
    pub slope: f64,
    #[serde(default)]
    pub fair_share_bps: f64,
    #[serde(default)]
    pub median_conn_bps: f64,
    #[serde(default)]
    pub warm_lanes: u32,
    #[serde(default)]
    pub guard_fired: Option<String>,
    #[serde(default)]
    pub decision_log: Vec<String>,
}

impl Default for AdaptiveTelemetry {
    fn default() -> Self {
        Self {
            download_id: String::new(),
            total_bytes: None,
            downloaded_bytes: 0,
            progress_pct: 0.0,
            instant_throughput_bps: 0,
            rolling_throughput_bps: 0,
            aggregate_goodput_bytes_per_sec: 0,
            upload_throughput_bps: 0,
            uploaded_bytes: 0,
            active_connections: 0,
            open_workers: 0,
            active_workers: 0,
            efficiency: 0.0,
            target_connections: 0,
            live_workers: 0,
            max_allowed_connections: 0,
            mode: AccelerationMode::Auto,
            eta_seconds: None,
            decision_reason: String::new(),
            phase: None,
            workers: Vec::new(),
            completed_ranges: Vec::new(),
            updated_at: Utc::now(),
            negotiated_protocol: String::new(),
            hedged_requests_won: 0,
            coalesced_write_ops: 0,
            writer_channel_depth: 0,
            writer_channel_capacity: 0,
            writer_fill_ratio: 0.0,
            total_retries: 0,
            http_429_count: 0,
            http_503_count: 0,
            reset_count: 0,
            bottleneck: BottleneckClass::Unknown,
            mirror_lanes: HashMap::new(),
            server_cap: None,
            server_cap_ttl_secs: None,
            global_share: 0,
            slope: 0.0,
            fair_share_bps: 0.0,
            median_conn_bps: 0.0,
            warm_lanes: 0,
            guard_fired: None,
            decision_log: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdaptiveDecision {
    ScaleUp {
        from: u32,
        to: u32,
        reason: String,
    },
    ScaleDown {
        from: u32,
        to: u32,
        reason: String,
    },
    HoldStable {
        connections: u32,
        reason: String,
    },
    LimitRate {
        retry_after: Option<Duration>,
        reason: String,
    },
    FallbackSingleStream {
        reason: String,
    },
}

/// Per-task BitTorrent power options (subfolder, sequential, seeding caps, trackers/DHT/PEX).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TorrentPowerConfig {
    pub sequential: bool,
    pub seed_ratio_limit: Option<f64>,
    pub seed_time_limit_mins: Option<u64>,
    pub create_subfolder: bool,
    pub custom_folder_name: Option<String>,
    pub auto_update_trackers: bool,
    pub enable_dht: bool,
    pub enable_pex: bool,
}

impl Default for TorrentPowerConfig {
    fn default() -> Self {
        Self {
            sequential: false,
            seed_ratio_limit: None,
            seed_time_limit_mins: None,
            create_subfolder: true,
            custom_folder_name: None,
            auto_update_trackers: false,
            enable_dht: true,
            enable_pex: true,
        }
    }
}
