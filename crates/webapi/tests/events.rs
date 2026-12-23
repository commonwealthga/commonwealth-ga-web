//! Community events: the website relays to the control server, which decides.
//! A fake control server answers per path and records every request body.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tower::ServiceExt;
use webapi::config::Config;
use webapi::{AppState, app, auth, db};

type Seen = Arc<tokio::sync::Mutex<Vec<(String, Value)>>>;

/// Replies by path: `(status, body)`. Anything unlisted is a 404.
async fn fake_control(replies: Vec<(&'static str, u16, Value)>) -> (String, Seen) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let seen: Seen = Arc::new(tokio::sync::Mutex::new(Vec::new()));
    let recorder = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut raw = Vec::new();
            let mut buf = [0_u8; 4096];
            loop {
                let read = socket.read(&mut buf).await.unwrap_or(0);
                if read == 0 {
                    break;
                }
                raw.extend_from_slice(&buf[..read]);
                let text = String::from_utf8_lossy(&raw).to_string();
                if let Some(split) = text.find("\r\n\r\n") {
                    let length = text[..split]
                        .lines()
                        .find_map(|l| {
                            l.to_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if text.len() >= split + 4 + length {
                        break;
                    }
                }
            }
            let text = String::from_utf8_lossy(&raw).to_string();
            let path = text.split_whitespace().nth(1).unwrap_or("").to_string();
            let body = text
                .split("\r\n\r\n")
                .nth(1)
                .and_then(|b| serde_json::from_str::<Value>(b).ok())
                .unwrap_or(Value::Null);
            recorder.lock().await.push((path.clone(), body));
            let (status, payload) = replies
                .iter()
                .find(|(p, _, _)| *p == path)
                .map_or((404, json!({"error":"x"})), |(_, s, b)| (*s, b.clone()));
            let payload = payload.to_string();
            let response = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                payload.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    (format!("http://{addr}"), seen)
}

async fn build(dir: &TempDir, control: Option<String>) -> (Router, String) {
    let live_path: PathBuf = dir.path().join("server.db");
    let live = db::open_read_write(&live_path, 2).await.expect("live");
    for ddl in [
        "CREATE TABLE ga_users (id INTEGER PRIMARY KEY, username TEXT)",
        "CREATE TABLE asm_data_set_msg_translations (msg_id INTEGER PRIMARY KEY, message TEXT, sound_res_id INTEGER)",
        "CREATE TABLE asm_data_set_valid_values (id INTEGER PRIMARY KEY, valid_value_group_id INTEGER, value_id INTEGER, text_msg_id INTEGER, text_msg_translated TEXT, sort_order INTEGER)",
        "CREATE TABLE map_game_info (map_game_id INTEGER PRIMARY KEY, map_name TEXT, game_class TEXT, gameplay_type_value_id INTEGER, friendly_name_msg_id INTEGER, is_pvp INTEGER)",
        "INSERT INTO ga_users VALUES (7, 'Seven')",
        "INSERT INTO asm_data_set_msg_translations VALUES (1, 'PAYLOAD: Ice Floe', 0), (2, 'Dome VR', 0), (3, 'Arena', 0)",
        "INSERT INTO asm_data_set_valid_values VALUES (1, 171, 1547, 0, 'PVP- Payload Merc', 0), (2, 171, 1542, 0, 'PVP', 0)",
        "INSERT INTO map_game_info VALUES (795, 'Push_IceFloe_P', 'TgGame.TgGame_Escort', 1547, 1, 1), (1168, 'Dome3', 'TgGame.TgGame_Mission', 1542, 2, 1), (1, 'PvE', 'x', 1544, 2, 0)",
    ] {
        sqlx::query(ddl).execute(&live).await.expect("ddl");
    }
    live.close().await;

    let site_path = dir.path().join("site.db");
    let site = db::open_read_write(&site_path, 2).await.expect("site");
    auth::migrate(&site).await.expect("migrate");
    let token = auth::create_session(&site, 7, "Seven")
        .await
        .expect("session");
    site.close().await;

    let cfg = Config {
        bind: "127.0.0.1:0".parse().expect("addr"),
        live_db: Some(live_path.clone()),
        snapshot_db: None,
        site_db: Some(site_path.clone()),
        files_dir: dir.path().join("files"),
        images_dir: dir.path().join("files"),
        status_ttl: Duration::from_secs(0),
        live_tick: Duration::from_secs(15),
        match_ttl: Duration::from_secs(0),
        history_ttl: Duration::from_secs(0),
        regions_ttl: Duration::from_secs(0),
        reports_ttl: Duration::from_secs(300),
        status_override: None,
        control_api_url: control,
        control_api_token: Some("test-token".to_string()),
        db_export_token: None,
        maps: Default::default(),
        news_posting_mode: webapi::news::PostingMode::Open,
        site_url: "https://example.test".to_string(),
    };
    let live = db::open_read_only(&live_path, 2).await.expect("live ro");
    let site = db::open_read_only(&site_path, 2).await.expect("site ro");
    (app(AppState::new(cfg, Some(live), None, Some(site))), token)
}

async fn request(
    app: &Router,
    method: &str,
    uri: &str,
    cookie: Option<&str>,
    body: &str,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = cookie {
        builder = builder.header(header::COOKIE, format!("cw_session={token}"));
    }
    let request = builder
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .expect("request");
    let response = app.clone().oneshot(request).await.expect("response");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("body");
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn creating_an_event_needs_a_session() {
    let dir = TempDir::new().expect("dir");
    let (app, _) = build(&dir, None).await;
    let (status, _) = request(&app, "POST", "/api/events", None, r#"{"queue_id":7}"#).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn actions_use_the_session_user_and_the_url_token() {
    let dir = TempDir::new().expect("dir");
    let (url, seen) = fake_control(vec![(
        "/event/move",
        200,
        json!({"ok": true, "event": {"rev": 2, "players": [], "maps": []}}),
    )])
    .await;
    let (app, cookie) = build(&dir, Some(url)).await;
    let body = r#"{"user_id": 999, "token": "forged", "target_user_id": 12, "bucket": 3}"#;
    let (status, reply) =
        request(&app, "POST", "/api/events/abc123/move", Some(&cookie), body).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(reply["ok"], json!(true));
    let seen = seen.lock().await;
    let (path, sent) = &seen[0];
    assert_eq!(path, "/event/move");
    assert_eq!(sent["user_id"], json!(7));
    assert_eq!(sent["token"], json!("abc123"));
    assert_eq!(sent["bucket"], json!(3));
}

#[tokio::test]
async fn an_assigned_class_is_relayed_and_sets_the_effective_mmr() {
    let dir = TempDir::new().expect("dir");
    // Seven ticked only Assault and is online as Assault, but is assigned Medic.
    let player = json!({"user_id": 7, "classes_mask": 1, "assigned_class": 2,
        "online": true, "profile_id": 680, "slot": 1});
    let (url, seen) = fake_control(vec![(
        "/event/assign",
        200,
        json!({"ok": true, "event": {"rev": 2, "players": [player], "maps": []}}),
    )])
    .await;
    let (app, cookie) = build(&dir, Some(url)).await;
    let live = db::open_read_write(&dir.path().join("server.db"), 1)
        .await
        .expect("live");
    for sql in [
        "CREATE TABLE ga_wl_mmr_history (user_id INTEGER, class_name TEXT, mmr_after REAL, played_at INTEGER)",
        "INSERT INTO ga_wl_mmr_history VALUES (7, 'Assault', 1100, 1), (7, 'Medic', 900, 1)",
    ] {
        sqlx::query(sql).execute(&live).await.expect("ratings");
    }
    live.close().await;

    let body = r#"{"target_user_id": 7, "assigned_class": 2}"#;
    let (status, reply) = request(
        &app,
        "POST",
        "/api/events/abc123/assign",
        Some(&cookie),
        body,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(seen.lock().await[0].1["assigned_class"], json!(2));
    let event = &reply["event"];
    assert_eq!(event["players"][0]["assigned_class"], json!(2));
    assert_eq!(event["players"][0]["mmr_effective"], json!(900.0));
    assert_eq!(event["team_mmr"]["1"], json!(900.0));
}

#[tokio::test]
async fn my_events_are_the_active_ones_i_organize_newest_first() {
    let dir = TempDir::new().expect("dir");
    // No control server: the list is read from the database.
    let (app, cookie) = build(&dir, None).await;
    let live = db::open_read_write(&dir.path().join("server.db"), 1)
        .await
        .expect("live");
    for sql in [
        "CREATE TABLE ga_queues (queue_id INTEGER PRIMARY KEY, name_msg_id INTEGER)",
        "CREATE TABLE ga_events (id INTEGER PRIMARY KEY, token TEXT, title TEXT, state TEXT, queue_id INTEGER, created_at INTEGER)",
        "CREATE TABLE ga_event_organizers (event_id INTEGER, user_id INTEGER)",
        "CREATE TABLE ga_event_signups (event_id INTEGER, user_id INTEGER)",
        "INSERT INTO ga_queues VALUES (7, 3)",
        "INSERT INTO ga_events VALUES (1, 'old', 'Old', 'open', 7, 10), (2, 'new', 'New', 'picking', 7, 20),
            (3, 'done', 'Done', 'ended', 7, 30), (4, 'theirs', 'Theirs', 'open', 7, 40)",
        "INSERT INTO ga_event_organizers VALUES (1, 7), (2, 7), (3, 7), (4, 8)",
        "INSERT INTO ga_event_signups VALUES (2, 7), (2, 8), (4, 7)",
    ] {
        sqlx::query(sql).execute(&live).await.expect("events");
    }
    live.close().await;

    let (status, _) = request(&app, "GET", "/api/me/events", None, "").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, reply) = request(&app, "GET", "/api/me/events", Some(&cookie), "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        reply["events"],
        json!([
            {"token": "new", "title": "New", "state": "picking", "queue_label": "Arena", "players": 2},
            {"token": "old", "title": "Old", "state": "open", "queue_label": "Arena", "players": 0},
        ])
    );
}

#[tokio::test]
async fn a_refusal_keeps_its_status_and_reason() {
    let dir = TempDir::new().expect("dir");
    let (url, _) = fake_control(vec![(
        "/event/move",
        409,
        json!({"error": "not_your_turn", "message": "it isn't your turn to pick"}),
    )])
    .await;
    let (app, cookie) = build(&dir, Some(url)).await;
    let (status, reply) = request(
        &app,
        "POST",
        "/api/events/abc123/move",
        Some(&cookie),
        r#"{"target_user_id":12,"bucket":1}"#,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(reply["error"], json!("not_your_turn"));
}

#[tokio::test]
async fn unknown_actions_are_not_forwarded() {
    let dir = TempDir::new().expect("dir");
    let (url, seen) = fake_control(vec![]).await;
    let (app, cookie) = build(&dir, Some(url)).await;
    let (status, _) = request(
        &app,
        "POST",
        "/api/events/abc123/explode",
        Some(&cookie),
        "{}",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(seen.lock().await.is_empty());
}

#[tokio::test]
async fn without_a_control_server_events_are_unavailable() {
    let dir = TempDir::new().expect("dir");
    let (app, cookie) = build(&dir, None).await;
    let (status, _) = request(
        &app,
        "POST",
        "/api/events/abc123/signup",
        Some(&cookie),
        "{}",
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn map_options_are_pvp_only_grouped_and_exclude_dome_vr() {
    let dir = TempDir::new().expect("dir");
    let (url, _) = fake_control(vec![("/event/queues", 200, json!({"queues": [{"queue_id": 7, "name_msg_id": 3, "kind": "captain_draft", "team_cap": 20}]}))]).await;
    let (app, _) = build(&dir, Some(url)).await;
    let (status, reply) = request(&app, "GET", "/api/events/options", None, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(reply["queues"][0]["label"], json!("Arena"));
    let groups = reply["map_groups"].as_array().expect("groups");
    assert_eq!(groups.len(), 1, "Dome VR (1542) and PvE maps are excluded");
    assert_eq!(groups[0]["label"], json!("PVP- Payload Merc"));
    assert_eq!(groups[0]["maps"][0]["label"], json!("PAYLOAD: Ice Floe"));
}
