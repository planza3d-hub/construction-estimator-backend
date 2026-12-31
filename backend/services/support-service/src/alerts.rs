//! What is told to whom, and the round that sends it.
//!
//! An alert is written in the same step as the request and sent afterwards, so
//! a slow or broken mail server never holds up the person who asks for help.
//! While nothing is connected, alerts to the owner are kept as `held`: the web
//! app shows what would have been sent. They are not sent later by themselves.

use std::time::Duration;

use serde_json::{Value, json};
use service_kit::ApiResult;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::rules::short;
use crate::settings::{self, Settings};
use crate::{App, wrong};

struct About {
    number: i64,
    key: String,
    kind: String,
    title: String,
    impact: String,
    name: String,
    email: String,
    signed_in: bool,
}

async fn about(db: &mut PgConnection, id: Uuid) -> ApiResult<About> {
    let r: (i64, String, String, String, String, String, String, bool) = sqlx::query_as("SELECT number, key, kind, title, impact, name, email, user_id IS NOT NULL FROM hlp_requests WHERE id = $1").bind(id).fetch_one(db).await.map_err(wrong)?;
    Ok(About { number: r.0, key: r.1, kind: r.2, title: r.3, impact: r.4, name: r.5, email: r.6, signed_in: r.7 })
}

fn kind_name(k: &str) -> &'static str {
    match k {
        "bug" => "Problem",
        "question" => "Question",
        "idea" => "Idea",
        _ => "Account",
    }
}

/// `new` or `reply`, to everyone on the list.
pub async fn tell_owner(s: &App, db: &mut PgConnection, id: Uuid, event: &str, words: &str) -> ApiResult<()> {
    let set = settings::load_on(s, db).await?;
    let a = about(db, id).await?;
    if (event == "reply" && !set.data.replies) || (set.data.only_blocked && a.impact != "blocked") {
        return Ok(());
    }
    let urgent = a.impact == "blocked";
    let what = if event == "new" { format!("{} #{}", kind_name(&a.kind), a.number) } else { format!("Reply to #{}", a.number) };
    let words = if words.is_empty() { "No description. Open the request to see it.".to_string() } else { short(words, 600) };
    let content = json!({
        "subject": format!("{}{what}: {}", if urgent { "[Urgent] " } else { "" }, short(&a.title, 110)),
        "heading": if event == "new" { format!("{} needs help", a.name) } else { format!("{} answered", a.name) },
        "tag": if urgent { "Cannot continue working" } else { "" },
        "title": a.title,
        "text": words,
        "facts": [["Request", format!("#{}", a.number)], ["From", a.name], ["Email", a.email]],
        "button": "Open the request",
        "link": format!("{}/help/desk?open={id}", set.data.address),
        "params": [format!("{}{what}", if urgent { "URGENT: " } else { "" }), short(&a.name, 80), short(&a.title, 160), short(&words, 300)],
    });
    for p in &set.data.phones {
        put(db, Some(id), "whatsapp", &p.number, event, &content, set.whatsapp.is_some()).await?;
    }
    for e in &set.data.emails {
        put(db, Some(id), "email", e, event, &content, set.email.is_some()).await?;
    }
    Ok(())
}

/// `got`, `answer` or `solved`, by mail to the person who asked. They also see
/// it in the app, so nothing is kept when no mail server is connected.
pub async fn tell_person(s: &App, db: &mut PgConnection, id: Uuid, event: &str, words: &str) -> ApiResult<()> {
    let set = settings::load_on(s, db).await?;
    let a = about(db, id).await?;
    if a.email.is_empty() || set.email.is_none() || !set.data.tell_person {
        return Ok(());
    }
    let link = if a.signed_in { format!("{}/help/{id}", set.data.address) } else { format!("{}/support/{}", set.data.address, a.key) };
    let (heading, text) = match event {
        // Anyone can type a stranger's address into the open form, so this one repeats nothing they wrote.
        "got" => ("We have your request", "Thank you. We read it now and answer as soon as we can. You can add pictures or more details at any time.".to_string()),
        "answer" => ("There is an answer for you", short(words, 1500)),
        _ => ("Your request is solved", if words.is_empty() { "We think this is settled. If not, just answer and we look at it again.".to_string() } else { short(words, 1500) }),
    };
    let content = json!({
        "subject": format!("{heading} (#{})", a.number),
        "heading": heading,
        "title": if event == "got" { String::new() } else { a.title },
        "text": text,
        "facts": [["Request", format!("#{}", a.number)]],
        "button": if event == "solved" { "Tell us how it was" } else { "Open my request" },
        "link": link,
    });
    put(db, Some(id), "email", &a.email, event, &content, true).await
}

