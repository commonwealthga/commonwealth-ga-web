//! PvP session reports: the night index and one night in full.
//!
//! The fixture plays two nights with real device rows and events, one night
//! whose matches carry no statistics at all, and every shape of match the report
//! has to sift out: an abandoned one, a one-player spawn, a PvE queue, a ghost
//! stat row, and a reconnect. Those five are the rules that move every number on
//! the page, so they are pinned here rather than trusted.

use std::path::PathBuf;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::Value;
use sqlx::SqlitePool;
use tempfile::TempDir;
use tower::ServiceExt;
use webapi::config::Config;
use webapi::{AppState, app, db};

struct Harness {
    dir: TempDir,
}

/// 2026-11-08T18:14:00Z and friends — the nights the fixture plays.
const NIGHT: i64 = 1_794_161_640;
const EVENING: i64 = 1_794_164_400;
const LATE: i64 = 1_794_168_000;
const PREVIOUS_NIGHT: i64 = 1_794_076_560;
const OLD_NIGHT: i64 = 1_779_213_600;

impl Harness {
    fn new() -> Self {
        Self {
            dir: TempDir::new().expect("temp dir"),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    async fn build(&self) -> Router {
        self.build_with(&[]).await
    }

    /// The same fixture with a website database and a live session for `user_id`,
    /// which is what makes a request carry a viewer.
    async fn build_signed_in(&self, user_id: i64, username: &str) -> (Router, String) {
        let site_path = self.path("site.db");
        let site = db::open_read_write(&site_path, 2).await.expect("site db");
        webapi::auth::migrate(&site).await.expect("migrate");
        let token = webapi::auth::create_session(&site, user_id, username)
            .await
            .expect("session");
        site.close().await;

        let router = self.build_with_site(&site_path).await;
        (router, token)
    }

    /// The same fixture, with `statements` run against the live database before
    /// it is reopened read-only.
    async fn build_with(&self, statements: &[&str]) -> Router {
        self.build_full(statements, None).await
    }

    async fn build_with_site(&self, site_path: &std::path::Path) -> Router {
        self.build_full(&[], Some(site_path.to_path_buf())).await
    }

    async fn build_full(
        &self,
        statements: &[&str],
        site_path: Option<std::path::PathBuf>,
    ) -> Router {
        let live_path = self.path("server.db");
        let live = db::open_read_write(&live_path, 2).await.expect("live db");

        for ddl in [
            "CREATE TABLE ga_users (id INTEGER PRIMARY KEY, username TEXT)",
            "CREATE TABLE ga_characters (id INTEGER PRIMARY KEY, user_id INTEGER, profile_id INTEGER)",
            "CREATE TABLE ga_instances (
                 id INTEGER PRIMARY KEY, instance_id INTEGER NOT NULL, map_name TEXT NOT NULL,
                 game_mode TEXT NOT NULL, started_at INTEGER NOT NULL, sealed_at INTEGER,
                 outcome TEXT, winning_task_force INTEGER, is_home_map INTEGER NOT NULL DEFAULT 0,
                 queue_id INTEGER, node_id INTEGER NOT NULL DEFAULT 0)",
            "CREATE TABLE ga_queues (queue_id INTEGER, name TEXT, name_msg_id INTEGER,
                                     desc_msg_id INTEGER, location_value_id INTEGER)",
            "CREATE TABLE ga_match_player_stats (
                 instance_id INTEGER NOT NULL, user_id INTEGER NOT NULL, character_id INTEGER,
                 task_force INTEGER, rep_points INTEGER, kills INTEGER, assists INTEGER,
                 damage_taken INTEGER, damage_dealt INTEGER, buff_value INTEGER, healing INTEGER,
                 defense INTEGER, deaths INTEGER, obj_points INTEGER, bot_kills INTEGER,
                 capture_seconds REAL, contest_seconds REAL, objective_captures INTEGER,
                 beacon_spawns_provided INTEGER, beacon_spawns_used INTEGER,
                 beacons_destroyed INTEGER, time_played_seconds REAL)",
            "CREATE TABLE ga_match_device_stats (
                 instance_id INTEGER NOT NULL, user_id INTEGER NOT NULL, character_id INTEGER,
                 task_force INTEGER, device_id INTEGER, damage INTEGER, healing INTEGER,
                 player_kills INTEGER, bot_kills INTEGER, debuffs_removed INTEGER,
                 overheal INTEGER, uses INTEGER, power_restored INTEGER, power_wasted INTEGER,
                 buffed_damage_dealt INTEGER, protected_damage_taken INTEGER, rescues INTEGER,
                 boost_targets INTEGER, boost_overwrites INTEGER, boost_wasted_secs INTEGER)",
            "CREATE TABLE ga_match_events (
                 id INTEGER PRIMARY KEY, instance_id INTEGER, ts INTEGER, game_time REAL,
                 event_type TEXT, actor_user_id INTEGER, actor_character_id INTEGER,
                 actor_bot_id INTEGER, actor_task_force INTEGER, target_user_id INTEGER,
                 target_character_id INTEGER, target_bot_id INTEGER, target_task_force INTEGER,
                 owner_user_id INTEGER, owner_character_id INTEGER, device_id INTEGER,
                 detail INTEGER, flags INTEGER)",
            "CREATE TABLE asm_data_set_items (id INTEGER PRIMARY KEY, item_id INTEGER,
                                              name_msg_id INTEGER)",
            "CREATE TABLE asm_data_set_msg_translations (msg_id INTEGER, message TEXT)",
            "CREATE TABLE asm_data_set_valid_values (id INTEGER PRIMARY KEY, value_id INTEGER,
                                                     text_msg_id INTEGER,
                                                     text_msg_translated TEXT)",
            "CREATE TABLE map_game_info (map_game_id INTEGER, map_name TEXT,
                                         friendly_name_msg_id INTEGER)",
            "CREATE TABLE ga_sites (id INTEGER PRIMARY KEY, name_msg_id INTEGER NOT NULL DEFAULT 0,
                                    label TEXT NOT NULL DEFAULT '',
                                    enabled INTEGER NOT NULL DEFAULT 1,
                                    sort_order INTEGER NOT NULL DEFAULT 0)",
            "CREATE TABLE ga_nodes (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE,
                                    site INTEGER NOT NULL DEFAULT 0,
                                    address TEXT NOT NULL DEFAULT '',
                                    capacity INTEGER NOT NULL DEFAULT 0,
                                    home_map INTEGER NOT NULL DEFAULT 0,
                                    enabled INTEGER NOT NULL DEFAULT 1, key_sealed TEXT,
                                    updated_at INTEGER NOT NULL DEFAULT 0)",
        ] {
            sqlx::query(ddl).execute(&live).await.expect("ddl");
        }

        // Queues: two PvP, one PvE (which the report must ignore). Each has a
        // translated name, because that is what the report shows; the short code
        // is only the fallback.
        for (id, name, msg_id) in [
            (1_i64, "umax", 800_i64),
            (2, "merc", 801),
            (7, "1v1", 802),
            (74, "challenge", 803),
        ] {
            sqlx::query("INSERT INTO ga_queues (queue_id, name, name_msg_id) VALUES (?, ?, ?)")
                .bind(id)
                .bind(name)
                .bind(msg_id)
                .execute(&live)
                .await
                .expect("queue");
        }

        for (id, name) in [
            (1_i64, "Zipe"),
            (2, "Darkviking"),
            (3, "Deadly"),
            (4, "Ghost"),
        ] {
            sqlx::query("INSERT INTO ga_users (id, username) VALUES (?, ?)")
                .bind(id)
                .bind(name)
                .execute(&live)
                .await
                .expect("user");
        }
        // Profile ids are the game's own: 680 Assault, 567 Medic, 681 Recon.
        for (character, user, profile) in [
            (10_i64, 1_i64, 680_i64),
            (20, 2, 567),
            (30, 3, 567),
            (40, 4, 681),
            // A second character for the same player, on the same class: the
            // reconnect case.
            (11, 1, 680),
        ] {
            sqlx::query("INSERT INTO ga_characters (id, user_id, profile_id) VALUES (?, ?, ?)")
                .bind(character)
                .bind(user)
                .bind(profile)
                .execute(&live)
                .await
                .expect("character");
        }

        sqlx::query("INSERT INTO map_game_info (map_game_id, map_name, friendly_name_msg_id) VALUES (1, '1P_CPLab01_P', 300)")
            .execute(&live)
            .await
            .expect("map");
        for (msg_id, message) in [
            (300_i64, "Sector 20 Agent Inception Center"),
            (900, "Healing Wave"),
            (901, "Inferno-X Cannon"),
            (902, "Neutralize Wave"),
            (903, "Harken SMG"),
            (950, "Regeneration"),
            (800, "Ultra Max Security"),
            (801, "Mercenary"),
            (802, "Challenge"),
            (803, "Challenge Matches"),
        ] {
            sqlx::query(
                "INSERT INTO asm_data_set_msg_translations (msg_id, message) VALUES (?, ?)",
            )
            .bind(msg_id)
            .bind(message)
            .execute(&live)
            .await
            .expect("translation");
        }
        for (item_id, name_msg_id) in [(2376_i64, 900_i64), (2914, 901), (3642, 902), (5798, 903)] {
            sqlx::query("INSERT INTO asm_data_set_items (item_id, name_msg_id) VALUES (?, ?)")
                .bind(item_id)
                .bind(name_msg_id)
                .execute(&live)
                .await
                .expect("item");
        }
        // `detail` on a CLEANSE event is a valid-value id; the translation is how
        // the report names the debuff.
        sqlx::query("INSERT INTO asm_data_set_valid_values (value_id, text_msg_id, text_msg_translated) VALUES (55, 950, 'Regeneration')")
            .execute(&live)
            .await
            .expect("valid value");

        for (id, label) in [(2_i64, "Europe")] {
            sqlx::query("INSERT INTO ga_sites (id, label) VALUES (?, ?)")
                .bind(id)
                .bind(label)
                .execute(&live)
                .await
                .expect("site");
        }

        // ---- the night ----
        // 1001: a two-player merc match, ATTACKERS_WIN. Zipe reconnects, so his
        //      performance is two stints that must be summed into one game.
        // 1002: the full four-player match with device rows and events.
        // 1003: abandoned — not a match at all.
        // 1004: a one-player spawn — not a match either.
        // 1005: a PvE queue with real stats — a match, but not a PvP report's.
        // 1006: the previous night's 1v1.
        // 1007: an old night whose matches carry no statistics.
        for (id, queue, started, outcome, winner) in [
            (1001_i64, 2_i64, NIGHT, Some("ATTACKERS_WIN"), Some(1_i64)),
            (1002, 2, EVENING, Some("DEFENDERS_WIN"), Some(2)),
            (1003, 2, LATE, Some("ABANDONED"), None),
            (1004, 2, LATE + 600, Some("ATTACKERS_WIN"), Some(1)),
            (1005, 1, LATE + 1200, Some("ATTACKERS_WIN"), Some(1)),
            (1006, 7, PREVIOUS_NIGHT, Some("ATTACKERS_WIN"), Some(1)),
            (1007, 2, OLD_NIGHT, Some("ATTACKERS_WIN"), Some(1)),
        ] {
            sqlx::query(
                "INSERT INTO ga_instances
                 (id, instance_id, map_name, game_mode, started_at, sealed_at, outcome,
                  winning_task_force, is_home_map, queue_id, node_id)
                 VALUES (?, ?, '1P_CPLab01_P', 'TgGame.TgGame_Mission', ?, ?, ?, ?, 0, ?, 0)",
            )
            .bind(id)
            .bind(id)
            .bind(started)
            .bind(started + 600)
            .bind(outcome)
            .bind(winner)
            .bind(queue)
            .execute(&live)
            .await
            .expect("instance");
        }

        // (instance, user, character, side, kills, deaths, assists, damage dealt,
        //  damage taken, healing, obj, bots, seconds)
        for row in [
            (
                1001_i64,
                1_i64,
                10_i64,
                1_i64,
                20_i64,
                4_i64,
                3_i64,
                300_000_i64,
                100_000_i64,
                0_i64,
                1_000_i64,
                5_i64,
                600.0_f64,
            ),
            // The reconnect: same player, another character, added on top.
            (1001, 1, 11, 1, 10, 2, 1, 100_000, 50_000, 0, 500, 2, 300.0),
            (
                1001, 2, 20, 2, 8, 18, 4, 120_000, 210_000, 60_000, 500, 1, 900.0,
            ),
            (
                1001, 3, 30, 2, 3, 10, 2, 50_000, 40_000, 30_000, 100, 0, 600.0,
            ),
            (1002, 1, 10, 1, 12, 9, 6, 180_000, 140_000, 0, 800, 3, 900.0),
            (
                1002, 2, 20, 2, 4, 6, 9, 60_000, 80_000, 150_000, 400, 0, 900.0,
            ),
            (
                1002, 3, 30, 2, 9, 7, 5, 160_000, 90_000, 20_000, 300, 4, 900.0,
            ),
            // A ghost row: every counting column at zero.
            (1002, 4, 40, 1, 0, 0, 0, 0, 0, 0, 0, 0, 900.0),
            (1004, 1, 10, 1, 5, 1, 0, 40_000, 10_000, 0, 0, 0, 300.0),
            (1005, 1, 10, 1, 30, 2, 4, 500_000, 20_000, 0, 0, 40, 900.0),
            (
                1005, 2, 20, 1, 6, 3, 12, 90_000, 40_000, 200_000, 0, 0, 900.0,
            ),
            (1006, 1, 10, 1, 15, 5, 2, 200_000, 80_000, 0, 200, 1, 840.0),
            (
                1006, 2, 20, 2, 5, 15, 4, 90_000, 190_000, 80_000, 200, 0, 840.0,
            ),
        ] {
            sqlx::query(
                "INSERT INTO ga_match_player_stats
                 (instance_id, user_id, character_id, task_force, rep_points, kills, assists,
                  damage_taken, damage_dealt, buff_value, healing, defense, deaths, obj_points,
                  bot_kills, capture_seconds, contest_seconds, objective_captures,
                  beacon_spawns_provided, beacon_spawns_used, beacons_destroyed, time_played_seconds)
                 VALUES (?, ?, ?, ?, 0, ?, ?, ?, ?, 0, ?, 0, ?, ?, ?, 0, 0, 0, 0, 0, 0, ?)",
            )
            .bind(row.0)
            .bind(row.1)
            .bind(row.2)
            .bind(row.3)
            .bind(row.4) // kills
            .bind(row.6) // assists
            .bind(row.8) // damage taken
            .bind(row.7) // damage dealt
            .bind(row.9) // healing
            .bind(row.5) // deaths
            .bind(row.10) // objective points
            .bind(row.11) // bot kills
            .bind(row.12) // seconds
            .execute(&live)
            .await
            .expect("stat row");
        }

        // Beacons are rare enough to deserve a board and no column, so only one
        // player touches them: three across the night, nobody else any.
        for (instance, user, count) in [(1001_i64, 3_i64, 1_i64), (1002, 3, 2)] {
            sqlx::query(
                "UPDATE ga_match_player_stats SET beacons_destroyed = ?
                  WHERE instance_id = ? AND user_id = ?",
            )
            .bind(count)
            .bind(instance)
            .bind(user)
            .execute(&live)
            .await
            .expect("beacons");
        }

        // Device rows for 1002: the medic's support night, a Neutralize stint, and
        // two weapons.
        for (
            user,
            device,
            damage,
            healing,
            kills,
            debuffs,
            overheal,
            uses,
            rescues,
            boost,
            protected,
        ) in [
            (
                2_i64,
                2376_i64,
                0_i64,
                120_000_i64,
                0_i64,
                0_i64,
                80_000_i64,
                40_i64,
                4_i64,
                5_i64,
                9_000_i64,
            ),
            (3, 3642, 4_000, 0, 0, 11, 0, 3, 0, 0, 0),
            (1, 2914, 180_000, 0, 12, 0, 0, 300, 0, 0, 0),
            (3, 5798, 40_000, 0, 8, 0, 0, 120, 0, 0, 0),
        ] {
            sqlx::query(
                "INSERT INTO ga_match_device_stats
                 (instance_id, user_id, device_id, damage, healing, player_kills, debuffs_removed,
                  overheal, uses, rescues, boost_targets, protected_damage_taken)
                 VALUES (1002, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(user)
            .bind(device)
            .bind(damage)
            .bind(healing)
            .bind(kills)
            .bind(debuffs)
            .bind(overheal)
            .bind(uses)
            .bind(rescues)
            .bind(boost)
            .bind(protected)
            .execute(&live)
            .await
            .expect("device row");
        }

        // Events: one Neutralize cast stripping two enemies at once, one cure, and
        // a save that reached two teammates in a single delivery.
        for (id, event, actor, target, owner, device, detail, flags, game_time) in [
            (
                1_i64,
                "CLEANSE",
                3_i64,
                Some(1_i64),
                None,
                3642_i64,
                55_i64,
                1_i64,
                300.0_f64,
            ),
            (2, "CLEANSE", 3, Some(2), None, 3642, 55, 1, 300.0),
            (3, "CLEANSE", 2, Some(1), None, 2376, 55, 1, 120.0),
            (4, "SAVIOR", 2, Some(1), None, 2376, 0, 0, 240.0),
            (5, "SAVIOR", 2, Some(3), None, 2376, 0, 0, 240.0),
            (6, "BOOST_OVERWRITE", 3, None, Some(2), 999, 12, 0, 500.0),
            (7, "BOOST_OVERWRITE", 3, None, Some(2), 999, 0, 0, 520.0),
            (8, "BOOST_OVERWRITE", 3, None, Some(2), 999, 0, 0, 540.0),
        ] {
            sqlx::query(
                "INSERT INTO ga_match_events
                 (id, instance_id, ts, game_time, event_type, actor_user_id, target_user_id,
                  owner_user_id, device_id, detail, flags)
                 VALUES (?, 1002, 0, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(id)
            .bind(game_time)
            .bind(event)
            .bind(actor)
            .bind(target)
            .bind(owner)
            .bind(device)
            .bind(detail)
            .bind(flags)
            .execute(&live)
            .await
            .expect("event");
        }

        // Deaths that are suicides, plus the deaths that are not: the report
        // reads them from the events alone, so every shape that must *not*
        // count is pinned here as well.
        //
        //   (id, event, actor, actor char, target, target char, flags)
        //   20-21: Darkviking died twice with no killer — a hazard, a fall.
        //   22:    Zipe's own device killed him: flags & 1 is the server's
        //          "self-inflicted" marker, actor = target.
        //   23:    an ordinary kill, so a plain KILL is not a suicide.
        //   24:    a pet kill (flag 2 alone) is not a suicide either.
        //   25:    a death for the player whose only stat row is a ghost: the
        //          board must not invent a name the per-player table lacks.
        for (id, event, actor, actor_char, target, target_char, flags) in [
            (20_i64, "DEATH", None, None, 2_i64, 20_i64, 0_i64),
            (21, "DEATH", None, None, 2, 20, 0),
            (22, "KILL", Some(1_i64), Some(10_i64), 1, 10, 1),
            (23, "KILL", Some(3), Some(30), 2, 20, 0),
            (24, "KILL", Some(3), Some(30), 2, 20, 2),
            (25, "DEATH", None, None, 4, 40, 0),
        ] {
            sqlx::query(
                "INSERT INTO ga_match_events
                 (id, instance_id, ts, game_time, event_type, actor_user_id,
                  actor_character_id, target_user_id, target_character_id, flags)
                 VALUES (?, 1002, 0, 400, ?, ?, ?, ?, ?, ?)",
            )
            .bind(id)
            .bind(event)
            .bind(actor)
            .bind(actor_char)
            .bind(target)
            .bind(target_char)
            .bind(flags)
            .execute(&live)
            .await
            .expect("death event");
        }

        for statement in statements {
            sqlx::query(statement)
                .execute(&live)
                .await
                .unwrap_or_else(|error| panic!("{statement}: {error}"));
        }

        live.close().await;
        let pool: SqlitePool = db::open_read_only(&live_path, 2).await.expect("reopen");
        let site = match &site_path {
            Some(path) => Some(db::open_read_write(path, 2).await.expect("reopen site db")),
            None => None,
        };

        app(AppState::new(
            self.config(&live_path, site_path.as_deref()),
            Some(pool),
            None,
            site,
        ))
    }

    fn config(&self, live_path: &std::path::Path, site_path: Option<&std::path::Path>) -> Config {
        Config {
            bind: "127.0.0.1:0".parse().expect("addr"),
            live_db: Some(live_path.to_path_buf()),
            snapshot_db: None,
            site_db: site_path.map(std::path::Path::to_path_buf),
            files_dir: self.path("files"),
            images_dir: self.path("files"),
            status_ttl: std::time::Duration::from_secs(0),
            live_tick: std::time::Duration::from_secs(15),
            match_ttl: std::time::Duration::from_secs(0),
            history_ttl: std::time::Duration::from_secs(0),
            regions_ttl: std::time::Duration::from_secs(0),
            reports_ttl: std::time::Duration::from_secs(0),
            status_override: None,
            control_api_url: None,
            control_api_token: None,
            db_export_token: None,
            maps: Default::default(),
            news_posting_mode: webapi::news::PostingMode::Open,
            site_url: "https://example.test".to_string(),
        }
    }
}

async fn get_with_session(app: &Router, uri: &str, token: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .uri(uri)
        .header("cookie", format!("cw_session={token}"))
        .body(Body::empty())
        .expect("request");
    let response = app.clone().oneshot(request).await.expect("response");
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 8 << 20)
        .await
        .expect("body");
    let json = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (status, json)
}

async fn get(app: &Router, uri: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .uri(uri)
        .body(Body::empty())
        .expect("request");
    let response = app.clone().oneshot(request).await.expect("response");
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 8 << 20)
        .await
        .expect("body");
    let json = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (status, json)
}

