//! The map maker: projects, uploads, builds and their live progress.
//!
//! This process never opens an uploaded map. It hands files to the map worker
//! (`tools/udk-maps/map_worker.py` in the server repo, whose header is the
//! contract) through an inbox folder, and follows the worker's outbox, which is
//! mounted read-only. Every change to a user's projects is pushed to that user's
//! open tabs as one `state` event holding everything, so a reconnect or a second
//! tab is always right.

pub mod changes;
pub mod store;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rand::RngCore;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use tokio::sync::broadcast;

use crate::AppState;
use crate::auth::now_unix;
use store::Job;

pub const ROLE_MAPMAKER: &str = "mapmaker";
pub const MAX_UPLOAD_BYTES: u64 = 100 << 20;
/// Jobs one account may start per day.
pub const JOBS_PER_DAY: i64 = 200;
/// The worker renews its heartbeat every five seconds.
const OFFLINE_AFTER_SECS: i64 = 30;
/// A job neither side knows any more is given up after this long.
const LOST_AFTER_SECS: i64 = 60;
const POLL_EVERY: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Default)]
pub struct MapsConfig {
    /// `WEB_MAP_INBOX`, where jobs are handed in. Unset turns the feature off.
    pub inbox: Option<PathBuf>,
    /// `WEB_MAP_OUTBOX`, the worker's results.
    pub outbox: Option<PathBuf>,
    /// `WEB_MAPS_DIR`: downloads and finished maps, owned by the website.
    pub dir: PathBuf,
}

impl MapsConfig {
    pub fn folders(&self) -> Option<(&Path, &Path)> {
        Some((self.inbox.as_deref()?, self.outbox.as_deref()?))
    }

    pub fn kit(&self, project: i64) -> PathBuf {
        self.dir.join("kits").join(format!("{project}.zip"))
    }

    pub fn version(&self, file_name: &str) -> PathBuf {
        self.dir.join("versions").join(file_name)
    }
}

/// May this account use the map maker? Fails closed, like the news roles.
pub async fn is_mapmaker(live: Option<&SqlitePool>, user_id: i64) -> bool {
    let Some(pool) = live else { return false };
    sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM ga_user_roles WHERE user_id = ? AND role = ?",
    )
    .bind(user_id)
    .bind(ROLE_MAPMAKER)
    .fetch_one(pool)
    .await
    .is_ok_and(|n| n > 0)
}

/// Where a running job is, folded from the worker's events.
#[derive(Debug, Clone, Default)]
struct Progress {
    seen: usize,
    view: Value,
    ended: bool,
}

impl Progress {
    fn apply(&mut self, event: &Value) {
        let view = &mut self.view;
        match event["type"].as_str().unwrap_or("") {
            "queued" => *view = json!({ "ahead": event["ahead"] }),
            "started" => *view = json!({ "steps": event["steps"] }),
            "restarted" => *view = json!({ "text": "The map builder restarted; starting again" }),
            "waiting" => view["text"] = event["text"].clone(),
            "step" => {
                view["step"] = event["step"].clone();
                view["step_at"] = event["at"].clone();
                view["expected_s"] = event["expected_s"].clone();
                view["text"] = Value::Null;
            }
            "detail" => view["text"] = event["text"].clone(),
            "done" | "failed" | "cancelled" => self.ended = true,
            _ => {}
        }
    }
}

pub struct MapHub {
    progress: Mutex<HashMap<String, Progress>>,
    /// The user whose projects changed; 0 means everybody.
    pub changed: broadcast::Sender<i64>,
    /// Anything to follow? Saves asking the database four times a second.
    active: AtomicBool,
    /// Playtests on the game server, everybody's, as it last reported them.
    tests: Mutex<Vec<Value>>,
    online: AtomicBool,
}

impl Default for MapHub {
    fn default() -> Self {
        Self {
            progress: Mutex::default(),
            changed: broadcast::channel(64).0,
            active: AtomicBool::new(true),
            tests: Mutex::default(),
            online: AtomicBool::new(false),
        }
    }
}

impl MapHub {
    pub fn touch(&self, user_id: i64) {
        self.active.store(true, Ordering::Relaxed);
        let _ = self.changed.send(user_id);
    }
}

pub fn new_job_id() -> String {
    let mut raw = [0u8; 16];
    rand::rng().fill_bytes(&mut raw);
    raw.iter().map(|b| format!("{b:02x}")).collect()
}

/// The folder a job is prepared in; the worker ignores names starting with a dot.
pub fn draft_folder(inbox: &Path, id: &str) -> PathBuf {
    inbox.join(format!(".{id}"))
}

