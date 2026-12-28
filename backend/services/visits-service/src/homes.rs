//! The company's side: properties and their films.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser, Do};
use uuid::Uuid;

use crate::rules::{self, needed};
use crate::{App, conflict, files, reader, wrong};

const SCAN: &str = "jsonb_build_object('id', s.id, 'name', s.name, 'size', s.size, 'got', s.got, 'quality', s.quality, 'state', s.state, 'step', s.step, 'progress', s.progress, 'message', s.message, 'result', s.result, 'started_at', s.started_at, 'done_at', s.done_at, 'created_at', s.created_at)";

pub async fn all(State(s): State<App>, _u: AuthUser) -> ApiResult<Json<Vec<Value>>> {
    let rows = sqlx::query_scalar(
        "SELECT jsonb_build_object('id', h.id, 'project_id', h.project_id, 'title', h.title, 'purpose', h.purpose, 'place', h.data->>'place', 'price', h.data->>'price', 'own_key', h.own_key, 'updated_at', h.updated_at, \
           'scan', (SELECT jsonb_build_object('id', c.id, 'state', c.state, 'step', c.step, 'progress', c.progress, 'poster', c.result->>'poster', 'parts', jsonb_array_length(COALESCE(c.result->'parts', '[]'))) FROM vst_scans c WHERE c.home_id = h.id ORDER BY (c.state = 'ready') DESC, c.created_at DESC LIMIT 1), \
           'links', (SELECT count(*) FROM vst_links l WHERE l.home_id = h.id), \
           'visits', (SELECT count(*) FROM vst_sittings t JOIN vst_links l ON l.id = t.link_id WHERE l.home_id = h.id), \
           'seconds', (SELECT COALESCE(sum(t.seconds), 0) FROM vst_sittings t JOIN vst_links l ON l.id = t.link_id WHERE l.home_id = h.id), \
           'now', (SELECT count(*) FROM vst_sittings t JOIN vst_links l ON l.id = t.link_id WHERE l.home_id = h.id AND t.last_at > now() - interval '40 seconds'), \
           'open_notes', (SELECT count(*) FROM vst_notes n JOIN vst_links l ON l.id = n.link_id WHERE l.home_id = h.id AND NOT n.done AND n.kind <> 'like')) \
         FROM vst_homes h ORDER BY h.updated_at DESC",
    )
    .fetch_all(&s.db)
    .await
    .map_err(wrong)?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct Home {
    title: String,
    #[serde(default)]
    purpose: Option<String>,
    #[serde(default)]
    project_id: Option<Uuid>,
    #[serde(default)]
    data: Value,
}

impl Home {
    fn check(&self) -> ApiResult<(String, &str, Value)> {
        let p = self.purpose.as_deref().unwrap_or("sale");
        if !["sale", "client"].contains(&p) {
            return Err(ApiError::validation("Unknown purpose."));
        }
        let data = if self.data.is_null() { json!({}) } else { self.data.clone() };
        rules::check_data(&data)?;
        Ok((needed(&self.title, "a name for the property", 120)?, p, data))
    }
}

pub async fn create(State(s): State<App>, u: AuthUser, Json(b): Json<Home>) -> ApiResult<(StatusCode, Json<Value>)> {
    u.require(Do::Customer)?;
    let (title, purpose, data) = b.check()?;
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO vst_homes (id, project_id, title, purpose, data, own_key, created_by, by_name) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)")
        .bind(id).bind(b.project_id).bind(title).bind(purpose).bind(data).bind(rules::new_key()).bind(u.id).bind(&u.name)
        .execute(&s.db).await.map_err(wrong)?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))))
}

pub async fn read(State(s): State<App>, _u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let sql = format!(
        "SELECT jsonb_build_object('id', h.id, 'project_id', h.project_id, 'title', h.title, 'purpose', h.purpose, 'data', h.data, 'own_key', h.own_key, 'by_name', h.by_name, 'created_at', h.created_at, 'updated_at', h.updated_at, \
         'scans', COALESCE((SELECT jsonb_agg({SCAN} ORDER BY s.created_at) FROM vst_scans s WHERE s.home_id = h.id), '[]')) FROM vst_homes h WHERE h.id = $1"
    );
    Ok(Json(sqlx::query_scalar(sqlx::AssertSqlSafe(sql)).bind(id).fetch_one(&s.db).await.map_err(wrong)?))
}

