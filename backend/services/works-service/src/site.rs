//! The site of a project: its stages, photos, documents and settings.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{Multipart, Path, State};
use axum::http::{Method, StatusCode};
use chrono::NaiveDate;
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser, Do, InternalCall};
use uuid::Uuid;

use crate::rules::{needed, text, today};
use crate::{App, conflict, note, on_site, rows, wrong};

const STAGES: [&str; 11] =
    ["Preparation", "Foundation", "Structure", "Brickwork", "Electrical and plumbing", "Plaster", "Flooring", "Doors and windows", "Painting", "Fittings and cleaning", "Handover"];

fn new_key() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

/// Every running site with what needs attention.
pub async fn all(State(s): State<App>, u: AuthUser) -> ApiResult<Json<Vec<Value>>> {
    let cost = u.role.may(Do::SeeCost);
    let list: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('project_id', w.project_id, 'name', w.name, 'customer', w.customer_name, 'link_on', w.link_on, 'seen_at', w.seen_at, \
            'progress', COALESCE((SELECT round(avg(percent)) FROM wrk_stages WHERE project_id = w.project_id), 0), \
            'stage', (SELECT name FROM wrk_stages WHERE project_id = w.project_id AND done_on IS NULL ORDER BY position LIMIT 1), \
            'late', (SELECT count(*) FROM wrk_stages WHERE project_id = w.project_id AND done_on IS NULL AND end_on < $1), \
            'last_photo', (SELECT max(taken_on) FROM wrk_photos WHERE project_id = w.project_id), \
            'cover', (SELECT file_id FROM wrk_photos WHERE project_id = w.project_id ORDER BY taken_on DESC, created_at DESC LIMIT 1), \
            'changes', (SELECT count(*) FROM wrk_changes WHERE project_id = w.project_id AND status = 'sent'), \
            'defects', (SELECT count(*) FROM wrk_defects WHERE project_id = w.project_id AND status <> 'closed'), \
            'bills', CASE WHEN $2 THEN (SELECT count(*) FROM wrk_bills b JOIN wrk_orders o ON o.id = b.order_id WHERE o.project_id = w.project_id AND b.status <> 'paid') END, \
            'due', CASE WHEN $2 THEN (SELECT GREATEST(0, COALESCE(sum(amount - CASE WHEN amount > 0 THEN COALESCE((SELECT sum(amount) FROM wrk_receipts WHERE payment_id = p.id), 0) ELSE 0 END), 0)) \
                 FROM wrk_payments p WHERE project_id = w.project_id AND (amount < 0 OR asked_on IS NOT NULL OR due_on <= $1)) END) \
         FROM wrk_sites w ORDER BY w.created_at DESC",
    )
    .bind(today())
    .bind(cost)
    .fetch_all(&s.db)
    .await
    .map_err(wrong)?;
    Ok(Json(list))
}

pub async fn read(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    // also answers 404 for a project that does not exist
    let project: Value = s.projects.get_as(&u.token, &format!("/api/v1/projects/{id}")).await?;
    let site: Option<Value> = sqlx::query_scalar("UPDATE wrk_sites w SET name = $2 WHERE project_id = $1 RETURNING to_jsonb(w) - 'wrong_codes' - 'locked_until'")
        .bind(id)
        .bind(project["name"].as_str().unwrap_or_default())
        .fetch_optional(&s.db)
        .await
        .map_err(wrong)?;
    let Some(mut site) = site else {
        return Ok(Json(json!({ "started": false })));
    };
    if !u.role.may(Do::Customer) {
        // the link opens the page without an account
        site["link_key"] = Value::Null;
    }
    let stages = rows(&s.db, "SELECT to_jsonb(t) FROM wrk_stages t WHERE project_id = $1 ORDER BY position", id).await?;
    Ok(Json(json!({ "started": true, "site": site, "stages": stages })))
}

#[derive(Deserialize)]
pub struct Start {
    start_on: Option<NaiveDate>,
}

