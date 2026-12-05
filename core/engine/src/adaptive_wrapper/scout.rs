use super::types::EndpointCandidate;
use reqwest::header::{HeaderMap, AUTHORIZATION, COOKIE};
use reqwest::Client;
use std::time::{Duration, Instant};
use tokio::time::timeout;

pub struct Scout;

impl Scout {
    /// Latency budget for speculative mirror racing
    pub const RACE_TIMEOUT: Duration = Duration::from_millis(600);

    /// Strip authentication cookies and Authorization headers for third-party mirror URLs
    pub fn sanitize_headers_for_mirror(is_mirror: bool, headers: &mut HeaderMap) {
        if is_mirror {
            headers.remove(AUTHORIZATION);
            headers.remove(COOKIE);
        }
    }

    /// Races multiple endpoint candidates in parallel with a strict 600ms timeout.
    /// Returns `(winning_url, ranked_fallbacks)` sorted by measured TTFB.
    pub async fn race_endpoints_ranked(
        candidates: &[EndpointCandidate],
        fallback_url: &str,
        client: &Client,
    ) -> (String, Vec<String>) {
        if candidates.is_empty() {
            return (fallback_url.to_string(), Vec::new());
        }
        if candidates.len() == 1 {
            return (candidates[0].url.clone(), Vec::new());
        }

        let mut set = tokio::task::JoinSet::new();

        for candidate in candidates {
            let url = candidate.url.clone();
            let c = client.clone();
            set.spawn(async move {
                let start = Instant::now();
                let res = c
                    .get(&url)
                    .header("Range", "bytes=0-0")
                    .header("Accept-Encoding", "identity")
                    .send()
                    .await;

                match res {
                    Ok(resp) if resp.status().is_success() || resp.status().as_u16() == 206 => {
                        Some((url, start.elapsed()))
                    }
                    _ => None,
                }
            });
        }

        let race_fut = async {
            let mut results: Vec<(String, Duration)> = Vec::with_capacity(candidates.len());
            while let Some(res) = set.join_next().await {
                if let Ok(Some((url, ttfb))) = res {
                    let is_fast = ttfb < Duration::from_millis(100);
                    results.push((url, ttfb));
                    if is_fast && results.len() == 1 {
                        break;
                    }
                }
            }
            results.sort_by_key(|(_, ttfb)| *ttfb);
            results
        };

        let ranked = match timeout(Self::RACE_TIMEOUT, race_fut).await {
            Ok(list) if !list.is_empty() => list,
            _ => return (fallback_url.to_string(), Vec::new()),
        };

        let mut urls = ranked.into_iter().map(|(u, _)| u);
        let winner = urls.next().unwrap_or_else(|| fallback_url.to_string());
        let mut fallbacks: Vec<String> = urls.filter(|u| u != &winner).collect();
        for c in candidates {
            if c.url != winner && !fallbacks.contains(&c.url) {
                fallbacks.push(c.url.clone());
            }
        }
        (winner, fallbacks)
    }

    /// Races multiple endpoint candidates in parallel with a strict 600ms timeout.
    /// Returns the fastest responsive URL, or falls back to the default original URL.
    pub async fn race_endpoints(
        candidates: &[EndpointCandidate],
        fallback_url: &str,
        client: &Client,
    ) -> String {
        Self::race_endpoints_ranked(candidates, fallback_url, client)
            .await
            .0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

    #[tokio::test]
    async fn test_sanitize_headers_for_mirror() {
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, HeaderValue::from_static("Bearer secret_key"));
        headers.insert(COOKIE, HeaderValue::from_static("session=abc"));

        // Origin preserves auth
        Scout::sanitize_headers_for_mirror(false, &mut headers);
        assert!(headers.contains_key(AUTHORIZATION));
        assert!(headers.contains_key(COOKIE));

        // Third-party mirror strips auth
        Scout::sanitize_headers_for_mirror(true, &mut headers);
        assert!(!headers.contains_key(AUTHORIZATION));
        assert!(!headers.contains_key(COOKIE));
    }
}
