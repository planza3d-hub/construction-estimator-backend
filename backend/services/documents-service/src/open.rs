//! The other side of a paper: reads it and signs it with the key in the link,
//! without an account.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult};
use uuid::Uuid;

use crate::papers::{Sign, put_sign};
use crate::rules::{self, needed, text};
use crate::{App, company, conflict, event, wrong};

#[derive(sqlx::FromRow)]
struct Paper {
    id: Uuid,
    kind: String,
    title: String,
    number: Option<String>,
    status: String,
    data: Value,
    share_phone: String,
    wrong_codes: i32,
    locked_until: Option<DateTime<Utc>>,
}

async fn load(s: &App, key: &str) -> ApiResult<Paper> {
    sqlx::query_as("SELECT id, kind, title, number, status, data, share_phone, wrong_codes, locked_until FROM doc_documents WHERE share_key = $1 AND share_on AND deleted_at IS NULL").bind(key).fetch_optional(&s.db).await.map_err(wrong)?.ok_or_else(|| ApiError::not_found("page"))
}

/// The parts of the letterhead that are printed; not the numbering or rules.
fn printed(company: &Value) -> Value {
    let mut c = company.clone();
    if let Some(o) = c.as_object_mut() {
        for k in ["numbers", "starts", "approval", "facts"] {
            o.remove(k);
        }
    }
    c
}

#[derive(Deserialize)]
pub struct Visit {
    /// Opened by the company to have a look.
    #[serde(default)]
    look: bool,
}

pub async fn page(State(s): State<App>, Path(key): Path<String>, Query(v): Query<Visit>) -> ApiResult<Json<Value>> {
    let p = load(&s, &key).await?;
    if !v.look {
        let first: bool = sqlx::query_scalar("UPDATE doc_documents SET seen_count = seen_count + 1, seen_at = now() WHERE id = $1 RETURNING seen_count = 1").bind(p.id).fetch_one(&s.db).await.map_err(wrong)?;
        if first {
            event(&s.db, p.id, "opened", "", "The other side").await?;
        }
    }
    let signs: Vec<Value> = sqlx::query_scalar("SELECT jsonb_build_object('slot', slot, 'name', name, 'image', image, 'how', how, 'code_ok', code_ok, 'print', print, 'at', at) FROM doc_signs WHERE document_id = $1 ORDER BY at").bind(p.id).fetch_all(&s.db).await.map_err(wrong)?;
    let data = json!({ "content": p.data["content"], "page": p.data["page"], "fields": rules::used_fields(&p.data) });
    Ok(Json(json!({
        "kind": p.kind, "title": p.title, "number": p.number, "status": p.status, "data": data, "signs": signs,
        "needs_code": rules::code(&p.share_phone).is_some(), "company": printed(&company::load(&s.db).await?),
    })))
}

/// Only pictures that are on this paper or on the letterhead.
pub async fn file(State(s): State<App>, Path((key, id)): Path<(String, Uuid)>) -> ApiResult<impl IntoResponse> {
    let p = load(&s, &key).await?;
    let on = id.to_string();
    if !p.data["content"].to_string().contains(&on) && !p.data["page"].to_string().contains(&on) && !printed(&company::load(&s.db).await?).to_string().contains(&on) {
        return Err(ApiError::not_found("picture"));
    }
    company::send_file(&s, id).await
}

const TRIES: i32 = 5;

/// The end of the phone number, so a forwarded link is not enough.
async fn check_code(s: &App, p: &Paper, given: &str) -> ApiResult<bool> {
    let Some(code) = rules::code(&p.share_phone) else { return Ok(false) };
    if p.locked_until.is_some_and(|t| t > Utc::now()) {
        return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "locked", "Too many wrong tries. Try again in 15 minutes."));
    }
    if given.trim() == code {
        sqlx::query("UPDATE doc_documents SET wrong_codes = 0 WHERE id = $1").bind(p.id).execute(&s.db).await.map_err(wrong)?;
        return Ok(true);
    }
    sqlx::query("UPDATE doc_documents SET wrong_codes = CASE WHEN $2 THEN 0 ELSE wrong_codes + 1 END, locked_until = CASE WHEN $2 THEN now() + interval '15 minutes' END WHERE id = $1").bind(p.id).bind(p.wrong_codes + 1 >= TRIES).execute(&s.db).await.map_err(wrong)?;
    Err(ApiError::validation("These are not the last four digits of the phone number we have."))
}

pub async fn sign(State(s): State<App>, Path(key): Path<String>, Json(b): Json<Sign>) -> ApiResult<StatusCode> {
    let p = load(&s, &key).await?;
    let slot = rules::slots(&p.data).into_iter().find(|x| x.0 == b.slot).ok_or_else(|| ApiError::validation("This place to sign is not on the paper."))?;
    if slot.1 == "company" {
        return Err(ApiError::forbidden());
    }
    needed(&b.name, "your full name", 120)?;
    let ok = check_code(&s, &p, &b.code).await?;
    put_sign(&s, p.id, &b, "link", ok).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct No {
    name: String,
    note: String,
    #[serde(default)]
    code: String,
}

pub async fn decline(State(s): State<App>, Path(key): Path<String>, Json(b): Json<No>) -> ApiResult<StatusCode> {
    let p = load(&s, &key).await?;
    if p.status != "sent" {
        return Err(conflict("This document cannot be answered now."));
    }
    let (name, note) = (needed(&b.name, "your full name", 120)?, needed(&text(&b.note, "the note", 1000)?, "what should change", 1000)?);
    check_code(&s, &p, &b.code).await?;
    sqlx::query("UPDATE doc_documents SET status = 'declined', updated_at = now() WHERE id = $1").bind(p.id).execute(&s.db).await.map_err(wrong)?;
    event(&s.db, p.id, "declined", &note, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}
