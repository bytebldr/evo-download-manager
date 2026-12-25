use chrono::{DateTime, Utc};
use edm_ipc::DownloadState;
use rusqlite::{params, Connection};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use thiserror::Error;
use uuid::Uuid;

use serde::{Deserialize, Serialize};

#[derive(Error, Debug)]
pub enum StoreError {
    #[error("Database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("Database lock poisoned: {0}")]
    Lock(String),
    #[error("Not found: {0}")]
    NotFound(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadRecord {
    pub id: Uuid,
    pub url: String,
    pub final_url: Option<String>,
    pub filename: String,
    pub save_dir: String,
    pub category: String,
    pub state: DownloadState,
    pub size_total: Option<u64>,
    pub size_done: u64,
    pub resumable: bool,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub content_type: Option<String>,
    pub referer: Option<String>,
    pub user_agent: Option<String>,
    pub connections: u32,
    pub created_at: DateTime<Utc>,
    pub error_msg: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryRecord {
    pub id: Uuid,
    pub url: String,
    pub filename: String,
    pub save_dir: String,
    pub category: String,
    pub size_total: Option<u64>,
    pub size_done: u64,
    pub state: String,
    pub created_at: DateTime<Utc>,
    pub completed_at: DateTime<Utc>,
    pub error_msg: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueRecord {
    pub id: String,
    pub name: String,
    pub max_concurrent: u32,
    pub speed_limit_bytes_per_sec: Option<u64>,
    pub schedule_start: Option<String>,
    pub schedule_stop: Option<String>,
    pub schedule_days: Option<String>,
    pub post_action: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SegmentRecord {
    pub download_id: Uuid,
    pub idx: u32,
    pub start: u64,
    pub end: u64,
    pub pos: u64,
    pub state: String,
    pub retries: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PersistedDownloadTelemetry {
    pub elapsed_seconds: u64,
    pub peak_speed_bps: u64,
    pub speed_history: Vec<u64>,
    pub upload_history: Vec<u64>,
    pub uploaded_bytes: u64,
}

#[derive(Clone)]
pub struct Store {
    conn: Arc<Mutex<Connection>>,
}

impl Store {
    pub fn open<P: AsRef<Path>>(path: P) -> std::result::Result<Self, StoreError> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA busy_timeout = 5000;
            PRAGMA foreign_keys = ON;
            "#,
        )?;

        let store = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        store.migrate()?;
        Ok(store)
    }

    pub fn open_in_memory() -> std::result::Result<Self, StoreError> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch(
            r#"
            PRAGMA synchronous = NORMAL;
            PRAGMA foreign_keys = ON;
            "#,
        )?;

        let store = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        store.migrate()?;
        Ok(store)
    }

    fn lock_conn(&self) -> std::result::Result<MutexGuard<'_, Connection>, StoreError> {
        self.conn
            .lock()
            .map_err(|e| StoreError::Lock(e.to_string()))
    }

    fn migrate(&self) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS downloads (
                id TEXT PRIMARY KEY,
                url TEXT NOT NULL,
                final_url TEXT,
                filename TEXT NOT NULL,
                save_dir TEXT NOT NULL,
                category TEXT NOT NULL,
                state TEXT NOT NULL,
                size_total INTEGER,
                size_done INTEGER NOT NULL DEFAULT 0,
                resumable INTEGER NOT NULL DEFAULT 1,
                etag TEXT,
                last_modified TEXT,
                content_type TEXT,
                referer TEXT,
                user_agent TEXT,
                headers_json TEXT,
                connections INTEGER NOT NULL DEFAULT 8,
                speed_limit INTEGER,
                queue_id TEXT,
                priority INTEGER NOT NULL DEFAULT 0,
                source TEXT NOT NULL DEFAULT 'manual',
                created_at TEXT NOT NULL,
                started_at TEXT,
                completed_at TEXT,
                error_code TEXT,
                error_msg TEXT,
                checksum_algo TEXT,
                checksum_expected TEXT,
                checksum_actual TEXT
            );

            CREATE TABLE IF NOT EXISTS segments (
                download_id TEXT NOT NULL,
                idx INTEGER NOT NULL,
                start INTEGER NOT NULL,
                "end" INTEGER NOT NULL,
                pos INTEGER NOT NULL,
                state TEXT NOT NULL DEFAULT 'pending',
                retries INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (download_id, idx),
                FOREIGN KEY (download_id) REFERENCES downloads(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS queues (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                max_concurrent INTEGER NOT NULL DEFAULT 3,
                schedule_json TEXT,
                post_action TEXT NOT NULL DEFAULT 'none'
            );

            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value_json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS event_log (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                download_id TEXT,
                ts TEXT NOT NULL,
                level TEXT NOT NULL,
                message TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS history (
                id TEXT PRIMARY KEY,
                url TEXT NOT NULL,
                filename TEXT NOT NULL,
                save_dir TEXT NOT NULL,
                category TEXT NOT NULL,
                size_total INTEGER,
                size_done INTEGER NOT NULL,
                state TEXT NOT NULL,
                created_at TEXT NOT NULL,
                completed_at TEXT NOT NULL,
                error_msg TEXT
            );

            INSERT OR IGNORE INTO queues (id, name, max_concurrent, post_action)
            VALUES ('default', 'Default Queue', 3, 'none');
            "#,
        )?;

        // Non-destructive column additions (executed individually so an existing column never skips later ones)
        for stmt in [
            "ALTER TABLE downloads ADD COLUMN cookies_encrypted BLOB",
            "ALTER TABLE queues ADD COLUMN speed_limit_bytes_per_sec INTEGER",
            "ALTER TABLE queues ADD COLUMN schedule_start TEXT",
            "ALTER TABLE queues ADD COLUMN schedule_stop TEXT",
            "ALTER TABLE queues ADD COLUMN schedule_days TEXT",
            "ALTER TABLE downloads ADD COLUMN aria2_gid TEXT",
            "ALTER TABLE downloads ADD COLUMN selected_files_json TEXT",
            "ALTER TABLE downloads ADD COLUMN scan_status TEXT",
            "ALTER TABLE downloads ADD COLUMN elapsed_seconds INTEGER",
            "ALTER TABLE downloads ADD COLUMN peak_speed_bps INTEGER",
            "ALTER TABLE downloads ADD COLUMN speed_history_json TEXT",
            "ALTER TABLE downloads ADD COLUMN upload_history_json TEXT",
            "ALTER TABLE downloads ADD COLUMN uploaded_bytes INTEGER",
        ] {
            let _ = conn.execute(stmt, []);
        }
        Ok(())
    }

    pub fn set_aria2_gid(&self, id: Uuid, gid: &str) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE downloads SET aria2_gid = ?1 WHERE id = ?2",
            rusqlite::params![gid, id.to_string()],
        )?;
        Ok(())
    }

    pub fn get_aria2_gid(&self, id: Uuid) -> std::result::Result<Option<String>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare("SELECT aria2_gid FROM downloads WHERE id = ?1")?;
        let mut rows = stmt.query(rusqlite::params![id.to_string()])?;
        if let Some(row) = rows.next()? {
            let gid: Option<String> = row.get(0)?;
            Ok(gid)
        } else {
            Ok(None)
        }
    }

