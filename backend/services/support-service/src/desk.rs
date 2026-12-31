//! The team's inbox.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser};
use uuid::Uuid;

use crate::requests::{IMPACTS, say};
use crate::rules::one_of;
use crate::{App, alerts, files, note, wrong};

#[derive(Deserialize)]
pub struct Wanted {
    /// open, new, working, waiting, solved or all
    #[serde(default)]
    state: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    q: String,
}

pub async fn list(State(s): State<App>, u: AuthUser, Query(w): Query<Wanted>) -> ApiResult<Json<Value>> {
    u.require_admin()?;
    let q = w.q.trim();
    let number: Option<i64> = q.trim_start_matches(|c: char| !c.is_ascii_digit()).parse().ok();
    let like = format!("%{}%", q.replace(['\\', '%', '_'], " ").trim());
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id', r.id, 'number', r.number, 'kind', r.kind, 'area', r.area, 'title', r.title, 'impact', r.impact, 'state', r.state, 'name', r.name, 'email', r.email, 'assigned_to', r.assigned_to, 'stars', r.stars, 'created_at', r.created_at, 'updated_at', r.updated_at, \
           'news', (r.state <> 'solved' AND (r.team_seen IS NULL OR r.person_at > r.team_seen)), 'answered', r.first_at IS NOT NULL, \
           'files', (SELECT count(*) FROM hlp_files f JOIN hlp_messages m ON m.id = f.message_id WHERE m.request_id = r.id), \
           'last', (SELECT jsonb_build_object('by', m.by, 'name', m.name, 'text', left(m.text, 160), 'at', m.at) FROM hlp_messages m WHERE m.request_id = r.id AND m.by IN ('person', 'team') ORDER BY m.at DESC LIMIT 1)) \
         FROM hlp_requests r WHERE ($1 = 'all' OR r.state = $1 OR ($1 IN ('', 'open') AND r.state <> 'solved')) AND ($2 = '' OR r.kind = $2) \
           AND ($3 = '' OR r.number = $4 OR r.title ILIKE $5 OR r.name ILIKE $5 OR r.email ILIKE $5 OR EXISTS (SELECT 1 FROM hlp_messages m WHERE m.request_id = r.id AND m.text ILIKE $5)) \
         ORDER BY (r.state = 'solved'), (r.impact = 'blocked' AND r.state <> 'waiting') DESC, r.updated_at DESC LIMIT 300",
    ).bind(&w.state).bind(&w.kind).bind(q).bind(number).bind(&like).fetch_all(&s.db).await.map_err(wrong)?;
    let figures: Value = sqlx::query_scalar(
        "SELECT jsonb_build_object('new', count(*) FILTER (WHERE state = 'new'), 'working', count(*) FILTER (WHERE state = 'working'), 'waiting', count(*) FILTER (WHERE state = 'waiting'), 'solved', count(*) FILTER (WHERE state = 'solved'), \
           'blocked', count(*) FILTER (WHERE state <> 'solved' AND impact = 'blocked'), 'solved_week', count(*) FILTER (WHERE solved_at > now() - interval '7 days'), \
           'first_minutes', round(percentile_cont(0.5) WITHIN GROUP (ORDER BY extract(epoch FROM first_at - created_at) / 60) FILTER (WHERE first_at IS NOT NULL AND created_at > now() - interval '30 days')), \
           'stars', round(avg(stars), 1), 'rated', count(stars)) FROM hlp_requests",
    ).fetch_one(&s.db).await.map_err(wrong)?;
    Ok(Json(json!({ "list": rows, "figures": figures })))
}

/// Who can take a request.
pub async fn people(State(s): State<App>, u: AuthUser) -> ApiResult<Json<Vec<Value>>> {
    u.require_admin()?;
    let all: Vec<Value> = s.identity.get_as(&u.token, "/api/v1/users").await?;
    Ok(Json(all.into_iter().filter(|p| p["role"] == "admin" && p["active"] == true).map(|p| json!({ "id": p["id"], "name": p["name"] })).collect()))
}

#[derive(Deserialize)]
pub struct Change {
    state: Option<String>,
    impact: Option<String>,
    /// An empty text gives it back to nobody.
    assignee: Option<String>,
}

pub async fn change(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Change>) -> ApiResult<StatusCode> {
    u.require_admin()?;
    let mut who = None;
    if let Some(a) = &b.assignee {
        who = Some(if a.is_empty() {
            (None, String::new())
        } else {
            let Json(list) = people(State(s.clone()), u.clone()).await?;
            let p = list.iter().find(|p| p["id"] == a.as_str()).ok_or_else(|| ApiError::validation("Choose somebody from the team."))?;
            (a.parse::<Uuid>().ok(), p["name"].as_str().unwrap_or_default().to_string())
        });
    }
    let mut tx = s.db.begin().await.map_err(wrong)?;
    let before: String = sqlx::query_scalar("SELECT state FROM hlp_requests WHERE id = $1 FOR UPDATE").bind(id).fetch_one(&mut *tx).await.map_err(wrong)?;
    if let Some(st) = b.state.filter(|x| *x != before) {
        let st = one_of(&st, &["working", "waiting", "solved"], "how far it is")?;
        sqlx::query("UPDATE hlp_requests SET state = $2, updated_at = now(), team_seen = now(), solved_at = CASE WHEN $2 = 'solved' THEN now() END, team_at = CASE WHEN $2 = 'solved' THEN now() ELSE team_at END WHERE id = $1").bind(id).bind(&st).execute(&mut *tx).await.map_err(wrong)?;
        say(&mut tx, id, "event", &u.name, if before == "solved" { "reopened" } else { &st }).await?;
        if st == "solved" {
            alerts::tell_person(&s, &mut tx, id, "solved", "").await?;
        }
    }
    if let Some(i) = b.impact {
        sqlx::query("UPDATE hlp_requests SET impact = $2 WHERE id = $1").bind(id).bind(one_of(&i, &IMPACTS, "how urgent it is")?).execute(&mut *tx).await.map_err(wrong)?;
    }
    if let Some((a, name)) = who {
        sqlx::query("UPDATE hlp_requests SET assignee = $2, assigned_to = $3 WHERE id = $1").bind(id).bind(a).bind(name).execute(&mut *tx).await.map_err(wrong)?;
    }
    tx.commit().await.map_err(wrong)?;
    Ok(StatusCode::NO_CONTENT)
}

/// The request, the talk and all files, for good.
pub async fn remove(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require_admin()?;
    let paths: Vec<String> = sqlx::query_scalar("SELECT f.path FROM hlp_files f JOIN hlp_messages m ON m.id = f.message_id WHERE m.request_id = $1").bind(id).fetch_all(&s.db).await.map_err(wrong)?;
    let number: i64 = sqlx::query_scalar("DELETE FROM hlp_requests WHERE id = $1 RETURNING number").bind(id).fetch_one(&s.db).await.map_err(wrong)?;
    files::drop_all(&s, &paths).await;
    note(&s, &u, "delete", id, json!({ "number": number })).await;
    Ok(StatusCode::NO_CONTENT)
}
