//! One match as a timeline: the event log (`ga_match_events`) turned into
//! entries the page can read out as sentences.
//!
//! Two granularities come out of the same log, because the two kinds of match
//! are about different things:
//!
//! * **PvP** is about players fighting players, so every kill is an entry, with
//!   its weapon and assisters folded in.
//! * **PvE** is almost entirely bot kills — thousands of them on a long match.
//!   Those are counted per minute and per side instead of listed; what remains
//!   are the moments: who joined and left, who died to what, rescues, commands.
//!
//! Which kind a match is comes from `match_detail` (the queue), so the detail
//! page and the timeline cannot disagree. The game server adds event types over
//! time; only the ones understood here become entries, so a new type never
//! reaches the page as a raw code.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;
use sqlx::{Row, SqlitePool};

use crate::match_detail;

/// Event types never shown: per-cast and per-target rows, far too granular to
/// read and only meaningful to the analyst views.
const NEVER_SHOWN: [&str; 2] = ["DEVICE_USED", "BOOST_APPLY"];

/// Push maps. Before the server recorded `objective_point`, they logged a
/// capture on almost every stats tick while the payload moved (hundreds of rows
/// a match), so those older rows say nothing and are left out.
const ESCORT_GAME_MODE: &str = "TgGame.TgGame_Escort";
const MISSION_GAME_MODE: &str = "TgGame.TgGame_Mission";
/// Scramble and Control: free-standing points, in no order worth numbering.
const POINT_GAME_MODES: [&str; 2] = ["TgGame.TgGame_PointRotation", "TgGame.TgGame_Ticket"];
const DEFENDERS: i64 = 2;

#[derive(Debug, Clone, Serialize)]
pub struct Timeline {
    pub instance_id: i64,
    /// `pvp` or `pve`, the same call the match detail makes.
    pub kind: &'static str,
    pub map_name: String,
    pub map_label: Option<String>,
    pub queue_label: Option<String>,
    pub outcome: Option<String>,
    pub winning_task_force: Option<i64>,
    pub duration_seconds: Option<i64>,
    /// Everyone an entry refers to, by user id.
    pub players: BTreeMap<i64, PlayerRef>,
    pub entries: Vec<Entry>,
    /// PvE only: bot kills per minute of game time, per side.
    pub bot_kills_per_minute: Option<Vec<MinuteBucket>>,
    /// The signed-in user, so the page can mark their entries.
    pub viewer: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlayerRef {
    pub name: String,
    pub task_force: Option<i64>,
    /// Their most-played class in the match, when they have a scoreboard row.
    pub class: Option<String>,
}

/// A device an entry names: the id is what the page's icon is keyed by.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Device {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct MinuteBucket {
    pub minute: i64,
    /// Task force -> bot kills in that minute.
    pub kills: BTreeMap<i64, i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    /// Seconds of game time since the instance started.
    pub t: f64,
    #[serde(flatten)]
    pub event: Event,
    /// The class each player in this entry was playing at that moment, when
    /// the event recorded it — players swap mid-match, so this beats `players`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub classes: BTreeMap<i64, String>,
}

/// Who did something: a player (by id, named in `players`) or a bot (named).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Actor {
    User(i64),
    Bot(String),
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    Kill {
        actor: Option<Actor>,
        target: Actor,
        device: Option<Device>,
        assists: Vec<i64>,
        self_kill: bool,
        /// The pet that landed the kill, when it was one.
        pet: Option<String>,
        /// The victim was carrying their team's beacon.
        carrier: bool,
        /// The player a bot victim belonged to (a turret, a drone), when the
        /// server recorded it.
        owner: Option<i64>,
    },
    Death {
        target: i64,
    },
    Join {
        actor: i64,
    },
    Leave {
        actor: i64,
    },
    TeamChange {
        actor: i64,
        team: &'static str,
    },
    ClassChange {
        actor: i64,
        class: Option<String>,
    },
    Autobalance {
        moved: i64,
    },
    /// An objective changed hands. `players` is empty when nobody was credited;
    /// `team` still says which side took it.
    ObjectiveCaptured {
        players: Vec<i64>,
        team: Option<i64>,
        objective: String,
    },
    /// The side holding an objective undid an attempt to take it.
    ObjectiveDefended {
        players: Vec<i64>,
        team: Option<i64>,
        objective: String,
    },
    BeaconDestroyed {
        actor: i64,
        owner: Option<i64>,
    },
    BeaconSpawn {
        actor: i64,
        owner: Option<i64>,
    },
    DeployableDestroyed {
        actor: i64,
        owner: Option<i64>,
        deployable: Option<String>,
    },
    Savior {
        actor: i64,
        target: Option<Actor>,
        device: Option<Device>,
    },
    /// A teammate cured of debuffs; one cast is one entry.
    Cleanse {
        actor: i64,
        device: Option<Device>,
        effects: Vec<Removed>,
    },
    /// Neutralize Wave: the same event as a cure, but it strips *enemy* buffs.
    Neutralize {
        actor: i64,
        device: Option<Device>,
        effects: Vec<Removed>,
    },
    BoostOverwrite {
        actor: i64,
        owner: Option<i64>,
        device: Option<Device>,
        wasted_seconds: i64,
    },
    Command {
        actor: i64,
        command: String,
        target: Option<Actor>,
    },
}

