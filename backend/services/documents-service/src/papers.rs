//! The papers themselves: list, write, versions, approval, numbers, link.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chrono::{DateTime, Datelike, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser, Do, Role};
use uuid::Uuid;

use crate::rules::{self, check_data, needed, slots, text};
use crate::{App, company, conflict, event, wrong};

/// Everything but the content.
const HEAD: &str = "jsonb_build_object('id', d.id, 'kind', kind, 'guard', guard, 'title', title, 'number', number, 'revision', revision, 'project_id', project_id, 'project_name', project_name, \
     'party', party, 'amount', amount, 'due_on', due_on, 'status', status, 'rev', rev, 'share_on', share_on, 'seen_count', seen_count, 'seen_at', seen_at, \
     'by_name', d.by_name, 'mine', created_by = $1, 'updated_by', updated_by, 'created_at', created_at, 'updated_at', updated_at, 'deleted_at', deleted_at)";
/// $1 the user, $2 admin, $3 sees prices.
const MAY: &str = "($2 OR guard = 'open' OR (guard = 'money' AND $3) OR (guard = 'people' AND created_by = $1))";

#[derive(sqlx::FromRow)]
pub struct Paper {
    pub kind: String,
    pub guard: String,
    pub number: Option<String>,
    pub status: String,
    pub data: Value,
    pub share_on: bool,
    pub created_by: Uuid,
    pub deleted_at: Option<DateTime<Utc>>,
}

pub async fn load(s: &App, u: &AuthUser, id: Uuid) -> ApiResult<Paper> {
    let p: Paper = sqlx::query_as("SELECT kind, guard, number, status, data, share_on, created_by, deleted_at FROM doc_documents WHERE id = $1").bind(id).fetch_one(&s.db).await.map_err(wrong)?;
    if rules::may_read(u, &p.guard, p.created_by) { Ok(p) } else { Err(ApiError::forbidden()) }
}

/// For a change: allowed to write, and not in the bin.
async fn to_change(s: &App, u: &AuthUser, id: Uuid) -> ApiResult<Paper> {
    u.require(Do::Documents)?;
    let p = load(s, u, id).await?;
    if p.deleted_at.is_some() { Err(conflict("This document is in the bin. Take it out first.")) } else { Ok(p) }
}

#[derive(Deserialize)]
pub struct Which {
    project: Option<Uuid>,
    #[serde(default)]
    bin: bool,
}

pub async fn all(State(s): State<App>, u: AuthUser, Query(w): Query<Which>) -> ApiResult<Json<Vec<Value>>> {
    let sql = format!("SELECT {HEAD} || jsonb_build_object('preview', preview) FROM doc_documents d WHERE {MAY} AND (deleted_at IS NOT NULL) = $4 AND ($5::uuid IS NULL OR project_id = $5) ORDER BY updated_at DESC LIMIT 400");
    let rows = sqlx::query_scalar(sqlx::AssertSqlSafe(sql)).bind(u.id).bind(u.role == Role::Admin).bind(u.role.may(Do::SeeCost)).bind(w.bin).bind(w.project).fetch_all(&s.db).await.map_err(wrong)?;
    Ok(Json(rows))
}

async fn head(s: &App, u: &AuthUser, id: Uuid) -> ApiResult<Value> {
    let sql = format!(
        "SELECT {HEAD} || jsonb_build_object('data', data, 'share_key', CASE WHEN $2 THEN share_key END, 'share_phone', CASE WHEN $2 THEN share_phone END, \
           'signs', COALESCE((SELECT jsonb_agg(jsonb_build_object('slot', slot, 'name', name, 'image', image, 'how', how, 'code_ok', code_ok, 'print', print, 'at', at) ORDER BY at) FROM doc_signs WHERE document_id = d.id), '[]'), \
           'events', COALESCE((SELECT jsonb_agg(jsonb_build_object('what', what, 'note', note, 'by_name', by_name, 'at', at) ORDER BY id DESC) FROM (SELECT * FROM doc_events WHERE document_id = d.id ORDER BY id DESC LIMIT 60) e), '[]')) \
         FROM doc_documents d WHERE id = $3"
    );
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql)).bind(u.id).bind(u.role.may(Do::Documents)).bind(id).fetch_one(&s.db).await.map_err(wrong)
}

pub async fn read(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    load(&s, &u, id).await?;
    Ok(Json(head(&s, &u, id).await?))
}

