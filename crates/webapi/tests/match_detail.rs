//! One match in full: the archive's detail view.
//!
//! Two layouts come out of the same endpoint, so both are pinned here: a PvE
//! match keeps every statistic, and a PvP match adds pre-match ratings and the
//! winner/loser split. The viewer field is the difference between a public
//! scoreboard and "you won".

use std::path::PathBuf;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use serde_json::Value;
use tempfile::TempDir;
use tower::ServiceExt;
use webapi::config::Config;
use webapi::{AppState, app, auth, db};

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

    async fn build(&self) -> (Router, PathBuf) {
        self.build_with(&[]).await
    }

    /// The same fixture, with `statements` run against the live database before
    /// it is reopened read-only — how a test varies the rating engine and the
    /// rows it wrote.
    async fn build_with(&self, statements: &[&str]) -> (Router, PathBuf) {
        let live_path = self.path("server.db");
        let live = db::open_read_write(&live_path, 2).await.expect("live db");

        for ddl in [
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
            "CREATE TABLE asm_data_set_valid_values (value_id INTEGER, text_msg_translated TEXT)",
            "CREATE TABLE ga_wl_mmr_history (user_id INTEGER, class_name TEXT, instance_id INTEGER,
                                              played_at INTEGER, mmr_before REAL, mmr_after REAL)",
            "CREATE TABLE ga_team_mmr_history (user_id INTEGER, class_name TEXT, instance_id INTEGER,
                                                played_at INTEGER, mmr_before REAL, mmr_after REAL)",
            "CREATE TABLE cs_settings (key TEXT PRIMARY KEY, value TEXT)",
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

        // Two queues: one PvE, one PvP.
        sqlx::query("INSERT INTO ga_queues VALUES (1, 'umax', 100, 101, 200)")
            .execute(&live)
            .await
            .expect("queue");
        sqlx::query("INSERT INTO ga_queues VALUES (2, 'merc', 110, 111, 0)")
            .execute(&live)
            .await
            .expect("queue");
        for (msg_id, message) in [
            (100_i64, "Ultra Max Security"),
            (110, "Mercenary"),
            (300, "Sector 20 Agent Inception Center"),
        ] {
            sqlx::query("INSERT INTO asm_data_set_msg_translations VALUES (?, ?)")
                .bind(msg_id)
                .bind(message)
                .execute(&live)
                .await
                .expect("translation");
        }
        sqlx::query("INSERT INTO asm_data_set_valid_values VALUES (200, 'Commonwealth Prime')")
            .execute(&live)
            .await
            .expect("location");
        sqlx::query("INSERT INTO map_game_info VALUES ('1P_CPLab01_P', 300)")
            .execute(&live)
            .await
            .expect("map");
        sqlx::query("INSERT INTO cs_settings VALUES ('active_mmr_engine', 'wl')")
            .execute(&live)
            .await
            .expect("engine");

        // Two regions a volunteer can be placed in, in preference order, plus
        // one that has been retired: it must not be offered, and matches played
        // on it before must still be named.
        for (id, label, enabled, order) in [
            (2_i64, "Europe", 1_i64, 0_i64),
            (3, "NA West", 1, 1),
            (4, "Asia", 0, 2),
        ] {
            sqlx::query("INSERT INTO ga_sites VALUES (?, 0, ?, ?, ?)")
                .bind(id)
                .bind(label)
                .bind(enabled)
                .bind(order)
                .execute(&live)
                .await
                .expect("site");
        }
        // Node 1 hosts in NA West; the master (node 0, no row) is Europe.
        sqlx::query("INSERT INTO ga_nodes (id, name, site) VALUES (1, 'na-west', 3)")
            .execute(&live)
            .await
            .expect("node");

        // 1001: PvE on the master, two players. 1002: PvP in NA West, one
        // winner and one loser.
        for (id, instance_id, queue, started, sealed, winner, node) in [
            (
                1_i64,
                1001_i64,
                1_i64,
                1_700_000_000_i64,
                Some(1_700_000_600_i64),
                Some(1_i64),
                0_i64,
            ),
            (2, 1002, 2, 1_700_001_000, Some(1_700_001_600), Some(1), 1),
        ] {
            sqlx::query(
                "INSERT INTO ga_instances
                 (id, instance_id, map_name, game_mode, started_at, sealed_at, outcome,
                  winning_task_force, is_home_map, queue_id, node_id)
                 VALUES (?, ?, '1P_CPLab01_P', 'TgGame.TgGame_Mission', ?, ?, 'ATTACKERS_WIN', ?, 0, ?, ?)",
            )
            .bind(id)
            .bind(instance_id)
            .bind(started)
            .bind(sealed)
            .bind(winner)
            .bind(queue)
            .bind(node)
            .execute(&live)
            .await
            .expect("instance");
        }

        for (id, username) in [(7_i64, "Seven"), (8, "Eight")] {
            sqlx::query("INSERT INTO ga_users VALUES (?, ?)")
                .bind(id)
                .bind(username)
                .execute(&live)
                .await
                .expect("user");
        }
        for (character, user, profile) in [(70_i64, 7_i64, 680_i64), (80, 8, 567)] {
            sqlx::query("INSERT INTO ga_characters VALUES (?, ?, ?)")
                .bind(character)
                .bind(user)
                .bind(profile)
                .execute(&live)
                .await
                .expect("character");
        }

        // PvE match: same side, real numbers (INTEGER columns, as the game stores them).
        for (user, character, side, kills, damage, bots) in [
            (7_i64, 70_i64, 1_i64, 12_i64, 480_000_i64, 34_i64),
            (8, 80, 1, 3, 120_500, 9),
        ] {
            sqlx::query(
                "INSERT INTO ga_match_player_stats
                 (instance_id, user_id, character_id, task_force, rep_points, kills, assists,
                  damage_taken, damage_dealt, buff_value, healing, defense, deaths, obj_points,
                  bot_kills, capture_seconds, contest_seconds, objective_captures,
                  beacon_spawns_provided, beacon_spawns_used, beacons_destroyed, time_played_seconds)
                 VALUES (1001, ?, ?, ?, 100, ?, 4, 5000, ?, 0, 2500, 0, 2, 900, ?, 30, 10, 2, 1, 1, 3, 480.0)",
            )
            .bind(user)
            .bind(character)
            .bind(side)
            .bind(kills)
            .bind(damage)
            .bind(bots)
            .execute(&live)
            .await
            .expect("pve row");
        }

        // PvP match: user 7 on the winning side, user 8 on the losing side.
        for (user, character, side, kills, deaths, damage) in [
            (7_i64, 70_i64, 1_i64, 20_i64, 4_i64, 300_000_i64),
            (8, 80, 2, 9, 18, 180_000),
        ] {
            sqlx::query(
                "INSERT INTO ga_match_player_stats
                 (instance_id, user_id, character_id, task_force, rep_points, kills, assists,
                  damage_taken, damage_dealt, buff_value, healing, defense, deaths, obj_points,
                  bot_kills, capture_seconds, contest_seconds, objective_captures,
                  beacon_spawns_provided, beacon_spawns_used, beacons_destroyed, time_played_seconds)
                 VALUES (1002, ?, ?, ?, 0, ?, 5, 90000, ?, 0, 0, 0, ?, 15000, 2, 0, 0, 0, 0, 0, 0, 900.0)",
            )
            .bind(user)
            .bind(character)
            .bind(side)
            .bind(kills)
            .bind(damage)
            .bind(deaths)
            .execute(&live)
            .await
            .expect("pvp row");
        }

        // Ratings: user 7 is the underdog who won, user 8 the favourite who lost.
        sqlx::query(
            "INSERT INTO ga_wl_mmr_history VALUES (7, 'Assault', 1002, 1700001000, 1040.0, 1060.0)",
        )
        .execute(&live)
        .await
        .expect("mmr");
        sqlx::query(
            "INSERT INTO ga_wl_mmr_history VALUES (8, 'Medic', 1002, 1700001000, 1120.0, 1100.0)",
        )
        .execute(&live)
        .await
        .expect("mmr");

        for statement in statements {
            sqlx::query(statement)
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
        (app(AppState::new(cfg, Some(pool), None, None)), live_path)
    }
}

