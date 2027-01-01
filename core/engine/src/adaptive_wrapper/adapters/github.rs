use crate::adaptive::AdaptiveDownloadTask;
use crate::adaptive::TelemetryCallback;
use crate::adaptive_wrapper::traits::AdaptiveWrapperAdapter;
use crate::adaptive_wrapper::types::{
    ChunkingStrategy, PostFlightContext, PreFlightExecution, PreFlightPlan,
};
use async_trait::async_trait;
use reqwest::Client;
use std::path::PathBuf;

pub struct GithubAdapter;

#[async_trait]
impl AdaptiveWrapperAdapter for GithubAdapter {
    async fn pre_flight(
        &self,
        task: &AdaptiveDownloadTask,
        _client: &Client,
    ) -> Result<PreFlightPlan, String> {
        let clean_url = task.url.trim().to_string();

        let mut direct_task = task.clone();
        direct_task.url = clean_url;

        // Always download directly from official GitHub origins (no untrusted third-party proxy racing).
        Ok(PreFlightPlan {
            execution: PreFlightExecution::SingleStream(direct_task),
            chunk_strategy: ChunkingStrategy::StandardAdaptive {
                initial_chunk_size: task.config.min_chunk_size,
                max_connections: task.config.max_connections.clamp(1, 64) as usize,
            },
            expected_size: None,
            expected_hash: None,
            suggested_filename: None,
            fallback_urls: Vec::new(),
        })
    }

    async fn post_flight(
        &self,
        ctx: PostFlightContext,
        _telemetry_cb: Option<TelemetryCallback>,
    ) -> Result<PathBuf, String> {
        if !ctx.final_path.exists() {
            return Err("GitHub release asset does not exist on disk".to_string());
        }

        // Validate hash if expected hash was registered (streaming 64 KiB MultiHasher, zero OOM)
        if let Some((algo, expected)) = ctx.expected_hash {
            if algo.eq_ignore_ascii_case("sha256") {
                let path_clone = ctx.final_path.clone();
                let checksums = tokio::task::spawn_blocking(move || {
                    crate::verify::MultiHasher::compute_file(&path_clone)
                })
                .await
                .map_err(|e| format!("Hash task join error: {}", e))?
                .map_err(|e| format!("Failed to read file for hash check: {}", e))?;
                if !checksums.sha256.eq_ignore_ascii_case(&expected) {
                    return Err(format!(
                        "GitHub asset SHA-256 mismatch: expected {}, got {}",
                        expected, checksums.sha256
                    ));
                }
            }
        }

        Ok(ctx.final_path)
    }
}