/// Write the request and hand the folder over by renaming it.
pub async fn hand_in(inbox: &Path, id: &str, request: &Value) -> std::io::Result<()> {
    let draft = draft_folder(inbox, id);
    tokio::fs::create_dir_all(&draft).await?;
    tokio::fs::write(draft.join("request.json"), request.to_string()).await?;
    tokio::fs::rename(&draft, inbox.join(id)).await
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

pub fn bases(cfg: &MapsConfig) -> Vec<Value> {
    cfg.folders()
        .and_then(|(_, outbox)| read_json(&outbox.join("bases.json")))
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
}

pub fn worker_online(cfg: &MapsConfig) -> bool {
    cfg.folders()
        .and_then(|(_, outbox)| read_json(&outbox.join("worker.json")))
        .and_then(|v| v["at"].as_i64())
        .is_some_and(|at| now_unix() - at < OFFLINE_AFTER_SECS)
}

/// Copy a finished file out of the outbox, checking it on the way.
fn take_file(
    result: &Value,
    folder: &Path,
    name: &str,
    target: &Path,
) -> anyhow::Result<(i64, String)> {
    let entry = result["files"]
        .as_array()
        .and_then(|files| files.iter().find(|f| f["name"] == name))
        .ok_or_else(|| anyhow::anyhow!("{name} is not in the result"))?;
    std::fs::create_dir_all(target.parent().expect("a file in a folder"))?;
    let partial = target.with_extension("part");
    let (mut from, mut to) = (
        std::fs::File::open(folder.join(name))?,
        std::fs::File::create(&partial)?,
    );
    let (mut hasher, mut size, mut block) = (Sha256::new(), 0i64, vec![0u8; 1 << 20]);
    loop {
        let n = from.read(&mut block)?;
        if n == 0 {
            break;
        }
        hasher.update(&block[..n]);
        to.write_all(&block[..n])?;
        size += n as i64;
    }
    to.sync_all()?;
    let sha: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    anyhow::ensure!(
        entry["sha256"] == json!(sha),
        "{name} was damaged on the way"
    );
    std::fs::rename(&partial, target)?;
    Ok((size, sha))
}

/// Record a finished job. Errors here are ours, so the job ends as failed.
async fn settle(
    state: &AppState,
    site: &SqlitePool,
    job: &Job,
    folder: &Path,
) -> anyhow::Result<()> {
    let result = read_json(&folder.join("result.json"))
        .ok_or_else(|| anyhow::anyhow!("no readable result"))?;
    if result["ok"] != json!(true) {
        let ended = if result["fault"] == "cancelled" {
            "cancelled"
        } else {
            "failed"
        };
        let detail = result["detail"].as_str().unwrap_or("");
        if ended == "failed" {
            tracing::warn!(job = %job.id, kind = %job.kind, detail, "map job failed");
        }
        // Technical detail stays in the log unless it is about the user's own file.
        let shown = if result["fault"] == "upload" {
            detail
        } else {
            ""
        };
        store::end_job(
            site,
            &job.id,
            ended,
            result["error"].as_str().unwrap_or(""),
            shown,
        )
        .await?;
        return Ok(());
    }
    let cfg = &state.cfg.maps;
    let (name, target) = match job.kind.as_str() {
        "prepare" => (format!("{}.zip", job.name), cfg.kit(job.project_id)),
        "build" => (
            format!("{}.ut3", job.name),
            cfg.version(&format!("{}.ut3", job.name)),
        ),
        _ => {
            let text = tokio::fs::read_to_string(folder.join("changes.txt")).await?;
            store::set_draft(site, job.project_id, &text, &result).await?;
            store::end_job(site, &job.id, "done", "", "").await?;
            return Ok(());
        }
    };
    let (r, f) = (result.clone(), folder.to_path_buf());
    let n = name.clone();
    let (bytes, sha) =
        tokio::task::spawn_blocking(move || take_file(&r, &f, &n, &target)).await??;
    if job.kind == "prepare" {
        store::set_kit(site, job, bytes, &result).await?;
    } else {
        store::add_version(
            site,
            job,
            &name,
            bytes,
            &sha,
            result["summary"].as_str().unwrap_or(""),
        )
        .await?;
    }
    store::end_job(site, &job.id, "done", "", "").await?;
    Ok(())
}

/// Look once at every running job and pass on what is new.
pub async fn follow(state: &AppState) -> sqlx::Result<()> {
    let (Some(site), Some((inbox, outbox))) = (&state.site_pool, state.cfg.maps.folders()) else {
        return Ok(());
    };
    let hub = &state.maps;
    let online = worker_online(&state.cfg.maps);
    if hub.online.swap(online, Ordering::Relaxed) != online {
        let _ = hub.changed.send(0);
    }
    if !hub.active.swap(false, Ordering::Relaxed) {
        return Ok(());
    }
    let jobs = store::active_jobs(site).await?;
    if !jobs.is_empty() {
        hub.active.store(true, Ordering::Relaxed);
    }
    for job in jobs {
        let folder = outbox.join(&job.id);
        let text = tokio::fs::read_to_string(folder.join("events.jsonl"))
            .await
            .unwrap_or_default();
        if text.is_empty()
            && !inbox.join(&job.id).exists()
            && now_unix() - job.created_at > LOST_AFTER_SECS
        {
            store::end_job(
                site,
                &job.id,
                "failed",
                "The map builder lost this job. Please try again.",
                "",
            )
            .await?;
            hub.touch(job.user_id);
            continue;
        }
        let whole = &text[..text.rfind('\n').map_or(0, |i| i + 1)];
        let (news, ended) = {
            let mut all = hub.progress.lock().expect("map progress lock");
            let progress = all.entry(job.id.clone()).or_default();
            let before = progress.seen;
            for line in whole.lines().skip(before) {
                if let Ok(event) = serde_json::from_str(line) {
                    progress.apply(&event);
                }
                progress.seen += 1;
            }
            (progress.seen > before, progress.ended)
        };
        if ended {
            if let Err(error) = settle(state, site, &job, &folder).await {
                tracing::error!(job = %job.id, ?error, "could not take over a finished map job");
                store::end_job(
                    site,
                    &job.id,
                    "failed",
                    "Something went wrong on our side.",
                    "",
                )
                .await?;
            }
            hub.progress
                .lock()
                .expect("map progress lock")
                .remove(&job.id);
        }
        if news {
            hub.touch(job.user_id);
        }
    }
    Ok(())
}

pub fn spawn_follower(state: Arc<AppState>) {
    if state.cfg.maps.folders().is_none() {
        tracing::info!("map maker is off: WEB_MAP_INBOX and WEB_MAP_OUTBOX are not set");
        return;
    }
    tokio::spawn(watch_tests(state.clone()));
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(POLL_EVERY).await;
            if let Err(error) = follow(&state).await {
                state.maps.active.store(true, Ordering::Relaxed);
                tracing::warn!(%error, "could not follow the map jobs");
            }
        }
    });
}