/// The row whose `name` or `label` equals `value` — a player by name, a board by
/// its title.
fn row<'a>(rows: &'a [Value], value: &str) -> &'a Value {
    rows.iter()
        .find(|row| row["name"] == value || row["label"] == value)
        .unwrap_or_else(|| panic!("{value} in {rows:?}"))
}

#[tokio::test]
async fn the_index_lists_the_nights_that_have_a_report() {
    let harness = Harness::new();
    let router = harness.build().await;

    let (status, body) = get(&router, "/api/pvp-reports").await;
    assert_eq!(status, StatusCode::OK);

    let dates: Vec<&str> = body["reports"]
        .as_array()
        .expect("reports")
        .iter()
        .filter_map(|report| report["date"].as_str())
        .collect();
    // Newest first, and only nights that can actually be reported: the PvE
    // queue's matches and the abandoned one are not on the list, and neither is
    // the old night that has no statistics.
    assert_eq!(dates, vec!["2026-11-08", "2026-11-07"]);
    assert_eq!(body["latest"], "2026-11-08");

    let night = &body["reports"][0];
    // 1001 + 1002 count; 1003 is abandoned, 1004 has one player, 1005 is PvE.
    assert_eq!(night["matches"], 2);
    assert_eq!(night["players"], 3, "the ghost row is not a player");
    assert_eq!(night["kills"], 66);
    assert_eq!(night["first_match"], "18:14");
    assert_eq!(night["last_match"], "19:00");
    assert_eq!(night["top"]["name"], "Zipe");
    // Only the queues actually played that night, named by the client's string
    // table rather than by a list kept in the website.
    assert_eq!(
        night["queues"],
        serde_json::json!([{"code": "merc", "label": "Mercenary", "matches": 2}])
    );
    assert_eq!(body["queue"], Value::Null, "unfiltered by default");
}

