//! What the customer pays: the payment plan, money received and extra work.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser, Do};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::rules::{self, Line, money, needed, text, today};
use crate::{App, conflict, note, on_site, rows, wrong};

/// The plan with what has come in. Shared with the customer's page.
pub async fn standing(db: &PgPool, project: Uuid) -> ApiResult<Value> {
    sqlx::query_scalar(
        "WITH p AS (SELECT p.*, COALESCE((SELECT sum(amount) FROM wrk_receipts WHERE payment_id = p.id), 0) AS received, st.name AS stage \
              FROM wrk_payments p LEFT JOIN wrk_stages st ON st.id = p.stage_id WHERE p.project_id = $1), \
         q AS (SELECT *, CASE WHEN amount < 0 THEN 'credit' WHEN received >= amount THEN 'paid' WHEN due_on < $2 THEN 'late' WHEN asked_on IS NOT NULL OR due_on <= $2 THEN 'due' ELSE 'later' END AS state FROM p) \
         SELECT jsonb_build_object( \
           'total', (SELECT COALESCE(sum(amount), 0) FROM q), 'received', (SELECT COALESCE(sum(received), 0) FROM q), \
           'due', (SELECT GREATEST(0, COALESCE(sum(CASE WHEN state = 'credit' THEN amount WHEN state IN ('due', 'late') THEN amount - received ELSE 0 END), 0)) FROM q), \
           'payments', (SELECT COALESCE(jsonb_agg(to_jsonb(q) - 'project_id' - 'created_at' ORDER BY position, created_at), '[]') FROM q), \
           'receipts', (SELECT COALESCE(jsonb_agg(to_jsonb(r) || jsonb_build_object('title', p.title) ORDER BY r.paid_on DESC, r.created_at DESC), '[]') FROM wrk_receipts r JOIN p ON p.id = r.payment_id))",
    )
    .bind(project)
    .bind(today())
    .fetch_one(db)
    .await
    .map_err(wrong)
}

pub async fn payments(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    u.require(Do::SeeCost)?;
    Ok(Json(standing(&s.db, id).await?))
}

#[derive(Deserialize)]
pub struct Part {
    title: String,
    percent: Decimal,
    stage_id: Option<Uuid>,
}

#[derive(Deserialize)]
pub struct Plan {
    total: Decimal,
    parts: Vec<Part>,
}

/// Lay out the agreed price over the stages. Replaces a plan nobody has paid
/// on yet; extra work stays.
pub async fn plan(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Plan>) -> ApiResult<StatusCode> {
    u.require(Do::Payments)?;
    on_site(&s, id).await?;
    let total = money(b.total, "The price")?;
    if total <= Decimal::ZERO || b.parts.len() > 60 {
        return Err(ApiError::validation("Enter the agreed price."));
    }
    let sums = rules::split(total, &b.parts.iter().map(|p| p.percent).collect::<Vec<_>>())?;
    let mut tx = s.db.begin().await.map_err(wrong)?;
    let paid: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM wrk_receipts r JOIN wrk_payments p ON p.id = r.payment_id WHERE p.project_id = $1 AND p.change_id IS NULL)")
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .map_err(wrong)?;
    if paid {
        return Err(conflict("Money has already come in on this plan. Change single payments instead."));
    }
    sqlx::query("DELETE FROM wrk_payments WHERE project_id = $1 AND change_id IS NULL").bind(id).execute(&mut *tx).await.map_err(wrong)?;
    // extra work comes after the plan
    sqlx::query("UPDATE wrk_payments SET position = position + 1000 WHERE project_id = $1 AND position < 1000").bind(id).execute(&mut *tx).await.map_err(wrong)?;
    for (i, (p, amount)) in b.parts.iter().zip(sums).enumerate() {
        insert(&mut tx, id, i as i32, &needed(&p.title, "the name of the payment", 150)?, amount, p.stage_id, None, None).await?;
    }
    tx.commit().await.map_err(wrong)?;
    note(&s, &u, "plan", "payments", id, json!({ "total": total })).await;
    Ok(StatusCode::NO_CONTENT)
}

