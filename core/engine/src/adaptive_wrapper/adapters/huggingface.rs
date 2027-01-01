use crate::adaptive::AdaptiveDownloadTask;
use crate::adaptive::TelemetryCallback;
use crate::adaptive_wrapper::scout::Scout;
use crate::adaptive_wrapper::traits::AdaptiveWrapperAdapter;
use crate::adaptive_wrapper::types::{
    ChunkingStrategy, EndpointCandidate, PostFlightContext, PreFlightExecution, PreFlightPlan,
};
use crate::packs::huggingface::HuggingFacePack;
use async_trait::async_trait;
use reqwest::Client;
use std::path::PathBuf;

pub struct HuggingFaceAdapter;

fn has_auth_context(task: &AdaptiveDownloadTask, url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    task.cookies
        .as_deref()
        .is_some_and(|c| !c.trim().is_empty())
        || task.extra_headers.iter().any(|(k, v)| {
            let kl = k.trim().to_ascii_lowercase();
            !v.trim().is_empty()
                && matches!(
                    kl.as_str(),
                    "authorization" | "proxy-authorization" | "cookie"
                )
        })
        || lower.contains("token=")
        || lower.contains("access_token=")
        || lower.contains("authorization=")
        || crate::adaptive::engine::has_expiry_query_params(url)
}