#[tokio::test]
async fn the_index_carries_the_archives_boards() {
    let harness = Harness::new();
    let router = harness.build().await;

    let (status, body) = get(&router, "/api/pvp-reports").await;
    assert_eq!(status, StatusCode::OK);

    // Both nights, both queues: the fixture's whole history in one set of cards.
    let all = &body["all_time"];
    assert_eq!(
        all["matches"], 3,
        "1001 and 1002, and 1006 the night before"
    );
    assert_eq!(all["player_count"], 3, "the ghost row is never a player");
    assert_eq!(all["since"], "2026-11-07");

    let kills = row(all["boards"].as_array().expect("boards"), "Most kills");
    assert_eq!(kills["key"], "kills");
    // Zipe's reconnect is summed, and so is every night: 20 + 10 + 12 + 15.
    assert_eq!(kills["rows"][0]["name"], "Zipe");
    assert_eq!(kills["rows"][0]["value"], 57.0);
    assert_eq!(kills["rows"][1]["name"], "Darkviking");
    assert_eq!(kills["rows"][1]["value"], 17.0);
    assert_eq!(kills["rows"][2]["value"], 12.0);
    // No class icons up here: over the archive almost everybody has played every
    // class, so the row carries no class list at all and the columns stay wide.
    assert!(
        kills["rows"][0].get("classes").is_none(),
        "the archive's rows do not name classes: {}",
        kills["rows"][0]
    );

    // Suicides come from the events, as they do in a night's report.
    let suicides = row(all["boards"].as_array().expect("boards"), "Most suicides");
    assert_eq!(suicides["rows"][0]["name"], "Darkviking");
    assert_eq!(suicides["rows"][0]["value"], 2.0);
    assert_eq!(suicides["rows"][1]["value"], 1.0);

    // Games and wins are counted per match, not per row: Zipe played both merc
    // matches (one of them twice over, after the reconnect) and the duel.
    let wins = all["wins_board"].as_array().expect("wins");
    assert_eq!(wins[0]["name"], "Zipe");
    assert_eq!(wins[0]["value"], 2.0);
    // Three games clears the K/D floor, so the board exists: 57 kills to 20 deaths.
    let kd = all["kd_board"].as_array().expect("kd");
    assert_eq!(kd[0]["name"], "Zipe");
    assert_eq!(kd[0]["value"], 2.85);

    // The class tabs, built the same way a night's are.
    let classes: Vec<&str> = all["class_boards"]
        .as_array()
        .expect("class boards")
        .iter()
        .filter_map(|group| group["label"].as_str())
        .collect();
    assert_eq!(classes, vec!["Assault", "Medic"]);
    let assault = row(
        all["class_boards"].as_array().expect("class boards"),
        "Assault",
    );
    assert_eq!(assault["player_count"], 1);
    assert_eq!(
        row(
            assault["boards"].as_array().expect("assault boards"),
            "Most kills"
        )["rows"][0]["value"],
        57.0
    );

    // The filter the page offers narrows the boards as well as the list: a reader
    // looking at duels is not shown mercenary totals under the same heading.
    let (status, duels) = get(&router, "/api/pvp-reports?queue=1v1").await;
    assert_eq!(status, StatusCode::OK);
    let all = &duels["all_time"];
    assert_eq!(all["matches"], 1);
    assert_eq!(all["player_count"], 2);
    assert_eq!(all["since"], "2026-11-07");
    let kills = row(all["boards"].as_array().expect("boards"), "Most kills");
    assert_eq!(kills["rows"].as_array().expect("rows").len(), 2);
    assert_eq!(kills["rows"][0]["name"], "Zipe");
    assert_eq!(kills["rows"][0]["value"], 15.0);
}

