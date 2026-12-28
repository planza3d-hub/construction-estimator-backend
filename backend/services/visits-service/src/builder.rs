//! Work for `visit-builder`. It proves itself with the internal key, or on a
//! rented machine with `BUILDER_KEY`, which opens nothing else. It keeps
//! a job by giving a sign of life; a job without one goes back into the queue.

use std::io::SeekFrom;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::auth::same;
use service_kit::{ApiError, ApiResult, AuthUser, InternalCall};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};
use uuid::Uuid;

use crate::{App, conflict, files, moved, reader, rules, wrong};

pub struct Builder;
impl FromRequestParts<App> for Builder {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, s: &App) -> Result<Self, ApiError> {
        let given = parts.headers.get("x-builder-key").map(|v| v.as_bytes()).unwrap_or_default();
        if s.builder_key.as_ref().is_some_and(|k| same(given, k.as_bytes())) {
            return Ok(Self);
        }
        InternalCall::from_request_parts(parts, s).await.map(|_| Self)
    }
}

const SILENT: &str = "interval '3 minutes'";

static SEEN: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
fn seen() {
    *SEEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
}

/// Is there a machine that builds?
pub async fn status(State(s): State<App>, _u: AuthUser) -> ApiResult<Json<Value>> {
    let on = SEEN.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed().as_secs() < 90);
    let waiting: i64 = sqlx::query_scalar("SELECT count(*) FROM vst_scans WHERE state IN ('waiting', 'working')").fetch_one(&s.db).await.map_err(wrong)?;
    Ok(Json(json!({ "on": on, "waiting": waiting, "names_rooms": s.claude.is_some() })))
}

pub async fn claim(State(s): State<App>, _b: Builder) -> ApiResult<Response> {
    seen();
    let job: Option<Value> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "UPDATE vst_scans SET state = 'working', step = 'Starting', progress = 0, message = '', run = gen_random_uuid(), beat_at = now(), started_at = now() WHERE id = \
         (SELECT id FROM vst_scans WHERE state = 'waiting' OR (state = 'working' AND beat_at < now() - {SILENT}) ORDER BY created_at LIMIT 1 FOR UPDATE SKIP LOCKED) \
         RETURNING jsonb_build_object('run', run, 'ext', ext, 'size', size, 'quality', quality)"
    ))).fetch_optional(&s.db).await.map_err(wrong)?;
    Ok(match job {
        Some(j) => Json(j).into_response(),
        None => StatusCode::NO_CONTENT.into_response(),
    })
}

struct Job {
    id: Uuid,
    home: Uuid,
    ext: String,
}
async fn job(s: &App, run: Uuid) -> ApiResult<Job> {
    seen();
    let j: Option<(Uuid, Uuid, String)> = sqlx::query_as("UPDATE vst_scans SET beat_at = now() WHERE run = $1 AND state = 'working' RETURNING id, home_id, ext").bind(run).fetch_optional(&s.db).await.map_err(wrong)?;
    j.map(|(id, home, ext)| Job { id, home, ext }).ok_or_else(|| conflict("This work was given to someone else or was stopped."))
}

pub async fn film(State(s): State<App>, _b: Builder, Path(run): Path<Uuid>, headers: HeaderMap) -> ApiResult<Response> {
    let j = job(&s, run).await?;
    let name = format!("film.{}", j.ext);
    files::part_of(files::folder(&s, j.home, j.id).join(&name), &name, &headers).await
}

#[derive(Deserialize)]
pub struct Beat {
    step: String,
    progress: f32,
}
pub async fn beat(State(s): State<App>, _b: Builder, Path(run): Path<Uuid>, Json(b): Json<Beat>) -> ApiResult<StatusCode> {
    let j = job(&s, run).await?;
    sqlx::query("UPDATE vst_scans SET step = $2, progress = $3 WHERE id = $1").bind(j.id).bind(rules::text(&b.step, "the step", 200)?).bind(b.progress.clamp(0.0, 1.0)).execute(&s.db).await.map_err(wrong)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Piece {
    at: u64,
    size: u64,
}
/// Results come in pieces as well: nothing on the way takes large bodies.
pub async fn take_file(State(s): State<App>, _b: Builder, Path((run, name)): Path<(Uuid, String)>, Query(q): Query<Piece>, body: Bytes) -> ApiResult<StatusCode> {
    let j = job(&s, run).await?;
    let name = rules::file_name(&name)?;
    if name.starts_with("film.") {
        return Err(ApiError::validation("The film stays as it came."));
    }
    let dir = files::folder(&s, j.home, j.id);
    let part = dir.join(format!("{name}.part"));
    let mut f = tokio::fs::OpenOptions::new().create(true).write(true).truncate(q.at == 0).open(&part).await.map_err(ApiError::internal)?;
    if f.metadata().await.map_err(ApiError::internal)?.len() < q.at || q.at + body.len() as u64 > q.size {
        return Err(conflict("A piece is missing."));
    }
    f.seek(SeekFrom::Start(q.at)).await.map_err(ApiError::internal)?;
    f.write_all(&body).await.map_err(ApiError::internal)?;
    f.flush().await.map_err(ApiError::internal)?;
    drop(f);
    if q.at + body.len() as u64 == q.size {
        tokio::fs::rename(&part, dir.join(name)).await.map_err(ApiError::internal)?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct End {
    /// None: it did not work, and `message` says why in plain words.
    result: Option<Value>,
    #[serde(default)]
    message: String,
}

pub async fn end(State(s): State<App>, _b: Builder, Path(run): Path<Uuid>, Json(b): Json<End>) -> ApiResult<StatusCode> {
    let j = job(&s, run).await?;
    let good = b.result.is_some();
    let mut tx = s.db.begin().await.map_err(wrong)?;
    if let Some(new) = &b.result {
        let (old, data): (Option<Value>, Value) = sqlx::query_as("SELECT s.result, h.data FROM vst_scans s JOIN vst_homes h ON h.id = s.home_id WHERE s.id = $1 FOR UPDATE OF h").bind(j.id).fetch_one(&mut *tx).await.map_err(wrong)?;
        if let Some(old) = old {
            sqlx::query("UPDATE vst_homes SET data = $2, updated_at = now() WHERE id = $1").bind(j.home).bind(moved::along(&data, j.id, &old, new)).execute(&mut *tx).await.map_err(wrong)?;
        }
    }
    // an older result stays when a new try fails
    sqlx::query("UPDATE vst_scans SET state = CASE WHEN COALESCE($2, result) IS NULL THEN 'failed' ELSE 'ready' END, result = COALESCE($2, result), message = $3, step = '', progress = $4, run = NULL, done_at = now() WHERE id = $1")
        .bind(j.id).bind(b.result).bind(b.message.chars().take(1000).collect::<String>()).bind(if good { 1.0f32 } else { 0.0 }).execute(&mut *tx).await.map_err(wrong)?;
    tx.commit().await.map_err(wrong)?;
    if good && s.claude.is_some() {
        tokio::spawn(async move {
            if let Err(e) = reader::fill(&s, j.id).await {
                tracing::warn!(error = %e.message, "rooms not named");
            }
        });
    }
    Ok(StatusCode::NO_CONTENT)
}
