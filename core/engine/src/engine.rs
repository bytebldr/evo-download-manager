use chrono::Utc;
use edm_ipc::DownloadState;
use edm_store::{DownloadRecord, SegmentRecord, Store};
use reqwest::Client;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tracing::{info, warn};
use uuid::Uuid;

pub use crate::adaptive::AdaptiveTelemetry;
use crate::adaptive::PipelinedWriterHandle;
use crate::planner::ChunkQueue;
use crate::probe::Probe;
use crate::worker::{SegmentWorker, WorkerEvent};

pub type ProgressCallback = Arc<dyn Fn(u64, Option<u64>) + Send + Sync>;

pub struct DownloadTask {
    pub id: Uuid,
    pub url: String,
    pub filename: String,
    pub save_dir: PathBuf,
    pub connections: u32,
    pub cancelled: Arc<AtomicBool>,
}

pub struct Engine {
    client: Client,
    store: Store,
}

impl Engine {
    pub fn new(store: Store) -> Self {
        let client = Client::builder()
            .http1_only()
            .tcp_nodelay(true)
            .pool_max_idle_per_host(64)
            .pool_idle_timeout(Some(Duration::from_secs(90)))
            .tcp_keepalive(Some(Duration::from_secs(30)))
            .no_gzip()
            .no_brotli()
            .no_deflate()
            .build()
            .unwrap_or_else(|_| Client::new());

        Self { client, store }
    }

    pub async fn download(
        &self,
        task: DownloadTask,
        progress_callback: Option<ProgressCallback>,
    ) -> Result<PathBuf, String> {
        info!("Starting probe for {}", task.url);
        let probe = Probe::probe_url(&self.client, &task.url)
            .await
            .map_err(|e| format!("Probe failed: {}", e))?;

        let total_size = probe.size_total;
        let filename = probe.filename.unwrap_or(task.filename);
        let resumable = probe.resumable && total_size.is_some();

        // 1. Prepare pipelined writer off tokio worker threads
        let writer_handle = {
            let save_dir = task.save_dir.clone();
            let fname = filename.clone();
            tokio::task::spawn_blocking(move || {
                PipelinedWriterHandle::with_byte_budget(
                    &save_dir,
                    &fname,
                    total_size,
                    2048,
                    64 * 1024 * 1024,
                )
            })
            .await
            .map_err(|e| format!("Writer init task panicked: {}", e))?
            .map_err(|e| format!("Writer init failed: {}", e))?
        };
        let writer_tx = writer_handle.writer();

        // 2. Save download in SQLite
        let record = DownloadRecord {
            id: task.id,
            url: task.url.clone(),
            final_url: Some(probe.final_url.clone()),
            filename: filename.clone(),
            save_dir: task.save_dir.to_string_lossy().to_string(),
            category: "General".into(),
            state: DownloadState::Downloading,
            size_total: total_size,
            size_done: 0,
            resumable,
            etag: probe.etag.clone(),
            last_modified: probe.last_modified.clone(),
            content_type: probe.content_type.clone(),
            referer: None,
            user_agent: None,
            connections: task.connections,
            created_at: Utc::now(),
            error_msg: None,
        };

        let store_insert = self.store.clone();
        let _ = tokio::task::spawn_blocking(move || store_insert.insert_download(&record)).await;

        // 3. Build work-stealing chunk queue
        let effective_conns = if resumable {
            task.connections.clamp(1, 64)
        } else {
            1
        };
        let queue = if let Some(size) = total_size {
            let chunk_size = ChunkQueue::recommended_chunk_size(size, effective_conns);
            Arc::new(ChunkQueue::from_total(size, chunk_size))
        } else {
            Arc::new(ChunkQueue::from_ranges(&[(0, u64::MAX - 1)], 1024 * 1024))
        };
        let worker_count = effective_conns.min(queue.remaining_chunks().max(1) as u32);

        let mut workers = Vec::with_capacity(worker_count as usize);
        let (tx, mut rx) = mpsc::channel::<WorkerEvent>(1024);

        for idx in 0..worker_count {
            let worker = Arc::new(SegmentWorker::new(
                idx,
                probe.final_url.clone(),
                0,
                0,
                0,
                probe.etag.clone(),
            ));
            workers.push(worker.clone());

            let client = self.client.clone();
            let q = queue.clone();
            let w_tx = writer_tx.clone();
            let ev_tx = tx.clone();

            tokio::spawn(async move {
                worker.run_queued_pipelined(client, q, w_tx, ev_tx).await;
            });
        }

        drop(tx); // drop parent sender so rx ends when workers finish

        let mut total_bytes_done = 0u64;
        let mut active_count = workers.len();
        let mut last_checkpoint = tokio::time::Instant::now();

        while let Some(event) = rx.recv().await {
            match event {
                WorkerEvent::Progress { bytes_read, .. } => {
                    total_bytes_done += bytes_read;
                    if let Some(ref cb) = progress_callback {
                        cb(total_bytes_done, total_size);
                    }

                    // Checkpoint every 2 seconds
                    if last_checkpoint.elapsed() >= Duration::from_secs(2) {
                        let _ = writer_tx.flush().await;
                        let seg_records: Vec<SegmentRecord> = workers
                            .iter()
                            .map(|w| SegmentRecord {
                                download_id: task.id,
                                idx: w.idx,
                                start: w.start,
                                end: w.end.load(Ordering::Relaxed),
                                pos: w.pos.load(Ordering::Relaxed),
                                state: "downloading".into(),
                                retries: 0,
                            })
                            .collect();
                        let store_cp = self.store.clone();
                        let _ = tokio::task::spawn_blocking(move || {
                            let _ = store_cp.save_segment_positions(&seg_records);
                        })
                        .await;
                        last_checkpoint = tokio::time::Instant::now();
                    }
                }
                WorkerEvent::Done { idx } => {
                    info!("Worker {} finished", idx);
                    active_count = active_count.saturating_sub(1);
                    if active_count == 0 {
                        break;
                    }
                }
                WorkerEvent::Failed { idx, reason } => {
                    warn!("Worker {} failed: {}", idx, reason);
                    active_count = active_count.saturating_sub(1);
                    if active_count == 0 {
                        break;
                    }
                }
            }
        }

        // Final flush and rename off tokio worker threads
        drop(writer_tx);
        let url_clone = task.url.clone();
        let final_path =
            tokio::task::spawn_blocking(move || writer_handle.finish(Some(&url_clone)))
                .await
                .map_err(|e| format!("Finalize task panicked: {}", e))?
                .map_err(|e| format!("Failed to finalize file: {}", e))?;

        let store_done = self.store.clone();
        let task_id = task.id;
        let _ = tokio::task::spawn_blocking(move || {
            if let Some(tot) = total_size {
                let _ = store_done.update_download_progress(task_id, tot);
            }
            let _ = store_done.update_download_state(task_id, DownloadState::Completed, None);
        })
        .await;
        info!("Download completed successfully: {:?}", final_path);
        Ok(final_path)
    }
}
