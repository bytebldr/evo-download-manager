use edm_store::Store;
use reqwest::header::{ACCEPT_ENCODING, COOKIE, LOCATION, RANGE, REFERER, USER_AGENT};
use reqwest::Client;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use url::Url;
use uuid::Uuid;

use super::client_registry::ClientRegistry;
use super::host_gate::HostRegistry;
use super::types::{AdaptiveConfig, AdaptiveTelemetry, TransportProtocol};
use super::worker::{origin_key, protocol_from_version};
use crate::limiter::TokenBucketLimiter;

pub type TelemetryCallback = Arc<dyn Fn(AdaptiveTelemetry) + Send + Sync>;

pub(super) const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/135.0.0.0 Safari/537.36 Edg/135.0.0.0";
pub(super) const MAX_REDIRECT_HOPS: usize = 15;
pub(super) const TAIL_THRESHOLD_BYTES: u64 = 5 * 1024 * 1024;
pub(super) const GLOBAL_CONNECTION_BUDGET: u32 = 64;

pub(super) struct ActiveDownloadGuard {
    pub(super) id: Uuid,
    pub(super) active_downloads: Arc<std::sync::atomic::AtomicU32>,
    pub(super) allocator: Arc<Mutex<GlobalBudgetAllocator>>,
}
impl Drop for ActiveDownloadGuard {
    fn drop(&mut self) {
        self.active_downloads.fetch_sub(1, Ordering::AcqRel);
        if let Ok(mut alloc) = self.allocator.lock() {
            alloc.remove(self.id);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BudgetState {
    Ramping,
    Holding(u32),
    Limited(u32),
}

#[derive(Debug, Clone)]
struct BudgetEntry {
    state: BudgetState,
    throughput_bps: f64,
    allocated: u32,
}

#[derive(Debug)]
pub(crate) struct GlobalBudgetAllocator {
    total_budget: u32,
    entries: HashMap<Uuid, BudgetEntry>,
    last_rebalance: Instant,
}

impl GlobalBudgetAllocator {
    pub fn new(total_budget: u32) -> Self {
        Self {
            total_budget: total_budget.max(1),
            entries: HashMap::new(),
            last_rebalance: Instant::now(),
        }
    }

    pub fn update_download(&mut self, id: Uuid, state: BudgetState, throughput_bps: f64) {
        let is_new = !self.entries.contains_key(&id);
        let entry = self.entries.entry(id).or_insert(BudgetEntry {
            state,
            throughput_bps,
            allocated: self.total_budget,
        });
        entry.state = state;
        entry.throughput_bps = throughput_bps;
        if is_new || self.last_rebalance.elapsed() >= Duration::from_secs(5) {
            self.rebalance();
        }
    }

    pub fn remove(&mut self, id: Uuid) {
        self.entries.remove(&id);
        self.rebalance();
    }

    pub fn share_for(&mut self, id: Uuid) -> u32 {
        if self.entries.len() <= 1 {
            return self.total_budget;
        }
        self.entries
            .get(&id)
            .map(|e| e.allocated.max(1))
            .unwrap_or(self.total_budget)
    }

    fn rebalance(&mut self) {
        self.last_rebalance = Instant::now();
        let count = self.entries.len() as u32;
        if count == 0 {
            return;
        }
        if count == 1 {
            for e in self.entries.values_mut() {
                e.allocated = self.total_budget;
            }
            return;
        }
        let min_floor = (self.total_budget / (2 * count))
            .max(4)
            .min(self.total_budget);
        let mut held_sum = 0u32;
        let mut ramping_ids = Vec::new();
        let mut holding_ids = Vec::new();

        for (&id, e) in &self.entries {
            match e.state {
                BudgetState::Holding(knee) => {
                    held_sum = held_sum.saturating_add(knee.max(min_floor));
                    holding_ids.push((id, knee.max(min_floor), e.throughput_bps));
                }
                BudgetState::Limited(cap) => {
                    held_sum = held_sum.saturating_add(cap.max(1));
                    holding_ids.push((id, cap.max(1), e.throughput_bps));
                }
                BudgetState::Ramping => {
                    ramping_ids.push(id);
                }
            }
        }

        let min_for_ramping = (ramping_ids.len() as u32).saturating_mul(min_floor);
        if held_sum.saturating_add(min_for_ramping) <= self.total_budget {
            for (id, want, _) in holding_ids {
                if let Some(e) = self.entries.get_mut(&id) {
                    e.allocated = want;
                }
            }
            let remaining = self.total_budget.saturating_sub(held_sum);
            if !ramping_ids.is_empty() {
                let per_ramp = (remaining / ramping_ids.len() as u32).max(min_floor);
                for id in ramping_ids {
                    if let Some(e) = self.entries.get_mut(&id) {
                        e.allocated = per_ramp.min(self.total_budget);
                    }
                }
            }
        } else {
            // Total demand exceeds budget: give every download at least min_floor,
            // then split any remainder proportionally to throughput.
            let base_used = count.saturating_mul(min_floor);
            let extra = self.total_budget.saturating_sub(base_used);
            let total_bps: f64 = self
                .entries
                .values()
                .map(|e| e.throughput_bps.max(100_000.0))
                .sum();
            for e in self.entries.values_mut() {
                let frac = e.throughput_bps.max(100_000.0) / total_bps.max(1.0);
                let add = (extra as f64 * frac).floor() as u32;
                e.allocated = min_floor.saturating_add(add).min(self.total_budget);
            }
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct MirrorLaneState {
    pub(super) id: usize,
    pub(super) url: String,
    pub(super) is_third_party: bool,
    pub(super) etag: Option<String>,
    pub(super) rate_ewma_bps: f64,
    pub(super) mirror_cap: Option<u32>,
    pub(super) mirror_cap_expires: Option<Instant>,
    pub(super) quarantined_until: Option<Instant>,
}

impl MirrorLaneState {
    pub(super) fn effective_cap(&mut self, max_per_download: u32, now: Instant) -> u32 {
        if let (Some(cap), Some(exp)) = (self.mirror_cap, self.mirror_cap_expires) {
            if now >= exp {
                self.mirror_cap = None;
                self.mirror_cap_expires = None;
            } else {
                return cap.min(max_per_download).max(1);
            }
        }
        max_per_download.max(1)
    }
}

#[derive(Clone, Default)]
pub struct AdaptiveDownloadTask {
    pub id: Uuid,
    pub url: String,
    pub filename: String,
    pub save_dir: PathBuf,
    pub config: AdaptiveConfig,
    pub limiter: Option<TokenBucketLimiter>,
    pub cancelled: Arc<AtomicBool>,
    pub cookies: Option<String>,
    pub referer: Option<String>,
    pub user_agent: Option<String>,
    /// Arbitrary request headers (e.g., `Authorization`). Validated CRLF-free; stripped on cross-origin redirects/mirrors.
    pub extra_headers: Vec<(String, String)>,
    pub selected_files: Option<Vec<usize>>,
    pub torrent_power: Option<crate::adaptive::types::TorrentPowerConfig>,
    pub proxy_url: Option<String>,
    pub expected_hash: Option<(String, String)>,
    pub mirror_urls: Vec<String>,
}

pub(super) struct RedirectRequestHeaders<'a> {
    pub(super) cookies: Option<&'a str>,
    pub(super) referer: Option<&'a str>,
    pub(super) user_agent: Option<&'a str>,
    pub(super) extra_headers: &'a [(String, String)],
}

/// Validate a custom `(name, value)` request header, rejecting control characters and
/// hop-by-hop/range/encoding headers that would break adaptive framing.
pub(crate) fn parse_safe_extra_header(
    name: &str,
    value: &str,
) -> Option<(reqwest::header::HeaderName, reqwest::header::HeaderValue)> {
    let trimmed_name = name.trim();
    if trimmed_name.is_empty()
        || trimmed_name.contains(['\r', '\n', '\0'])
        || value.contains(['\r', '\n', '\0'])
    {
        return None;
    }
    let lower = trimmed_name.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "host"
            | "content-length"
            | "transfer-encoding"
            | "connection"
            | "range"
            | "if-range"
            | "accept-encoding"
    ) {
        return None;
    }
    let h_name = reqwest::header::HeaderName::from_bytes(trimmed_name.as_bytes()).ok()?;
    let h_val = reqwest::header::HeaderValue::from_str(value).ok()?;
    Some((h_name, h_val))
}

pub struct AdaptiveEngine {
    #[allow(dead_code)]
    pub(super) client: Client,
    pub(super) store: Store,
    pub(super) client_registry: ClientRegistry,
    pub(super) host_registry: HostRegistry,
    pub(super) active_downloads: Arc<std::sync::atomic::AtomicU32>,
    pub(super) budget_allocator: Arc<Mutex<GlobalBudgetAllocator>>,
}

impl AdaptiveEngine {
    pub fn try_new(store: Store) -> Result<Self, String> {
        let client = Client::builder()
            .http2_adaptive_window(true)
            .tcp_nodelay(true)
            .pool_max_idle_per_host(64)
            .pool_idle_timeout(Some(Duration::from_secs(90)))
            .tcp_keepalive(Some(Duration::from_secs(30)))
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(DEFAULT_USER_AGENT)
            .build()
            .map_err(|e| format!("Failed to build HTTP client: {}", e))?;

        Ok(Self {
            client,
            store,
            client_registry: ClientRegistry::default(),
            host_registry: HostRegistry::default(),
            active_downloads: Arc::new(std::sync::atomic::AtomicU32::new(0)),
            budget_allocator: Arc::new(Mutex::new(GlobalBudgetAllocator::new(
                GLOBAL_CONNECTION_BUDGET,
            ))),
        })
    }

    pub fn new(store: Store) -> Self {
        Self::try_new(store).expect("AdaptiveEngine HTTP client initialization failed")
    }

    pub fn with_allow_loopback(mut self, allow: bool) -> Self {
        self.client_registry = ClientRegistry::new_with_policy(16, allow);
        self
    }

    /// Resolves HTTP redirects manually with `Policy::none()`, permanently stripping
    /// `Cookie`/`Referer`/`extra_headers` after any cross-origin hop, and detects the HTTP protocol.
    pub(super) async fn resolve_safe_redirects_with_client(
        &self,
        client: &Client,
        url_str: &str,
        req_headers: RedirectRequestHeaders<'_>,
        request_timeout: Duration,
    ) -> Result<
        (
            String,
            Option<String>,
            Option<String>,
            Vec<(String, String)>,
            TransportProtocol,
        ),
        String,
    > {
        let RedirectRequestHeaders {
            cookies,
            referer,
            user_agent,
            extra_headers,
        } = req_headers;
        let Ok(initial_url) = Url::parse(url_str) else {
            return Ok((
                url_str.to_string(),
                cookies.map(str::to_string),
                referer.map(str::to_string),
                extra_headers.to_vec(),
                TransportProtocol::Http1,
            ));
        };
        let initial_origin = origin_key(&initial_url);
        let mut current_url = initial_url;
        let mut detected_proto = TransportProtocol::Http1;
        let mut use_get_range = false;
        let mut crossed_origin = false;

        for _ in 0..MAX_REDIRECT_HOPS {
            if origin_key(&current_url) != initial_origin {
                crossed_origin = true;
            }
            let mut req = if use_get_range {
                client.get(current_url.as_str()).header(RANGE, "bytes=0-0")
            } else {
                client.head(current_url.as_str())
            };
            req = req
                .header(ACCEPT_ENCODING, "identity")
                .header(reqwest::header::ACCEPT, "*/*")
                .header(reqwest::header::ACCEPT_LANGUAGE, "en-US,en;q=0.9");

            if !crossed_origin {
                if let Some(c) = cookies {
                    req = req.header(COOKIE, c);
                }
                if let Some(r) = referer {
                    req = req.header(REFERER, r);
                }
                for (name, value) in extra_headers {
                    if let Some((hn, hv)) = parse_safe_extra_header(name, value) {
                        req = req.header(hn, hv);
                    }
                }
            }
            if let Some(ua) = user_agent {
                req = req.header(USER_AGENT, ua);
            }

            let Ok(Ok(resp)) = tokio::time::timeout(request_timeout, req.send()).await else {
                break;
            };

            detected_proto = protocol_from_version(resp.version());

            if resp.status().is_redirection() {
                if let Some(loc) = resp.headers().get(LOCATION).and_then(|v| v.to_str().ok()) {
                    let next_url = current_url.join(loc).map_err(|e| {
                        format!(
                            "Invalid redirect Location '{}': {}",
                            crate::observability::redact_secrets(loc),
                            e
                        )
                    })?;
                    if next_url.scheme() != "http" && next_url.scheme() != "https" {
                        return Err(format!(
                            "Blocked redirect to non-HTTP(S) scheme '{}'",
                            next_url.scheme()
                        ));
                    }
                    crate::security::validate_redirect_target(&current_url, &next_url, false)?;
                    current_url = next_url;
                    continue;
                }
                break;
            }

            if !use_get_range && matches!(resp.status().as_u16(), 400 | 403 | 405 | 501) {
                use_get_range = true;
                continue;
            }

            break;
        }

        if origin_key(&current_url) != initial_origin {
            crossed_origin = true;
        }
        Ok((
            current_url.to_string(),
            if !crossed_origin {
                cookies.map(str::to_string)
            } else {
                None
            },
            if !crossed_origin {
                referer.map(str::to_string)
            } else {
                None
            },
            if !crossed_origin {
                extra_headers.to_vec()
            } else {
                Vec::new()
            },
            detected_proto,
        ))
    }
}

mod download;
mod helpers;

pub(crate) use helpers::{has_expiry_query_params, is_unexpected_html_response};

#[cfg(test)]
mod tests;
