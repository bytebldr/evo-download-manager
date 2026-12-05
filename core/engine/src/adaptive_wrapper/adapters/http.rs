use crate::adaptive::AdaptiveDownloadTask;
use crate::adaptive::TelemetryCallback;
use crate::adaptive_wrapper::scout::Scout;
use crate::adaptive_wrapper::traits::AdaptiveWrapperAdapter;
use crate::adaptive_wrapper::types::{
    ChunkingStrategy, EndpointCandidate, PostFlightContext, PreFlightExecution, PreFlightPlan,
};
use async_trait::async_trait;
use reqwest::Client;
use std::path::PathBuf;

pub struct HttpAdapter;

#[async_trait]
impl AdaptiveWrapperAdapter for HttpAdapter {
    async fn pre_flight(
        &self,
        task: &AdaptiveDownloadTask,
        client: &Client,
    ) -> Result<PreFlightPlan, String> {
        let mut clean_task = task.clone();
        let max_conns = clean_task.config.max_connections.clamp(1, 64) as usize;
        let mut fallback_urls = Vec::new();

        // Race unauthenticated HTTP mirrors when mirror_urls are supplied
        if !clean_task.mirror_urls.is_empty() && clean_task.cookies.is_none() {
            let mut candidates = Vec::with_capacity(1 + clean_task.mirror_urls.len());
            candidates.push(EndpointCandidate {
                name: "origin".to_string(),
                url: clean_task.url.clone(),
                priority: 1,
            });
            for (i, m) in clean_task.mirror_urls.iter().enumerate() {
                if m != &clean_task.url {
                    candidates.push(EndpointCandidate {
                        name: format!("mirror-{}", i + 1),
                        url: m.clone(),
                        priority: (i + 2).min(255) as u8,
                    });
                }
            }
            let (winner, ranked_fallbacks) =
                Scout::race_endpoints_ranked(&candidates, &clean_task.url, client).await;
            clean_task.url = winner;
            fallback_urls = ranked_fallbacks;
        }

        // Defer authoritative Range/header/ALPN probing to AdaptiveEngine (with full cookies/UA/referer).
        let chunk_strategy = ChunkingStrategy::StandardAdaptive {
            initial_chunk_size: clean_task.config.min_chunk_size,
            max_connections: max_conns,
        };

        Ok(PreFlightPlan {
            execution: PreFlightExecution::SingleStream(clean_task),
            chunk_strategy,
            expected_size: None,
            expected_hash: None,
            suggested_filename: None,
            fallback_urls,
        })
    }

    async fn post_flight(
        &self,
        ctx: PostFlightContext,
        _telemetry_cb: Option<TelemetryCallback>,
    ) -> Result<PathBuf, String> {
        if !ctx.final_path.exists() {
            return Err("Target file does not exist after download".to_string());
        }
        Ok(ctx.final_path)
    }
}
