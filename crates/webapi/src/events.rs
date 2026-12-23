//! Community events: the website side of the captain draft.
//!
//! The control server owns every event (who signed up, who was picked, which
//! maps). This module relays the player's actions to it, enriches what it
//! answers with things only the website knows — names, ratings, translated
//! labels — and fans one poll out to every open browser tab as server-sent
//! events. Nothing here is a second source of truth: authorization is the
//! control server's, and the game database is only ever read.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use sqlx::Row;
use sqlx::sqlite::SqlitePool;
use tokio::sync::broadcast;

use crate::AppState;
use crate::error::AppError;
use crate::mmr;
use crate::settings::{self, SettingsError};

/// Dome VR: a practice arena, never offered for events.
pub const EXCLUDED_GAMEPLAY_TYPE: i64 = 1542;

/// Class bits in a signup mask, in the order the site displays classes
/// (`mmr::CLASSES`): bit 0 Assault, 1 Medic, 2 Recon, 3 Robotic.
const CLASS_PROFILE_IDS: [i64; 4] = [680, 567, 681, 679];

const POLL_EVERY: Duration = Duration::from_secs(1);

/// One shared poller per watched event, however many tabs are open.
#[derive(Default)]
pub struct EventHub {
    channels: Mutex<HashMap<String, broadcast::Sender<String>>>,
}

impl EventHub {
    /// Subscribe to an event's updates, starting its poller if none is running.
    pub fn subscribe(&self, state: &Arc<AppState>, token: &str) -> broadcast::Receiver<String> {
        let mut channels = self.channels.lock().expect("event hub lock");
        if let Some(tx) = channels.get(token)
            && tx.receiver_count() > 0
        {
            return tx.subscribe();
        }
        let (tx, rx) = broadcast::channel(16);
        channels.insert(token.to_string(), tx.clone());
        tokio::spawn(poll(Arc::clone(state), token.to_string(), tx));
        rx
    }

    /// True when `mine` (a poller's own channel) has no viewers left or was
    /// already replaced; a newer channel under the same token is left alone.
    fn forget_if_idle(&self, token: &str, mine: &broadcast::Sender<String>) -> bool {
        let mut channels = self.channels.lock().expect("event hub lock");
        match channels.get(token) {
            Some(tx) if tx.same_channel(mine) => {
                if tx.receiver_count() == 0 {
                    channels.remove(token);
                    true
                } else {
                    false
                }
            }
            _ => mine.receiver_count() == 0,
        }
    }
}

async fn poll(state: Arc<AppState>, token: String, tx: broadcast::Sender<String>) {
    let mut stopping = state.shutdown.subscribe();
    let mut rev: i64 = -1;
    loop {
        tokio::select! {
            _ = stopping.recv() => break,
            () = tokio::time::sleep(POLL_EVERY) => {}
        }
        if tx.receiver_count() == 0 && state.events_hub.forget_if_idle(&token, &tx) {
            break;
        }
        // An unreachable control server just means "try again next second".
        if let Ok(Some(snapshot)) = fetch(&state, &token, rev).await {
            rev = snapshot["rev"].as_i64().unwrap_or(rev);
            let _ = tx.send(snapshot.to_string());
        }
    }
}

fn endpoint(state: &AppState) -> Option<(&str, &str)> {
    match (
        state.cfg.control_api_url.as_deref(),
        state.cfg.control_api_token.as_deref(),
    ) {
        (Some(url), Some(token)) if !url.is_empty() && !token.is_empty() => Some((url, token)),
        _ => None,
    }
}

/// One call to the control server: its status and JSON, or "not available".
pub async fn control(state: &AppState, path: &str, body: &Value) -> Result<(u16, Value), AppError> {
    let Some((url, token)) = endpoint(state) else {
        return Err(AppError::Unavailable("events".to_string()));
    };
    settings::call(url, token, path, body)
        .await
        .map_err(|err| match err {
            SettingsError::NotConfigured | SettingsError::Unreachable | SettingsError::Rejected => {
                AppError::Unavailable("events".to_string())
            }
        })
}

/// The enriched snapshot, or `None` when it has not changed since `since`.
pub async fn fetch(state: &AppState, token: &str, since: i64) -> Result<Option<Value>, AppError> {
    let (status, body) = control(
        state,
        "/event/get",
        &json!({ "token": token, "since": since }),
    )
    .await?;
    match status {
        200 if body["unchanged"] == json!(true) => Ok(None),
        200 => Ok(Some(enrich(state, body).await)),
        404 => Err(AppError::NotFound("event".to_string())),
        _ => Err(AppError::Unavailable("events".to_string())),
    }
}

/// Class bit → engine class name used by the rating tables.
fn class_name(bit: usize) -> &'static str {
    mmr::CLASSES[bit]
}