/// What one cleanse-type cast took off one pawn.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Removed {
    pub target: Option<Actor>,
    /// Effect names (the game's own categories, e.g. `Burning`); empty when
    /// the snapshot cannot name them.
    pub removed: Vec<String>,
}

/// One `ga_match_events` row, as much of it as the timeline reads.
#[derive(Debug, Clone)]
struct EventRow {
    id: i64,
    t: f64,
    kind: String,
    actor_user: Option<i64>,
    actor_bot: Option<i64>,
    actor_tf: Option<i64>,
    target_user: Option<i64>,
    actor_character: Option<i64>,
    target_character: Option<i64>,
    target_bot: Option<i64>,
    target_tf: Option<i64>,
    owner_user: Option<i64>,
    device: Option<i64>,
    detail: Option<i64>,
    flags: i64,
    /// Which point an objective event is about; `None` on rows recorded before
    /// the server tracked captures properly.
    objective_point: Option<i64>,
}

impl EventRow {
    fn is_bot_kill(&self) -> bool {
        self.kind == "KILL"
            && self.actor_user.is_some()
            && self.target_user.is_none()
            && self.target_bot.is_some()
    }
}

/// Rows that share one of these are the same capture or defense.
#[derive(PartialEq)]
struct ObjectiveKey {
    defended: bool,
    objective: Option<i64>,
    point: Option<i64>,
    second: i64,
}

/// Lookup tables for everything an entry names.
#[derive(Default)]
struct Names {
    bots: HashMap<i64, String>,
    devices: HashMap<i64, String>,
    deployables: HashMap<i64, String>,
    classes: HashMap<i64, String>,
    /// Effect categories a cleanse removed, by valid-value id.
    effects: HashMap<i64, String>,
    /// The names the game's HUD shows.
    objectives: HashMap<i64, String>,
}

impl Names {
    fn bot(&self, id: i64) -> String {
        self.bots
            .get(&id)
            .cloned()
            .unwrap_or_else(|| "a bot".to_string())
    }

    fn device(&self, id: Option<i64>) -> Option<Device> {
        let id = id?;
        Some(Device {
            id,
            name: self.devices.get(&id)?.clone(),
        })
    }
}

/// Whether a match has anything worth a timeline page.
pub async fn has_events(pool: &SqlitePool, instance_id: i64) -> Result<bool, sqlx::Error> {
    if !table_exists(pool, "ga_match_events").await? {
        return Ok(false);
    }
    sqlx::query_scalar::<_, i64>(&format!(
        "SELECT EXISTS(SELECT 1 FROM ga_match_events
                        WHERE instance_id = ? AND event_type NOT IN ({}))",
        never_shown_list()
    ))
    .bind(instance_id)
    .fetch_one(pool)
    .await
    .map(|exists| exists != 0)
}