async fn get(app: &Router, uri: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .uri(uri)
        .body(Body::empty())
        .expect("request");
    let response = app.clone().oneshot(request).await.expect("response");
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 4 << 20)
        .await
        .expect("body");
    let json = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (status, json)
}

#[tokio::test]
async fn a_pve_match_keeps_every_statistic() {
    let harness = Harness::new();
    let (router, _) = harness.build().await;

    let (status, body) = get(&router, "/api/matches/1001").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["kind"], "pve");
    assert_eq!(body["map_label"], "Sector 20 Agent Inception Center");
    assert_eq!(body["queue_label"], "Ultra Max Security");
    assert_eq!(body["queue_location"], "Commonwealth Prime");
    assert_eq!(body["duration_seconds"], 600);
    assert_eq!(body["balance"], Value::Null, "PvE has no rating context");
    // Played on the master, which is Europe: node_id 0 has no row of its own.
    assert_eq!(body["region_id"], 2);
    assert_eq!(body["region_label"], "Europe");

    let players = body["participants"].as_array().expect("participants");
    assert_eq!(players.len(), 2);

    let seven = players
        .iter()
        .find(|p| p["player"] == "Seven")
        .expect("Seven");
    // INTEGER columns must decode; a silent zero here is the bug this guards.
    assert_eq!(seven["kills"], 12);
    assert_eq!(seven["damage_dealt"], 480_000);
    assert_eq!(seven["bot_kills"], 34);
    assert_eq!(seven["damage_taken"], 5_000);
    assert_eq!(seven["healing"], 2_500);
    assert_eq!(seven["classes"][0], "Assault");
    assert_eq!(seven["task_force"], 1);
    assert_eq!(seven["won"], true);
    assert_eq!(seven["mmr"], Value::Null, "PvE carries no ratings");
}