pub async fn put(db: &mut PgConnection, request: Option<Uuid>, channel: &str, to: &str, event: &str, content: &Value, connected: bool) -> ApiResult<()> {
    sqlx::query("INSERT INTO hlp_alerts (id, request_id, channel, to_whom, event, content, state) VALUES ($1, $2, $3, $4, $5, $6, $7)")
        .bind(Uuid::new_v4()).bind(request).bind(channel).bind(to).bind(event).bind(content).bind(if connected { "waiting" } else { "held" }).execute(db).await.map_err(wrong)?;
    Ok(())
}

// ── sending ──

/// Minutes to wait after the first, second … try.
const PAUSES: [i32; 5] = [1, 5, 30, 120, 480];

pub struct Trouble {
    pub text: String,
    /// Trying again may help.
    pub again: bool,
}

/// Runs for as long as the service does. One copy of the service is enough;
/// with more, `SKIP LOCKED` keeps them off each other's alerts.
pub async fn work(s: App) {
    // cut off in the middle of sending: rather twice than never
    if let Err(e) = sqlx::query("UPDATE hlp_alerts SET state = 'waiting' WHERE state = 'sending'").execute(&s.db).await {
        tracing::error!(error = %e, "alerts left from before could not be taken up");
    }
    loop {
        match round(&s).await {
            Ok(true) => {}
            Ok(false) => tokio::time::sleep(Duration::from_secs(3)).await,
            Err(e) => {
                tracing::error!(error = %e.message, "alerts could not be read");
                tokio::time::sleep(Duration::from_secs(20)).await;
            }
        }
    }
}

async fn round(s: &App) -> ApiResult<bool> {
    let next: Option<(Uuid, String, String, Value, i32)> = sqlx::query_as(
        "UPDATE hlp_alerts SET state = 'sending', tries = tries + 1 WHERE id = (SELECT id FROM hlp_alerts WHERE state = 'waiting' AND next_at <= now() ORDER BY next_at LIMIT 1 FOR UPDATE SKIP LOCKED) RETURNING id, channel, to_whom, content, tries",
    ).fetch_optional(&s.db).await.map_err(wrong)?;
    let Some((id, channel, to, content, tries)) = next else { return Ok(false) };
    let set = settings::load(s).await?;
    match deliver(s, &set, &channel, &to, &content).await {
        Ok(()) => {
            sqlx::query("UPDATE hlp_alerts SET state = 'sent', sent_at = now(), error = '' WHERE id = $1").bind(id).execute(&s.db).await.map_err(wrong)?;
        }
        Err(t) => {
            tracing::warn!(channel, again = t.again, error = t.text, "an alert was not sent");
            let pause = PAUSES.get(tries as usize - 1).filter(|_| t.again);
            sqlx::query("UPDATE hlp_alerts SET state = CASE WHEN $2::int IS NULL THEN 'failed' ELSE 'waiting' END, next_at = now() + make_interval(mins => COALESCE($2, 0)), error = $3 WHERE id = $1").bind(id).bind(pause).bind(&t.text).execute(&s.db).await.map_err(wrong)?;
        }
    }
    Ok(true)
}

async fn deliver(s: &App, set: &Settings, channel: &str, to: &str, content: &Value) -> Result<(), Trouble> {
    let none = || Trouble { text: "It was disconnected before this could be sent.".into(), again: false };
    if channel == "whatsapp" { s.remote.whatsapp(set.whatsapp.as_ref().ok_or_else(none)?, to, content).await } else { crate::accounts::mail(set.email.as_ref().ok_or_else(none)?, to, content).await }
}
