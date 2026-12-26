//! Contractors: work orders, measured work and their bills.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser, Do};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::rules::{self, needed, paise, percent, text, today};
use crate::{App, conflict, note, on_site, wrong};

/// Whoever may not see costs gets the work without its prices.
const PRICES: [&str; 13] = ["rate", "amount", "value", "measured", "billed", "paid", "held", "to_pay", "retention_pct", "tds_pct", "gst_pct", "pan", "gstin"];

fn hide(v: &mut Value) {
    match v {
        Value::Object(o) => {
            for k in PRICES {
                o.remove(k);
            }
            o.values_mut().for_each(hide);
        }
        Value::Array(l) => l.iter_mut().for_each(hide),
        _ => {}
    }
}

fn seen_by(u: &AuthUser, mut v: Value) -> Json<Value> {
    if !u.role.may(Do::SeeCost) {
        if let Some(o) = v.as_object_mut() {
            o.remove("bills");
        }
        hide(&mut v);
    }
    Json(v)
}

fn any(u: &AuthUser, what: &[Do]) -> ApiResult<()> {
    if what.iter().any(|d| u.role.may(*d)) { Ok(()) } else { Err(ApiError::forbidden()) }
}

// ── contractors ──

pub async fn parties(State(s): State<App>, u: AuthUser) -> ApiResult<Json<Value>> {
    let list: Value = sqlx::query_scalar(
        "SELECT COALESCE(jsonb_agg(to_jsonb(p) || jsonb_build_object('orders', (SELECT count(*) FROM wrk_orders WHERE party_id = p.id AND status = 'open')) ORDER BY lower(p.name)), '[]') FROM wrk_parties p",
    )
    .fetch_one(&s.db)
    .await
    .map_err(wrong)?;
    Ok(seen_by(&u, list))
}

#[derive(Deserialize)]
pub struct Party {
    name: String,
    #[serde(default)]
    trade: String,
    #[serde(default)]
    phone: String,
    #[serde(default)]
    pan: String,
    #[serde(default)]
    gstin: String,
}

impl Party {
    fn check(self) -> ApiResult<Self> {
        let pan = text(&self.pan, "The PAN", 10)?.to_uppercase();
        let gstin = text(&self.gstin, "The GSTIN", 15)?.to_uppercase();
        let plain = |v: &str, n: usize| v.is_empty() || (v.len() == n && v.chars().all(|c| c.is_ascii_alphanumeric()));
        if !plain(&pan, 10) {
            return Err(ApiError::validation("A PAN has 10 letters and digits."));
        }
        if !plain(&gstin, 15) {
            return Err(ApiError::validation("A GSTIN has 15 letters and digits."));
        }
        Ok(Party { name: needed(&self.name, "the name", 120)?, trade: text(&self.trade, "The trade", 80)?, phone: text(&self.phone, "The phone number", 30)?, pan, gstin })
    }
}

pub async fn add_party(State(s): State<App>, u: AuthUser, Json(b): Json<Party>) -> ApiResult<Json<Value>> {
    any(&u, &[Do::Orders, Do::PayBills])?;
    let b = b.check()?;
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO wrk_parties (id, name, trade, phone, pan, gstin) VALUES ($1, $2, $3, $4, $5, $6)")
        .bind(id)
        .bind(b.name)
        .bind(b.trade)
        .bind(b.phone)
        .bind(b.pan)
        .bind(b.gstin)
        .execute(&s.db)
        .await
        .map_err(wrong)?;
    Ok(Json(json!({ "id": id })))
}

pub async fn change_party(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Party>) -> ApiResult<StatusCode> {
    any(&u, &[Do::Orders, Do::PayBills])?;
    let b = b.check()?;
    let r = sqlx::query("UPDATE wrk_parties SET name = $2, trade = $3, phone = $4, pan = $5, gstin = $6 WHERE id = $1")
        .bind(id)
        .bind(b.name)
        .bind(b.trade)
        .bind(b.phone)
        .bind(b.pan)
        .bind(b.gstin)
        .execute(&s.db)
        .await
        .map_err(wrong)?;
    if r.rows_affected() == 0 { Err(ApiError::not_found("contractor")) } else { Ok(StatusCode::NO_CONTENT) }
}

// ── work orders ──