#[async_trait]
impl AdaptiveWrapperAdapter for HuggingFaceAdapter {
    async fn pre_flight(
        &self,
        task: &AdaptiveDownloadTask,
        client: &Client,
    ) -> Result<PreFlightPlan, String> {
        let mut download_url = task.url.clone();
        let mut expected_hash = None;

        // 1. Probe for Git-LFS pointer stub in the first 1025 bytes (bounded stream; never OOM on 200 OK).
        let mut lfs_req = client.get(&task.url).header("Range", "bytes=0-1024");
        if let Some(ref ua) = task.user_agent {
            lfs_req = lfs_req.header("User-Agent", ua);
        }
        if let Some(ref cookies) = task.cookies {
            lfs_req = lfs_req.header("Cookie", cookies);
        }
        if let Some(ref referer) = task.referer {
            lfs_req = lfs_req.header("Referer", referer);
        }
        for (name, value) in &task.extra_headers {
            if let Some((hn, hv)) = crate::adaptive::engine::parse_safe_extra_header(name, value) {
                lfs_req = lfs_req.header(hn, hv);
            }
        }
        if let Ok(resp) = lfs_req.send().await {
            let same_target_ok = url::Url::parse(&task.url).ok().is_none_or(|base| {
                crate::security::validate_redirect_target(&base, resp.url(), false).is_ok()
            });
            if same_target_ok && resp.status() == reqwest::StatusCode::PARTIAL_CONTENT {
                if let Ok(bytes) =
                    crate::packs::executor::read_bytes_bounded(resp, 1025, "HuggingFace LFS probe")
                        .await
                {
                    let text = String::from_utf8_lossy(&bytes);
                    if let Some(pointer) = HuggingFacePack::parse_git_lfs_pointer(&text) {
                        expected_hash = Some(("sha256".to_string(), pointer.oid));
                        if !download_url.contains("/resolve/") && download_url.contains("/raw/") {
                            download_url = download_url.replace("/raw/", "/resolve/");
                        }
                    }
                }
            }
        }

        // 2. Security isolation: never send authenticated or signed requests to third-party mirrors.
        let has_auth = has_auth_context(task, &task.url) || has_auth_context(task, &download_url);

        let (winning_url, fallback_urls) = if has_auth {
            // Strictly stay on official origin when authenticated
            (download_url.clone(), Vec::new())
        } else if let Some(target) = HuggingFacePack::parse_target(&download_url) {
            let candidates = vec![
                EndpointCandidate {
                    name: "origin".to_string(),
                    url: target.direct_download_url.clone(),
                    priority: 1,
                },
                EndpointCandidate {
                    name: "hf-mirror".to_string(),
                    url: target.mirror_url.clone(),
                    priority: 2,
                },
            ];
            Scout::race_endpoints_ranked(&candidates, &target.direct_download_url, client).await
        } else {
            (download_url.clone(), Vec::new())
        };

        let mut accelerated_task = task.clone();
        accelerated_task.url = winning_url;

        Ok(PreFlightPlan {
            execution: PreFlightExecution::SingleStream(accelerated_task),
            chunk_strategy: ChunkingStrategy::StandardAdaptive {
                initial_chunk_size: task.config.min_chunk_size,
                max_connections: task.config.max_connections.clamp(1, 64) as usize,
            },
            expected_size: None,
            expected_hash,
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
            return Err("Hugging Face model weight file does not exist".to_string());
        }

        // Validate Git-LFS SHA-256 hash if present (streaming 64 KiB MultiHasher, zero OOM on 8-70 GB models)
        if let Some((algo, expected)) = ctx.expected_hash {
            if algo.eq_ignore_ascii_case("sha256") {
                let path_clone = ctx.final_path.clone();
                let checksums = tokio::task::spawn_blocking(move || {
                    crate::verify::MultiHasher::compute_file(&path_clone)
                })
                .await
                .map_err(|e| format!("Hash task join error: {}", e))?
                .map_err(|e| format!("Failed to read model file for hash check: {}", e))?;
                let computed = checksums.sha256;
                if !computed.eq_ignore_ascii_case(&expected) {
                    return Err(format!(
                        "Git-LFS SHA-256 integrity mismatch: expected {}, got {}",
                        expected, computed
                    ));
                }
            }
        }

        Ok(ctx.final_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{http::StatusCode, routing::get, Router};

    #[test]
    fn has_auth_context_detects_authorization_header_and_tokens() {
        let mut task = AdaptiveDownloadTask::default();
        assert!(!has_auth_context(
            &task,
            "https://huggingface.co/org/repo/resolve/main/model.bin"
        ));
        task.extra_headers = vec![("Authorization".into(), "Bearer hf_test".into())];
        assert!(has_auth_context(
            &task,
            "https://huggingface.co/org/repo/resolve/main/model.bin"
        ));
        task.extra_headers.clear();
        assert!(has_auth_context(
            &task,
            "https://huggingface.co/org/repo/resolve/main/model.bin?X-Amz-Signature=abc"
        ));
    }

    #[tokio::test]
    async fn pre_flight_ignores_200_and_parses_bounded_206_lfs_pointer() {
        let lfs_body = "version https://git-lfs.github.com/spec/v1\noid sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\nsize 999999\n";
        let big_200 = vec![b'A'; 4096];
        let app = Router::new()
            .route(
                "/raw/main/big",
                get(move || {
                    let body = big_200.clone();
                    async move { (StatusCode::OK, body) }
                }),
            )
            .route(
                "/raw/main/lfs",
                get(move || async move { (StatusCode::PARTIAL_CONTENT, lfs_body) }),
            )
            .route(
                "/raw/main/oversized206",
                get(|| async move { (StatusCode::PARTIAL_CONTENT, vec![b'B'; 2048]) }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = Client::new();
        let adapter = HuggingFaceAdapter;

        let t_200 = AdaptiveDownloadTask {
            url: format!("http://{}/raw/main/big", addr),
            ..Default::default()
        };
        let p_200 = adapter.pre_flight(&t_200, &client).await.unwrap();
        assert!(p_200.expected_hash.is_none());

        let t_206 = AdaptiveDownloadTask {
            url: format!("http://{}/raw/main/lfs", addr),
            ..Default::default()
        };
        let p_206 = adapter.pre_flight(&t_206, &client).await.unwrap();
        assert_eq!(
            p_206.expected_hash,
            Some((
                "sha256".into(),
                "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".into()
            ))
        );

        let t_over = AdaptiveDownloadTask {
            url: format!("http://{}/raw/main/oversized206", addr),
            ..Default::default()
        };
        let p_over = adapter.pre_flight(&t_over, &client).await.unwrap();
        assert!(p_over.expected_hash.is_none());

        srv.abort();
    }
}
