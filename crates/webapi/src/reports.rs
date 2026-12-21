//! PvP session reports: one UTC day of PvP play, folded into the numbers a
//! night gets remembered by.
//!
//! Ported from the GA cards registry's `merc_report.py` (Jeronix, whose site
//! retires at the end of 2026), minus everything that was specific to it: card
//! drops, achievements, card art, and the exported HTML file. What stays is the
//! statistics core — match selection, the roster merge, the leaderboards per
//! class, the support tables built from device stats, and the records that only
//! exist because `ga_match_device_stats` and `ga_match_events` are in the
//! snapshot.
//!
//! The report is computed per request from the snapshot — a night costs a
//! handful of queries — and cached for one TTL window, so a shared link (or a
//! crawl) is cheap. Nothing is stored: there is no report table to fall out of
//! date, and a snapshot refresh is enough to change every number on the page.
//!
//! Three rules matter enough to state up front, because each one moves every
//! number on the page:
//!
//! * **Stints are summed, not longest-only.** A reconnect is one player playing
//!   one match, so two stat rows for the same (match, player, character) are one
//!   performance. Keeping only the longest stint lost 24.2M damage across the
//!   archive — and disagreed with the player page, which has always summed.
//!   Splitting per character rather than per player means someone who swapped
//!   class mid-match keeps each class's work on that class.
//! * **A match has to look like one.** Outcome alone does not catch everything:
//!   PvP instances with a NULL outcome carry no stat rows at all. Both floors
//!   (two distinct players, one kill) were picked against the real archive so
//!   they cost no genuine match — the only casualty all-time is a 2-player test
//!   spawn with six thousand damage and no kills.
//! * **Ghost rows are dropped.** A stat row with every counting column at zero
//!   is bookkeeping, not play; it would otherwise pad the roster and inflate the
//!   match's player count.
//!
//! Which queues count is `match_detail::PVP_QUEUES`, the same list the archive's
//! PvP filter and the match layout use: `merc` (Sunday evenings), `1v1` (the
//! midweek challenge queue, which in practice runs 6v6) and `beta_pvp`.
//!
//! One number does not come from the stat rows at all: the suicide board. No
//! counter records dying to the map or to your own device, so those come from
//! the events — see [`suicide_counts`] for what counts and why.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqlitePool};
use tokio::sync::Mutex;

use crate::calendar;
use crate::match_detail::CLASS_BY_PROFILE;
use crate::mmr::CLASSES;
use crate::snapshot::StatsSource;

/// Outcomes that mean the match did not really happen: they clutter a night with
/// two-minute rows and drag every per-match average down.
///
/// `STALEMATE` deliberately stays in — those are full-length matches.
const EXCLUDED_OUTCOMES: [&str; 2] = ["ABANDONED", "CRASHED"];

/// A match needs at least this many distinct players, and this many kills in
/// total, to count. See the module docs for why both floors are free.
const MIN_MATCH_PLAYERS: usize = 2;
const MIN_MATCH_KILLS: i64 = 1;

/// A K/D from one or two games is noise, not a leaderboard.
const MIN_GAMES_FOR_KD: i64 = 3;

/// Rows per leaderboard card.
const BOARD_SIZE: usize = 5;

/// How many nights the index offers.
const INDEX_LIMIT: usize = 80;

/// A medic earns a row on the support table by playing the class at all, by
/// healing this much, or by stripping this many enemy buffs.
const MEDIC_MIN_NIGHT_HEALING: i64 = 50_000;
const NEUTRALIZE_MIN_NIGHT_STRIPS: i64 = 60;

/// The cleanse-type device that removes *enemy* buffs. Every other cleansing
/// device cures a teammate's debuffs; same event, opposite playstyle, so the
/// report splits them.
pub(crate) const NEUTRALIZE_DEVICE: &str = "Neutralize Wave";

/// Devices whose protection is the caster's own rather than delivered to the
/// team: the assault's own boost has never recorded a boost target, while the
/// wave has delivered hundreds of thousands.
const SELF_PROTECTION_DEVICES: [&str; 1] = ["Protection Boost"];

/// Device rows that are bookkeeping rather than gear somebody chose.
const DEVICE_NAME_NOISE: [&str; 2] = ["HUMAN BASE ATTRIBUTES", "<Dev Only>"];

/// One night's totals for a player, a class, or the whole session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Stats {
    pub kills: i64,
    pub deaths: i64,
    pub assists: i64,
    pub damage_dealt: i64,
    pub damage_taken: i64,
    pub healing: i64,
    pub obj_points: i64,
    pub bot_kills: i64,
    /// Nobody touches these most nights, so it gets a board and no column: a
    /// per-player column of zeroes would be the widest, dullest thing on the page.
    pub beacons_destroyed: i64,
    /// Deaths nobody was credited with: a hazard volume, a fall, or the
    /// player's own device. No stat row counts these — they come from the
    /// events, one query per night — so this is the one field [`Stats::add`]
    /// cannot fill from a stint. Board only, for the same reason as
    /// `beacons_destroyed`.
    pub suicides: i64,
}

impl Stats {
    /// The leaderboard cards, in the order they are shown: (field, label).
    const BOARDS: [(&'static str, &'static str); 10] = [
        ("kills", "Most kills"),
        ("healing", "Most healing"),
        ("damage_dealt", "Most damage dealt"),
        ("damage_taken", "Most damage taken"),
        ("assists", "Most assists"),
        ("obj_points", "Most objective points"),
        ("deaths", "Most deaths"),
        // After deaths, which it overlaps without matching: a player can die to
        // the map and count here without that death being in `deaths` at all.
        ("suicides", "Most suicides"),
        ("bot_kills", "Most bot kills"),
        ("beacons_destroyed", "Most beacons destroyed"),
    ];

    fn get(&self, field: &str) -> i64 {
        match field {
            "kills" => self.kills,
            "deaths" => self.deaths,
            "assists" => self.assists,
            "damage_dealt" => self.damage_dealt,
            "damage_taken" => self.damage_taken,
            "healing" => self.healing,
            "obj_points" => self.obj_points,
            "bot_kills" => self.bot_kills,
            "beacons_destroyed" => self.beacons_destroyed,
            "suicides" => self.suicides,
            // A field this report does not aggregate; zero rather than a guess.
            _ => 0,
        }
    }

    fn add(&mut self, other: &Stats) {
        self.kills += other.kills;
        self.deaths += other.deaths;
        self.assists += other.assists;
        self.damage_dealt += other.damage_dealt;
        self.damage_taken += other.damage_taken;
        self.healing += other.healing;
        self.obj_points += other.obj_points;
        self.bot_kills += other.bot_kills;
        self.beacons_destroyed += other.beacons_destroyed;
        // Suicides are not a stat row and never arrive through here; whoever
        // adds them does so from the events (see `suicide_counts`).
    }

    /// Whether this row is play rather than bookkeeping. A ghost row has every
    /// counting column at zero.
    fn counts_as_play(&self) -> bool {
        self.kills != 0
            || self.deaths != 0
            || self.damage_dealt != 0
            || self.damage_taken != 0
            || self.healing != 0
            || self.obj_points != 0
    }
}

/// One row of a leaderboard.
#[derive(Debug, Clone, Serialize)]
pub struct BoardRow {
    pub user_id: i64,
    pub name: String,
    pub value: f64,
    /// The classes this player took into the night. Carried on the overall
    /// boards only — a class tab's rows are that class by definition.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<ClassPlay>,
}