/// Starts the site with the usual stages. Anyone who runs sites may do it.
pub async fn start(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Start>) -> ApiResult<StatusCode> {
    if ![Do::Site, Do::Customer, Do::Payments, Do::Orders].iter().any(|d| u.role.may(*d)) {
        return Err(ApiError::forbidden());
    }
    let project: Value = s.projects.get_as(&u.token, &format!("/api/v1/projects/{id}")).await?;
    let mut tx = s.db.begin().await.map_err(wrong)?;
    // the company's name and payment details are the same as at the last site
    let made = sqlx::query(
        "INSERT INTO wrk_sites (project_id, name, customer_name, link_key, company, company_phone, pay_note) \
         SELECT $1, $2, $3, $4, COALESCE(l.company, ''), COALESCE(l.company_phone, ''), COALESCE(l.pay_note, '') \
         FROM (SELECT 1) x LEFT JOIN (SELECT company, company_phone, pay_note FROM wrk_sites WHERE company <> '' ORDER BY created_at DESC LIMIT 1) l ON true \
         ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(project["name"].as_str().unwrap_or_default())
    .bind(project["client_name"].as_str().unwrap_or_default())
    .bind(new_key())
    .execute(&mut *tx)
    .await
    .map_err(wrong)?;
    if made.rows_affected() == 1 {
        for (i, name) in STAGES.iter().enumerate() {
            sqlx::query("INSERT INTO wrk_stages (id, project_id, position, name, start_on) VALUES ($1, $2, $3, $4, $5)")
                .bind(Uuid::new_v4())
                .bind(id)
                .bind(i as i32)
                .bind(name)
                .bind(b.start_on.filter(|_| i == 0))
                .execute(&mut *tx)
                .await
                .map_err(wrong)?;
        }
    }
    tx.commit().await.map_err(wrong)?;
    note(&s, &u, "start", "site", id, Value::Null).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Settings {
    customer_name: String,
    customer_phone: String,
    company: String,
    company_phone: String,
    pay_note: String,
    show_home: bool,
    show_photos: bool,
    show_payments: bool,
    link_on: bool,
}

pub async fn change(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Settings>) -> ApiResult<StatusCode> {
    u.require(Do::Customer)?;
    let phone = text(&b.customer_phone, "The phone number", 30)?;
    if !phone.is_empty() && crate::rules::code(&phone).is_none() {
        return Err(ApiError::validation("This is not a complete phone number."));
    }
    let done = sqlx::query(
        "UPDATE wrk_sites SET customer_name = $2, customer_phone = $3, company = $4, company_phone = $5, pay_note = $6, show_home = $7, show_photos = $8, show_payments = $9, link_on = $10, \
         wrong_codes = CASE WHEN customer_phone = $3 THEN wrong_codes ELSE 0 END, locked_until = CASE WHEN customer_phone = $3 THEN locked_until END WHERE project_id = $1",
    )
    .bind(id)
    .bind(text(&b.customer_name, "The name", 120)?)
    .bind(&phone)
    .bind(text(&b.company, "The company name", 120)?)
    .bind(text(&b.company_phone, "The company phone", 30)?)
    .bind(text(&b.pay_note, "The payment note", 600)?)
    .bind(b.show_home)
    .bind(b.show_photos)
    .bind(b.show_payments)
    .bind(b.link_on)
    .execute(&s.db)
    .await
    .map_err(wrong)?;
    if done.rows_affected() == 0 {
        return Err(ApiError::not_found("site"));
    }
    note(&s, &u, "update", "customer_page", id, json!({ "link_on": b.link_on })).await;
    Ok(StatusCode::NO_CONTENT)
}

/// The old link stops working at once.
pub async fn new_link(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require(Do::Customer)?;
    on_site(&s, id).await?;
    sqlx::query("UPDATE wrk_sites SET link_key = $2, seen_at = NULL WHERE project_id = $1").bind(id).bind(new_key()).execute(&s.db).await.map_err(wrong)?;
    note(&s, &u, "new_link", "customer_page", id, Value::Null).await;
    Ok(StatusCode::NO_CONTENT)
}

// ── stages ──

#[derive(Deserialize)]
pub struct Stage {
    id: Option<Uuid>,
    name: String,
    start_on: Option<NaiveDate>,
    end_on: Option<NaiveDate>,
}

/// The whole list in its new order. Stages left out are removed.
pub async fn save_stages(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(list): Json<Vec<Stage>>) -> ApiResult<StatusCode> {
    u.require(Do::Site)?;
    on_site(&s, id).await?;
    if list.is_empty() || list.len() > 60 {
        return Err(ApiError::validation("Keep 1 to 60 stages."));
    }
    let mut tx = s.db.begin().await.map_err(wrong)?;
    let ids: Vec<Uuid> = list.iter().map(|x| x.id.unwrap_or_else(Uuid::new_v4)).collect();
    sqlx::query("DELETE FROM wrk_stages WHERE project_id = $1 AND NOT (id = ANY($2))").bind(id).bind(&ids).execute(&mut *tx).await.map_err(wrong)?;
    for (i, (x, key)) in list.iter().zip(&ids).enumerate() {
        let name = needed(&x.name, "the name of the stage", 80)?;
        if let (Some(a), Some(b)) = (x.start_on, x.end_on)
            && b < a
        {
            return Err(ApiError::validation(format!("“{name}” ends before it starts.")));
        }
        sqlx::query(
            "INSERT INTO wrk_stages (id, project_id, position, name, start_on, end_on) VALUES ($1, $2, $3, $4, $5, $6) \
             ON CONFLICT (id) DO UPDATE SET position = $3, name = $4, start_on = $5, end_on = $6 WHERE wrk_stages.project_id = $2",
        )
        .bind(key)
        .bind(id)
        .bind(i as i32)
        .bind(name)
        .bind(x.start_on)
        .bind(x.end_on)
        .execute(&mut *tx)
        .await
        .map_err(wrong)?;
    }
    tx.commit().await.map_err(wrong)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Progress {
    percent: i32,
}

/// At 100 % the stage is finished and the payments that wait for it are due.
pub async fn progress(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Progress>) -> ApiResult<Json<Value>> {
    u.require(Do::Site)?;
    if !(0..=100).contains(&b.percent) {
        return Err(ApiError::validation("From 0 to 100 percent."));
    }
    let mut tx = s.db.begin().await.map_err(wrong)?;
    let row: Option<Uuid> = sqlx::query_scalar(
        "UPDATE wrk_stages SET percent = $2, done_on = CASE WHEN $2 = 100 THEN COALESCE(done_on, $3) END, start_on = CASE WHEN $2 > 0 THEN COALESCE(start_on, $3) ELSE start_on END WHERE id = $1 RETURNING project_id",
    )
    .bind(id)
    .bind(b.percent)
    .bind(today())
    .fetch_optional(&mut *tx)
    .await
    .map_err(wrong)?;
    let project = row.ok_or_else(|| ApiError::not_found("stage"))?;
    let asked = if b.percent == 100 {
        sqlx::query("UPDATE wrk_payments SET asked_on = $2 WHERE stage_id = $1 AND asked_on IS NULL").bind(id).bind(today()).execute(&mut *tx).await.map_err(wrong)?.rows_affected()
    } else {
        // finished by mistake: take the request back unless money has come in
        sqlx::query("UPDATE wrk_payments p SET asked_on = NULL WHERE stage_id = $1 AND NOT EXISTS (SELECT 1 FROM wrk_receipts WHERE payment_id = p.id)").bind(id).execute(&mut *tx).await.map_err(wrong)?;
        0
    };
    tx.commit().await.map_err(wrong)?;
    note(&s, &u, "progress", "stage", id, json!({ "project_id": project, "percent": b.percent })).await;
    Ok(Json(json!({ "asked": asked })))
}

// ── uploads ──

pub struct Upload {
    pub files: Vec<(String, Vec<u8>)>,
    fields: HashMap<String, String>,
}

impl Upload {
    pub async fn read(mut mp: Multipart) -> ApiResult<Self> {
        let mut up = Upload { files: Vec::new(), fields: HashMap::new() };
        while let Some(f) = mp.next_field().await? {
            let name = f.name().unwrap_or_default().to_string();
            if name == "file" {
                let file = f.file_name().unwrap_or("file").chars().take(150).collect();
                up.files.push((file, f.bytes().await?.to_vec()));
            } else {
                up.fields.insert(name, f.text().await?);
            }
        }
        if up.files.is_empty() || up.files.len() > 20 { Err(ApiError::bad_request("Attach 1 to 20 files.")) } else { Ok(up) }
    }
    pub fn get(&self, k: &str) -> &str {
        self.fields.get(k).map(String::as_str).unwrap_or_default()
    }
}

/// Hand a file to the projects service; the id it gets there.
pub async fn keep(s: &App, u: &AuthUser, project: Uuid, kind: &str, name: &str, bytes: Vec<u8>) -> ApiResult<Uuid> {
    if kind != "document" && bytes.starts_with(b"%PDF-") {
        return Err(ApiError::validation("Use a photo (JPG, PNG or WebP)."));
    }
    let query = [("by", u.id.to_string()), ("name", name.to_string()), ("kind", kind.to_string())];
    let kept: Value = s.projects.send(s.projects.internal(Method::POST, &format!("/internal/projects/{project}/files")).query(&query).body(bytes)).await?;
    kept["id"].as_str().and_then(|v| v.parse().ok()).ok_or_else(|| ApiError::internal("no file id"))
}

pub async fn drop_file(s: &App, file: Uuid) {
    let gone: ApiResult<Value> = s.projects.send(s.projects.internal(Method::DELETE, &format!("/internal/files/{file}"))).await;
    if let Err(e) = gone {
        tracing::error!(error = %e.message, %file, "a file that is no longer used could not be removed");
    }
}

// ── photos ──

pub async fn photos(State(s): State<App>, _u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Vec<Value>>> {
    Ok(Json(rows(&s.db, "SELECT to_jsonb(t) FROM wrk_photos t WHERE project_id = $1 ORDER BY taken_on DESC, created_at DESC", id).await?))
}

pub async fn add_photo(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, mp: Multipart) -> ApiResult<StatusCode> {
    u.require(Do::Site)?;
    on_site(&s, id).await?;
    let up = Upload::read(mp).await?;
    let words = text(up.get("note"), "The note", 500)?;
    let day = match up.get("taken_on") {
        "" => today(),
        d => d.parse::<NaiveDate>().map_err(|_| ApiError::validation("The date is not valid."))?,
    };
    if day > today() {
        return Err(ApiError::validation("The date is in the future."));
    }
    let stage: Option<Uuid> = up.get("stage_id").parse().ok();
    let shown = up.get("shown") != "false";
    for (name, bytes) in up.files {
        let file = keep(&s, &u, id, "photo", &name, bytes).await?;
        let put = sqlx::query("INSERT INTO wrk_photos (id, project_id, stage_id, file_id, note, taken_on, shown, by_name) VALUES ($1, $2, (SELECT id FROM wrk_stages WHERE id = $3 AND project_id = $2), $4, $5, $6, $7, $8)")
            .bind(Uuid::new_v4())
            .bind(id)
            .bind(stage)
            .bind(file)
            .bind(&words)
            .bind(day)
            .bind(shown)
            .bind(&u.name)
            .execute(&s.db)
            .await;
        if let Err(e) = put {
            drop_file(&s, file).await;
            return Err(wrong(e));
        }
    }
    Ok(StatusCode::CREATED)
}

#[derive(Deserialize)]
pub struct Seen {
    note: Option<String>,
    title: Option<String>,
    shown: Option<bool>,
}

pub async fn change_photo(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Seen>) -> ApiResult<StatusCode> {
    u.require(Do::Site)?;
    let words = b.note.map(|n| text(&n, "The note", 500)).transpose()?;
    let r = sqlx::query("UPDATE wrk_photos SET note = COALESCE($2, note), shown = COALESCE($3, shown) WHERE id = $1").bind(id).bind(words).bind(b.shown).execute(&s.db).await.map_err(wrong)?;
    if r.rows_affected() == 0 { Err(ApiError::not_found("photo")) } else { Ok(StatusCode::NO_CONTENT) }
}

pub async fn delete_photo(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require(Do::Site)?;
    let file: Option<Uuid> = sqlx::query_scalar("DELETE FROM wrk_photos WHERE id = $1 RETURNING file_id").bind(id).fetch_optional(&s.db).await.map_err(wrong)?;
    drop_file(&s, file.ok_or_else(|| ApiError::not_found("photo"))?).await;
    note(&s, &u, "delete", "photo", id, Value::Null).await;
    Ok(StatusCode::NO_CONTENT)
}

// ── documents ──

/// Who may see costs may see the papers; the site engineer adds test reports
/// and manuals but does not open contracts.
pub async fn documents(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Vec<Value>>> {
    u.require(Do::SeeCost)?;
    Ok(Json(rows(&s.db, "SELECT to_jsonb(t) FROM wrk_documents t WHERE project_id = $1 ORDER BY kind, created_at", id).await?))
}

pub async fn add_document(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, mp: Multipart) -> ApiResult<StatusCode> {
    if !u.role.may(Do::Site) && !u.role.may(Do::Customer) {
        return Err(ApiError::forbidden());
    }
    on_site(&s, id).await?;
    let up = Upload::read(mp).await?;
    let kind = needed(up.get("kind"), "the kind of document", 40)?;
    let shown = up.get("shown") != "false";
    let given = text(up.get("title"), "The title", 150)?;
    let one = up.files.len() == 1;
    for (name, bytes) in up.files {
        let stem = name.rsplit_once('.').map_or(name.as_str(), |(a, _)| a).to_string();
        let title = if one && !given.is_empty() { given.clone() } else { stem };
        let file = keep(&s, &u, id, "document", &name, bytes).await?;
        let put = sqlx::query("INSERT INTO wrk_documents (id, project_id, kind, title, file_id, shown, by_name) VALUES ($1, $2, $3, $4, $5, $6, $7)")
            .bind(Uuid::new_v4())
            .bind(id)
            .bind(&kind)
            .bind(title)
            .bind(file)
            .bind(shown)
            .bind(&u.name)
            .execute(&s.db)
            .await;
        if let Err(e) = put {
            drop_file(&s, file).await;
            return Err(wrong(e));
        }
    }
    Ok(StatusCode::CREATED)
}

pub async fn change_document(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Seen>) -> ApiResult<StatusCode> {
    u.require(Do::Customer)?;
    let title = b.title.map(|n| needed(&n, "the title", 150)).transpose()?;
    let r = sqlx::query("UPDATE wrk_documents SET title = COALESCE($2, title), shown = COALESCE($3, shown) WHERE id = $1").bind(id).bind(title).bind(b.shown).execute(&s.db).await.map_err(wrong)?;
    if r.rows_affected() == 0 { Err(ApiError::not_found("document")) } else { Ok(StatusCode::NO_CONTENT) }
}

pub async fn delete_document(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require(Do::Customer)?;
    let file: Option<Uuid> = sqlx::query_scalar("DELETE FROM wrk_documents WHERE id = $1 RETURNING file_id").bind(id).fetch_optional(&s.db).await.map_err(wrong)?;
    drop_file(&s, file.ok_or_else(|| ApiError::not_found("document"))?).await;
    note(&s, &u, "delete", "document", id, Value::Null).await;
    Ok(StatusCode::NO_CONTENT)
}

/// The project is about to be deleted. Money records must not go with it.
pub async fn forget(State(s): State<App>, _c: InternalCall, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let money: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM wrk_receipts r JOIN wrk_payments p ON p.id = r.payment_id WHERE p.project_id = $1) \
             OR EXISTS (SELECT 1 FROM wrk_bills b JOIN wrk_orders o ON o.id = b.order_id WHERE o.project_id = $1 AND b.status <> 'made')",
    )
    .bind(id)
    .fetch_one(&s.db)
    .await
    .map_err(wrong)?;
    if money {
        return Err(conflict("This project has money received or bills approved, so it cannot be deleted. Archive it instead."));
    }
    sqlx::query("DELETE FROM wrk_sites WHERE project_id = $1").bind(id).execute(&s.db).await.map_err(wrong)?;
    Ok(Json(json!({ "ok": true })))
}
