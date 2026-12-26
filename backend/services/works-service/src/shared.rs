//! The customer's page. No account: the key in the link opens one project, and
//! only what the company chose to show. An approval of extra work also asks
//! for the end of the customer's phone number, so a forwarded link is not enough.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{Method, StatusCode, header};
use axum::response::IntoResponse;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult};
use uuid::Uuid;

use crate::rules::{code, needed, text};
use crate::{App, audit, conflict, money, rows, wrong};

const TRIES: i32 = 5;

#[derive(sqlx::FromRow)]
struct Site {
    project_id: Uuid,
    name: String,
    customer_name: String,
    customer_phone: String,
    company: String,
    company_phone: String,
    pay_note: String,
    show_home: bool,
    show_photos: bool,
    show_payments: bool,
}

async fn site(s: &App, key: &str) -> ApiResult<Site> {
    sqlx::query_as("SELECT project_id, name, customer_name, customer_phone, company, company_phone, pay_note, show_home, show_photos, show_payments FROM wrk_sites WHERE link_key = $1 AND link_on")
        .bind(key)
        .fetch_optional(&s.db)
        .await
        .map_err(wrong)?
        .ok_or_else(|| ApiError::not_found("page"))
}

#[derive(Deserialize)]
pub struct Visit {
    /// Opened by the company to have a look.
    #[serde(default)]
    look: bool,
}

pub async fn page(State(s): State<App>, Path(key): Path<String>, Query(v): Query<Visit>) -> ApiResult<Json<Value>> {
    let p = site(&s, &key).await?;
    let id = p.project_id;
    if !v.look {
        sqlx::query("UPDATE wrk_sites SET seen_at = now() WHERE project_id = $1").bind(id).execute(&s.db).await.map_err(wrong)?;
    }
    let stages = rows(&s.db, "SELECT to_jsonb(t) - 'project_id' FROM wrk_stages t WHERE project_id = $1 ORDER BY position", id).await?;
    let photos = if p.show_photos {
        rows(&s.db, "SELECT jsonb_build_object('id', id, 'file_id', file_id, 'stage_id', stage_id, 'note', note, 'taken_on', taken_on) FROM wrk_photos WHERE project_id = $1 AND shown ORDER BY taken_on DESC, created_at DESC", id).await?
    } else {
        Vec::new()
    };
    let changes = rows(
        &s.db,
        "SELECT to_jsonb(t) - 'project_id' - 'by_name' - 'recorded_by' FROM wrk_changes t WHERE project_id = $1 AND status <> 'draft' ORDER BY status = 'sent' DESC, number DESC",
        id,
    )
    .await?;
    let documents = rows(&s.db, "SELECT jsonb_build_object('id', id, 'kind', kind, 'title', title, 'file_id', file_id, 'created_at', created_at) FROM wrk_documents WHERE project_id = $1 AND shown ORDER BY kind, created_at", id).await?;
    let reports = rows(
        &s.db,
        "SELECT jsonb_build_object('id', id, 'number', number, 'title', title, 'place', place, 'status', status, 'after_id', after_id, 'created_at', created_at) FROM wrk_defects WHERE project_id = $1 AND customer ORDER BY created_at DESC",
        id,
    )
    .await?;
    let mut money = if p.show_payments { money::standing(&s.db, id).await? } else { Value::Null };
    for r in money.get_mut("receipts").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
        r.remove("by_name");
    }
    Ok(Json(json!({
        "name": p.name, "customer": p.customer_name, "company": p.company, "company_phone": p.company_phone, "pay_note": if p.show_payments { p.pay_note } else { String::new() },
        "show_home": p.show_home, "show_photos": p.show_photos, "can_answer": code(&p.customer_phone).is_some(),
        "stages": stages, "photos": photos, "changes": changes, "documents": documents, "reports": reports, "money": money,
    })))
}

/// Plans and finishes for the 3D view.
pub async fn home(State(s): State<App>, Path(key): Path<String>) -> ApiResult<Json<Value>> {
    let p = site(&s, &key).await?;
    if !p.show_home {
        return Err(ApiError::not_found("page"));
    }
    let mut home: Value = s.projects.send(s.projects.internal(Method::GET, &format!("/internal/projects/{}/home", p.project_id))).await?;
    if let Some(o) = home.as_object_mut() {
        o.remove("client_name");
    }
    Ok(Json(home))
}