#[tokio::test]
async fn a_night_adds_up() {
    let harness = Harness::new();
    let router = harness.build().await;

    let (status, body) = get(&router, "/api/pvp-reports/2026-11-08").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["date"], "2026-11-08");
    assert_eq!(body["no_stats"], false);
    assert_eq!(body["match_count"], 2);
    assert_eq!(body["player_count"], 3);
    assert_eq!(
        body["queues"],
        serde_json::json!([{"code": "merc", "label": "Mercenary", "matches": 2}]),
        "the queues this night hosted, not every queue the site reports on"
    );

    // Zipe's reconnect is one game, and his two stints are added together:
    // 20 + 10 kills in the first match, then 12 in the second, not just the
    // longest stint's 20.
    let zipe_kills = 20 + 10 + 12;
    assert_eq!(body["totals"]["kills"], zipe_kills + 8 + 4 + 3 + 9);
    assert_eq!(
        body["totals"]["healing"],
        60_000 + 150_000 + 30_000 + 20_000
    );
    assert_eq!(body["totals"]["beacons_destroyed"], 3);

    let players = body["players"].as_array().expect("players");
    assert_eq!(players.len(), 3);
    let zipe = row(players, "Zipe");
    assert_eq!(zipe["kills"], zipe_kills);
    assert_eq!(zipe["games"], 2, "a reconnect is still one match");
    // Won the first, lost the second: two games, two sides, one win.
    assert_eq!(zipe["wins"], 1);
    assert_eq!(zipe["deaths"], 4 + 2 + 9);
    assert_eq!(zipe["kd"], 2.8);
    // boards are sorted by the board's own field, and the top row is the leader
    let top_kills = &body["boards"][0];
    assert_eq!(top_kills["key"], "kills");
    assert_eq!(top_kills["rows"][0]["name"], "Zipe");
    assert_eq!(top_kills["rows"][0]["value"], zipe_kills as f64);
    // A night's rows carry the classes behind them: two matches, both Assault.
    assert_eq!(
        top_kills["rows"][0]["classes"],
        serde_json::json!([{ "name": "Assault", "games": 2 }])
    );

    // Beacons get a board of their own; most players never touch one, so they do
    // not get a column in the per-player table either.
    let beacons = row(
        body["boards"].as_array().expect("boards"),
        "Most beacons destroyed",
    );
    assert_eq!(beacons["key"], "beacons_destroyed");
    assert_eq!(beacons["rows"][0]["name"], "Deadly");
    assert_eq!(beacons["rows"][0]["value"], 3.0);
    assert_eq!(
        beacons["rows"].as_array().expect("rows").len(),
        1,
        "everyone else is on zero, and a board of zeroes is not a board"
    );

    // Class tabs: Assault for Zipe, Medic for the other two — no Recon tab,
    // because the only Recon row was the ghost.
    let classes: Vec<&str> = body["class_boards"]
        .as_array()
        .expect("class boards")
        .iter()
        .filter_map(|group| group["label"].as_str())
        .collect();
    assert_eq!(classes, vec!["Assault", "Medic"]);
    let medic = &body["class_boards"][1];
    assert_eq!(medic["player_count"], 2);
    assert_eq!(medic["key"], "medic");

    // The match table carries the ids the archive links to.
    let matches = body["matches"].as_array().expect("matches");
    assert_eq!(matches.len(), 2);
    assert_eq!(matches[0]["instance_id"], 1001);
    assert_eq!(matches[0]["map"], "Sector 20 Agent Inception Center");
    assert_eq!(matches[0]["sides"], "1 v 2");
    assert_eq!(matches[0]["queue_label"], "Mercenary");
    assert_eq!(matches[1]["time"], "19:00");
    assert_eq!(matches[1]["outcome"], "DEFENDERS_WIN");

    // Highlights are prose with the names still separable, and every name is a
    // link the page can render.
    let highlights = body["highlights"].as_array().expect("highlights");
    assert!(!highlights.is_empty());
    let first = &highlights[0];
    let names: Vec<&str> = first["segments"]
        .as_array()
        .expect("segments")
        .iter()
        .filter_map(|segment| segment["name"].as_str())
        .collect();
    assert_eq!(names, vec!["Zipe"]);
    assert!(
        first["segments"]
            .as_array()
            .expect("segments")
            .iter()
            .filter_map(Value::as_str)
            .any(|text| text.contains("42 kills")),
        "{first}"
    );
}

