use chrono::{DateTime, Utc};
use edm_ipc::DownloadState;
use rusqlite::Connection;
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

const SCHEMA_VERSION: i64 = 1;

impl Store {
    pub fn open<P: AsRef<Path>>(path: P) -> std::result::Result<Self, StoreError> {
        let db_path = path.as_ref();
        let existed_non_empty = std::fs::metadata(db_path)
            .map(|m| m.is_file() && m.len() > 0)
            .unwrap_or(false);
        let conn = Connection::open(db_path)?;
        conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA busy_timeout = 5000;
            PRAGMA foreign_keys = ON;
            PRAGMA cache_size = -2048;
            PRAGMA temp_store = MEMORY;
            PRAGMA mmap_size = 0;
            PRAGMA wal_autocheckpoint = 1000;
            "#,
        )?;

        let current_ver: i64 = conn.query_row("PRAGMA user_version;", [], |r| r.get(0))?;
        if existed_non_empty && current_ver < SCHEMA_VERSION {
            let backup_path = db_path.with_extension(format!("pre-v{}.bak", SCHEMA_VERSION));
            if !backup_path.exists() {
                if let Err(e) = std::fs::copy(db_path, &backup_path) {
                    eprintln!(
                        "[edm-store] Failed to snapshot database {:?} before migration: {}",
                        db_path, e
                    );
                }
            }
        }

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

    pub(crate) fn lock_conn(&self) -> std::result::Result<MutexGuard<'_, Connection>, StoreError> {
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
            match conn.execute(stmt, []) {
                Ok(_) => {}
                Err(rusqlite::Error::SqliteFailure(_, Some(ref msg)))
                    if msg.contains("duplicate column name") => {}
                Err(e) => return Err(e.into()),
            }
        }
        conn.execute_batch(&format!("PRAGMA user_version = {};", SCHEMA_VERSION))?;
        Ok(())
    }

    pub fn checkpoint(&self) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute_batch(
            "PRAGMA wal_checkpoint(PASSIVE); PRAGMA optimize; PRAGMA shrink_memory;",
        )?;
        Ok(())
    }

    /// Eagerly releases unpinned SQLite page-cache memory back to the OS.
    pub fn shrink_memory(&self) -> std::result::Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute_batch("PRAGMA shrink_memory;")?;
        Ok(())
    }
}

mod downloads;
mod history_and_queues;
mod meta;

#[cfg(test)]
mod tests;