pub async fn save(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Home>) -> ApiResult<StatusCode> {
    u.require(Do::Customer)?;
    let (title, purpose, data) = b.check()?;
    let n = sqlx::query("UPDATE vst_homes SET title = $2, purpose = $3, project_id = $4, data = $5, updated_at = now() WHERE id = $1").bind(id).bind(title).bind(purpose).bind(b.project_id).bind(data).execute(&s.db).await.map_err(wrong)?;
    if n.rows_affected() == 0 { Err(ApiError::not_found("property")) } else { Ok(StatusCode::NO_CONTENT) }
}

pub async fn remove(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require(Do::Customer)?;
    let _: Uuid = sqlx::query_scalar("DELETE FROM vst_homes WHERE id = $1 RETURNING id").bind(id).fetch_one(&s.db).await.map_err(wrong)?;
    drop_folder(s.root.join(id.to_string())).await;
    Ok(StatusCode::NO_CONTENT)
}

async fn drop_folder(p: std::path::PathBuf) {
    if let Err(e) = tokio::fs::remove_dir_all(&p).await
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(error = %e, path = %p.display(), "files left behind");
    }
}

#[derive(Deserialize)]
pub struct Film {
    name: String,
    size: i64,
    #[serde(default)]
    quality: Option<String>,
}

fn quality(q: Option<&str>) -> ApiResult<&str> {
    let q = q.unwrap_or("good");
    if ["quick", "good", "best"].contains(&q) { Ok(q) } else { Err(ApiError::validation("Unknown quality.")) }
}

pub async fn add_scan(State(s): State<App>, u: AuthUser, Path(home): Path<Uuid>, Json(b): Json<Film>) -> ApiResult<(StatusCode, Json<Value>)> {
    u.require(Do::Customer)?;
    let ext = rules::film_ext(&b.name)?;
    if b.size <= 0 || b.size > rules::BIGGEST {
        return Err(ApiError::validation("A video can have up to 6 GB."));
    }
    let _: Uuid = sqlx::query_scalar("SELECT id FROM vst_homes WHERE id = $1").bind(home).fetch_one(&s.db).await.map_err(wrong)?;
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO vst_scans (id, home_id, name, ext, size, quality) VALUES ($1, $2, $3, $4, $5, $6)")
        .bind(id).bind(home).bind(needed(&b.name, "the name of the video", 200)?).bind(ext).bind(b.size).bind(quality(b.quality.as_deref())?)
        .execute(&s.db).await.map_err(wrong)?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id, "piece": files::PIECE }))))
}

#[derive(Deserialize, Default)]
pub struct Again {
    #[serde(default)]
    quality: Option<String>,
}

/// The film is complete, or its place is built once more.
pub async fn start_scan(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Again>) -> ApiResult<StatusCode> {
    u.require(Do::Customer)?;
    let (size, got, state): (i64, i64, String) = sqlx::query_as("SELECT size, got, state FROM vst_scans WHERE id = $1").bind(id).fetch_one(&s.db).await.map_err(wrong)?;
    if got < size {
        return Err(conflict("The video has not arrived completely."));
    }
    if ["waiting", "working"].contains(&state.as_str()) {
        return Err(conflict("This is already being built."));
    }
    sqlx::query("UPDATE vst_scans SET state = 'waiting', step = '', progress = 0, message = '', run = NULL, started_at = NULL, quality = COALESCE($2, quality) WHERE id = $1").bind(id).bind(b.quality.as_deref().map(|q| quality(Some(q))).transpose()?).execute(&s.db).await.map_err(wrong)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn remove_scan(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require(Do::Customer)?;
    let home: Uuid = sqlx::query_scalar("DELETE FROM vst_scans WHERE id = $1 RETURNING home_id").bind(id).fetch_one(&s.db).await.map_err(wrong)?;
    drop_folder(files::folder(&s, home, id)).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Look at the rooms again and name them.
pub async fn read_rooms(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<reader::House>> {
    u.require(Do::Customer)?;
    Ok(Json(reader::look(&s, id).await?))
}