/// Only files that are on the page.
pub async fn file(State(s): State<App>, Path((key, file)): Path<(String, Uuid)>) -> ApiResult<impl IntoResponse> {
    let p = site(&s, &key).await?;
    let shown: bool = sqlx::query_scalar(
        "SELECT ($3 AND EXISTS (SELECT 1 FROM wrk_photos WHERE project_id = $1 AND file_id = $2 AND shown)) \
             OR EXISTS (SELECT 1 FROM wrk_documents WHERE project_id = $1 AND file_id = $2 AND shown) \
             OR EXISTS (SELECT 1 FROM wrk_defects WHERE project_id = $1 AND customer AND after_id = $2)",
    )
    .bind(p.project_id)
    .bind(file)
    .bind(p.show_photos)
    .fetch_one(&s.db)
    .await
    .map_err(wrong)?;
    if !shown {
        return Err(ApiError::not_found("file"));
    }
    let res = s.projects.internal(Method::GET, &format!("/internal/files/{file}")).send().await.map_err(ApiError::internal)?;
    if !res.status().is_success() {
        return Err(ApiError::not_found("file"));
    }
    let kind = res.headers().get(header::CONTENT_TYPE).cloned().unwrap_or(header::HeaderValue::from_static("application/octet-stream"));
    let bytes = res.bytes().await.map_err(ApiError::internal)?;
    Ok((
        [
            (header::CONTENT_TYPE, kind),
            (header::CACHE_CONTROL, header::HeaderValue::from_static("private, max-age=3600")),
            (header::X_CONTENT_TYPE_OPTIONS, header::HeaderValue::from_static("nosniff")),
        ],
        bytes,
    ))
}

#[derive(Deserialize)]
pub struct Answer {
    approve: bool,
    name: String,
    code: String,
    #[serde(default)]
    note: String,
}

pub async fn answer(State(s): State<App>, Path((key, id)): Path<(String, Uuid)>, Json(b): Json<Answer>) -> ApiResult<StatusCode> {
    let p = site(&s, &key).await?;
    let name = needed(&b.name, "your name", 120)?;
    let words = text(&b.note, "The note", 1000)?;
    let right = code(&p.customer_phone).ok_or_else(|| conflict("Please call the company: your phone number is not entered yet."))?;
    let mut tx = s.db.begin().await.map_err(wrong)?;
    let locked: Option<DateTime<Utc>> = sqlx::query_scalar("SELECT locked_until FROM wrk_sites WHERE project_id = $1 FOR UPDATE").bind(p.project_id).fetch_one(&mut *tx).await.map_err(wrong)?;
    if locked.is_some_and(|t| t > Utc::now()) {
        return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "locked", "Too many wrong tries. Try again in 15 minutes or call the company."));
    }
    if b.code.trim() != right {
        sqlx::query("UPDATE wrk_sites SET wrong_codes = CASE WHEN wrong_codes + 1 >= $2 THEN 0 ELSE wrong_codes + 1 END, locked_until = CASE WHEN wrong_codes + 1 >= $2 THEN now() + interval '15 minutes' END WHERE project_id = $1")
            .bind(p.project_id)
            .bind(TRIES)
            .execute(&mut *tx)
            .await
            .map_err(wrong)?;
        tx.commit().await.map_err(wrong)?;
        return Err(ApiError::validation("These are not the last 4 digits of the phone number the company has for you."));
    }
    sqlx::query("UPDATE wrk_sites SET wrong_codes = 0, locked_until = NULL WHERE project_id = $1").bind(p.project_id).execute(&mut *tx).await.map_err(wrong)?;
    tx.commit().await.map_err(wrong)?;
    let own: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM wrk_changes WHERE id = $1 AND project_id = $2 AND status <> 'draft')").bind(id).bind(p.project_id).fetch_one(&s.db).await.map_err(wrong)?;
    if !own {
        return Err(ApiError::not_found("change"));
    }
    money::settle(&s.db, id, b.approve, &name, "page", None, &words).await?;
    audit(&s, Uuid::nil(), if b.approve { "approve" } else { "decline" }, "change", id, json!({ "customer": name, "how": "page" })).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Report {
    title: String,
    #[serde(default)]
    place: String,
}

pub async fn report(State(s): State<App>, Path(key): Path<String>, Json(b): Json<Report>) -> ApiResult<StatusCode> {
    let p = site(&s, &key).await?;
    let title = needed(&b.title, "what you noticed", 300)?;
    let place = text(&b.place, "The place", 150)?;
    let made = sqlx::query(
        "INSERT INTO wrk_defects (id, project_id, number, title, place, customer, by_name) \
         SELECT $1, $2, (SELECT COALESCE(max(number), 0) + 1 FROM wrk_defects WHERE project_id = $2), $3, $4, TRUE, $5 \
         WHERE (SELECT count(*) FROM wrk_defects WHERE project_id = $2 AND customer AND status = 'open') < 30",
    )
    .bind(Uuid::new_v4())
    .bind(p.project_id)
    .bind(title)
    .bind(place)
    .bind(if p.customer_name.is_empty() { "Customer" } else { &p.customer_name })
    .execute(&s.db)
    .await
    .map_err(wrong)?;
    if made.rows_affected() == 0 { Err(conflict("There are already 30 open points. Please call the company.")) } else { Ok(StatusCode::CREATED) }
}
