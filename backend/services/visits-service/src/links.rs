//! Links for visitors, what they did and what they asked.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::{ApiResult, AuthUser, Do};
use uuid::Uuid;

use crate::rules::{self, needed, text};
use crate::{App, wrong};

pub async fn all(State(s): State<App>, u: AuthUser, Path(home): Path<Uuid>) -> ApiResult<Json<Value>> {
    u.require(Do::Customer)?;
    let links: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id', l.id, 'key', l.key, 'for_name', l.for_name, 'for_phone', l.for_phone, 'is_on', l.is_on, 'ends_at', l.ends_at, 'by_name', l.by_name, 'created_at', l.created_at, \
           'visits', (SELECT count(*) FROM vst_sittings t WHERE t.link_id = l.id), 'seconds', (SELECT COALESCE(sum(seconds), 0) FROM vst_sittings t WHERE t.link_id = l.id), \
           'last_at', (SELECT max(last_at) FROM vst_sittings t WHERE t.link_id = l.id), 'now', EXISTS (SELECT 1 FROM vst_sittings t WHERE t.link_id = l.id AND t.last_at > now() - interval '40 seconds'), \
           'device', (SELECT device FROM vst_sittings t WHERE t.link_id = l.id ORDER BY at DESC LIMIT 1), \
           'rooms', (SELECT COALESCE(jsonb_object_agg(k, n), '{}') FROM (SELECT r.key AS k, sum(r.value::numeric) AS n FROM vst_sittings t, jsonb_each_text(t.rooms) r WHERE t.link_id = l.id GROUP BY r.key) x)) \
         FROM vst_links l WHERE l.home_id = $1 ORDER BY l.created_at DESC",
    ).bind(home).fetch_all(&s.db).await.map_err(wrong)?;
    let notes: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id', n.id, 'link_id', n.link_id, 'for_name', l.for_name, 'kind', n.kind, 'text', n.text, 'room', n.room, 'place', n.place, 'name', n.name, 'phone', n.phone, 'on_day', n.on_day, 'answer', n.answer, 'answered_by', n.answered_by, 'done', n.done, 'at', n.at) \
         FROM vst_notes n JOIN vst_links l ON l.id = n.link_id WHERE l.home_id = $1 ORDER BY n.at DESC LIMIT 500",
    ).bind(home).fetch_all(&s.db).await.map_err(wrong)?;
    Ok(Json(json!({ "links": links, "notes": notes })))
}

#[derive(Deserialize)]
pub struct Link {
    for_name: String,
    #[serde(default)]
    for_phone: String,
    #[serde(default = "yes")]
    is_on: bool,
    #[serde(default)]
    ends_at: Option<DateTime<Utc>>,
}
fn yes() -> bool {
    true
}

pub async fn add(State(s): State<App>, u: AuthUser, Path(home): Path<Uuid>, Json(b): Json<Link>) -> ApiResult<(StatusCode, Json<Value>)> {
    u.require(Do::Customer)?;
    let (id, key) = (Uuid::new_v4(), rules::new_key());
    sqlx::query("INSERT INTO vst_links (id, home_id, key, for_name, for_phone, is_on, ends_at, by_name) SELECT $1, id, $3, $4, $5, $6, $7, $8 FROM vst_homes WHERE id = $2")
        .bind(id).bind(home).bind(&key).bind(needed(&b.for_name, "who it is for", 120)?).bind(text(&b.for_phone, "the phone number", 30)?).bind(b.is_on).bind(b.ends_at).bind(&u.name)
        .execute(&s.db).await.map_err(wrong)?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id, "key": key }))))
}

pub async fn change(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Link>) -> ApiResult<StatusCode> {
    u.require(Do::Customer)?;
    let _: Uuid = sqlx::query_scalar("UPDATE vst_links SET for_name = $2, for_phone = $3, is_on = $4, ends_at = $5 WHERE id = $1 RETURNING id")
        .bind(id).bind(needed(&b.for_name, "who it is for", 120)?).bind(text(&b.for_phone, "the phone number", 30)?).bind(b.is_on).bind(b.ends_at).fetch_one(&s.db).await.map_err(wrong)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn remove(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require(Do::Customer)?;
    let _: Uuid = sqlx::query_scalar("DELETE FROM vst_links WHERE id = $1 RETURNING id").bind(id).fetch_one(&s.db).await.map_err(wrong)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Answer {
    #[serde(default)]
    answer: String,
    done: bool,
}

pub async fn answer(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Answer>) -> ApiResult<StatusCode> {
    u.require(Do::Customer)?;
    let _: Uuid = sqlx::query_scalar("UPDATE vst_notes SET answer = $2, answered_by = CASE WHEN $2 = '' THEN '' ELSE $3 END, done = $4 WHERE id = $1 RETURNING id")
        .bind(id).bind(text(&b.answer, "the answer", 2000)?).bind(&u.name).bind(b.done).fetch_one(&s.db).await.map_err(wrong)?;
    Ok(StatusCode::NO_CONTENT)
}