/// Orders with their sums. `held` is retention not yet given back.
const ORDERS: &str = "SELECT COALESCE(jsonb_agg(to_jsonb(o) || jsonb_build_object( \
      'party', p.name, 'trade', p.trade, 'phone', p.phone, 'items', (SELECT count(*) FROM wrk_items WHERE order_id = o.id), \
      'value', (SELECT COALESCE(sum(round(qty * rate, 2)), 0) FROM wrk_items WHERE order_id = o.id), \
      'measured', (SELECT COALESCE(sum(round(m.qty * i.rate, 2)), 0) FROM wrk_measures m JOIN wrk_items i ON i.id = m.item_id WHERE i.order_id = o.id), \
      'progress', (SELECT COALESCE(round(100 * sum(LEAST(i.qty, GREATEST(0, (SELECT COALESCE(sum(qty), 0) FROM wrk_measures WHERE item_id = i.id))) * GREATEST(i.rate, 0.01)) / NULLIF(sum(i.qty * GREATEST(i.rate, 0.01)), 0)), 0) FROM wrk_items i WHERE i.order_id = o.id), \
      'unbilled', (SELECT count(*) FROM wrk_measures m JOIN wrk_items i ON i.id = m.item_id WHERE i.order_id = o.id AND m.bill_id IS NULL), \
      'billed', (SELECT COALESCE(sum(gross), 0) FROM wrk_bills WHERE order_id = o.id), \
      'paid', (SELECT COALESCE(sum(net), 0) FROM wrk_bills WHERE order_id = o.id AND status = 'paid'), \
      'to_pay', (SELECT COALESCE(sum(net), 0) FROM wrk_bills WHERE order_id = o.id AND status <> 'paid'), \
      'held', (SELECT COALESCE(sum(retention), 0) FROM wrk_bills WHERE order_id = o.id)) ORDER BY o.status = 'closed', o.number DESC), '[]') \
    FROM wrk_orders o JOIN wrk_parties p ON p.id = o.party_id WHERE o.project_id = $1 OR o.id = $1";

pub async fn orders(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let list: Value = sqlx::query_scalar(ORDERS).bind(id).fetch_one(&s.db).await.map_err(wrong)?;
    Ok(seen_by(&u, list))
}

pub async fn order(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let list: Value = sqlx::query_scalar(ORDERS).bind(id).fetch_one(&s.db).await.map_err(wrong)?;
    let order = list.get(0).filter(|o| o["id"] == json!(id)).cloned().ok_or_else(|| ApiError::not_found("work order"))?;
    let (items, bills): (Value, Value) = sqlx::query_as(
        "SELECT (SELECT COALESCE(jsonb_agg(to_jsonb(i) || jsonb_build_object('done', (SELECT COALESCE(sum(qty), 0) FROM wrk_measures WHERE item_id = i.id), \
                 'measures', (SELECT COALESCE(jsonb_agg(to_jsonb(m) ORDER BY m.on_date, m.created_at), '[]') FROM wrk_measures m WHERE m.item_id = i.id)) ORDER BY i.position), '[]') FROM wrk_items i WHERE i.order_id = $1), \
                (SELECT COALESCE(jsonb_agg(to_jsonb(b) ORDER BY b.number DESC), '[]') FROM wrk_bills b WHERE b.order_id = $1)",
    )
    .bind(id)
    .fetch_one(&s.db)
    .await
    .map_err(wrong)?;
    Ok(seen_by(&u, json!({ "order": order, "items": items, "bills": bills })))
}

#[derive(Deserialize)]
pub struct Item {
    id: Option<Uuid>,
    what: String,
    unit: String,
    qty: Decimal,
    rate: Decimal,
}

#[derive(Deserialize)]
pub struct Order {
    party_id: Uuid,
    title: String,
    start_on: Option<NaiveDate>,
    end_on: Option<NaiveDate>,
    retention_pct: Decimal,
    tds_pct: Decimal,
    gst_pct: Decimal,
    #[serde(default)]
    terms: String,
    items: Vec<Item>,
}

struct Terms {
    title: String,
    retention: Decimal,
    tds: Decimal,
    gst: Decimal,
    terms: String,
}

impl Order {
    fn check(&self) -> ApiResult<Terms> {
        if let (Some(a), Some(b)) = (self.start_on, self.end_on)
            && b < a
        {
            return Err(ApiError::validation("The work ends before it starts."));
        }
        let (retention, tds) = (percent(self.retention_pct, "Retention")?, percent(self.tds_pct, "TDS")?);
        if retention + tds > Decimal::ONE_HUNDRED {
            return Err(ApiError::validation("Retention and TDS together are more than the bill."));
        }
        if self.items.is_empty() || self.items.len() > 200 {
            return Err(ApiError::validation("A work order needs 1 to 200 lines."));
        }
        Ok(Terms { title: needed(&self.title, "what the order is for", 200)?, retention, tds, gst: percent(self.gst_pct, "GST")?, terms: text(&self.terms, "The terms", 4000)? })
    }
}

