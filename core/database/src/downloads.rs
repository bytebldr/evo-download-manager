use chrono::{DateTime, Utc};
use edm_ipc::DownloadState;
use rusqlite::params;
use uuid::Uuid;

use super::{DownloadRecord, SegmentRecord, Store, StoreError};

fn parse_download_state(state_str: &str) -> DownloadState {
    match state_str.to_lowercase().as_str() {
        "created" => DownloadState::Created,
        "probing" => DownloadState::Probing,
        "queued" => DownloadState::Queued,
        "downloading" => DownloadState::Downloading,
        "paused" => DownloadState::Paused,
        "linkexpired" | "link_expired" => DownloadState::LinkExpired,
        "needsattention" | "needs_attention" => DownloadState::NeedsAttention,
        "verifying" => DownloadState::Verifying,
        "completed" => DownloadState::Completed,
        "failed" => DownloadState::Failed,
        "cancelled" => DownloadState::Cancelled,
        _ => DownloadState::Queued,
    }
}

fn row_to_download_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<DownloadRecord> {
    let id_str: String = row.get(0)?;
    let id = Uuid::parse_str(&id_str).unwrap_or_default();
    let state_str: String = row.get(6)?;
    let resumable_i: i32 = row.get(9)?;
    let created_at_str: String = row.get(16)?;
    let created_at = DateTime::parse_from_rfc3339(&created_at_str)
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now());

    Ok(DownloadRecord {
        id,
        url: row.get(1)?,
        final_url: row.get(2)?,
        filename: row.get(3)?,
        save_dir: row.get(4)?,
        category: row.get(5)?,
        state: parse_download_state(&state_str),
        size_total: row.get(7)?,
        size_done: row.get(8)?,
        resumable: resumable_i != 0,
        etag: row.get(10)?,
        last_modified: row.get(11)?,
        content_type: row.get(12)?,
        referer: row.get(13)?,
        user_agent: row.get(14)?,
        connections: row.get(15)?,
        created_at,
        error_msg: row.get(17)?,
    })
}

impl Store {
    pub fn insert_download(&self, dl: &DownloadRecord) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute(
            r#"
            INSERT INTO downloads (
                id, url, final_url, filename, save_dir, category, state,
                size_total, size_done, resumable, etag, last_modified,
                content_type, referer, user_agent, connections, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
            ON CONFLICT(id) DO UPDATE SET
                state = excluded.state,
                connections = excluded.connections,
                error_msg = NULL
            "#,
            params![
                dl.id.to_string(),
                dl.url,
                dl.final_url,
                dl.filename,
                dl.save_dir,
                dl.category,
                format!("{:?}", dl.state).to_lowercase(),
                dl.size_total,
                dl.size_done,
                dl.resumable as i32,
                dl.etag,
                dl.last_modified,
                dl.content_type,
                dl.referer,
                dl.user_agent,
                dl.connections,
                dl.created_at.to_rfc3339()
            ],
        )?;
        Ok(())
    }

