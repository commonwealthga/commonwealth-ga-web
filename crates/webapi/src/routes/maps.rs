//! `/api/maps/*`: the map maker, for accounts with the `mapmaker` role.

use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tokio::io::AsyncWriteExt;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::ReceiverStream;

use crate::AppState;
use crate::auth::{Session, now_unix};
use crate::error::{ApiResult, AppError};
use crate::maps::{self, changes, store};
use crate::routes::auth::current_session;

fn internal(error: impl Into<anyhow::Error>) -> AppError {
    AppError::Internal(error.into())
}

struct Caller<'a> {
    session: Session,
    site: &'a SqlitePool,
    inbox: &'a std::path::Path,
}

/// The signed-in mapmaker. To everybody else the feature does not exist.
async fn caller<'a>(state: &'a AppState, headers: &HeaderMap) -> ApiResult<Caller<'a>> {
    let session = current_session(state, headers)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if !maps::is_mapmaker(state.live_pool.as_ref(), session.user_id).await {
        return Err(AppError::NotFound("endpoint".to_string()));
    }
    let off = || AppError::Unavailable("the map maker".to_string());
    let (inbox, _) = state.cfg.maps.folders().ok_or_else(off)?;
    Ok(Caller {
        session,
        site: state.site_pool.as_ref().ok_or_else(off)?,
        inbox,
    })
}

/// A caller about to change something: the request must come from our own pages.
async fn writer<'a>(state: &'a AppState, headers: &HeaderMap) -> ApiResult<Caller<'a>> {
    let text = |name| {
        headers
            .get(name)
            .and_then(|v: &axum::http::HeaderValue| v.to_str().ok())
    };
    if let Some(origin) = text(header::ORIGIN) {
        let from = origin.split_once("://").map(|(_, host)| host);
        if from.is_none() || from != text(header::HOST) {
            return Err(AppError::Forbidden(
                "this request came from another site".to_string(),
            ));
        }
    }
    caller(state, headers).await
}

async fn own_project(who: &Caller<'_>, id: i64) -> ApiResult<store::Project> {
    store::project(who.site, id, who.session.user_id)
        .await
        .map_err(internal)?
        .ok_or_else(|| AppError::NotFound("project".to_string()))
}

/// What a job is about, besides its kind.
#[derive(Default)]
struct Details {
    name: String,
    /// The version being built, or the one a new editing copy starts from.
    number: Option<i64>,
    changes: Option<String>,
    markers: Option<String>,
}

/// Take the project's job slot. The worker gets the job only once it is ours.
async fn reserve(
    who: &Caller<'_>,
    id: String,
    project: &store::Project,
    kind: &str,
    about: Details,
) -> ApiResult<store::Job> {
    let today = store::jobs_since(who.site, who.session.user_id, now_unix() - 86400)
        .await
        .map_err(internal)?;
    if today >= maps::JOBS_PER_DAY {
        return Err(AppError::RateLimited(
            "That is a lot of maps for one day. Please try again tomorrow.".to_string(),
        ));
    }
    let job = store::Job {
        id,
        project_id: project.id,
        user_id: who.session.user_id,
        kind: kind.to_string(),
        name: about.name,
        number: about.number,
        changes: about.changes,
        markers: about.markers,
        created_at: now_unix(),
    };
    match store::add_job(who.site, &job).await {
        Ok(()) => Ok(job),
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => Err(AppError::BadRequest(
            "This project is already busy. Wait for it to finish or cancel it.".to_string(),
        )),
        Err(e) => Err(internal(e)),
    }
}

async fn hand_in(
    state: &AppState,
    who: &Caller<'_>,
    project: &store::Project,
    job: &store::Job,
    mut request: Value,
) -> ApiResult<Response> {
    request["map"] = json!(project.base_map);
    if let Some(payload) = project.payload_request() {
        request["payload"] = payload;
    }
    if let Err(error) = maps::hand_in(who.inbox, &job.id, &request).await {
        store::end_job(
            who.site,
            &job.id,
            "failed",
            "Something went wrong on our side.",
            "",
        )
        .await
        .map_err(internal)?;
        state.maps.touch(job.user_id);
        return Err(internal(error));
    }
    state.maps.touch(job.user_id);
    Ok(Json(json!({ "ok": true, "job": job.id })).into_response())
}

