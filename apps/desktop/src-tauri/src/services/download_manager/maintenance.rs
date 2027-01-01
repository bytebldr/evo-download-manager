use super::{queued_selected_files_map, telemetry, try_start_next_queued};
use crate::state::AppState;
use edm_ipc::DownloadState;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use uuid::Uuid;

async fn delete_file_to_recycle_bin(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }

    let mut last_err = String::new();
    for attempt in 1..=3 {
        if !path.exists() {
            return Ok(());
        }
        match crate::ws_server::send_to_recycle_bin(path) {
            Ok(()) => {
                tracing::info!(
                    "Moved file {:?} to Recycle Bin on attempt {}",
                    path,
                    attempt
                );
                return Ok(());
            }
            Err(e) => {
                last_err = e.to_string();
                tracing::warn!(
                    "Attempt {} send_to_recycle_bin failed for {:?}: {}. Retrying...",
                    attempt,
                    path,
                    last_err
                );
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
    }

    Err(format!(
        "Failed to move '{}' to Recycle Bin (refusing permanent deletion): {}",
        path.display(),
        last_err
    ))
}

fn exact_task_candidate_paths(base_dir: &Path, filename: &str, id_str: &str) -> Vec<PathBuf> {
    let target_file = base_dir.join(filename);
    vec![
        target_file.clone(),
        base_dir.join(format!("{}.edmpart", filename)),
        base_dir.join(format!("{}.edmpart.corrupt", filename)),
        base_dir.join(format!("{}.aria2", filename)),
        base_dir.join(format!("{}.part", filename)),
        base_dir.join(format!("{}.ytdl", filename)),
        target_file.with_extension("raw.part"),
        base_dir.join(format!(".tmp_{}", id_str)),
        base_dir.join(format!(".tmp_{}_video", id_str)),
        base_dir.join(format!(".tmp_{}_video.edmpart", id_str)),
        base_dir.join(format!(".tmp_{}_audio", id_str)),
        base_dir.join(format!(".tmp_{}_audio.edmpart", id_str)),
    ]
}

pub async fn remove_download_task(
    state: &AppState,
    id_str: &str,
    delete_file: bool,
) -> Result<(), String> {
    // 1. Cancel and evict in-memory active task
    {
        let mut tasks = crate::lock_unpoisoned(&state.tasks);
        if let Some(t) = tasks.remove(id_str) {
            t.cancelled.store(true, Ordering::SeqCst);
        }
    }

    // Yield control briefly to allow any closing file handles on Windows to release
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    // 2. Lookup record in store for file paths if delete_file requested
    let id_uuid = Uuid::parse_str(id_str).map_err(|e| format!("Invalid UUID: {}", e))?;
    let maybe_record = state
        .store
        .get_download(id_uuid)
        .map_err(|e| e.to_string())?;

    // 3. Delete from persistent SQLite database
    state
        .store
        .delete_download(id_uuid)
        .map_err(|e| format!("Failed to delete download {}: {}", id_str, e))?;
    crate::lock_unpoisoned(queued_selected_files_map()).remove(&id_uuid);

    // 4. Remove from ws_manager live memory and broadcast task_removed immediately
    state.ws_manager.broadcast_task_removed(id_str).await;

    // 5. Move exact task-associated files to Recycle Bin (never silently unlink permanently).
    let mut delete_errors = Vec::new();
    let is_completed = maybe_record
        .as_ref()
        .is_some_and(|r| r.state == edm_ipc::DownloadState::Completed);
    if delete_file || !is_completed {
        if let Some(r) = maybe_record {
            let base_dir = PathBuf::from(&r.save_dir);
            for path in exact_task_candidate_paths(&base_dir, &r.filename, id_str) {
                if path.exists() {
                    if let Err(err) = delete_file_to_recycle_bin(&path).await {
                        delete_errors.push(err);
                    }
                }
            }
        }
    }

    // 6. Notify desktop frontend window
    telemetry::emit_downloads_changed(&state.app_handle, id_str, "removed");

    // 7. Auto-drain queued tasks now that a slot may have freed up
    try_start_next_queued(state);

    if delete_errors.is_empty() {
        Ok(())
    } else {
        Err(delete_errors.join("; "))
    }
}

/// Remove completed download entries whose files were deleted from an accessible download folder.
/// Skips entries whose download folder is unavailable (e.g. disconnected drive) and never touches
/// active, queued, paused, failed, or partial downloads.
pub async fn reconcile_missing_files(state: &AppState) -> usize {
    let Ok(records) = state.store.list_all_downloads() else {
        return 0;
    };

    let mut removed = 0usize;
    for r in records {
        if r.state != DownloadState::Completed {
            continue;
        }
        let id_str = r.id.to_string();
        if crate::lock_unpoisoned(&state.tasks).contains_key(&id_str) {
            continue;
        }
        // Never auto-remove quarantined files or files currently being scanned by Defender.
        if matches!(
            state.store.get_scan_status(r.id).ok().flatten().as_deref(),
            Some("quarantined" | "scanning")
        ) {
            continue;
        }
        let save_dir = PathBuf::from(&r.save_dir);
        // If folder/drive is disconnected or unreadable, keep the entry intact.
        let Ok(meta) = std::fs::metadata(&save_dir) else {
            continue;
        };
        if !meta.is_dir() {
            continue;
        }
        let target = save_dir.join(&r.filename);
        // Only remove when the OS explicitly reports NotFound; ignore PermissionDenied or transient I/O errors.
        if matches!(
            std::fs::symlink_metadata(&target),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound
        ) {
            tracing::info!(
                "[RECONCILE] Completed file missing from accessible folder; removing entry id={} path={}",
                id_str,
                target.display()
            );
            if let Err(e) = state.store.delete_download(r.id) {
                tracing::warn!(
                    "[RECONCILE] Failed to remove missing-file entry {}: {}",
                    id_str,
                    e
                );
                continue;
            }
            state.ws_manager.broadcast_task_removed(&id_str).await;
            telemetry::emit_downloads_changed(&state.app_handle, &id_str, "removed");
            removed += 1;
        }
    }
    removed
}

pub fn spawn_missing_file_reconciler(state: AppState, rt_handle: tokio::runtime::Handle) {
    rt_handle.spawn(async move {
        // Immediate check on app start / wake.
        let _ = reconcile_missing_files(&state).await;
        // shortcut: polls every 30s instead of OS directory watcher to avoid waking idle HDDs; upgrade to ReadDirectoryChangesW if instant deletion detection is needed.
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(30));
        loop {
            interval.tick().await;
            let _ = reconcile_missing_files(&state).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_paths_are_exact_and_exclude_prefix_siblings() {
        let dir = Path::new("C:\\Downloads");
        let paths = exact_task_candidate_paths(dir, "report.zip", "abc-123");
        assert!(paths.contains(&dir.join("report.zip.part")));
        assert!(paths.contains(&dir.join("report.zip.ytdl")));
        assert!(!paths.contains(&dir.join("report_2.zip.part")));
        assert!(!paths.contains(&dir.join("report_copy.ytdl")));
    }
}