async fn save_items(tx: &mut Transaction<'_, Postgres>, order: Uuid, items: Vec<Item>) -> ApiResult<()> {
    let old: Vec<(Uuid, Decimal, bool, bool)> = sqlx::query_as(
        "SELECT i.id, i.rate, EXISTS (SELECT 1 FROM wrk_measures WHERE item_id = i.id), EXISTS (SELECT 1 FROM wrk_measures WHERE item_id = i.id AND bill_id IS NOT NULL) FROM wrk_items i WHERE order_id = $1",
    )
    .bind(order)
    .fetch_all(&mut **tx)
    .await
    .map_err(wrong)?;
    for (id, _, measured, _) in &old {
        if !items.iter().any(|i| i.id == Some(*id)) {
            if *measured {
                return Err(conflict("A line with measured work cannot be removed."));
            }
            sqlx::query("DELETE FROM wrk_items WHERE id = $1").bind(id).execute(&mut **tx).await.map_err(wrong)?;
        }
    }
    for (n, i) in items.into_iter().enumerate() {
        let priced = rules::price(vec![rules::Line { what: i.what, unit: i.unit, qty: i.qty, rate: i.rate, amount: Decimal::ZERO }], Decimal::ZERO)?;
        let l = priced.lines.into_iter().next().ok_or_else(|| ApiError::internal("a line was lost"))?;
        if l.qty <= Decimal::ZERO {
            return Err(ApiError::validation(format!("Check the quantity of “{}”.", l.what)));
        }
        let was = i.id.and_then(|id| old.iter().find(|o| o.0 == id));
        if was.is_some_and(|o| o.3 && o.1 != l.rate) {
            return Err(conflict(format!("“{}” has been billed at its rate. Add a new line for a new rate.", l.what)));
        }
        let (sql, id) = match was {
            Some(o) => ("UPDATE wrk_items SET position = $3, what = $4, unit = $5, qty = $6, rate = $7 WHERE id = $1 AND order_id = $2", o.0),
            None => ("INSERT INTO wrk_items (id, order_id, position, what, unit, qty, rate) VALUES ($1, $2, $3, $4, $5, $6, $7)", Uuid::new_v4()),
        };
        sqlx::query(sql).bind(id).bind(order).bind(n as i32).bind(l.what).bind(l.unit).bind(l.qty).bind(l.rate).execute(&mut **tx).await.map_err(wrong)?;
    }
    Ok(())
}

pub async fn add_order(State(s): State<App>, u: AuthUser, Path(project): Path<Uuid>, Json(b): Json<Order>) -> ApiResult<Json<Value>> {
    u.require(Do::Orders)?;
    on_site(&s, project).await?;
    let t = b.check()?;
    let id = Uuid::new_v4();
    let mut tx = s.db.begin().await.map_err(wrong)?;
    let made = sqlx::query(
        "INSERT INTO wrk_orders (id, project_id, party_id, number, title, start_on, end_on, retention_pct, tds_pct, gst_pct, terms) \
         SELECT $1, $2, p.id, (SELECT COALESCE(max(number), 0) + 1 FROM wrk_orders WHERE project_id = $2), $4, $5, $6, $7, $8, $9, $10 FROM wrk_parties p WHERE p.id = $3",
    )
    .bind(id)
    .bind(project)
    .bind(b.party_id)
    .bind(t.title)
    .bind(b.start_on)
    .bind(b.end_on)
    .bind(t.retention)
    .bind(t.tds)
    .bind(t.gst)
    .bind(t.terms)
    .execute(&mut *tx)
    .await
    .map_err(wrong)?;
    if made.rows_affected() == 0 {
        return Err(ApiError::not_found("contractor"));
    }
    save_items(&mut tx, id, b.items.into_iter().map(|i| Item { id: None, ..i }).collect()).await?;
    tx.commit().await.map_err(wrong)?;
    note(&s, &u, "create", "work_order", id, json!({ "project_id": project })).await;
    Ok(Json(json!({ "id": id })))
}