#[tokio::test]
async fn suicides_are_the_deaths_nobody_was_credited_with() {
    let harness = Harness::new();
    let router = harness.build().await;

    let (status, body) = get(&router, "/api/pvp-reports/2026-11-08").await;
    assert_eq!(status, StatusCode::OK);

    // Two killer-less DEATH events for Darkviking and one self-inflicted KILL
    // for Zipe. The ordinary kill and the pet kill are kills, not suicides, and
    // the death recorded for the ghost row's player belongs to nobody the report
    // lists.
    let board = row(body["boards"].as_array().expect("boards"), "Most suicides");
    assert_eq!(board["key"], "suicides");
    let rows = board["rows"].as_array().expect("rows");
    assert_eq!(
        rows.len(),
        2,
        "the ghost row's death is not a player: {rows:?}"
    );
    assert_eq!(rows[0]["name"], "Darkviking");
    assert_eq!(rows[0]["value"], 2.0);
    assert_eq!(rows[1]["name"], "Zipe");
    assert_eq!(rows[1]["value"], 1.0);

    // Per player, and in the night's totals.
    let players = body["players"].as_array().expect("players");
    assert_eq!(row(players, "Darkviking")["suicides"], 2);
    assert_eq!(row(players, "Zipe")["suicides"], 1);
    assert_eq!(row(players, "Deadly")["suicides"], 0);
    assert_eq!(body["totals"]["suicides"], 3);

    // Attributed per character, so a class tab carries the board too: Zipe is
    // the only Assault, and both Medics are on the Medic tab.
    let class_boards = body["class_boards"].as_array().expect("class boards");
    let assault = row(class_boards, "Assault");
    let assault_suicides = row(
        assault["boards"].as_array().expect("assault boards"),
        "Most suicides",
    );
    assert_eq!(assault_suicides["rows"][0]["name"], "Zipe");
    assert_eq!(assault_suicides["rows"][0]["value"], 1.0);
    let medic = row(class_boards, "Medic");
    let medic_suicides = row(
        medic["boards"].as_array().expect("medic boards"),
        "Most suicides",
    );
    assert_eq!(medic_suicides["rows"][0]["name"], "Darkviking");
    assert_eq!(medic_suicides["rows"][0]["value"], 2.0);

    // The night before had none: the board is there in the payload and empty,
    // which is how the page knows not to render a card of zeroes.
    let (status, previous) = get(&router, "/api/pvp-reports/2026-11-07").await;
    assert_eq!(status, StatusCode::OK);
    let empty = row(
        previous["boards"].as_array().expect("boards"),
        "Most suicides",
    );
    assert!(
        empty["rows"].as_array().expect("rows").is_empty(),
        "{empty}"
    );
}

