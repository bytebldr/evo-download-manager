use chrono::{DateTime, Utc};
use rusqlite::params;
use uuid::Uuid;

use super::{PersistedDownloadTelemetry, Store, StoreError};

impl Store {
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
    #[allow(clippy::type_complexity)]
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

}