/// A payment for a stage that is already finished is due from the start.
#[allow(clippy::too_many_arguments)]
async fn insert(tx: &mut Transaction<'_, Postgres>, project: Uuid, position: i32, title: &str, amount: Decimal, stage: Option<Uuid>, change: Option<Uuid>, due_on: Option<NaiveDate>) -> ApiResult<()> {
    sqlx::query(
        "INSERT INTO wrk_payments (id, project_id, position, title, amount, stage_id, change_id, due_on, asked_on) \
         SELECT $1, $2, $3, $4, $5, st.id, $7, $8, CASE WHEN st.done_on IS NOT NULL THEN $9::date END FROM (SELECT 1) x LEFT JOIN wrk_stages st ON st.id = $6 AND st.project_id = $2",
    )
    .bind(Uuid::new_v4())
    .bind(project)
    .bind(position)
    .bind(title)
    .bind(amount)
    .bind(stage)
    .bind(change)
    .bind(due_on)
    .bind(today())
    .execute(&mut **tx)
    .await
    .map_err(wrong)?;
    Ok(())
}

async fn next_place(tx: &mut Transaction<'_, Postgres>, project: Uuid) -> ApiResult<i32> {
    sqlx::query_scalar("SELECT COALESCE(max(position), -1) + 1 FROM wrk_payments WHERE project_id = $1").bind(project).fetch_one(&mut **tx).await.map_err(wrong)
}

#[derive(Deserialize)]
pub struct Payment {
    title: String,
    amount: Decimal,
    stage_id: Option<Uuid>,
    due_on: Option<NaiveDate>,
    /// Ask for it now, whatever the stage or date.
    #[serde(default)]
    ask: bool,
}

pub async fn add_payment(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Payment>) -> ApiResult<StatusCode> {
    u.require(Do::Payments)?;
    on_site(&s, id).await?;
    let amount = money(b.amount, "The amount")?;
    if amount.is_zero() {
        return Err(ApiError::validation("Enter an amount."));
    }
    let mut tx = s.db.begin().await.map_err(wrong)?;
    let at = next_place(&mut tx, id).await?;
    insert(&mut tx, id, at, &needed(&b.title, "the name of the payment", 150)?, amount, b.stage_id, None, b.due_on).await?;
    tx.commit().await.map_err(wrong)?;
    Ok(StatusCode::CREATED)
}

