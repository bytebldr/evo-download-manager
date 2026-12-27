use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use thiserror::Error;

#[cfg(windows)]
use std::os::windows::fs::FileExt;

#[derive(Error, Debug)]
pub enum WriterError {
    #[error("IO error: {0}")]
    Io(#[from] io::Error),
    #[error("File already exists: {0}")]
    AlreadyExists(String),
    #[error("Writer is already closed")]
    Closed,
    #[error("Writer lock poisoned")]
    LockPoisoned,
}

#[derive(Clone)]
pub struct FileWriter {
    file: Arc<RwLock<Option<File>>>,
    part_path: PathBuf,
    final_path: PathBuf,
    pub total_size: Option<u64>,
}

impl FileWriter {
    pub fn new<P: AsRef<Path>>(
        target_dir: P,
        filename: &str,
        total_size: Option<u64>,
    ) -> Result<Self, WriterError> {
        let target_ref = target_dir.as_ref();
        if !target_ref.exists() {
            std::fs::create_dir_all(target_ref)?;
        }
        let final_path = target_ref.join(filename);
        let part_filename = format!("{}.edmpart", filename);
        let part_path = target_ref.join(part_filename);

        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&part_path)?;

        // Pre-allocate if size is known using NTFS sparse allocation when on Windows
        if let Some(size) = total_size {
            #[cfg(windows)]
            unsafe {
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
                let ok = DeviceIoControl(
                    handle as isize,
                    FSCTL_SET_SPARSE,
                    std::ptr::null(),
                    0,
                    std::ptr::null_mut(),
                    0,
                    &mut bytes_returned,
                    std::ptr::null_mut(),
                );
                if ok == 0 {
                    tracing::warn!(
                        "FSCTL_SET_SPARSE failed on {:?} ({}); continuing with standard set_len",
                        part_path,
                        io::Error::last_os_error()
                    );
                }
            }
            file.set_len(size)?;
        }

        Ok(Self {
            file: Arc::new(RwLock::new(Some(file))),
            part_path,
            final_path,
            total_size,
        })
    }

    pub fn write_at(&self, offset: u64, data: &[u8]) -> Result<(), WriterError> {
        let guard = self.file.read().map_err(|_| WriterError::LockPoisoned)?;
        let file = guard.as_ref().ok_or(WriterError::Closed)?;
        if data.is_empty() {
            return Ok(());
        }

        #[cfg(windows)]
        {
            let mut written = 0;
            while written < data.len() {
                let n = file.seek_write(&data[written..], offset.saturating_add(written as u64))?;
                if n == 0 {
                    return Err(WriterError::Io(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "failed to write whole buffer",
                    )));
                }
                written += n;
            }
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::FileExt;
            file.write_all_at(data, offset)?;
        }

        #[cfg(not(any(windows, unix)))]
        {
            use std::io::{Seek, SeekFrom};
            let mut file_ref = &*file;
            (&file_ref).seek(SeekFrom::Start(offset))?;
            (&file_ref).write_all(data)?;
        }

        Ok(())
    }

    pub fn flush(&self) -> Result<(), WriterError> {
        let guard = self.file.write().map_err(|_| WriterError::LockPoisoned)?;
        let file = guard.as_ref().ok_or(WriterError::Closed)?;
        file.sync_data()?;
        Ok(())
    }

    /// Explicitly close and release the file handle immediately
    pub fn close(&self) {
        let mut guard = self.file.write().unwrap_or_else(|p| p.into_inner());
        let _ = guard.take();
    }

    pub fn reset(&self) -> Result<(), WriterError> {
        let guard = self.file.write().map_err(|_| WriterError::LockPoisoned)?;
        let file = guard.as_ref().ok_or(WriterError::Closed)?;
        file.set_len(0)?;
        if let Some(size) = self.total_size {
            file.set_len(size)?;
        }
        file.sync_data()?;
        Ok(())
    }

    pub fn finalize(&self, referer_or_url: Option<&str>) -> Result<PathBuf, WriterError> {
        self.flush()?;

        // Close file handle by taking Option<File> and dropping it immediately to release Windows file lock
        {
            let mut guard = self.file.write().map_err(|_| WriterError::LockPoisoned)?;
            if guard.take().is_none() {
                return Err(WriterError::Closed);
            }
        }

        if self.final_path.exists() {
            // Apply duplicate rename policy if needed or overwrite
            let _ = std::fs::remove_file(&self.final_path);
        }

        std::fs::rename(&self.part_path, &self.final_path)?;

        // Attach Windows Mark-of-the-Web (Zone.Identifier) without signed query tokens or CRLF.
        #[cfg(windows)]
        if let Some(source_url) = referer_or_url {
            let safe_source: String = source_url
                .split('?')
                .next()
                .unwrap_or(source_url)
                .chars()
                .filter(|c| *c != '\r' && *c != '\n')
                .collect();
            let zone_stream_path = format!("{}:Zone.Identifier", self.final_path.to_string_lossy());
            if let Ok(mut zone_file) = File::create(&zone_path_str(&zone_stream_path)) {
                let _ = writeln!(
                    zone_file,
                    "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl={}",
                    safe_source
                );
            }
        }

        Ok(self.final_path.clone())
    }
}

#[cfg(windows)]
fn zone_path_str(s: &str) -> &str {
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_jit_directory_creation() {
        let temp_dir = std::env::temp_dir().join(format!("edm_test_jit_{}", uuid::Uuid::new_v4()));
        assert!(!temp_dir.exists());

        let writer = FileWriter::new(&temp_dir, "test.bin", Some(1024));
        assert!(writer.is_ok());
        assert!(temp_dir.exists());

        // Cleanup
        drop(writer);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_write_after_close_returns_error() {
        let temp_dir =
            std::env::temp_dir().join(format!("edm_test_close_{}", uuid::Uuid::new_v4()));
        let writer = FileWriter::new(&temp_dir, "closed.bin", Some(64)).unwrap();
        writer.close();
        assert!(matches!(
            writer.write_at(0, b"abc"),
            Err(WriterError::Closed)
        ));
        assert!(matches!(writer.flush(), Err(WriterError::Closed)));
        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
