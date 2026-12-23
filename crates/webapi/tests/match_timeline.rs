//! One match as a timeline: what happened, in order, in words.
//!
//! PvP keeps every kill; PvE keeps the moments and counts the bots. Both are
//! pinned here against a fixture snapshot, including the shapes an older
//! snapshot or a half-recorded player can take.

use std::path::PathBuf;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;
use webapi::config::Config;
use webapi::{AppState, app, db};

const PVP_START: i64 = 1_700_001_000;

/// The fixture schema and rows. `ga_match_events` is optional so a test can
/// stand in for a snapshot taken before the table existed.
fn fixture(with_events: bool) -> Vec<String> {
    let mut sql: Vec<String> = [
        "CREATE TABLE ga_instances (
             id INTEGER PRIMARY KEY, instance_id INTEGER NOT NULL, map_name TEXT NOT NULL,
             game_mode TEXT NOT NULL, started_at INTEGER NOT NULL, sealed_at INTEGER,
             outcome TEXT, winning_task_force INTEGER, is_home_map INTEGER NOT NULL DEFAULT 0,
             queue_id INTEGER, node_id INTEGER NOT NULL DEFAULT 0)",
        "CREATE TABLE ga_match_player_stats (
             instance_id INTEGER NOT NULL, user_id INTEGER NOT NULL, character_id INTEGER NOT NULL,
             task_force INTEGER, rep_points REAL, kills INTEGER, assists INTEGER,
             damage_taken INTEGER, damage_dealt INTEGER, buff_value INTEGER, healing INTEGER,
             defense INTEGER, deaths INTEGER, obj_points INTEGER, bot_kills INTEGER,
             capture_seconds REAL, contest_seconds REAL, objective_captures INTEGER,
             beacon_spawns_provided INTEGER, beacon_spawns_used INTEGER,
             beacons_destroyed INTEGER, time_played_seconds REAL)",
        "CREATE TABLE ga_users (id INTEGER PRIMARY KEY, username TEXT)",
        "CREATE TABLE ga_characters (id INTEGER PRIMARY KEY, user_id INTEGER, profile_id INTEGER)",
        "CREATE TABLE ga_queues (queue_id INTEGER, name TEXT, name_msg_id INTEGER,
                                 desc_msg_id INTEGER, location_value_id INTEGER)",
        "CREATE TABLE map_game_info (map_name TEXT, friendly_name_msg_id INTEGER)",
        "CREATE TABLE asm_data_set_msg_translations (msg_id INTEGER, message TEXT)",
        "CREATE TABLE asm_data_set_valid_values (value_id INTEGER, text_msg_id INTEGER,
                                                 text_msg_translated TEXT)",
        "CREATE TABLE asm_data_set_bots (bot_id INTEGER, name_msg_id INTEGER)",
        "CREATE TABLE asm_data_set_items (item_id INTEGER, name_msg_id INTEGER)",
        "CREATE TABLE asm_data_set_deployables (deployable_id INTEGER, name_msg_translated TEXT)",
        "CREATE TABLE cs_settings (key TEXT PRIMARY KEY, value TEXT)",
        "CREATE TABLE ga_sites (id INTEGER PRIMARY KEY, name_msg_id INTEGER NOT NULL DEFAULT 0,
                                label TEXT NOT NULL DEFAULT '', enabled INTEGER NOT NULL DEFAULT 1,
                                sort_order INTEGER NOT NULL DEFAULT 0)",
        "CREATE TABLE ga_nodes (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE,
                                site INTEGER NOT NULL DEFAULT 0, address TEXT NOT NULL DEFAULT '',
                                capacity INTEGER NOT NULL DEFAULT 0, home_map INTEGER NOT NULL DEFAULT 0,
                                enabled INTEGER NOT NULL DEFAULT 1, key_sealed TEXT,
                                updated_at INTEGER NOT NULL DEFAULT 0)",
        "INSERT INTO ga_sites VALUES (2, 0, 'Europe', 1, 0)",
        "INSERT INTO ga_queues VALUES (1, 'umax', 100, 0, 0), (2, 'merc', 110, 0, 0)",
        "INSERT INTO asm_data_set_msg_translations VALUES
             (100, 'Ultra Max Security'), (110, 'Mercenary'), (300, 'Lab'),
             (500, 'Minion Android'), (600, 'Plasma Rifle'),
             (610, 'Neutralize Wave'), (620, 'Purge Grenade'), (950, 'Regeneration'),
             (41395, 'Payload ')",
        "CREATE TABLE asm_data_set_objectives (objective_id INTEGER, text_msg_id INTEGER)",
        "INSERT INTO asm_data_set_objectives VALUES (60, 41395)",
        "INSERT INTO map_game_info VALUES ('1P_CPLab01_P', 300)",
        "INSERT INTO asm_data_set_bots VALUES (1300, 500)",
        "INSERT INTO asm_data_set_items VALUES (2110, 600), (3642, 610), (2376, 620)",
        // A cleanse names what it removed by valid-value id: translated via the
        // message table when there is one, else the inline text.
        "INSERT INTO asm_data_set_valid_values VALUES
             (55, 950, NULL), (56, NULL, 'Burning'), (58, NULL, 'Slow')",
        "INSERT INTO asm_data_set_deployables VALUES (61, 'Medical Station')",
        "INSERT INTO ga_users VALUES (7, 'Seven'), (8, 'Eight'), (9, 'Nine')",
        "INSERT INTO ga_characters VALUES (70, 7, 680), (80, 8, 567)",
        "INSERT INTO ga_instances
             (id, instance_id, map_name, game_mode, started_at, sealed_at, outcome,
              winning_task_force, queue_id)
         VALUES (1, 2001, '1P_CPLab01_P', 'TgGame.TgGame_Mission', 1700000000, 1700000600,
                 'ATTACKERS_WIN', 1, 1),
                (2, 2002, '1P_CPLab01_P', 'TgGame.TgGame_Mission', 1700001000, 1700001600,
                 'ATTACKERS_WIN', 1, 2),
                (3, 2003, 'Push_Dust_P', 'TgGame.TgGame_Escort', 1700000000, 1700000600,
                 'ATTACKERS_WIN', 1, 2)",
        // PvE: both on the attackers. PvP: 7 attacks, 8 defends; 9 has no row.
        "INSERT INTO ga_match_player_stats
             (instance_id, user_id, character_id, task_force, kills, deaths)
         VALUES (2001, 7, 70, 1, 0, 1), (2001, 8, 80, 1, 0, 0),
                (2002, 7, 70, 1, 2, 0), (2002, 8, 80, 2, 0, 2)",
    ]
    .into_iter()
    .map(String::from)
    .collect();

    if with_events {
        sql.push(
            "CREATE TABLE ga_match_events (
                 id INTEGER PRIMARY KEY AUTOINCREMENT, instance_id INTEGER NOT NULL,
                 ts INTEGER NOT NULL, game_time REAL, event_type TEXT NOT NULL,
                 actor_user_id INTEGER, actor_character_id INTEGER, actor_bot_id INTEGER,
                 actor_task_force INTEGER, target_user_id INTEGER, target_character_id INTEGER,
                 target_bot_id INTEGER, target_task_force INTEGER, owner_user_id INTEGER,
                 owner_character_id INTEGER, device_id INTEGER, detail INTEGER,
                 flags INTEGER NOT NULL DEFAULT 0)"
                .to_string(),
        );
        // (id, instance, game_time, type, actor_user, actor_bot, actor_tf,
        //  target_user, target_bot, owner_user, device, detail, flags)
        #[rustfmt::skip]
        let events: &[EventFixture] = &[
            // PvP
            (1, 2002, Some(2.0), "JOIN", Some(7), None, Some(1), None, None, None, None, None, 0),
            (2, 2002, Some(3.0), "JOIN", Some(9), None, Some(2), None, None, None, None, None, 0),
            (3, 2002, Some(69.0), "KILL", Some(7), None, Some(1), Some(8), None, None, Some(2110), None, 4),
            (4, 2002, Some(69.0), "ASSIST", Some(9), None, Some(2), Some(8), None, None, None, Some(3), 0),
            (15, 2002, Some(69.0), "ASSIST", Some(9), None, Some(2), Some(8), None, None, None, Some(3), 0),
            (5, 2002, None, "KILL", Some(8), None, Some(2), Some(8), None, None, None, None, 1),
            (6, 2002, Some(90.0), "DEVICE_USED", Some(7), None, Some(1), None, None, None, Some(2110), None, 0),
            (7, 2002, Some(91.0), "WEIRD_NEW_TYPE", Some(7), None, Some(1), None, None, None, None, None, 0),
            (8, 2002, Some(95.0), "DEPLOYABLE_DESTROYED", Some(7), None, Some(1), None, None, Some(8), None, Some(61), 0),
            (9, 2002, Some(100.0), "CMD_SPAWNENEMY", Some(7), None, Some(1), None, None, None, None, None, 0),
            (10, 2002, Some(101.0), "AUTOBALANCE_START", None, None, None, None, None, None, None, Some(2), 0),
            (11, 2002, Some(101.0), "AUTOBALANCE_END", None, None, None, None, None, None, None, Some(2), 0),
            (12, 2002, Some(101.0), "TEAM_CHANGE", Some(9), None, Some(2), None, None, None, None, Some(1), 0),
            (13, 2002, Some(110.0), "KILL", Some(7), None, Some(1), None, Some(1300), None, None, None, 0),
            (14, 2002, Some(111.0), "KILL", None, Some(1300), Some(2), None, Some(1300), None, None, None, 0),
            // A grenade curing one teammate of two debuffs, then one Neutralize
            // Wave stripping a buff off two enemies in the same cast.
            (16, 2002, Some(120.0), "CLEANSE", Some(8), None, Some(2), Some(9), None, None, Some(2376), Some(56), 1),
            (17, 2002, Some(120.0), "CLEANSE", Some(8), None, Some(2), Some(9), None, None, Some(2376), Some(58), 2),
            (18, 2002, Some(130.0), "CLEANSE", Some(7), None, Some(1), Some(8), None, None, Some(3642), Some(55), 1),
            (19, 2002, Some(130.0), "CLEANSE", Some(7), None, Some(1), Some(9), None, None, Some(3642), Some(55), 1),
            // Two capturers on one point at one moment: one capture. Rows this
            // old call the defenders winning the bar back a capture too.
            (39, 2002, Some(135.0), "OBJECTIVE_CAPTURED", Some(8), None, Some(2), None, None, None, None, Some(60), 0),
            (40, 2002, Some(140.2), "OBJECTIVE_CAPTURED", Some(7), None, Some(1), None, None, None, None, Some(60), 0),
            (41, 2002, Some(140.2), "OBJECTIVE_CAPTURED", Some(9), None, Some(1), None, None, None, None, Some(60), 0),
            // Push, old rows: a capture every tick, so none show.
            (42, 2003, Some(5.0), "JOIN", Some(7), None, Some(1), None, None, None, None, None, 0),
            (43, 2003, Some(90.0), "OBJECTIVE_CAPTURED", Some(7), None, Some(1), None, None, None, None, Some(60), 0),
            (44, 2003, Some(90.25), "OBJECTIVE_CAPTURED", Some(7), None, Some(1), None, None, None, None, Some(60), 0),
            // Push with the point recorded (set below): a defense by two, then
            // a capture nobody was credited with.
            (45, 2003, Some(100.0), "OBJECTIVE_DEFENDED", Some(8), None, Some(2), None, None, None, None, Some(60), 0),
            (46, 2003, Some(100.0), "OBJECTIVE_DEFENDED", Some(9), None, Some(2), None, None, None, None, Some(60), 0),
            (47, 2003, Some(120.0), "OBJECTIVE_CAPTURED", None, None, Some(1), None, None, None, None, Some(60), 0),
            // PvE
            (20, 2001, Some(5.0), "JOIN", Some(7), None, Some(1), None, None, None, None, None, 0),
            (21, 2001, Some(10.0), "KILL", Some(7), None, Some(1), None, Some(1300), None, None, None, 0),
            (22, 2001, Some(10.0), "ASSIST", Some(8), None, Some(1), None, Some(1300), None, None, Some(21), 0),
            (23, 2001, Some(70.0), "KILL", Some(8), None, Some(1), None, Some(1300), None, None, None, 0),
            (24, 2001, Some(75.0), "KILL", None, Some(1300), Some(2), Some(7), None, None, None, None, 0),
            (25, 2001, Some(130.0), "KILL", Some(7), None, Some(1), None, Some(1300), None, None, None, 0),
            (26, 2001, Some(131.0), "KILL", None, Some(1300), Some(2), None, Some(1300), None, None, None, 0),
            (27, 2001, Some(140.0), "CLEANSE", Some(8), None, Some(1), Some(7), None, None, None, Some(1), 1),
            (28, 2001, Some(150.0), "DEPLOYABLE_DESTROYED", Some(7), None, Some(1), None, None, None, None, Some(61), 0),
            (29, 2001, Some(190.0), "LEAVE", Some(8), None, Some(1), None, None, None, None, None, 0),
        ];
        for &(id, instance, t, kind, au, ab, atf, tu, tb, ou, dev, detail, flags) in events {
            let started = if instance == 2002 {
                PVP_START
            } else {
                1_700_000_000
            };
            let ts = started + t.map_or(80, |t| t as i64);
            let opt = |v: Option<i64>| v.map_or("NULL".to_string(), |v| v.to_string());
            sql.push(format!(
                "INSERT INTO ga_match_events
                     (id, instance_id, ts, game_time, event_type, actor_user_id, actor_bot_id,
                      actor_task_force, target_user_id, target_bot_id, owner_user_id,
                      device_id, detail, flags)
                 VALUES ({id}, {instance}, {ts}, {}, '{kind}', {}, {}, {}, {}, {}, {}, {}, {}, {flags})",
                t.map_or("NULL".to_string(), |t| t.to_string()),
                opt(au),
                opt(ab),
                opt(atf),
                opt(tu),
                opt(tb),
                opt(ou),
                opt(dev),
                opt(detail),
            ));
        }
        // The kill names the characters played at that moment.
        sql.push(
            "UPDATE ga_match_events SET actor_character_id = 70, target_character_id = 80
              WHERE id = 3"
                .to_string(),
        );
        // A bot that belonged to a player (a turret, a drone) names its owner.
        sql.push("UPDATE ga_match_events SET owner_user_id = 8 WHERE id = 13".to_string());
        // The server's migration adds this column to an existing table.
        sql.push("ALTER TABLE ga_match_events ADD COLUMN objective_point INTEGER".to_string());
        sql.push("UPDATE ga_match_events SET objective_point = 2 WHERE id IN (45, 46, 47)".into());
    }
    sql
}

