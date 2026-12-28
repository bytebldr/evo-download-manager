use super::{StoredIoError, WriterCommand, STAGING_FLUSH_THRESHOLD_BYTES};
use bytes::Bytes;
use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tokio::sync::{mpsc, oneshot, OwnedSemaphorePermit};

pub(super) fn join_writer_thread(
    handle: std::thread::JoinHandle<io::Result<()>>,
) -> io::Result<()> {
    match handle.join() {
        Ok(res) => res,
        Err(panic_payload) => {
            let msg = if let Some(s) = panic_payload.downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = panic_payload.downcast_ref::<String>() {
                s.clone()
            } else {
                "unknown panic".to_string()
            };
            Err(io::Error::other(format!(
                "pipeline writer thread panicked: {}",
                msg
            )))
        }
    }
}

#[cfg(windows)]
pub(super) fn set_windows_sparse(file: &File, part_path: &Path) -> bool {
    use std::os::windows::io::AsRawHandle;
    const FSCTL_SET_SPARSE: u32 = 0x000900C4;
    extern "system" {
        fn DeviceIoControl(
            hDevice: isize,
            dwIoControlCode: u32,
            lpInBuffer: *const std::ffi::c_void,
            nInBufferSize: u32,
            lpOutBuffer: *mut std::ffi::c_void,
            nOutBufferSize: u32,
            lpBytesReturned: *mut u32,
            lpOverlapped: *mut std::ffi::c_void,
        ) -> i32;
    }

    let handle = file.as_raw_handle();
    let mut bytes_returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle as isize,
            FSCTL_SET_SPARSE,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &mut bytes_returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        tracing::warn!(
            "FSCTL_SET_SPARSE failed on {:?} ({}); continuing with standard set_len",
            part_path,
            io::Error::last_os_error()
        );
        return false;
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn apply_writer_cmd(
    cmd: WriterCommand,
    _file: &File,
    staging: &mut BTreeMap<u64, Bytes>,
    staging_bytes: &mut usize,
    _scratch: &mut Vec<u8>,
    permits: &mut Vec<OwnedSemaphorePermit>,
    _coalesced_ops: &AtomicU64,
    pending_flushes: &mut Vec<oneshot::Sender<io::Result<()>>>,
    shutdown_requested: &mut bool,
) -> io::Result<()> {
    match cmd {
        WriterCommand::Write {
            offset,
            data,
            _permit,
        } => {
            if !data.is_empty() {
                // Keep the longer slice on exact-offset collisions instead of flushing early.
                if let Some(existing) = staging.get(&offset) {
                    if data.len() > existing.len() {
                        *staging_bytes = staging_bytes
                            .saturating_sub(existing.len())
                            .saturating_add(data.len());
                        staging.insert(offset, data);
                    }
                } else {
                    *staging_bytes = staging_bytes.saturating_add(data.len());
                    staging.insert(offset, data);
                }
            }
            if let Some(p) = _permit {
                permits.push(p);
            }
        }
        WriterCommand::Flush { ack } => {
            pending_flushes.push(ack);
        }
        WriterCommand::Shutdown => {
            *shutdown_requested = true;
        }
    }
    Ok(())
}

fn fail_pending_flushes(pending_flushes: Vec<oneshot::Sender<io::Result<()>>>, err: &io::Error) {
    for ack in pending_flushes {
        let _ = ack.send(Err(StoredIoError::from_io(err).to_io_error()));
    }
}

pub(super) fn writer_loop(
    file: File,
    receiver: &mut mpsc::Receiver<WriterCommand>,
    cancelled: &AtomicBool,
    shutdown: &AtomicBool,
    coalesced_ops: &AtomicU64,
) -> io::Result<()> {
    let mut staging: BTreeMap<u64, Bytes> = BTreeMap::new();
    let mut staging_bytes: usize = 0;
    let mut permits: Vec<OwnedSemaphorePermit> = Vec::new();
    let mut scratch: Vec<u8> = Vec::new();

    'outer: while let Some(first_cmd) = receiver.blocking_recv() {
        if cancelled.load(Ordering::Acquire) {
            staging.clear();
            permits.clear();
            let mut aborted_flushes = Vec::new();
            if let WriterCommand::Flush { ack } = first_cmd {
                aborted_flushes.push(ack);
            }
            while let Ok(cmd) = receiver.try_recv() {
                if let WriterCommand::Flush { ack } = cmd {
                    aborted_flushes.push(ack);
                }
            }
            let abort_err = io::Error::new(io::ErrorKind::Interrupted, "pipeline writer aborted");
            fail_pending_flushes(aborted_flushes, &abort_err);
            return Ok(());
        }

        let mut pending_flushes: Vec<oneshot::Sender<io::Result<()>>> = Vec::new();
        let mut shutdown_requested = false;

        if let Err(err) = apply_writer_cmd(
            first_cmd,
            &file,
            &mut staging,
            &mut staging_bytes,
            &mut scratch,
            &mut permits,
            coalesced_ops,
            &mut pending_flushes,
            &mut shutdown_requested,
        ) {
            fail_pending_flushes(pending_flushes, &err);
            return Err(err);
        }

        // Drain immediately queued commands to coalesce contiguous ranges across concurrent workers.
        while !shutdown_requested && staging_bytes < STAGING_FLUSH_THRESHOLD_BYTES {
            if cancelled.load(Ordering::Acquire) {
                staging.clear();
                permits.clear();
                let abort_err =
                    io::Error::new(io::ErrorKind::Interrupted, "pipeline writer aborted");
                fail_pending_flushes(pending_flushes, &abort_err);
                return Ok(());
            }

            match receiver.try_recv() {
                Ok(cmd) => {
                    if let Err(err) = apply_writer_cmd(
                        cmd,
                        &file,
                        &mut staging,
                        &mut staging_bytes,
                        &mut scratch,
                        &mut permits,
                        coalesced_ops,
                        &mut pending_flushes,
                        &mut shutdown_requested,
                    ) {
                        fail_pending_flushes(pending_flushes, &err);
                        return Err(err);
                    }
                }
                Err(_) => break,
            }
        }

        if cancelled.load(Ordering::Acquire) {
            staging.clear();
            permits.clear();
            let abort_err = io::Error::new(io::ErrorKind::Interrupted, "pipeline writer aborted");
            fail_pending_flushes(pending_flushes, &abort_err);
            return Ok(());
        }

        if let Err(err) = flush_staging(
            &file,
            &mut staging,
            &mut staging_bytes,
            &mut scratch,
            &mut permits,
            coalesced_ops,
        ) {
            fail_pending_flushes(pending_flushes, &err);
            return Err(err);
        }

        if !pending_flushes.is_empty() {
            if let Err(err) = file.sync_data() {
                fail_pending_flushes(pending_flushes, &err);
                return Err(err);
            }
            for ack in pending_flushes {
                let _ = ack.send(Ok(()));
            }
        }

        if shutdown_requested || shutdown.load(Ordering::Acquire) {
            break 'outer;
        }
    }

    if cancelled.load(Ordering::Acquire) {
        staging.clear();
        permits.clear();
        let mut aborted_flushes = Vec::new();
        while let Ok(cmd) = receiver.try_recv() {
            if let WriterCommand::Flush { ack } = cmd {
                aborted_flushes.push(ack);
            }
        }
        let abort_err = io::Error::new(io::ErrorKind::Interrupted, "pipeline writer aborted");
        fail_pending_flushes(aborted_flushes, &abort_err);
        return Ok(());
    }

    // Drain any residual messages left in channel before final sync
    let mut final_flushes: Vec<oneshot::Sender<io::Result<()>>> = Vec::new();
    let mut ignored_shutdown = false;
    while let Ok(cmd) = receiver.try_recv() {
        if let Err(err) = apply_writer_cmd(
            cmd,
            &file,
            &mut staging,
            &mut staging_bytes,
            &mut scratch,
            &mut permits,
            coalesced_ops,
            &mut final_flushes,
            &mut ignored_shutdown,
        ) {
            fail_pending_flushes(final_flushes, &err);
            return Err(err);
        }
    }

    if let Err(err) = flush_staging(
        &file,
        &mut staging,
        &mut staging_bytes,
        &mut scratch,
        &mut permits,
        coalesced_ops,
    ) {
        fail_pending_flushes(final_flushes, &err);
        return Err(err);
    }
    if let Err(err) = file.sync_data() {
        fail_pending_flushes(final_flushes, &err);
        return Err(err);
    }
    for ack in final_flushes {
        let _ = ack.send(Ok(()));
    }
    Ok(())
}