#[tokio::test]
async fn the_support_tables_come_from_the_device_stats() {
    let harness = Harness::new();
    let router = harness.build().await;

    let (status, body) = get(&router, "/api/pvp-reports/2026-11-08").await;
    assert_eq!(status, StatusCode::OK);
    let devices = &body["devices"];
    // The two players who took the Medic class in: playing it is enough to earn
    // a row, whatever the night's healing was.
    assert_eq!(devices["medics"].as_array().expect("medics").len(), 2);

    let medics = devices["medics"].as_array().expect("medics");
    // Sorted by rescues, the clutch stat.
    let darkviking = row(medics, "Darkviking");
    assert_eq!(darkviking["rescues"], 4);
    assert_eq!(darkviking["healing"], 120_000);
    assert_eq!(darkviking["overheal"], 80_000);
    assert_eq!(darkviking["eff_pct"], 60);
    assert_eq!(darkviking["boost_reach"], 5);
    assert_eq!(darkviking["protected"], 9_000);
    // Deadly played Medic, so is on the table even with no healing rows.
    let deadly = row(medics, "Deadly");
    assert_eq!(deadly["healing"], 0);
    assert_eq!(
        deadly["neutralized"], 2,
        "two cleanse events, one per enemy"
    );
    assert_eq!(deadly["neutralize_casts"], 3);

    let loadouts = devices["loadouts"].as_array().expect("loadouts");
    assert_eq!(loadouts[0]["name"], "Zipe");
    assert_eq!(loadouts[0]["device"], "Inferno-X Cannon");
    assert_eq!(loadouts[0]["kills"], 12);

    let meta = devices["weapon_meta"].as_array().expect("weapon meta");
    assert_eq!(meta[0]["device"], "Inferno-X Cannon");
    assert_eq!(meta[0]["kills"], 12);
    assert_eq!(meta[0]["players"], 1);

    let saves = devices["saves"].as_array().expect("saves");
    assert_eq!(saves[0]["medic"], "Darkviking");
    assert_eq!(saves[0]["device"], "Healing Wave");

    let stomps = devices["stomps"].as_array().expect("stomps");
    assert_eq!(stomps[0]["stomper"], "Deadly");
    assert_eq!(stomps[0]["victim"], "Darkviking");
    assert_eq!(stomps[0]["stomps"], 3);

    // The record casts: two buffs stripped in one Neutralize cast, and the save
    // that reached two teammates at once.
    let neutralize = &devices["best_neutralize"];
    assert_eq!(neutralize["name"], "Deadly");
    assert_eq!(neutralize["total"], 2);
    assert_eq!(neutralize["victims"], 2);
    assert_eq!(neutralize["minute"], 5);
    assert_eq!(neutralize["map"], "Sector 20 Agent Inception Center");
    assert_eq!(neutralize["effects"][0]["category"], "Regeneration");

    let save = &devices["best_save"];
    assert_eq!(save["saved"], 2);
    assert_eq!(save["targets"].as_array().expect("targets").len(), 2);

    // One cure of a teammate, so the record exists and names the effect.
    let cure = &devices["best_cure"];
    assert_eq!(cure["name"], "Darkviking");
    assert_eq!(cure["total"], 1);
    assert_eq!(cure["device"], "Healing Wave");

    // Support leaderboards ride on the Medic tab.
    let boards = devices["medic_boards"].as_array().expect("medic boards");
    assert_eq!(boards[0]["key"], "rescues");
    assert_eq!(boards[0]["rows"][0]["name"], "Darkviking");
}

