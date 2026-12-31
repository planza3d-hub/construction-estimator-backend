//! Asking for help and talking about it, signed in or with the key in a link.

use axum::Json;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::rules::{self, needed, one_of, text};
use crate::{App, alerts, files, wrong};

pub const KINDS: [&str; 4] = ["bug", "question", "idea", "account"];
pub const IMPACTS: [&str; 3] = ["blocked", "some", "small"];

/// Whose eyes a request is seen with.
#[derive(Clone, Copy, PartialEq)]
pub enum Side {
    Person,
    Team,
}

#[derive(Deserialize, Default)]
pub struct AsTeam {
    #[serde(default)]
    team: bool,
}

/// The request, if this user may open it from this side.
async fn mine_or_team(s: &App, u: &AuthUser, id: Uuid, q: &AsTeam) -> ApiResult<Side> {
    if q.team {
        u.require_admin()?;
        return Ok(Side::Team);
    }
    let own: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM hlp_requests WHERE id = $1 AND user_id = $2)").bind(id).bind(u.id).fetch_one(&s.db).await.map_err(wrong)?;
    if own { Ok(Side::Person) } else { Err(ApiError::not_found("request")) }
}

async fn by_key(s: &App, key: &str) -> ApiResult<Uuid> {
    sqlx::query_scalar("SELECT id FROM hlp_requests WHERE key = $1").bind(key).fetch_one(&s.db).await.map_err(wrong)
}

// ── asking ──

#[derive(Deserialize)]
pub struct Ask {
    kind: String,
    #[serde(default)]
    area: String,
    title: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    impact: String,
    #[serde(default)]
    phone: String,
    #[serde(default)]
    context: Value,
    // only without an account
    #[serde(default)]
    name: String,
    #[serde(default)]
    email: String,
    /// Nobody sees this field; only a machine fills it in.
    #[serde(default)]
    website: String,
}

struct Who {
    user: Option<Uuid>,
    name: String,
    email: String,
}

async fn create(s: &App, who: Who, b: Ask, uploads: Vec<files::Upload>) -> ApiResult<Value> {
    let (id, key) = (Uuid::new_v4(), rules::new_key());
    let kind = one_of(&b.kind, &KINDS, "what it is about")?;
    let impact = if kind == "bug" || kind == "account" { one_of(if b.impact.is_empty() { "some" } else { &b.impact }, &IMPACTS, "how much it holds you up")? } else { "small".into() };
    let title = rules::short(&needed(&b.title, "in one line what it is about", 160)?, 160);
    let words = text(&b.text, "the description", 8000)?;
    let phone = rules::phone(&b.phone)?;
    let mut paths = vec![];
    let done = async {
        let mut tx = s.db.begin().await.map_err(wrong)?;
        let number: i64 = sqlx::query_scalar(
            "INSERT INTO hlp_requests (id, key, kind, area, title, impact, user_id, name, email, phone, context) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) RETURNING number",
        ).bind(id).bind(&key).bind(&kind).bind(text(&b.area, "the part of the app", 60)?).bind(&title).bind(&impact).bind(who.user).bind(&who.name).bind(&who.email).bind(&phone).bind(rules::context(&b.context))
            .fetch_one(&mut *tx).await.map_err(wrong)?;
        let m = say(&mut tx, id, "person", &who.name, &words).await?;
        files::keep(s, &mut tx, m, uploads, &mut paths).await?;
        alerts::tell_owner(s, &mut tx, id, "new", &words).await?;
        alerts::tell_person(s, &mut tx, id, "got", "").await?;
        tx.commit().await.map_err(wrong)?;
        Ok(json!({ "id": id, "number": number, "key": key }))
    }.await;
    if done.is_err() {
        files::drop_all(s, &paths).await;
    }
    done
}

pub async fn say(db: &mut PgConnection, request: Uuid, by: &str, name: &str, words: &str) -> ApiResult<Uuid> {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO hlp_messages (id, request_id, by, name, text) VALUES ($1, $2, $3, $4, $5)").bind(id).bind(request).bind(by).bind(name).bind(words).execute(db).await.map_err(wrong)?;
    Ok(id)
}

