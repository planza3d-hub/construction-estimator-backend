//! What the visitor's page asks for, with the key in the link.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::NaiveDate;
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult};
use uuid::Uuid;

use crate::rules::{needed, text};
use crate::{App, wrong};

pub struct Key {
    pub home: Uuid,
    /// None: the company looks at its own page.
    pub link: Option<Uuid>,
    pub name: String,
}
impl Key {
    pub fn own(&self) -> bool {
        self.link.is_none()
    }
    pub fn link(&self) -> ApiResult<Uuid> {
        self.link.ok_or_else(|| ApiError::validation("This is only the preview. Make a link for your customer first."))
    }
}

pub async fn find(s: &App, key: &str) -> ApiResult<Key> {
    let l: Option<(Uuid, Uuid, String)> = sqlx::query_as("SELECT home_id, id, for_name FROM vst_links WHERE key = $1 AND is_on AND (ends_at IS NULL OR ends_at > now())").bind(key).fetch_optional(&s.db).await.map_err(wrong)?;
    if let Some((home, link, name)) = l {
        return Ok(Key { home, link: Some(link), name });
    }
    let home: Option<Uuid> = sqlx::query_scalar("SELECT id FROM vst_homes WHERE own_key = $1").bind(key).fetch_optional(&s.db).await.map_err(wrong)?;
    home.map(|home| Key { home, link: None, name: String::new() }).ok_or_else(|| ApiError::not_found("page"))
}

pub async fn open(State(s): State<App>, Path(key): Path<String>) -> ApiResult<Json<Value>> {
    let k = find(&s, &key).await?;
    let mut v: Value = sqlx::query_scalar(
        "SELECT jsonb_build_object('title', h.title, 'purpose', h.purpose, 'data', h.data, \
         'scans', COALESCE((SELECT jsonb_agg(jsonb_build_object('id', c.id, 'result', c.result) ORDER BY c.created_at) FROM vst_scans c WHERE c.home_id = h.id AND c.result IS NOT NULL), '[]')) FROM vst_homes h WHERE h.id = $1",
    ).bind(k.home).fetch_one(&s.db).await.map_err(wrong)?;
    let notes: Vec<Value> = match k.link {
        Some(l) => sqlx::query_scalar("SELECT jsonb_build_object('id', id, 'kind', kind, 'text', text, 'room', room, 'place', place, 'on_day', on_day, 'answer', answer, 'answered_by', answered_by, 'at', at) FROM vst_notes WHERE link_id = $1 ORDER BY at").bind(l).fetch_all(&s.db).await.map_err(wrong)?,
        None => vec![],
    };
    v["for_name"] = json!(k.name);
    v["own"] = json!(k.own());
    v["notes"] = json!(notes);
    Ok(Json(v))
}

#[derive(Deserialize)]
pub struct Here {
    sitting: Uuid,
    /// Time since the last sign, by room.
    #[serde(default)]
    rooms: HashMap<String, f64>,
    #[serde(default)]
    seconds: i32,
    #[serde(default)]
    device: String,
}

/// A sign of life every few seconds, so the company sees what was interesting.
pub async fn here(State(s): State<App>, Path(key): Path<String>, Json(b): Json<Here>) -> ApiResult<StatusCode> {
    let k = find(&s, &key).await?;
    let Some(link) = k.link else { return Ok(StatusCode::NO_CONTENT) };
    let mut tx = s.db.begin().await.map_err(wrong)?;
    sqlx::query("INSERT INTO vst_sittings (id, link_id, device) VALUES ($1, $2, $3) ON CONFLICT (id) DO NOTHING").bind(b.sitting).bind(link).bind(b.device.chars().take(40).collect::<String>()).execute(&mut *tx).await.map_err(wrong)?;
    let old: Option<Value> = sqlx::query_scalar("SELECT rooms FROM vst_sittings WHERE id = $1 AND link_id = $2 FOR UPDATE").bind(b.sitting).bind(link).fetch_optional(&mut *tx).await.map_err(wrong)?;
    let mut rooms = old.ok_or_else(|| ApiError::not_found("page"))?;
    for (r, n) in b.rooms.iter().filter(|(r, n)| r.len() <= 60 && n.is_finite() && **n > 0.0).take(80) {
        rooms[r] = json!((rooms[r].as_f64().unwrap_or(0.0) + n.min(120.0)).round());
    }
    sqlx::query("UPDATE vst_sittings SET rooms = $2, seconds = seconds + $3, last_at = now() WHERE id = $1").bind(b.sitting).bind(rooms).bind(b.seconds.clamp(0, 120)).execute(&mut *tx).await.map_err(wrong)?;
    tx.commit().await.map_err(wrong)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Note {
    kind: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    room: String,
    #[serde(default)]
    place: Option<Value>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    phone: String,
    #[serde(default)]
    on_day: Option<NaiveDate>,
}

pub async fn note(State(s): State<App>, Path(key): Path<String>, Json(b): Json<Note>) -> ApiResult<(StatusCode, Json<Value>)> {
    let k = find(&s, &key).await?;
    let link = k.link()?;
    if !["question", "visit", "like"].contains(&b.kind.as_str()) {
        return Err(ApiError::validation("Unknown kind of note."));
    }
    let words = if b.kind == "question" { needed(&b.text, "your question", 1000)? } else { text(&b.text, "the note", 1000)? };
    let (name, phone) = (text(&b.name, "your name", 120)?, text(&b.phone, "the phone number", 30)?);
    if b.kind == "visit" && phone.chars().filter(char::is_ascii_digit).count() < 8 {
        return Err(ApiError::validation("Please give a phone number, so we can confirm the day."));
    }
    if b.place.as_ref().is_some_and(|p| p.to_string().len() > 2000) {
        return Err(ApiError::validation("This place cannot be read."));
    }
    let room = text(&b.room, "the room", 60)?;
    let many: i64 = sqlx::query_scalar("SELECT count(*) FROM vst_notes WHERE link_id = $1 AND at > now() - interval '1 day'").bind(link).fetch_one(&s.db).await.map_err(wrong)?;
    if many >= 60 {
        return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "too_many", "That is a lot for one day. Please call us instead."));
    }
    // a room is liked once
    if b.kind == "like" {
        let gone = sqlx::query("DELETE FROM vst_notes WHERE link_id = $1 AND kind = 'like' AND room = $2").bind(link).bind(&room).execute(&s.db).await.map_err(wrong)?;
        if gone.rows_affected() > 0 {
            return Ok((StatusCode::OK, Json(json!({ "liked": false }))));
        }
    }
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO vst_notes (id, link_id, kind, text, room, place, name, phone, on_day) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)")
        .bind(id).bind(link).bind(&b.kind).bind(&words).bind(&room).bind(&b.place).bind(&name).bind(&phone).bind(b.on_day).execute(&s.db).await.map_err(wrong)?;
    if b.kind == "visit" {
        let title: String = sqlx::query_scalar("SELECT title FROM vst_homes WHERE id = $1").bind(k.home).fetch_one(&s.db).await.map_err(wrong)?;
        let day = b.on_day.map(|d| d.format(" on %d %B %Y").to_string()).unwrap_or_default();
        let lead = json!({ "name": if name.is_empty() { &k.name } else { &name }, "phone": phone, "requirement": format!("Wants to see {title}{day}. {words}").trim() });
        // the wish is kept here in any case
        if let Err(e) = s.marketing.post::<Value>("/internal/leads", &lead).await {
            tracing::warn!(error = %e.message, "not passed on to marketing");
        }
    }
    Ok((StatusCode::CREATED, Json(json!({ "id": id, "liked": b.kind == "like" }))))
}