#[tokio::test]
async fn a_pvp_match_splits_sides_and_carries_the_ratings() {
    let harness = Harness::new();
    let (router, _) = harness.build().await;

    let (status, body) = get(&router, "/api/matches/1002").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["kind"], "pvp");
    assert_eq!(body["mmr_engine"], "wl");
    // Played on a volunteer's node, so the region comes from ga_nodes.
    assert_eq!(body["region_id"], 3);
    assert_eq!(body["region_label"], "NA West");

    let players = body["participants"].as_array().expect("participants");
    let winner = players
        .iter()
        .find(|p| p["player"] == "Seven")
        .expect("Seven");
    let loser = players
        .iter()
        .find(|p| p["player"] == "Eight")
        .expect("Eight");
    assert_eq!(winner["won"], true);
    assert_eq!(winner["mmr"], 1040.0);
    assert_eq!(winner["mmr_class"], "Assault");
    // What the match did to the rating: the engine has both sides of the change.
    assert_eq!(winner["mmr_delta"], 20.0);
    assert_eq!(loser["won"], false);
    assert_eq!(loser["mmr"], 1120.0);
    assert_eq!(loser["mmr_delta"], -20.0);

    // The balance uses pre-match ratings, so an upset shows a negative delta.
    let balance = &body["balance"];
    assert_eq!(balance["wt_avg"], 1040.0);
    assert_eq!(balance["lt_avg"], 1120.0);
    assert_eq!(balance["delta"], -80.0);
    assert!(balance["wt_prob"].as_f64().expect("prob") < 50.0);
}