/// Load one match's timeline; `None` when the match is not in the archive.
pub async fn load(
    pool: &SqlitePool,
    instance_id: i64,
    viewer: Option<i64>,
) -> Result<Option<Timeline>, sqlx::Error> {
    let Some(detail) = match_detail::load(pool, instance_id, None).await? else {
        return Ok(None);
    };
    let pvp = detail.kind == "pvp";

    let rows = load_rows(pool, instance_id, detail.started_at).await?;
    let names = load_names(pool, &rows).await?;

    let mut players: BTreeMap<i64, PlayerRef> = detail
        .participants
        .iter()
        .map(|p| {
            (
                p.user_id,
                PlayerRef {
                    name: p.player.clone(),
                    task_force: p.task_force,
                    class: p.classes.first().cloned(),
                },
            )
        })
        .collect();
    add_missing_players(pool, &rows, &mut players).await?;

    let entries = build_entries(&rows, &names, pvp, &detail.game_mode);
    let bot_kills_per_minute = (!pvp).then(|| bucket_bot_kills(&rows));

    Ok(Some(Timeline {
        instance_id: detail.instance_id,
        kind: detail.kind,
        map_name: detail.map_name,
        map_label: detail.map_label,
        queue_label: detail.queue_label,
        outcome: detail.outcome,
        winning_task_force: detail.winning_task_force,
        duration_seconds: detail.duration_seconds,
        players,
        entries,
        bot_kills_per_minute,
        viewer,
    }))
}

fn never_shown_list() -> String {
    NEVER_SHOWN
        .iter()
        .map(|kind| format!("'{kind}'"))
        .collect::<Vec<_>>()
        .join(", ")
}

async fn table_exists(pool: &SqlitePool, table: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar::<_, i64>(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?)",
    )
    .bind(table)
    .fetch_one(pool)
    .await
    .map(|exists| exists != 0)
}

async fn column_exists(pool: &SqlitePool, table: &str, column: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar::<_, i64>("SELECT EXISTS(SELECT 1 FROM pragma_table_info(?) WHERE name = ?)")
        .bind(table)
        .bind(column)
        .fetch_one(pool)
        .await
        .map(|exists| exists != 0)
}

/// The match's events in order. A row without a game clock falls back to the
/// wall clock since the instance started.
async fn load_rows(
    pool: &SqlitePool,
    instance_id: i64,
    started_at: i64,
) -> Result<Vec<EventRow>, sqlx::Error> {
    if !table_exists(pool, "ga_match_events").await? {
        return Ok(Vec::new());
    }
    // A snapshot from before the column was added.
    let objective_point = if column_exists(pool, "ga_match_events", "objective_point").await? {
        "objective_point"
    } else {
        "NULL AS objective_point"
    };
    let rows = sqlx::query(&format!(
        "SELECT id, CAST(COALESCE(game_time, ts - ?) AS REAL) AS t, event_type,
                actor_user_id, actor_bot_id, actor_task_force,
                actor_character_id, target_character_id,
                target_user_id, target_bot_id, target_task_force,
                owner_user_id, device_id, detail, flags, {objective_point}
           FROM ga_match_events
          WHERE instance_id = ? AND event_type NOT IN ({})
          ORDER BY t, id",
        never_shown_list()
    ))
    .bind(started_at)
    .bind(instance_id)
    .fetch_all(pool)
    .await?;

    let opt = |row: &sqlx::sqlite::SqliteRow, column: &str| -> Option<i64> {
        row.try_get::<Option<i64>, _>(column).ok().flatten()
    };
    Ok(rows
        .iter()
        .map(|row| EventRow {
            id: row.try_get("id").unwrap_or(0),
            t: row.try_get::<f64, _>("t").unwrap_or(0.0).max(0.0),
            kind: row.try_get("event_type").unwrap_or_default(),
            actor_user: opt(row, "actor_user_id"),
            actor_bot: opt(row, "actor_bot_id"),
            actor_tf: opt(row, "actor_task_force"),
            actor_character: opt(row, "actor_character_id"),
            target_character: opt(row, "target_character_id"),
            target_user: opt(row, "target_user_id"),
            target_bot: opt(row, "target_bot_id"),
            target_tf: opt(row, "target_task_force"),
            owner_user: opt(row, "owner_user_id"),
            device: opt(row, "device_id"),
            detail: opt(row, "detail"),
            flags: opt(row, "flags").unwrap_or(0),
            objective_point: opt(row, "objective_point"),
        })
        .collect())
}