#[derive(Deserialize)]
pub struct Draft {
    kind: String,
    title: String,
    project_id: Option<Uuid>,
    #[serde(default)]
    project_name: String,
    #[serde(default)]
    party: String,
    amount: Option<Decimal>,
    due_on: Option<NaiveDate>,
    data: Value,
    /// The version this change was made on; not needed for a new paper.
    #[serde(default)]
    rev: i32,
}

impl Draft {
    fn check(&mut self, u: &AuthUser) -> ApiResult<&'static str> {
        self.title = needed(&self.title, "the name of the document", 200)?;
        self.project_name = text(&self.project_name, "the project", 200)?;
        self.party = text(&self.party, "the name", 200)?;
        self.amount = self.amount.map(|a| a.round_dp(2)).filter(|a| a.abs() < Decimal::from(10_000_000_000_000i64));
        check_data(&self.data)?;
        let guard = rules::guard(rules::kind(&self.kind)?.2, self.amount.is_some());
        if guard == "money" { u.require(Do::SeeCost)? }
        Ok(guard)
    }
}

pub async fn create(State(s): State<App>, u: AuthUser, Json(mut d): Json<Draft>) -> ApiResult<(StatusCode, Json<Value>)> {
    u.require(Do::Documents)?;
    let guard = d.check(&u)?;
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO doc_documents (id, kind, guard, title, project_id, project_name, party, amount, due_on, data, preview, created_by, by_name, updated_by) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $13)",
    )
    .bind(id).bind(&d.kind).bind(guard).bind(&d.title).bind(d.project_id).bind(&d.project_name).bind(&d.party).bind(d.amount).bind(d.due_on)
    .bind(&d.data).bind(rules::preview(&d.data)).bind(u.id).bind(&u.name)
    .execute(&s.db).await.map_err(wrong)?;
    event(&s.db, id, "made", "", &u.name).await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))))
}

pub async fn save(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(mut d): Json<Draft>) -> ApiResult<Json<Value>> {
    let old = to_change(&s, &u, id).await?;
    if old.status != "draft" {
        return Err(conflict(if old.status == "review" { "This document waits for approval. Take it back to change it." } else { "This document is finished. Open it again to change it." }));
    }
    let guard = d.check(&u)?;
    let mut tx = s.db.begin().await.map_err(wrong)?;
    // the state before this change, at most every ten minutes
    sqlx::query(
        "INSERT INTO doc_versions (id, document_id, title, data, by_name) SELECT $2, id, title, data, updated_by FROM doc_documents d \
         WHERE id = $1 AND rev = $3 AND data IS DISTINCT FROM $4 AND NOT EXISTS (SELECT 1 FROM doc_versions v WHERE v.document_id = d.id AND v.created_at > now() - interval '10 minutes')",
    )
    .bind(id).bind(Uuid::new_v4()).bind(d.rev).bind(&d.data).execute(&mut *tx).await.map_err(wrong)?;
    let rev: Option<i32> = sqlx::query_scalar(
        "UPDATE doc_documents SET kind = $3, guard = $4, title = $5, project_id = $6, project_name = $7, party = $8, amount = $9, due_on = $10, data = $11, preview = $12, updated_by = $13, updated_at = now(), rev = rev + 1 \
         WHERE id = $1 AND rev = $2 AND status = 'draft' RETURNING rev",
    )
    .bind(id).bind(d.rev).bind(&d.kind).bind(guard).bind(&d.title).bind(d.project_id).bind(&d.project_name).bind(&d.party).bind(d.amount).bind(d.due_on)
    .bind(&d.data).bind(rules::preview(&d.data)).bind(&u.name)
    .fetch_optional(&mut *tx).await.map_err(wrong)?;
    let Some(rev) = rev else {
        let by: String = sqlx::query_scalar("SELECT updated_by FROM doc_documents WHERE id = $1").bind(id).fetch_one(&s.db).await.map_err(wrong)?;
        return Err(ApiError::new(StatusCode::CONFLICT, "changed", format!("{by} changed this document in the meantime.")).with_details(json!({ "by": by })));
    };
    sqlx::query("DELETE FROM doc_versions WHERE document_id = $1 AND name = '' AND id NOT IN (SELECT id FROM doc_versions WHERE document_id = $1 AND name = '' ORDER BY created_at DESC LIMIT 40)").bind(id).execute(&mut *tx).await.map_err(wrong)?;
    tx.commit().await.map_err(wrong)?;
    Ok(Json(json!({ "rev": rev })))
}