pub async fn add(State(s): State<App>, u: AuthUser, m: Multipart) -> ApiResult<(StatusCode, Json<Value>)> {
    let (b, uploads) = files::form::<Ask>(m).await?;
    // the address belongs to the identity service; without it there is no mail, but the request still counts
    let email = match s.identity.get_as::<Value>(&u.token, "/api/v1/auth/me").await {
        Ok(me) => me["email"].as_str().unwrap_or_default().to_string(),
        Err(e) => {
            tracing::warn!(error = %e.message, "no email for a request");
            String::new()
        }
    };
    let made = create(&s, Who { user: Some(u.id), name: u.name.clone(), email }, b, uploads).await?;
    Ok((StatusCode::CREATED, Json(made)))
}

pub async fn add_open(State(s): State<App>, m: Multipart) -> ApiResult<(StatusCode, Json<Value>)> {
    let (b, uploads) = files::form::<Ask>(m).await?;
    if !b.website.is_empty() {
        return Err(ApiError::validation("This could not be sent."));
    }
    let (name, email) = (rules::short(&needed(&b.name, "your name", 120)?, 120), rules::email(&b.email)?);
    if email.is_empty() && rules::phone(&b.phone)?.is_empty() {
        return Err(ApiError::validation("Please write your email address or phone number, so we can answer."));
    }
    let made = create(&s, Who { user: None, name, email }, b, uploads).await?;
    Ok((StatusCode::CREATED, Json(made)))
}

// ── reading ──

pub async fn mine(State(s): State<App>, u: AuthUser) -> ApiResult<Json<Vec<Value>>> {
    Ok(Json(sqlx::query_scalar(
        "SELECT jsonb_build_object('id', r.id, 'number', r.number, 'kind', r.kind, 'area', r.area, 'title', r.title, 'impact', r.impact, 'state', r.state, 'stars', r.stars, 'created_at', r.created_at, 'updated_at', r.updated_at, \
           'news', COALESCE(r.team_at > r.person_seen, FALSE), \
           'last', (SELECT jsonb_build_object('by', m.by, 'name', m.name, 'text', left(m.text, 160), 'at', m.at) FROM hlp_messages m WHERE m.request_id = r.id AND m.by IN ('person', 'team') ORDER BY m.at DESC LIMIT 1)) \
         FROM hlp_requests r WHERE r.user_id = $1 ORDER BY (r.state = 'solved'), r.updated_at DESC LIMIT 200",
    ).bind(u.id).fetch_all(&s.db).await.map_err(wrong)?))
}

async fn show(s: &App, id: Uuid, side: Side) -> ApiResult<Json<Value>> {
    let team = side == Side::Team;
    // opening it is reading it
    sqlx::query("UPDATE hlp_requests SET person_seen = CASE WHEN $2 THEN person_seen ELSE now() END, team_seen = CASE WHEN $2 THEN now() ELSE team_seen END WHERE id = $1").bind(id).bind(team).execute(&s.db).await.map_err(wrong)?;
    let mut v: Value = sqlx::query_scalar(
        "SELECT to_jsonb(r) - 'person_seen' - 'user_id' || jsonb_build_object('signed_in', r.user_id IS NOT NULL, 'seen_by_person', COALESCE(r.person_seen >= r.team_at, FALSE), 'messages', COALESCE((SELECT jsonb_agg(jsonb_build_object('id', m.id, 'by', m.by, 'name', m.name, 'text', m.text, 'at', m.at, \
             'files', COALESCE((SELECT jsonb_agg(jsonb_build_object('id', f.id, 'name', f.name, 'type', f.type, 'size', f.size) ORDER BY f.name) FROM hlp_files f WHERE f.message_id = m.id), '[]')) ORDER BY m.at) \
             FROM hlp_messages m WHERE m.request_id = r.id AND ($2 OR m.by <> 'note')), '[]')) \
         FROM hlp_requests r WHERE r.id = $1",
    ).bind(id).bind(team).fetch_one(&s.db).await.map_err(wrong)?;
    if let Some(o) = v.as_object_mut() {
        if team {
            // the link is the person's; the team has its own way in
            o.remove("key");
            let sent: Vec<Value> = sqlx::query_scalar("SELECT jsonb_build_object('channel', channel, 'event', event, 'state', state, 'at', COALESCE(sent_at, created_at)) FROM hlp_alerts WHERE request_id = $1 ORDER BY created_at DESC LIMIT 20").bind(id).fetch_all(&s.db).await.map_err(wrong)?;
            o.insert("alerts".into(), sent.into());
        } else {
            for k in ["team_seen", "assignee", "context", "first_at"] {
                o.remove(k);
            }
        }
    }
    Ok(Json(v))
}

