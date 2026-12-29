//! Asynchronous Pipelined Disk Writer
//! Moves all disk writes completely off the async Tokio network receive path.
//! Workers submit zero-copy `bytes::Bytes` chunks gated by a bounded byte-budget
//! `Semaphore`; a dedicated OS thread coalesces adjacent/overlapping ranges in a
//! `BTreeMap<u64, Bytes>` and issues positional writes.

use bytes::Bytes;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, oneshot, OwnedSemaphorePermit, Semaphore};

pub(super) const DEFAULT_MAX_BUFFERED_BYTES: usize = 32 * 1024 * 1024; // 32 MiB per task (<= 96 MiB across 3 tasks)
pub(super) const STAGING_FLUSH_THRESHOLD_BYTES: usize = 2 * 1024 * 1024; // 2 MiB

#[derive(Debug, Clone)]
pub struct WriteChunk {
    pub offset: u64,
    pub data: Bytes,
}

#[derive(Debug, Clone)]
pub(super) struct StoredIoError {
    raw_os_error: Option<i32>,
    kind: io::ErrorKind,
    message: String,
}

impl StoredIoError {
    fn from_io(err: &io::Error) -> Self {
        Self {
            raw_os_error: err.raw_os_error(),
            kind: err.kind(),
            message: err.to_string(),
        }
    }

    pub(super) fn to_io_error(&self) -> io::Error {
        if let Some(code) = self.raw_os_error {
            #[cfg(windows)]
            let is_too_large = code == 223; // ERROR_FILE_TOO_LARGE
            #[cfg(unix)]
            let is_too_large = code == 27; // EFBIG
            #[cfg(not(any(windows, unix)))]
            let is_too_large = false;
            if is_too_large {
                return io::Error::new(
                    io::ErrorKind::FileTooLarge,
                    format!(
                        "File exceeds filesystem maximum size limit (e.g., 4 GiB on FAT32) [os error {}]",
                        code
                    ),
                );
            }
            io::Error::from_raw_os_error(code)
        } else {
            io::Error::new(self.kind, self.message.clone())
        }
    }
}

pub(super) enum WriterCommand {
    Write {
        offset: u64,
        data: Bytes,
        _permit: Option<OwnedSemaphorePermit>,
    },
    Flush {
        ack: oneshot::Sender<io::Result<()>>,
    },
    Shutdown,
}

/// Cloneable async handle used by workers to push positional writes with bounded memory backpressure.
#[derive(Clone)]
pub struct PipelinedWriterTx {
    sender: mpsc::Sender<WriterCommand>,
    channel_capacity: usize,
    byte_budget: Arc<Semaphore>,
    max_buffered_bytes: usize,
    cancelled: Arc<AtomicBool>,
    shared_error: Arc<Mutex<Option<StoredIoError>>>,
}

impl PipelinedWriterTx {
    fn check_alive(&self) -> io::Result<()> {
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
                io::ErrorKind::BrokenPipe,
                "pipeline writer aborted",
            ));
        }
        Ok(())
    }

    pub fn write_chunk(
        &self,
        chunk: WriteChunk,
    ) -> impl std::future::Future<Output = io::Result<()>> + '_ {
        self.write_bytes_at(chunk.offset, chunk.data)
    }

    /// Returns true when the writer byte budget is nearly exhausted, indicating local disk backpressure.
    pub fn is_backpressured(&self) -> bool {
        self.byte_budget.available_permits() < 512 * 1024
    }

    pub async fn write_bytes_at(&self, offset: u64, data: Bytes) -> io::Result<()> {
        self.check_alive()?;
        if data.is_empty() {
            return Ok(());
        }

        let permit_count = data
            .len()
            .min(self.max_buffered_bytes)
            .min(u32::MAX as usize) as u32;
        let permit = self
            .byte_budget
            .clone()
            .acquire_many_owned(permit_count)
            .await
            .map_err(|_| {
                self.check_alive().err().unwrap_or_else(|| {
                    io::Error::new(io::ErrorKind::BrokenPipe, "pipeline writer closed")
                })
            })?;

        self.check_alive()?;

        self.sender
            .send(WriterCommand::Write {
                offset,
                data,
                _permit: Some(permit),
            })
            .await
            .map_err(|_| {
                self.check_alive().err().unwrap_or_else(|| {
                    io::Error::new(io::ErrorKind::BrokenPipe, "pipeline writer channel closed")
                })
            })
    }

    pub async fn write_at(&self, offset: u64, data: Vec<u8>) -> io::Result<()> {
        self.write_bytes_at(offset, Bytes::from(data)).await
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
        self.channel_capacity
    }

    pub fn channel_depth(&self) -> usize {
        self.channel_capacity.saturating_sub(self.sender.capacity())
    }

    pub fn fill_ratio(&self) -> f64 {
        if self.channel_capacity == 0 {
            0.0
        } else {
            (self.channel_depth() as f64 / self.channel_capacity as f64).clamp(0.0, 1.0)
        }
    }

    pub async fn flush(&self) -> io::Result<()> {
        self.check_alive()?;
        let (tx, rx) = oneshot::channel();
        self.sender
            .send(WriterCommand::Flush { ack: tx })
            .await
            .map_err(|_| {
                self.check_alive().err().unwrap_or_else(|| {
                    io::Error::new(io::ErrorKind::BrokenPipe, "pipeline writer channel closed")
                })
            })?;
        match rx.await {
            Ok(res) => res,
            Err(_) => Err(self.check_alive().err().unwrap_or_else(|| {
                io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "pipeline writer stopped before flush ack",
                )
            })),
        }
    }
}

mod handle;
mod writer_loop;

pub use handle::PipelinedWriterHandle;

#[cfg(test)]
mod tests;
