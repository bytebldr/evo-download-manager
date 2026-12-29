use edm_ipc::DownloadState;
use edm_store::{DownloadRecord, Store};
use reqwest::Client;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;
use tracing::info;
use uuid::Uuid;

pub async fn validate_and_refresh_link(
    store: &Store,
    task_id: Uuid,
    new_url: &str,
    new_headers: Option<&HashMap<String, String>>,
) -> Result<DownloadRecord, String> {
    crate::services::download_manager::validate_task_url(new_url)?;

    let records = store.list_all_downloads().map_err(|e| e.to_string())?;
    let task = records
        .into_iter()
        .find(|d| d.id == task_id)
        .ok_or_else(|| "Task not found".to_string())?;

    let client = Client::builder()
        .timeout(Duration::from_secs(20))
        .dns_resolver(std::sync::Arc::new(edm_core::security::SafeDnsResolver {
            allow_loopback: false,
        }))
        .redirect(crate::os::safe_redirect_policy())
        .build()
        .map_err(|e| e.to_string())?;

    let mut req = client.get(new_url);
    if let Some(headers) = new_headers {
        for (k, v) in headers {
            if let (Ok(hn), Ok(hv)) = (
                reqwest::header::HeaderName::from_bytes(k.as_bytes()),
                reqwest::header::HeaderValue::from_str(v),
            ) {
                req = req.header(hn, hv);
            }
        }
    }

    let resp = req
        .header(reqwest::header::RANGE, "bytes=0-0")
        .send()
        .await
        .map_err(|e| format!("Failed to reach new URL: {}", e))?;

    let status = resp.status();
    if !status.is_success() && status != reqwest::StatusCode::PARTIAL_CONTENT {
        return Err(format!("New URL returned HTTP {}", status));
    }

    // Check size, ETag, and Last-Modified to verify it is the same file
    if let Some(expected_total) = task.size_total {
        if let Some(cr) = resp.headers().get(reqwest::header::CONTENT_RANGE) {
            if let Ok(cr_str) = cr.to_str() {
                if let Some(slash_idx) = cr_str.rfind('/') {
                    if let Ok(total) = cr_str[slash_idx + 1..].trim().parse::<u64>() {
                        if total != expected_total {
                            return Err(format!(
                                "File size mismatch: expected {} bytes, new URL has {} bytes",
                                expected_total, total
                            ));
                        }
                    }
                }
            }
        }
    }

    if let (Some(old_etag), Some(new_etag)) = (
        task.etag.as_deref(),
        resp.headers()
            .get(reqwest::header::ETAG)
            .and_then(|v| v.to_str().ok()),
    ) {
        let norm_old = old_etag
            .trim()
            .trim_start_matches("W/")
            .trim_start_matches("w/")
            .trim_matches('"');
        let norm_new = new_etag
            .trim()
            .trim_start_matches("W/")
            .trim_start_matches("w/")
            .trim_matches('"');
        if !norm_old.is_empty() && !norm_new.is_empty() && norm_old != norm_new {
            return Err(format!(
                "ETag mismatch: expected '{}', new URL has '{}'",
                norm_old, norm_new
            ));
        }
    }

    if let (Some(old_lm), Some(new_lm)) = (
        task.last_modified.as_deref(),
        resp.headers()
            .get(reqwest::header::LAST_MODIFIED)
            .and_then(|v| v.to_str().ok()),
    ) {
        if !old_lm.trim().is_empty() && !new_lm.trim().is_empty() && old_lm.trim() != new_lm.trim()
        {
            return Err(format!(
                "Last-Modified mismatch: expected '{}', new URL has '{}'",
                old_lm.trim(),
                new_lm.trim()
            ));
        }
    }

    // 1 MiB Overlap Verification Check
    let part_path = PathBuf::from(&task.save_dir).join(format!("{}.edmpart", task.filename));
    let standard_path = PathBuf::from(&task.save_dir).join(&task.filename);
    let target_file_path = if part_path.exists() {
        Some(part_path)
    } else if standard_path.exists() {
        Some(standard_path)
    } else {
        None
    };
    let overlap_size: u64 = 1024 * 1024; // 1 MiB

    if task.size_done >= overlap_size {
        if let Some(file_path) = target_file_path {
            let overlap_start = task.size_done - overlap_size;
            let overlap_end = task.size_done - 1;

            let mut probe_req = client.get(new_url).header(
                reqwest::header::RANGE,
                format!("bytes={}-{}", overlap_start, overlap_end),
            );
            if let Some(headers) = new_headers {
                for (k, v) in headers {
                    if let (Ok(hn), Ok(hv)) = (
                        reqwest::header::HeaderName::from_bytes(k.as_bytes()),
                        reqwest::header::HeaderValue::from_str(v),
                    ) {
                        probe_req = probe_req.header(hn, hv);
                    }
                }
            }

            let overlap_resp = probe_req
                .send()
                .await
                .map_err(|e| format!("Failed to probe overlap chunk: {}", e))?;

            if overlap_resp.status() == reqwest::StatusCode::PARTIAL_CONTENT {
                if let Some(cl) = overlap_resp.content_length() {
                    if cl > overlap_size {
                        return Err(format!(
                            "Overlap verification response too large: {} bytes (expected {})",
                            cl, overlap_size
                        ));
                    }
                }
                let mut stream = overlap_resp.bytes_stream();
                use futures_util::StreamExt;
                let mut new_bytes = Vec::with_capacity(overlap_size as usize);
                while let Some(chunk_res) = stream.next().await {
                    let chunk =
                        chunk_res.map_err(|e| format!("Failed to read overlap bytes: {}", e))?;
                    if new_bytes.len().saturating_add(chunk.len()) as u64 > overlap_size {
                        return Err("Overlap verification response exceeded expected size".into());
                    }
                    new_bytes.extend_from_slice(&chunk);
                }

                if new_bytes.len() as u64 == overlap_size {
                    use sha2::{Digest, Sha256};
                    let mut hasher_new = Sha256::new();
                    hasher_new.update(&new_bytes);
                    let hash_new = hasher_new.finalize();

                    use std::io::{Read, Seek, SeekFrom};
                    let mut local_file = std::fs::File::open(&file_path).map_err(|e| {
                        format!("Cannot read local file for overlap verification: {}", e)
                    })?;
                    local_file
                        .seek(SeekFrom::Start(overlap_start))
                        .map_err(|e| e.to_string())?;

                    let mut local_chunk = vec![0u8; overlap_size as usize];
                    local_file
                        .read_exact(&mut local_chunk)
                        .map_err(|e| e.to_string())?;

                    let mut hasher_local = Sha256::new();
                    hasher_local.update(&local_chunk);
                    let hash_local = hasher_local.finalize();

                    if hash_new != hash_local {
                        return Err(
                            "Overlap verification failed: new link content differs from existing partial file"
                                .into(),
                        );
                    }
                    info!(
                        "Overlap verification passed: 1 MiB SHA-256 match confirmed for task {}",
                        task_id
                    );
                }
            }
        }
    }

    store
        .update_download_url(task_id, new_url)
        .map_err(|e| e.to_string())?;
    store
        .update_download_state(task_id, DownloadState::Queued, None)
        .map_err(|e| e.to_string())?;

    let updated_task = DownloadRecord {
        url: new_url.to_string(),
        state: DownloadState::Queued,
        ..task
    };

    Ok(updated_task)
}