async fn translate(live: &SqlitePool, msg_id: i64) -> Option<String> {
    sqlx::query_scalar::<_, Option<String>>(
        "SELECT message FROM asm_data_set_msg_translations WHERE msg_id = ?",
    )
    .bind(msg_id)
    .fetch_optional(live)
    .await
    .ok()
    .flatten()
    .flatten()
}

/// Add names, ratings and labels to a control-server snapshot.
pub async fn enrich(state: &AppState, mut snap: Value) -> Value {
    // Names, ratings and labels are read-mostly: use the snapshot, not the file
    // the game server writes. Live event state itself comes from the control server.
    let Some(live_pool) = state.stats_pool().await else {
        return snap;
    };
    let live = &live_pool;

    let mut team_mmr = [0.0_f64; 2];
    if let Some(players) = snap["players"].as_array_mut() {
        for player in players.iter_mut() {
            let user_id = player["user_id"].as_i64().unwrap_or(0);
            let username: Option<String> =
                sqlx::query_scalar("SELECT username FROM ga_users WHERE id = ?")
                    .bind(user_id)
                    .fetch_optional(live)
                    .await
                    .ok()
                    .flatten();
            player["username"] = json!(username.unwrap_or_else(|| format!("Agent {user_id}")));

            let ratings = mmr::latest_for_user(live, user_id).await;
            let rating_of = |name: &str| {
                ratings
                    .iter()
                    .find(|r| r.class_name == name)
                    .map_or(mmr::STARTING_RATING, |r| r.mmr)
            };
            let mut by_class = serde_json::Map::new();
            for (bit, _) in CLASS_PROFILE_IDS.iter().enumerate() {
                by_class.insert(
                    class_name(bit).to_string(),
                    json!(mmr::round1(rating_of(class_name(bit)))),
                );
            }
            player["mmr"] = Value::Object(by_class);

            // The class they were assigned, else the one they are on now, else
            // the best of the ones they ticked.
            let assigned = player["assigned_class"].as_i64().unwrap_or(0);
            let mask = player["classes_mask"].as_i64().unwrap_or(0);
            let profile = player["profile_id"].as_i64().unwrap_or(0);
            let current = CLASS_PROFILE_IDS.iter().position(|id| *id == profile);
            let planned = (0..4)
                .find(|bit| assigned == 1 << bit)
                .or_else(|| current.filter(|_| player["online"] == json!(true)));
            let effective = match planned {
                Some(bit) => rating_of(class_name(bit)),
                None => (0..4)
                    .filter(|bit| mask & (1 << bit) != 0)
                    .map(|bit| rating_of(class_name(bit)))
                    .fold(None, |best: Option<f64>, r| {
                        Some(best.map_or(r, |b| b.max(r)))
                    })
                    .unwrap_or(mmr::STARTING_RATING),
            };
            player["mmr_effective"] = json!(mmr::round1(effective));

            match player["slot"].as_i64() {
                Some(1) => team_mmr[0] += effective,
                Some(2) => team_mmr[1] += effective,
                _ => {}
            }
        }
    }
    snap["team_mmr"] = json!({ "1": mmr::round1(team_mmr[0]), "2": mmr::round1(team_mmr[1]) });

    // Selected maps with their translated labels.
    let mut maps = Vec::new();
    for id in snap["maps"].as_array().cloned().unwrap_or_default() {
        let id = id.as_i64().unwrap_or(0);
        maps.push(map_entry(live, id).await);
    }
    snap["map_details"] = Value::Array(maps);

    if let Some(queue_id) = snap["queue_id"].as_i64() {
        let name_msg: Option<i64> =
            sqlx::query_scalar("SELECT name_msg_id FROM ga_queues WHERE queue_id = ?")
                .bind(queue_id)
                .fetch_optional(live)
                .await
                .ok()
                .flatten();
        if let Some(label) = match name_msg {
            Some(id) => translate(live, id).await,
            None => None,
        } {
            snap["queue_label"] = json!(label);
        }
    }
    snap
}

async fn map_entry(live: &SqlitePool, map_game_id: i64) -> Value {
    let row = sqlx::query(
        "SELECT friendly_name_msg_id, map_name, gameplay_type_value_id
           FROM map_game_info WHERE map_game_id = ?",
    )
    .bind(map_game_id)
    .fetch_optional(live)
    .await
    .ok()
    .flatten();
    let Some(row) = row else {
        return json!({ "map_game_id": map_game_id, "label": format!("Map {map_game_id}") });
    };
    let msg: i64 = row.try_get("friendly_name_msg_id").unwrap_or(0);
    let fallback: String = row.try_get("map_name").unwrap_or_default();
    json!({
        "map_game_id": map_game_id,
        "label": translate(live, msg).await.unwrap_or(fallback),
        "gameplay_type": row.try_get::<i64, _>("gameplay_type_value_id").unwrap_or(0),
    })
}