/// Locks an open order; every change of its work goes through here, so two
/// people cannot bill the same measurement.
async fn lock(tx: &mut Transaction<'_, Postgres>, id: Uuid) -> ApiResult<(Uuid, Decimal, Decimal, Decimal)> {
    let row: Option<(Uuid, String, Decimal, Decimal, Decimal)> =
        sqlx::query_as("SELECT project_id, status, retention_pct, tds_pct, gst_pct FROM wrk_orders WHERE id = $1 FOR UPDATE").bind(id).fetch_optional(&mut **tx).await.map_err(wrong)?;
    let (project, status, r, t, g) = row.ok_or_else(|| ApiError::not_found("work order"))?;
    if status != "open" {
        return Err(conflict("This work order is closed. Open it again to change it."));
    }
    Ok((project, r, t, g))
}

pub async fn change_order(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Order>) -> ApiResult<StatusCode> {
    u.require(Do::Orders)?;
    let t = b.check()?;
    let mut tx = s.db.begin().await.map_err(wrong)?;
    lock(&mut tx, id).await?;
    let billed: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM wrk_bills WHERE order_id = $1)").bind(id).fetch_one(&mut *tx).await.map_err(wrong)?;
    let r = sqlx::query(
        "UPDATE wrk_orders SET party_id = $2, title = $3, start_on = $4, end_on = $5, retention_pct = $6, tds_pct = $7, gst_pct = $8, terms = $9 WHERE id = $1 AND (NOT $10 OR party_id = $2)",
    )
    .bind(id)
    .bind(b.party_id)
    .bind(t.title)
    .bind(b.start_on)
    .bind(b.end_on)
    .bind(t.retention)
    .bind(t.tds)
    .bind(t.gst)
    .bind(t.terms)
    .bind(billed)
    .execute(&mut *tx)
    .await
    .map_err(wrong)?;
    if r.rows_affected() == 0 {
        return Err(conflict("This order has bills, so its contractor cannot be changed."));
    }
    save_items(&mut tx, id, b.items).await?;
    tx.commit().await.map_err(wrong)?;
    note(&s, &u, "update", "work_order", id, Value::Null).await;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn delete_order(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require(Do::Orders)?;
    let r = sqlx::query("DELETE FROM wrk_orders o WHERE id = $1 AND NOT EXISTS (SELECT 1 FROM wrk_bills WHERE order_id = o.id) AND NOT EXISTS (SELECT 1 FROM wrk_measures m JOIN wrk_items i ON i.id = m.item_id WHERE i.order_id = o.id)")
        .bind(id)
        .execute(&s.db)
        .await
        .map_err(wrong)?;
    if r.rows_affected() == 0 {
        return Err(conflict("An order with measured work or bills cannot be deleted. Close it instead."));
    }
    note(&s, &u, "delete", "work_order", id, Value::Null).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Status {
    open: bool,
}

pub async fn order_status(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Status>) -> ApiResult<StatusCode> {
    u.require(Do::Orders)?;
    let r = if b.open {
        sqlx::query("UPDATE wrk_orders o SET status = 'open' WHERE id = $1 AND NOT EXISTS (SELECT 1 FROM wrk_bills WHERE order_id = o.id AND kind = 'retention')").bind(id).execute(&s.db).await
    } else {
        sqlx::query("UPDATE wrk_orders o SET status = 'closed' WHERE id = $1 AND NOT EXISTS (SELECT 1 FROM wrk_measures m JOIN wrk_items i ON i.id = m.item_id WHERE i.order_id = o.id AND m.bill_id IS NULL)").bind(id).execute(&s.db).await
    }
    .map_err(wrong)?;
    if r.rows_affected() == 0 {
        return Err(conflict(if b.open { "The retention has been released, so this order stays closed." } else { "Some measured work is not billed yet. Make the bill first." }));
    }
    note(&s, &u, if b.open { "open" } else { "close" }, "work_order", id, Value::Null).await;
    Ok(StatusCode::NO_CONTENT)
}

// ── measured work ──

#[derive(Deserialize)]
pub struct Measure {
    #[serde(default)]
    place: String,
    qty: Option<Decimal>,
    nos: Option<Decimal>,
    length: Option<Decimal>,
    breadth: Option<Decimal>,
    height: Option<Decimal>,
    on_date: NaiveDate,
    /// More than the ordered quantity is meant.
    #[serde(default)]
    more: bool,
}

pub async fn measure(State(s): State<App>, u: AuthUser, Path(item): Path<Uuid>, Json(b): Json<Measure>) -> ApiResult<Json<Value>> {
    any(&u, &[Do::Site, Do::Orders])?;
    let qty = rules::measured(b.qty, [b.nos, b.length, b.breadth, b.height])?;
    if b.on_date > today() {
        return Err(ApiError::validation("The date is in the future."));
    }
    let place = text(&b.place, "The place", 200)?;
    let mut tx = s.db.begin().await.map_err(wrong)?;
    let (order, ordered, unit): (Uuid, Decimal, String) = sqlx::query_as("SELECT order_id, qty, unit FROM wrk_items WHERE id = $1").bind(item).fetch_one(&mut *tx).await.map_err(wrong)?;
    lock(&mut tx, order).await?;
    let done: Decimal = sqlx::query_scalar("SELECT COALESCE(sum(qty), 0) FROM wrk_measures WHERE item_id = $1").bind(item).fetch_one(&mut *tx).await.map_err(wrong)?;
    if done + qty < Decimal::ZERO {
        return Err(ApiError::validation("This takes away more than has been measured."));
    }
    if qty > Decimal::ZERO && done + qty > ordered && !b.more {
        let m = format!("The order is for {} {unit}; with this it would be {} {unit}.", ordered.normalize(), (done + qty).normalize());
        return Err(ApiError::new(StatusCode::CONFLICT, "more_than_ordered", m));
    }
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO wrk_measures (id, item_id, place, nos, length, breadth, height, qty, on_date, by_name) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)")
        .bind(id)
        .bind(item)
        .bind(place)
        .bind(b.nos)
        .bind(b.length)
        .bind(b.breadth)
        .bind(b.height)
        .bind(qty)
        .bind(b.on_date)
        .bind(&u.name)
        .execute(&mut *tx)
        .await
        .map_err(wrong)?;
    tx.commit().await.map_err(wrong)?;
    if b.more {
        note(&s, &u, "more_than_ordered", "measure", id, json!({ "ordered": ordered, "now": done + qty })).await;
    }
    Ok(Json(json!({ "id": id, "qty": qty })))
}