async fn prepare_kit(
    state: &AppState,
    who: &Caller<'_>,
    project: &store::Project,
) -> ApiResult<Response> {
    let name = format!("CM_{}", project.name);
    let job = reserve(
        who,
        maps::new_job_id(),
        project,
        "prepare",
        Details {
            name: name.clone(),
            ..Details::default()
        },
    )
    .await?;
    let request = json!({ "kind": "prepare", "name": name });
    hand_in(state, who, project, &job, request).await
}

/// Make a new editing copy that starts from one of the project's finished versions.
pub async fn continue_from(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((id, version)): Path<(i64, i64)>,
) -> ApiResult<Response> {
    let who = writer(&state, &headers).await?;
    let project = own_project(&who, id).await?;
    let source = store::source(who.site, id, version)
        .await
        .map_err(internal)?
        .ok_or_else(|| AppError::NotFound("version".to_string()))?;
    let markers = source.markers().ok_or_else(|| {
        AppError::BadRequest(
            "This version is from before we kept payload routes, so it can't be continued."
                .to_string(),
        )
    })?;
    let name = format!("CM_{}", project.name);
    let job_id = maps::new_job_id();
    let draft = maps::draft_folder(who.inbox, &job_id);
    let _cleanup = RemoveFolder(draft.clone());
    let job = reserve(
        &who,
        job_id,
        &project,
        "prepare",
        Details {
            name: name.clone(),
            number: Some(source.number),
            ..Details::default()
        },
    )
    .await?;
    let copied = async {
        tokio::fs::create_dir_all(&draft).await?;
        let file = state.cfg.maps.version(&source.file_name);
        tokio::fs::copy(file, draft.join("source.ut3")).await
    };
    if let Err(error) = copied.await {
        let sorry = "Something went wrong on our side.";
        store::end_job(who.site, &job.id, "failed", sorry, "")
            .await
            .map_err(internal)?;
        state.maps.touch(job.user_id);
        return Err(internal(error));
    }
    let request =
        json!({ "kind": "prepare", "name": name, "version": source.number, "markers": markers });
    hand_in(&state, &who, &project, &job, request).await
}

pub async fn bases(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult<Response> {
    caller(&state, &headers).await?;
    Ok(Json(maps::labelled_bases(&state).await).into_response())
}

#[derive(Deserialize)]
pub struct NewProject {
    name: String,
    map: String,
    /// Replace the capture points with a payload.
    #[serde(default)]
    payload: bool,
}

pub async fn create(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<NewProject>,
) -> ApiResult<Response> {
    let who = writer(&state, &headers).await?;
    let name = body.name.trim();
    let plain = name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    if !(3..=30).contains(&name.len()) || !plain {
        return Err(AppError::BadRequest(
            "Use 3 to 30 letters, digits or _ for the name.".to_string(),
        ));
    }
    let bases = maps::bases(&state.cfg.maps);
    let Some(base) = bases.iter().find(|b| b["map"] == json!(body.map)) else {
        return Err(AppError::BadRequest(
            "That map can't be edited yet.".to_string(),
        ));
    };
    if body.payload && base["payload"] != json!(true) {
        return Err(AppError::BadRequest(
            "That map can't be turned into a payload map.".to_string(),
        ));
    }
    let id = match store::create_project(
        who.site,
        who.session.user_id,
        &who.session.username,
        name,
        &body.map,
        body.payload,
    )
    .await
    {
        Ok(id) => id,
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
            return Err(AppError::BadRequest("That name is taken.".to_string()));
        }
        Err(e) => return Err(internal(e)),
    };
    prepare_kit(&state, &who, &own_project(&who, id).await?).await?;
    Ok(Json(json!({ "id": id })).into_response())
}

pub async fn prepare(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    let who = writer(&state, &headers).await?;
    let project = own_project(&who, id).await?;
    prepare_kit(&state, &who, &project).await
}

pub async fn delete(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    let who = writer(&state, &headers).await?;
    let project = own_project(&who, id).await?;
    if !store::delete_project(who.site, &project)
        .await
        .map_err(internal)?
    {
        return Err(AppError::BadRequest(
            "Cancel the running job first.".to_string(),
        ));
    }
    let _ = tokio::fs::remove_file(state.cfg.maps.kit(id)).await;
    state.maps.touch(0); // it also leaves other people's lists
    Ok(Json(json!({ "ok": true })).into_response())
}