#[tokio::test]
async fn the_live_engine_decides_which_ratings_a_match_shows() {
    let harness = Harness::new();
    let (router, _) = harness
        .build_with(&[
            // The operator pointed the control server at the team engine, which
            // keeps its own history: the same match must now be read from there
            // rather than from the win/loss rows the fixture also holds.
            "UPDATE cs_settings SET value = 'team' WHERE key = 'active_mmr_engine'",
            "INSERT INTO ga_team_mmr_history VALUES (7, 'Assault', 1002, 1700001000, 1200.0, 1232.0)",
            "INSERT INTO ga_team_mmr_history VALUES (8, 'Medic', 1002, 1700001000, 1200.0, 1168.0)",
        ])
        .await;

    let (status, body) = get(&router, "/api/matches/1002").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["mmr_engine"], "team");

    let players = body["participants"].as_array().expect("participants");
    let winner = players
        .iter()
        .find(|p| p["player"] == "Seven")
        .expect("Seven");
    let loser = players
        .iter()
        .find(|p| p["player"] == "Eight")
        .expect("Eight");
    // Team engine: one delta per side, so both winners move by the same number
    // whatever their own rating was — and the win/loss numbers are gone.
    assert_eq!(winner["mmr"], 1200.0);
    assert_eq!(winner["mmr_delta"], 32.0);
    assert_eq!(loser["mmr"], 1200.0);
    assert_eq!(loser["mmr_delta"], -32.0);
    assert_eq!(body["balance"]["wt_avg"], 1200.0);
}

#[tokio::test]
async fn a_team_delta_shows_the_same_number_for_every_member_of_a_side() {
    let harness = Harness::new();
    let (router, _) = harness
        .build_with(&[
            "UPDATE cs_settings SET value = 'team' WHERE key = 'active_mmr_engine'",
            // A second winner, so the side's shared delta is displayed twice.
            "INSERT INTO ga_users VALUES (9, 'Nine')",
            "INSERT INTO ga_characters VALUES (90, 9, 681)",
            "INSERT INTO ga_match_player_stats
                 (instance_id, user_id, character_id, task_force, rep_points, kills, assists,
                  damage_taken, damage_dealt, buff_value, healing, defense, deaths, obj_points,
                  bot_kills, capture_seconds, contest_seconds, objective_captures,
                  beacon_spawns_provided, beacon_spawns_used, beacons_destroyed, time_played_seconds)
                 VALUES (1002, 9, 90, 1, 0, 4, 2, 1000, 90000, 0, 0, 0, 3, 1000, 0, 0, 0, 0, 0, 0, 0, 900.0)",
            // The engine's own rows: one delta per side, and that delta (16.35)
            // needs a second decimal. Each player's rating sits at a different
            // point inside its tenth, so rounding both ends of the change off
            // separately reports 16.3 for one of them and 16.4 for the other.
            "INSERT INTO ga_team_mmr_history VALUES (7, 'Assault', 1002, 1700001000, 900.0, 916.35000000000002)",
            "INSERT INTO ga_team_mmr_history VALUES (9, 'Recon', 1002, 1700001000, 900.274, 916.62400000000002)",
            "INSERT INTO ga_team_mmr_history VALUES (8, 'Medic', 1002, 1700001000, 1000.0548, 983.70479999999998)",
        ])
        .await;

    let (status, body) = get(&router, "/api/matches/1002").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["mmr_engine"], "team");

    let players = body["participants"].as_array().expect("participants");
    let seven = players
        .iter()
        .find(|p| p["player"] == "Seven")
        .expect("Seven");
    let nine = players
        .iter()
        .find(|p| p["player"] == "Nine")
        .expect("Nine");
    let eight = players
        .iter()
        .find(|p| p["player"] == "Eight")
        .expect("Eight");

    // One number per side: the two winners agree with each other and mirror the
    // loser, which is what the engine actually recorded. Rounding each end
    // before subtracting would print 16.3 next to 16.4 on the same side.
    assert_eq!(seven["mmr_delta"], 16.4);
    assert_eq!(nine["mmr_delta"], 16.4);
    assert_eq!(eight["mmr_delta"], -16.4);
    // The ratings themselves still round to one decimal each.
    assert_eq!(seven["mmr"], 900.0);
    assert_eq!(nine["mmr"], 900.3);
    assert_eq!(eight["mmr"], 1000.1);
}