/// Keep the playtests current while somebody has the page open.
async fn watch_tests(state: Arc<AppState>) {
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if state.maps.changed.receiver_count() == 0 {
            continue;
        }
        let now = match crate::events::control(&state, "/map/tests", &json!({})).await {
            Ok((200, body)) => body["tests"].as_array().cloned().unwrap_or_default(),
            _ => Vec::new(),
        };
        let news = {
            let mut tests = state.maps.tests.lock().expect("map tests lock");
            let news = *tests != now;
            *tests = now;
            news
        };
        if news {
            let _ = state.maps.changed.send(0);
        }
    }
}

/// "PVP- Breach Merc / PVP" as players would say it: "Breach".
fn plain_modes(raw: &str) -> String {
    let mut names: Vec<&str> = Vec::new();
    for part in raw.split(" / ") {
        let name = part
            .trim_start_matches("PVP")
            .trim_start_matches("PVE")
            .trim_start_matches([' ', '-'])
            .trim_end_matches(" Merc");
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    names.join(" / ")
}

/// The label for a game class; classes not named here use the names in the game's data.
fn mode_label(game_class: &str, raw: &str) -> String {
    match game_class {
        "TgGame.TgGame_Defense" => "Defense raid".to_owned(),
        "TgGame.TgGame_Mission" => "Breach / PvE mission".to_owned(),
        "TgGame.TgGame_PointRotation" => "Scramble".to_owned(),
        _ => plain_modes(raw),
    }
}

/// The modes and difficulties a playtest can use, with the names players know.
pub async fn test_options(state: &AppState) -> sqlx::Result<Value> {
    let Some(live) = state.live_pool.as_ref() else {
        return Err(sqlx::Error::PoolClosed);
    };
    // Several names share one game class (Breach is a kind of mission), so they are listed together.
    let modes: Vec<(String, String)> = sqlx::query_as(
        "SELECT game_class, GROUP_CONCAT(name, ' / ') FROM (
             SELECT DISTINCT m.game_class, v.text_msg_translated AS name FROM map_game_info m
               JOIN asm_data_set_valid_values v
                 ON v.value_id = m.gameplay_type_value_id AND v.valid_value_group_id = 171
              WHERE m.game_class NOT IN ('TgGame.TgGame_City', 'TgGame.TgGame_OpenWorldPVE')
                AND COALESCE(v.text_msg_translated, '') <> '' ORDER BY 1, 2)
          GROUP BY game_class ORDER BY 2",
    )
    .fetch_all(live)
    .await?;
    let mut modes: Vec<(String, String)> = modes
        .into_iter()
        .map(|(id, raw)| {
            let label = mode_label(&id, &raw);
            (id, label)
        })
        .collect();
    modes.sort_by(|a, b| a.1.cmp(&b.1));
    let difficulties: Vec<(i64, String)> = sqlx::query_as(
        "SELECT value_id, text_msg_translated FROM asm_data_set_valid_values
          WHERE valid_value_group_id = 116 AND value_id IN (1028, 1029, 1030, 1259, 1471)
          ORDER BY value_id",
    )
    .fetch_all(live)
    .await?;
    Ok(json!({
        "modes": modes.iter().map(|(id, label)| json!({ "id": id, "label": label })).collect::<Vec<_>>(),
        "difficulties": difficulties.iter().map(|(id, label)| json!({ "id": id, "label": label })).collect::<Vec<_>>(),
    }))
}