/// The body is the file. It is streamed to disk and never looked at here,
/// apart from the first bytes: a wrong file should fail at once.
async fn receive(body: Body, folder: &std::path::Path) -> ApiResult<()> {
    tokio::fs::create_dir_all(folder).await.map_err(internal)?;
    let mut file = tokio::fs::File::create(folder.join("edited.udk"))
        .await
        .map_err(internal)?;
    let (mut stream, mut size, mut head) = (body.into_data_stream(), 0u64, Vec::<u8>::new());
    loop {
        let stalled =
            || AppError::BadRequest("The upload stopped before it was complete.".to_string());
        let Some(chunk) = tokio::time::timeout(Duration::from_secs(60), stream.next())
            .await
            .map_err(|_| stalled())?
        else {
            break;
        };
        let chunk = chunk.map_err(|_| stalled())?;
        size += chunk.len() as u64;
        if size > maps::MAX_UPLOAD_BYTES {
            return Err(AppError::BadRequest(
                "Maps can be at most 100 MB.".to_string(),
            ));
        }
        if head.len() < 4 {
            head.extend(chunk.iter().take(4 - head.len()));
            if head.len() == 4 && head != [0xC1, 0x83, 0x2A, 0x9E] {
                return Err(AppError::BadRequest(
                    "That isn't a UDK map. Choose the .udk file you saved in the editor."
                        .to_string(),
                ));
            }
        }
        file.write_all(&chunk).await.map_err(internal)?;
    }
    if head.len() < 4 {
        return Err(AppError::BadRequest("The file is empty.".to_string()));
    }
    file.flush().await.map_err(internal)
}

pub async fn upload(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    body: Body,
) -> ApiResult<Response> {
    let who = writer(&state, &headers).await?;
    let project = own_project(&who, id).await?;
    let job_id = maps::new_job_id();
    let draft = maps::draft_folder(who.inbox, &job_id);
    // Removes the partial file on every way out, a closed browser included;
    // after the hand-in the folder has moved and there is nothing to remove.
    let _cleanup = RemoveFolder(draft.clone());
    receive(body, &draft).await?;
    let job = reserve(&who, job_id, &project, "compare", Details::default()).await?;
    let request = json!({ "kind": "compare" });
    hand_in(&state, &who, &project, &job, request).await
}

struct RemoveFolder(PathBuf);

impl Drop for RemoveFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub async fn review(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    let who = caller(&state, &headers).await?;
    let project = own_project(&who, id).await?;
    let items = changes::items(project.changes.as_deref().unwrap_or(""));
    Ok(Json(json!({ "items": items, "excluded": project.excluded() })).into_response())
}

#[derive(Deserialize)]
pub struct Exclude {
    excluded: Vec<String>,
}

pub async fn exclude(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(body): Json<Exclude>,
) -> ApiResult<Response> {
    let who = writer(&state, &headers).await?;
    let project = own_project(&who, id).await?;
    let known: Vec<String> = changes::items(project.changes.as_deref().unwrap_or(""))
        .into_iter()
        .filter(|i| i.kind != changes::PAYLOAD)
        .map(|i| i.id)
        .collect();
    let excluded: Vec<String> = known
        .into_iter()
        .filter(|x| body.excluded.contains(x))
        .collect();
    store::set_excluded(who.site, id, &excluded)
        .await
        .map_err(internal)?;
    state.maps.touch(who.session.user_id);
    Ok(Json(json!({ "ok": true })).into_response())
}

pub async fn build(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    let who = writer(&state, &headers).await?;
    let project = own_project(&who, id).await?;
    let lines = changes::without(
        project.changes.as_deref().unwrap_or(""),
        &project.excluded(),
    );
    if lines.is_empty() {
        return Err(AppError::BadRequest(
            "There are no changes to build.".to_string(),
        ));
    }
    if project.payload && !lines.iter().any(|l| l.starts_with("from ")) {
        return Err(AppError::BadRequest(
            "The payload's route is missing. Import payload_route.t3d in UDK, save and upload again."
                .to_string(),
        ));
    }
    let number = project.last_version + 1;
    let name = format!("CM_{}_v{number}", project.name);
    let job = reserve(
        &who,
        maps::new_job_id(),
        &project,
        "build",
        Details {
            name: name.clone(),
            number: Some(number),
            changes: Some(lines.join("\n") + "\n"),
            markers: project.markers.clone(),
        },
    )
    .await?;
    let request = json!({ "kind": "build", "name": name, "changes": lines });
    hand_in(&state, &who, &project, &job, request).await
}

pub async fn cancel(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let who = writer(&state, &headers).await?;
    // Looked up first, so the id in the path is one of ours and not a file name.
    let job = store::active_job(who.site, &id, who.session.user_id)
        .await
        .map_err(internal)?
        .ok_or_else(|| AppError::NotFound("job".to_string()))?;
    tokio::fs::write(who.inbox.join(format!("{}.cancel", job.id)), "")
        .await
        .map_err(internal)?;
    Ok(Json(json!({ "ok": true })).into_response())
}

