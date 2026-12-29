use super::writer_loop::{join_writer_thread, writer_loop};
use crate::security::set_windows_sparse;
use super::{
    PipelinedWriterTx, StoredIoError, WriteChunk, WriterCommand, DEFAULT_MAX_BUFFERED_BYTES,
};
use bytes::Bytes;
use std::fs::OpenOptions;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, Semaphore};

pub struct PipelinedWriterHandle {
    tx: PipelinedWriterTx,
    sender: Option<mpsc::Sender<WriterCommand>>,
    cancelled: Arc<AtomicBool>,
    shutdown: Arc<AtomicBool>,
    byte_budget: Arc<Semaphore>,
    shared_error: Arc<Mutex<Option<StoredIoError>>>,
    coalesced_write_ops: Arc<AtomicU64>,
    part_path: PathBuf,
    final_path: PathBuf,
    writer_thread: Option<std::thread::JoinHandle<io::Result<()>>>,
}

impl PipelinedWriterHandle {
    pub fn new<P: AsRef<Path>>(
        target_dir: P,
        filename: &str,
        total_size: Option<u64>,
        channel_capacity: usize,
    ) -> io::Result<Self> {
        Self::with_byte_budget(
            target_dir,
            filename,
            total_size,
            channel_capacity,
            DEFAULT_MAX_BUFFERED_BYTES,
        )
    }

    pub fn with_byte_budget<P: AsRef<Path>>(
        target_dir: P,
        filename: &str,
        total_size: Option<u64>,
        channel_capacity: usize,
        max_buffered_bytes: usize,
    ) -> io::Result<Self> {
        let target_ref = target_dir.as_ref();
        if !target_ref.exists() {
            std::fs::create_dir_all(target_ref)?;
        }
        let final_path = target_ref.join(filename);
        let part_path = target_ref.join(format!("{}.edmpart", filename));

        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&part_path)?;

        // Pre-allocate using NTFS sparse allocation on Windows to avoid synchronous zero-fill stalls.
        if let Some(size) = total_size {
            #[cfg(windows)]
            {
                let _ = set_windows_sparse(&file, &part_path);
            }
            file.set_len(size)?;
        }

        let max_buffered_bytes = max_buffered_bytes.max(64 * 1024);
        let channel_capacity = channel_capacity.max(16);
        let (sender, mut receiver) = mpsc::channel::<WriterCommand>(channel_capacity);
        let byte_budget = Arc::new(Semaphore::new(max_buffered_bytes));
        let cancelled = Arc::new(AtomicBool::new(false));
        let shutdown = Arc::new(AtomicBool::new(false));
        let shared_error: Arc<Mutex<Option<StoredIoError>>> = Arc::new(Mutex::new(None));
        let coalesced_write_ops = Arc::new(AtomicU64::new(0));

        let tx = PipelinedWriterTx {
            sender: sender.clone(),
            channel_capacity,
            byte_budget: byte_budget.clone(),
            max_buffered_bytes,
            cancelled: cancelled.clone(),
            shared_error: shared_error.clone(),
        };

        let thread_cancelled = cancelled.clone();
        let thread_shutdown = shutdown.clone();
        let thread_budget = byte_budget.clone();
        let thread_error = shared_error.clone();
        let thread_ops = coalesced_write_ops.clone();

        let writer_thread = std::thread::Builder::new()
            .name("edm-pipeline-writer".into())
            .spawn(move || -> io::Result<()> {
                let res = writer_loop(
                    file,
                    &mut receiver,
                    &thread_cancelled,
                    &thread_shutdown,
                    &thread_ops,
                );
                if let Err(ref err) = res {
                    let mut guard = thread_error.lock().unwrap_or_else(|p| p.into_inner());
                    if guard.is_none() {
                        *guard = Some(StoredIoError::from_io(err));
                    }
                }
                thread_budget.close();
                res
            })?;