/// Resolve every id the entries name, in one query per table. A table missing
/// from an older snapshot leaves its names unresolved rather than failing.
async fn load_names(pool: &SqlitePool, rows: &[EventRow]) -> Result<Names, sqlx::Error> {
    let mut bots = HashSet::new();
    let mut devices = HashSet::new();
    let mut deployables = HashSet::new();
    let mut characters = HashSet::new();
    let mut effect_ids = HashSet::new();
    let mut objectives = HashSet::new();
    for row in rows {
        bots.extend(row.actor_bot);
        bots.extend(row.target_bot);
        devices.extend(row.device);
        characters.extend(row.actor_character);
        characters.extend(row.target_character);
        match row.kind.as_str() {
            "KILL" if row.flags & 2 != 0 => bots.extend(row.detail),
            "DEPLOYABLE_DESTROYED" => deployables.extend(row.detail),
            "CLEANSE" => effect_ids.extend(row.detail),
            "CLASS_CHANGE" => characters.extend(row.detail),
            "OBJECTIVE_CAPTURED" | "OBJECTIVE_DEFENDED" => objectives.extend(row.detail),
            _ => {}
        }
    }

    let mut names = Names {
        bots: lookup(
            pool,
            "asm_data_set_bots",
            "SELECT b.bot_id AS id, MIN(mt.message) AS name
               FROM asm_data_set_bots b
               JOIN asm_data_set_msg_translations mt ON mt.msg_id = b.name_msg_id
              WHERE b.bot_id IN ({ids}) GROUP BY b.bot_id",
            &bots,
        )
        .await?,
        devices: lookup(
            pool,
            "asm_data_set_items",
            "SELECT i.item_id AS id, MIN(mt.message) AS name
               FROM asm_data_set_items i
               JOIN asm_data_set_msg_translations mt ON mt.msg_id = i.name_msg_id
              WHERE i.item_id IN ({ids}) GROUP BY i.item_id",
            &devices,
        )
        .await?,
        deployables: lookup(
            pool,
            "asm_data_set_deployables",
            "SELECT deployable_id AS id, MIN(name_msg_translated) AS name
               FROM asm_data_set_deployables
              WHERE deployable_id IN ({ids}) GROUP BY deployable_id",
            &deployables,
        )
        .await?,
        classes: HashMap::new(),
        // The same naming the PvP reports use. An older snapshot whose table
        // lacks a column leaves effects unnamed rather than failing the page.
        effects: lookup(
            pool,
            "asm_data_set_valid_values",
            "SELECT vv.value_id AS id,
                    MIN(COALESCE(mt.message, vv.text_msg_translated)) AS name
               FROM asm_data_set_valid_values vv
               LEFT JOIN asm_data_set_msg_translations mt ON mt.msg_id = vv.text_msg_id
              WHERE vv.value_id IN ({ids}) GROUP BY vv.value_id",
            &effect_ids,
        )
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "timeline: cleanse effects left unnamed");
            HashMap::new()
        }),
        objectives: lookup(
            pool,
            "asm_data_set_objectives",
            "SELECT o.objective_id AS id, MIN(mt.message) AS name
               FROM asm_data_set_objectives o
               JOIN asm_data_set_msg_translations mt ON mt.msg_id = o.text_msg_id
              WHERE o.objective_id IN ({ids}) GROUP BY o.objective_id",
            &objectives,
        )
        .await?,
    };

    if !characters.is_empty() && table_exists(pool, "ga_characters").await? {
        let ids: Vec<i64> = characters.into_iter().collect();
        let sql = format!(
            "SELECT id, profile_id FROM ga_characters WHERE id IN ({})",
            placeholders(ids.len())
        );
        let mut query = sqlx::query(&sql);
        for id in &ids {
            query = query.bind(id);
        }
        for row in query.fetch_all(pool).await? {
            let id: i64 = row.try_get("id").unwrap_or(0);
            let profile: i64 = row.try_get("profile_id").unwrap_or(0);
            if let Some((_, class)) = match_detail::CLASS_BY_PROFILE
                .iter()
                .find(|(p, _)| *p == profile)
            {
                names.classes.insert(id, (*class).to_string());
            }
        }
    }
    Ok(names)
}

fn placeholders(count: usize) -> String {
    vec!["?"; count].join(", ")
}

