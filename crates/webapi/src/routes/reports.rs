//! PvP session reports: the index of nights and one night in full.
//!
//! The report itself is computed in `crate::reports`; these handlers only turn
//! "no database", "no such night" and "not a date" into the 404/503 the rest of
//! the API answers with.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;

use crate::AppState;
use crate::error::AppError;
use crate::reports::{ReportError, ReportIndex};
use crate::routes::auth::current_session;

impl From<ReportError> for AppError {
    fn from(error: ReportError) -> Self {
        match error {
            ReportError::NotConfigured => AppError::Unavailable("pvp reports".to_string()),
            ReportError::Query(error) => AppError::Internal(anyhow::Error::new(error)),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct IndexQuery {
    /// A queue code (`merc`, `1v1`, …): list only the nights it was played on,
    /// counting only its matches. Anything unknown means every queue, which is
    /// the same leniency the archive's filters have.
    pub queue: Option<String>,
}

/// `GET /api/pvp-reports?queue=` — every night that has a report, newest first,
/// optionally narrowed to one queue.
pub async fn index(
    State(state): State<Arc<AppState>>,
    Query(query): Query<IndexQuery>,
) -> Result<Response, AppError> {
    let wanted = query
        .queue
        .as_deref()
        .map(str::trim)
        .filter(|code| !code.is_empty());
    let index: ReportIndex = state.reports.index(wanted).await?;
    Ok(Json(index).into_response())
}

/// `GET /api/pvp-reports/{date}` — one UTC day of PvP play.
///
/// A date with no PvP matches, and a string that is not a date at all, are the
/// same 404: there is no night to show.
pub async fn report(
    State(state): State<Arc<AppState>>,
    Path(date): Path<String>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let report = state
        .reports
        .report(date.trim())
        .await?
        .ok_or_else(|| AppError::NotFound("report".to_string()))?;

    // Who is reading, so the page can mark their rows. Added here rather than in
    // the report itself: the report is cached per night and is the same for
    // everybody, and a per-viewer field inside it would poison that cache.
    let viewer = current_session(&state, &headers)
        .await?
        .map(|session| session.user_id);

    let mut body = serde_json::to_value(report.as_ref())
        .map_err(|error| AppError::Internal(anyhow::Error::new(error)))?;
    body["viewer"] = serde_json::json!(viewer);
    Ok(Json(body).into_response())
}