pub async fn read(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Query(q): Query<AsTeam>) -> ApiResult<Json<Value>> {
    let side = mine_or_team(&s, &u, id, &q).await?;
    show(&s, id, side).await
}

pub async fn read_open(State(s): State<App>, Path(key): Path<String>) -> ApiResult<Json<Value>> {
    show(&s, by_key(&s, &key).await?, Side::Person).await
}

pub async fn badge(State(s): State<App>, u: AuthUser) -> ApiResult<Json<Value>> {
    let admin = u.require_admin().is_ok();
    let (mine, desk): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE user_id = $1 AND team_at > person_seen), count(*) FILTER (WHERE $2 AND state <> 'solved' AND (team_seen IS NULL OR person_at > team_seen)) FROM hlp_requests",
    ).bind(u.id).bind(admin).fetch_one(&s.db).await.map_err(wrong)?;
    Ok(Json(json!({ "mine": mine, "desk": desk })))
}

// ── talking ──

#[derive(Deserialize)]
pub struct Words {
    #[serde(default)]
    text: String,
    /// Only for the team's eyes.
    #[serde(default)]
    note: bool,
    /// The answer settles it.
    #[serde(default)]
    solved: bool,
}

async fn speak(s: &App, id: Uuid, side: Side, name: &str, b: Words, uploads: Vec<files::Upload>) -> ApiResult<StatusCode> {
    let words = text(&b.text, "the message", 8000)?;
    if words.is_empty() && uploads.is_empty() {
        return Err(ApiError::validation("Write a message or add a file."));
    }
    let mut paths = vec![];
    let done = async {
        let mut tx = s.db.begin().await.map_err(wrong)?;
        let state: String = sqlx::query_scalar("SELECT state FROM hlp_requests WHERE id = $1 FOR UPDATE").bind(id).fetch_one(&mut *tx).await.map_err(wrong)?;
        let by = match side {
            Side::Person => "person",
            Side::Team if b.note => "note",
            Side::Team => "team",
        };
        let m = say(&mut tx, id, by, name, &words).await?;
        files::keep(s, &mut tx, m, uploads, &mut paths).await?;
        match by {
            "person" => {
                // an answer to a question of the team, or it is not solved after all
                sqlx::query("UPDATE hlp_requests SET person_at = now(), person_seen = now(), updated_at = now(), solved_at = NULL, state = CASE WHEN state IN ('waiting', 'solved') THEN 'working' ELSE state END WHERE id = $1").bind(id).execute(&mut *tx).await.map_err(wrong)?;
                if state == "solved" {
                    say(&mut tx, id, "event", name, "reopened").await?;
                }
                alerts::tell_owner(s, &mut tx, id, "reply", &words).await?;
            }
            "team" => {
                let next = if b.solved { "solved" } else { "waiting" };
                sqlx::query("UPDATE hlp_requests SET team_at = now(), team_seen = now(), first_at = COALESCE(first_at, now()), updated_at = now(), state = $2, solved_at = CASE WHEN $2 = 'solved' THEN now() END WHERE id = $1").bind(id).bind(next).execute(&mut *tx).await.map_err(wrong)?;
                if b.solved && state != "solved" {
                    say(&mut tx, id, "event", name, "solved").await?;
                }
                alerts::tell_person(s, &mut tx, id, if b.solved { "solved" } else { "answer" }, &words).await?;
            }
            _ => {}
        }
        tx.commit().await.map_err(wrong)?;
        Ok(StatusCode::CREATED)
    }.await;
    if done.is_err() {
        files::drop_all(s, &paths).await;
    }
    done
}