/// `sql` selects `id` and `name` for the ids substituted at `{ids}`.
async fn lookup(
    pool: &SqlitePool,
    table: &str,
    sql: &str,
    ids: &HashSet<i64>,
) -> Result<HashMap<i64, String>, sqlx::Error> {
    if ids.is_empty() || !table_exists(pool, table).await? {
        return Ok(HashMap::new());
    }
    let ids: Vec<i64> = ids.iter().copied().collect();
    let sql = sql.replace("{ids}", &placeholders(ids.len()));
    let mut query = sqlx::query(&sql);
    for id in &ids {
        query = query.bind(id);
    }
    Ok(query
        .fetch_all(pool)
        .await?
        .iter()
        .filter_map(|row| {
            let id: i64 = row.try_get("id").ok()?;
            let name: Option<String> = row.try_get("name").ok().flatten();
            Some((id, name.filter(|n| !n.trim().is_empty())?))
        })
        .collect())
}

/// Players an event names who have no scoreboard row (they left before the
/// stats were banked, or only ever owned a deployable): named from
/// `ga_users`, on the side the event recorded them on.
async fn add_missing_players(
    pool: &SqlitePool,
    rows: &[EventRow],
    players: &mut BTreeMap<i64, PlayerRef>,
) -> Result<(), sqlx::Error> {
    let mut missing: BTreeMap<i64, Option<i64>> = BTreeMap::new();
    let mut note = |user: Option<i64>, tf: Option<i64>| {
        if let Some(user) = user.filter(|u| !players.contains_key(u)) {
            let side = missing.entry(user).or_insert(None);
            if side.is_none() {
                *side = tf;
            }
        }
    };
    for row in rows {
        note(row.actor_user, row.actor_tf);
        note(row.target_user, row.target_tf);
        note(row.owner_user, None);
    }
    if missing.is_empty() {
        return Ok(());
    }

    let ids: Vec<i64> = missing.keys().copied().collect();
    let sql = format!(
        "SELECT id, username FROM ga_users WHERE id IN ({})",
        placeholders(ids.len())
    );
    let mut query = sqlx::query(&sql);
    for id in &ids {
        query = query.bind(id);
    }
    let usernames: HashMap<i64, String> = query
        .fetch_all(pool)
        .await?
        .iter()
        .filter_map(|row| {
            Some((
                row.try_get("id").ok()?,
                row.try_get::<Option<String>, _>("username")
                    .ok()
                    .flatten()?,
            ))
        })
        .collect();

    for (user, task_force) in missing {
        players.insert(
            user,
            PlayerRef {
                name: usernames
                    .get(&user)
                    .cloned()
                    .unwrap_or_else(|| "Unknown player".to_string()),
                task_force,
                class: None,
            },
        );
    }
    Ok(())
}

fn actor_of(user: Option<i64>, bot: Option<i64>, names: &Names) -> Option<Actor> {
    match (user, bot) {
        (Some(user), _) => Some(Actor::User(user)),
        (None, Some(bot)) => Some(Actor::Bot(names.bot(bot))),
        (None, None) => None,
    }
}

/// What to call an objective: its in-game name, quoted because names range from
/// `Objective` to `Disable Cybernetic Boss Prototype`. Every checkpoint of a push
/// map is called `Payload`, so those keep their number too. Without a name, only
/// the modes played through in order number theirs, and only rows that recorded
/// the point can be numbered.
fn objective_label(name: Option<&str>, game_mode: &str, point: Option<i64>) -> String {
    if let Some(name) = name {
        return match point {
            Some(point) if game_mode == ESCORT_GAME_MODE => {
                format!("“{name}” (checkpoint {point})")
            }
            _ => format!("“{name}”"),
        };
    }
    match point {
        _ if POINT_GAME_MODES.contains(&game_mode) => "a control point".to_string(),
        Some(point) if game_mode == ESCORT_GAME_MODE => format!("checkpoint {point}"),
        Some(point) if game_mode == MISSION_GAME_MODE => format!("objective {point}"),
        _ => "an objective".to_string(),
    }
}

