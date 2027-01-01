//! Who is told, and connecting WhatsApp and the mail server.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::accounts::{self, Mail, WhatsApp};
use crate::alerts::{self, Trouble};
use crate::rules::{self, needed, text};
use crate::{App, note, wrong};

#[derive(Clone, Serialize, Deserialize)]
pub struct Phone {
    #[serde(default)]
    pub name: String,
    pub number: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Data {
    pub phones: Vec<Phone>,
    pub emails: Vec<String>,
    /// Also tell when the person writes again.
    pub replies: bool,
    /// Only when somebody cannot go on working.
    pub only_blocked: bool,
    /// Mail the person when their request arrived, was answered or solved.
    pub tell_person: bool,
    /// Where the web app is opened; the links in alerts start with it.
    pub address: String,
}

impl Default for Data {
    fn default() -> Self {
        Self { phones: vec![], emails: vec![], replies: true, only_blocked: false, tell_person: true, address: service_kit::env_or("PUBLIC_WEB_URL", "http://localhost:3030").trim_end_matches('/').to_string() }
    }
}

pub struct Settings {
    pub data: Data,
    pub whatsapp: Option<WhatsApp>,
    pub email: Option<Mail>,
}

pub async fn load(s: &App) -> ApiResult<Settings> {
    load_on(s, &mut *s.db.acquire().await.map_err(wrong)?).await
}

/// On the connection of a change in progress: one that waits for a second
/// connection while holding the first can block all of them.
pub async fn load_on(s: &App, db: &mut PgConnection) -> ApiResult<Settings> {
    let (data, w, m): (Value, Option<Vec<u8>>, Option<Vec<u8>>) = sqlx::query_as("SELECT data, whatsapp, email FROM hlp_settings").fetch_one(db).await.map_err(wrong)?;
    let open = |channel: &str, sealed: Option<Vec<u8>>| sealed.and_then(|x| s.vault.open(channel, &x));
    Ok(Settings {
        data: serde_json::from_value(data).unwrap_or_default(),
        whatsapp: open("whatsapp", w).and_then(|v| serde_json::from_value(v).ok()),
        email: open("email", m).and_then(|v| serde_json::from_value(v).ok()),
    })
}

/// Never with a token or password in it.
pub async fn read(State(s): State<App>, u: AuthUser) -> ApiResult<Json<Value>> {
    u.require_admin()?;
    let set = load(&s).await?;
    let whatsapp = match &set.whatsapp {
        Some(w) => json!({ "shown": w.shown, "text": s.remote.approved(w).await.unwrap_or_else(|t| t.text) }),
        None => Value::Null,
    };
    let log: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id', a.id, 'request_id', a.request_id, 'number', r.number, 'channel', a.channel, 'to', a.to_whom, 'event', a.event, 'subject', a.content->>'subject', 'state', a.state, 'error', a.error, 'tries', a.tries, 'at', COALESCE(a.sent_at, a.created_at)) \
         FROM hlp_alerts a LEFT JOIN hlp_requests r ON r.id = a.request_id ORDER BY a.created_at DESC LIMIT 60",
    ).fetch_all(&s.db).await.map_err(wrong)?;
    Ok(Json(json!({ "data": set.data, "whatsapp": whatsapp, "email": set.email.map(|m| json!({ "from": m.from, "host": m.host })), "log": log, "template": accounts::TEMPLATE_BODY })))
}

pub async fn save(State(s): State<App>, u: AuthUser, Json(b): Json<Data>) -> ApiResult<StatusCode> {
    u.require_admin()?;
    if b.phones.len() > 10 || b.emails.len() > 10 {
        return Err(ApiError::validation("At most 10 numbers and 10 email addresses."));
    }
    let mut d = Data { phones: vec![], emails: vec![], address: b.address.trim().trim_end_matches('/').to_string(), ..b };
    if !(d.address.starts_with("https://") || d.address.starts_with("http://")) || d.address.len() > 200 || d.address.contains(char::is_whitespace) {
        return Err(ApiError::validation("The web address starts with https://"));
    }
    for p in &b.phones {
        let number = rules::phone(&p.number)?;
        if !number.is_empty() && !d.phones.iter().any(|x| x.number == number) {
            d.phones.push(Phone { name: rules::short(&text(&p.name, "the name", 80)?, 80), number });
        }
    }
    for e in &b.emails {
        let e = rules::email(e)?;
        if !e.is_empty() && !d.emails.contains(&e) {
            d.emails.push(e);
        }
    }
    sqlx::query("UPDATE hlp_settings SET data = $1").bind(json!(d)).execute(&s.db).await.map_err(wrong)?;
    note(&s, &u, "help_alerts", Uuid::nil(), json!({ "phones": d.phones.len(), "emails": d.emails.len() })).await;
    Ok(StatusCode::NO_CONTENT)
}

fn told(t: Trouble) -> ApiError {
    ApiError::validation(t.text)
}

fn unknown() -> ApiError {
    ApiError::not_found("channel")
}