/// "Played this class this many times tonight."
#[derive(Debug, Clone, Serialize)]
pub struct ClassPlay {
    pub name: &'static str,
    pub games: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Board {
    pub key: &'static str,
    pub label: &'static str,
    pub rows: Vec<BoardRow>,
}

/// The leaderboards for one night, or for one class within it.
#[derive(Debug, Clone, Serialize)]
pub struct Boards {
    pub player_count: i64,
    pub boards: Vec<Board>,
    pub kd_board: Vec<BoardRow>,
    pub wins_board: Vec<BoardRow>,
}

/// A class that was played tonight, with that class's own boards.
#[derive(Debug, Clone, Serialize)]
pub struct ClassBoards {
    /// Lower-case, for the tab id on the page.
    pub key: &'static str,
    pub label: &'static str,
    #[serde(flatten)]
    pub boards: Boards,
}

/// One player's night.
#[derive(Debug, Clone, Serialize)]
pub struct PlayerLine {
    pub user_id: i64,
    pub name: String,
    pub games: i64,
    pub wins: i64,
    pub kd: f64,
    /// Time on the field, to one decimal.
    pub minutes: f64,
    #[serde(flatten)]
    pub stats: Stats,
}

/// One match of the night, for the match-by-match table.
#[derive(Debug, Clone, Serialize)]
pub struct MatchLine {
    /// The game's own instance id — where `/missions/{id}` lives.
    pub instance_id: i64,
    pub map: String,
    /// The queue's short code (`merc`, `1v1`, …).
    pub queue: String,
    /// The queue's own name from the client's string table.
    pub queue_label: String,
    /// `HH:MM` UTC.
    pub time: String,
    pub started_at: i64,
    pub minutes: f64,
    pub players: i64,
    /// e.g. `6 v 6`, or `—` when no side was recorded.
    pub sides: String,
    pub kills: i64,
    pub healing: i64,
    pub outcome: Option<String>,
    pub winning_task_force: Option<i64>,
}

/// Support play, from the device stats and the SAVE / CLEANSE / overwrite events.
#[derive(Debug, Clone, Serialize)]
pub struct Devices {
    pub medics: Vec<Medic>,
    pub loadouts: Vec<Loadout>,
    pub weapon_meta: Vec<WeaponMeta>,
    pub saves: Vec<Save>,
    pub saves_by_medic: Vec<SaveByMedic>,
    pub stomps: Vec<Stomp>,
    pub best_neutralize: Option<BestCast>,
    pub best_cure: Option<BestCast>,
    pub best_save: Option<BestSave>,
    pub medic_boards: Vec<Board>,
}

/// One player's support night.
#[derive(Debug, Clone, Serialize)]
pub struct Medic {
    pub user_id: i64,
    pub name: String,
    pub healing: i64,
    pub overheal: i64,
    /// Healing that landed on missing health, as a percentage. ~30–52% is the
    /// live range; lower means more of it was overheal.
    pub eff_pct: Option<i64>,
    /// Heals delivered under 25% health: the clutch stat.
    pub rescues: i64,
    pub cleanses: i64,
    pub self_cleanses: i64,
    pub neutralized: i64,
    pub neutralize_casts: i64,
    pub neutralize_stacks: i64,
    pub frenzy_damage: i64,
    pub power_restored: i64,
    pub power_wasted: i64,
    pub protected: i64,
    pub boost_reach: i64,
    /// How often this medic's own boost was overwritten by somebody else —
    /// something that happened *to* them.
    pub stomped: i64,
}

/// One player's deadliest weapon of the night.
#[derive(Debug, Clone, Serialize)]
pub struct Loadout {
    pub user_id: i64,
    pub name: String,
    pub device_id: i64,
    pub device: String,
    pub kills: i64,
    pub damage: i64,
}

/// One weapon across the whole night.
#[derive(Debug, Clone, Serialize)]
pub struct WeaponMeta {
    pub device_id: i64,
    pub device: String,
    pub kills: i64,
    pub players: i64,
}

/// "A saved B with this device, this many times."
#[derive(Debug, Clone, Serialize)]
pub struct Save {
    pub medic_id: i64,
    pub medic: String,
    pub saved_id: i64,
    pub saved: String,
    pub device_id: i64,
    pub device: String,
    pub n: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SaveByMedic {
    pub user_id: i64,
    pub name: String,
    /// Distinct teammates pulled back — the number worth quoting.
    pub distinct: i64,
    pub total: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Stomp {
    pub stomper_id: i64,
    pub stomper: String,
    pub victim_id: i64,
    pub victim: String,
    pub stomps: i64,
    pub secs_lost: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct CastEffect {
    pub category: String,
    /// Who the effect came off, when the event records a target.
    pub victim: Option<String>,
    pub stacks: i64,
}

/// The biggest single cast of the night.
///
/// Ranked by how many buff/debuff effects it touched, not by effect stacks: one
/// regeneration state can be twenty stacked instances, and counting those made a
/// single well-fed medic look like half an enemy team. Ties go to the cast that
/// hit more players, then to the earlier one.
#[derive(Debug, Clone, Serialize)]
pub struct BestCast {
    pub user_id: i64,
    pub name: String,
    /// Effects touched: buffs stripped (Neutralize) or debuffs cured.
    pub total: i64,
    pub stacks: i64,
    pub victims: i64,
    pub device_id: i64,
    pub device: String,
    pub instance_id: i64,
    pub map: Option<String>,
    /// Minutes into the match.
    pub minute: Option<i64>,
    pub effects: Vec<CastEffect>,
}

/// One delivery that pulled several teammates back at once.
#[derive(Debug, Clone, Serialize)]
pub struct BestSave {
    pub user_id: i64,
    pub name: String,
    pub saved: i64,
    pub targets: Vec<String>,
    pub device_id: i64,
    pub device: String,
    pub instance_id: i64,
    pub map: Option<String>,
    pub minute: Option<i64>,
}

/// Who lined up with whom, and who kept winning.
///
/// No per-player record table: every number it would show is already on the
/// per-player table above, and repeating it invited the two to drift apart.
#[derive(Debug, Clone, Serialize)]
pub struct Teams {
    /// Pairs that shared a side more than once — two people who played one match
    /// together are not a partnership.
    pub duos: Vec<Duo>,
    /// Wins per side (`{"1": 9, "2": 6}`).
    pub side_wins: BTreeMap<i64, i64>,
    pub decided_matches: i64,
    pub undecided_matches: i64,
    pub biggest_lineup: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Duo {
    pub a_id: i64,
    pub a: String,
    pub b_id: i64,
    pub b: String,
    pub games: i64,
    pub wins: i64,
    pub win_pct: f64,
}

/// A line of prose with the player names still separable, so the page can link
/// them instead of the server shipping HTML.
#[derive(Debug, Clone, Serialize)]
pub struct Highlight {
    pub segments: Vec<Segment>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum Segment {
    Text(String),
    Player(PlayerRef),
}

#[derive(Debug, Clone, Serialize)]
pub struct PlayerRef {
    pub user_id: i64,
    pub name: String,
}

/// One night, in full.
#[derive(Debug, Clone, Serialize)]
pub struct PvpReport {
    /// `YYYY-MM-DD`, UTC.
    pub date: String,
    /// The queues this night actually hosted, with their names.
    pub queues: Vec<QueueUsed>,
    /// PvP matches that day, before the "does it look like a match" floors —
    /// the difference between "nothing was played" and "nothing was recorded".
    pub candidate_matches: i64,
    /// True when matches happened but carry no per-player statistics. The stat
    /// sync does not reach back indefinitely, so older nights land here.
    pub no_stats: bool,
    pub matches: Vec<MatchLine>,
    pub match_count: i64,
    pub player_count: i64,
    pub totals: Stats,
    /// Player-hours: summed time on the field, not wall-clock session length.
    pub player_hours: f64,
    /// `HH:MM` UTC of the first and last match.
    pub first_match: Option<String>,
    pub last_match: Option<String>,
    #[serde(flatten)]
    pub boards: Boards,
    pub class_boards: Vec<ClassBoards>,
    pub players: Vec<PlayerLine>,
    /// `None` when the night predates device recording (recording began
    /// server-side in August 2026), so the page omits those sections instead of
    /// rendering empty ones.
    pub devices: Option<Devices>,
    pub teams: Teams,
    pub highlights: Vec<Highlight>,
}

/// A queue a night actually hosted, with its own name and match count.
///
/// Names come from the game's string table (`ga_queues.name_msg_id`), never from
/// a list kept here: a queue the operators rename or add tomorrow is reported
/// with whatever the client calls it then.
#[derive(Debug, Clone, Serialize)]
pub struct QueueUsed {
    pub code: String,
    pub label: String,
    pub matches: i64,
}

/// One line of the report index.
#[derive(Debug, Clone, Serialize)]
pub struct ReportSummary {
    pub date: String,
    pub matches: i64,
    pub players: i64,
    pub kills: i64,
    pub healing: i64,
    pub first_match: String,
    pub last_match: String,
    /// The queues played that night, in the order they appear in the archive.
    pub queues: Vec<QueueUsed>,
    /// The night's top killer, for the index's one-line summary.
    pub top: Option<BoardRow>,
}

/// The archive's leaderboards: the same cards a night gets, summed over every
/// PvP match the snapshot holds.
///
/// Cheap enough to compute from scratch on a cache miss — the whole PvP archive
/// is a few hundred matches — but it rides in the index rather than on its own
/// endpoint because the page that shows it is the page that lists the nights.
#[derive(Debug, Clone, Serialize)]
pub struct AllTime {
    pub matches: i64,
    pub player_count: i64,
    /// The first night on record, so the page can say what "all time" covers.
    pub since: Option<String>,
    pub boards: Vec<Board>,
    pub kd_board: Vec<BoardRow>,
    pub wins_board: Vec<BoardRow>,
    pub class_boards: Vec<ClassBoards>,
}

/// The index, optionally narrowed to one queue.
#[derive(Debug, Clone, Serialize)]
pub struct ReportIndex {
    /// The queue the list is narrowed to, when it is.
    pub queue: Option<String>,
    /// Every queue the reports cover, for the filter's own options.
    pub queues: Vec<QueueUsed>,
    pub reports: Vec<ReportSummary>,
    pub latest: Option<String>,
    /// The archive's boards, narrowed by the same queue filter as the list.
    /// `None` when no match in the snapshot has statistics yet.
    pub all_time: Option<AllTime>,
}

#[derive(Debug, thiserror::Error)]
pub enum ReportError {
    #[error("the statistics database is not configured")]
    NotConfigured,
    #[error("report query failed: {0}")]
    Query(#[from] sqlx::Error),
}

/// Reports, with a short-lived cache.
///
/// The snapshot behind them is republished every few minutes, so a report cannot
/// change faster than the TTL anyway; the cache turns a shared link — or a crawl
/// — into one computation per night per window.
pub struct ReportService {
    stats: StatsSource,
    ttl: Duration,
    index: Mutex<Option<(Instant, Arc<IndexData>)>>,
    reports: Mutex<HashMap<String, (Instant, Arc<PvpReport>)>>,
}

impl ReportService {
    /// How many nights the cache holds before it is swept. A crawl through the
    /// archive would otherwise keep every report alive for the process's life.
    const CACHE_NIGHTS: usize = 64;

    pub fn new(stats: impl Into<StatsSource>, ttl: Duration) -> Self {
        Self {
            stats: stats.into(),
            ttl,
            index: Mutex::new(None),
            reports: Mutex::new(HashMap::new()),
        }
    }

    async fn pool(&self) -> Result<SqlitePool, ReportError> {
        self.stats.pool().await.ok_or(ReportError::NotConfigured)
    }

    /// The nights that have a report, newest first, optionally narrowed to one
    /// queue.
    ///
    /// The cache holds the per-(night, queue) aggregates; the filter is applied
    /// afterwards, so narrowing the list costs no extra query and every queue
    /// filter is as cheap as the unfiltered one.
    pub async fn index(&self, queue: Option<&str>) -> Result<ReportIndex, ReportError> {
        let data = {
            let cached = self.index.lock().await;
            match cached.as_ref() {
                Some((at, value)) if at.elapsed() < self.ttl => Some(Arc::clone(value)),
                _ => None,
            }
        };
        let data = match data {
            Some(data) => data,
            None => {
                let pool = self.pool().await?;
                let fresh = Arc::new(index_data(&pool).await?);
                *self.index.lock().await = Some((Instant::now(), Arc::clone(&fresh)));
                fresh
            }
        };

        let queue = queue.map(str::to_string);
        let reports = data.summaries(queue.as_deref());
        Ok(ReportIndex {
            latest: reports.first().map(|report| report.date.clone()),
            all_time: data.all_time_index(queue.as_deref()),
            queue,
            queues: data.queues(),
            reports,
        })
    }

    /// One night, or `None` when no PvP match was played on that date.
    ///
    /// A date that is not a date is `None` too: the caller answers 404, which is
    /// what a night with nothing on it gets as well.
    pub async fn report(&self, date: &str) -> Result<Option<Arc<PvpReport>>, ReportError> {
        if calendar::bounds(date).is_none() {
            return Ok(None);
        }
        if let Some((at, value)) = self.reports.lock().await.get(date)
            && at.elapsed() < self.ttl
        {
            return Ok(Some(Arc::clone(value)));
        }

        let pool = self.pool().await?;
        let Some(report) = build_report(&pool, date).await? else {
            return Ok(None);
        };
        let report = Arc::new(report);

        let mut cache = self.reports.lock().await;
        if cache.len() >= Self::CACHE_NIGHTS {
            let ttl = self.ttl;
            cache.retain(|_, (at, _)| at.elapsed() < ttl);
            if cache.len() >= Self::CACHE_NIGHTS {
                cache.clear();
            }
        }
        cache.insert(date.to_string(), (Instant::now(), Arc::clone(&report)));
        Ok(Some(report))
    }
}

/// The index, per night and per queue.
///
/// One night's numbers depend on which queue it is being read for — a filter for
/// mercenary games must not count that evening's duels — so the aggregates are
/// kept per (date, queue) and summed on the way out. Kept in the cache in this
/// shape rather than as finished rows: the filter is a query parameter, and
/// caching one row list per queue combination would cache the same work twice.
///
/// Two queries for the whole archive. The first finds the instances that count as
/// real matches — the same floors `build_report` applies, so the index cannot
/// advertise a night the report then discards. The second aggregates them per
/// (match, player), which is where the player count, the kill and healing totals
/// and the top killer all come from.
#[derive(Debug, Default)]
struct IndexData {
    /// date -> queue code -> that queue's night
    days: BTreeMap<String, BTreeMap<String, QueueNight>>,
    /// queue code -> name, for the filter's options
    labels: BTreeMap<String, String>,
    names: Names,
    /// The archive's totals, kept per queue for the same reason the night rows
    /// are: the page can be filtered, and a board that ignored the filter would
    /// be a different report wearing the same heading.
    all_time: AllTimeData,
}

/// The whole archive, per queue, before the filter is known.
#[derive(Debug, Default)]
struct AllTimeData {
    /// queue code -> each player's totals in it
    per: BTreeMap<String, BTreeMap<i64, Night>>,
    /// queue code -> class -> each player's totals on that class
    per_class: BTreeMap<String, BTreeMap<&'static str, BTreeMap<i64, Night>>>,
    /// queue code -> everyone who played it
    players: BTreeMap<String, HashSet<i64>>,
}

/// The archive's totals folded down to the queues the reader asked for.
type Folded = (
    BTreeMap<i64, Night>,
    BTreeMap<&'static str, BTreeMap<i64, Night>>,
);

impl AllTimeData {
    /// Fold the queues the reader asked for into one set of totals. Empty when
    /// nobody has played them, which is what "no boards yet" looks like.
    fn fold(&self, queue: Option<&str>) -> Folded {
        let wanted = |code: &String| queue.is_none_or(|asked| code == asked);
        let mut per: BTreeMap<i64, Night> = BTreeMap::new();
        let mut per_class: BTreeMap<&'static str, BTreeMap<i64, Night>> = BTreeMap::new();
        for (code, by_user) in self.per.iter().filter(|(code, _)| wanted(code)) {
            for (user_id, night) in by_user {
                per.entry(*user_id).or_default().absorb(night);
            }
            let Some(by_class) = self.per_class.get(code) else {
                continue;
            };
            for (class, players) in by_class {
                let into = per_class.entry(class).or_default();
                for (user_id, night) in players {
                    into.entry(*user_id).or_default().absorb(night);
                }
            }
        }
        (per, per_class)
    }

    fn players(&self, queue: Option<&str>) -> HashSet<i64> {
        self.players
            .iter()
            .filter(|(code, _)| queue.is_none_or(|asked| code.as_str() == asked))
            .flat_map(|(_, users)| users.iter().copied())
            .collect()
    }
}

/// One night of one queue.
#[derive(Debug, Default)]
struct QueueNight {
    matches: i64,
    kills: i64,
    healing: i64,
    first: i64,
    last: i64,
    players: HashSet<i64>,
    kills_by_user: HashMap<i64, i64>,
}

async fn index_data(pool: &SqlitePool) -> Result<IndexData, sqlx::Error> {
    let instances: Vec<(i64, i64, String, String)> = sqlx::query(&format!(
        "SELECT i.instance_id AS id, i.started_at AS started_at,
                COALESCE(q.name, '') AS queue,
                COALESCE((SELECT MAX(mt.message) FROM asm_data_set_msg_translations mt
                           WHERE mt.msg_id = q.name_msg_id), q.name, '') AS queue_label
           FROM ga_instances i
           LEFT JOIN ga_queues q ON q.queue_id = i.queue_id
          WHERE i.queue_id IN (SELECT queue_id FROM ga_queues WHERE name IN ({}))
            AND COALESCE(i.outcome, '') NOT IN ({})
            AND i.started_at IS NOT NULL
            AND EXISTS ({})
          ORDER BY i.started_at",
        queue_list(),
        excluded_list(),
        real_match_predicate(),
    ))
    .fetch_all(pool)
    .await?
    .iter()
    .map(|row| {
        (
            int(row, "id"),
            row.try_get::<Option<i64>, _>("started_at")
                .ok()
                .flatten()
                .unwrap_or(0),
            text(row, "queue").unwrap_or_default(),
            text(row, "queue_label").unwrap_or_default(),
        )
    })
    .collect();

    let mut data = IndexData::default();
    if instances.is_empty() {
        return Ok(data);
    }

    // Where each instance belongs, so the per-player aggregate can be filed
    // without a second lookup by queue.
    let mut place: HashMap<i64, (String, String)> = HashMap::new();
    for (id, started, queue, label) in &instances {
        let date = calendar::day(*started);
        let label = if label.is_empty() { queue } else { label };
        let entry = data
            .days
            .entry(date.clone())
            .or_default()
            .entry(queue.clone())
            .or_insert_with(|| QueueNight {
                first: *started,
                last: *started,
                ..QueueNight::default()
            });
        entry.matches += 1;
        entry.first = entry.first.min(*started);
        entry.last = entry.last.max(*started);
        data.labels.insert(queue.clone(), label.clone());
        place.insert(*id, (date, queue.clone()));
    }

    let ids: Vec<i64> = instances.iter().map(|(id, _, _, _)| *id).collect();
    let per_player = sqlx::query(&format!(
        "SELECT s.instance_id AS instance_id, s.user_id AS user_id,
                SUM(COALESCE(s.kills, 0)) AS kills,
                SUM(COALESCE(s.healing, 0)) AS healing
           FROM ga_match_player_stats s
          WHERE s.instance_id IN ({})
            AND {play}
          GROUP BY s.instance_id, s.user_id",
        placeholders(ids.len()),
        play = counts_as_play_sql("s"),
    ))
    .bind_all(&ids)
    .fetch_all(pool)
    .await?;

    let mut users: HashSet<i64> = HashSet::new();
    for row in &per_player {
        let Some((date, queue)) = place.get(&int(row, "instance_id")) else {
            continue;
        };
        let user_id = int(row, "user_id");
        let Some(night) = data
            .days
            .get_mut(date)
            .and_then(|by_queue| by_queue.get_mut(queue))
        else {
            continue;
        };
        night.players.insert(user_id);
        let kills = int(row, "kills");
        night.kills += kills;
        night.healing += int(row, "healing");
        *night.kills_by_user.entry(user_id).or_insert(0) += kills;
        users.insert(user_id);
    }

    // ---- the archive's own boards ----
    // Same shape as one night's, summed over every match the snapshot holds, and
    // kept per queue so the page's filter reaches them too. Three queries: the
    // stat rows, who won what (which needs the match's winner, so it joins the
    // instance), and the suicides, which only ever existed in the events.
    let stats_rows = sqlx::query(&format!(
        "SELECT s.user_id AS user_id, s.character_id AS character_id,
                COALESCE(q.name, '') AS queue,
                SUM(COALESCE(s.kills, 0)) AS kills,
                SUM(COALESCE(s.deaths, 0)) AS deaths,
                SUM(COALESCE(s.assists, 0)) AS assists,
                SUM(COALESCE(s.damage_dealt, 0)) AS damage_dealt,
                SUM(COALESCE(s.damage_taken, 0)) AS damage_taken,
                SUM(COALESCE(s.healing, 0)) AS healing,
                SUM(COALESCE(s.obj_points, 0)) AS obj_points,
                SUM(COALESCE(s.bot_kills, 0)) AS bot_kills,
                SUM(COALESCE(s.beacons_destroyed, 0)) AS beacons_destroyed
           FROM ga_match_player_stats s
           JOIN ga_instances i ON i.instance_id = s.instance_id
           LEFT JOIN ga_queues q ON q.queue_id = i.queue_id
          WHERE s.instance_id IN ({ids}) AND {play}
          GROUP BY s.user_id, s.character_id, q.name",
        ids = placeholders(ids.len()),
        play = counts_as_play_sql("s"),
    ))
    .bind_all(&ids)
    .fetch_all(pool)
    .await?;

    let mut characters: HashSet<i64> = HashSet::new();
    for row in &stats_rows {
        if let Some(character_id) = row.try_get::<Option<i64>, _>("character_id").ok().flatten() {
            characters.insert(character_id);
        }
    }
    let class_of = classes(pool, &characters).await?;

    for row in &stats_rows {
        let user_id = int(row, "user_id");
        let queue = text(row, "queue").unwrap_or_default();
        let stats = Stats {
            kills: int(row, "kills"),
            deaths: int(row, "deaths"),
            assists: int(row, "assists"),
            damage_dealt: int(row, "damage_dealt"),
            damage_taken: int(row, "damage_taken"),
            healing: int(row, "healing"),
            obj_points: int(row, "obj_points"),
            bot_kills: int(row, "bot_kills"),
            beacons_destroyed: int(row, "beacons_destroyed"),
            suicides: 0,
        };
        data.all_time
            .per
            .entry(queue.clone())
            .or_default()
            .entry(user_id)
            .or_default()
            .stats
            .add(&stats);
        data.all_time
            .players
            .entry(queue.clone())
            .or_default()
            .insert(user_id);
        // A class tab only exists for a character the game recognises; the row
        // still counts toward Overall.
        if let Some(class) = character_id_of(row).and_then(|id| class_of.get(&id).copied()) {
            data.all_time
                .per_class
                .entry(queue)
                .or_default()
                .entry(class)
                .or_default()
                .entry(user_id)
                .or_default()
                .stats
                .add(&stats);
        }
        users.insert(user_id);
    }

    // Games and wins. A player who swapped class mid-match is still one game, and
    // one win, so the counting is done per (player, match) here and per
    // (class, player, match) on a class tab — the same rule the nightly report
    // applies to its stints.
    let game_rows = sqlx::query(&format!(
        "SELECT s.user_id AS user_id, s.character_id AS character_id,
                s.instance_id AS instance_id, COALESCE(q.name, '') AS queue,
                MAX(CASE WHEN i.winning_task_force IS NOT NULL
                          AND s.task_force = i.winning_task_force THEN 1 ELSE 0 END) AS won
           FROM ga_match_player_stats s
           JOIN ga_instances i ON i.instance_id = s.instance_id
           LEFT JOIN ga_queues q ON q.queue_id = i.queue_id
          WHERE s.instance_id IN ({ids}) AND {play}
          GROUP BY s.user_id, s.character_id, s.instance_id",
        ids = placeholders(ids.len()),
        play = counts_as_play_sql("s"),
    ))
    .bind_all(&ids)
    .fetch_all(pool)
    .await?;

    let mut counted: HashSet<(String, i64, i64)> = HashSet::new();
    let mut counted_class: HashSet<(String, &'static str, i64, i64)> = HashSet::new();
    for row in &game_rows {
        let user_id = int(row, "user_id");
        let instance_id = int(row, "instance_id");
        let queue = text(row, "queue").unwrap_or_default();
        let won = int(row, "won");
        if counted.insert((queue.clone(), user_id, instance_id)) {
            let night = data
                .all_time
                .per
                .entry(queue.clone())
                .or_default()
                .entry(user_id)
                .or_default();
            night.games += 1;
            night.wins += won;
        }
        if let Some(class) = character_id_of(row).and_then(|id| class_of.get(&id).copied())
            && counted_class.insert((queue.clone(), class, user_id, instance_id))
        {
            let night = data
                .all_time
                .per_class
                .entry(queue)
                .or_default()
                .entry(class)
                .or_default()
                .entry(user_id)
                .or_default();
            night.games += 1;
            night.wins += won;
        }
    }

    // Suicides, which no stat row carries — per match, so they can be filed under
    // the queue that match was played in.
    for (user_id, character_id, instance_id, count) in suicide_counts_by_match(pool, &ids).await? {
        let Some((date, queue)) = place.get(&instance_id) else {
            continue;
        };
        let _ = date;
        // Same rule as the nightly report: a player the roster does not list does
        // not get a row, however they died.
        if let Some(night) = data
            .all_time
            .per
            .get_mut(queue)
            .and_then(|by_user| by_user.get_mut(&user_id))
        {
            night.stats.suicides += count;
        }
        if let Some(class) = character_id.and_then(|id| class_of.get(&id).copied())
            && let Some(night) = data
                .all_time
                .per_class
                .get_mut(queue)
                .and_then(|by_class| by_class.get_mut(class))
                .and_then(|by_user| by_user.get_mut(&user_id))
        {
            night.stats.suicides += count;
        }
    }

    data.names = usernames(pool, &users).await?;
    Ok(data)
}

/// The `character_id` on an aggregate row, if it has one.
fn character_id_of(row: &SqliteRow) -> Option<i64> {
    row.try_get::<Option<i64>, _>("character_id").ok().flatten()
}

/// Suicides per match rather than per player: the archive's boards are filed by
/// queue, and only the match knows which queue it was. See [`suicide_counts`] for
/// what counts as one.
async fn suicide_counts_by_match(
    pool: &SqlitePool,
    ids: &[i64],
) -> Result<Vec<(i64, Option<i64>, i64, i64)>, sqlx::Error> {
    if ids.is_empty() || !table_exists(pool, "ga_match_events").await? {
        return Ok(Vec::new());
    }
    let rows = sqlx::query(&format!(
        "SELECT target_user_id AS user_id, target_character_id AS character_id,
                instance_id, COUNT(*) AS n
           FROM ga_match_events
          WHERE instance_id IN ({})
            AND {predicate}
          GROUP BY target_user_id, target_character_id, instance_id",
        placeholders(ids.len()),
        predicate = suicide_predicate(),
    ))
    .bind_all(ids)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .iter()
        .map(|row| {
            (
                int(row, "user_id"),
                character_id_of(row),
                int(row, "instance_id"),
                int(row, "n"),
            )
        })
        .collect())
}

impl IndexData {
    /// The archive's boards, narrowed to the same queue the list is.
    fn all_time_index(&self, queue: Option<&str>) -> Option<AllTime> {
        let (per, per_class) = self.all_time.fold(queue);
        if per.is_empty() {
            return None;
        }
        // The archive's boards need the archive's dates: the night rows already
        // know how many matches each queue ran and when the first one was.
        let mut matches = 0;
        let mut since: Option<String> = None;
        for (date, by_queue) in &self.days {
            for (code, night) in by_queue {
                if queue.is_some_and(|asked| code != asked) {
                    continue;
                }
                matches += night.matches;
                since = Some(match since {
                    Some(earliest) if earliest <= *date => earliest,
                    _ => date.clone(),
                });
            }
        }

        // No class list on these rows: over the whole archive nearly everyone has
        // played all four classes, so the icons say "yes, again" on every line and
        // the space they take is better spent on the numbers.
        let boards = boards_for(&per, &self.names, None);
        let (boards, kd_board, wins_board) = (boards.boards, boards.kd_board, boards.wins_board);

        Some(AllTime {
            matches,
            player_count: self.all_time.players(queue).len() as i64,
            since,
            boards,
            kd_board,
            wins_board,
            class_boards: class_tabs(&per_class, &self.names),
        })
    }

    /// The night rows, newest first, optionally narrowed to one queue.
    fn summaries(&self, queue: Option<&str>) -> Vec<ReportSummary> {
        let mut out: Vec<ReportSummary> = self
            .days
            .iter()
            .filter_map(|(date, by_queue)| {
                let chosen: Vec<(&String, &QueueNight)> = by_queue
                    .iter()
                    .filter(|(code, _)| queue.is_none_or(|wanted| *code == wanted))
                    .collect();
                if chosen.is_empty() {
                    return None;
                }

                let mut matches = 0;
                let mut kills = 0;
                let mut healing = 0;
                let mut first = i64::MAX;
                let mut last = i64::MIN;
                let mut players: HashSet<i64> = HashSet::new();
                let mut kills_by_user: HashMap<i64, i64> = HashMap::new();
                for (_, night) in &chosen {
                    matches += night.matches;
                    kills += night.kills;
                    healing += night.healing;
                    first = first.min(night.first);
                    last = last.max(night.last);
                    players.extend(night.players.iter().copied());
                    for (user_id, value) in &night.kills_by_user {
                        *kills_by_user.entry(*user_id).or_insert(0) += value;
                    }
                }

                Some(ReportSummary {
                    top: kills_by_user
                        .iter()
                        .filter(|(_, kills)| **kills > 0)
                        // Ties go to the lower user id, so the line does not
                        // flicker between two joint leaders on hash order.
                        .max_by_key(|(user_id, kills)| (**kills, std::cmp::Reverse(**user_id)))
                        .map(|(user_id, kills)| BoardRow {
                            user_id: *user_id,
                            name: self.names.get(user_id),
                            value: *kills as f64,
                            classes: Vec::new(),
                        }),
                    matches,
                    players: players.len() as i64,
                    kills,
                    healing,
                    first_match: calendar::clock(first),
                    last_match: calendar::clock(last),
                    queues: chosen
                        .iter()
                        .map(|(code, night)| QueueUsed {
                            code: (*code).clone(),
                            label: self
                                .labels
                                .get(*code)
                                .cloned()
                                .unwrap_or_else(|| (*code).clone()),
                            matches: night.matches,
                        })
                        .collect(),
                    date: date.clone(),
                })
            })
            .collect();

        out.sort_by(|a, b| b.date.cmp(&a.date));
        out.truncate(INDEX_LIMIT);
        out
    }

    /// Every queue the reports cover, for the filter's options.
    fn queues(&self) -> Vec<QueueUsed> {
        self.labels
            .iter()
            .map(|(code, label)| QueueUsed {
                code: code.clone(),
                label: label.clone(),
                matches: self
                    .days
                    .values()
                    .filter_map(|by_queue| by_queue.get(code))
                    .map(|night| night.matches)
                    .sum(),
            })
            .collect()
    }
}

/// One stint: a player's stats for one character in one match. Several can exist
/// per (match, player) when they reconnected; see the module docs.
#[derive(Debug, Clone)]
struct Stint {
    user_id: i64,
    character_id: Option<i64>,
    task_force: Option<i64>,
    seconds: f64,
    /// The longest single stint, which is what decides the side a player is
    /// counted on (a few seconds on one side before settling on the other is not
    /// somebody who played both).
    longest: f64,
    stats: Stats,
}

#[derive(Debug, Clone)]
struct Instance {
    id: i64,
    map: String,
    queue: String,
    queue_label: String,
    started_at: i64,
    sealed_at: Option<i64>,
    outcome: Option<String>,
    winning_task_force: Option<i64>,
}

/// One player's — or one class's — running total for the night.
#[derive(Debug, Clone, Default)]
struct Night {
    stats: Stats,
    games: i64,
    wins: i64,
    seconds: f64,
}

impl Night {
    /// Fold one set of totals into another — a queue's night into the archive's,
    /// or a night into the filter the reader asked for.
    ///
    /// [`Stats::add`] deliberately stops short of suicides: they come from the
    /// events rather than from any stat row, so no stint carries them. They are
    /// carried here instead, which is the one place that knows both sides are
    /// already complete.
    fn absorb(&mut self, other: &Night) {
        self.stats.add(&other.stats);
        self.stats.suicides += other.stats.suicides;
        self.games += other.games;
        self.wins += other.wins;
        self.seconds += other.seconds;
    }

    fn kd(&self) -> f64 {
        if self.stats.deaths == 0 {
            self.stats.kills as f64
        } else {
            self.stats.kills as f64 / self.stats.deaths as f64
        }
    }
}

fn queue_list() -> String {
    crate::match_detail::PVP_QUEUES
        .iter()
        .map(|code| format!("'{code}'"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn excluded_list() -> String {
    EXCLUDED_OUTCOMES
        .iter()
        .map(|outcome| format!("'{outcome}'"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn placeholders(count: usize) -> String {
    std::iter::repeat_n("?", count)
        .collect::<Vec<_>>()
        .join(",")
}

/// "This stat row is play, not bookkeeping." A ghost row has every counting
/// column at zero, and counting one would pad the roster and the player count.
///
/// One definition, used by the match floors and the index's per-player aggregate;
/// the roster merge applies the same rule through [`Stats::counts_as_play`]. A
/// night's player count therefore cannot disagree with its table.
fn counts_as_play_sql(alias: &str) -> String {
    format!(
        "(COALESCE({alias}.kills, 0) <> 0 OR COALESCE({alias}.damage_dealt, 0) <> 0
          OR COALESCE({alias}.damage_taken, 0) <> 0 OR COALESCE({alias}.healing, 0) <> 0
          OR COALESCE({alias}.obj_points, 0) <> 0 OR COALESCE({alias}.deaths, 0) <> 0)"
    )
}

/// `EXISTS (...)` for a real match: at least [`MIN_MATCH_PLAYERS`] distinct
/// players with play on the board, and at least [`MIN_MATCH_KILLS`] kills between
/// them. Ghost rows do not count toward either.
fn real_match_predicate() -> String {
    format!(
        "SELECT 1 FROM ga_match_player_stats s
          WHERE s.instance_id = i.instance_id
            AND {play}
          GROUP BY s.instance_id
         HAVING COUNT(DISTINCT s.user_id) >= {MIN_MATCH_PLAYERS}
                AND SUM(COALESCE(s.kills, 0)) >= {MIN_MATCH_KILLS}",
        play = counts_as_play_sql("s"),
    )
}

/// Bind a list of ids into an `IN (?, ?, ...)` clause.
///
/// sqlx has no variadic bind, so this is a two-line extension trait rather than a
/// loop at every call site; the placeholder count always comes from the same
/// slice length that is bound here.
trait BindAll<'q> {
    fn bind_all(self, ids: &'q [i64]) -> Self;
}

impl<'q> BindAll<'q> for sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments<'q>> {
    fn bind_all(mut self, ids: &'q [i64]) -> Self {
        for id in ids {
            self = self.bind(id);
        }
        self
    }
}

fn int(row: &SqliteRow, column: &str) -> i64 {
    if let Ok(Some(value)) = row.try_get::<Option<i64>, _>(column) {
        return value;
    }
    if let Ok(Some(value)) = row.try_get::<Option<f64>, _>(column) {
        return value.round() as i64;
    }
    0
}

fn real(row: &SqliteRow, column: &str) -> f64 {
    if let Ok(Some(value)) = row.try_get::<Option<f64>, _>(column) {
        return value;
    }
    if let Ok(Some(value)) = row.try_get::<Option<i64>, _>(column) {
        return value as f64;
    }
    0.0
}

fn text(row: &SqliteRow, column: &str) -> Option<String> {
    row.try_get::<Option<String>, _>(column).ok().flatten()
}

async fn table_exists(pool: &SqlitePool, table: &str) -> Result<bool, sqlx::Error> {
    let found: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?")
            .bind(table)
            .fetch_optional(pool)
            .await?;
    Ok(found.is_some())
}

/// Usernames for a set of ids. A player with no row still gets a name, so a
/// report never shows a blank cell where a name belongs.
#[derive(Debug, Clone, Default)]
struct Names(HashMap<i64, String>);

impl Names {
    fn get(&self, user_id: &i64) -> String {
        self.0
            .get(user_id)
            .cloned()
            .unwrap_or_else(|| format!("player #{user_id}"))
    }
}

async fn usernames(pool: &SqlitePool, ids: &HashSet<i64>) -> Result<Names, sqlx::Error> {
    if ids.is_empty() {
        return Ok(Names::default());
    }
    let ids: Vec<i64> = ids.iter().copied().collect();
    let rows = sqlx::query(&format!(
        "SELECT id, username FROM ga_users WHERE id IN ({})",
        placeholders(ids.len())
    ))
    .bind_all(&ids)
    .fetch_all(pool)
    .await?;

    Ok(Names(
        rows.iter()
            .filter_map(|row| {
                let id = row.try_get::<i64, _>("id").ok()?;
                let name = text(row, "username")?.trim().to_string();
                (!name.is_empty()).then_some((id, name))
            })
            .collect(),
    ))
}

/// `character_id -> class name` for the characters who played tonight. A
/// character row that has vanished (or a profile id the game has never used)
/// counts toward no class, rather than toward a guess.
async fn classes(
    pool: &SqlitePool,
    characters: &HashSet<i64>,
) -> Result<HashMap<i64, &'static str>, sqlx::Error> {
    if characters.is_empty() {
        return Ok(HashMap::new());
    }
    let ids: Vec<i64> = characters.iter().copied().collect();
    let rows = sqlx::query(&format!(
        "SELECT id, profile_id FROM ga_characters WHERE id IN ({})",
        placeholders(ids.len())
    ))
    .bind_all(&ids)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .iter()
        .filter_map(|row| {
            let id = int(row, "id");
            let profile_id = int(row, "profile_id");
            let class = CLASS_BY_PROFILE
                .iter()
                .find(|(known, _)| *known == profile_id)
                .map(|(_, name)| *name)?;
            Some((id, class))
        })
        .collect())
}

/// Suicides, per player and per character, for one set of matches:
/// `(user_id, character_id, count)`.
///
/// A suicide is a death that the game did not credit to a killer, and the game
/// server says so in exactly two places, both in `ga_match_events`:
///
/// * **`DEATH`** — a player died and no `KILL` claimed the death within a
///   second. Falling out of the world, a damaging volume, or splash nobody was
///   credited for; the event carries only the victim, by design.
/// * **`KILL` with `flags & 1`** (`kFlagSelfKill` in the server's
///   `MatchStats.hpp`) — the game resolved the killer as the victim: their own
///   grenade, mine or turret, and fall damage, which the engine routes through
///   the pawn itself. `actor` and `target` are the same player on these rows,
///   but the flag is the marker to read: it is what the server sets when it
///   means "self-inflicted", and it is the only thing that survives a future
///   change in how the actor is filled in.
///
/// Both kinds land on the victim's own row, and a `KILL` consumes the pending
/// `DEATH` server-side, so a death is never counted twice.
///
/// The one caveat is inherited from `DEATH` being "uncredited" rather than
/// "self-inflicted": a friendly-fire death nobody was credited for lands here
/// too. Small enough not to matter, and there is nothing else on the row that
/// would tell the two apart.
/// The two event shapes that are a suicide, as a SQL predicate over
/// `ga_match_events`. See [`suicide_counts`] for what each shape means.
fn suicide_predicate() -> &'static str {
    "target_user_id IS NOT NULL
       AND (event_type = 'DEATH'
            OR (event_type = 'KILL' AND (COALESCE(flags, 0) & 1) <> 0))"
}

async fn suicide_counts(
    pool: &SqlitePool,
    ids: &[i64],
) -> Result<Vec<(i64, Option<i64>, i64)>, sqlx::Error> {
    if ids.is_empty() || !table_exists(pool, "ga_match_events").await? {
        return Ok(Vec::new());
    }
    let rows = sqlx::query(&format!(
        "SELECT target_user_id AS user_id, target_character_id AS character_id,
                COUNT(*) AS n
           FROM ga_match_events
          WHERE instance_id IN ({})
            AND {predicate}
          GROUP BY target_user_id, target_character_id",
        placeholders(ids.len()),
        predicate = suicide_predicate(),
    ))
    .bind_all(ids)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .iter()
        .map(|row| {
            (
                int(row, "user_id"),
                row.try_get::<Option<i64>, _>("character_id").ok().flatten(),
                int(row, "n"),
            )
        })
        .filter(|(_, _, count)| *count > 0)
        .collect())
}

async fn build_report(pool: &SqlitePool, date: &str) -> Result<Option<PvpReport>, sqlx::Error> {
    let Some((start, end)) = calendar::bounds(date) else {
        return Ok(None);
    };

    let candidates: Vec<Instance> = sqlx::query(&format!(
        "SELECT i.instance_id AS id,
                COALESCE(m.label, i.map_name) AS map,
                COALESCE(q.name, '') AS queue,
                -- The queue's own name from the client's string table; the short
                -- code is the fallback when it has no translation.
                COALESCE((SELECT MAX(mt.message) FROM asm_data_set_msg_translations mt
                           WHERE mt.msg_id = q.name_msg_id), q.name, '') AS queue_label,
                i.started_at, i.sealed_at, i.outcome, i.winning_task_force
           FROM ga_instances i
           LEFT JOIN (
               -- One row per map name: map_game_info has no unique constraint on
               -- it, so a friendly-name join can otherwise fan a match out.
               SELECT mg.map_name AS name, MAX(mt.message) AS label
                 FROM map_game_info mg
                 LEFT JOIN asm_data_set_msg_translations mt ON mt.msg_id = mg.friendly_name_msg_id
                GROUP BY mg.map_name
           ) m ON m.name = i.map_name
           LEFT JOIN ga_queues q ON q.queue_id = i.queue_id
          WHERE i.started_at >= ? AND i.started_at < ?
            AND q.name IN ({})
            AND COALESCE(i.outcome, '') NOT IN ({})
          ORDER BY i.started_at, i.instance_id",
        queue_list(),
        excluded_list(),
    ))
    .bind(start)
    .bind(end)
    .fetch_all(pool)
    .await?
    .iter()
    .map(|row| Instance {
        id: int(row, "id"),
        map: text(row, "map").unwrap_or_default(),
        queue: text(row, "queue").unwrap_or_default(),
        queue_label: text(row, "queue_label").unwrap_or_default(),
        started_at: int(row, "started_at"),
        sealed_at: row.try_get::<Option<i64>, _>("sealed_at").ok().flatten(),
        outcome: text(row, "outcome"),
        winning_task_force: row
            .try_get::<Option<i64>, _>("winning_task_force")
            .ok()
            .flatten(),
    })
    .collect();

    if candidates.is_empty() {
        return Ok(None);
    }
    let candidate_matches = candidates.len() as i64;

    // ---- the roster: stints summed per (match, player, character) ----
    let ids: Vec<i64> = candidates.iter().map(|instance| instance.id).collect();
    let raw = sqlx::query(&format!(
        "SELECT instance_id, user_id, character_id, task_force, time_played_seconds,
                kills, deaths, assists, damage_dealt, damage_taken, healing,
                obj_points, bot_kills, beacons_destroyed
           FROM ga_match_player_stats
          WHERE instance_id IN ({})",
        placeholders(ids.len())
    ))
    .bind_all(&ids)
    .fetch_all(pool)
    .await?;

    let mut merged: HashMap<(i64, i64, Option<i64>), Stint> = HashMap::new();
    for row in &raw {
        let stats = Stats {
            kills: int(row, "kills"),
            deaths: int(row, "deaths"),
            assists: int(row, "assists"),
            damage_dealt: int(row, "damage_dealt"),
            damage_taken: int(row, "damage_taken"),
            healing: int(row, "healing"),
            obj_points: int(row, "obj_points"),
            bot_kills: int(row, "bot_kills"),
            beacons_destroyed: int(row, "beacons_destroyed"),
            // Not a stat-row column: filled from the events after the roster
            // is merged, once we know which matches count.
            suicides: 0,
        };
        if !stats.counts_as_play() {
            continue; // ghost row
        }
        let instance_id = int(row, "instance_id");
        let user_id = int(row, "user_id");
        let character_id = row.try_get::<Option<i64>, _>("character_id").ok().flatten();
        let seconds = real(row, "time_played_seconds");
        let task_force = row.try_get::<Option<i64>, _>("task_force").ok().flatten();

        let stint = merged
            .entry((instance_id, user_id, character_id))
            .or_insert_with(|| Stint {
                user_id,
                character_id,
                task_force,
                seconds: 0.0,
                longest: 0.0,
                stats: Stats::default(),
            });
        stint.stats.add(&stats);
        stint.seconds += seconds;
        if seconds > stint.longest {
            stint.longest = seconds;
            stint.task_force = task_force;
        }
    }

    let mut roster: HashMap<i64, Vec<Stint>> = HashMap::new();
    for ((instance_id, _, _), stint) in merged {
        roster.entry(instance_id).or_default().push(stint);
    }

    // ---- does it look like a match? ----
    let instances: Vec<Instance> = candidates
        .iter()
        .filter(|instance| {
            let Some(stints) = roster.get(&instance.id) else {
                return false;
            };
            let players: HashSet<i64> = stints.iter().map(|s| s.user_id).collect();
            players.len() >= MIN_MATCH_PLAYERS
                && stints.iter().map(|s| s.stats.kills).sum::<i64>() >= MIN_MATCH_KILLS
        })
        .cloned()
        .collect();

    if instances.is_empty() {
        // Matches happened, but nothing was recorded. Saying "no matches were
        // played" would be untrue; the stat sync does not reach back forever.
        return Ok(Some(empty_report(date, &candidates)));
    }
    let kept: HashSet<i64> = instances.iter().map(|instance| instance.id).collect();
    roster.retain(|instance_id, _| kept.contains(instance_id));

    // ---- names and classes ----
    let mut users: HashSet<i64> = HashSet::new();
    let mut characters: HashSet<i64> = HashSet::new();
    for stints in roster.values() {
        for stint in stints {
            users.insert(stint.user_id);
            if let Some(character_id) = stint.character_id {
                characters.insert(character_id);
            }
        }
    }
    let names = usernames(pool, &users).await?;
    let class_of = classes(pool, &characters).await?;

    // ---- per player and per class ----
    let mut per: BTreeMap<i64, Night> = BTreeMap::new();
    let mut per_class: BTreeMap<&'static str, BTreeMap<i64, Night>> = CLASSES
        .iter()
        .map(|class| (*class, BTreeMap::new()))
        .collect();

    for instance in &instances {
        let Some(stints) = roster.get(&instance.id) else {
            continue;
        };
        // Games and wins count once per player per match, however many classes
        // they played: a class switch is still one match, and counting rows
        // would inflate both and wreck every K/D.
        let mut counted_overall: HashSet<i64> = HashSet::new();
        let mut counted_class: HashSet<(&'static str, i64)> = HashSet::new();
        for stint in stints {
            let won = instance.winning_task_force.is_some()
                && instance.winning_task_force == stint.task_force;

            let overall = per.entry(stint.user_id).or_default();
            if counted_overall.insert(stint.user_id) {
                overall.games += 1;
                if won {
                    overall.wins += 1;
                }
            }
            overall.seconds += stint.seconds;
            overall.stats.add(&stint.stats);

            let Some(class) = stint.character_id.and_then(|id| class_of.get(&id).copied()) else {
                continue; // unknown profile: counts toward Overall, no class tab
            };
            let entry = per_class.entry(class).or_default();
            let by_class = entry.entry(stint.user_id).or_default();
            if counted_class.insert((class, stint.user_id)) {
                by_class.games += 1;
                if won {
                    by_class.wins += 1;
                }
            }
            by_class.seconds += stint.seconds;
            by_class.stats.add(&stint.stats);
        }
    }

    // ---- suicides ----
    // The one number on the page that no stat row carries: nothing in
    // `ga_match_player_stats` says a death went uncredited, so it has to come
    // from the events. Attributed per character, which is what lets a class tab
    // carry the board as well.
    let played: Vec<i64> = instances.iter().map(|instance| instance.id).collect();
    for (user_id, character_id, count) in suicide_counts(pool, &played).await? {
        // A player the roster does not list stays off the report, however they
        // died: the ghost rows were dropped for a reason, and a board cannot
        // introduce a name the per-player table does not have.
        let Some(night) = per.get_mut(&user_id) else {
            continue;
        };
        night.stats.suicides += count;
        let Some(class) = character_id.and_then(|id| class_of.get(&id).copied()) else {
            continue; // unknown profile, or no character on the event
        };
        if let Some(by_class) = per_class.get_mut(class)
            && let Some(night) = by_class.get_mut(&user_id)
        {
            night.stats.suicides += count;
        }
    }

    let mut totals = Stats::default();
    for night in per.values() {
        totals.add(&night.stats);
    }
    // `add` cannot carry them — they are not in any stint — so the night's
    // suicide total is summed separately rather than silently reading zero.
    totals.suicides = per.values().map(|night| night.stats.suicides).sum();
    let player_hours = per.values().map(|night| night.seconds).sum::<f64>() / 3600.0;

    // ---- matches ----
    let matches: Vec<MatchLine> = instances
        .iter()
        .map(|instance| {
            let stints = roster.get(&instance.id).cloned().unwrap_or_default();
            let mut match_totals = Stats::default();
            let mut side_players: BTreeMap<i64, BTreeSet<i64>> = BTreeMap::new();
            for stint in &stints {
                match_totals.add(&stint.stats);
                if let Some(side) = stint.task_force {
                    side_players.entry(side).or_default().insert(stint.user_id);
                }
            }
            let players: HashSet<i64> = stints.iter().map(|stint| stint.user_id).collect();
            let sides = if side_players.is_empty() {
                "—".to_string()
            } else {
                side_players
                    .values()
                    .map(|users| users.len().to_string())
                    .collect::<Vec<_>>()
                    .join(" v ")
            };
            let sealed = instance.sealed_at.unwrap_or(instance.started_at);
            MatchLine {
                instance_id: instance.id,
                map: instance.map.clone(),
                queue: instance.queue.clone(),
                queue_label: instance.queue_label.clone(),
                time: calendar::clock(instance.started_at),
                started_at: instance.started_at,
                minutes: round1(((sealed - instance.started_at).max(0) as f64) / 60.0),
                players: players.len() as i64,
                sides,
                kills: match_totals.kills,
                healing: match_totals.healing,
                outcome: instance.outcome.clone(),
                winning_task_force: instance.winning_task_force,
            }
        })
        .collect();

    // ---- leaderboards ----
    let boards = boards_for(&per, &names, Some(&class_plays(&per_class)));
    let class_boards = class_tabs(&per_class, &names);

    let mut players: Vec<PlayerLine> = per
        .iter()
        .map(|(user_id, night)| PlayerLine {
            user_id: *user_id,
            name: names.get(user_id),
            games: night.games,
            wins: night.wins,
            kd: round2(night.kd()),
            minutes: round1(night.seconds / 60.0),
            stats: night.stats,
        })
        .collect();
    players.sort_by(|a, b| {
        b.stats
            .kills
            .cmp(&a.stats.kills)
            .then(a.user_id.cmp(&b.user_id))
    });

    // ---- support play ----
    let medics: HashSet<i64> = per_class
        .get("Medic")
        .map(|by_class| by_class.keys().copied().collect())
        .unwrap_or_default();
    let mut devices = devices(pool, &ids, &medics, &names).await?;
    if let Some(devices) = devices.as_mut() {
        // The record cards name the match they happened in; the device queries
        // only know the instance id.
        let context: HashMap<i64, (String, String)> = matches
            .iter()
            .map(|line| (line.instance_id, (line.map.clone(), line.time.clone())))
            .collect();
        for cast in [&mut devices.best_neutralize, &mut devices.best_cure] {
            if let Some(cast) = cast.as_mut()
                && let Some((map, _time)) = context.get(&cast.instance_id)
            {
                cast.map = Some(map.clone());
            }
        }
        if let Some(save) = devices.best_save.as_mut()
            && let Some((map, _time)) = context.get(&save.instance_id)
        {
            save.map = Some(map.clone());
        }
    }

    let teams = team_analysis(&instances, &roster, &names);
    let highlights = highlights(&per, &totals, &boards.kd_board, devices.as_ref(), &names);
    let player_count = per.len() as i64;
    let match_count = instances.len() as i64;

    Ok(Some(PvpReport {
        date: date.to_string(),
        queues: queues_played(&instances),
        candidate_matches,
        no_stats: false,
        first_match: matches.first().map(|line| line.time.clone()),
        last_match: matches.last().map(|line| line.time.clone()),
        matches,
        match_count,
        player_count,
        totals,
        player_hours: round1(player_hours),
        boards,
        class_boards,
        players,
        devices,
        teams,
        highlights,
    }))
}

fn empty_report(date: &str, candidates: &[Instance]) -> PvpReport {
    PvpReport {
        date: date.to_string(),
        queues: queues_played(candidates),
        candidate_matches: candidates.len() as i64,
        no_stats: true,
        matches: Vec::new(),
        match_count: 0,
        player_count: 0,
        totals: Stats::default(),
        player_hours: 0.0,
        first_match: None,
        last_match: None,
        boards: Boards {
            player_count: 0,
            boards: Vec::new(),
            kd_board: Vec::new(),
            wins_board: Vec::new(),
        },
        class_boards: Vec::new(),
        players: Vec::new(),
        devices: None,
        teams: Teams {
            duos: Vec::new(),
            side_wins: BTreeMap::new(),
            decided_matches: 0,
            undecided_matches: 0,
            biggest_lineup: 0,
        },
        highlights: Vec::new(),
    }
}

/// The queues a set of instances actually hosted, in the order they first
/// appear, each with its own name and how many matches it ran that night.
fn queues_played(instances: &[Instance]) -> Vec<QueueUsed> {
    let mut seen: Vec<QueueUsed> = Vec::new();
    for instance in instances {
        match seen.iter_mut().find(|queue| queue.code == instance.queue) {
            Some(queue) => queue.matches += 1,
            None => seen.push(QueueUsed {
                code: instance.queue.clone(),
                label: if instance.queue_label.is_empty() {
                    instance.queue.clone()
                } else {
                    instance.queue_label.clone()
                },
                matches: 1,
            }),
        }
    }
    seen
}

fn class_key(class: &str) -> &'static str {
    match class {
        "Medic" => "medic",
        "Recon" => "recon",
        "Robotic" => "robotic",
        _ => "assault",
    }
}

/// Every class a player took into a night, with the games they played on it.
/// Carried on the overall boards, where "Zipe, 42 kills" is more useful with the
/// classes behind it.
fn class_plays(
    per_class: &BTreeMap<&'static str, BTreeMap<i64, Night>>,
) -> HashMap<i64, Vec<ClassPlay>> {
    let mut map: HashMap<i64, Vec<ClassPlay>> = HashMap::new();
    for class in CLASSES {
        let Some(by_class) = per_class.get(class) else {
            continue;
        };
        for (user_id, night) in by_class {
            map.entry(*user_id).or_default().push(ClassPlay {
                name: class,
                games: night.games,
            });
        }
    }
    map
}

/// One tab per class that was played, each with its own boards. An empty class
/// gets no tab: the report leaves out what did not happen rather than
/// celebrating a zero. Shared by a night and by the archive, so the two cannot
/// disagree about what a class tab is.
fn class_tabs(
    per_class: &BTreeMap<&'static str, BTreeMap<i64, Night>>,
    names: &Names,
) -> Vec<ClassBoards> {
    CLASSES
        .iter()
        .filter_map(|class| {
            let by_class = per_class.get(class)?;
            (!by_class.is_empty()).then(|| ClassBoards {
                key: class_key(class),
                label: class,
                boards: boards_for(by_class, names, None),
            })
        })
        .collect()
}

/// The leaderboards for one per-player map: the eight stat cards, a K/D board
/// with a games floor, and a wins board.
fn boards_for(
    per: &BTreeMap<i64, Night>,
    names: &Names,
    classes: Option<&HashMap<i64, Vec<ClassPlay>>>,
) -> Boards {
    let board_row = |user_id: i64, value: f64| BoardRow {
        user_id,
        name: names.get(&user_id),
        value,
        classes: classes
            .and_then(|map| map.get(&user_id))
            .cloned()
            .unwrap_or_default(),
    };
    let top = |mut rows: Vec<(i64, f64)>| {
        // Deterministic: value descending, then user id, so a tie does not
        // reshuffle between requests.
        rows.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        rows.truncate(BOARD_SIZE);
        rows
    };

    let boards = Stats::BOARDS
        .iter()
        .map(|(field, label)| Board {
            key: field,
            label,
            rows: top(per
                .iter()
                .map(|(user_id, night)| (*user_id, night.stats.get(field) as f64))
                .filter(|(_, value)| *value != 0.0)
                .collect())
            .into_iter()
            .map(|(user_id, value)| board_row(user_id, value))
            .collect(),
        })
        .collect();

    let kd_board = top(per
        .iter()
        .filter(|(_, night)| night.games >= MIN_GAMES_FOR_KD)
        .map(|(user_id, night)| (*user_id, round2(night.kd())))
        .collect())
    .into_iter()
    .map(|(user_id, value)| board_row(user_id, value))
    .collect();

    let wins_board = top(per
        .iter()
        .map(|(user_id, night)| (*user_id, night.wins as f64))
        .filter(|(_, wins)| *wins > 0.0)
        .collect())
    .into_iter()
    .map(|(user_id, value)| board_row(user_id, value))
    .collect();

    Boards {
        player_count: per.len() as i64,
        boards,
        kd_board,
        wins_board,
    }
}

/// One cast, identified by whom it came from and exactly when: every effect a
/// wave applies events at the same sub-second `game_time`, so (instance, actor,
/// device, time in milliseconds) names a single cast with no fuzzy windowing.
type CastKey = (i64, i64, i64, Option<i64>);

/// One player's summed support output, over their damage-free device rows.
#[derive(Debug, Clone, Copy, Default)]
struct Support {
    healing: i64,
    overheal: i64,
    rescues: i64,
    buffed_damage_dealt: i64,
    boost_targets: i64,
    power_restored: i64,
    power_wasted: i64,
    protected_damage_taken: i64,
}

/// One player's Neutralize Wave work: buffs stripped, plus the game's own
/// counters for context.
#[derive(Debug, Clone, Copy, Default)]
struct Strip {
    buffs: i64,
    casts: i64,
    stacks: i64,
}

/// Weapon and support play for one night.
///
/// Reading rules, from the device-stats notes in the game server:
///
/// * the medic table sums the *damage-free* device rows — that both selects the
///   healing gear and sidesteps the phantom-overheal rows recorded before the
///   enemy-heal fix. Power Station and Protection Boost record power and
///   protection with zero healing, so the rule is "any support output", not
///   "healing > 0";
/// * heals are efficiency-scored as `healing / (healing + overheal)`; the live
///   range is ~30–52%, so the page reports the number and colours nothing;
/// * rescues are heals delivered under 25% health — the clutch stat;
/// * `boost_overwrites` measure what happened *to* a medic, not a mistake by
///   them, so the table says "stomped";
/// * cures come from the CLEANSE events rather than the counters, because only
///   the events know who was cured (and so can tell a teammate cure from a
///   self-cure).
async fn devices(
    pool: &SqlitePool,
    ids: &[i64],
    medic_uids: &HashSet<i64>,
    names: &Names,
) -> Result<Option<Devices>, sqlx::Error> {
    if ids.is_empty() || !table_exists(pool, "ga_match_device_stats").await? {
        return Ok(None);
    }
    let list = placeholders(ids.len());

    let rows = sqlx::query(&format!(
        "SELECT user_id, device_id, damage, healing, player_kills, debuffs_removed, overheal,
                uses, power_restored, power_wasted, buffed_damage_dealt,
                protected_damage_taken, rescues, boost_targets, boost_overwrites
           FROM ga_match_device_stats
          WHERE instance_id IN ({list})"
    ))
    .bind_all(ids)
    .fetch_all(pool)
    .await?;
    if rows.is_empty() {
        return Ok(None);
    }

    let saves_raw = sqlx::query(&format!(
        "SELECT actor_user_id, target_user_id, device_id, COUNT(*) AS n
           FROM ga_match_events
          WHERE event_type = 'SAVIOR' AND instance_id IN ({list})
            AND actor_user_id IS NOT NULL AND target_user_id IS NOT NULL
            AND actor_user_id <> target_user_id
          GROUP BY actor_user_id, target_user_id, device_id"
    ))
    .bind_all(ids)
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    let stomps_raw = sqlx::query(&format!(
        "SELECT actor_user_id, owner_user_id, COUNT(*) AS n,
                SUM(COALESCE(detail, 0)) AS secs
           FROM ga_match_events
          WHERE event_type = 'BOOST_OVERWRITE' AND instance_id IN ({list})
            AND actor_user_id IS NOT NULL AND owner_user_id IS NOT NULL
          GROUP BY actor_user_id, owner_user_id"
    ))
    .bind_all(ids)
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    // `flags` carries the effect-group count: one CLEANSE event can clear several
    // stacked effects at once.
    let cures_raw = sqlx::query(&format!(
        "SELECT actor_user_id, device_id, COUNT(*) AS n_events,
                SUM(CASE WHEN target_user_id IS NOT NULL AND target_user_id <> actor_user_id
                         THEN flags ELSE 0 END) AS team,
                SUM(CASE WHEN target_user_id = actor_user_id THEN flags ELSE 0 END) AS self
           FROM ga_match_events
          WHERE event_type = 'CLEANSE' AND instance_id IN ({list})
            AND actor_user_id IS NOT NULL
          GROUP BY actor_user_id, device_id"
    ))
    .bind_all(ids)
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    // Device names: `asm_data_set_items.item_id` (not `ref_device_id`) into the
    // client's string table. MIN() because a msg id can translate more than once.
    let mut device_ids: HashSet<i64> = rows.iter().map(|row| int(row, "device_id")).collect();
    device_ids.extend(saves_raw.iter().map(|row| int(row, "device_id")));
    device_ids.extend(cures_raw.iter().map(|row| int(row, "device_id")));
    let device_names: HashMap<i64, String> = if device_ids.is_empty() {
        HashMap::new()
    } else {
        let device_id_list: Vec<i64> = device_ids.iter().copied().collect();
        sqlx::query(&format!(
            "SELECT i.item_id AS item_id, MIN(mt.message) AS name
               FROM asm_data_set_items i
               JOIN asm_data_set_msg_translations mt ON mt.msg_id = i.name_msg_id
              WHERE i.item_id IN ({})
              GROUP BY i.item_id",
            placeholders(device_id_list.len())
        ))
        .bind_all(&device_id_list)
        .fetch_all(pool)
        .await?
        .iter()
        .filter_map(|row| Some((int(row, "item_id"), text(row, "name")?)))
        .collect()
    };

    let device_name = |device_id: i64| -> String {
        device_names
            .get(&device_id)
            .cloned()
            .unwrap_or_else(|| format!("device #{device_id}"))
    };
    let is_noise = |device_id: i64| -> bool {
        device_names
            .get(&device_id)
            .is_some_and(|name| DEVICE_NAME_NOISE.iter().any(|marker| name.contains(marker)))
    };

    let neutralize_ids: HashSet<i64> = device_names
        .iter()
        .filter(|(_, name)| name.as_str() == NEUTRALIZE_DEVICE)
        .map(|(device_id, _)| *device_id)
        .collect();
    let self_protection_ids: HashSet<i64> = device_names
        .iter()
        .filter(|(_, name)| SELF_PROTECTION_DEVICES.contains(&name.as_str()))
        .map(|(device_id, _)| *device_id)
        .collect();

    // ---- the medic table ----
    let mut support: HashMap<i64, Support> = HashMap::new();
    let mut strip: HashMap<i64, Strip> = HashMap::new();
    for row in &rows {
        let user_id = int(row, "user_id");
        let device_id = int(row, "device_id");
        if neutralize_ids.contains(&device_id) {
            // The wave damages the enemies it strips, so its rows carry damage
            // and would be hidden by the damage-free rule below.
            let entry = strip.entry(user_id).or_default();
            entry.stacks += int(row, "debuffs_removed");
            entry.casts += int(row, "uses");
            continue;
        }
        let output = Support {
            healing: int(row, "healing"),
            overheal: int(row, "overheal"),
            rescues: int(row, "rescues"),
            buffed_damage_dealt: int(row, "buffed_damage_dealt"),
            boost_targets: int(row, "boost_targets"),
            power_restored: int(row, "power_restored"),
            power_wasted: int(row, "power_wasted"),
            protected_damage_taken: int(row, "protected_damage_taken"),
        };
        let supports_something = output.healing != 0
            || output.overheal != 0
            || output.rescues != 0
            || output.buffed_damage_dealt != 0
            || output.boost_targets != 0
            || output.power_restored != 0
            || output.power_wasted != 0
            || output.protected_damage_taken != 0;
        if int(row, "damage") != 0 || !supports_something {
            continue;
        }
        let entry = support.entry(user_id).or_default();
        entry.healing += output.healing;
        entry.overheal += output.overheal;
        entry.rescues += output.rescues;
        entry.buffed_damage_dealt += output.buffed_damage_dealt;
        entry.boost_targets += output.boost_targets;
        entry.power_restored += output.power_restored;
        entry.power_wasted += output.power_wasted;
        if !self_protection_ids.contains(&device_id) {
            entry.protected_damage_taken += output.protected_damage_taken;
        }
    }

    // A Neutralize cleanse's target is the enemy who lost the buff, so those
    // events are strips, not cures — otherwise every strip would masquerade as
    // a cure.
    let mut cures_team: HashMap<i64, i64> = HashMap::new();
    let mut cures_self: HashMap<i64, i64> = HashMap::new();
    for row in &cures_raw {
        let user_id = int(row, "actor_user_id");
        if neutralize_ids.contains(&int(row, "device_id")) {
            strip.entry(user_id).or_default().buffs += int(row, "n_events");
            continue;
        }
        *cures_team.entry(user_id).or_insert(0) += int(row, "team");
        *cures_self.entry(user_id).or_insert(0) += int(row, "self");
    }

    let stomped: HashMap<i64, i64> = {
        let mut counts: HashMap<i64, i64> = HashMap::new();
        for row in &rows {
            let overwrites = int(row, "boost_overwrites");
            if overwrites != 0 {
                *counts.entry(int(row, "user_id")).or_insert(0) += overwrites;
            }
        }
        counts
    };

    // Three ways onto the table: playing the Medic class at all (a light medic
    // night is still a medic night), a healer's output from any class (a Robotic
    // with a medical station), or a committed stripping night.
    let mut medics: Vec<Medic> = medic_uids
        .iter()
        .copied()
        .chain(support.keys().copied())
        .chain(strip.keys().copied())
        .collect::<HashSet<i64>>()
        .into_iter()
        .filter_map(|user_id| {
            let support = support.get(&user_id).copied().unwrap_or_default();
            let strip = strip.get(&user_id).copied().unwrap_or_default();
            if !medic_uids.contains(&user_id)
                && support.healing < MEDIC_MIN_NIGHT_HEALING
                && strip.buffs < NEUTRALIZE_MIN_NIGHT_STRIPS
            {
                return None;
            }
            let thrown = support.healing + support.overheal;
            Some(Medic {
                user_id,
                name: names.get(&user_id),
                healing: support.healing,
                overheal: support.overheal,
                eff_pct: (thrown > 0)
                    .then(|| (100.0 * support.healing as f64 / thrown as f64).round() as i64),
                rescues: support.rescues,
                cleanses: cures_team.get(&user_id).copied().unwrap_or(0),
                self_cleanses: cures_self.get(&user_id).copied().unwrap_or(0),
                neutralized: strip.buffs,
                neutralize_casts: strip.casts,
                neutralize_stacks: strip.stacks,
                frenzy_damage: support.buffed_damage_dealt,
                power_restored: support.power_restored,
                power_wasted: support.power_wasted,
                protected: support.protected_damage_taken,
                boost_reach: support.boost_targets,
                stomped: stomped.get(&user_id).copied().unwrap_or(0),
            })
        })
        .collect();
    medics.sort_by(|a, b| {
        b.rescues
            .cmp(&a.rescues)
            .then(b.healing.cmp(&a.healing))
            .then(a.user_id.cmp(&b.user_id))
    });

    // ---- weapons ----
    let mut by_pair: HashMap<(i64, i64), (i64, i64)> = HashMap::new();
    let mut by_device: HashMap<i64, (i64, BTreeSet<i64>)> = HashMap::new();
    for row in &rows {
        let device_id = int(row, "device_id");
        let kills = int(row, "player_kills");
        if kills == 0 || is_noise(device_id) {
            continue;
        }
        let user_id = int(row, "user_id");
        let pair = by_pair.entry((user_id, device_id)).or_insert((0, 0));
        pair.0 += kills;
        pair.1 += int(row, "damage");
        let entry = by_device.entry(device_id).or_insert((0, BTreeSet::new()));
        entry.0 += kills;
        entry.1.insert(user_id);
    }

    let mut loadouts: Vec<Loadout> = by_pair
        .into_iter()
        .map(|((user_id, device_id), (kills, damage))| Loadout {
            user_id,
            name: names.get(&user_id),
            device_id,
            device: device_name(device_id),
            kills,
            damage,
        })
        .collect();
    loadouts.sort_by(|a, b| {
        b.kills
            .cmp(&a.kills)
            .then(b.damage.cmp(&a.damage))
            .then(a.user_id.cmp(&b.user_id))
    });
    loadouts.truncate(8);

    let mut weapon_meta: Vec<WeaponMeta> = by_device
        .into_iter()
        .map(|(device_id, (kills, users))| WeaponMeta {
            device_id,
            device: device_name(device_id),
            kills,
            players: users.len() as i64,
        })
        .collect();
    weapon_meta.sort_by(|a, b| b.kills.cmp(&a.kills).then(a.device_id.cmp(&b.device_id)));
    weapon_meta.truncate(8);

    // ---- saves, stomps ----
    let mut saves: Vec<Save> = saves_raw
        .iter()
        .map(|row| Save {
            medic_id: int(row, "actor_user_id"),
            medic: names.get(&int(row, "actor_user_id")),
            saved_id: int(row, "target_user_id"),
            saved: names.get(&int(row, "target_user_id")),
            device_id: int(row, "device_id"),
            device: device_name(int(row, "device_id")),
            n: int(row, "n"),
        })
        .collect();
    saves.sort_by(|a, b| b.n.cmp(&a.n).then(a.medic_id.cmp(&b.medic_id)));
    saves.truncate(10);

    // The distinct-teammates count is computed over every save, not just the ten
    // shown: a truncated list would undercount a busy medic.
    let mut saves_by_medic: Vec<SaveByMedic> = {
        let mut distinct: HashMap<i64, BTreeSet<i64>> = HashMap::new();
        let mut total: HashMap<i64, i64> = HashMap::new();
        for row in &saves_raw {
            let medic = int(row, "actor_user_id");
            distinct
                .entry(medic)
                .or_default()
                .insert(int(row, "target_user_id"));
            *total.entry(medic).or_insert(0) += int(row, "n");
        }
        distinct
            .into_iter()
            .map(|(user_id, saved)| SaveByMedic {
                user_id,
                name: names.get(&user_id),
                distinct: saved.len() as i64,
                total: total.get(&user_id).copied().unwrap_or(0),
            })
            .collect()
    };
    saves_by_medic.sort_by(|a, b| {
        b.distinct
            .cmp(&a.distinct)
            .then(b.total.cmp(&a.total))
            .then(a.user_id.cmp(&b.user_id))
    });

    let mut stomps: Vec<Stomp> = stomps_raw
        .iter()
        .map(|row| Stomp {
            stomper_id: int(row, "actor_user_id"),
            stomper: names.get(&int(row, "actor_user_id")),
            victim_id: int(row, "owner_user_id"),
            victim: names.get(&int(row, "owner_user_id")),
            stomps: int(row, "n"),
            secs_lost: int(row, "secs"),
        })
        .collect();
    stomps.sort_by(|a, b| {
        b.stomps
            .cmp(&a.stomps)
            .then(a.stomper_id.cmp(&b.stomper_id))
    });
    stomps.truncate(6);

    // ---- the record casts ----
    // One cast is one exact `game_time`: every effect a wave applies events at
    // the same sub-second float, and consecutive casts sit 40+ seconds apart, so
    // (instance, actor, device, game_time) identifies a cast with no fuzzy
    // windowing.
    let cleanse_events = sqlx::query(&format!(
        "SELECT e.instance_id AS instance_id, e.actor_user_id AS actor_user_id,
                e.device_id AS device_id, e.game_time AS game_time,
                e.target_user_id AS target_user_id, e.flags AS flags,
                COALESCE(mt.message, vv.text_msg_translated,
                         'effect #' || e.detail) AS category
           FROM ga_match_events e
           LEFT JOIN asm_data_set_valid_values vv ON vv.value_id = e.detail
           LEFT JOIN asm_data_set_msg_translations mt ON mt.msg_id = vv.text_msg_id
          WHERE e.event_type = 'CLEANSE' AND e.instance_id IN ({list})
            AND e.actor_user_id IS NOT NULL"
    ))
    .bind_all(ids)
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    let neutralize_casts: Vec<&SqliteRow> = cleanse_events
        .iter()
        .filter(|row| neutralize_ids.contains(&int(row, "device_id")))
        .collect();
    // Cures are teammate-only, matching the Cleanses column: a grenade curing its
    // own thrower is self-care, not a delivery.
    let cure_events: Vec<&SqliteRow> = cleanse_events
        .iter()
        .filter(|row| {
            !neutralize_ids.contains(&int(row, "device_id"))
                && row
                    .try_get::<Option<i64>, _>("target_user_id")
                    .ok()
                    .flatten()
                    .is_some_and(|target| target != int(row, "actor_user_id"))
        })
        .collect();

    let best_neutralize = best_cast(&neutralize_casts, names, &device_name);
    let best_cure = best_cast(&cure_events, names, &device_name);

    let savior_events = sqlx::query(&format!(
        "SELECT instance_id, actor_user_id, device_id, game_time, target_user_id
           FROM ga_match_events
          WHERE event_type = 'SAVIOR' AND instance_id IN ({list})
            AND actor_user_id IS NOT NULL AND target_user_id IS NOT NULL
            AND actor_user_id <> target_user_id"
    ))
    .bind_all(ids)
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    let best_save = {
        // Keyed on the cast's exact `game_time` in milliseconds: one delivery
        // events every target at the same sub-second float, and consecutive
        // casts sit tens of seconds apart, so no fuzzy windowing is needed.
        let mut casts: HashMap<CastKey, (Option<f64>, BTreeSet<i64>)> = HashMap::new();
        for row in &savior_events {
            let game_time = row.try_get::<Option<f64>, _>("game_time").ok().flatten();
            let key = (
                int(row, "instance_id"),
                int(row, "actor_user_id"),
                int(row, "device_id"),
                game_time.map(|gt| (gt * 1000.0).round() as i64),
            );
            casts
                .entry(key)
                .or_insert_with(|| (game_time, BTreeSet::new()))
                .1
                .insert(int(row, "target_user_id"));
        }
        // Rare by design (a group heal savior is barely worth slotting), so the
        // record exists from two saves in one cast upward: a single save is the
        // support-saves list's story, not a record.
        casts
            .into_iter()
            .filter(|(_, (_, targets))| targets.len() >= 2)
            .max_by(|((_, _, _, _), (gt_a, a)), ((_, _, _, _), (gt_b, b))| {
                a.len()
                    .cmp(&b.len())
                    .then(gt_b.unwrap_or(0.0).total_cmp(&gt_a.unwrap_or(0.0)))
            })
            .map(
                |((instance_id, user_id, device_id, _), (game_time, targets))| BestSave {
                    user_id,
                    name: names.get(&user_id),
                    saved: targets.len() as i64,
                    targets: targets.iter().map(|id| names.get(id)).collect(),
                    device_id,
                    device: device_name(device_id),
                    instance_id,
                    map: None,
                    minute: game_time.map(|gt| (gt / 60.0) as i64),
                },
            )
    };

    // ---- support leaderboards, for the Medic tab ----
    let top_five = |counts: HashMap<i64, i64>, names: &Names| -> Vec<BoardRow> {
        let mut rows: Vec<(i64, i64)> =
            counts.into_iter().filter(|(_, value)| *value > 0).collect();
        rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        rows.truncate(BOARD_SIZE);
        rows.into_iter()
            .map(|(user_id, value)| BoardRow {
                user_id,
                name: names.get(&user_id),
                value: value as f64,
                classes: Vec::new(),
            })
            .collect()
    };
    let collect = |f: &dyn Fn(&i64) -> i64, source: &HashMap<i64, Support>| -> HashMap<i64, i64> {
        source
            .keys()
            .map(|user_id| (*user_id, f(user_id)))
            .collect()
    };
    let medic_boards = vec![
        Board {
            key: "rescues",
            label: "Most rescues",
            rows: top_five(
                collect(&|u| support.get(u).map_or(0, |s| s.rescues), &support),
                names,
            ),
        },
        Board {
            key: "cleanses",
            label: "Most cleanses",
            rows: top_five(cures_team.clone(), names),
        },
        Board {
            key: "neutralized",
            label: "Most buffs stripped",
            rows: top_five(
                strip
                    .iter()
                    .map(|(user_id, strip)| (*user_id, strip.buffs))
                    .collect(),
                names,
            ),
        },
        Board {
            key: "frenzy",
            label: "Most Frenzy damage",
            rows: top_five(
                collect(
                    &|u| support.get(u).map_or(0, |s| s.buffed_damage_dealt),
                    &support,
                ),
                names,
            ),
        },
        Board {
            key: "protected",
            label: "Most damage mitigated",
            rows: top_five(
                collect(
                    &|u| support.get(u).map_or(0, |s| s.protected_damage_taken),
                    &support,
                ),
                names,
            ),
        },
    ];

    Ok(Some(Devices {
        medics,
        loadouts,
        weapon_meta,
        saves,
        saves_by_medic,
        stomps,
        best_neutralize,
        best_cure,
        best_save,
        medic_boards,
    }))
}

/// The biggest single cast among these events, or `None` when there are none.
fn best_cast(
    events: &[&SqliteRow],
    names: &Names,
    device_name: &dyn Fn(i64) -> String,
) -> Option<BestCast> {
    if events.is_empty() {
        return None;
    }
    struct Cast<'a> {
        instance_id: i64,
        actor: i64,
        device_id: i64,
        game_time: Option<f64>,
        events: Vec<&'a SqliteRow>,
    }
    let mut casts: HashMap<CastKey, Cast<'_>> = HashMap::new();
    for row in events {
        // `game_time` is a float; key on it at millisecond precision so two casts
        // that share an instance are not merged by rounding.
        let game_time = row.try_get::<Option<f64>, _>("game_time").ok().flatten();
        let key = (
            int(row, "instance_id"),
            int(row, "actor_user_id"),
            int(row, "device_id"),
            game_time.map(|gt| (gt * 1000.0).round() as i64),
        );
        casts
            .entry(key)
            .or_insert_with(|| Cast {
                instance_id: key.0,
                actor: key.1,
                device_id: key.2,
                game_time,
                events: Vec::new(),
            })
            .events
            .push(row);
    }

    let best = casts.into_values().max_by(|a, b| {
        let victims = |cast: &Cast<'_>| -> usize {
            cast.events
                .iter()
                .filter_map(|row| {
                    row.try_get::<Option<i64>, _>("target_user_id")
                        .ok()
                        .flatten()
                })
                .collect::<HashSet<i64>>()
                .len()
        };
        a.events
            .len()
            .cmp(&b.events.len())
            .then(victims(a).cmp(&victims(b)))
            // The earlier cast keeps the record when everything else ties.
            .then(
                b.game_time
                    .unwrap_or(0.0)
                    .total_cmp(&a.game_time.unwrap_or(0.0)),
            )
    })?;

    let victims: HashSet<i64> = best
        .events
        .iter()
        .filter_map(|row| {
            row.try_get::<Option<i64>, _>("target_user_id")
                .ok()
                .flatten()
        })
        .collect();
    let mut effects: Vec<CastEffect> = {
        let mut grouped: HashMap<(String, Option<i64>), i64> = HashMap::new();
        for row in &best.events {
            let category = text(row, "category").unwrap_or_else(|| "an effect".to_string());
            let target = row
                .try_get::<Option<i64>, _>("target_user_id")
                .ok()
                .flatten();
            *grouped.entry((category, target)).or_insert(0) += int(row, "flags").max(1);
        }
        grouped
            .into_iter()
            .map(|((category, target), stacks)| CastEffect {
                category,
                victim: target.map(|id| names.get(&id)),
                stacks,
            })
            .collect()
    };
    effects.sort_by(|a, b| {
        b.stacks
            .cmp(&a.stacks)
            .then(a.victim.cmp(&b.victim))
            .then(a.category.cmp(&b.category))
    });

    Some(BestCast {
        user_id: best.actor,
        name: names.get(&best.actor),
        total: best.events.len() as i64,
        stacks: best.events.iter().map(|row| int(row, "flags").max(1)).sum(),
        victims: victims.len() as i64,
        device_id: best.device_id,
        device: device_name(best.device_id),
        instance_id: best.instance_id,
        map: None,
        minute: best.game_time.map(|gt| (gt / 60.0) as i64),
        effects,
    })
}

/// Who lined up with whom, and who kept winning.
///
/// Sides come from the merged stints, which already resolve a player's side by
/// their longest stint. That matters: a player often registers a few seconds on
/// one side before settling on the other, and reading the raw rows puts people on
/// both teams of the same match. A match with no recorded winner still counts for
/// lineups and for who played — it just cannot decide a record.
fn team_analysis(
    instances: &[Instance],
    roster: &HashMap<i64, Vec<Stint>>,
    names: &Names,
) -> Teams {
    let mut pair_games: HashMap<(i64, i64), i64> = HashMap::new();
    let mut pair_wins: HashMap<(i64, i64), i64> = HashMap::new();
    let mut side_wins: BTreeMap<i64, i64> = BTreeMap::new();
    let mut biggest_lineup = 0;
    let mut decided_matches = 0;

    for instance in instances {
        let Some(stints) = roster.get(&instance.id) else {
            continue;
        };
        let mut sides: BTreeMap<i64, BTreeSet<i64>> = BTreeMap::new();
        for stint in stints {
            if let Some(side) = stint.task_force {
                sides.entry(side).or_default().insert(stint.user_id);
            }
        }
        if sides.is_empty() {
            continue;
        }
        let winner = instance.winning_task_force;
        if let Some(winner) = winner {
            decided_matches += 1;
            *side_wins.entry(winner).or_insert(0) += 1;
        }

        for (side, members) in &sides {
            biggest_lineup = biggest_lineup.max(members.len() as i64);
            let outcome = winner.map(|winner| *side == winner);
            let members: Vec<i64> = members.iter().copied().collect();
            for (index, a) in members.iter().enumerate() {
                for b in &members[index + 1..] {
                    *pair_games.entry((*a, *b)).or_insert(0) += 1;
                    if outcome == Some(true) {
                        *pair_wins.entry((*a, *b)).or_insert(0) += 1;
                    }
                }
            }
        }
    }

    let mut duos: Vec<Duo> = pair_games
        .into_iter()
        .filter(|(_, games)| *games >= 2)
        .map(|((a, b), games)| {
            let wins = pair_wins.get(&(a, b)).copied().unwrap_or(0);
            Duo {
                a_id: a,
                a: names.get(&a),
                b_id: b,
                b: names.get(&b),
                games,
                wins,
                win_pct: round1(100.0 * wins as f64 / games as f64),
            }
        })
        .collect();
    duos.sort_by(|a, b| {
        b.wins
            .cmp(&a.wins)
            .then(b.games.cmp(&a.games))
            .then(a.a.cmp(&b.a))
            .then(a.b.cmp(&b.b))
    });
    duos.truncate(6);

    Teams {
        duos,
        side_wins,
        decided_matches,
        undecided_matches: instances.len() as i64 - decided_matches,
        biggest_lineup,
    }
}

fn text_segment(value: impl Into<String>) -> Segment {
    Segment::Text(value.into())
}

fn player_segment(user_id: i64, name: &str) -> Segment {
    Segment::Player(PlayerRef {
        user_id,
        name: name.to_string(),
    })
}

/// "A", "A and B", "A, B and C" as a run of segments, so every name stays
/// linkable. Joint winners are named in full — two players tied on 49 kills are
/// both leaders, and crediting whichever one a sort happened to reach first is
/// simply wrong.
fn name_segments(leaders: &[(i64, String)]) -> Vec<Segment> {
    let mut out = Vec::new();
    for (index, (user_id, name)) in leaders.iter().enumerate() {
        if index > 0 {
            let last = index + 1 == leaders.len();
            out.push(text_segment(if last { " and " } else { ", " }));
        }
        out.push(player_segment(*user_id, name));
    }
    out
}

/// Every player tied for the top value of `field`, plus that value. Empty when
/// nobody scored in that field at all, so callers skip the line rather than
/// celebrate a zero.
fn leaders(per: &BTreeMap<i64, Night>, field: &str, names: &Names) -> (Vec<(i64, String)>, i64) {
    let best = per
        .values()
        .map(|night| night.stats.get(field))
        .max()
        .unwrap_or(0);
    if best == 0 {
        return (Vec::new(), 0);
    }
    let tied: Vec<(i64, String)> = per
        .iter()
        .filter(|(_, night)| night.stats.get(field) == best)
        .map(|(user_id, _)| (*user_id, names.get(user_id)))
        .collect();
    (tied, best)
}

/// The lines worth retelling. Every one names all joint leaders, and every name
/// stays a separate segment so the page can link it.
fn highlights(
    per: &BTreeMap<i64, Night>,
    totals: &Stats,
    kd_board: &[BoardRow],
    devices: Option<&Devices>,
    names: &Names,
) -> Vec<Highlight> {
    let mut out: Vec<Highlight> = Vec::new();
    let mut push = |segments: Vec<Segment>| out.push(Highlight { segments });

    let (kills, kills_best) = leaders(per, "kills", names);
    if !kills.is_empty() {
        let mut segments = vec![text_segment("")];
        segments = name_segments(&kills);
        if kills.len() == 1 {
            let games = per.get(&kills[0].0).map(|night| night.games).unwrap_or(0);
            segments.push(text_segment(format!(
                " topped the night with {} kills across {games} {}.",
                thousands(kills_best),
                plural(games, "game", "games")
            )));
        } else {
            segments.push(text_segment(format!(
                " tied for top of the night on {} kills.",
                thousands(kills_best)
            )));
        }
        push(segments);
    }

    let (healing, healing_best) = leaders(per, "healing", names);
    if !healing.is_empty() {
        let share = if totals.healing > 0 {
            (100.0 * healing_best as f64 / totals.healing as f64).round()
        } else {
            0.0
        };
        let mut segments = name_segments(&healing);
        if healing.len() == 1 {
            segments.push(text_segment(format!(
                " healed {} — {share:.0}% of every heal landed all night.",
                thousands(healing_best)
            )));
        } else {
            segments.push(text_segment(format!(
                " each healed {} — {share:.0}% of every heal landed all night apiece.",
                thousands(healing_best)
            )));
        }
        push(segments);
    }

    let (damage, damage_best) = leaders(per, "damage_dealt", names);
    if !damage.is_empty() {
        let mut segments = name_segments(&damage);
        segments.push(text_segment(format!(
            "{} put out {} damage.",
            if damage.len() == 1 { "" } else { " each" },
            thousands(damage_best)
        )));
        push(segments);
    }

    let (deaths, deaths_best) = leaders(per, "deaths", names);
    if !deaths.is_empty() {
        let mut segments = vec![text_segment("Spare a thought for ")];
        segments.extend(name_segments(&deaths));
        segments.push(text_segment(format!(
            ", who {} {} times.",
            if deaths.len() == 1 {
                "died"
            } else {
                "each died"
            },
            thousands(deaths_best)
        )));
        push(segments);
    }

    let (bots, bots_best) = leaders(per, "bot_kills", names);
    if !bots.is_empty() {
        let mut segments = name_segments(&bots);
        segments.push(text_segment(format!(
            "{} farmed {} {} — brave work against the defenceless.",
            if bots.len() == 1 { "" } else { " each" },
            thousands(bots_best),
            plural(bots_best, "bot", "bots")
        )));
        push(segments);
    }

    if let Some(top) = kd_board.first() {
        let tied: Vec<(i64, String)> = kd_board
            .iter()
            .filter(|row| row.value == top.value)
            .map(|row| (row.user_id, row.name.clone()))
            .collect();
        let mut segments = vec![text_segment("Best ratio of the night: ")];
        segments.extend(name_segments(&tied));
        segments.push(text_segment(format!(" at {:.2} K/D.", top.value)));
        push(segments);
    }

    let Some(devices) = devices else {
        return out;
    };

    // Three rescues in a night is a standout; below that there is nothing to
    // celebrate.
    if let Some(medic) = devices.medics.first()
        && medic.rescues >= 3
    {
        let tied: Vec<(i64, String)> = devices
            .medics
            .iter()
            .filter(|other| other.rescues == medic.rescues)
            .map(|other| (other.user_id, other.name.clone()))
            .collect();
        let mut segments = vec![text_segment("Clutch medic: ")];
        segments.extend(name_segments(&tied));
        segments.push(text_segment(format!(
            " landed {} {} — heals delivered under 25% health.",
            thousands(medic.rescues),
            plural(medic.rescues, "rescue", "rescues")
        )));
        push(segments);
    }

    if let Some(weapon) = devices.weapon_meta.first() {
        let share = if totals.kills > 0 {
            (100.0 * weapon.kills as f64 / totals.kills as f64).round()
        } else {
            0.0
        };
        push(vec![text_segment(format!(
            "Weapon of the night: {} — {} kills ({share:.0}% of the night's total), in {} players' hands.",
            weapon.device,
            thousands(weapon.kills),
            weapon.players
        ))]);
    }

    if let Some(medic) = devices.saves_by_medic.first()
        && medic.distinct >= 3
    {
        let tied: Vec<(i64, String)> = devices
            .saves_by_medic
            .iter()
            .filter(|other| other.distinct == medic.distinct)
            .map(|other| (other.user_id, other.name.clone()))
            .collect();
        let mut segments = name_segments(&tied);
        if tied.len() == 1 {
            segments.push(text_segment(format!(
                " pulled {} different teammates back from the brink.",
                medic.distinct
            )));
        } else {
            segments.push(text_segment(format!(
                " each pulled {} different teammates back from the brink.",
                medic.distinct
            )));
        }
        push(segments);
    }

    if let Some(stomp) = devices.stomps.first()
        && stomp.stomps >= 3
    {
        let mut segments = vec![player_segment(stomp.stomper_id, &stomp.stomper)];
        segments.push(text_segment(" stomped "));
        segments.push(player_segment(stomp.victim_id, &stomp.victim));
        segments.push(text_segment(format!("'s boost ×{}.", stomp.stomps)));
        push(segments);
    }

    if let Some(cast) = devices.best_neutralize.as_ref()
        && cast.total >= 3
    {
        let mut segments = vec![player_segment(cast.user_id, &cast.name)];
        segments.push(text_segment(format!(
            " stripped {} {} off {} {} in one {}{}.",
            thousands(cast.total),
            plural(cast.total, "buff", "buffs"),
            cast.victims,
            plural(cast.victims, "enemy", "enemies"),
            cast.device,
            cast.map
                .as_ref()
                .map(|map| format!(" on {map}"))
                .unwrap_or_default()
        )));
        push(segments);
    }

    if let Some(cast) = devices.best_cure.as_ref()
        && cast.total >= 3
    {
        let mut segments = vec![player_segment(cast.user_id, &cast.name)];
        segments.push(text_segment(format!(
            " cured {} {} off {} {} in one cast{}.",
            thousands(cast.total),
            plural(cast.total, "debuff", "debuffs"),
            cast.victims,
            plural(cast.victims, "teammate", "teammates"),
            cast.map
                .as_ref()
                .map(|map| format!(" on {map}"))
                .unwrap_or_default()
        )));
        push(segments);
    }

    if let Some(save) = devices.best_save.as_ref() {
        let mut segments = vec![player_segment(save.user_id, &save.name)];
        segments.push(text_segment(format!(
            " pulled {} {} back from under 25% health with one {}{}.",
            save.saved,
            plural(save.saved, "teammate", "teammates"),
            save.device,
            save.map
                .as_ref()
                .map(|map| format!(" on {map}"))
                .unwrap_or_default()
        )));
        push(segments);
    }

    out
}

fn round1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn plural<'a>(count: i64, one: &'a str, many: &'a str) -> &'a str {
    if count == 1 { one } else { many }
}

/// `1234567` -> `1,234,567`. The highlights are prose assembled on the server,
/// so they carry the separators themselves; everything the page formats itself
/// goes through `Intl` in the browser.
fn thousands(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    if value < 0 { format!("-{out}") } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_grouped_like_the_rest_of_the_site() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(7), "7");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_000), "1,000");
        assert_eq!(thousands(12_345), "12,345");
        assert_eq!(thousands(1_234_567), "1,234,567");
        assert_eq!(thousands(-4_200), "-4,200");
    }