pub async fn delete_measure(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    any(&u, &[Do::Site, Do::Orders])?;
    let r = sqlx::query("DELETE FROM wrk_measures WHERE id = $1 AND bill_id IS NULL").bind(id).execute(&s.db).await.map_err(wrong)?;
    if r.rows_affected() == 0 {
        return Err(conflict("This is already in a bill. Enter a correction below zero instead."));
    }
    note(&s, &u, "delete", "measure", id, Value::Null).await;
    Ok(StatusCode::NO_CONTENT)
}

// ── bills ──

#[derive(Deserialize)]
pub struct NewBill {
    #[serde(default)]
    other: Decimal,
    #[serde(default)]
    other_note: String,
}

/// A bill for everything measured and not billed yet.
pub async fn make_bill(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<NewBill>) -> ApiResult<Json<Value>> {
    any(&u, &[Do::Orders, Do::PayBills])?;
    let other_note = text(&b.other_note, "The reason", 300)?;
    if b.other > Decimal::ZERO && other_note.is_empty() {
        return Err(ApiError::validation("Say what the deduction is for."));
    }
    let mut tx = s.db.begin().await.map_err(wrong)?;
    let (project, retention, tds, gst) = lock(&mut tx, id).await?;
    let new: Vec<(Uuid, String, String, Decimal, Decimal, Decimal)> = sqlx::query_as(
        "SELECT i.id, i.what, i.unit, i.rate, sum(m.qty) FILTER (WHERE m.bill_id IS NULL), sum(m.qty) FROM wrk_items i JOIN wrk_measures m ON m.item_id = i.id \
         WHERE i.order_id = $1 GROUP BY i.id HAVING count(*) FILTER (WHERE m.bill_id IS NULL) > 0 ORDER BY i.position",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await
    .map_err(wrong)?;
    let mut gross = Decimal::ZERO;
    let lines: Vec<Value> = new
        .iter()
        .map(|(_, what, unit, rate, qty, upto)| {
            let amount = paise(qty * rate);
            gross += amount;
            json!({ "what": what, "unit": unit, "rate": rate, "qty": qty, "upto": upto, "amount": amount })
        })
        .collect();
    let sum = rules::bill(gross, retention, tds, gst, b.other)?;
    let bill = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO wrk_bills (id, order_id, number, lines, gross, retention, tds, gst, other, other_note, net, by_name) \
         VALUES ($1, $2, (SELECT COALESCE(max(number), 0) + 1 FROM wrk_bills WHERE order_id = $2), $3, $4, $5, $6, $7, $8, $9, $10, $11)",
    )
    .bind(bill)
    .bind(id)
    .bind(json!(lines))
    .bind(sum.gross)
    .bind(sum.retention)
    .bind(sum.tds)
    .bind(sum.gst)
    .bind(paise(b.other))
    .bind(other_note)
    .bind(sum.net)
    .bind(&u.name)
    .execute(&mut *tx)
    .await
    .map_err(wrong)?;
    sqlx::query("UPDATE wrk_measures SET bill_id = $2 WHERE bill_id IS NULL AND item_id IN (SELECT id FROM wrk_items WHERE order_id = $1)").bind(id).bind(bill).execute(&mut *tx).await.map_err(wrong)?;
    tx.commit().await.map_err(wrong)?;
    note(&s, &u, "create", "contractor_bill", bill, json!({ "project_id": project, "order_id": id, "net": sum.net })).await;
    Ok(Json(json!({ "id": bill })))
}