pub async fn write(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Query(q): Query<AsTeam>, m: Multipart) -> ApiResult<StatusCode> {
    let side = mine_or_team(&s, &u, id, &q).await?;
    let (b, uploads) = files::form::<Words>(m).await?;
    speak(&s, id, side, &u.name, b, uploads).await
}

async fn name_of(s: &App, id: Uuid) -> ApiResult<String> {
    sqlx::query_scalar("SELECT name FROM hlp_requests WHERE id = $1").bind(id).fetch_one(&s.db).await.map_err(wrong)
}

pub async fn write_open(State(s): State<App>, Path(key): Path<String>, m: Multipart) -> ApiResult<StatusCode> {
    let id = by_key(&s, &key).await?;
    let (b, uploads) = files::form::<Words>(m).await?;
    let name = name_of(&s, id).await?;
    speak(&s, id, Side::Person, &name, b, uploads).await
}

/// The person says it is settled.
async fn settle(s: &App, id: Uuid) -> ApiResult<StatusCode> {
    let mut tx = s.db.begin().await.map_err(wrong)?;
    let name: Option<String> = sqlx::query_scalar("UPDATE hlp_requests SET state = 'solved', solved_at = now(), updated_at = now(), person_seen = now() WHERE id = $1 AND state <> 'solved' RETURNING name").bind(id).fetch_optional(&mut *tx).await.map_err(wrong)?;
    if let Some(name) = name {
        say(&mut tx, id, "event", &name, "solved").await?;
    }
    tx.commit().await.map_err(wrong)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn solved(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    mine_or_team(&s, &u, id, &AsTeam::default()).await?;
    settle(&s, id).await
}

pub async fn solved_open(State(s): State<App>, Path(key): Path<String>) -> ApiResult<StatusCode> {
    settle(&s, by_key(&s, &key).await?).await
}

#[derive(Deserialize)]
pub struct Stars {
    stars: i16,
    #[serde(default)]
    note: String,
}

async fn rate(s: &App, id: Uuid, b: Stars) -> ApiResult<StatusCode> {
    if !(1..=5).contains(&b.stars) {
        return Err(ApiError::validation("Choose one to five stars."));
    }
    let n = sqlx::query("UPDATE hlp_requests SET stars = $2, stars_note = $3 WHERE id = $1 AND state = 'solved'").bind(id).bind(b.stars).bind(text(&b.note, "the remark", 1000)?).execute(&s.db).await.map_err(wrong)?;
    if n.rows_affected() == 0 { Err(ApiError::validation("This can be rated when it is solved.")) } else { Ok(StatusCode::NO_CONTENT) }
}

pub async fn stars(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Stars>) -> ApiResult<StatusCode> {
    mine_or_team(&s, &u, id, &AsTeam::default()).await?;
    rate(&s, id, b).await
}

pub async fn stars_open(State(s): State<App>, Path(key): Path<String>, Json(b): Json<Stars>) -> ApiResult<StatusCode> {
    rate(&s, by_key(&s, &key).await?, b).await
}

// ── files ──

/// `$2`: also those of the team's notes.
async fn file_of(s: &App, file: Uuid, request: Option<Uuid>, team: bool) -> ApiResult<(Uuid, (String, String, String))> {
    let (r, a, b, c): (Uuid, String, String, String) = sqlx::query_as("SELECT m.request_id, f.name, f.type, f.path FROM hlp_files f JOIN hlp_messages m ON m.id = f.message_id WHERE f.id = $1 AND ($2 OR m.by <> 'note') AND ($3::uuid IS NULL OR m.request_id = $3)")
        .bind(file).bind(team).bind(request).fetch_optional(&s.db).await.map_err(wrong)?.ok_or_else(|| ApiError::not_found("file"))?;
    Ok((r, (a, b, c)))
}

pub async fn file(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Response> {
    let team = u.require_admin().is_ok();
    let (request, f) = file_of(&s, id, None, team).await?;
    mine_or_team(&s, &u, request, &AsTeam { team }).await?;
    files::send(&s, f).await
}

pub async fn file_open(State(s): State<App>, Path((key, id)): Path<(String, Uuid)>) -> ApiResult<Response> {
    let request = by_key(&s, &key).await?;
    files::send(&s, file_of(&s, id, Some(request), false).await?.1).await
}
