//! Quality: checklists for each stage and the list of defects.

use axum::Json;
use axum::extract::{Multipart, Path, State};
use axum::http::StatusCode;
use chrono::NaiveDate;
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser, Do};
use uuid::Uuid;

use crate::rules::{Point, needed, points, text};
use crate::site::{Upload, drop_file, keep};
use crate::{App, conflict, note, on_site, rows, wrong};

const LISTS: &str = include_str!("lists.json");

#[derive(Deserialize)]
struct Ready {
    key: String,
    title: String,
    points: Vec<String>,
}

fn ready() -> ApiResult<Vec<Ready>> {
    serde_json::from_str(LISTS).map_err(ApiError::internal)
}

pub async fn lists(_u: AuthUser) -> ApiResult<Json<Value>> {
    Ok(Json(serde_json::from_str(LISTS).map_err(ApiError::internal)?))
}

pub async fn checks(State(s): State<App>, _u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Vec<Value>>> {
    Ok(Json(rows(&s.db, "SELECT to_jsonb(t) FROM wrk_checks t WHERE project_id = $1 ORDER BY done_at IS NOT NULL, COALESCE(done_at, created_at) DESC", id).await?))
}

#[derive(Deserialize)]
pub struct NewCheck {
    /// Key of a ready list, or nothing for your own points.
    list: Option<String>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    place: String,
    #[serde(default)]
    points: Vec<String>,
}

pub async fn add_check(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<NewCheck>) -> ApiResult<Json<Value>> {
    u.require(Do::Site)?;
    on_site(&s, id).await?;
    let (key, title, list) = match b.list {
        Some(k) => {
            let r = ready()?.into_iter().find(|r| r.key == k).ok_or_else(|| ApiError::not_found("checklist"))?;
            (r.key, r.title, r.points)
        }
        None => ("own".to_string(), needed(&b.title, "the title", 150)?, b.points),
    };
    let list = points(list.into_iter().map(|text| Point { text, result: None, note: String::new() }).collect())?;
    let new = Uuid::new_v4();
    sqlx::query("INSERT INTO wrk_checks (id, project_id, list, title, place, points, by_name) VALUES ($1, $2, $3, $4, $5, $6, $7)")
        .bind(new)
        .bind(id)
        .bind(key)
        .bind(title)
        .bind(text(&b.place, "The place", 150)?)
        .bind(json!(list))
        .bind(&u.name)
        .execute(&s.db)
        .await
        .map_err(wrong)?;
    Ok(Json(json!({ "id": new })))
}

#[derive(Deserialize)]
pub struct Mark {
    result: Option<String>,
    #[serde(default)]
    note: String,
}

#[derive(Deserialize)]
pub struct SaveCheck {
    place: String,
    /// One per point, in the order of the list.
    marks: Vec<Mark>,
    #[serde(default)]
    finish: bool,
}

/// A finished check stays as it was signed. Everything marked "to fix" goes on
/// the list of defects by itself.
pub async fn save_check(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<SaveCheck>) -> ApiResult<Json<Value>> {
    u.require(Do::Site)?;
    let place = text(&b.place, "The place", 150)?;
    let mut tx = s.db.begin().await.map_err(wrong)?;
    let (project, title, old, done): (Uuid, String, Value, bool) =
        sqlx::query_as("SELECT project_id, title, points, done_at IS NOT NULL FROM wrk_checks WHERE id = $1 FOR UPDATE").bind(id).fetch_one(&mut *tx).await.map_err(wrong)?;
    if done {
        return Err(conflict("This check is finished. Start a new one to check again."));
    }
    let old: Vec<Point> = serde_json::from_value(old).map_err(ApiError::internal)?;
    if old.len() != b.marks.len() {
        return Err(ApiError::validation("The list has changed. Reload the page."));
    }
    let list = points(old.into_iter().zip(b.marks).map(|(p, m)| Point { text: p.text, result: m.result, note: m.note }).collect())?;
    if b.finish && list.iter().any(|p| p.result.is_none()) {
        return Err(ApiError::validation("Give every point a result first."));
    }
    sqlx::query("UPDATE wrk_checks SET place = $2, points = $3, by_name = $4, done_at = CASE WHEN $5 THEN now() END WHERE id = $1")
        .bind(id)
        .bind(&place)
        .bind(json!(list))
        .bind(&u.name)
        .bind(b.finish)
        .execute(&mut *tx)
        .await
        .map_err(wrong)?;
    let mut defects = 0;
    if b.finish {
        for p in list.iter().filter(|p| p.result.as_deref() == Some("fix")) {
            sqlx::query("INSERT INTO wrk_defects (id, project_id, number, title, place, note, check_id, by_name) VALUES ($1, $2, (SELECT COALESCE(max(number), 0) + 1 FROM wrk_defects WHERE project_id = $2), $3, $4, $5, $6, $7)")
                .bind(Uuid::new_v4())
                .bind(project)
                .bind(format!("Not right: {}", p.text))
                .bind(&place)
                .bind(if p.note.is_empty() { format!("Found in the check “{title}”.") } else { p.note.clone() })
                .bind(id)
                .bind(&u.name)
                .execute(&mut *tx)
                .await
                .map_err(wrong)?;
            defects += 1;
        }
    }
    tx.commit().await.map_err(wrong)?;
    if b.finish {
        note(&s, &u, "finish", "quality_check", id, json!({ "project_id": project, "defects": defects })).await;
    }
    Ok(Json(json!({ "defects": defects })))
}

pub async fn delete_check(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require(Do::Site)?;
    let r = sqlx::query("DELETE FROM wrk_checks WHERE id = $1 AND done_at IS NULL").bind(id).execute(&s.db).await.map_err(wrong)?;
    if r.rows_affected() == 0 { Err(conflict("A finished check is a record and stays.")) } else { Ok(StatusCode::NO_CONTENT) }
}

// ── defects ──

pub async fn defects(State(s): State<App>, _u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Vec<Value>>> {
    let sql = "SELECT to_jsonb(d) || jsonb_build_object('party', (SELECT name FROM wrk_parties WHERE id = d.party_id)) FROM wrk_defects d WHERE project_id = $1 \
         ORDER BY array_position(ARRAY['open', 'fixed', 'closed'], status), urgent DESC, due_on NULLS LAST, number DESC";
    Ok(Json(rows(&s.db, sql, id).await?))
}

#[derive(Deserialize)]
pub struct Defect {
    title: String,
    #[serde(default)]
    place: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    urgent: bool,
    party_id: Option<Uuid>,
    due_on: Option<NaiveDate>,
    status: Option<String>,
}

pub async fn add_defect(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Defect>) -> ApiResult<Json<Value>> {
    if !u.role.may(Do::Site) {
        u.require(Do::Customer)?;
    }
    on_site(&s, id).await?;
    let new = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO wrk_defects (id, project_id, number, title, place, note, urgent, party_id, due_on, by_name) \
         VALUES ($1, $2, (SELECT COALESCE(max(number), 0) + 1 FROM wrk_defects WHERE project_id = $2), $3, $4, $5, $6, (SELECT id FROM wrk_parties WHERE id = $7), $8, $9)",
    )
    .bind(new)
    .bind(id)
    .bind(needed(&b.title, "what is wrong", 300)?)
    .bind(text(&b.place, "The place", 150)?)
    .bind(text(&b.note, "The note", 1000)?)
    .bind(b.urgent)
    .bind(b.party_id)
    .bind(b.due_on)
    .bind(&u.name)
    .execute(&s.db)
    .await
    .map_err(wrong)?;
    Ok(Json(json!({ "id": new })))
}

pub async fn change_defect(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Defect>) -> ApiResult<StatusCode> {
    u.require(Do::Site)?;
    let status = b.status.unwrap_or_else(|| "open".into());
    if !["open", "fixed", "closed"].contains(&status.as_str()) {
        return Err(ApiError::validation("Unknown status."));
    }
    let r = sqlx::query(
        "UPDATE wrk_defects SET title = $2, place = $3, note = $4, urgent = $5, party_id = (SELECT id FROM wrk_parties WHERE id = $6), due_on = $7, status = $8, \
         closed_by = CASE WHEN $8 = 'closed' THEN COALESCE(closed_by, $9) END, closed_at = CASE WHEN $8 = 'closed' THEN COALESCE(closed_at, now()) END WHERE id = $1",
    )
    .bind(id)
    .bind(needed(&b.title, "what is wrong", 300)?)
    .bind(text(&b.place, "The place", 150)?)
    .bind(text(&b.note, "The note", 1000)?)
    .bind(b.urgent)
    .bind(b.party_id)
    .bind(b.due_on)
    .bind(&status)
    .bind(&u.name)
    .execute(&s.db)
    .await
    .map_err(wrong)?;
    if r.rows_affected() == 0 {
        return Err(ApiError::not_found("defect"));
    }
    note(&s, &u, &status, "defect", id, Value::Null).await;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn delete_defect(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require(Do::Site)?;
    let gone: Option<(Option<Uuid>, Option<Uuid>)> =
        sqlx::query_as("DELETE FROM wrk_defects WHERE id = $1 AND NOT customer RETURNING before_id, after_id").bind(id).fetch_optional(&s.db).await.map_err(wrong)?;
    let (a, b) = gone.ok_or_else(|| conflict("What the customer reported cannot be deleted. Close it instead."))?;
    for f in [a, b].into_iter().flatten() {
        drop_file(&s, f).await;
    }
    note(&s, &u, "delete", "defect", id, Value::Null).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Field `when`: "after" for the repair, otherwise the defect itself.
pub async fn defect_photo(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, mp: Multipart) -> ApiResult<StatusCode> {
    u.require(Do::Site)?;
    let (project, before, after): (Uuid, Option<Uuid>, Option<Uuid>) = sqlx::query_as("SELECT project_id, before_id, after_id FROM wrk_defects WHERE id = $1").bind(id).fetch_one(&s.db).await.map_err(wrong)?;
    let mut up = Upload::read(mp).await?;
    let repaired = up.get("when") == "after";
    let (name, bytes) = up.files.remove(0);
    let file = keep(&s, &u, project, "photo", &name, bytes).await?;
    let sql = if repaired {
        "UPDATE wrk_defects SET after_id = $2, status = CASE WHEN status = 'open' THEN 'fixed' ELSE status END WHERE id = $1"
    } else {
        "UPDATE wrk_defects SET before_id = $2 WHERE id = $1"
    };
    if let Err(e) = sqlx::query(sql).bind(id).bind(file).execute(&s.db).await {
        drop_file(&s, file).await;
        return Err(wrong(e));
    }
    if let Some(old) = if repaired { after } else { before } {
        drop_file(&s, old).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ready_lists_are_complete() {
        let l = ready().unwrap();
        assert_eq!(l.len(), 12);
        for r in l {
            assert!(!r.title.is_empty() && points(r.points.into_iter().map(|text| Point { text, result: None, note: String::new() }).collect()).is_ok(), "{}", r.key);
        }
    }
}