/// When the work is accepted the money held back is paid out: a bill that
/// takes the retention away again.
pub async fn release_retention(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    any(&u, &[Do::Orders, Do::PayBills])?;
    let mut tx = s.db.begin().await.map_err(wrong)?;
    let status: String = sqlx::query_scalar("SELECT status FROM wrk_orders WHERE id = $1 FOR UPDATE").bind(id).fetch_one(&mut *tx).await.map_err(wrong)?;
    if status != "closed" {
        return Err(conflict("Close the work order first."));
    }
    let (held, waiting): (Decimal, bool) =
        sqlx::query_as("SELECT COALESCE(sum(retention), 0), COALESCE(bool_or(status = 'made'), FALSE) FROM wrk_bills WHERE order_id = $1").bind(id).fetch_one(&mut *tx).await.map_err(wrong)?;
    if waiting {
        return Err(conflict("Approve the earlier bills first."));
    }
    if held <= Decimal::ZERO {
        return Err(conflict("There is no retention left to release."));
    }
    let bill = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO wrk_bills (id, order_id, number, kind, gross, retention, tds, gst, net, by_name) \
         VALUES ($1, $2, (SELECT COALESCE(max(number), 0) + 1 FROM wrk_bills WHERE order_id = $2), 'retention', 0, -$3, 0, 0, $3, $4)",
    )
    .bind(bill)
    .bind(id)
    .bind(held)
    .bind(&u.name)
    .execute(&mut *tx)
    .await
    .map_err(wrong)?;
    tx.commit().await.map_err(wrong)?;
    note(&s, &u, "release_retention", "contractor_bill", bill, json!({ "order_id": id, "net": held })).await;
    Ok(Json(json!({ "id": bill })))
}

/// The measurements become free again for the next bill.
pub async fn delete_bill(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    any(&u, &[Do::Orders, Do::PayBills])?;
    let r = sqlx::query("DELETE FROM wrk_bills WHERE id = $1 AND status = 'made'").bind(id).execute(&s.db).await.map_err(wrong)?;
    if r.rows_affected() == 0 {
        return Err(conflict("An approved bill cannot be deleted."));
    }
    note(&s, &u, "delete", "contractor_bill", id, Value::Null).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, Default)]
pub struct Pay {
    paid_on: Option<NaiveDate>,
    #[serde(default)]
    reference: String,
}

pub async fn step_bill(State(s): State<App>, u: AuthUser, Path((id, step)): Path<(Uuid, String)>, Json(b): Json<Pay>) -> ApiResult<StatusCode> {
    u.require(Do::PayBills)?;
    let r = match step.as_str() {
        "approve" => sqlx::query("UPDATE wrk_bills SET status = 'approved', approved_by = $2 WHERE id = $1 AND status = 'made'").bind(id).bind(&u.name).execute(&s.db).await,
        "pay" => {
            let day = b.paid_on.unwrap_or_else(today);
            if day > today() {
                return Err(ApiError::validation("The date is in the future."));
            }
            sqlx::query("UPDATE wrk_bills SET status = 'paid', paid_on = $2, reference = $3 WHERE id = $1 AND status = 'approved'").bind(id).bind(day).bind(text(&b.reference, "The reference", 100)?).execute(&s.db).await
        }
        _ => return Err(ApiError::not_found("step")),
    }
    .map_err(wrong)?;
    if r.rows_affected() == 0 {
        return Err(conflict("This step is not possible now. Reload the page to see where it stands."));
    }
    note(&s, &u, &step, "contractor_bill", id, json!({ "reference": b.reference })).await;
    Ok(StatusCode::NO_CONTENT)
}
