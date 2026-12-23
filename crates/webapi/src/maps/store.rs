//! Map projects, their versions and jobs, in `site.db`.

use serde_json::{Value, json};
use sqlx::{Row, SqlitePool};

use super::changes;
use crate::auth::now_unix;

pub async fn migrate(pool: &SqlitePool) -> sqlx::Result<()> {
    for sql in [
        // A deleted project with versions keeps its row: version names are never reused.
        "CREATE TABLE IF NOT EXISTS map_projects (
             id INTEGER PRIMARY KEY AUTOINCREMENT, user_id INTEGER NOT NULL, username TEXT NOT NULL,
             name TEXT NOT NULL COLLATE NOCASE UNIQUE, base_map TEXT NOT NULL, created_at INTEGER NOT NULL,
             deleted_at INTEGER, last_version INTEGER NOT NULL DEFAULT 0, kit TEXT,
             changes TEXT, summary TEXT, skipped TEXT, upload_sha256 TEXT, uploaded_at INTEGER,
             excluded TEXT NOT NULL DEFAULT '[]')",
        "CREATE TABLE IF NOT EXISTS map_versions (
             id INTEGER PRIMARY KEY AUTOINCREMENT, project_id INTEGER NOT NULL REFERENCES map_projects(id),
             number INTEGER NOT NULL, file_name TEXT NOT NULL UNIQUE, changes TEXT NOT NULL, summary TEXT NOT NULL,
             bytes INTEGER NOT NULL, sha256 TEXT NOT NULL, created_at INTEGER NOT NULL, UNIQUE(project_id, number))",
        "CREATE TABLE IF NOT EXISTS map_jobs (
             id TEXT PRIMARY KEY, project_id INTEGER NOT NULL REFERENCES map_projects(id), user_id INTEGER NOT NULL,
             kind TEXT NOT NULL, name TEXT NOT NULL, number INTEGER, changes TEXT, state TEXT NOT NULL DEFAULT 'active',
             error TEXT NOT NULL DEFAULT '', detail TEXT NOT NULL DEFAULT '',
             created_at INTEGER NOT NULL, ended_at INTEGER)",
        "CREATE INDEX IF NOT EXISTS idx_map_jobs_project ON map_jobs(project_id, created_at)",
        // One job at a time per project, whatever two tabs do at once.
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_map_jobs_active ON map_jobs(project_id) WHERE state = 'active'",
        "CREATE TABLE IF NOT EXISTS map_audit (
             id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, user_id INTEGER NOT NULL,
             action TEXT NOT NULL, project_id INTEGER, detail TEXT NOT NULL)",
    ] {
        sqlx::query(sql).execute(pool).await?;
    }
    // Columns added later. markers: the route markers behind a changed payload route, as JSON.
    for (table, column, sql) in [
        (
            "map_projects",
            "payload",
            "ALTER TABLE map_projects ADD COLUMN payload INTEGER NOT NULL DEFAULT 0",
        ),
        (
            "map_projects",
            "markers",
            "ALTER TABLE map_projects ADD COLUMN markers TEXT",
        ),
        (
            "map_jobs",
            "markers",
            "ALTER TABLE map_jobs ADD COLUMN markers TEXT",
        ),
        (
            "map_versions",
            "markers",
            "ALTER TABLE map_versions ADD COLUMN markers TEXT",
        ),
    ] {
        let have: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM pragma_table_info(?) WHERE name = ?")
                .bind(table)
                .bind(column)
                .fetch_one(pool)
                .await?;
        if have == 0 {
            sqlx::query(sql).execute(pool).await?;
        }
    }
    Ok(())
}

/// Did these changes give the payload another route? Then continuing needs its markers.
fn changes_route(changes: &str) -> bool {
    changes.lines().any(|l| l.starts_with("route "))
}

/// A finished version to continue from.
#[derive(Debug, sqlx::FromRow)]
pub struct Source {
    pub number: i64,
    pub file_name: String,
    pub changes: String,
    pub markers: Option<String>,
}

impl Source {
    /// Its route markers; `None` when it was made before they were kept.
    pub fn markers(&self) -> Option<Value> {
        if !changes_route(&self.changes) {
            return Some(json!([]));
        }
        parsed(self.markers.clone())
            .as_array()
            .filter(|m| !m.is_empty())
            .map(|m| json!(m))
    }
}