async fn game_mode(state: &AppState, map: &str) -> Option<String> {
    sqlx::query_scalar(
        "SELECT game_class FROM map_game_info WHERE map_name = ? COLLATE NOCASE LIMIT 1",
    )
    .bind(map)
    .fetch_optional(state.live_pool.as_ref()?)
    .await
    .ok()
    .flatten()
}

/// The mode a project's maps are for: payload when it adds one, else the base map's own.
async fn played_as(state: &AppState, project: &Value, map: &str) -> Value {
    if project["payload"] == json!(true) {
        return json!("TgGame.TgGame_Escort");
    }
    json!(game_mode(state, map).await)
}

async fn label(state: &AppState, map: &str) -> Option<String> {
    sqlx::query_scalar(
        "SELECT t.message FROM map_game_info m
           JOIN asm_data_set_msg_translations t ON t.msg_id = m.friendly_name_msg_id
          WHERE m.map_name = ? LIMIT 1",
    )
    .bind(map)
    .fetch_optional(state.live_pool.as_ref()?)
    .await
    .ok()
    .flatten()
}

/// The game mode as the event tool names it: `(gameplay type, label)`.
async fn category(state: &AppState, map: &str) -> Option<(i64, String)> {
    sqlx::query_as(
        "SELECT m.gameplay_type_value_id, v.text_msg_translated FROM map_game_info m
           JOIN asm_data_set_valid_values v
             ON v.value_id = m.gameplay_type_value_id AND v.valid_value_group_id = 171
          WHERE m.map_name = ? AND COALESCE(v.text_msg_translated, '') <> '' LIMIT 1",
    )
    .bind(map)
    .fetch_optional(state.live_pool.as_ref()?)
    .await
    .ok()
    .flatten()
}

/// The maps a project can start from, with the names and modes players know.
pub async fn labelled_bases(state: &AppState) -> Vec<Value> {
    let mut out = bases(&state.cfg.maps);
    for base in &mut out {
        let map = base["map"].as_str().unwrap_or("").to_string();
        let (id, mode) = category(state, &map)
            .await
            .unwrap_or((i64::MAX, "Other".to_string()));
        base["label"] = json!(label(state, &map).await);
        base["category"] = json!({ "id": id, "label": mode });
    }
    out
}

/// Everything one user's tabs show.
pub async fn snapshot(state: &AppState, user_id: i64) -> sqlx::Result<Value> {
    let Some(site) = &state.site_pool else {
        return Err(sqlx::Error::PoolClosed);
    };
    let mut projects = store::projects(site, user_id).await?;
    for project in &mut projects {
        let map = project["map"].as_str().unwrap_or("").to_string();
        project["map_label"] = json!(label(state, &map).await);
        project["game_mode"] = played_as(state, project, &map).await;
        if let Some(id) = project["job"]["id"].as_str() {
            let all = state.maps.progress.lock().expect("map progress lock");
            if let Some(progress) = all.get(id) {
                project["job"]["progress"] = progress.view.clone();
            }
        }
    }
    let mut others = store::others(site, user_id).await?;
    for other in &mut others {
        let map = other["map"].as_str().unwrap_or("").to_string();
        other["game_mode"] = played_as(state, other, &map).await;
    }
    let mut tests = state.maps.tests.lock().expect("map tests lock").clone();
    // Only the owner hears how a playtest ended.
    tests.retain(|t| {
        t["user_id"] == json!(user_id) || !matches!(t["state"].as_str(), Some("failed" | "ended"))
    });
    for test in &mut tests {
        test["mine"] = json!(test["user_id"] == json!(user_id));
    }
    Ok(json!({
        "now": now_unix(),
        "tests": tests,
        "worker_online": worker_online(&state.cfg.maps),
        "projects": projects,
        "others": others,
    }))
}