    #[test]
    fn a_kd_of_no_deaths_is_the_kill_count() {
        // The previous site's rule: 12 kills and no deaths is 12.00, not a
        // division by zero and not an infinity.
        let night = Night {
            stats: Stats {
                kills: 12,
                ..Stats::default()
            },
            games: 1,
            ..Night::default()
        };
        assert_eq!(round2(night.kd()), 12.0);
    }

    #[test]
    fn joint_leaders_are_all_named() {
        let names = Names(HashMap::from([
            (1, "One".to_string()),
            (2, "Two".to_string()),
            (3, "Three".to_string()),
        ]));
        let per = BTreeMap::from([
            (
                1,
                Night {
                    stats: Stats {
                        kills: 40,
                        ..Stats::default()
                    },
                    ..Night::default()
                },
            ),
            (
                2,
                Night {
                    stats: Stats {
                        kills: 40,
                        ..Stats::default()
                    },
                    ..Night::default()
                },
            ),
            (
                3,
                Night {
                    stats: Stats {
                        kills: 7,
                        ..Stats::default()
                    },
                    ..Night::default()
                },
            ),
        ]);
        let (tied, best) = leaders(&per, "kills", &names);
        assert_eq!(best, 40);
        assert_eq!(tied.len(), 2, "both players on 40 kills are leaders");

        // And the prose joins them as "One and Two", with each name its own
        // segment so both stay linkable.
        let segments = name_segments(&tied);
        let rendered: Vec<String> = segments
            .iter()
            .map(|segment| match segment {
                Segment::Text(text) => text.clone(),
                Segment::Player(player) => player.name.clone(),
            })
            .collect();
        assert_eq!(rendered, vec!["One", " and ", "Two"]);
    }

    #[test]
    fn nobody_scoring_is_not_a_leaderboard() {
        let names = Names::default();
        let per = BTreeMap::from([(
            1,
            Night {
                stats: Stats::default(),
                ..Night::default()
            },
        )]);
        let (tied, best) = leaders(&per, "kills", &names);
        assert!(tied.is_empty());
        assert_eq!(best, 0);
    }

    #[test]
    fn the_queue_list_matches_the_archive() {
        // The report and the archive's PvP filter must never disagree about what
        // a PvP match is.
        assert_eq!(queue_list(), "'merc', '1v1', 'beta_pvp'");
        assert_eq!(excluded_list(), "'ABANDONED', 'CRASHED'");
        assert_eq!(placeholders(3), "?,?,?");
    }
}