#[tokio::test]
async fn teams_carry_side_wins_and_partnerships() {
    let harness = Harness::new();
    let router = harness.build().await;

    let (status, body) = get(&router, "/api/pvp-reports/2026-11-08").await;
    assert_eq!(status, StatusCode::OK);

    let teams = &body["teams"];
    assert_eq!(teams["decided_matches"], 2);
    assert_eq!(teams["undecided_matches"], 0);
    assert_eq!(teams["side_wins"]["1"], 1);
    assert_eq!(teams["side_wins"]["2"], 1);

    // The per-player record table is deliberately not part of the payload: the
    // player table above already carries games and wins for everybody.
    assert_eq!(teams["records"], Value::Null);

    // A pair only counts once it has played together more than once: these two
    // shared a side in both matches, and won one of them.
    let duos = teams["duos"].as_array().expect("duos");
    assert_eq!(duos.len(), 1);
    assert_eq!(duos[0]["a"], "Darkviking");
    assert_eq!(duos[0]["b"], "Deadly");
    assert_eq!(duos[0]["games"], 2);
    assert_eq!(duos[0]["wins"], 1);
    assert_eq!(duos[0]["win_pct"], 50.0);
}

#[tokio::test]
async fn a_night_without_statistics_says_so_instead_of_404ing() {
    let harness = Harness::new();
    let router = harness.build().await;

    let (status, body) = get(&router, "/api/pvp-reports/2026-05-19").await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the night happened, it just has no stats"
    );
    assert_eq!(body["no_stats"], true);
    assert_eq!(body["candidate_matches"], 1);
    assert_eq!(body["match_count"], 0);
    assert_eq!(body["player_count"], 0);
    assert!(body["players"].as_array().expect("players").is_empty());
    assert_eq!(body["highlights"].as_array().expect("highlights").len(), 0);
}

