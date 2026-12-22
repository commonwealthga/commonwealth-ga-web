//! `/api/events/*` — community events. Thin: authenticate, relay, enrich.

use std::convert::Infallible;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::ReceiverStream;

use crate::AppState;
use crate::error::{ApiResult, AppError};
use crate::events;
use crate::routes::auth::current_session;

/// Control-server actions a player may trigger, by URL segment.
const ACTIONS: [(&str, &str); 9] = [
    ("signup", "/event/signup"),
    ("withdraw", "/event/withdraw"),
    ("captain", "/event/captain"),
    ("move", "/event/move"),
    ("assign", "/event/assign"),
    ("reset", "/event/reset"),
    ("settings", "/event/settings"),
    ("organizers", "/event/organizers"),
    ("end", "/event/end"),
];

async fn user_id(state: &AppState, headers: &HeaderMap) -> Result<i64, AppError> {
    Ok(current_session(state, headers)
        .await?
        .ok_or(AppError::Unauthorized)?
        .user_id)
}

/// The control server's refusal, passed through with its own status and reason.
fn refusal(status: u16, body: Value) -> Response {
    let code = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY);
    (code, Json(body)).into_response()
}

pub async fn options(State(state): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(Json(events::options(&state).await?).into_response())
}

pub async fn create(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let user = user_id(&state, &headers).await?;
    let (status, reply) = events::control(
        &state,
        "/event/create",
        &json!({ "user_id": user, "title": body["title"], "queue_id": body["queue_id"] }),
    )
    .await?;
    Ok(if status == 200 {
        Json(reply).into_response()
    } else {
        refusal(status, reply)
    })
}

pub async fn get(
    State(state): State<Arc<AppState>>,
    Path(token): Path<String>,
) -> ApiResult<Response> {
    let snapshot = events::fetch(&state, &token, -1)
        .await?
        .ok_or_else(|| AppError::NotFound("event".to_string()))?;
    Ok(Json(snapshot).into_response())
}

pub async fn prefs(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult<Response> {
    let user = user_id(&state, &headers).await?;
    let (status, reply) =
        events::control(&state, "/event/prefs", &json!({ "user_id": user })).await?;
    Ok(if status == 200 {
        Json(reply).into_response()
    } else {
        refusal(status, reply)
    })
}

pub async fn mine(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult<Response> {
    let user = user_id(&state, &headers).await?;
    Ok(Json(events::organized_by(&state, user).await?).into_response())
}

pub async fn action(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((token, action)): Path<(String, String)>,
    Json(mut body): Json<Value>,
) -> ApiResult<Response> {
    let Some((_, path)) = ACTIONS.iter().find(|(name, _)| *name == action) else {
        return Err(AppError::NotFound("action".to_string()));
    };
    let user = user_id(&state, &headers).await?;
    let Some(object) = body.as_object_mut() else {
        return Err(AppError::BadRequest("body must be an object".to_string()));
    };
    // The caller's identity and the event come from the session and the URL,
    // never from the body.
    object.insert("user_id".to_string(), json!(user));
    object.insert("token".to_string(), json!(token));

    let (status, mut reply) = events::control(&state, path, &body).await?;
    if status != 200 {
        return Ok(refusal(status, reply));
    }
    if let Some(event) = reply.get_mut("event") {
        *event = events::enrich(&state, event.take()).await;
    }
    Ok(Json(reply).into_response())
}

/// SSE: the current state at once, then one message per change.
pub async fn stream(
    State(state): State<Arc<AppState>>,
    Path(token): Path<String>,
) -> ApiResult<Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>>> {
    let initial = events::fetch(&state, &token, -1)
        .await?
        .ok_or_else(|| AppError::NotFound("event".to_string()))?;
    let mut updates = state.events_hub.subscribe(&state, &token);
    let mut stopping = state.shutdown.subscribe();

    let (tx, rx) = tokio::sync::mpsc::channel(16);
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = stopping.recv() => break,
                // The browser went away: stop even when the event never changes.
                () = tx.closed() => break,
                received = updates.recv() => match received {
                    Ok(json) => {
                        if tx.send(Ok(Event::default().event("event").data(json))).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                },
            }
        }
    });

    let first = Event::default().event("event").data(initial.to_string());
    let stream = tokio_stream::once(Ok(first)).chain(ReceiverStream::new(rx));
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}
