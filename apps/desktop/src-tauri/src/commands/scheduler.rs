use chrono::Local;
use edm_core::scheduler::ScheduleWindow;
use serde::{Deserialize, Serialize};
use tauri::{command, State};

use crate::state::AppState;

const SCHEDULER_SETTING_KEY: &str = "edm_queues";

fn default_post_action() -> String {
    "none".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledQueue {
    pub id: String,
    pub name: String,
    pub max_concurrent: u32,
    pub max_speed_bps: Option<u64>,
    #[serde(default)]
    pub task_ids: Vec<String>,
    pub enabled: bool,
    #[serde(default)]
    pub schedule: ScheduleWindow,
    #[serde(default = "default_post_action")]
    pub post_action: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueScheduleEvaluation {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub within_window: bool,
    pub active_allowed: bool,
    pub max_concurrent: u32,
    pub max_speed_bps: Option<u64>,
}

pub(crate) fn load_queues(state: &AppState) -> Result<Vec<ScheduledQueue>, String> {
    load_queues_from_store(&state.store)
}

pub(crate) fn load_queues_from_store(
    store: &edm_store::Store,
) -> Result<Vec<ScheduledQueue>, String> {
    match store.get_setting(SCHEDULER_SETTING_KEY) {
        Ok(Some(raw)) if !raw.trim().is_empty() => {
            serde_json::from_str::<Vec<ScheduledQueue>>(&raw).map_err(|e| e.to_string())
        }
        Ok(_) => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    }
}

pub(crate) fn persist_queues(state: &AppState, queues: &[ScheduledQueue]) -> Result<(), String> {
    let json = serde_json::to_string(queues).map_err(|e| e.to_string())?;
    state
        .store
        .set_setting(SCHEDULER_SETTING_KEY, &json)
        .map_err(|e| e.to_string())?;
    // Keep SQLite `queues` table synchronized so legacy `get_queues` never drifts from `edm_queues`.
    for q in queues {
        let days = if q.schedule.days_of_week.is_empty() {
            None
        } else {
            Some(
                q.schedule
                    .days_of_week
                    .iter()
                    .filter_map(|d| match d {
                        0 => Some("Sun"),
                        1 => Some("Mon"),
                        2 => Some("Tue"),
                        3 => Some("Wed"),
                        4 => Some("Thu"),
                        5 => Some("Fri"),
                        6 => Some("Sat"),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join(","),
            )
        };
        let rec = edm_store::QueueRecord {
            id: q.id.clone(),
            name: q.name.clone(),
            max_concurrent: q.max_concurrent.max(1),
            speed_limit_bytes_per_sec: q.max_speed_bps,
            schedule_start: q.schedule.enabled.then(|| q.schedule.start_hhmm.clone()),
            schedule_stop: q.schedule.enabled.then(|| q.schedule.end_hhmm.clone()),
            schedule_days: days,
            post_action: if q.post_action.trim().is_empty() {
                "none".to_string()
            } else {
                q.post_action.trim().to_string()
            },
        };
        if let Err(e) = state.store.upsert_queue(&rec) {
            tracing::warn!(
                "Failed to mirror queue '{}' into SQLite queues table: {}",
                q.id,
                e
            );
        }
    }
    Ok(())
}

pub(crate) fn assign_task_to_queue(
    state: &AppState,
    queue_id: &str,
    task_id: &str,
) -> Result<(), String> {
    let trimmed_q = queue_id.trim();
    if trimmed_q.is_empty() {
        return Ok(());
    }
    let mut queues = load_queues(state)?;
    let Some(q) = queues.iter_mut().find(|q| q.id == trimmed_q) else {
        return Err(format!("Queue '{}' not found", trimmed_q));
    };
    if !q.task_ids.iter().any(|id| id == task_id) {
        q.task_ids.push(task_id.to_string());
    }
    persist_queues(state, &queues)
}

#[command]
pub fn list_queues(state: State<'_, AppState>) -> Result<Vec<ScheduledQueue>, String> {
    load_queues(&state)
}

#[command]
pub fn save_queue(
    state: State<'_, AppState>,
    mut queue: ScheduledQueue,
) -> Result<Vec<ScheduledQueue>, String> {
    queue.max_concurrent = queue.max_concurrent.max(1);
    if queue.post_action.trim().is_empty() {
        queue.post_action = "none".to_string();
    }
    let mut queues = load_queues(&state)?;
    if let Some(existing) = queues.iter_mut().find(|q| q.id == queue.id) {
        *existing = queue;
    } else {
        queues.push(queue);
    }
    persist_queues(&state, &queues)?;
    Ok(queues)
}

#[command]
pub fn delete_queue(
    state: State<'_, AppState>,
    queue_id: String,
) -> Result<Vec<ScheduledQueue>, String> {
    let mut queues = load_queues(&state)?;
    queues.retain(|q| q.id != queue_id);
    persist_queues(&state, &queues)?;
    if queue_id != "default" {
        if let Err(e) = state.store.delete_queue(&queue_id) {
            tracing::warn!(
                "Failed to delete queue '{}' from SQLite queues table: {}",
                queue_id,
                e
            );
        }
    }
    Ok(queues)
}

#[command]
pub fn evaluate_queue_schedules(
    state: State<'_, AppState>,
) -> Result<Vec<QueueScheduleEvaluation>, String> {
    let queues = load_queues(&state)?;
    let now = Local::now();
    Ok(queues
        .into_iter()
        .map(|q| {
            let within_window = q.schedule.is_within_window(now);
            QueueScheduleEvaluation {
                id: q.id,
                name: q.name,
                enabled: q.enabled,
                within_window,
                active_allowed: q.enabled && within_window,
                max_concurrent: q.max_concurrent,
                max_speed_bps: q.max_speed_bps,
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scheduled_queue_preserves_post_action_and_defaults_to_none() {
        let with_action = serde_json::json!({
            "id": "nightly",
            "name": "Nightly",
            "maxConcurrent": 2,
            "maxSpeedBps": 100000,
            "taskIds": ["t1"],
            "enabled": true,
            "schedule": { "enabled": false, "startHhmm": "00:00", "endHhmm": "23:59", "daysOfWeek": [] },
            "postAction": "hibernate"
        });
        let q1: ScheduledQueue = serde_json::from_value(with_action).unwrap();
        assert_eq!(q1.post_action, "hibernate");
        assert_eq!(
            serde_json::to_value(&q1).unwrap()["postAction"],
            "hibernate"
        );

        let without_action = serde_json::json!({
            "id": "default",
            "name": "Default",
            "maxConcurrent": 3,
            "maxSpeedBps": null,
            "enabled": true
        });
        let q2: ScheduledQueue = serde_json::from_value(without_action).unwrap();
        assert_eq!(q2.post_action, "none");
    }
}
