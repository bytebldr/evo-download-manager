mod conflicts;
mod routing;

pub(super) use conflicts::guard_restricted_system_dir;
#[cfg(test)]
pub(super) use routing::classify_category;
pub(super) use routing::resolve_destination;

use edm_core::adaptive::types::TorrentPowerConfig;
use edm_core::adaptive::AdaptiveConfig;
use reqwest::Client;

use crate::state::AppState;

/// Resolved execution settings derived from `app_settings` and per-download overrides.
pub(super) struct ExecutionConfig {
    pub adaptive: AdaptiveConfig,
    pub proxy: Option<reqwest::Proxy>,
    pub proxy_url: Option<String>,
    pub no_proxy: bool,
    pub req_timeout_secs: u64,
    pub max_active_downloads: usize,
    pub torrent_power: Option<TorrentPowerConfig>,
}

impl ExecutionConfig {
    /// Build a configured `reqwest::Client` using the resolved timeout and proxy.
    /// Fails closed (returns Err) instead of silently falling back to an unproxied client.
    pub fn build_http_client(&self) -> Result<Client, String> {
        let mut builder = Client::builder()
            .timeout(std::time::Duration::from_secs(self.req_timeout_secs))
            .redirect(crate::os::safe_redirect_policy())
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/135.0.0.0 Safari/537.36 Edg/135.0.0.0");
        if self.no_proxy {
            builder = builder.no_proxy().dns_resolver(std::sync::Arc::new(
                edm_core::security::SafeDnsResolver {
                    allow_loopback: false,
                },
            ));
        } else if let Some(ref p) = self.proxy {
            builder = builder.proxy(p.clone());
        } else {
            builder =
                builder.dns_resolver(std::sync::Arc::new(edm_core::security::SafeDnsResolver {
                    allow_loopback: false,
                }));
        }
        builder
            .build()
            .map_err(|e| format!("Failed to build configured HTTP client: {}", e))
    }
}

/// Load `app_settings` JSON from the persistent store, if present and valid.
pub(super) fn load_app_settings(state: &AppState) -> Option<serde_json::Value> {
    state
        .store
        .get_setting("app_settings")
        .ok()
        .flatten()
        .and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok())
}

/// Read the configured maximum active downloads (minimum 1, default 3).
pub(super) fn read_max_active_downloads(settings_val: Option<&serde_json::Value>) -> usize {
    settings_val
        .and_then(|v| v.get("downloads"))
        .and_then(|d| d.get("maxActiveDownloads"))
        .and_then(|m| m.as_u64())
        .unwrap_or(3)
        .max(1) as usize
}

/// Load persisted per-category routing policies from SQLite settings.
pub(super) fn load_category_policies(state: &AppState) -> Vec<edm_core::routing::CategoryPolicy> {
    state
        .store
        .get_setting("routing_category_policies")
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Vec<edm_core::routing::CategoryPolicy>>(&raw).ok())
        .map(edm_core::routing::merge_category_policies)
        .unwrap_or_default()
}