/// A version of this very project; nobody continues from someone else's.
pub async fn source(pool: &SqlitePool, project: i64, id: i64) -> sqlx::Result<Option<Source>> {
    sqlx::query_as(
        "SELECT number, file_name, changes, markers FROM map_versions WHERE id = ? AND project_id = ?",
    )
    .bind(id)
    .bind(project)
    .fetch_optional(pool)
    .await
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Job {
    pub id: String,
    pub project_id: i64,
    pub user_id: i64,
    pub kind: String,
    pub name: String,
    pub number: Option<i64>,
    pub changes: Option<String>,
    pub markers: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Project {
    pub id: i64,
    pub user_id: i64,
    pub name: String,
    pub base_map: String,
    pub last_version: i64,
    pub changes: Option<String>,
    pub excluded: String,
    /// The map gets a payload in place of its capture points.
    pub payload: bool,
    pub kit: Option<String>,
    pub markers: Option<String>,
}

impl Project {
    pub fn excluded(&self) -> Vec<String> {
        serde_json::from_str(&self.excluded).unwrap_or_default()
    }

    /// What the worker needs to know about the payload: the numbers of its fixed markers.
    pub fn payload_request(&self) -> Option<Value> {
        let numbers = parsed(self.kit.clone())["numbers"].take();
        self.payload.then(|| {
            if numbers.is_array() {
                json!({ "numbers": numbers })
            } else {
                json!({})
            }
        })
    }
}

pub async fn audit(
    pool: &SqlitePool,
    user_id: i64,
    action: &str,
    project: i64,
    detail: &str,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO map_audit (at, user_id, action, project_id, detail) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(now_unix())
    .bind(user_id)
    .bind(action)
    .bind(project)
    .bind(detail)
    .execute(pool)
    .await
    .map(|_| ())
}

pub async fn create_project(
    pool: &SqlitePool,
    user_id: i64,
    username: &str,
    name: &str,
    map: &str,
    payload: bool,
) -> sqlx::Result<i64> {
    let id = sqlx::query("INSERT INTO map_projects (user_id, username, name, base_map, created_at, payload) VALUES (?, ?, ?, ?, ?, ?)")
        .bind(user_id).bind(username).bind(name).bind(map).bind(now_unix()).bind(payload)
        .execute(pool).await?.last_insert_rowid();
    audit(pool, user_id, "create", id, &format!("{name} from {map}")).await?;
    Ok(id)
}

pub async fn project(pool: &SqlitePool, id: i64, user_id: i64) -> sqlx::Result<Option<Project>> {
    sqlx::query_as("SELECT * FROM map_projects WHERE id = ? AND user_id = ? AND deleted_at IS NULL")
        .bind(id)
        .bind(user_id)
        .fetch_optional(pool)
        .await
}

/// False when it has a running job.
pub async fn delete_project(pool: &SqlitePool, p: &Project) -> sqlx::Result<bool> {
    let mut tx = pool.begin().await?;
    let busy: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM map_jobs WHERE project_id = ? AND state = 'active'",
    )
    .bind(p.id)
    .fetch_one(&mut *tx)
    .await?;
    if busy > 0 {
        return Ok(false);
    }
    if p.last_version > 0 {
        sqlx::query("UPDATE map_projects SET deleted_at = ? WHERE id = ?")
            .bind(now_unix())
            .bind(p.id)
            .execute(&mut *tx)
            .await?;
    } else {
        sqlx::query("DELETE FROM map_jobs WHERE project_id = ?")
            .bind(p.id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM map_projects WHERE id = ?")
            .bind(p.id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    audit(pool, p.user_id, "delete", p.id, &p.name).await?;
    Ok(true)
}

pub async fn set_excluded(pool: &SqlitePool, id: i64, excluded: &[String]) -> sqlx::Result<()> {
    sqlx::query("UPDATE map_projects SET excluded = ? WHERE id = ?")
        .bind(json!(excluded).to_string())
        .bind(id)
        .execute(pool)
        .await
        .map(|_| ())
}

pub async fn jobs_since(pool: &SqlitePool, user_id: i64, since: i64) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*) FROM map_jobs WHERE user_id = ? AND created_at > ?")
        .bind(user_id)
        .bind(since)
        .fetch_one(pool)
        .await
}

/// Reserve the project's one job slot; a unique-index error means it is taken.
pub async fn add_job(pool: &SqlitePool, job: &Job) -> sqlx::Result<()> {
    sqlx::query("INSERT INTO map_jobs (id, project_id, user_id, kind, name, number, changes, markers, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)")
        .bind(&job.id).bind(job.project_id).bind(job.user_id).bind(&job.kind).bind(&job.name)
        .bind(job.number).bind(&job.changes).bind(&job.markers).bind(job.created_at)
        .execute(pool).await?;
    audit(pool, job.user_id, &job.kind, job.project_id, &job.name).await
}

pub async fn active_jobs(pool: &SqlitePool) -> sqlx::Result<Vec<Job>> {
    sqlx::query_as("SELECT * FROM map_jobs WHERE state = 'active'")
        .fetch_all(pool)
        .await
}

pub async fn active_job(pool: &SqlitePool, id: &str, user_id: i64) -> sqlx::Result<Option<Job>> {
    sqlx::query_as("SELECT * FROM map_jobs WHERE id = ? AND user_id = ? AND state = 'active'")
        .bind(id)
        .bind(user_id)
        .fetch_optional(pool)
        .await
}

pub async fn end_job(
    pool: &SqlitePool,
    id: &str,
    state: &str,
    error: &str,
    detail: &str,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE map_jobs SET state = ?, error = ?, detail = ?, ended_at = ? WHERE id = ?")
        .bind(state)
        .bind(error)
        .bind(detail)
        .bind(now_unix())
        .bind(id)
        .execute(pool)
        .await
        .map(|_| ())
}

pub async fn set_kit(pool: &SqlitePool, job: &Job, bytes: i64, result: &Value) -> sqlx::Result<()> {
    let kit = json!({ "bytes": bytes, "packages": result["packages"], "package_bytes": result["bytes"],
                      "route": result["route"], "unresolved": result["unresolved"],
                      "numbers": result["numbers"], "file": result["file"], "from": job.number });
    sqlx::query("UPDATE map_projects SET kit = ? WHERE id = ?")
        .bind(kit.to_string())
        .bind(job.project_id)
        .execute(pool)
        .await
        .map(|_| ())
}

/// A freshly compared upload. Items left out before stay out.
pub async fn set_draft(
    pool: &SqlitePool,
    project: i64,
    text: &str,
    result: &Value,
) -> sqlx::Result<()> {
    let old: String = sqlx::query_scalar("SELECT excluded FROM map_projects WHERE id = ?")
        .bind(project)
        .fetch_one(pool)
        .await?;
    let ids: Vec<String> = changes::items(text).into_iter().map(|i| i.id).collect();
    let kept: Vec<String> = serde_json::from_str::<Vec<String>>(&old)
        .unwrap_or_default()
        .into_iter()
        .filter(|x| ids.contains(x))
        .collect();
    sqlx::query("UPDATE map_projects SET changes = ?, summary = ?, skipped = ?, upload_sha256 = ?, uploaded_at = ?, excluded = ?, markers = ? WHERE id = ?")
        .bind(text).bind(result["summary"].as_str()).bind(result["skipped"].to_string())
        .bind(result["upload_sha256"].as_str()).bind(now_unix()).bind(json!(kept).to_string())
        .bind(result["markers"].as_array().map(|m| json!(m).to_string())).bind(project)
        .execute(pool).await.map(|_| ())
}

pub async fn add_version(
    pool: &SqlitePool,
    job: &Job,
    file: &str,
    bytes: i64,
    sha: &str,
    summary: &str,
) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("INSERT INTO map_versions (project_id, number, file_name, changes, summary, bytes, sha256, created_at, markers) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)")
        .bind(job.project_id).bind(job.number).bind(file).bind(job.changes.as_deref().unwrap_or("")).bind(summary)
        .bind(bytes).bind(sha).bind(now_unix()).bind(&job.markers).execute(&mut *tx).await?;
    sqlx::query("UPDATE map_projects SET last_version = ? WHERE id = ?")
        .bind(job.number)
        .bind(job.project_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await
}

/// File name, SHA-256 and base map of a finished version.
pub async fn version_for_test(
    pool: &SqlitePool,
    id: i64,
) -> sqlx::Result<Option<(String, String, String)>> {
    sqlx::query_as(
        "SELECT v.file_name, v.sha256, p.base_map FROM map_versions v
           JOIN map_projects p ON p.id = v.project_id WHERE v.id = ? AND p.deleted_at IS NULL",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
}

pub async fn version_file(pool: &SqlitePool, id: i64) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar("SELECT file_name FROM map_versions WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
}

fn parsed(text: Option<String>) -> Value {
    text.and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null)
}

pub async fn projects(pool: &SqlitePool, user_id: i64) -> sqlx::Result<Vec<Value>> {
    let rows = sqlx::query(
        "SELECT * FROM map_projects WHERE user_id = ? AND deleted_at IS NULL ORDER BY id DESC",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    let mut out = Vec::new();
    for row in rows {
        let id: i64 = row.get("id");
        let versions: Vec<Value> = sqlx::query("SELECT * FROM map_versions WHERE project_id = ? ORDER BY number DESC")
            .bind(id).fetch_all(pool).await?.iter().map(|v| json!({
                "id": v.get::<i64, _>("id"), "number": v.get::<i64, _>("number"), "file_name": v.get::<String, _>("file_name"),
                "summary": v.get::<String, _>("summary"), "bytes": v.get::<i64, _>("bytes"),
                "sha256": v.get::<String, _>("sha256"), "created_at": v.get::<i64, _>("created_at"),
                "can_continue": !changes_route(v.get("changes")) || v.get::<Option<String>, _>("markers").is_some_and(|m| m.len() > 2),
            })).collect();
        // The latest job: running, or how the last one ended.
        let job = sqlx::query("SELECT * FROM map_jobs WHERE project_id = ? ORDER BY created_at DESC, rowid DESC LIMIT 1")
            .bind(id).fetch_optional(pool).await?.map(|j| json!({
                "id": j.get::<String, _>("id"), "kind": j.get::<String, _>("kind"), "state": j.get::<String, _>("state"),
                "name": j.get::<String, _>("name"), "error": j.get::<String, _>("error"), "detail": j.get::<String, _>("detail"),
            }));
        let changes: Option<String> = row.get("changes");
        let draft = changes.map(|text| {
            let excluded: Vec<String> = serde_json::from_str(&row.get::<String, _>("excluded")).unwrap_or_default();
            json!({ "summary": row.get::<Option<String>, _>("summary"), "skipped": parsed(row.get("skipped")),
                    "uploaded_at": row.get::<Option<i64>, _>("uploaded_at"), "items": changes::items(&text).len(),
                    "excluded": excluded.len() })
        });
        out.push(json!({
            "id": id, "name": row.get::<String, _>("name"), "map": row.get::<String, _>("base_map"),
            "payload": row.get::<bool, _>("payload"), "created_at": row.get::<i64, _>("created_at"), "kit": parsed(row.get("kit")),
            "draft": draft, "job": job, "versions": versions, "next_version": row.get::<i64, _>("last_version") + 1,
        }));
    }
    Ok(out)
}

/// The newest version of every other mapmaker's project.
pub async fn others(pool: &SqlitePool, user_id: i64) -> sqlx::Result<Vec<Value>> {
    Ok(sqlx::query(
        "SELECT v.*, p.name, p.base_map, p.username, p.payload FROM map_versions v JOIN map_projects p ON p.id = v.project_id
          WHERE p.user_id <> ? AND p.deleted_at IS NULL AND v.number = p.last_version ORDER BY v.created_at DESC LIMIT 100")
        .bind(user_id).fetch_all(pool).await?.iter().map(|v| json!({
            "id": v.get::<i64, _>("id"), "number": v.get::<i64, _>("number"), "name": v.get::<String, _>("name"),
            "payload": v.get::<bool, _>("payload"),
            "map": v.get::<String, _>("base_map"), "by": v.get::<String, _>("username"),
            "summary": v.get::<String, _>("summary"), "bytes": v.get::<i64, _>("bytes"),
            "file_name": v.get::<String, _>("file_name"), "created_at": v.get::<i64, _>("created_at"),
        })).collect())
}