fn flush_staging(
    file: &File,
    staging: &mut BTreeMap<u64, Bytes>,
    staging_bytes: &mut usize,
    scratch: &mut Vec<u8>,
    permits: &mut Vec<OwnedSemaphorePermit>,
    coalesced_ops: &AtomicU64,
) -> io::Result<()> {
    if staging.is_empty() {
        *staging_bytes = 0;
        permits.clear();
        return Ok(());
    }

    let entries = std::mem::take(staging);
    *staging_bytes = 0;

    let mut run_start: u64 = 0;
    let mut run_end: u64 = 0;
    let mut single_chunk: Option<Bytes> = None;
    let mut using_scratch = false;

    let result = (|| -> io::Result<()> {
        for (offset, data) in entries {
            if data.is_empty() {
                continue;
            }
            let chunk_end = offset.saturating_add(data.len() as u64);

            if single_chunk.is_none() && !using_scratch {
                run_start = offset;
                run_end = chunk_end;
                single_chunk = Some(data);
                continue;
            }

            if offset <= run_end {
                // Contiguous or overlapping: coalesce into scratch buffer
                if !using_scratch {
                    scratch.clear();
                    if let Some(first) = single_chunk.take() {
                        scratch.extend_from_slice(&first);
                    }
                    using_scratch = true;
                }
                let rel_start = (offset - run_start) as usize;
                let rel_end = rel_start.saturating_add(data.len());
                if rel_end > scratch.len() {
                    scratch.resize(rel_end, 0);
                }
                scratch[rel_start..rel_end].copy_from_slice(&data);
                run_end = run_end.max(chunk_end);
            } else {
                // Disjoint gap: flush current run first
                if using_scratch {
                    write_all_at_offset(file, run_start, scratch)?;
                    scratch.clear();
                    using_scratch = false;
                } else if let Some(first) = single_chunk.take() {
                    write_all_at_offset(file, run_start, &first)?;
                }
                coalesced_ops.fetch_add(1, Ordering::Relaxed);

                run_start = offset;
                run_end = chunk_end;
                single_chunk = Some(data);
            }
        }

        if using_scratch {
            write_all_at_offset(file, run_start, scratch)?;
            scratch.clear();
            coalesced_ops.fetch_add(1, Ordering::Relaxed);
        } else if let Some(first) = single_chunk.take() {
            write_all_at_offset(file, run_start, &first)?;
            coalesced_ops.fetch_add(1, Ordering::Relaxed);
        }

        Ok(())
    })();

    // Release backpressure permits regardless of write outcome so blocked writers unblock.
    permits.clear();
    result
}

fn write_all_at_offset(file: &File, offset: u64, data: &[u8]) -> io::Result<()> {
    if data.is_empty() {
        return Ok(());
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        let mut written = 0usize;
        while written < data.len() {
            let n = file.seek_write(&data[written..], offset.saturating_add(written as u64))?;
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "failed to write whole buffer in seek_write",
                ));
            }
            written += n;
        }
        Ok(())
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        file.write_all_at(data, offset)
    }

    #[cfg(not(any(windows, unix)))]
    {
        use std::io::{Seek, SeekFrom, Write};
        let mut f = file;
        f.seek(SeekFrom::Start(offset))?;
        f.write_all(data)
    }
}