/// Resolve `AdaptiveConfig`, proxy, and request timeout from `app_settings` and per-download overrides.
/// Fails closed if manual proxy mode specifies an empty or invalid proxy URL.
pub(super) fn resolve_adaptive_and_network(
    settings_val: Option<&serde_json::Value>,
    max_connections: Option<u32>,
) -> Result<(AdaptiveConfig, Option<reqwest::Proxy>, u64), String> {
    let mut adaptive = AdaptiveConfig::default();
    let mut auto_adaptive_streams = true;
    let mut settings_ceiling = adaptive.max_connections.clamp(1, 64);
    let mut single_stream_setting = false;

    let mut proxy: Option<reqwest::Proxy> = None;
    let mut req_timeout_secs = 45u64;

    if let Some(settings) = settings_val {
        if let Some(dl) = settings.get("downloads") {
            let has_auto_flag = dl.get("autoAdaptiveStreams").is_some();
            if let Some(auto_flag) = dl.get("autoAdaptiveStreams").and_then(|v| v.as_bool()) {
                auto_adaptive_streams = auto_flag;
            }
            if let Some(seg) = dl.get("segmentedDownloads").and_then(|v| v.as_str()) {
                if seg == "disabled" {
                    single_stream_setting = true;
                }
            }
            if let Some(conns) = dl.get("maxConnectionsPerFile").and_then(|v| v.as_u64()) {
                let raw = conns as u32;
                // Migrate legacy un-migrated SQLite settings (6 without autoAdaptiveStreams) to ceiling 32
                settings_ceiling = if !has_auto_flag && raw == 6 {
                    32
                } else {
                    raw.clamp(1, 64)
                };
            }
            if let Some(min_mb) = dl
                .get("minFileSizeForSegmentationMb")
                .and_then(|v| v.as_u64())
            {
                adaptive.min_chunk_size = min_mb.max(1) * 1024 * 1024;
            }
            if let Some(retries) = dl.get("maxRetries").and_then(|v| v.as_u64()) {
                adaptive.max_worker_retries = (retries.clamp(1, 20)) as u32;
            }
        }
        if let Some(net) = settings.get("network") {
            if let Some(t) = net.get("connectionTimeoutSeconds").and_then(|v| v.as_u64()) {
                if t > 0 {
                    req_timeout_secs = t;
                }
            }
            let proxy_mode = net
                .get("proxyMode")
                .and_then(|v| v.as_str())
                .unwrap_or("system");
            if proxy_mode == "manual" {
                let proto = net
                    .get("proxyProtocol")
                    .and_then(|v| v.as_str())
                    .unwrap_or("http")
                    .trim();
                let host = net
                    .get("proxyHost")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                let port = net
                    .get("proxyPort")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(8080);
                if host.is_empty() {
                    return Err("Manual proxy mode is enabled but proxy host is empty".into());
                }
                if port == 0 || port > 65535 {
                    return Err(format!("Invalid manual proxy port: {}", port));
                }
                let p_url = format!("{}://{}:{}", proto, host, port);
                edm_core::routing::validate_proxy_url(&p_url)
                    .map_err(|e| format!("Invalid manual proxy configuration: {}", e))?;
                let p = reqwest::Proxy::all(&p_url)
                    .map_err(|e| format!("Failed to configure manual proxy '{}': {}", p_url, e))?;
                proxy = Some(p);
            }
        }
    }

    match max_connections {
        // Explicit Single-Stream Compatibility override
        Some(1) => {
            adaptive.auto_scale = false;
            adaptive.initial_connections = 1;
            adaptive.min_connections = 1;
            adaptive.max_connections = 1;
        }
        // Explicit Auto (Adaptive) mode from UI
        Some(0) => {
            let ceiling = settings_ceiling.clamp(1, 64);
            if ceiling == 1 {
                adaptive.auto_scale = false;
                adaptive.initial_connections = 1;
                adaptive.min_connections = 1;
                adaptive.max_connections = 1;
            } else {
                adaptive.auto_scale = true;
                adaptive.initial_connections = 1;
                adaptive.min_connections = 1;
                adaptive.max_connections = ceiling;
            }
        }
        // Per-download upper ceiling override (e.g. 16, 32, 64)
        Some(conns) => {
            let ceiling = conns.clamp(1, 64);
            adaptive.auto_scale = auto_adaptive_streams && !single_stream_setting;
            adaptive.min_connections = if adaptive.auto_scale { 1 } else { ceiling };
            adaptive.initial_connections = if adaptive.auto_scale { 1 } else { ceiling };
            adaptive.max_connections = ceiling;
        }
        // Default / background tasks: inherit global settings
        None => {
            if single_stream_setting || settings_ceiling == 1 {
                adaptive.auto_scale = false;
                adaptive.initial_connections = 1;
                adaptive.min_connections = 1;
                adaptive.max_connections = 1;
            } else if auto_adaptive_streams {
                adaptive.auto_scale = true;
                adaptive.initial_connections = 1;
                adaptive.min_connections = 1;
                adaptive.max_connections = settings_ceiling;
            } else {
                adaptive.auto_scale = false;
                adaptive.initial_connections = settings_ceiling;
                adaptive.min_connections = settings_ceiling;
                adaptive.max_connections = settings_ceiling;
            }
        }
    }

    adaptive.max_connections_per_host = adaptive.max_connections;
    adaptive.tuning.max_connections_per_download = adaptive.max_connections;
    adaptive.request_timeout = std::time::Duration::from_secs(req_timeout_secs.max(5));
    Ok((adaptive, proxy, req_timeout_secs))
}

fn resolve_proxy_url(settings_val: Option<&serde_json::Value>) -> Result<Option<String>, String> {
    let Some(net) = settings_val.and_then(|v| v.get("network")) else {
        return Ok(None);
    };
    let proxy_mode = net
        .get("proxyMode")
        .and_then(|v| v.as_str())
        .unwrap_or("system");
    if proxy_mode != "manual" {
        return Ok(None);
    }
    let proto = net
        .get("proxyProtocol")
        .and_then(|v| v.as_str())
        .unwrap_or("http")
        .trim();
    let host = net
        .get("proxyHost")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let port = net
        .get("proxyPort")
        .and_then(|v| v.as_u64())
        .unwrap_or(8080);
    if host.is_empty() {
        return Err("Manual proxy mode is enabled but proxy host is empty".into());
    }
    if port == 0 || port > 65535 {
        return Err(format!("Invalid manual proxy port: {}", port));
    }
    let p_url = format!("{}://{}:{}", proto, host, port);
    edm_core::routing::validate_proxy_url(&p_url)
        .map_err(|e| format!("Invalid manual proxy configuration: {}", e))?;
    Ok(Some(p_url))
}