/// Tried out before it is kept, so a typing mistake shows at once.
pub async fn connect(State(s): State<App>, u: AuthUser, Path(channel): Path<String>, Json(b): Json<Value>) -> ApiResult<StatusCode> {
    u.require_admin()?;
    let f = |k: &str, what: &str| needed(b[k].as_str().unwrap_or_default(), what, 1000);
    match channel.as_str() {
        "whatsapp" => {
            let id = |k: &str, what: &str| f(k, what).and_then(|v| if v.bytes().all(|c| c.is_ascii_digit()) { Ok(v) } else { Err(ApiError::validation(format!("Check {what}: it has only digits."))) });
            let mut w = WhatsApp { token: f("token", "the access token")?, number_id: id("number_id", "the phone number ID")?, account_id: id("account_id", "the business account ID")?, shown: String::new() };
            s.remote.check(&mut w).await.map_err(told)?;
            sqlx::query("UPDATE hlp_settings SET whatsapp = $1").bind(s.vault.lock("whatsapp", &json!(w))).execute(&s.db).await.map_err(wrong)?;
        }
        "email" => {
            let port = b["port"].as_u64().and_then(|p| u16::try_from(p).ok()).filter(|p| *p > 0).ok_or_else(|| ApiError::validation("The port is a number, usually 587."))?;
            let from = rules::email(&f("from", "the sender address")?)?;
            // Google shows app passwords in groups of four
            let host = f("host", "the mail server")?;
            let mut password = b["password"].as_str().unwrap_or_default().trim().to_string();
            if host.ends_with("gmail.com") {
                password.retain(|c| !c.is_whitespace());
            }
            let m = Mail { host, port, user: text(b["user"].as_str().unwrap_or_default(), "the user name", 200)?, password, from, from_name: rules::short(&text(b["from_name"].as_str().unwrap_or_default(), "the sender name", 80)?, 80) };
            accounts::check_mail(&m).await.map_err(told)?;
            sqlx::query("UPDATE hlp_settings SET email = $1").bind(s.vault.lock("email", &json!(m))).execute(&s.db).await.map_err(wrong)?;
        }
        _ => return Err(unknown()),
    }
    note(&s, &u, "connect", Uuid::nil(), json!({ "channel": channel })).await;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn disconnect(State(s): State<App>, u: AuthUser, Path(channel): Path<String>) -> ApiResult<StatusCode> {
    u.require_admin()?;
    match channel.as_str() {
        "whatsapp" => sqlx::query("UPDATE hlp_settings SET whatsapp = NULL"),
        "email" => sqlx::query("UPDATE hlp_settings SET email = NULL"),
        _ => return Err(unknown()),
    }.execute(&s.db).await.map_err(wrong)?;
    note(&s, &u, "disconnect", Uuid::nil(), json!({ "channel": channel })).await;
    Ok(StatusCode::NO_CONTENT)
}

/// One alert to everyone on the list of this channel, through the same way as real ones.
pub async fn test(State(s): State<App>, u: AuthUser, Path(channel): Path<String>) -> ApiResult<StatusCode> {
    u.require_admin()?;
    let set = load(&s).await?;
    let (to, on): (Vec<String>, bool) = match channel.as_str() {
        "whatsapp" => (set.data.phones.iter().map(|p| p.number.clone()).collect(), set.whatsapp.is_some()),
        "email" => (set.data.emails.clone(), set.email.is_some()),
        _ => return Err(unknown()),
    };
    if to.is_empty() {
        return Err(ApiError::validation(if channel == "email" { "Add an email address first." } else { "Add a phone number first." }));
    }
    let content = json!({ "subject": "Test: alerts of the help center arrive here", "heading": "It works", "title": "", "text": "This is a test. From now on you get a message like this when somebody asks for help.", "facts": [], "button": "Open the help center",
        "link": format!("{}/help/desk", set.data.address), "params": ["Test", rules::short(&u.name, 80), "Alerts arrive here", "This is a test. Nobody needs help right now."] });
    let mut db = s.db.acquire().await.map_err(wrong)?;
    for t in to {
        alerts::put(&mut db, None, &channel, &t, "test", &content, on).await?;
    }
    Ok(StatusCode::ACCEPTED)
}

/// Send one that was held or failed.
pub async fn again(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require_admin()?;
    let set = load(&s).await?;
    let channel: String = sqlx::query_scalar("SELECT channel FROM hlp_alerts WHERE id = $1 AND state IN ('held', 'failed')").bind(id).fetch_optional(&s.db).await.map_err(wrong)?.ok_or_else(|| ApiError::not_found("alert"))?;
    if !(if channel == "whatsapp" { set.whatsapp.is_some() } else { set.email.is_some() }) {
        return Err(ApiError::validation(if channel == "whatsapp" { "Connect WhatsApp first." } else { "Connect the mail server first." }));
    }
    sqlx::query("UPDATE hlp_alerts SET state = 'waiting', tries = 0, next_at = now(), error = '' WHERE id = $1").bind(id).execute(&s.db).await.map_err(wrong)?;
    Ok(StatusCode::ACCEPTED)
}