    pub fn set_scan_status(&self, id: Uuid, status: &str) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE downloads SET scan_status = ?1 WHERE id = ?2",
            rusqlite::params![status, id.to_string()],
        )?;
        Ok(())
    }

    pub fn get_scan_status(&self, id: Uuid) -> std::result::Result<Option<String>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare("SELECT scan_status FROM downloads WHERE id = ?1")?;
        let mut rows = stmt.query(rusqlite::params![id.to_string()])?;
        if let Some(row) = rows.next()? {
            let st: Option<String> = row.get(0)?;
            Ok(st)
        } else {
            Ok(None)
        }
    }

    pub fn get_completed_at(
        &self,
        id: Uuid,
    ) -> std::result::Result<Option<DateTime<Utc>>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare("SELECT completed_at FROM downloads WHERE id = ?1")?;
        let mut rows = stmt.query(rusqlite::params![id.to_string()])?;
        if let Some(row) = rows.next()? {
            let raw: Option<String> = row.get(0)?;
            Ok(raw
                .as_deref()
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.with_timezone(&Utc)))
        } else {
            Ok(None)
        }
    }

    pub fn set_download_telemetry_snapshot(
        &self,
        id: Uuid,
        snap: &PersistedDownloadTelemetry,
    ) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        let encode_u64_list = |vals: &[u64]| -> String {
            vals.iter()
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join(",")
        };
        let speed_json = encode_u64_list(&snap.speed_history);
        let upload_json = encode_u64_list(&snap.upload_history);
        conn.execute(
            r#"
            UPDATE downloads
            SET elapsed_seconds = ?1,
                peak_speed_bps = ?2,
                speed_history_json = ?3,
                upload_history_json = ?4,
                uploaded_bytes = ?5
            WHERE id = ?6
            "#,
            params![
                snap.elapsed_seconds.min(i64::MAX as u64) as i64,
                snap.peak_speed_bps.min(i64::MAX as u64) as i64,
                speed_json,
                upload_json,
                snap.uploaded_bytes.min(i64::MAX as u64) as i64,
                id.to_string(),
            ],
        )?;
        Ok(())
    }

    pub fn get_download_telemetry_snapshot(
        &self,
        id: Uuid,
    ) -> std::result::Result<Option<PersistedDownloadTelemetry>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT elapsed_seconds, peak_speed_bps, speed_history_json, upload_history_json, uploaded_bytes FROM downloads WHERE id = ?1",
        )?;
        let mut rows = stmt.query(params![id.to_string()])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        let elapsed: Option<i64> = row.get(0)?;
        let peak: Option<i64> = row.get(1)?;
        let speed_json: Option<String> = row.get(2)?;
        let upload_json: Option<String> = row.get(3)?;
        let uploaded: Option<i64> = row.get(4)?;
        if elapsed.is_none()
            && peak.is_none()
            && speed_json.is_none()
            && upload_json.is_none()
            && uploaded.is_none()
        {
            return Ok(None);
        }
        let decode_u64_list = |raw: Option<&str>| -> Vec<u64> {
            raw.unwrap_or("")
                .trim_matches(|c| c == '[' || c == ']' || c == ' ')
                .split(',')
                .filter_map(|s| s.trim().parse::<u64>().ok())
                .collect()
        };
        let speed_history = decode_u64_list(speed_json.as_deref());
        let upload_history = decode_u64_list(upload_json.as_deref());
        Ok(Some(PersistedDownloadTelemetry {
            elapsed_seconds: elapsed.unwrap_or(0).max(0) as u64,
            peak_speed_bps: peak.unwrap_or(0).max(0) as u64,
            speed_history,
            upload_history,
            uploaded_bytes: uploaded.unwrap_or(0).max(0) as u64,
        }))
    }

    /// Bulk-loads `completed_at` and persisted telemetry snapshots for all downloads in one query.
    pub fn list_all_downloads_meta(
        &self,
    ) -> std::result::Result<
        std::collections::HashMap<
            Uuid,
            (Option<DateTime<Utc>>, Option<PersistedDownloadTelemetry>),
        >,
        StoreError,
    > {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, completed_at, elapsed_seconds, peak_speed_bps, speed_history_json, upload_history_json, uploaded_bytes FROM downloads",
        )?;
        let decode_u64_list = |raw: Option<&str>| -> Vec<u64> {
            raw.unwrap_or("")
                .trim_matches(|c| c == '[' || c == ']' || c == ' ')
                .split(',')
                .filter_map(|s| s.trim().parse::<u64>().ok())
                .collect()
        };
        let mut map = std::collections::HashMap::new();
        let rows = stmt.query_map([], |row| {
            let id_str: String = row.get(0)?;
            let completed_raw: Option<String> = row.get(1)?;
            let elapsed: Option<i64> = row.get(2)?;
            let peak: Option<i64> = row.get(3)?;
            let speed_json: Option<String> = row.get(4)?;
            let upload_json: Option<String> = row.get(5)?;
            let uploaded: Option<i64> = row.get(6)?;
            Ok((
                id_str,
                completed_raw,
                elapsed,
                peak,
                speed_json,
                upload_json,
                uploaded,
            ))
        })?;
        for item in rows.flatten() {
            let Ok(id) = Uuid::parse_str(&item.0) else {
                continue;
            };
            let completed_at = item
                .1
                .as_deref()
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.with_timezone(&Utc));
            let telem = if item.2.is_some()
                || item.3.is_some()
                || item.4.is_some()
                || item.5.is_some()
                || item.6.is_some()
            {
                Some(PersistedDownloadTelemetry {
                    elapsed_seconds: item.2.unwrap_or(0).max(0) as u64,
                    peak_speed_bps: item.3.unwrap_or(0).max(0) as u64,
                    speed_history: decode_u64_list(item.4.as_deref()),
                    upload_history: decode_u64_list(item.5.as_deref()),
                    uploaded_bytes: item.6.unwrap_or(0).max(0) as u64,
                })
            } else {
                None
            };
            map.insert(id, (completed_at, telem));
        }
        Ok(map)
    }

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
        let rows = stmt.query_map([], |row| {
            let id_str: String = row.get(0)?;
            let id = Uuid::parse_str(&id_str).unwrap_or_default();
            let state_str: String = row.get(6)?;
            let state = match state_str.to_lowercase().as_str() {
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
            };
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
                state,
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
        })?;

        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn delete_download(&self, id: Uuid) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "DELETE FROM segments WHERE download_id = ?1",
            params![id.to_string()],
        )?;
        conn.execute(
            "DELETE FROM downloads WHERE id = ?1",
            params![id.to_string()],
        )?;
        Ok(())
    }

    pub fn add_to_history(
        &self,
        record: &DownloadRecord,
        completed_at: DateTime<Utc>,
    ) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute(
            r#"
            INSERT OR REPLACE INTO history (
                id, url, filename, save_dir, category, size_total, size_done,
                state, created_at, completed_at, error_msg
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
            "#,
            params![
                record.id.to_string(),
                record.url,
                record.filename,
                record.save_dir,
                record.category,
                record.size_total,
                record.size_done,
                format!("{:?}", record.state).to_lowercase(),
                record.created_at.to_rfc3339(),
                completed_at.to_rfc3339(),
                record.error_msg,
            ],
        )?;
        Ok(())
    }

    pub fn list_history(
        &self,
        limit: Option<usize>,
        query: Option<&str>,
    ) -> std::result::Result<Vec<HistoryRecord>, StoreError> {
        let conn = self.lock_conn()?;
        let limit_val = limit.unwrap_or(200);
        let q_pattern = query.map(|q| {
            let escaped = q
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            format!("%{}%", escaped)
        });

        let mut stmt = if q_pattern.is_some() {
            conn.prepare(
                r#"
                SELECT id, url, filename, save_dir, category, size_total, size_done,
                       state, created_at, completed_at, error_msg
                FROM history
                WHERE filename LIKE ?1 ESCAPE '\' OR url LIKE ?1 ESCAPE '\'
                ORDER BY completed_at DESC
                LIMIT ?2
                "#,
            )?
        } else {
            conn.prepare(
                r#"
                SELECT id, url, filename, save_dir, category, size_total, size_done,
                       state, created_at, completed_at, error_msg
                FROM history
                ORDER BY completed_at DESC
                LIMIT ?1
                "#,
            )?
        };

        let map_row = |row: &rusqlite::Row| {
            let id_str: String = row.get(0)?;
            let id = Uuid::parse_str(&id_str).unwrap_or_default();
            let created_at_str: String = row.get(8)?;
            let completed_at_str: String = row.get(9)?;
            let created_at = DateTime::parse_from_rfc3339(&created_at_str)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            let completed_at = DateTime::parse_from_rfc3339(&completed_at_str)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());

            Ok(HistoryRecord {
                id,
                url: row.get(1)?,
                filename: row.get(2)?,
                save_dir: row.get(3)?,
                category: row.get(4)?,
                size_total: row.get(5)?,
                size_done: row.get(6)?,
                state: row.get(7)?,
                created_at,
                completed_at,
                error_msg: row.get(10)?,
            })
        };

        let mut list = Vec::new();
        if let Some(ref pat) = q_pattern {
            let rows = stmt.query_map(params![pat, limit_val], map_row)?;
            for r in rows {
                list.push(r?);
            }
        } else {
            let rows = stmt.query_map(params![limit_val], map_row)?;
            for r in rows {
                list.push(r?);
            }
        }
        Ok(list)
    }

    pub fn clear_history(&self) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute("DELETE FROM history", [])?;
        Ok(())
    }

    pub fn export_history_csv(&self) -> std::result::Result<String, StoreError> {
        let items = self.list_history(Some(10000), None)?;
        let mut csv = String::from(
            "id,filename,category,state,size_done,size_total,created_at,completed_at,url\n",
        );
        for h in items {
            let line = format!(
                "\"{}\",\"{}\",\"{}\",\"{}\",{},{},\"{}\",\"{}\",\"{}\"\n",
                h.id,
                h.filename.replace('"', "\"\""),
                h.category.replace('"', "\"\""),
                h.state,
                h.size_done,
                h.size_total.unwrap_or(0),
                h.created_at.to_rfc3339(),
                h.completed_at.to_rfc3339(),
                h.url.replace('"', "\"\""),
            );
            csv.push_str(&line);
        }
        Ok(csv)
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
            if !filename.is_empty() && d.filename.eq_ignore_ascii_case(filename) {
                if effective_size.is_none_or(|s| d.size_total == Some(s)) {
                    return Ok(Some(d));
                }
            }
        }
        Ok(None)
    }

    pub fn list_queues(&self) -> std::result::Result<Vec<QueueRecord>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            r#"
            SELECT id, name, max_concurrent, speed_limit_bytes_per_sec,
                   schedule_start, schedule_stop, schedule_days, post_action
            FROM queues
            ORDER BY id ASC
            "#,
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(QueueRecord {
                id: row.get(0)?,
                name: row.get(1)?,
                max_concurrent: row.get::<_, i64>(2)? as u32,
                speed_limit_bytes_per_sec: row.get::<_, Option<i64>>(3)?.map(|v| v as u64),
                schedule_start: row.get(4)?,
                schedule_stop: row.get(5)?,
                schedule_days: row.get(6)?,
                post_action: row.get(7)?,
            })
        })?;

        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn upsert_queue(&self, q: &QueueRecord) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute(
            r#"
            INSERT INTO queues (
                id, name, max_concurrent, speed_limit_bytes_per_sec,
                schedule_start, schedule_stop, schedule_days, post_action
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                max_concurrent = excluded.max_concurrent,
                speed_limit_bytes_per_sec = excluded.speed_limit_bytes_per_sec,
                schedule_start = excluded.schedule_start,
                schedule_stop = excluded.schedule_stop,
                schedule_days = excluded.schedule_days,
                post_action = excluded.post_action
            "#,
            params![
                q.id,
                q.name,
                q.max_concurrent as i64,
                q.speed_limit_bytes_per_sec.map(|v| v as i64),
                q.schedule_start,
                q.schedule_stop,
                q.schedule_days,
                q.post_action,
            ],
        )?;
        Ok(())
    }

    pub fn delete_queue(&self, queue_id: &str) -> std::result::Result<(), StoreError> {
        if queue_id == "default" {
            return Err(StoreError::NotFound("Cannot delete default queue".into()));
        }
        let conn = self.lock_conn()?;
        conn.execute("DELETE FROM queues WHERE id = ?1", params![queue_id])?;
        Ok(())
    }

    pub fn checkpoint(&self) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE); PRAGMA optimize;");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_store_creation_and_migration() {
        let store = Store::open_in_memory().expect("failed to open in memory store");
        let id = Uuid::new_v4();
        let record = DownloadRecord {
            id,
            url: "https://example.com/file.iso".into(),
            final_url: None,
            filename: "file.iso".into(),
            save_dir: "C:\\Downloads".into(),
            category: "Programs".into(),
            state: DownloadState::Created,
            size_total: Some(1048576),
            size_done: 0,
            resumable: true,
            etag: Some("\"etag123\"".into()),
            last_modified: None,
            content_type: Some("application/octet-stream".into()),
            referer: None,
            user_agent: None,
            connections: 8,
            created_at: Utc::now(),
            error_msg: None,
        };

        store
            .insert_download(&record)
            .expect("insert download failed");
        store
            .update_download_state(id, DownloadState::Downloading, None)
            .expect("state update failed");

        // History test
        store
            .add_to_history(&record, Utc::now())
            .expect("add history failed");
        let hist = store.list_history(None, None).expect("list history failed");
        assert_eq!(hist.len(), 1);
        assert_eq!(hist[0].filename, "file.iso");

        let csv = store.export_history_csv().expect("export csv failed");
        assert!(csv.contains("file.iso"));

        // Queue test
        let queues = store.list_queues().expect("list queues failed");
        assert!(queues.iter().any(|q| q.id == "default"));

        let custom_q = QueueRecord {
            id: "work".into(),
            name: "Work Queue".into(),
            max_concurrent: 2,
            speed_limit_bytes_per_sec: Some(2_000_000),
            schedule_start: Some("09:00".into()),
            schedule_stop: Some("18:00".into()),
            schedule_days: Some("Mon,Tue,Wed,Thu,Fri".into()),
            post_action: "none".into(),
        };
        store.upsert_queue(&custom_q).expect("upsert queue failed");
        let updated_queues = store.list_queues().expect("list queues failed");
        assert_eq!(updated_queues.len(), 2);

        // Encrypted cookies test
        store
            .save_encrypted_cookies(id, b"encrypted_blob")
            .expect("save cookies failed");
        let loaded_blob = store.get_encrypted_cookies(id).expect("get cookies failed");
        assert_eq!(loaded_blob, Some(b"encrypted_blob".to_vec()));
        store
            .purge_encrypted_cookies(id)
            .expect("purge cookies failed");
        assert_eq!(
            store.get_encrypted_cookies(id).expect("get cookies failed"),
            None
        );

        // Duplicate test
        let dup = store
            .find_duplicate("https://example.com/file.iso", "other.iso", None)
            .expect("find dup failed");
        assert!(dup.is_some());
    }

    #[test]
    fn test_list_history_escapes_like_wildcards() {
        let store = Store::open_in_memory().expect("failed to open in memory store");
        let make_rec = |name: &str| DownloadRecord {
            id: Uuid::new_v4(),
            url: format!("https://example.com/{}", name),
            final_url: None,
            filename: name.into(),
            save_dir: "C:\\Downloads".into(),
            category: "Programs".into(),
            state: DownloadState::Completed,
            size_total: Some(100),
            size_done: 100,
            resumable: true,
            etag: None,
            last_modified: None,
            content_type: None,
            referer: None,
            user_agent: None,
            connections: 1,
            created_at: Utc::now(),
            error_msg: None,
        };

        store
            .add_to_history(&make_rec("100%_real.zip"), Utc::now())
            .unwrap();
        store
            .add_to_history(&make_rec("1000xreal.zip"), Utc::now())
            .unwrap();

        let matched = store.list_history(None, Some("100%_")).unwrap();
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].filename, "100%_real.zip");
    }

    #[test]
    fn test_pause_stale_downloading_tasks_and_validators() {
        let store = Store::open_in_memory().expect("failed to open in memory store");
        let make_rec = |state: DownloadState, etag: Option<&str>| DownloadRecord {
            id: Uuid::new_v4(),
            url: "https://example.com/file.bin".into(),
            final_url: None,
            filename: "file.bin".into(),
            save_dir: "C:\\Downloads".into(),
            category: "General".into(),
            state,
            size_total: Some(1024),
            size_done: 256,
            resumable: true,
            etag: etag.map(str::to_string),
            last_modified: None,
            content_type: None,
            referer: None,
            user_agent: None,
            connections: 4,
            created_at: Utc::now(),
            error_msg: None,
        };

        let dl1 = make_rec(DownloadState::Downloading, Some("\"e1\""));
        let dl2 = make_rec(DownloadState::Downloading, None);
        let dl_done = make_rec(DownloadState::Completed, Some("\"e2\""));
        store.insert_download(&dl1).unwrap();
        store.insert_download(&dl2).unwrap();
        store.insert_download(&dl_done).unwrap();

        let paused_count = store.pause_stale_downloading_tasks().unwrap();
        assert_eq!(paused_count, 2);

        let all = store.list_all_downloads().unwrap();
        for rec in &all {
            if rec.id == dl1.id || rec.id == dl2.id {
                assert_eq!(rec.state, DownloadState::Paused);
                assert_eq!(
                    rec.error_msg.as_deref(),
                    Some("Interrupted (power/app closed) — ready to resume")
                );
            } else if rec.id == dl_done.id {
                assert_eq!(rec.state, DownloadState::Completed);
                assert_eq!(rec.error_msg, None);
            }
        }

        // Validator update and segment deletion
        store
            .save_segment_positions(&[SegmentRecord {
                download_id: dl1.id,
                idx: 0,
                start: 0,
                end: 1023,
                pos: 256,
                state: "paused".into(),
                retries: 0,
            }])
            .unwrap();
        assert_eq!(store.get_segments(dl1.id).unwrap().len(), 1);

        store
            .update_download_validators(
                dl1.id,
                Some("\"e1-new\""),
                Some("Wed, 21 Oct 2015 07:28:00 GMT"),
                Some(2048),
            )
            .unwrap();
        let updated = store
            .list_all_downloads()
            .unwrap()
            .into_iter()
            .find(|r| r.id == dl1.id)
            .unwrap();
        assert_eq!(updated.etag.as_deref(), Some("\"e1-new\""));
        assert_eq!(
            updated.last_modified.as_deref(),
            Some("Wed, 21 Oct 2015 07:28:00 GMT")
        );
        assert_eq!(updated.size_total, Some(2048));

        store.delete_segments(dl1.id).unwrap();
        assert!(store.get_segments(dl1.id).unwrap().is_empty());
    }

    #[test]
    fn test_save_segment_positions_updates_bounds_and_prunes_stale_indices() {
        let store = Store::open_in_memory().expect("failed to open in memory store");
        let id = Uuid::new_v4();
        let record = DownloadRecord {
            id,
            url: "https://example.com/archive.bin".into(),
            final_url: None,
            filename: "archive.bin".into(),
            save_dir: "C:\\Downloads".into(),
            category: "General".into(),
            state: DownloadState::Downloading,
            size_total: Some(1000),
            size_done: 0,
            resumable: true,
            etag: None,
            last_modified: None,
            content_type: None,
            referer: None,
            user_agent: None,
            connections: 3,
            created_at: Utc::now(),
            error_msg: None,
        };
        store.insert_download(&record).unwrap();

        // Initial 3 segments
        store
            .save_segment_positions(&[
                SegmentRecord {
                    download_id: id,
                    idx: 0,
                    start: 0,
                    end: 299,
                    pos: 100,
                    state: "downloading".into(),
                    retries: 0,
                },
                SegmentRecord {
                    download_id: id,
                    idx: 1,
                    start: 300,
                    end: 599,
                    pos: 400,
                    state: "downloading".into(),
                    retries: 1,
                },
                SegmentRecord {
                    download_id: id,
                    idx: 2,
                    start: 600,
                    end: 999,
                    pos: 700,
                    state: "downloading".into(),
                    retries: 0,
                },
            ])
            .unwrap();

        // Consolidated into 2 segments with updated start/end/pos
        store
            .save_segment_positions(&[
                SegmentRecord {
                    download_id: id,
                    idx: 0,
                    start: 0,
                    end: 499,
                    pos: 500,
                    state: "completed".into(),
                    retries: 0,
                },
                SegmentRecord {
                    download_id: id,
                    idx: 1,
                    start: 500,
                    end: 999,
                    pos: 750,
                    state: "paused".into(),
                    retries: 2,
                },
            ])
            .unwrap();

        let segs = store.get_segments(id).unwrap();
        assert_eq!(segs.len(), 2);
        assert_eq!((segs[0].start, segs[0].end, segs[0].pos), (0, 499, 500));
        assert_eq!(
            (segs[1].start, segs[1].end, segs[1].pos, segs[1].retries),
            (500, 999, 750, 2)
        );
    }

    #[test]
    fn test_completed_at_and_telemetry_snapshot_persist_across_reopen() {
        let temp_dir =
            std::env::temp_dir().join(format!("edm_db_telem_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("test.db");
        let id = Uuid::new_v4();

        let first_completed_at = {
            let store = Store::open(&db_path).unwrap();
            let rec = DownloadRecord {
                id,
                url: "https://example.com/file.bin".into(),
                final_url: None,
                filename: "file.bin".into(),
                save_dir: "C:\\Downloads".into(),
                category: "General".into(),
                state: DownloadState::Downloading,
                size_total: Some(2048),
                size_done: 1024,
                resumable: true,
                etag: None,
                last_modified: None,
                content_type: None,
                referer: None,
                user_agent: None,
                connections: 4,
                created_at: Utc::now(),
                error_msg: None,
            };
            store.insert_download(&rec).unwrap();
            assert!(store.get_completed_at(id).unwrap().is_none());

            let snap = PersistedDownloadTelemetry {
                elapsed_seconds: 42,
                peak_speed_bps: 15_000_000,
                speed_history: vec![5_000_000, 12_000_000, 15_000_000],
                upload_history: vec![0, 100, 50],
                uploaded_bytes: 150,
            };
            store.set_download_telemetry_snapshot(id, &snap).unwrap();
            store
                .update_download_state(id, DownloadState::Completed, None)
                .unwrap();
            let ts1 = store.get_completed_at(id).unwrap().expect("completed_at set");

            std::thread::sleep(std::time::Duration::from_millis(20));
            store
                .update_download_state(id, DownloadState::Completed, None)
                .unwrap();
            let ts2 = store.get_completed_at(id).unwrap().unwrap();
            assert_eq!(ts1, ts2, "completed_at must not drift on repeated updates");
            ts1
        };

        // Reopen database from disk to verify persistence across app restart.
        let reopened = Store::open(&db_path).unwrap();
        assert_eq!(reopened.get_completed_at(id).unwrap(), Some(first_completed_at));
        let loaded = reopened
            .get_download_telemetry_snapshot(id)
            .unwrap()
            .expect("snapshot persisted");
        assert_eq!(loaded.elapsed_seconds, 42);
        assert_eq!(loaded.peak_speed_bps, 15_000_000);
        assert_eq!(loaded.speed_history, vec![5_000_000, 12_000_000, 15_000_000]);
        assert_eq!(loaded.upload_history, vec![0, 100, 50]);
        assert_eq!(loaded.uploaded_bytes, 150);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