pub async fn remove(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require(Do::Documents)?;
    let p = load(&s, &u, id).await?;
    if p.deleted_at.is_some() {
        // out of the bin for good: only what never left the office
        if p.number.is_some() {
            return Err(conflict("A document that had a number stays in the bin, so no number is missing without a reason."));
        }
        if p.created_by != u.id { u.require_admin()? }
        sqlx::query("DELETE FROM doc_documents WHERE id = $1").bind(id).execute(&s.db).await.map_err(wrong)?;
        return Ok(StatusCode::NO_CONTENT);
    }
    if p.number.is_some() && matches!(p.kind.as_str(), "invoice" | "credit_note" | "receipt") && p.status != "cancelled" {
        return Err(conflict("This paper has a number that tax records count on. Cancel it instead."));
    }
    sqlx::query("UPDATE doc_documents SET deleted_at = now(), share_on = FALSE WHERE id = $1").bind(id).execute(&s.db).await.map_err(wrong)?;
    event(&s.db, id, "deleted", "", &u.name).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn restore(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require(Do::Documents)?;
    load(&s, &u, id).await?;
    sqlx::query("UPDATE doc_documents SET deleted_at = NULL WHERE id = $1").bind(id).execute(&s.db).await.map_err(wrong)?;
    event(&s.db, id, "restored", "", &u.name).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn versions(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Vec<Value>>> {
    load(&s, &u, id).await?;
    let rows = sqlx::query_scalar("SELECT jsonb_build_object('id', id, 'name', name, 'title', title, 'by_name', by_name, 'created_at', created_at) FROM doc_versions WHERE document_id = $1 ORDER BY created_at DESC").bind(id).fetch_all(&s.db).await.map_err(wrong)?;
    Ok(Json(rows))
}

pub async fn version(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (doc, data): (Uuid, Value) = sqlx::query_as("SELECT document_id, data FROM doc_versions WHERE id = $1").bind(id).fetch_one(&s.db).await.map_err(wrong)?;
    load(&s, &u, doc).await?;
    Ok(Json(data))
}

#[derive(Deserialize)]
pub struct Name {
    name: String,
}

async fn snapshot(db: impl sqlx::PgExecutor<'_>, id: Uuid, name: &str, by: &str) -> ApiResult<()> {
    sqlx::query("INSERT INTO doc_versions (id, document_id, name, title, data, by_name) SELECT $2, id, $3, title, data, $4 FROM doc_documents WHERE id = $1").bind(id).bind(Uuid::new_v4()).bind(name).bind(by).execute(db).await.map_err(wrong)?;
    Ok(())
}

pub async fn keep_version(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Name>) -> ApiResult<StatusCode> {
    to_change(&s, &u, id).await?;
    snapshot(&s.db, id, &needed(&b.name, "a name for this version", 100)?, &u.name).await?;
    Ok(StatusCode::CREATED)
}

#[derive(Deserialize, Default)]
pub struct Step {
    #[serde(default)]
    note: String,
}

pub async fn step(State(s): State<App>, u: AuthUser, Path((id, step)): Path<(Uuid, String)>, Json(b): Json<Step>) -> ApiResult<Json<Value>> {
    let p = to_change(&s, &u, id).await?;
    let note = text(&b.note, "the note", 1000)?;
    let c = company::load(&s.db).await?;
    let admin = u.role == Role::Admin;
    let must_ask = c["approval"] == true && p.guard != "open" && !admin;
    let (to, what) = match (step.as_str(), p.status.as_str()) {
        ("ask", "draft") => ("review", "asked"),
        ("back", "review") if admin || p.created_by == u.id => ("draft", "sent_back"),
        ("finish", "draft") if must_ask => return Err(ApiError::new(StatusCode::FORBIDDEN, "ask_first", "In your company an administrator approves this paper first.")),
        ("finish", "draft") => ("final", "finished"),
        ("approve", "review") if admin => ("final", "approved"),
        ("sent", "final") => ("sent", "sent"),
        ("reopen", "final" | "sent" | "declined") => {
            let signed: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM doc_signs WHERE document_id = $1 AND how = 'link')").bind(id).fetch_one(&s.db).await.map_err(wrong)?;
            if signed {
                return Err(conflict("The other side has signed this paper, so it stays as it is. Make a copy and change that."));
            }
            ("draft", "reopened")
        }
        ("cancel", "final" | "sent" | "declined" | "signed") => ("cancelled", "cancelled"),
        ("approve" | "back", "review") => return Err(ApiError::forbidden()),
        _ => return Err(conflict("The document has moved on in the meantime. Load the page again.")),
    };
    let mut tx = s.db.begin().await.map_err(wrong)?;
    let moved = sqlx::query("UPDATE doc_documents SET status = $3, updated_at = now(), updated_by = $4 WHERE id = $1 AND status = $2").bind(id).bind(&p.status).bind(to).bind(&u.name).execute(&mut *tx).await.map_err(wrong)?;
    if moved.rows_affected() == 0 {
        return Err(conflict("Someone else changed this at the same moment. Try again."));
    }
    if to == "final" {
        if p.number.is_none() {
            // in the same transaction: a number is used once or not at all
            let k = rules::kind(&p.kind)?;
            let own = c["numbers"][k.0].as_str().filter(|x| !x.is_empty()).map(str::to_string).unwrap_or_else(|| format!("{}/{{YEAR}}/{{N}}", k.1));
            let on = rules::today();
            let year = rules::year(on);
            let key = format!("{}|{}|{}", k.0, if own.contains("{YEAR}") { year.as_str() } else { "" }, if own.contains("{MONTH}") { on.month().to_string() } else { String::new() });
            let start = c["starts"][k.0].as_i64().unwrap_or(1).clamp(1, 9_000_000) as i32;
            loop {
                let n: i32 = sqlx::query_scalar("INSERT INTO doc_series (key, last) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET last = GREATEST(doc_series.last + 1, $2) RETURNING last").bind(&key).bind(start).fetch_one(&mut *tx).await.map_err(wrong)?;
                let number = rules::number(&own, &year, on.month(), n);
                // two kinds may share a pattern: go on to the next free number
                let free: bool = sqlx::query_scalar("SELECT NOT EXISTS (SELECT 1 FROM doc_documents WHERE number = $1)").bind(&number).fetch_one(&mut *tx).await.map_err(wrong)?;
                if free {
                    sqlx::query("UPDATE doc_documents SET number = $2 WHERE id = $1").bind(id).bind(&number).execute(&mut *tx).await.map_err(wrong)?;
                    break;
                }
            }
        }
        // the number and its date are printed on the paper
        sqlx::query("UPDATE doc_documents SET data = jsonb_set(data, '{fields}', (data->'fields') || jsonb_build_object('doc.number', number || CASE WHEN revision > 0 THEN ' R' || revision ELSE '' END)), preview = jsonb_set(preview, '{fields}', (preview->'fields') || jsonb_build_object('doc.number', number || CASE WHEN revision > 0 THEN ' R' || revision ELSE '' END)) WHERE id = $1").bind(id).execute(&mut *tx).await.map_err(wrong)?;
        snapshot(&mut *tx, id, "Finished", &u.name).await?;
    }
    if step == "reopen" {
        sqlx::query("UPDATE doc_documents SET revision = revision + 1, share_on = FALSE WHERE id = $1").bind(id).execute(&mut *tx).await.map_err(wrong)?;
        sqlx::query("DELETE FROM doc_signs WHERE document_id = $1").bind(id).execute(&mut *tx).await.map_err(wrong)?;
    }
    if step == "cancel" {
        sqlx::query("UPDATE doc_documents SET share_on = FALSE WHERE id = $1").bind(id).execute(&mut *tx).await.map_err(wrong)?;
    }
    event(&mut *tx, id, what, &note, &u.name).await?;
    tx.commit().await.map_err(wrong)?;
    Ok(Json(head(&s, &u, id).await?))
}

#[derive(Deserialize)]
pub struct Share {
    on: bool,
    #[serde(default)]
    phone: String,
    #[serde(default)]
    new_link: bool,
}

pub async fn share(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Share>) -> ApiResult<Json<Value>> {
    let p = to_change(&s, &u, id).await?;
    if b.on && !matches!(p.status.as_str(), "final" | "sent" | "signed") {
        return Err(conflict("Finish the document first, then send it."));
    }
    let phone = text(&b.phone, "the phone number", 20)?;
    if !phone.is_empty() && rules::code(&phone).is_none() {
        return Err(ApiError::validation("The phone number needs at least 8 digits."));
    }
    let key = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    sqlx::query("UPDATE doc_documents SET share_on = $2, share_phone = $3, share_key = CASE WHEN share_key IS NULL OR $4 THEN $5 ELSE share_key END, wrong_codes = 0, locked_until = NULL, status = CASE WHEN $2 AND status = 'final' THEN 'sent' ELSE status END WHERE id = $1")
        .bind(id).bind(b.on).bind(&phone).bind(b.new_link).bind(&key).execute(&s.db).await.map_err(wrong)?;
    if b.on != p.share_on || b.new_link {
        event(&s.db, id, if b.on { "link_on" } else { "link_off" }, "", &u.name).await?;
    }
    Ok(Json(head(&s, &u, id).await?))
}

#[derive(Deserialize)]
pub struct Sign {
    pub slot: String,
    pub name: String,
    pub image: String,
    #[serde(default)]
    pub code: String,
}

/// Put a signature down and see whether the paper is complete. The caller has
/// checked who signs.
pub async fn put_sign(s: &App, id: Uuid, b: &Sign, how: &str, code_ok: bool) -> ApiResult<()> {
    let name = needed(&b.name, "the name of the person who signs", 120)?;
    rules::check_signature(&b.image)?;
    let mut tx = s.db.begin().await.map_err(wrong)?;
    // the row is held so that two last signatures at once still complete the paper
    let (data, status): (Value, String) = sqlx::query_as("SELECT data, status FROM doc_documents WHERE id = $1 FOR UPDATE").bind(id).fetch_one(&mut *tx).await.map_err(wrong)?;
    if !matches!(status.as_str(), "final" | "sent") {
        return Err(conflict("This document cannot be signed now."));
    }
    let done = sqlx::query("INSERT INTO doc_signs (document_id, slot, name, image, how, code_ok, print) VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT DO NOTHING")
        .bind(id).bind(&b.slot).bind(&name).bind(&b.image).bind(how).bind(code_ok).bind(rules::fingerprint(&data)).execute(&mut *tx).await.map_err(wrong)?;
    if done.rows_affected() == 0 {
        return Err(conflict("This place is signed already."));
    }
    let signed: Vec<String> = sqlx::query_scalar("SELECT slot FROM doc_signs WHERE document_id = $1").bind(id).fetch_all(&mut *tx).await.map_err(wrong)?;
    let complete = slots(&data).iter().filter(|x| x.1 != "witness").all(|x| signed.contains(&x.0));
    if complete {
        sqlx::query("UPDATE doc_documents SET status = 'signed', updated_at = now() WHERE id = $1").bind(id).execute(&mut *tx).await.map_err(wrong)?;
    }
    event(&mut *tx, id, if complete { "signed_all" } else { "signed" }, "", &name).await?;
    tx.commit().await.map_err(wrong)
}

pub async fn sign(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Sign>) -> ApiResult<Json<Value>> {
    let p = to_change(&s, &u, id).await?;
    let slot = slots(&p.data).into_iter().find(|x| x.0 == b.slot).ok_or_else(|| ApiError::validation("This place to sign is not on the paper."))?;
    if slot.1 != "company" {
        return Err(ApiError::validation("The other side signs with the link, or on paper."));
    }
    put_sign(&s, id, &b, "office", false).await?;
    Ok(Json(head(&s, &u, id).await?))
}

/// Take back an own signature, as long as the other side has not signed.
pub async fn unsign(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    to_change(&s, &u, id).await?;
    let done = sqlx::query("DELETE FROM doc_signs WHERE document_id = $1 AND how = 'office' AND NOT EXISTS (SELECT 1 FROM doc_signs WHERE document_id = $1 AND how = 'link')").bind(id).execute(&s.db).await.map_err(wrong)?;
    if done.rows_affected() == 0 {
        return Err(conflict("The other side has signed already."));
    }
    sqlx::query("UPDATE doc_documents SET status = CASE WHEN share_on THEN 'sent' ELSE 'final' END WHERE id = $1 AND status = 'signed'").bind(id).execute(&s.db).await.map_err(wrong)?;
    event(&s.db, id, "unsigned", "", &u.name).await?;
    Ok(Json(head(&s, &u, id).await?))
}