/// The active events `user_id` organizes, newest first.
///
/// Read from the live file: the snapshot would miss an event just created.
pub async fn organized_by(state: &AppState, user_id: i64) -> Result<Value, AppError> {
    let live = state
        .live_pool
        .as_ref()
        .ok_or_else(|| AppError::Unavailable("live game database".to_string()))?;
    let rows = sqlx::query(
        "SELECT e.token, e.title, e.state, q.name_msg_id,
                (SELECT COUNT(*) FROM ga_event_signups s WHERE s.event_id = e.id) AS players
           FROM ga_event_organizers o
           JOIN ga_events e ON e.id = o.event_id
           LEFT JOIN ga_queues q ON q.queue_id = e.queue_id
          WHERE o.user_id = ? AND e.state != 'ended'
          ORDER BY e.created_at DESC, e.id DESC",
    )
    .bind(user_id)
    .fetch_all(live)
    .await
    .map_err(|e| AppError::Internal(e.into()))?;

    let mut events = Vec::new();
    for row in &rows {
        let label = match row.try_get::<i64, _>("name_msg_id") {
            Ok(id) => translate(live, id).await,
            Err(_) => None,
        };
        events.push(json!({
            "token": row.try_get::<String, _>("token").unwrap_or_default(),
            "title": row.try_get::<String, _>("title").unwrap_or_default(),
            "state": row.try_get::<String, _>("state").unwrap_or_default(),
            "queue_label": label.unwrap_or_default(),
            "players": row.try_get::<i64, _>("players").unwrap_or(0),
        }));
    }
    Ok(json!({ "events": events }))
}

/// Everything the create/settings forms offer: event-capable queues, the PvP
/// maps grouped by gameplay type, and the class list.
pub async fn options(state: &AppState) -> Result<Value, AppError> {
    let live_pool = state
        .stats_pool()
        .await
        .ok_or_else(|| AppError::Unavailable("game database".to_string()))?;
    let live = &live_pool;

    let (status, body) = control(state, "/event/queues", &json!({})).await?;
    if status != 200 {
        return Err(AppError::Unavailable("events".to_string()));
    }
    let mut queues = Vec::new();
    for q in body["queues"].as_array().cloned().unwrap_or_default() {
        let label = match q["name_msg_id"].as_i64() {
            Some(id) => translate(live, id).await,
            None => None,
        };
        queues.push(json!({
            "queue_id": q["queue_id"],
            "kind": q["kind"],
            "team_cap": q["team_cap"],
            "label": label.unwrap_or_else(|| format!("Queue {}", q["queue_id"])),
        }));
    }

    let rows = sqlx::query(
        "SELECT map_game_id, friendly_name_msg_id, map_name, gameplay_type_value_id
           FROM map_game_info
          WHERE is_pvp = 1 AND gameplay_type_value_id != ? AND substr(COALESCE(map_name, ''), 1, 3) != 'CM_'
          ORDER BY gameplay_type_value_id, map_game_id",
    )
    .bind(EXCLUDED_GAMEPLAY_TYPE)
    .fetch_all(live)
    .await
    .map_err(|e| AppError::Internal(e.into()))?;

    let mut groups: Vec<(i64, Vec<Value>)> = Vec::new();
    for row in &rows {
        let gtype: i64 = row.try_get("gameplay_type_value_id").unwrap_or(0);
        let msg: i64 = row.try_get("friendly_name_msg_id").unwrap_or(0);
        let fallback: String = row.try_get("map_name").unwrap_or_default();
        let entry = json!({
            "map_game_id": row.try_get::<i64, _>("map_game_id").unwrap_or(0),
            "label": translate(live, msg).await.unwrap_or(fallback),
        });
        match groups.last_mut() {
            Some((id, maps)) if *id == gtype => maps.push(entry),
            _ => groups.push((gtype, vec![entry])),
        }
    }
    let mut out_groups = Vec::new();
    for (gtype, maps) in groups {
        let label: Option<String> = sqlx::query_scalar(
            "SELECT COALESCE(text_msg_translated, '') FROM asm_data_set_valid_values
              WHERE value_id = ? AND valid_value_group_id = 171",
        )
        .bind(gtype)
        .fetch_optional(live)
        .await
        .ok()
        .flatten();
        out_groups.push(json!({
            "id": gtype,
            "label": label.filter(|l| !l.is_empty()).unwrap_or_else(|| format!("Type {gtype}")),
            "maps": maps,
        }));
    }

    Ok(json!({
        "queues": queues,
        "map_groups": out_groups,
        "classes": mmr::CLASSES,
    }))
}
