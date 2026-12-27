use super::ChecksumResult;
use chrono::{DateTime, Datelike, Local};
use edm_store::QueueRecord;
use std::path::Path;

pub fn verify_file_checksum(
    file_path: &Path,
    expected_hash: &str,
    algo: &str,
) -> Result<ChecksumResult, String> {
    if !file_path.exists() {
        return Err("Target file does not exist".into());
    }

    let mut file = std::fs::File::open(file_path).map_err(|e| e.to_string())?;
    let algo_lower = algo.to_lowercase();

    let actual_hash = match algo_lower.as_str() {
        "sha256" | "sha-256" => {
            use sha2::{Digest, Sha256};
            let mut hasher = Sha256::new();
            std::io::copy(&mut file, &mut hasher).map_err(|e| e.to_string())?;
            hex::encode(hasher.finalize())
        }
        "sha1" | "sha-1" => {
            use sha1::{Digest, Sha1};
            let mut hasher = Sha1::new();
            std::io::copy(&mut file, &mut hasher).map_err(|e| e.to_string())?;
            hex::encode(hasher.finalize())
        }
        "md5" => {
            use md5::{Digest, Md5};
            let mut hasher = Md5::new();
            std::io::copy(&mut file, &mut hasher).map_err(|e| e.to_string())?;
            hex::encode(hasher.finalize())
        }
        _ => return Err(format!("Unsupported checksum algorithm: {}", algo)),
    };

    let cleaned_expected = expected_hash.trim().to_lowercase();
    let verified = actual_hash.eq_ignore_ascii_case(&cleaned_expected);

    Ok(ChecksumResult {
        verified,
        actual_hash,
        algo: algo_lower,
    })
}

/// Checks whether the current time falls inside a queue schedule window
#[allow(dead_code)]
pub fn is_queue_active_at_time(queue: &QueueRecord, now: DateTime<Local>) -> bool {
    let days_match = if let Some(ref days) = queue.schedule_days {
        let current_day = match now.weekday() {
            chrono::Weekday::Mon => "Mon",
            chrono::Weekday::Tue => "Tue",
            chrono::Weekday::Wed => "Wed",
            chrono::Weekday::Thu => "Thu",
            chrono::Weekday::Fri => "Fri",
            chrono::Weekday::Sat => "Sat",
            chrono::Weekday::Sun => "Sun",
        };
        days.contains(current_day)
    } else {
        true
    };

    if !days_match {
        return false;
    }

    if let (Some(ref start_str), Some(ref stop_str)) = (&queue.schedule_start, &queue.schedule_stop)
    {
        if let (Ok(start_time), Ok(stop_time)) = (
            chrono::NaiveTime::parse_from_str(start_str, "%H:%M"),
            chrono::NaiveTime::parse_from_str(stop_str, "%H:%M"),
        ) {
            let current_time = now.time();
            if start_time <= stop_time {
                // Same day window, e.g. 09:00 - 18:00
                current_time >= start_time && current_time <= stop_time
            } else {
                // Cross-midnight window, e.g. 22:00 - 06:00
                current_time >= start_time || current_time <= stop_time
            }
        } else {
            true
        }
    } else {
        true
    }
}

