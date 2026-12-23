//! Map maker API: who may use it, what reaches the worker, and that its answers
//! end up in the right project. The worker itself is played by the test.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use tempfile::TempDir;
use tower::ServiceExt;
use webapi::config::Config;
use webapi::maps::{self, MapsConfig, store};
use webapi::{AppState, app, auth, db};

struct Harness {
    dir: TempDir,
    site: SqlitePool,
    state: Arc<AppState>,
}

const ME: i64 = 1;
const FRIEND: i64 = 2;
const STRANGER: i64 = 3;

impl Harness {
    async fn new() -> Self {
        Self::with_game_server(None).await
    }

    async fn with_game_server(control: Option<String>) -> Self {
        let dir = TempDir::new().expect("temp dir");
        let at = |name: &str| dir.path().join(name);
        for d in ["in", "out"] {
            std::fs::create_dir(at(d)).expect("folder");
        }
        std::fs::write(
            at("out/bases.json"),
            r#"[{"map": "Ravine_P", "route": true}, {"map": "Breach_P", "payload": true}]"#,
        )
        .expect("bases");
        let site = db::open_read_write(&at("site.db"), 2)
            .await
            .expect("site db");
        auth::migrate(&site).await.expect("sessions");
        store::migrate(&site).await.expect("map tables");
        let live = db::open_read_write(&at("server.db"), 1)
            .await
            .expect("live db");
        for sql in [
            "CREATE TABLE ga_user_roles (user_id INTEGER, role TEXT)",
            "INSERT INTO ga_user_roles VALUES (1, 'mapmaker'), (2, 'mapmaker'), (3, 'spectator')",
            "CREATE TABLE map_game_info (map_name TEXT, friendly_name_msg_id INTEGER, gameplay_type_value_id INTEGER)",
            "INSERT INTO map_game_info VALUES ('Ravine_P', 5, 1547)",
            "CREATE TABLE asm_data_set_valid_values (value_id INTEGER, valid_value_group_id INTEGER, text_msg_translated TEXT)",
            "INSERT INTO asm_data_set_valid_values VALUES (1547, 9, 'Wrong'), (1547, 171, 'Payload')",
        ] {
            sqlx::query(sql).execute(&live).await.expect("roles");
        }
        let cfg = Config {
            bind: "127.0.0.1:0".parse().expect("addr"),
            live_db: None,
            snapshot_db: None,
            site_db: None,
            images_dir: at("images"),
            files_dir: at("files"),
            status_ttl: Duration::from_secs(60),
            live_tick: Duration::from_secs(15),
            match_ttl: Duration::from_secs(30),
            history_ttl: Duration::from_secs(3600),
            regions_ttl: Duration::from_secs(3600),
            reports_ttl: Duration::from_secs(300),
            status_override: None,
            control_api_token: control.as_ref().map(|_| "secret".to_string()),
            control_api_url: control,
            db_export_token: None,
            maps: MapsConfig {
                inbox: Some(at("in")),
                outbox: Some(at("out")),
                dir: at("maps"),
            },
            news_posting_mode: webapi::news::PostingMode::Open,
            site_url: "https://example.test".to_string(),
        };
        let state = AppState::new(cfg, Some(live), None, Some(site.clone()));
        Self { dir, site, state }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    async fn send(
        &self,
        user: i64,
        method: &str,
        path: &str,
        body: impl Into<Body>,
        origin: &str,
    ) -> (StatusCode, Vec<u8>) {
        let token = auth::create_session(&self.site, user, "Someone")
            .await
            .expect("session");
        let request = Request::builder()
            .method(method)
            .uri(format!("/api/maps/{path}"))
            .header("cookie", format!("cw_session={token}"))
            .header("content-type", "application/json")
            .header("host", "example.test")
            .header("origin", origin)
            .body(body.into())
            .expect("request");
        let response = app(Arc::clone(&self.state))
            .oneshot(request)
            .await
            .expect("response");
        let status = response.status();
        (
            status,
            axum::body::to_bytes(response.into_body(), 1 << 24)
                .await
                .expect("body")
                .to_vec(),
        )
    }

    async fn call(&self, user: i64, method: &str, path: &str, body: &str) -> (StatusCode, Value) {
        let (status, bytes) = self
            .send(user, method, path, body.to_string(), "https://example.test")
            .await;
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// The one job waiting in the inbox: its id and request.
    fn job(&self) -> (String, Value) {
        let mut found: Vec<String> = std::fs::read_dir(self.at("in"))
            .expect("inbox")
            .map(|e| e.expect("entry").file_name().into_string().expect("name"))
            .collect();
        assert_eq!(found.len(), 1, "{found:?}");
        let id = found.remove(0);
        let request = std::fs::read(self.at("in").join(&id).join("request.json")).expect("request");
        (id, serde_json::from_slice(&request).expect("json"))
    }

    /// Finish the waiting job as the worker does.
    async fn finish(&self, last: &str, mut result: Value, files: &[(&str, &str)]) {
        let (id, _) = self.job();
        let out = self.at("out").join(&id);
        std::fs::create_dir_all(&out).expect("outbox");
        let listed: Vec<Value> = files
            .iter()
            .map(|(name, text)| {
                std::fs::write(out.join(name), text).expect("file");
                let sha: String = Sha256::digest(text)
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                json!({ "name": name, "bytes": text.len(), "sha256": sha })
            })
            .collect();
        result["files"] = json!(listed);
        std::fs::write(out.join("result.json"), result.to_string()).expect("result");
        std::fs::write(out.join("events.jsonl"), format!("{{\"seq\":1,\"type\":\"started\",\"steps\":[]}}\n{{\"seq\":2,\"type\":\"{last}\"}}\n")).expect("events");
        std::fs::remove_dir_all(self.at("in").join(&id)).expect("inbox entry");
        maps::follow(&self.state).await.expect("follow");
    }

    async fn project(&self) -> Value {
        maps::snapshot(&self.state, ME).await.expect("snapshot")["projects"][0].clone()
    }

    async fn with_kit() -> Self {
        let h = Self::new().await;
        let (status, body) = h
            .call(
                ME,
                "POST",
                "projects",
                r#"{"name": "Snow", "map": "Ravine_P"}"#,
            )
            .await;
        assert_eq!((status, &body["id"]), (StatusCode::OK, &json!(1)));
        assert_eq!(
            h.job().1,
            json!({ "kind": "prepare", "map": "Ravine_P", "name": "CM_Snow" })
        );
        h.finish(
            "done",
            json!({ "ok": true, "packages": 2, "bytes": 9, "route": true }),
            &[("CM_Snow.zip", "zip")],
        )
        .await;
        h
    }

    async fn upload(&self) -> StatusCode {
        self.send(
            ME,
            "POST",
            "projects/1/upload",
            b"\xC1\x83\x2A\x9Erest".to_vec(),
            "https://example.test",
        )
        .await
        .0
    }
}

fn exists(path: &Path) -> bool {
    path.exists()
}

#[tokio::test]
async fn hidden_from_everyone_without_the_role() {
    let h = Harness::new().await;
    for (method, path) in [
        ("GET", "bases"),
        ("GET", "stream"),
        ("POST", "projects/1/build"),
        ("GET", "versions/1/download"),
    ] {
        assert_eq!(
            h.call(STRANGER, method, path, "").await.0,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    let bases = h.call(ME, "GET", "bases", "").await.1;
    assert_eq!(bases[0]["map"], "Ravine_P");
    assert_eq!(
        bases[0]["category"],
        json!({ "id": 1547, "label": "Payload" })
    );
}

#[tokio::test]
async fn other_sites_cannot_write() {
    let h = Harness::new().await;
    let body = r#"{"name": "Snow", "map": "Ravine_P"}"#;
    for origin in [
        "https://evil.test",
        "null",
        "https://example.test.evil.test",
    ] {
        assert_eq!(
            h.send(ME, "POST", "projects", body, origin).await.0,
            StatusCode::FORBIDDEN,
            "{origin}"
        );
    }
}

#[tokio::test]
async fn names_and_maps_are_checked() {
    let h = Harness::with_kit().await;
    for body in [
        r#"{"name": "../x", "map": "Ravine_P"}"#,
        r#"{"name": "ab", "map": "Ravine_P"}"#,
        r#"{"name": "Other", "map": "../Ravine_P"}"#,
        r#"{"name": "sNOW", "map": "Ravine_P"}"#,
    ] {
        assert_eq!(
            h.call(ME, "POST", "projects", body).await.0,
            StatusCode::BAD_REQUEST,
            "{body}"
        );
    }
}

#[tokio::test]
async fn from_download_to_finished_version() {
    let h = Harness::with_kit().await;
    assert_eq!(
        h.send(ME, "GET", "projects/1/download", "", "").await.1,
        b"zip"
    );
    assert_eq!(
        h.send(FRIEND, "GET", "projects/1/download", "", "").await.0,
        StatusCode::NOT_FOUND
    );

    assert_eq!(h.upload().await, StatusCode::OK);
    assert_eq!(h.job().1["kind"], "compare");
    assert_eq!(
        h.upload().await,
        StatusCode::BAD_REQUEST,
        "one job at a time"
    );
    assert_eq!(h.project().await["job"]["state"], "active");
    h.finish(
        "done",
        json!({ "ok": true, "summary": "2 deleted", "skipped": [], "upload_sha256": "x" }),
        &[("changes.txt", "delete A\ndelete B\n")],
    )
    .await;
    assert_eq!(h.project().await["draft"]["items"], 2);

    h.call(
        ME,
        "POST",
        "projects/1/changes",
        r#"{"excluded": ["delete A", "delete Unknown"]}"#,
    )
    .await;
    assert_eq!(
        h.call(ME, "GET", "projects/1/changes", "").await.1["excluded"],
        json!(["delete A"])
    );
    assert_eq!(
        h.call(ME, "POST", "projects/1/build", "").await.0,
        StatusCode::OK
    );
    assert_eq!(
        h.job().1,
        json!({ "kind": "build", "map": "Ravine_P", "name": "CM_Snow_v1", "changes": ["delete B"] })
    );
    h.finish(
        "done",
        json!({ "ok": true, "summary": "1 deleted" }),
        &[("CM_Snow_v1.ut3", "map")],
    )
    .await;
    let project = h.project().await;
    assert_eq!(
        (
            &project["versions"][0]["file_name"],
            &project["next_version"]
        ),
        (&json!("CM_Snow_v1.ut3"), &json!(2))
    );

    // Another mapmaker sees and downloads the version, but not the project.
    assert_eq!(
        maps::snapshot(&h.state, FRIEND).await.expect("snapshot")["others"][0]["file_name"],
        "CM_Snow_v1.ut3"
    );
    assert_eq!(
        h.send(FRIEND, "GET", "versions/1/download", "", "").await.1,
        b"map"
    );
    assert_eq!(
        h.call(FRIEND, "POST", "projects/1/build", "").await.0,
        StatusCode::NOT_FOUND
    );

    // Deleting frees nothing: version names are never used twice.
    assert_eq!(
        h.call(ME, "DELETE", "projects/1", "").await.0,
        StatusCode::OK
    );
    let again = h
        .call(
            ME,
            "POST",
            "projects",
            r#"{"name": "Snow", "map": "Ravine_P"}"#,
        )
        .await;
    assert_eq!(again.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn wrong_uploads_leave_nothing_behind() {
    let h = Harness::with_kit().await;
    for body in [&b""[..], b"PK", b"PK\x03\x04 a zip"] {
        assert_eq!(
            h.send(ME, "POST", "projects/1/upload", body.to_vec(), "")
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        let (status, _) = h
            .send(
                ME,
                "POST",
                "projects/1/upload",
                body.to_vec(),
                "https://example.test",
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    assert_eq!(std::fs::read_dir(h.at("in")).expect("inbox").count(), 0);
}

#[tokio::test]
async fn failures_and_cancelling() {
    let h = Harness::with_kit().await;
    h.upload().await;
    let (id, _) = h.job();
    assert_eq!(
        h.call(FRIEND, "POST", &format!("jobs/{id}/cancel"), "")
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        h.call(ME, "POST", &format!("jobs/{id}/cancel"), "").await.0,
        StatusCode::OK
    );
    assert!(exists(&h.at("in").join(format!("{id}.cancel"))));
    std::fs::remove_file(h.at("in").join(format!("{id}.cancel"))).expect("cancel mark");
    h.finish(
        "cancelled",
        json!({ "ok": false, "fault": "cancelled", "error": "Cancelled." }),
        &[],
    )
    .await;
    assert_eq!(h.project().await["job"]["state"], "cancelled");

    h.upload().await;
    h.finish(
        "failed",
        json!({ "ok": false, "fault": "server", "error": "Sorry.", "detail": "/home/secret" }),
        &[],
    )
    .await;
    let job = h.project().await["job"].clone();
    assert_eq!(
        (&job["state"], &job["error"], &job["detail"]),
        (&json!("failed"), &json!("Sorry."), &json!(""))
    );
}

const ROUTE: &str = "from R\ntake A B\nroute X.Y\nframe world\nkey 0.0000\n";

impl Harness {
    /// Upload and build; the worker's comparison answers with these changes and markers.
    async fn version(&self, changes: &str, markers: Value) {
        assert_eq!(self.upload().await, StatusCode::OK);
        let answer = json!({ "ok": true, "summary": "x", "skipped": [], "upload_sha256": "x", "markers": markers });
        self.finish("done", answer, &[("changes.txt", changes)])
            .await;
        let (status, body) = self.call(ME, "POST", "projects/1/build", "").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let name = format!("{}.ut3", self.job().1["name"].as_str().expect("name"));
        self.finish(
            "done",
            json!({ "ok": true, "summary": "x" }),
            &[(&name, "map")],
        )
        .await;
    }
}

#[tokio::test]
async fn payload_projects() {
    let h = Harness::new().await;
    for (map, expected) in [
        ("Ravine_P", StatusCode::BAD_REQUEST),
        ("Breach_P", StatusCode::OK),
    ] {
        let body = json!({ "name": "Snow", "map": map, "payload": true }).to_string();
        assert_eq!(
            h.call(ME, "POST", "projects", &body).await.0,
            expected,
            "{map}"
        );
    }
    assert_eq!(h.job().1["payload"], json!({}));
    let kit = json!({ "ok": true, "packages": 2, "bytes": 9, "route": true, "numbers": [10, 20, 40], "file": "CM_Snow.udk" });
    h.finish("done", kit, &[("CM_Snow.zip", "zip")]).await;
    assert_eq!(h.project().await["game_mode"], "TgGame.TgGame_Escort");

    // Without its markers there is no payload, and nothing to build.
    h.upload().await;
    assert_eq!(h.job().1["payload"], json!({ "numbers": [10, 20, 40] }));
    let answer = json!({ "ok": true, "summary": "x", "skipped": ["payload"], "upload_sha256": "x", "markers": [] });
    h.finish("done", answer, &[("changes.txt", "delete A\n")])
        .await;
    assert_eq!(
        h.call(ME, "POST", "projects/1/build", "").await.0,
        StatusCode::BAD_REQUEST
    );

    let markers = json!([[10, 1.5, 2.0, 3.0], [40, 4.0, 5.0, 6.0]]);
    h.version(ROUTE, markers.clone()).await;
    // The payload can't be left out.
    h.call(
        ME,
        "POST",
        "projects/1/changes",
        r#"{"excluded": ["from R"]}"#,
    )
    .await;
    assert_eq!(
        h.call(ME, "GET", "projects/1/changes", "").await.1["excluded"],
        json!([])
    );

    let (status, _) = h.call(ME, "POST", "projects/1/continue/1", "").await;
    assert_eq!(status, StatusCode::OK);
    let (id, request) = h.job();
    assert_eq!(
        request,
        json!({ "kind": "prepare", "map": "Breach_P", "name": "CM_Snow", "version": 1, "markers": markers,
                "payload": { "numbers": [10, 20, 40] } })
    );
    let source = h.at("in").join(id).join("source.ut3");
    assert_eq!(std::fs::read(source).expect("source"), b"map");
    let kit = json!({ "ok": true, "packages": 2, "bytes": 9, "route": true, "numbers": [10, 20, 40], "file": "CM_Snow_from_v1.udk" });
    h.finish("done", kit, &[("CM_Snow.zip", "zip2")]).await;
    let kit = h.project().await["kit"].clone();
    assert_eq!(
        (&kit["from"], &kit["file"]),
        (&json!(1), &json!("CM_Snow_from_v1.udk"))
    );
}

#[tokio::test]
async fn continuing_a_version() {
    let h = Harness::with_kit().await;
    h.version("delete A\n", json!([])).await;
    h.version("delete A\nroute X.Y\nframe world\nkey 0.0000\n", json!([]))
        .await; // from before markers were kept
    let versions = h.project().await["versions"].clone();
    assert_eq!(
        (&versions[1]["can_continue"], &versions[0]["can_continue"]),
        (&json!(true), &json!(false))
    );
    for (user, path, expected) in [
        (ME, "projects/1/continue/2", StatusCode::BAD_REQUEST),
        (ME, "projects/1/continue/9", StatusCode::NOT_FOUND),
        (FRIEND, "projects/1/continue/1", StatusCode::NOT_FOUND),
        (STRANGER, "projects/1/continue/1", StatusCode::NOT_FOUND),
        (ME, "projects/1/continue/1", StatusCode::OK),
        (ME, "projects/1/continue/1", StatusCode::BAD_REQUEST), // busy
    ] {
        assert_eq!(
            h.call(user, "POST", path, "").await.0,
            expected,
            "{user} {path}"
        );
    }
    assert_eq!(
        std::fs::read_dir(h.at("in")).expect("inbox").count(),
        1,
        "no drafts left"
    );
}

/// A stand-in game server: accepts mode `Good`, refuses everything else, and notes what it was asked.
async fn game_server() -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let notes = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut raw = String::new();
            while !raw.ends_with('}') {
                let mut buf = [0_u8; 4096];
                match socket.read(&mut buf).await {
                    Ok(n) if n > 0 => raw.push_str(&String::from_utf8_lossy(&buf[..n])),
                    _ => break,
                }
            }
            let refused = raw.contains("/map/test ") && !raw.contains("Good");
            let (head, body) = if refused {
                ("409 Refused", r#"{"error":"Log in to the game first."}"#)
            } else {
                ("200 OK", r#"{"ok":true}"#)
            };
            notes.lock().expect("notes").push(raw);
            let answer = format!(
                "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(answer.as_bytes()).await;
        }
    });
    (url, seen)
}

#[tokio::test]
async fn playtests_go_to_the_game_server() {
    let (url, seen) = game_server().await;
    let h = Harness::with_game_server(Some(url)).await;
    std::fs::create_dir_all(h.at("out")).expect("out");
    h.call(
        ME,
        "POST",
        "projects",
        r#"{"name": "Snow", "map": "Ravine_P"}"#,
    )
    .await;
    sqlx::query("INSERT INTO map_projects (id, user_id, username, name, base_map, created_at) SELECT 77, 1, 'Someone', 'Ice', 'Ravine_P', 1")
        .execute(&h.site).await.expect("project");
    sqlx::query("INSERT INTO map_versions (id, project_id, number, file_name, changes, summary, bytes, sha256, created_at) VALUES (5, 77, 1, 'CM_Ice_v1.ut3', '', '', 3, 'abc', 1)")
        .execute(&h.site).await.expect("version");

    let good = r#"{"game_mode": "Good", "difficulty": 1030, "task_force": 2}"#;
    // Any mapmaker may test any finished version; nobody else may.
    assert_eq!(
        h.call(FRIEND, "POST", "versions/5/test", good).await.0,
        StatusCode::OK
    );
    let asked = seen.lock().expect("notes").last().cloned().expect("a call");
    for part in [
        "/map/test ",
        "X-Admin-Token: secret",
        r#""map_name":"CM_Ice_v1""#,
        r#""base_map":"Ravine_P""#,
        r#""sha256":"abc""#,
        r#""user_id":2"#,
        r#""difficulty":1030"#,
        r#""task_force":2"#,
    ] {
        assert!(asked.contains(part), "{part} missing in {asked}");
    }
    let calls = seen.lock().expect("notes").len();
    assert_eq!(
        h.call(3, "POST", "versions/5/test", good).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        h.call(ME, "POST", "versions/99/test", good).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        h.send(ME, "POST", "tests/stop", "{}", "https://evil.test")
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(seen.lock().expect("notes").len(), calls);

    // The game server's reason reaches the player.
    let (status, body) = h
        .call(
            ME,
            "POST",
            "versions/5/test",
            r#"{"game_mode": "Bad", "task_force": 1}"#,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "Log in to the game first.");

    assert_eq!(
        h.call(ME, "POST", "tests/9/join", r#"{"task_force": 1}"#)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        h.call(ME, "POST", "tests/stop", "{}").await.0,
        StatusCode::OK
    );
}
