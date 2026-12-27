use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use edm_ipc::DownloadState;
use uuid::Uuid;
use crate::state::AppState;
use super::{queued_selected_files_map, telemetry, try_start_next_queued};

async fn delete_file_with_recycle_fallback(path: &Path) {
    if !path.exists() {
        return;
    }

    let mut removed = false;
    for attempt in 1..=3 {
        if !path.exists() {
            removed = true;
            break;
        }
        match crate::ws_server::send_to_recycle_bin(path) {
            Ok(()) => {
                tracing::info!(
                    "Moved file {:?} to Recycle Bin on attempt {}",
                    path,
                    attempt
                );
                removed = true;
                break;
            }
            Err(e) => {
                tracing::warn!(
                    "Attempt {} send_to_recycle_bin failed for {:?}: {}. Retrying...",
                    attempt,
                    path,
                    e
                );
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
    }

    if !removed && path.exists() {
        tracing::warn!(
            "Recycle Bin failed for {:?}. Falling back to permanent removal",
            path
        );
        for attempt in 1..=3 {
            if !path.exists() {
                break;
            }
            let res = if path.is_dir() {
                std::fs::remove_dir_all(path)
            } else {
                std::fs::remove_file(path)
            };
            if let Err(e) = res {
                tracing::warn!(
                    "Permanent remove attempt {} failed for {:?}: {}",
                    attempt,
                    path,
                    e
                );
                tokio::time::sleep(std::time::Duration::from_millis(120)).await;
            } else {
                tracing::info!("Permanently removed {:?}", path);
                break;
            }
        }
    }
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
        .list_all_downloads()
        .ok()
        .and_then(|records| records.into_iter().find(|d| d.id == id_uuid));

    // 3. Delete from persistent SQLite database
    let _ = state.store.delete_download(id_uuid);
    crate::lock_unpoisoned(queued_selected_files_map()).remove(&id_uuid);

    // 4. Remove from ws_manager live memory and broadcast task_removed immediately
    state.ws_manager.broadcast_task_removed(id_str).await;

    // 5. Always delete partial/temp files when incomplete; delete completed files only if delete_file == true
    let is_completed = maybe_record
        .as_ref()
        .is_some_and(|r| r.state == edm_ipc::DownloadState::Completed);
    if delete_file || !is_completed {
        if let Some(r) = maybe_record {
            let base_dir = PathBuf::from(&r.save_dir);
            let target_file = base_dir.join(&r.filename);
            let mut candidates = vec![
                target_file.clone(),
                base_dir.join(format!("{}.edmpart", r.filename)),
                base_dir.join(format!("{}.edmpart.corrupt", r.filename)),
                base_dir.join(format!("{}.aria2", r.filename)),
                base_dir.join(format!("{}.part", r.filename)),
                base_dir.join(format!("{}.ytdl", r.filename)),
                target_file.with_extension("raw.part"),
                base_dir.join(format!(".tmp_{}", id_str)),
                base_dir.join(format!(".tmp_{}_video", id_str)),
                base_dir.join(format!(".tmp_{}_video.edmpart", id_str)),
                base_dir.join(format!(".tmp_{}_audio", id_str)),
                base_dir.join(format!(".tmp_{}_audio.edmpart", id_str)),
            ];
            if let Some(stem) = Path::new(&r.filename).file_stem().and_then(|s| s.to_str()) {
                if !stem.is_empty() {
                    if let Ok(entries) = std::fs::read_dir(&base_dir) {
                        for entry in entries.flatten() {
                            let p = entry.path();
                            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                                if name.starts_with(stem)
                                    && (name.ends_with(".part") || name.ends_with(".ytdl"))
                                {
                                    candidates.push(p);
                                }
                            }
                        }
                    }
                }
            }
            for path in candidates {
                if path.exists() {
                    delete_file_with_recycle_fallback(&path).await;
                }
            }
        }
    }

    // 6. Notify desktop frontend window
    telemetry::emit_downloads_changed(&state.app_handle, id_str, "removed");

    // 7. Auto-drain queued tasks now that a slot may have freed up
    try_start_next_queued(state);

    Ok(())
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
            let _ = state.store.delete_download(r.id);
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
        // shortcut: polls every 5s instead of OS directory watcher; upgrade to ReadDirectoryChangesW if instant deletion detection is needed.
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(5));
        loop {
            interval.tick().await;
            let _ = reconcile_missing_files(&state).await;
        }
    });
}

