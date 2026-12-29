//! Phase 2 Reliability Subsystems:
//! - Preflight checks (disk space, path length, write permissions, file lock)
//! - Disk-type awareness (HDD vs SSD coalescing batch sizing)
//! - Network change / sleep-wake pause & resume monitor
//! - Expired link refresh policy (capped attempts)
//! - Duplicate download detection

use edm_store::Store;
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use tokio::sync::Notify;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskKind {
    Ssd,
    Hdd,
    Unknown,
}

impl DiskKind {
    /// Larger coalescing batch on rotational HDDs reduces random seek thrash.
    pub fn recommended_flush_bytes(self) -> usize {
        match self {
            Self::Hdd => 8 * 1024 * 1024,
            Self::Ssd | Self::Unknown => 2 * 1024 * 1024,
        }
    }

    pub fn recommended_max_writers(self) -> usize {
        match self {
            Self::Hdd => 1,
            Self::Ssd | Self::Unknown => 4,
        }
    }
}

/// Detects whether `path` resides on an SSD or rotational HDD where supported.
pub fn detect_disk_kind(path: &Path) -> DiskKind {
    #[cfg(target_os = "linux")]
    {
        let _ = path;
        if let Ok(entries) = std::fs::read_dir("/sys/block") {
            for entry in entries.flatten() {
                let rot_path = entry.path().join("queue/rotational");
                if let Ok(val) = std::fs::read_to_string(rot_path) {
                    if val.trim() == "1" {
                        return DiskKind::Hdd;
                    } else if val.trim() == "0" {
                        return DiskKind::Ssd;
                    }
                }
            }
        }
        DiskKind::Unknown
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = path;
        DiskKind::Unknown
    }
}

#[derive(Debug, Clone)]
pub struct PreflightReport {
    pub disk_kind: DiskKind,
    pub free_bytes: Option<u64>,
    pub target_path: PathBuf,
}

/// Validates path length, directory writability, file lock availability, and free disk space
/// before starting any network transfer.
pub fn run_preflight_checks(
    save_dir: &Path,
    filename: &str,
    expected_size: Option<u64>,
) -> Result<PreflightReport, String> {
    if filename.trim().is_empty() {
        return Err("Preflight failed: filename cannot be empty".to_string());
    }

    let target_path = save_dir.join(filename);
    let part_path = save_dir.join(format!("{}.edmpart", filename));
    let full_str = part_path.to_string_lossy();

    #[cfg(windows)]
    if !full_str.starts_with(r"\\?\") && full_str.len() >= 255 {
        return Err(format!(
            "Preflight failed: path exceeds Windows 255-character limit ({} chars): {}",
            full_str.len(),
            full_str
        ));
    }

    if !save_dir.exists() {
        std::fs::create_dir_all(save_dir).map_err(|e| {
            format!(
                "Preflight failed: cannot create save directory {:?}: {}",
                save_dir, e
            )
        })?;
    }

    // Permission check: create & remove a small probe file
    let probe_path = save_dir.join(format!(".edm_perm_{}", uuid::Uuid::new_v4()));
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe_path)
        .map_err(|e| {
            format!(
                "Preflight failed: directory {:?} is not writable: {}",
                save_dir, e
            )
        })?;
    let _ = std::fs::remove_file(&probe_path);

    // File lock check if .edmpart already exists
    if part_path.exists() {
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(&part_path)
            .map_err(|e| {
                format!(
                    "Preflight failed: partial file {:?} is locked or inaccessible: {}",
                    part_path, e
                )
            })?;
    }

    if let Some(needed) = expected_size {
        crate::security::check_disk_space(save_dir, needed)
            .map_err(|e| format!("Preflight failed: {}", e))?;
        crate::security::check_fat32_file_size_limit(save_dir, needed)
            .map_err(|e| format!("Preflight failed: {}", e))?;
    }

    Ok(PreflightReport {
        disk_kind: detect_disk_kind(save_dir),
        free_bytes: None,
        target_path,
    })
}

/// Tracks connectivity / sleep-wake transitions so workers pause cleanly without burning retries.
#[derive(Clone, Default)]
pub struct NetworkStateMonitor {
    online: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

impl NetworkStateMonitor {
    pub fn new(initially_online: bool) -> Self {
        Self {
            online: Arc::new(AtomicBool::new(initially_online)),
            notify: Arc::new(Notify::new()),
        }
    }

    pub fn is_online(&self) -> bool {
        self.online.load(Ordering::Acquire)
    }

    pub fn set_online(&self, online: bool) {
        let prev = self.online.swap(online, Ordering::AcqRel);
        if online && !prev {
            self.notify.notify_waiters();
        }
    }

    pub async fn wait_until_online(&self, cancelled: &AtomicBool) -> bool {
        while !self.is_online() {
            if cancelled.load(Ordering::Relaxed) {
                return false;
            }
            tokio::select! {
                _ = self.notify.notified() => {}
                _ = tokio::time::sleep(std::time::Duration::from_millis(250)) => {}
            }
        }
        !cancelled.load(Ordering::Relaxed)
    }
}

/// Caps expired-link refresh attempts (e.g., HTTP 403/410) per download.
#[derive(Debug)]
pub struct RefreshPolicy {
    max_attempts: u32,
    attempts: AtomicU32,
}

impl RefreshPolicy {
    pub fn new(max_attempts: u32) -> Self {
        Self {
            max_attempts: max_attempts.max(1),
            attempts: AtomicU32::new(0),
        }
    }

    pub fn try_consume_attempt(&self) -> Option<u32> {
        self.attempts
            .try_update(Ordering::AcqRel, Ordering::Acquire, |cur| {
                (cur < self.max_attempts).then_some(cur + 1)
            })
            .ok()
            .map(|prev| prev + 1)
    }

    pub fn attempts_used(&self) -> u32 {
        self.attempts.load(Ordering::Acquire)
    }
}

#[derive(Debug, Clone)]
pub struct DuplicateCheckResult {
    pub is_duplicate_url: bool,
    pub existing_download_id: Option<uuid::Uuid>,
    pub existing_filename: Option<String>,
}

pub fn check_duplicate_download(
    store: &Store,
    url: &str,
    expected_size: Option<u64>,
) -> DuplicateCheckResult {
    let list = store.list_all_downloads().unwrap_or_default();
    for rec in list {
        if rec.url == url {
            return DuplicateCheckResult {
                is_duplicate_url: true,
                existing_download_id: Some(rec.id),
                existing_filename: Some(rec.filename),
            };
        }
        if let (Some(sz), Some(rec_sz)) = (expected_size, rec.size_total) {
            if sz > 0 && sz == rec_sz && rec.state == edm_ipc::DownloadState::Completed {
                return DuplicateCheckResult {
                    is_duplicate_url: false,
                    existing_download_id: Some(rec.id),
                    existing_filename: Some(rec.filename),
                };
            }
        }
    }
    DuplicateCheckResult {
        is_duplicate_url: false,
        existing_download_id: None,
        existing_filename: None,
    }
}