    pub fn update_download_state(
        &self,
        id: Uuid,
        state: DownloadState,
        error_msg: Option<&str>,
    ) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        if state == DownloadState::Completed {
            conn.execute(
                "UPDATE downloads SET state = ?1, error_msg = ?2, completed_at = COALESCE(completed_at, ?4) WHERE id = ?3",
                params![
                    format!("{:?}", state).to_lowercase(),
                    error_msg,
                    id.to_string(),
                    Utc::now().to_rfc3339(),
                ],
            )?;
        } else {
            conn.execute(
                "UPDATE downloads SET state = ?1, error_msg = ?2 WHERE id = ?3",
                params![
                    format!("{:?}", state).to_lowercase(),
                    error_msg,
                    id.to_string()
                ],
            )?;
        }
        Ok(())
    }

    pub fn update_download_progress(
        &self,
        id: Uuid,
        size_done: u64,
    ) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE downloads SET size_done = ?1 WHERE id = ?2",
            params![size_done, id.to_string()],
        )?;
        Ok(())
    }

    pub fn update_download_total_size(
        &self,
        id: Uuid,
        size_total: u64,
    ) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE downloads SET size_total = ?1 WHERE id = ?2",
            params![size_total as i64, id.to_string()],
        )?;
        Ok(())
    }

    pub fn update_download_size_and_progress(
        &self,
        id: Uuid,
        size_done: u64,
        size_total: Option<u64>,
    ) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        if let Some(total) = size_total {
            conn.execute(
                "UPDATE downloads SET size_done = ?1, size_total = ?2 WHERE id = ?3",
                params![size_done, total as i64, id.to_string()],
            )?;
        } else {
            conn.execute(
                "UPDATE downloads SET size_done = ?1 WHERE id = ?2",
                params![size_done, id.to_string()],
            )?;
        }
        Ok(())
    }

    pub fn update_download_validators(
        &self,
        id: Uuid,
        etag: Option<&str>,
        last_modified: Option<&str>,
        size_total: Option<u64>,
    ) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE downloads SET etag = ?1, last_modified = ?2, size_total = ?3 WHERE id = ?4",
            params![
                etag,
                last_modified,
                size_total.map(|v| v as i64),
                id.to_string()
            ],
        )?;
        Ok(())
    }

    pub fn pause_stale_downloading_tasks(&self) -> std::result::Result<usize, StoreError> {
        let conn = self.lock_conn()?;
        let updated = conn.execute(
            "UPDATE downloads SET state = 'paused', error_msg = ?1 WHERE LOWER(state) = 'downloading'",
            params!["Interrupted (power/app closed) — ready to resume"],
        )?;
        Ok(updated)
    }

    pub fn save_segment_positions(
        &self,
        segments: &[SegmentRecord],
    ) -> std::result::Result<(), StoreError> {
        if segments.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;
        for s in segments {
            tx.execute(
                r#"
                INSERT INTO segments (download_id, idx, start, "end", pos, state, retries)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                ON CONFLICT(download_id, idx) DO UPDATE SET
                    start = excluded.start,
                    "end" = excluded."end",
                    pos = excluded.pos,
                    state = excluded.state,
                    retries = excluded.retries
                "#,
                params![
                    s.download_id.to_string(),
                    s.idx,
                    s.start.min(i64::MAX as u64) as i64,
                    s.end.min(i64::MAX as u64) as i64,
                    s.pos.min(i64::MAX as u64) as i64,
                    s.state,
                    s.retries
                ],
            )?;
        }
        tx.execute(
            "DELETE FROM segments WHERE download_id = ?1 AND idx >= ?2",
            params![segments[0].download_id.to_string(), segments.len() as i64],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn get_segments(
        &self,
        download_id: Uuid,
    ) -> std::result::Result<Vec<SegmentRecord>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            r#"
            SELECT idx, start, "end", pos, state, retries
            FROM segments
            WHERE download_id = ?1
            ORDER BY idx ASC
            "#,
        )?;
        let rows = stmt.query_map(params![download_id.to_string()], |row| {
            Ok(SegmentRecord {
                download_id,
                idx: row.get(0)?,
                start: row.get(1)?,
                end: row.get(2)?,
                pos: row.get(3)?,
                state: row.get(4)?,
                retries: row.get(5)?,
            })
        })?;

        let mut results = Vec::new();
        for r in rows {
            results.push(r?);
        }
        Ok(results)
    }

    pub fn delete_segments(&self, download_id: Uuid) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "DELETE FROM segments WHERE download_id = ?1",
            params![download_id.to_string()],
        )?;
        Ok(())
    }

    pub fn get_download_state(&self, id: Uuid) -> std::result::Result<Option<String>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare("SELECT state FROM downloads WHERE id = ?1")?;
        let mut rows = stmt.query(params![id.to_string()])?;
        if let Some(row) = rows.next()? {
            let state: String = row.get(0)?;
            Ok(Some(state))
        } else {
            Ok(None)
        }
    }

    pub fn get_setting(&self, key: &str) -> std::result::Result<Option<String>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare("SELECT value_json FROM settings WHERE key = ?1")?;
        let mut rows = stmt.query(params![key])?;
        if let Some(row) = rows.next()? {
            let val: String = row.get(0)?;
            Ok(Some(val))
        } else {
            Ok(None)
        }
    }

    pub fn set_setting(&self, key: &str, value_json: &str) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute(
            r#"
            INSERT INTO settings (key, value_json) VALUES (?1, ?2)
            ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json
            "#,
            params![key, value_json],
        )?;
        Ok(())
    }

    pub fn requeue_download(&self, id: Uuid) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE downloads SET state = 'queued', connections = 0, error_msg = NULL WHERE id = ?1",
            params![id.to_string()],
        )?;
        Ok(())
    }

    pub fn get_download(
        &self,
        id: Uuid,
    ) -> std::result::Result<Option<DownloadRecord>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            r#"
            SELECT id, url, final_url, filename, save_dir, category, state,
                   size_total, size_done, resumable, etag, last_modified,
                   content_type, referer, user_agent, connections, created_at, error_msg
            FROM downloads
            WHERE id = ?1
            "#,
        )?;
        let mut rows = stmt.query_map(params![id.to_string()], row_to_download_record)?;
        match rows.next() {
            Some(row) => Ok(Some(row?)),
            None => Ok(None),
        }
    }

    pub fn list_all_downloads(&self) -> std::result::Result<Vec<DownloadRecord>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            r#"
            SELECT id, url, final_url, filename, save_dir, category, state,
                   size_total, size_done, resumable, etag, last_modified,
                   content_type, referer, user_agent, connections, created_at, error_msg
            FROM downloads
            ORDER BY created_at DESC
            "#,
        )?;
        let rows = stmt.query_map([], row_to_download_record)?;

        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn delete_download(&self, id: Uuid) -> std::result::Result<(), StoreError> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM segments WHERE download_id = ?1",
            params![id.to_string()],
        )?;
        tx.execute(
            "DELETE FROM downloads WHERE id = ?1",
            params![id.to_string()],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn save_encrypted_cookies(
        &self,
        id: Uuid,
        cookies_blob: &[u8],
    ) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE downloads SET cookies_encrypted = ?1 WHERE id = ?2",
            params![cookies_blob, id.to_string()],
        )?;
        Ok(())
    }

    pub fn get_encrypted_cookies(
        &self,
        id: Uuid,
    ) -> std::result::Result<Option<Vec<u8>>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare("SELECT cookies_encrypted FROM downloads WHERE id = ?1")?;
        let mut rows = stmt.query(params![id.to_string()])?;
        if let Some(row) = rows.next()? {
            let blob: Option<Vec<u8>> = row.get(0)?;
            Ok(blob)
        } else {
            Ok(None)
        }
    }

    pub fn purge_encrypted_cookies(&self, id: Uuid) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE downloads SET cookies_encrypted = NULL WHERE id = ?1",
            params![id.to_string()],
        )?;
        Ok(())
    }

    pub fn save_selected_files(
        &self,
        id: Uuid,
        selected_files: &[usize],
    ) -> std::result::Result<(), StoreError> {
        let encoded: String = selected_files
            .iter()
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE downloads SET selected_files_json = ?1 WHERE id = ?2",
            params![encoded, id.to_string()],
        )?;
        Ok(())
    }

    pub fn get_selected_files(
        &self,
        id: Uuid,
    ) -> std::result::Result<Option<Vec<usize>>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare("SELECT selected_files_json FROM downloads WHERE id = ?1")?;
        let mut rows = stmt.query(params![id.to_string()])?;
        if let Some(row) = rows.next()? {
            let raw: Option<String> = row.get(0)?;
            Ok(raw.map(|s| {
                s.split(',')
                    .filter_map(|p| p.trim().parse::<usize>().ok())
                    .collect()
            }))
        } else {
            Ok(None)
        }
    }

    pub fn update_download_url(
        &self,
        id: Uuid,
        new_url: &str,
    ) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE downloads SET url = ?1 WHERE id = ?2",
            params![new_url, id.to_string()],
        )?;
        Ok(())
    }

    pub fn update_download_filename(
        &self,
        id: Uuid,
        new_filename: &str,
    ) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE downloads SET filename = ?1 WHERE id = ?2",
            params![new_filename, id.to_string()],
        )?;
        Ok(())
    }

    pub fn find_duplicate(
        &self,
        url: &str,
        filename: &str,
        size: Option<u64>,
    ) -> std::result::Result<Option<DownloadRecord>, StoreError> {
        let all = self.list_all_downloads()?;
        let effective_size = size.filter(|&s| s > 0);
        for d in all {
            if d.url.eq_ignore_ascii_case(url) {
                return Ok(Some(d));
            }
            if !filename.is_empty()
                && d.filename.eq_ignore_ascii_case(filename)
                && effective_size.is_none_or(|s| d.size_total == Some(s))
            {
                return Ok(Some(d));
            }
        }
        Ok(None)
    }
}