#[tokio::test]
async fn a_match_the_engine_did_not_rate_carries_no_rating_context() {
    let harness = Harness::new();
    let (router, _) = harness
        .build_with(&[
            // The server no longer rates this queue (organised 1v1 games are
            // hand-picked and lopsided), so the engine wrote nothing for it.
            "DELETE FROM ga_wl_mmr_history WHERE instance_id = 1002",
            // An older rating is on record: it must not be borrowed as if this
            // match had moved it.
            "INSERT INTO ga_wl_mmr_history VALUES (7, 'Assault', 999, 1699999000, 1000.0, 1010.0)",
        ])
        .await;

    let (status, body) = get(&router, "/api/matches/1002").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["kind"], "pvp", "the layout is still PvP");
    assert_eq!(body["mmr_engine"], Value::Null, "no engine rated it");
    assert_eq!(body["balance"], Value::Null);
    for participant in body["participants"].as_array().expect("participants") {
        let name = &participant["player"];
        assert_eq!(participant["mmr"], Value::Null, "{name} carries no rating");
        assert_eq!(participant["mmr_delta"], Value::Null, "{name}");
    }
}

#[tokio::test]
async fn an_unknown_or_unsealed_match_is_a_404() {
    let harness = Harness::new();
    let (router, _) = harness.build().await;

    for uri in [
        "/api/matches/9999",
        "/api/matches/0",
        "/api/matches/not-a-number",
    ] {
        let (status, _) = get(&router, uri).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
    }
}

#[tokio::test]
async fn the_archive_lists_match_ids_for_the_detail_page() {
    let harness = Harness::new();
    let (router, _) = harness.build().await;

    let (status, body) = get(&router, "/api/matches/recent?limit=5").await;
    assert_eq!(status, StatusCode::OK);
    let matches = body["matches"].as_array().expect("matches");
    assert!(!matches.is_empty());
    for entry in matches {
        assert!(
            entry["instance_id"].as_i64().unwrap_or(0) > 0,
            "every archive row needs the id its detail page lives at"
        );
        assert_eq!(
            entry["viewer"],
            Value::Null,
            "signed out: the list carries no personal result"
        );
    }
}

#[tokio::test]
async fn the_archive_names_the_region_and_filters_on_it() {
    let harness = Harness::new();
    let (router, _) = harness.build().await;

    let (status, body) = get(&router, "/api/matches/recent?limit=5").await;
    assert_eq!(status, StatusCode::OK);
    let matches = body["matches"].as_array().expect("matches");
    let europe = matches
        .iter()
        .find(|m| m["instance_id"] == 1001)
        .expect("the PvE match");
    let na_west = matches
        .iter()
        .find(|m| m["instance_id"] == 1002)
        .expect("the PvP match");
    assert_eq!(europe["region_label"], "Europe");
    assert_eq!(na_west["region_label"], "NA West");

    // Filtering narrows both the rows and the total, so the pager stays honest.
    let (_, body) = get(&router, "/api/matches/recent?region=3").await;
    assert_eq!(body["total"], 1);
    let ids: Vec<i64> = body["matches"]
        .as_array()
        .expect("matches")
        .iter()
        .filter_map(|m| m["instance_id"].as_i64())
        .collect();
    assert_eq!(ids, vec![1002]);

    let (_, body) = get(&router, "/api/matches/recent?region=2").await;
    assert_eq!(body["total"], 1);
    assert_eq!(body["matches"][0]["instance_id"], 1001);

    // A region with no games is an empty page, not an error.
    let (status, body) = get(&router, "/api/matches/recent?region=4").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 0);

    // The kind filter and the region filter combine.
    let (_, body) = get(&router, "/api/matches/recent?kind=pvp&region=3").await;
    assert_eq!(body["total"], 1);
    let (_, body) = get(&router, "/api/matches/recent?kind=pvp&region=2").await;
    assert_eq!(body["total"], 0);

    // Nonsense is not an error: it means "every region".
    let (status, body) = get(&router, "/api/matches/recent?region=nonsense").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 2);
}