#[tokio::test]
async fn the_index_can_be_narrowed_to_one_queue() {
    let harness = Harness::new();
    let router = harness.build().await;

    // Every queue the reports cover, for the filter's own options.
    let (status, body) = get(&router, "/api/pvp-reports").await;
    assert_eq!(status, StatusCode::OK);
    let all: Vec<(&str, &str)> = body["queues"]
        .as_array()
        .expect("queues")
        .iter()
        .map(|queue| {
            (
                queue["code"].as_str().unwrap_or_default(),
                queue["label"].as_str().unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(
        all,
        vec![("1v1", "Challenge"), ("merc", "Mercenary")],
        "PvE queues are not part of a PvP report"
    );

    // Narrowed to a queue, only the nights that played it are listed, and each
    // row counts only that queue's matches.
    let (status, body) = get(&router, "/api/pvp-reports?queue=1v1").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["queue"], "1v1");
    let dates: Vec<&str> = body["reports"]
        .as_array()
        .expect("reports")
        .iter()
        .filter_map(|report| report["date"].as_str())
        .collect();
    assert_eq!(dates, vec!["2026-11-07"]);
    let night = &body["reports"][0];
    assert_eq!(night["matches"], 1);
    assert_eq!(
        night["queues"],
        serde_json::json!([{"code": "1v1", "label": "Challenge", "matches": 1}])
    );

    let (_, body) = get(&router, "/api/pvp-reports?queue=merc").await;
    assert_eq!(body["reports"][0]["date"], "2026-11-08");
    assert_eq!(body["reports"][0]["queues"][0]["code"], "merc");

    // A queue nobody played is an empty list, not an error.
    let (status, body) = get(&router, "/api/pvp-reports?queue=beta_pvp").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["reports"].as_array().expect("reports").len(), 0);
    assert_eq!(body["latest"], Value::Null);
}

#[tokio::test]
async fn a_signed_in_reader_is_named_in_the_report() {
    let harness = Harness::new();
    let (router, token) = harness.build_signed_in(2, "Darkviking").await;

    // Signed out: nobody to mark.
    let (status, body) = get(&router, "/api/pvp-reports/2026-11-08").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["viewer"], Value::Null);

    // Signed in: the same report, plus who is reading it. The report itself is
    // cached per night, so the viewer is added to the response and never stored.
    let (status, body) = get_with_session(&router, "/api/pvp-reports/2026-11-08", &token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["viewer"], 2);
    let players = body["players"].as_array().expect("players");
    assert!(
        players
            .iter()
            .any(|player| player["user_id"] == body["viewer"])
    );

    // A stale token is simply no viewer, not an error.
    let (status, body) = get_with_session(&router, "/api/pvp-reports/2026-11-08", "nonsense").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["viewer"], Value::Null);
}

#[tokio::test]
async fn a_date_that_is_not_a_night_is_a_404() {
    let harness = Harness::new();
    let router = harness.build().await;

    for uri in [
        // No PvP match was played.
        "/api/pvp-reports/2026-03-04",
        // Not a date at all, in three different ways.
        "/api/pvp-reports/nonsense",
        "/api/pvp-reports/2026-13-01",
        "/api/pvp-reports/2026-02-30",
        "/api/pvp-reports/2026-11-08-extra",
    ] {
        let (status, _) = get(&router, uri).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
    }
}

#[tokio::test]
async fn an_old_snapshot_without_device_tables_still_reports_the_stats() {
    let harness = Harness::new();
    // Device recording began in August 2026; a snapshot from before that has no
    // device tables at all. The report must drop those sections, not the page.
    let router = harness
        .build_with(&[
            "DROP TABLE ga_match_device_stats",
            "DROP TABLE ga_match_events",
        ])
        .await;

    let (status, body) = get(&router, "/api/pvp-reports/2026-11-08").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["devices"], Value::Null);
    assert_eq!(body["match_count"], 2);
    // Suicides live in the events, so a snapshot without them reports none
    // rather than failing.
    let suicides = row(body["boards"].as_array().expect("boards"), "Most suicides");
    assert!(suicides["rows"].as_array().expect("rows").is_empty());
    assert_eq!(body["totals"]["suicides"], 0);

    // The index's boards survive it too: everything but the suicides comes from
    // the stat rows, which an old snapshot still has.
    let (status, index) = get(&router, "/api/pvp-reports").await;
    assert_eq!(status, StatusCode::OK);
    let all = &index["all_time"];
    assert_eq!(all["matches"], 3);
    let kills = row(all["boards"].as_array().expect("boards"), "Most kills");
    assert_eq!(kills["rows"][0]["value"], 57.0);
    assert!(
        !body["highlights"]
            .as_array()
            .expect("highlights")
            .is_empty()
    );
}