fn build_entries(rows: &[EventRow], names: &Names, pvp: bool, game_mode: &str) -> Vec<Entry> {
    // Assists name their kill by row id; fold them in, in the order recorded.
    let mut assists: HashMap<i64, Vec<i64>> = HashMap::new();
    for row in rows.iter().filter(|row| row.kind == "ASSIST") {
        if let (Some(kill), Some(user)) = (row.detail, row.actor_user) {
            // The server can name one player twice (damage assist and last
            // healer); an assist list names each player once.
            let list = assists.entry(kill).or_default();
            if !list.contains(&user) {
                list.push(user);
            }
        }
    }

    let mut entries: Vec<Entry> = Vec::new();
    // The last objective entry: what it was about, and where it is.
    let mut last_objective: Option<(ObjectiveKey, usize)> = None;

    for row in rows {
        let actor_user = row.actor_user;
        let event = match row.kind.as_str() {
            "KILL" => {
                let Some(target) = actor_of(row.target_user, row.target_bot, names) else {
                    continue;
                };
                // Bots killing bots (henchmen, possessed pawns) are nobody's story.
                if row.actor_user.is_none() && row.target_user.is_none() {
                    continue;
                }
                // PvE: bot kills are counted per minute, not listed.
                if !pvp && row.target_user.is_none() {
                    continue;
                }
                Event::Kill {
                    actor: actor_of(row.actor_user, row.actor_bot, names),
                    target,
                    device: names.device(row.device),
                    assists: assists.remove(&row.id).unwrap_or_default(),
                    self_kill: row.flags & 1 != 0,
                    pet: (row.flags & 2 != 0)
                        .then(|| row.detail.map(|bot| names.bot(bot)))
                        .map(|name| name.unwrap_or_else(|| "a pet".to_string())),
                    carrier: row.flags & 4 != 0,
                    owner: row
                        .target_user
                        .is_none()
                        .then_some(row.owner_user)
                        .flatten(),
                }
            }
            "DEATH" => match row.target_user {
                Some(target) => Event::Death { target },
                None => continue,
            },
            "JOIN"
            | "LEAVE"
            | "TEAM_CHANGE"
            | "CLASS_CHANGE"
            | "BEACON_DESTROYED"
            | "BEACON_SPAWN"
            | "DEPLOYABLE_DESTROYED"
            | "SAVIOR"
            | "CLEANSE"
            | "BOOST_OVERWRITE" => {
                let Some(actor) = actor_user else {
                    continue;
                };
                match row.kind.as_str() {
                    "JOIN" => Event::Join { actor },
                    "LEAVE" => Event::Leave { actor },
                    "TEAM_CHANGE" => Event::TeamChange {
                        actor,
                        team: match_detail::team_label(row.detail.unwrap_or(0)),
                    },
                    "CLASS_CHANGE" => Event::ClassChange {
                        actor,
                        class: row.detail.and_then(|c| names.classes.get(&c).cloned()),
                    },
                    "BEACON_DESTROYED" => Event::BeaconDestroyed {
                        actor,
                        owner: row.owner_user,
                    },
                    "BEACON_SPAWN" => Event::BeaconSpawn {
                        actor,
                        owner: row.owner_user,
                    },
                    "DEPLOYABLE_DESTROYED" => {
                        // PvE: bot-owned deployables are part of the bot fighting.
                        if !pvp && row.owner_user.is_none() {
                            continue;
                        }
                        Event::DeployableDestroyed {
                            actor,
                            owner: row.owner_user,
                            deployable: row.detail.and_then(|d| names.deployables.get(&d).cloned()),
                        }
                    }
                    "SAVIOR" => Event::Savior {
                        actor,
                        target: actor_of(row.target_user, row.target_bot, names),
                        device: names.device(row.device),
                    },
                    "CLEANSE" if pvp => {
                        let device = names.device(row.device);
                        let neutralize = device
                            .as_ref()
                            .is_some_and(|d| d.name == crate::reports::NEUTRALIZE_DEVICE);
                        let target = actor_of(row.target_user, row.target_bot, names);
                        let effect = row.detail.and_then(|d| names.effects.get(&d).cloned());
                        // One cast emits a row per pawn and category at the same
                        // instant: fold them into the entry just made for it.
                        if let Some(last) = entries.last_mut()
                            && last.t == row.t
                            && matches!(last.event, Event::Neutralize { .. }) == neutralize
                            && let Event::Cleanse {
                                actor: a,
                                device: d,
                                effects,
                            }
                            | Event::Neutralize {
                                actor: a,
                                device: d,
                                effects,
                            } = &mut last.event
                            && *a == actor
                            && d.as_ref().map(|d| d.id) == row.device
                        {
                            add_removed(effects, target, effect);
                            continue;
                        }
                        let mut effects = Vec::new();
                        add_removed(&mut effects, target, effect);
                        if neutralize {
                            Event::Neutralize {
                                actor,
                                device,
                                effects,
                            }
                        } else {
                            Event::Cleanse {
                                actor,
                                device,
                                effects,
                            }
                        }
                    }
                    "BOOST_OVERWRITE" if pvp => Event::BoostOverwrite {
                        actor,
                        owner: row.owner_user,
                        device: names.device(row.device),
                        wasted_seconds: row.detail.unwrap_or(0).max(0),
                    },
                    _ => continue,
                }
            }
            "AUTOBALANCE_START" => Event::Autobalance {
                moved: row.detail.unwrap_or(0).max(0),
            },
            kind @ ("OBJECTIVE_CAPTURED" | "OBJECTIVE_DEFENDED") => {
                let old_row = row.objective_point.is_none();
                if old_row && game_mode == ESCORT_GAME_MODE {
                    continue;
                }
                // Older rows call a defender winning the bar back a capture.
                let defended =
                    kind == "OBJECTIVE_DEFENDED" || (old_row && row.actor_tf == Some(DEFENDERS));
                // One row per player on the point: the same objective in the
                // same second is one entry.
                let key = ObjectiveKey {
                    defended,
                    objective: row.detail,
                    point: row.objective_point,
                    second: row.t.floor() as i64,
                };
                if let Some((last, index)) = &last_objective
                    && *last == key
                    && let Entry {
                        event:
                            Event::ObjectiveCaptured { players, .. }
                            | Event::ObjectiveDefended { players, .. },
                        classes,
                        ..
                    } = &mut entries[*index]
                {
                    if let Some(actor) = actor_user
                        && !players.contains(&actor)
                    {
                        players.push(actor);
                        if let Some(class) = row.actor_character.and_then(|c| names.classes.get(&c))
                        {
                            classes.insert(actor, class.clone());
                        }
                    }
                    continue;
                }
                last_objective = Some((key, entries.len()));
                let players: Vec<i64> = actor_user.into_iter().collect();
                let team = row.actor_tf;
                let name = row.detail.and_then(|id| names.objectives.get(&id));
                let objective =
                    objective_label(name.map(|n| n.trim()), game_mode, row.objective_point);
                if defended {
                    Event::ObjectiveDefended {
                        players,
                        team,
                        objective,
                    }
                } else {
                    Event::ObjectiveCaptured {
                        players,
                        team,
                        objective,
                    }
                }
            }
            kind if kind.starts_with("CMD_") && kind.len() > 4 => {
                let Some(actor) = actor_user else {
                    continue;
                };
                Event::Command {
                    actor,
                    command: format!("-{}", kind[4..].to_lowercase()),
                    target: actor_of(row.target_user, row.target_bot, names),
                }
            }
            _ => continue,
        };
        let mut classes = BTreeMap::new();
        let mut note = |user: Option<i64>, character: Option<i64>| {
            if let (Some(user), Some(class)) = (user, character.and_then(|c| names.classes.get(&c)))
            {
                classes.insert(user, class.clone());
            }
        };
        if row.kind == "CLASS_CHANGE" {
            // The class switched to, not the one left behind.
            note(row.actor_user, row.detail);
        } else {
            note(row.actor_user, row.actor_character);
        }
        note(row.target_user, row.target_character);
        entries.push(Entry {
            t: row.t,
            event,
            classes,
        });
    }
    entries
}