#[tokio::test]
async fn the_region_list_offers_only_enabled_regions() {
    let harness = Harness::new();
    let (router, _) = harness.build().await;

    let (status, body) = get(&router, "/api/regions").await;
    assert_eq!(status, StatusCode::OK);

    let regions = body["regions"].as_array().expect("regions");
    let labels: Vec<&str> = regions.iter().filter_map(|r| r["label"].as_str()).collect();
    assert_eq!(labels, vec!["Europe", "NA West"], "Asia is disabled");
    // The first enabled region is where the master's own instances play.
    assert_eq!(body["default"], 2);
    assert_eq!(regions[0]["default"], true);
    assert_eq!(regions[1]["default"], false);
}

#[tokio::test]
async fn signing_in_marks_your_result_in_the_lists() {
    let harness = Harness::new();
    let (router, live_path) = harness.build().await;

    // A session for user 7, written straight into a site DB — the point here is
    // the result column, not the credential exchange (covered in tests/auth.rs).
    let site_path = harness.path("site.db");
    let site = db::open_read_write(&site_path, 2).await.expect("site db");
    auth::migrate(&site).await.expect("migrate");
    let token = auth::create_session(&site, 7, "Seven")
        .await
        .expect("session");
    site.close().await;

    let state = {
        let pool = db::open_read_only(&live_path, 2).await.expect("live");
        let site_pool = db::open_read_only(&site_path, 2).await.expect("site");
        AppState::new(
            Config {
                bind: "127.0.0.1:0".parse().expect("addr"),
                live_db: Some(live_path.clone()),
                snapshot_db: None,
                site_db: Some(site_path.clone()),
                files_dir: harness.path("files"),
                images_dir: harness.path("files"),
                status_ttl: std::time::Duration::from_secs(0),
                live_tick: std::time::Duration::from_secs(15),
                match_ttl: std::time::Duration::from_secs(0),
                history_ttl: std::time::Duration::from_secs(0),
                regions_ttl: std::time::Duration::from_secs(0),
                reports_ttl: std::time::Duration::from_secs(300),
                status_override: None,
                control_api_url: None,
                control_api_token: None,
                db_export_token: None,
                maps: Default::default(),
                news_posting_mode: webapi::news::PostingMode::Open,
                site_url: "https://example.test".to_string(),
            },
            Some(pool),
            None,
            Some(site_pool),
        )
    };
    let signed_in = app(state);
    let _ = router;

    let request = Request::builder()
        .uri("/api/matches/recent?limit=5")
        .header(header::COOKIE, format!("cw_session={token}"))
        .body(Body::empty())
        .expect("request");
    let response = signed_in.clone().oneshot(request).await.expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), 4 << 20)
        .await
        .expect("body");
    let json: Value = serde_json::from_slice(&body).expect("json");

    let pvp = json["matches"]
        .as_array()
        .expect("matches")
        .iter()
        .find(|m| m["instance_id"] == 1002)
        .expect("the PvP match");
    assert_eq!(pvp["viewer"]["user_id"], 7);
    assert_eq!(pvp["viewer"]["won"], true);

    let pve = json["matches"]
        .as_array()
        .expect("matches")
        .iter()
        .find(|m| m["instance_id"] == 1001)
        .expect("the PvE match");
    assert_eq!(pve["viewer"]["won"], true);

    // And the detail page marks the viewer's own row.
    let request = Request::builder()
        .uri("/api/matches/1002")
        .header(header::COOKIE, format!("cw_session={token}"))
        .body(Body::empty())
        .expect("request");
    let response = signed_in.oneshot(request).await.expect("response");
    let body = axum::body::to_bytes(response.into_body(), 4 << 20)
        .await
        .expect("body");
    let detail: Value = serde_json::from_slice(&body).expect("json");

    assert_eq!(detail["viewer"]["user_id"], 7);
    assert_eq!(detail["viewer"]["won"], true);
    let flagged: Vec<&Value> = detail["participants"]
        .as_array()
        .expect("participants")
        .iter()
        .filter(|p| p["is_viewer"] == true)
        .collect();
    assert_eq!(flagged.len(), 1, "exactly one row is yours");
    assert_eq!(flagged[0]["player"], "Seven");
}