async fn send_file(path: PathBuf, name: &str) -> ApiResult<Response> {
    let file = tokio::fs::File::open(&path)
        .await
        .map_err(|_| AppError::NotFound("file".to_string()))?;
    let size = file.metadata().await.map_err(internal)?.len();
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_string()),
            (header::CONTENT_LENGTH, size.to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
            (header::CACHE_CONTROL, "private, no-store".to_string()),
        ],
        Body::from_stream(tokio_util::io::ReaderStream::with_capacity(file, 64 << 10)),
    )
        .into_response())
}

pub async fn download_kit(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    let who = caller(&state, &headers).await?;
    let project = own_project(&who, id).await?;
    send_file(state.cfg.maps.kit(id), &format!("CM_{}.zip", project.name)).await
}

/// Finished maps are for every mapmaker, so they can try each other's.
pub async fn download_version(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    let who = caller(&state, &headers).await?;
    let name = store::version_file(who.site, id)
        .await
        .map_err(internal)?
        .ok_or_else(|| AppError::NotFound("version".to_string()))?;
    send_file(state.cfg.maps.version(&name), &name).await
}

#[derive(Deserialize)]
pub struct TestRequest {
    game_mode: String,
    #[serde(default)]
    difficulty: i64,
    task_force: i64,
}

#[derive(Deserialize)]
pub struct JoinRequest {
    task_force: i64,
}

/// Pass a playtest request on to the game server, and its refusal back to the player.
async fn playtest(state: &AppState, path: &str, body: Value) -> ApiResult<Response> {
    let (status, answer) = crate::events::control(state, path, &body)
        .await
        .map_err(|_| AppError::Unavailable("the game server".to_string()))?;
    if status == 200 {
        return Ok(Json(json!({ "ok": true })).into_response());
    }
    Err(AppError::BadRequest(
        answer["error"]
            .as_str()
            .unwrap_or("The game server refused this.")
            .to_string(),
    ))
}

pub async fn start_test(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(wanted): Json<TestRequest>,
) -> ApiResult<Response> {
    let who = writer(&state, &headers).await?;
    let (file, sha256, base) = store::version_for_test(who.site, id)
        .await
        .map_err(internal)?
        .ok_or_else(|| AppError::NotFound("version".to_string()))?;
    let body = json!({
        "user_id": who.session.user_id, "map_name": file.trim_end_matches(".ut3"), "base_map": base, "sha256": sha256,
        "game_mode": wanted.game_mode, "difficulty": wanted.difficulty.max(0), "task_force": wanted.task_force,
    });
    playtest(&state, "/map/test", body).await
}

pub async fn join_test(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(wanted): Json<JoinRequest>,
) -> ApiResult<Response> {
    let who = writer(&state, &headers).await?;
    let body = json!({ "user_id": who.session.user_id, "instance_id": id, "task_force": wanted.task_force });
    playtest(&state, "/map/join", body).await
}

pub async fn stop_test(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let who = writer(&state, &headers).await?;
    playtest(
        &state,
        "/map/stop",
        json!({ "user_id": who.session.user_id }),
    )
    .await
}

pub async fn test_options(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    caller(&state, &headers).await?;
    Ok(Json(maps::test_options(&state).await.map_err(internal)?).into_response())
}

pub async fn stream(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult<Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>>> {
    let user = caller(&state, &headers).await?.session.user_id;
    let mut changed = state.maps.changed.subscribe();
    let mut stopping = state.shutdown.subscribe();
    let (tx, rx) = tokio::sync::mpsc::channel(16);
    tokio::spawn(async move {
        loop {
            match maps::snapshot(&state, user).await {
                Ok(all) => {
                    if tx
                        .send(Ok(Event::default().event("state").data(all.to_string())))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                Err(error) => tracing::warn!(%error, "could not read the map projects"),
            }
            // Wait for news about this user; falling behind just means "look again".
            let go_on = tokio::select! {
                _ = stopping.recv() => false,
                () = tx.closed() => false,
                go_on = async {
                    loop {
                        match changed.recv().await {
                            Ok(who) if who != 0 && who != user => {}
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => break false,
                            _ => break true,
                        }
                    }
                } => go_on,
            };
            if !go_on {
                break;
            }
        }
    });
    Ok(Sse::new(ReceiverStream::new(rx)).keep_alive(KeepAlive::default()))
}