/// Add one removed effect to a cast's list, one row per target, each name once.
fn add_removed(effects: &mut Vec<Removed>, target: Option<Actor>, effect: Option<String>) {
    let index = match effects.iter().position(|e| e.target == target) {
        Some(index) => index,
        None => {
            effects.push(Removed {
                target,
                removed: Vec::new(),
            });
            effects.len() - 1
        }
    };
    if let Some(effect) = effect
        && !effects[index].removed.contains(&effect)
    {
        effects[index].removed.push(effect);
    }
}

/// PvE: player kills of bots, per whole minute of game time and per side of
/// the killer, every minute up to the last event present so a chart has no
/// gaps.
fn bucket_bot_kills(rows: &[EventRow]) -> Vec<MinuteBucket> {
    let Some(last) = rows.iter().map(|row| (row.t / 60.0).floor() as i64).max() else {
        return Vec::new();
    };
    let mut buckets: Vec<MinuteBucket> = (0..=last)
        .map(|minute| MinuteBucket {
            minute,
            kills: BTreeMap::new(),
        })
        .collect();
    for row in rows.iter().filter(|row| row.is_bot_kill()) {
        let minute = (row.t / 60.0).floor() as usize;
        *buckets[minute]
            .kills
            .entry(row.actor_tf.unwrap_or(0))
            .or_insert(0) += 1;
    }
    buckets
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: i64, t: f64, kind: &str) -> EventRow {
        EventRow {
            id,
            t,
            kind: kind.to_string(),
            actor_user: Some(7),
            actor_bot: None,
            actor_character: None,
            target_character: None,
            actor_tf: Some(1),
            target_user: None,
            target_bot: None,
            target_tf: None,
            owner_user: None,
            device: None,
            detail: Some(5),
            flags: 0,
            objective_point: None,
        }
    }

    #[test]
    fn capturers_of_one_objective_in_one_second_are_one_entry() {
        let mut second = row(2, 10.4, "OBJECTIVE_CAPTURED");
        second.actor_user = Some(8);
        let mut later = row(3, 12.0, "OBJECTIVE_CAPTURED");
        later.actor_user = Some(9);
        let rows = [row(1, 10.1, "OBJECTIVE_CAPTURED"), second, later];

        let entries = build_entries(&rows, &Names::default(), true, MISSION_GAME_MODE);
        assert_eq!(entries.len(), 2);
        let Event::ObjectiveCaptured { players, .. } = &entries[0].event else {
            panic!("capture");
        };
        assert_eq!(players, &[7, 8]);
    }

    #[test]
    fn checkpoints_sharing_an_objective_id_stay_apart() {
        let mut first = row(1, 10.1, "OBJECTIVE_CAPTURED");
        first.objective_point = Some(1);
        let mut second = row(2, 10.2, "OBJECTIVE_CAPTURED");
        second.objective_point = Some(2);

        let entries = build_entries(&[first, second], &Names::default(), true, ESCORT_GAME_MODE);
        let labels: Vec<&str> = entries
            .iter()
            .map(|entry| match &entry.event {
                Event::ObjectiveCaptured { objective, .. } => objective.as_str(),
                _ => panic!("capture"),
            })
            .collect();
        assert_eq!(labels, ["checkpoint 1", "checkpoint 2"]);
    }

    #[test]
    fn a_named_objective_reads_as_its_quoted_name() {
        let label = |mode, point| objective_label(Some("Main Gate"), mode, point);
        assert_eq!(label(MISSION_GAME_MODE, Some(3)), "“Main Gate”");
        assert_eq!(label(MISSION_GAME_MODE, None), "“Main Gate”");
        assert_eq!(label(POINT_GAME_MODES[0], Some(3)), "“Main Gate”");
        assert_eq!(
            label(ESCORT_GAME_MODE, Some(2)),
            "“Main Gate” (checkpoint 2)"
        );
    }

    #[test]
    fn only_ordered_modes_number_their_unnamed_objectives() {
        for mode in POINT_GAME_MODES {
            assert_eq!(objective_label(None, mode, Some(3)), "a control point");
        }
        assert_eq!(
            objective_label(None, MISSION_GAME_MODE, Some(3)),
            "objective 3"
        );
        assert_eq!(
            objective_label(None, MISSION_GAME_MODE, None),
            "an objective"
        );
    }

    #[test]
    fn commands_read_as_the_chat_command_typed() {
        let rows = [row(1, 1.0, "CMD_DEPLOYFRIEND"), row(2, 2.0, "CMD_")];
        let entries = build_entries(&rows, &Names::default(), false, MISSION_GAME_MODE);
        assert_eq!(entries.len(), 1);
        let Event::Command { command, .. } = &entries[0].event else {
            panic!("command");
        };
        assert_eq!(command, "-deployfriend");
    }

    #[test]
    fn a_pve_match_without_events_has_no_buckets() {
        assert!(bucket_bot_kills(&[]).is_empty());
    }
}