/// Resolve a matching domain proxy rule when no global manual proxy is configured.
pub(super) fn resolve_domain_proxy_rule(state: &AppState, url: &str) -> Option<String> {
    let raw = state
        .store
        .get_setting("routing_domain_proxy_rules")
        .ok()
        .flatten()?;
    let rules = serde_json::from_str::<Vec<edm_core::routing::DomainProxyRule>>(&raw).ok()?;
    edm_core::routing::resolve_proxy_for_url(url, &rules)
}

/// Mutable request fields updated by a persisted `RequestOverride`.
pub(super) struct TaskRequestFields<'a> {
    pub url: &'a mut String,
    pub cookies: &'a mut Option<String>,
    pub referer: &'a mut Option<String>,
    pub user_agent: &'a mut Option<String>,
    pub proxy_url: &'a mut Option<String>,
    pub extra_headers: &'a mut Vec<(String, String)>,
}

/// Apply a persisted per-task request override (`task_request_override_<id>`) if present and valid.
/// Forwards arbitrary validated custom headers (including `Authorization`) via `extra_headers`.
pub(super) fn apply_task_request_override(
    state: &AppState,
    id: uuid::Uuid,
    fields: TaskRequestFields<'_>,
) {
    let key = format!("task_request_override_{}", id);
    let Some(raw) = state.store.get_setting(&key).ok().flatten() else {
        return;
    };
    let Ok(ov) = serde_json::from_str::<edm_core::routing::RequestOverride>(&raw) else {
        return;
    };
    if ov.validate().is_err() {
        tracing::warn!("Ignoring invalid request override for task {}", id);
        return;
    }
    if let Some(ref ov_url) = ov.url {
        let trimmed = ov_url.trim();
        if !trimmed.is_empty() {
            *fields.url = trimmed.to_string();
        }
    }
    if let Some(ref ov_proxy) = ov.proxy_url {
        let trimmed = ov_proxy.trim();
        if !trimmed.is_empty() {
            *fields.proxy_url = Some(trimmed.to_string());
        }
    }
    for (name, value) in &ov.headers {
        let trimmed_name = name.trim();
        match trimmed_name.to_ascii_lowercase().as_str() {
            "cookie" => *fields.cookies = Some(value.clone()),
            "referer" => *fields.referer = Some(value.clone()),
            "user-agent" => *fields.user_agent = Some(value.clone()),
            _ => {
                fields
                    .extra_headers
                    .retain(|(k, _)| !k.eq_ignore_ascii_case(trimmed_name));
                fields
                    .extra_headers
                    .push((trimmed_name.to_string(), value.clone()));
            }
        }
    }
}

/// Build `AdaptiveConfig`, proxy, timeout, concurrency, and torrent power settings.
pub(super) fn build_execution_config(
    state: &AppState,
    settings_val: Option<&serde_json::Value>,
    max_connections: Option<u32>,
    is_p2p_or_torrent: bool,
    torrent_power_override: Option<TorrentPowerConfig>,
) -> Result<ExecutionConfig, String> {
    let (adaptive, proxy, req_timeout_secs) =
        resolve_adaptive_and_network(settings_val, max_connections)?;
    let proxy_url = resolve_proxy_url(settings_val)?;

    let torrent_power = if is_p2p_or_torrent {
        torrent_power_override.or_else(|| {
            state
                .store
                .get_setting("torrent_power_defaults")
                .ok()
                .flatten()
                .and_then(|s| serde_json::from_str::<TorrentPowerConfig>(&s).ok())
        })
    } else {
        None
    };

    let no_proxy = settings_val
        .and_then(|s| s.get("network"))
        .and_then(|n| n.get("proxyMode"))
        .and_then(|v| v.as_str())
        == Some("direct");

    Ok(ExecutionConfig {
        adaptive,
        proxy,
        proxy_url,
        no_proxy,
        req_timeout_secs,
        max_active_downloads: read_max_active_downloads(settings_val),
        torrent_power,
    })
}

// Classify a download into a canonical category name from its filename and target flags.

#[cfg(test)]
mod tests;
