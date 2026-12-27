use chrono::{DateTime, Utc};
use rusqlite::params;
use uuid::Uuid;

use super::{DownloadRecord, HistoryRecord, QueueRecord, Store, StoreError};

impl Store {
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
        // Guard against spreadsheet formula injection (CWE-1236).
        let csv_cell = |raw: &str| -> String {
            let escaped = raw.replace('"', "\"\"");
            if escaped.starts_with(['=', '+', '-', '@', '\t', '\r']) {
                format!("'{}", escaped)
            } else {
                escaped
            }
        };
        for h in items {
            let line = format!(
                "\"{}\",\"{}\",\"{}\",\"{}\",{},{},\"{}\",\"{}\",\"{}\"\n",
                h.id,
                csv_cell(&h.filename),
                csv_cell(&h.category),
                h.state,
                h.size_done,
                h.size_total.unwrap_or(0),
                h.created_at.to_rfc3339(),
                h.completed_at.to_rfc3339(),
                csv_cell(&h.url),
            );
            csv.push_str(&line);
        }
        Ok(csv)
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

}