/// (id, instance, game_time, type, actor_user, actor_bot, actor_tf,
///  target_user, target_bot, owner_user, device, detail, flags)
type EventFixture = (
    i64,
    i64,
    Option<f64>,
    &'static str,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    i64,
);

struct Harness {
    dir: TempDir,
}

impl Harness {
    fn new() -> Self {
        Self {
            dir: TempDir::new().expect("temp dir"),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    async fn build(&self, with_events: bool) -> Router {
        let live_path = self.path("server.db");
        let live = db::open_read_write(&live_path, 2).await.expect("live db");
        for statement in fixture(with_events) {
            sqlx::query(&statement)
                .execute(&live)
                .await
                .unwrap_or_else(|error| panic!("{statement}: {error}"));
        }
        live.close().await;
        let pool = db::open_read_only(&live_path, 2).await.expect("reopen");

        let cfg = Config {
            bind: "127.0.0.1:0".parse().expect("addr"),
            live_db: Some(live_path.clone()),
            snapshot_db: None,
            site_db: None,
            files_dir: self.path("files"),
            images_dir: self.path("files"),
            status_ttl: std::time::Duration::from_secs(60),
            live_tick: std::time::Duration::from_secs(15),
            match_ttl: std::time::Duration::from_secs(30),
            history_ttl: std::time::Duration::from_secs(3600),
            regions_ttl: std::time::Duration::from_secs(3600),
            reports_ttl: std::time::Duration::from_secs(300),
            status_override: None,
            control_api_url: None,
            control_api_token: None,
            db_export_token: None,
            maps: Default::default(),
            news_posting_mode: webapi::news::PostingMode::Open,
            site_url: "https://example.test".to_string(),
        };
        app(AppState::new(cfg, Some(pool), None, None))
    }
}

async fn get(app: &Router, uri: &str) -> (StatusCode, Value, String) {
    let request = Request::builder()
        .uri(uri)
        .body(Body::empty())
        .expect("request");
    let response = app.clone().oneshot(request).await.expect("response");
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 4 << 20)
        .await
        .expect("body");
    let raw = String::from_utf8_lossy(&body).to_string();
    let json = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (status, json, raw)
}

fn types(timeline: &Value) -> Vec<&str> {
    timeline["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .map(|entry| entry["type"].as_str().expect("type"))
        .collect()
}

#[tokio::test]
async fn a_pvp_timeline_reads_as_a_play_by_play() {
    let harness = Harness::new();
    let router = harness.build(true).await;
    let (status, timeline, raw) = get(&router, "/api/matches/2002/timeline").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(timeline["kind"], "pvp");
    assert_eq!(
        types(&timeline),
        [
            "join",
            "join",
            "kill",
            "kill",
            "deployable_destroyed",
            "command",
            "autobalance",
            "team_change",
            "kill",
            "cleanse",
            "neutralize",
            "objective_defended",
            "objective_captured",
        ]
    );
    let entries = &timeline["entries"];

    // The kill carries its weapon, its assisters and the carrier flag.
    assert_eq!(entries[2]["t"], 69.0);
    assert_eq!(entries[2]["actor"], json!({"user": 7}));
    assert_eq!(entries[2]["target"], json!({"user": 8}));
    assert_eq!(
        entries[2]["device"],
        json!({"id": 2110, "name": "Plasma Rifle"})
    );
    // The classes played at that moment, for the icons beside the names.
    assert_eq!(entries[2]["classes"], json!({"7": "Assault", "8": "Medic"}));
    assert!(entries[0].get("classes").is_none());
    assert_eq!(entries[2]["assists"], json!([9]));
    assert_eq!(entries[2]["carrier"], true);
    assert_eq!(entries[2]["self_kill"], false);

    // No game clock: the wall clock since the start stands in.
    assert_eq!(entries[3]["t"], 80.0);
    assert_eq!(entries[3]["self_kill"], true);

    assert_eq!(entries[4]["deployable"], "Medical Station");
    assert_eq!(entries[4]["owner"], 8);
    assert_eq!(entries[5]["command"], "-spawnenemy");
    assert_eq!(entries[6]["moved"], 2);
    assert_eq!(entries[7]["team"], "Attackers");

    // PvP keeps a bot kill, and drops a bot killing a bot.
    assert_eq!(entries[8]["target"], json!({"bot": "Minion Android"}));
    assert_eq!(entries[8]["owner"], 8);
    // A player victim has no owner.
    assert!(entries[2]["owner"].is_null());

    // A cure says what it cured; one cast is one entry.
    assert_eq!(entries[9]["actor"], 8);
    assert_eq!(entries[9]["device"]["name"], "Purge Grenade");
    assert_eq!(
        entries[9]["effects"],
        json!([{"target": {"user": 9}, "removed": ["Burning", "Slow"]}])
    );
    // Neutralize Wave strips enemy buffs: not a cleanse, and it names the buff.
    assert_eq!(entries[10]["actor"], 7);
    assert_eq!(
        entries[10]["effects"],
        json!([
            {"target": {"user": 8}, "removed": ["Regeneration"]},
            {"target": {"user": 9}, "removed": ["Regeneration"]},
        ])
    );

    assert_eq!(entries[11]["players"], json!([8]));
    assert_eq!(entries[11]["objective"], "“Payload”");
    assert_eq!(entries[12]["players"], json!([7, 9]));
    assert_eq!(entries[12]["team"], 1);

    // A player with no scoreboard row is still named, on the side they played.
    assert_eq!(timeline["players"]["9"]["name"], "Nine");
    assert_eq!(timeline["players"]["9"]["task_force"], 2);
    assert_eq!(timeline["players"]["7"]["name"], "Seven");
    assert_eq!(timeline["players"]["7"]["class"], "Assault");
    assert!(timeline["players"]["9"]["class"].is_null());
    assert_eq!(timeline["players"]["8"]["task_force"], 2);

    assert!(timeline["bot_kills_per_minute"].is_null());
    assert!(!raw.contains("DEVICE_USED"));
    assert!(!raw.contains("WEIRD_NEW_TYPE"));
    assert!(!raw.contains("ASSIST"));
}

#[tokio::test]
async fn a_pve_timeline_keeps_the_moments_and_counts_the_bots() {
    let harness = Harness::new();
    let router = harness.build(true).await;
    let (status, timeline, _) = get(&router, "/api/matches/2001/timeline").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(timeline["kind"], "pve");
    assert_eq!(types(&timeline), ["join", "kill", "leave"]);
    assert_eq!(
        timeline["entries"][1]["actor"],
        json!({"bot": "Minion Android"})
    );
    assert_eq!(timeline["entries"][1]["target"], json!({"user": 7}));
    assert_eq!(
        timeline["bot_kills_per_minute"],
        json!([
            {"minute": 0, "kills": {"1": 1}},
            {"minute": 1, "kills": {"1": 1}},
            {"minute": 2, "kills": {"1": 1}},
            {"minute": 3, "kills": {}},
        ])
    );
}

#[tokio::test]
async fn a_push_match_shows_checkpoints_only_when_the_point_was_recorded() {
    let harness = Harness::new();
    let router = harness.build(true).await;
    let (status, timeline, _) = get(&router, "/api/matches/2003/timeline").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        types(&timeline),
        ["join", "objective_defended", "objective_captured"]
    );
    let entries = &timeline["entries"];
    assert_eq!(entries[1]["players"], json!([8, 9]));
    assert_eq!(entries[1]["objective"], "“Payload” (checkpoint 2)");
    // Nobody credited: the side still says who took it.
    assert_eq!(entries[2]["players"], json!([]));
    assert_eq!(entries[2]["team"], 1);
}

#[tokio::test]
async fn a_snapshot_without_the_point_column_still_has_a_timeline() {
    let harness = Harness::new();
    let router = harness.build(true).await;
    let live = db::open_read_write(&harness.path("server.db"), 1)
        .await
        .expect("live db");
    sqlx::query("ALTER TABLE ga_match_events DROP COLUMN objective_point")
        .execute(&live)
        .await
        .expect("drop column");
    live.close().await;
    let (status, timeline, _) = get(&router, "/api/matches/2003/timeline").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(types(&timeline)[0], "join");
}

#[tokio::test]
async fn an_unknown_match_or_junk_id_is_a_404() {
    let harness = Harness::new();
    let router = harness.build(true).await;
    for uri in ["/api/matches/999999/timeline", "/api/matches/abc/timeline"] {
        let (status, _, raw) = get(&router, uri).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
        assert!(!raw.to_lowercase().contains("sql"), "{uri}: {raw}");
    }
}

#[tokio::test]
async fn a_snapshot_without_events_gives_an_empty_timeline() {
    let harness = Harness::new();
    let router = harness.build(false).await;
    let (status, timeline, _) = get(&router, "/api/matches/2002/timeline").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(timeline["entries"], json!([]));
}

#[tokio::test]
async fn the_match_page_knows_whether_a_timeline_exists() {
    let with = Harness::new();
    let router = with.build(true).await;
    let (status, detail, _) = get(&router, "/api/matches/2002").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["has_timeline"], true);

    let without = Harness::new();
    let router = without.build(false).await;
    let (_, detail, _) = get(&router, "/api/matches/2002").await;
    assert_eq!(detail["has_timeline"], false);
}