        Ok(Self {
            tx,
            sender: Some(sender),
            cancelled,
            shutdown,
            byte_budget,
            shared_error,
            coalesced_write_ops,
            part_path,
            final_path,
            writer_thread: Some(writer_thread),
        })
    }

    /// Returns a cloneable async writer handle for download workers.
    pub fn writer(&self) -> PipelinedWriterTx {
        self.tx.clone()
    }

    pub async fn write_chunk(&self, chunk: WriteChunk) -> io::Result<()> {
        self.tx.write_chunk(chunk).await
    }

    pub async fn write_bytes_at(&self, offset: u64, data: Bytes) -> io::Result<()> {
        self.tx.write_bytes_at(offset, data).await
    }

    pub async fn write_at(&self, offset: u64, data: Vec<u8>) -> io::Result<()> {
        self.tx.write_at(offset, data).await
    }

    /// Closes the byte-budget semaphore so any blocked `write_bytes_at()` calls wake up
    /// without discarding already-queued writes in the writer thread.
    pub fn close_budget(&self) {
        self.byte_budget.close();
    }

    /// Signals cancellation and closes the byte-budget semaphore so any blocked
    /// `write_bytes_at()` calls wake up and return immediately before `join_all()`.
    pub fn cancel_and_close_budget(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.byte_budget.close();
    }

    pub fn channel_capacity(&self) -> usize {
        self.tx.channel_capacity()
    }

    pub fn channel_depth(&self) -> usize {
        self.tx.channel_depth()
    }

    pub fn fill_ratio(&self) -> f64 {
        self.tx.fill_ratio()
    }

    pub async fn flush(&self) -> io::Result<()> {
        self.tx.flush().await
    }

    /// Number of coalesced contiguous OS write operations executed so far.
    pub fn coalesced_write_ops(&self) -> u64 {
        self.coalesced_write_ops.load(Ordering::Relaxed)
    }

    pub fn part_path(&self) -> &Path {
        &self.part_path
    }

    pub fn final_path(&self) -> &Path {
        &self.final_path
    }

    pub fn finish(self, referer_or_url: Option<&str>) -> io::Result<PathBuf> {
        self.finish_verified(referer_or_url, None, None)
    }

    /// Flushes all writes, verifies optional expected byte size and streaming cryptographic hash
    /// BEFORE renaming `.edmpart` -> final path (quarantining to `.edmpart.corrupt` on mismatch).
    pub fn finish_verified(
        mut self,
        referer_or_url: Option<&str>,
        expected_size: Option<u64>,
        expected_hash: Option<&(String, String)>,
    ) -> io::Result<PathBuf> {
        // Set shutdown flag before try_send so a full channel still drains and exits
        // instead of blocking forever in blocking_recv (self.tx still holds a sender clone).
        self.shutdown.store(true, Ordering::Release);
        if let Some(sender) = self.sender.take() {
            let _ = sender.try_send(WriterCommand::Shutdown);
            drop(sender);
        }

        if let Some(handle) = self.writer_thread.take() {
            join_writer_thread(handle)?;
        }

        if let Some(err) = self
            .shared_error
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
        {
            return Err(err.to_io_error());
        }

        if self.cancelled.load(Ordering::Acquire) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "pipeline writer aborted before finish",
            ));
        }

        if let Some(exp_size) = expected_size {
            let actual_size = std::fs::metadata(&self.part_path)?.len();
            if actual_size != exp_size {
                let corrupt_path = self.part_path.with_extension("edmpart.corrupt");
                let _ = std::fs::rename(&self.part_path, &corrupt_path);
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "Size mismatch before rename: expected {} bytes, got {} bytes (quarantined to {:?})",
                        exp_size, actual_size, corrupt_path
                    ),
                ));
            }
        }

        if let Some((algo, expected_hex)) = expected_hash {
            let actual_hex = match algo.to_ascii_lowercase().as_str() {
                "sha512" | "sha-512" => Some(crate::verify::compute_sha512_file(&self.part_path)?),
                "sha256" | "sha-256" => {
                    Some(crate::verify::MultiHasher::compute_file(&self.part_path)?.sha256)
                }
                "sha1" | "sha-1" => {
                    Some(crate::verify::MultiHasher::compute_file(&self.part_path)?.sha1)
                }
                "md5" => Some(crate::verify::MultiHasher::compute_file(&self.part_path)?.md5),
                "crc32" => Some(crate::verify::MultiHasher::compute_file(&self.part_path)?.crc32),
                other => {
                    tracing::warn!(
                        "Unsupported checksum algorithm '{}' on {:?}; skipping pre-rename verification",
                        other,
                        self.part_path
                    );
                    None
                }
            };
            if let Some(actual) = actual_hex {
                if !actual.eq_ignore_ascii_case(expected_hex.trim()) {
                    let corrupt_path = self.part_path.with_extension("edmpart.corrupt");
                    let _ = std::fs::rename(&self.part_path, &corrupt_path);
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!(
                            "Cryptographic {} mismatch before rename: expected {}, got {} (quarantined to {:?})",
                            algo, expected_hex, actual, corrupt_path
                        ),
                    ));
                }
            }
        }

        // Swap existing destination to backup before rename so a failed rename never loses the old file.
        let backup_path = if self.final_path.exists() {
            let bak = self.final_path.with_extension("edmbak");
            let _ = std::fs::remove_file(&bak);
            if std::fs::rename(&self.final_path, &bak).is_ok() {
                Some(bak)
            } else {
                None
            }
        } else {
            None
        };
        if let Err(err) = std::fs::rename(&self.part_path, &self.final_path) {
            if let Some(bak) = backup_path {
                let _ = std::fs::rename(&bak, &self.final_path);
            }
            return Err(err);
        }
        if let Some(bak) = backup_path {
            let _ = std::fs::remove_file(&bak);
        }

        // Attach Mark-of-the-Web (ZoneId=3) via shared redacting/CRLF-safe helper.
        let _ = crate::security::apply_mark_of_the_web(&self.final_path, referer_or_url);

        Ok(self.final_path.clone())
    }

    /// Cancels pending buffered writes without renaming `.edmpart` and propagates any thread panic or IO error.
    pub fn abort(&mut self) -> io::Result<()> {
        self.cancelled.store(true, Ordering::Release);
        self.byte_budget.close();
        if let Some(sender) = self.sender.take() {
            let _ = sender.try_send(WriterCommand::Shutdown);
            drop(sender);
        }
        if let Some(handle) = self.writer_thread.take() {
            join_writer_thread(handle)?;
        }
        if let Some(err) = self
            .shared_error
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
        {
            return Err(err.to_io_error());
        }
        Ok(())
    }
}

impl Drop for PipelinedWriterHandle {
    fn drop(&mut self) {
        if self.writer_thread.is_some() {
            self.cancelled.store(true, Ordering::Release);
            self.byte_budget.close();
            if let Some(sender) = self.sender.take() {
                let _ = sender.try_send(WriterCommand::Shutdown);
                drop(sender);
            }
            if let Some(handle) = self.writer_thread.take() {
                let _ = handle.join();
            }
        }
    }
}
