//! Films come in pieces, so a broken connection loses nothing; the browser
//! gets files in the parts it asks for, so a film starts at once.

use std::io::SeekFrom;
use std::path::PathBuf;

use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser, Do};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio_util::io::ReaderStream;
use uuid::Uuid;

use crate::{App, conflict, rules, tour, wrong};

pub const PIECE: usize = 16 * 1024 * 1024;

pub fn folder(s: &App, home: Uuid, scan: Uuid) -> PathBuf {
    s.root.join(home.to_string()).join(scan.to_string())
}

#[derive(Deserialize)]
pub struct At {
    at: i64,
}

pub async fn take_film(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Query(q): Query<At>, body: Bytes) -> ApiResult<Json<Value>> {
    u.require(Do::Customer)?;
    // one piece at a time for one film
    let mut tx = s.db.begin().await.map_err(wrong)?;
    let (home, ext, size, got, state): (Uuid, String, i64, i64, String) = sqlx::query_as("SELECT home_id, ext, size, got, state FROM vst_scans WHERE id = $1 FOR UPDATE").bind(id).fetch_one(&mut *tx).await.map_err(wrong)?;
    if state != "uploading" {
        return Err(conflict("This video has already arrived."));
    }
    // a piece that comes twice, or too early: the sender goes on from `got`
    if q.at != got || body.is_empty() {
        return Ok(Json(json!({ "got": got })));
    }
    let now = got + body.len() as i64;
    if body.len() > PIECE || now > size {
        return Err(ApiError::validation("The video is larger than announced."));
    }
    let dir = folder(&s, home, id);
    tokio::fs::create_dir_all(&dir).await.map_err(ApiError::internal)?;
    let mut f = tokio::fs::OpenOptions::new().create(true).write(true).truncate(false).open(dir.join(format!("film.{ext}"))).await.map_err(ApiError::internal)?;
    f.seek(SeekFrom::Start(got as u64)).await.map_err(ApiError::internal)?;
    f.write_all(&body).await.map_err(ApiError::internal)?;
    f.flush().await.map_err(ApiError::internal)?;
    sqlx::query("UPDATE vst_scans SET got = $2 WHERE id = $1").bind(id).bind(now).execute(&mut *tx).await.map_err(wrong)?;
    tx.commit().await.map_err(wrong)?;
    Ok(Json(json!({ "got": now })))
}

fn kind(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or("") {
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "jpg" => "image/jpeg",
        "webp" => "image/webp",
        "json" => "application/json",
        _ => "application/octet-stream",
    }
}

pub async fn part_of(path: PathBuf, name: &str, headers: &HeaderMap) -> ApiResult<Response> {
    let mut f = tokio::fs::File::open(&path).await.map_err(|_| ApiError::not_found("file"))?;
    let size = f.metadata().await.map_err(ApiError::internal)?.len();
    let base = [(header::CONTENT_TYPE, kind(name).to_string()), (header::ACCEPT_RANGES, "bytes".into()), (header::CACHE_CONTROL, "private, max-age=604800, immutable".into())];
    match rules::range(headers.get(header::RANGE).and_then(|v| v.to_str().ok()), size) {
        Some(Err(())) => Ok((StatusCode::RANGE_NOT_SATISFIABLE, [(header::CONTENT_RANGE, format!("bytes */{size}"))]).into_response()),
        Some(Ok((a, b))) => {
            f.seek(SeekFrom::Start(a)).await.map_err(ApiError::internal)?;
            let n = b - a + 1;
            Ok((StatusCode::PARTIAL_CONTENT, base, [(header::CONTENT_RANGE, format!("bytes {a}-{b}/{size}")), (header::CONTENT_LENGTH, n.to_string())], Body::from_stream(ReaderStream::with_capacity(f.take(n), 256 * 1024))).into_response())
        }
        None => Ok((base, [(header::CONTENT_LENGTH, size.to_string())], Body::from_stream(ReaderStream::with_capacity(f, 256 * 1024))).into_response()),
    }
}

/// Only files of the house this link is for. The film itself only when it is shown.
pub async fn send(State(s): State<App>, Path((key, scan, name)): Path<(String, Uuid, String)>, headers: HeaderMap) -> ApiResult<Response> {
    let k = tour::find(&s, &key).await?;
    let name = rules::file_name(&name)?;
    let hide: Option<bool> = sqlx::query_scalar("SELECT COALESCE((h.data->'hide'->>'film')::boolean, FALSE) FROM vst_scans s JOIN vst_homes h ON h.id = s.home_id WHERE s.id = $1 AND h.id = $2").bind(scan).bind(k.home).fetch_optional(&s.db).await.map_err(wrong)?;
    let hide = hide.ok_or_else(|| ApiError::not_found("file"))?;
    if name.starts_with("film.") && !k.own() || name == "watch.mp4" && hide && !k.own() {
        return Err(ApiError::not_found("file"));
    }
    part_of(folder(&s, k.home, scan).join(name), name, &headers).await
}