pub async fn change_payment(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Payment>) -> ApiResult<StatusCode> {
    u.require(Do::Payments)?;
    let amount = money(b.amount, "The amount")?;
    let mut tx = s.db.begin().await.map_err(wrong)?;
    let (old, change): (Decimal, Option<Uuid>) = sqlx::query_as("SELECT amount, change_id FROM wrk_payments WHERE id = $1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await.map_err(wrong)?.ok_or_else(|| ApiError::not_found("payment"))?;
    let received: Decimal = sqlx::query_scalar("SELECT COALESCE(sum(amount), 0) FROM wrk_receipts WHERE payment_id = $1").bind(id).fetch_one(&mut *tx).await.map_err(wrong)?;
    if change.is_some() && amount != old {
        return Err(conflict("The customer approved this amount. Make a new extra work entry for a different one."));
    }
    if amount.is_zero() || (received > Decimal::ZERO && amount < received) {
        return Err(ApiError::validation("The amount cannot be less than what has been received."));
    }
    sqlx::query(
        "UPDATE wrk_payments p SET title = $2, amount = $3, stage_id = (SELECT id FROM wrk_stages WHERE id = $4 AND project_id = p.project_id), due_on = $5, \
         asked_on = CASE WHEN $6 THEN COALESCE(asked_on, $7) WHEN EXISTS (SELECT 1 FROM wrk_stages WHERE id = $4 AND done_on IS NOT NULL) THEN COALESCE(asked_on, $7) END WHERE id = $1",
    )
    .bind(id)
    .bind(needed(&b.title, "the name of the payment", 150)?)
    .bind(amount)
    .bind(b.stage_id)
    .bind(b.due_on)
    .bind(b.ask)
    .bind(today())
    .execute(&mut *tx)
    .await
    .map_err(wrong)?;
    tx.commit().await.map_err(wrong)?;
    note(&s, &u, "update", "payment", id, json!({ "from": old, "to": amount })).await;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn delete_payment(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require(Do::Payments)?;
    let r = sqlx::query("DELETE FROM wrk_payments p WHERE id = $1 AND change_id IS NULL AND NOT EXISTS (SELECT 1 FROM wrk_receipts WHERE payment_id = p.id)").bind(id).execute(&s.db).await.map_err(wrong)?;
    if r.rows_affected() == 0 {
        return Err(conflict("A payment with money received, or for approved extra work, cannot be deleted."));
    }
    note(&s, &u, "delete", "payment", id, Value::Null).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Receipt {
    /// Leave out to fill the open payments from the top.
    payment_id: Option<Uuid>,
    amount: Decimal,
    paid_on: NaiveDate,
    method: String,
    #[serde(default)]
    reference: String,
}

pub async fn receive(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Receipt>) -> ApiResult<StatusCode> {
    u.require(Do::Payments)?;
    let amount = money(b.amount, "The amount")?;
    if amount <= Decimal::ZERO {
        return Err(ApiError::validation("Enter the amount received."));
    }
    if b.paid_on > today() {
        return Err(ApiError::validation("The date is in the future."));
    }
    let method = needed(&b.method, "how it was paid", 40)?;
    let reference = text(&b.reference, "The reference", 100)?;
    let mut tx = s.db.begin().await.map_err(wrong)?;
    // two people entering money at once must not fill the same payment twice
    let open: Vec<(Uuid, Decimal)> = sqlx::query_as("SELECT id, amount FROM wrk_payments WHERE project_id = $1 AND amount > 0 AND ($2::uuid IS NULL OR id = $2) ORDER BY position, created_at FOR UPDATE")
        .bind(id)
        .bind(b.payment_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(wrong)?;
    let mut left = Vec::with_capacity(open.len());
    for (p, full) in &open {
        let got: Decimal = sqlx::query_scalar("SELECT COALESCE(sum(amount), 0) FROM wrk_receipts WHERE payment_id = $1").bind(p).fetch_one(&mut *tx).await.map_err(wrong)?;
        left.push(*full - got);
    }
    let parts = rules::share(amount, &left).ok_or_else(|| ApiError::validation(format!("Only ₹{} is still open here.", left.iter().sum::<Decimal>())))?;
    for ((p, _), part) in open.iter().zip(parts).filter(|(_, part)| *part > Decimal::ZERO) {
        sqlx::query("INSERT INTO wrk_receipts (id, payment_id, amount, paid_on, method, reference, by_name) VALUES ($1, $2, $3, $4, $5, $6, $7)")
            .bind(Uuid::new_v4())
            .bind(p)
            .bind(part)
            .bind(b.paid_on)
            .bind(&method)
            .bind(&reference)
            .bind(&u.name)
            .execute(&mut *tx)
            .await
            .map_err(wrong)?;
    }
    tx.commit().await.map_err(wrong)?;
    note(&s, &u, "receive", "payments", id, json!({ "amount": amount, "method": method, "reference": reference })).await;
    Ok(StatusCode::CREATED)
}

pub async fn delete_receipt(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require(Do::Payments)?;
    let gone: Option<Value> = sqlx::query_scalar("DELETE FROM wrk_receipts r WHERE id = $1 RETURNING to_jsonb(r)").bind(id).fetch_optional(&s.db).await.map_err(wrong)?;
    note(&s, &u, "delete", "receipt", id, gone.ok_or_else(|| ApiError::not_found("receipt"))?).await;
    Ok(StatusCode::NO_CONTENT)
}

// ── extra work ──

pub async fn changes(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Vec<Value>>> {
    let mut list = rows(&s.db, "SELECT to_jsonb(t) FROM wrk_changes t WHERE project_id = $1 ORDER BY number DESC", id).await?;
    if !u.role.may(Do::SeeCost) {
        // the site needs to know what is approved, not the price
        for c in &mut list {
            for k in ["amount", "total", "gst_pct"] {
                c[k] = Value::Null;
            }
            for l in c["items"].as_array_mut().into_iter().flatten() {
                (l["rate"], l["amount"]) = (Value::Null, Value::Null);
            }
        }
    }
    Ok(Json(list))
}

#[derive(Deserialize)]
pub struct Change {
    title: String,
    #[serde(default)]
    reason: String,
    items: Vec<Line>,
    #[serde(default)]
    gst_pct: Decimal,
    #[serde(default)]
    extra_days: i32,
}

struct Checked {
    title: String,
    reason: String,
    items: Value,
    amount: Decimal,
    gst_pct: Decimal,
    total: Decimal,
    days: i32,
}

impl Change {
    fn check(self) -> ApiResult<Checked> {
        let p = rules::price(self.items, self.gst_pct)?;
        if !(-3650..=3650).contains(&self.extra_days) {
            return Err(ApiError::validation("Check the number of days."));
        }
        Ok(Checked {
            title: needed(&self.title, "what changes", 200)?,
            reason: text(&self.reason, "The reason", 1000)?,
            items: serde_json::to_value(&p.lines).map_err(ApiError::internal)?,
            amount: p.amount,
            gst_pct: self.gst_pct.round_dp(2),
            total: p.total,
            days: self.extra_days,
        })
    }
}

pub async fn add_change(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Change>) -> ApiResult<Json<Value>> {
    u.require(Do::Changes)?;
    on_site(&s, id).await?;
    let c = b.check()?;
    let new = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO wrk_changes (id, project_id, number, title, reason, items, amount, gst_pct, total, extra_days, by_name) \
         VALUES ($1, $2, (SELECT COALESCE(max(number), 0) + 1 FROM wrk_changes WHERE project_id = $2), $3, $4, $5, $6, $7, $8, $9, $10)",
    )
    .bind(new)
    .bind(id)
    .bind(c.title)
    .bind(c.reason)
    .bind(c.items)
    .bind(c.amount)
    .bind(c.gst_pct)
    .bind(c.total)
    .bind(c.days)
    .bind(&u.name)
    .execute(&s.db)
    .await
    .map_err(wrong)?;
    note(&s, &u, "create", "change", new, json!({ "project_id": id, "total": c.total })).await;
    Ok(Json(json!({ "id": new })))
}

/// Only before it is sent. What the customer has in front of them never changes.
pub async fn edit_change(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Change>) -> ApiResult<StatusCode> {
    u.require(Do::Changes)?;
    let c = b.check()?;
    let r = sqlx::query("UPDATE wrk_changes SET title = $2, reason = $3, items = $4, amount = $5, gst_pct = $6, total = $7, extra_days = $8 WHERE id = $1 AND status = 'draft'")
        .bind(id)
        .bind(c.title)
        .bind(c.reason)
        .bind(c.items)
        .bind(c.amount)
        .bind(c.gst_pct)
        .bind(c.total)
        .bind(c.days)
        .execute(&s.db)
        .await
        .map_err(wrong)?;
    if r.rows_affected() == 0 { Err(conflict("Only a draft can be changed. Take it back first.")) } else { Ok(StatusCode::NO_CONTENT) }
}

pub async fn delete_change(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require(Do::Changes)?;
    let r = sqlx::query("DELETE FROM wrk_changes WHERE id = $1 AND status IN ('draft', 'declined')").bind(id).execute(&s.db).await.map_err(wrong)?;
    if r.rows_affected() == 0 {
        return Err(conflict("Only a draft or a declined entry can be deleted."));
    }
    note(&s, &u, "delete", "change", id, Value::Null).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, Default)]
pub struct Step {
    #[serde(default)]
    by: String,
    #[serde(default)]
    how: String,
    #[serde(default)]
    note: String,
}

/// The way of a change: draft → sent → approved → started → done. Work cannot
/// start before the customer has said yes.
pub async fn step_change(State(s): State<App>, u: AuthUser, Path((id, step)): Path<(Uuid, String)>, Json(b): Json<Step>) -> ApiResult<StatusCode> {
    match step.as_str() {
        "start" | "done" => {
            if !u.role.may(Do::Site) {
                u.require(Do::Changes)?;
            }
        }
        _ => u.require(Do::Changes)?,
    }
    let db = &s.db;
    let to = |from: &'static [&'static str], sql: &'static str| async move {
        let r = sqlx::query(sql).bind(id).bind(from).execute(db).await.map_err(wrong)?;
        if r.rows_affected() == 0 { Err(conflict("This step is not possible now. Reload the page to see where it stands.")) } else { Ok(()) }
    };
    match step.as_str() {
        "send" => {
            to(&["draft"], "UPDATE wrk_changes SET status = 'sent', sent_at = now() WHERE id = $1 AND status = ANY($2) AND jsonb_array_length(items) > 0").await?;
            // the customer finds it on the page, so the page has to be open
            sqlx::query("UPDATE wrk_sites SET link_on = TRUE WHERE project_id = (SELECT project_id FROM wrk_changes WHERE id = $1)").bind(id).execute(db).await.map_err(wrong)?;
        }
        "back" => to(&["sent", "declined"], "UPDATE wrk_changes SET status = 'draft', sent_at = NULL, answered_at = NULL, answered_by = NULL, answered_how = NULL, recorded_by = NULL, answer_note = '' WHERE id = $1 AND status = ANY($2)").await?,
        "start" => to(&["approved"], "UPDATE wrk_changes SET status = 'started' WHERE id = $1 AND status = ANY($2)").await?,
        "done" => {
            to(&["approved", "started"], "UPDATE wrk_changes SET status = 'done' WHERE id = $1 AND status = ANY($2)").await?;
            sqlx::query("UPDATE wrk_payments SET asked_on = COALESCE(asked_on, $2) WHERE change_id = $1").bind(id).bind(today()).execute(db).await.map_err(wrong)?;
        }
        "approve" | "decline" => {
            let by = needed(&b.by, "who gave the answer", 120)?;
            if !["phone", "paper", "whatsapp"].contains(&b.how.as_str()) {
                return Err(ApiError::validation("Say how the customer answered."));
            }
            settle(&s.db, id, step == "approve", &by, &b.how, Some(&u.name), &text(&b.note, "The note", 1000)?).await?;
        }
        _ => return Err(ApiError::not_found("step")),
    }
    note(&s, &u, &step, "change", id, json!({ "by": b.by, "how": b.how })).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Write down the customer's answer once. A yes adds the amount to the payment plan.
pub async fn settle(db: &PgPool, id: Uuid, yes: bool, by: &str, how: &str, recorded_by: Option<&str>, words: &str) -> ApiResult<()> {
    let mut tx = db.begin().await.map_err(wrong)?;
    let row: Option<(Uuid, i32, String, Decimal)> = sqlx::query_as(
        "UPDATE wrk_changes SET status = $2, answered_at = now(), answered_by = $3, answered_how = $4, recorded_by = $5, answer_note = $6 WHERE id = $1 AND status = 'sent' RETURNING project_id, number, title, total",
    )
    .bind(id)
    .bind(if yes { "approved" } else { "declined" })
    .bind(by)
    .bind(how)
    .bind(recorded_by)
    .bind(words)
    .fetch_optional(&mut *tx)
    .await
    .map_err(wrong)?;
    let (project, number, title, total) = row.ok_or_else(|| conflict("This has already been answered or was taken back."))?;
    if yes && !total.is_zero() {
        let at = next_place(&mut tx, project).await?;
        insert(&mut tx, project, at, &format!("Extra work {number}: {title}"), total, None, Some(id), None).await?;
    }
    tx.commit().await.map_err(wrong)
}
