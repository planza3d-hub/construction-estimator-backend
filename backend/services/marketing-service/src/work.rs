//! What runs by itself: fetching leads and figures, sending queued messages,
//! making queued calls and the follow-ups the company switched on.

use std::collections::HashMap;
use std::time::Duration as Wait;

use chrono::{DateTime, Duration, NaiveDateTime, TimeZone, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::accounts::{self, ready};
use crate::claude::{self, CallNotes, Outcome};
use crate::remote::{CallEnd, call_end, digits};
use crate::rules::{self, Settings, india};
use crate::store::{self, Db};
use crate::App;

const LOCK: i64 = 710200;

pub fn start(app: App) {
    let a = app.clone();
    tokio::spawn(async move {
        let mut ads: HashMap<&str, DateTime<Utc>> = HashMap::new();
        loop {
            if let Err(e) = turn(&a, &mut ads).await {
                tracing::error!(error = %e, "background work");
            }
            tokio::time::sleep(Wait::from_secs(a.pause)).await;
        }
    });
    tokio::spawn(async move {
        let mut tries: HashMap<Uuid, u8> = HashMap::new();
        loop {
            if let Err(e) = read_calls(&app, &mut tries).await {
                tracing::error!(error = %e, "call notes");
            }
            tokio::time::sleep(Wait::from_secs(app.pause)).await;
        }
    });
}

/// With several copies of the service only one works at a time, so nobody is
/// called or written to twice.
async fn turn(s: &App, ads: &mut HashMap<&'static str, DateTime<Utc>>) -> Db<()> {
    let mut lock = s.db.acquire().await?;
    if !sqlx::query_scalar::<_, bool>("SELECT pg_try_advisory_lock($1)").bind(LOCK).fetch_one(&mut *lock).await? {
        return Ok(());
    }
    let r = steps(s, ads).await;
    sqlx::query("SELECT pg_advisory_unlock($1)").bind(LOCK).execute(&mut *lock).await?;
    r
}

async fn steps(s: &App, ads: &mut HashMap<&'static str, DateTime<Utc>>) -> Db<()> {
    let now = Utc::now();
    for p in ["meta", "google"] {
        let last: Option<Option<DateTime<Utc>>> = sqlx::query_scalar("SELECT synced_at FROM mkt_connections WHERE provider = $1 AND status = 'connected'").bind(p).fetch_optional(&s.db).await?;
        let Some(last) = last else {
            ads.remove(p);
            continue;
        };
        if ads.get(p).is_none_or(|t| now - *t > Duration::minutes(45)) {
            // after a failure the next try comes with the next lead check
            if accounts::sync_ads(s, p, if ads.contains_key(p) { 30 } else { 90 }).await.is_ok() {
                ads.insert(p, now);
            }
        }
        if last.is_none_or(|t| now - t > Duration::minutes(5)) {
            let _ = accounts::sync_leads(s, p).await;
        }
    }
    let waiting: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM mkt_templates WHERE status IN ('PENDING', 'IN_APPEAL'))").fetch_one(&s.db).await?;
    if waiting && ads.get("templates").is_none_or(|t| now - *t > Duration::minutes(5)) {
        ads.insert("templates", now);
        let _ = accounts::sync_templates(s).await;
    }
    let settings = store::settings(&s.db).await?;
    follow_ups(s, &settings).await?;
    send_messages(s, &settings).await?;
    late_calls(s, &settings).await?;
    make_calls(s, &settings).await
}

// ── messages ──

async fn follow_ups(s: &App, set: &Settings) -> Db<()> {
    // Machines keep decent hours too.
    if !set.may_call_now(Utc::now()) && !set.auto_welcome {
        return Ok(());
    }
    if ready(s, "whatsapp").await.is_none() {
        return Ok(());
    }
    if let (true, Some(t)) = (set.auto_welcome, set.welcome_template) {
        let due: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM mkt_leads WHERE NOT welcomed AND NOT sample AND NOT do_not_contact AND phone IS NOT NULL AND stage = 'new' AND source NOT IN ('import', 'manual', 'whatsapp') AND created_at > now() - interval '1 day' LIMIT 50")
            .fetch_all(&s.db)
            .await?;
        for id in due {
            sqlx::query("UPDATE mkt_leads SET welcomed = TRUE WHERE id = $1").bind(id).execute(&s.db).await?;
            automatic(s, id, t, set).await?;
        }
    }
    if !set.may_call_now(Utc::now()) {
        return Ok(());
    }
    if let (true, Some(t)) = (set.auto_visit, set.visit_template) {
        let due: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM mkt_leads WHERE NOT visit_reminded AND NOT sample AND NOT do_not_contact AND stage NOT IN ('won', 'lost') AND site_visit_at BETWEEN now() + interval '1 hour' AND now() + interval '26 hours' LIMIT 50").fetch_all(&s.db).await?;
        for id in due {
            sqlx::query("UPDATE mkt_leads SET visit_reminded = TRUE WHERE id = $1").bind(id).execute(&s.db).await?;
            automatic(s, id, t, set).await?;
        }
    }
    if set.auto_sequence {
        for (i, step) in set.sequence.iter().enumerate() {
            // Only people who have not answered in any way, one message a day at most,
            // and nothing that is long overdue (the switch may be new).
            let due: Vec<Uuid> = sqlx::query_scalar(
                "SELECT id FROM mkt_leads l WHERE NOT sample AND NOT do_not_contact AND phone IS NOT NULL AND stage IN ('new', 'contacted') AND last_reply_at IS NULL AND sequence_step = $1 \
                 AND source NOT IN ('import', 'manual') AND enquired_at < now() - make_interval(days => $2) AND enquired_at > now() - make_interval(days => $2 + 3) \
                 AND NOT EXISTS (SELECT 1 FROM mkt_calls c WHERE c.lead_id = l.id AND c.status = 'connected') \
                 AND NOT EXISTS (SELECT 1 FROM mkt_messages m WHERE m.lead_id = l.id AND m.created_at > now() - interval '20 hours') LIMIT 50",
            )
            .bind(i as i32)
            .bind(step.after_days as i32)
            .fetch_all(&s.db)
            .await?;
            for id in due {
                sqlx::query("UPDATE mkt_leads SET sequence_step = $2 WHERE id = $1").bind(id).bind(i as i32 + 1).execute(&s.db).await?;
                if let Some(t) = step.template {
                    automatic(s, id, t, set).await?;
                }
            }
            // whoever missed this step goes on to the next one
            sqlx::query("UPDATE mkt_leads SET sequence_step = $1 + 1 WHERE sequence_step = $1 AND NOT sample AND enquired_at <= now() - make_interval(days => $2 + 3)").bind(i as i32).bind(step.after_days as i32).execute(&s.db).await?;
        }
    }
    Ok(())
}

async fn automatic(s: &App, lead: Uuid, template: Uuid, set: &Settings) -> Db<()> {
    let Some(c) = store::contact(&s.db, lead).await? else { return Ok(()) };
    if let Some(why) = rules::blocked(&c, set, Utc::now()) {
        tracing::info!(%lead, why, "automatic message skipped");
        return Ok(());
    }
    if let Err(why) = store::queue_template(&s.db, lead, template, set, "", None, None).await {
        store::log(&s.db, lead, "message", &format!("Automatic message not sent: {why}"), None).await?;
    }
    Ok(())
}

async fn send_messages(s: &App, set: &Settings) -> Db<()> {
    // Cut off while sending: it may have gone out, so it is never sent again.
    sqlx::query("UPDATE mkt_messages SET status = 'failed', error = 'It is not certain that this message was sent. Check in WhatsApp before you send it again.' WHERE status = 'sending' AND created_at < now() - interval '10 minutes'").execute(&s.db).await?;
    let Some(a) = ready(s, "whatsapp").await else { return Ok(()) };
    type Row = (Uuid, Uuid, String, Value, Option<String>, Option<String>, Option<DateTime<Utc>>);
    for _ in 0..200 {
        let next: Option<Row> = sqlx::query_as(
            "UPDATE mkt_messages m SET status = 'sending' FROM mkt_leads l WHERE l.id = m.lead_id AND m.id = (SELECT id FROM mkt_messages WHERE status = 'queued' ORDER BY created_at LIMIT 1) \
             RETURNING m.id, m.lead_id, m.text, m.fields, (SELECT name FROM mkt_templates t WHERE t.id = m.template_id), (SELECT language FROM mkt_templates t WHERE t.id = m.template_id), l.last_reply_at",
        )
        .fetch_optional(&s.db)
        .await?;
        let Some((id, lead, text, fields, template, language, last_reply)) = next else { return Ok(()) };
        let Some(c) = store::contact(&s.db, lead).await? else { continue };
        let refuse = if c.sample || c.do_not_contact || c.phone.is_none() {
            rules::blocked(&c, set, Utc::now())
        } else if template.is_none() && !rules::window_open(last_reply, Utc::now()) {
            Some("The 24 hours for a free answer are over. Send a template instead.")
        } else {
            None
        };
        if let Some(why) = refuse {
            message_failed(s, id, why).await?;
            continue;
        }
        let content = match &template {
            Some(name) => {
                let params: Vec<Value> = fields.as_array().into_iter().flatten().map(|v| json!({ "type": "text", "text": v })).collect();
                let parts = if params.is_empty() { json!([]) } else { json!([{ "type": "body", "parameters": params }]) };
                json!({ "type": "template", "template": { "name": name, "language": { "code": language }, "components": parts } })
            }
            None => json!({ "type": "text", "text": { "preview_url": true, "body": text } }),
        };
        match s.remote.wa_send(a.key("token"), a.get("number_id"), &c.phone.unwrap_or_default(), content).await {
            Ok(remote) => {
                sqlx::query("UPDATE mkt_messages SET status = 'sent', remote_id = NULLIF($2, '') WHERE id = $1").bind(id).bind(remote).execute(&s.db).await?;
                store::touched(&s.db, lead).await?;
            }
            Err(f) => {
                message_failed(s, id, &f.text).await?;
                if f.access {
                    accounts::failed(s, "whatsapp", &f).await;
                    return Ok(());
                }
            }
        }
        // WhatsApp allows more, but there is no hurry
        tokio::time::sleep(Wait::from_millis(100)).await;
    }
    Ok(())
}

async fn message_failed(s: &App, id: Uuid, why: &str) -> Db<()> {
    sqlx::query("UPDATE mkt_messages SET status = 'failed', error = $2 WHERE id = $1").bind(id).bind(why).execute(&s.db).await?;
    Ok(())
}

// ── calls ──

/// What the assistant knows during the call.
pub fn call_variables(lead: &Value, purpose: &str, points: &str, set: &Settings) -> Value {
    let get = |k: &str| lead[k].as_str().unwrap_or("").to_string();
    json!({
        "customer_name": if get("name") == "Unknown name" { String::new() } else { get("name") },
        "company": set.company, "agent_name": set.agent_name, "purpose": purpose,
        "requirement": get("requirement"), "city": get("city"),
        "services": set.services, "cities": set.cities, "price_note": set.price_note, "address": set.address, "company_phone": set.company_phone,
        "talking_points": points,
        "today": Utc::now().with_timezone(&india()).format("%A %-d %B %Y").to_string(),
    })
}

async fn make_calls(s: &App, set: &Settings) -> Db<()> {
    let now = Utc::now();
    let Some(a) = ready(s, "sarvam").await else { return Ok(()) };
    if !set.calls_declared || !set.may_call_now(now) {
        return Ok(());
    }
    let busy: i64 = sqlx::query_scalar("SELECT count(*) FROM mkt_calls WHERE status = 'dialing'").fetch_one(&s.db).await?;
    let free = (set.calls_at_once - busy).max(0);
    let due: Vec<(Uuid, Uuid, String, String)> = sqlx::query_as("SELECT id, lead_id, purpose, hook_key FROM mkt_calls WHERE status = 'queued' AND due_at <= now() ORDER BY due_at LIMIT $1").bind(free).fetch_all(&s.db).await?;
    for (id, lead, purpose, hook) in due {
        let Some(c) = store::contact(&s.db, lead).await? else { continue };
        let why = rules::blocked(&c, set, now).or(matches!(c.stage.as_str(), "won" | "lost").then_some("The lead is closed."));
        if let Some(why) = why {
            cancel_call(s, id, why).await?;
            continue;
        }
        let Some(row) = store::leads(&s.db, Some(lead)).await?.pop() else { continue };
        let script: Option<String> = sqlx::query_scalar("SELECT body FROM mkt_templates WHERE channel = 'call' AND status <> 'HIDDEN' AND moment = CASE $1 WHEN 'enquiry' THEN 'welcome' ELSE $1 END ORDER BY updated_at DESC LIMIT 1").bind(&purpose).fetch_optional(&s.db).await?;
        let points = script.and_then(|b| store::field_values(&b, &row, set, "").ok().and_then(|v| rules::fill(&b, |f| v.get(f).and_then(Value::as_str).unwrap_or("").into()).ok())).unwrap_or_default();
        // Marked before dialling: a crash in between must not ring twice.
        let taken = sqlx::query("UPDATE mkt_calls SET status = 'dialing', started_at = now() WHERE id = $1 AND status = 'queued'").bind(id).execute(&s.db).await?;
        if taken.rows_affected() == 0 {
            continue;
        }
        let back = s.public.as_ref().map(|p| format!("{p}/hooks/sarvam/{id}/{hook}"));
        let lang = row["language"].as_str().unwrap_or("Hindi");
        match s.remote.sarvam_call(&a.config, a.key("api_key"), &c.phone.unwrap_or_default(), lang, call_variables(&row, &purpose, &points, set), back).await {
            Ok(attempt) => {
                sqlx::query("UPDATE mkt_calls SET attempt_id = $2 WHERE id = $1").bind(id).bind(attempt).execute(&s.db).await?;
            }
            Err(f) if f.access => {
                sqlx::query("UPDATE mkt_calls SET status = 'queued', started_at = NULL WHERE id = $1").bind(id).execute(&s.db).await?;
                accounts::failed(s, "sarvam", &f).await;
                return Ok(());
            }
            Err(f) => {
                sqlx::query("UPDATE mkt_calls SET status = 'failed', reason = $2, ended_at = now() WHERE id = $1").bind(id).bind(&f.text).execute(&s.db).await?;
                store::log(&s.db, lead, "call", &format!("Call not made: {}", f.text), None).await?;
            }
        }
    }
    Ok(())
}

pub async fn cancel_call(s: &App, id: Uuid, why: &str) -> Db<bool> {
    Ok(sqlx::query("UPDATE mkt_calls SET status = 'cancelled', reason = $2, ended_at = now() WHERE id = $1 AND status = 'queued'").bind(id).bind(why).execute(&s.db).await?.rows_affected() > 0)
}

/// Calls whose notice did not come (no public address yet, or it got lost):
/// look the result up in Sarvam's own list.
async fn late_calls(s: &App, set: &Settings) -> Db<()> {
    let wait = if s.public.is_some() { 5 } else { 1 };
    let open: Vec<(Uuid, DateTime<Utc>, Option<String>)> =
        sqlx::query_as("SELECT c.id, c.started_at, l.phone FROM mkt_calls c JOIN mkt_leads l ON l.id = c.lead_id WHERE c.status = 'dialing' AND c.started_at < now() - make_interval(mins => $1) ORDER BY c.started_at").bind(wait).fetch_all(&s.db).await?;
    let Some(first) = open.first().map(|o| o.1) else { return Ok(()) };
    if let Some(a) = ready(s, "sarvam").await {
        match s.remote.sarvam_calls(&a.config, a.key("api_key"), first - Duration::minutes(1)).await {
            Ok(list) => {
                for (id, started, phone) in &open {
                    let phone = digits(phone.as_deref().unwrap_or(""));
                    let mine = list.iter().find(|v| {
                        let at = ["attempted_at", "start_datetime"].iter().find_map(|k| v[*k].as_str()).and_then(|t| DateTime::parse_from_rfc3339(t).ok());
                        let number = digits(v["user_contact"].as_str().unwrap_or(""));
                        number.len() >= 10 && phone.ends_with(&number[number.len() - 10..]) && at.is_some_and(|t| t.with_timezone(&Utc) >= *started - Duration::minutes(1))
                    });
                    if let Some(v) = mine {
                        finish_call(s, *id, call_end(v), set).await?;
                    }
                }
            }
            Err(f) if f.access => accounts::failed(s, "sarvam", &f).await,
            Err(_) => {}
        }
    }
    sqlx::query("UPDATE mkt_calls SET status = 'failed', reason = 'Sarvam gave no result for this call.', ended_at = now() WHERE status = 'dialing' AND started_at < now() - interval '75 minutes'").execute(&s.db).await?;
    Ok(())
}

/// Files the result once, whether it comes as a notice or from the list.
pub async fn finish_call(s: &App, id: Uuid, end: CallEnd, set: &Settings) -> Db<()> {
    let row: Option<(Uuid, i32, String)> = sqlx::query_as(
        "UPDATE mkt_calls SET status = $2, interaction_id = $3, seconds = $4, reason = $5, transcript = $6, ended_at = now() WHERE id = $1 AND status = 'dialing' RETURNING lead_id, try_no, purpose",
    )
    .bind(id)
    .bind(&end.status)
    .bind(&end.interaction_id)
    .bind(end.seconds.map(|x| x.round() as i32))
    .bind(&end.reason)
    .bind(&end.transcript)
    .fetch_optional(&s.db)
    .await?;
    let Some((lead, try_no, purpose)) = row else { return Ok(()) };
    if end.status == "connected" {
        store::touched(&s.db, lead).await?;
        let secs = end.seconds.unwrap_or(0.0).round() as i64;
        store::log(&s.db, lead, "call", &format!("The assistant talked with the customer ({}:{:02} min)", secs / 60, secs % 60), None).await?;
        if let Some(n) = notes_from_variables(&end.variables) {
            apply_notes(s, id, &n, None).await?;
        }
        return Ok(());
    }
    let word = match end.status.as_str() {
        "no_answer" => "No answer",
        "busy" => "The line was busy",
        _ => "The call could not be made",
    };
    let blocked = end.reason.as_deref().is_some_and(|r| ["ndnc", "dnd", "do not disturb"].iter().any(|w| r.to_lowercase().contains(w)));
    if blocked {
        store::log(&s.db, lead, "call", "The number is on the Do Not Disturb list, so automatic calls do not go through. Call this person yourself.", None).await?;
    } else if matches!(end.status.as_str(), "no_answer" | "busy") && try_no < set.call_tries {
        let at = set.next_call_time(Utc::now() + Duration::hours(set.retry_hours));
        store::queue_call(&s.db, lead, &purpose, try_no + 1, at, true).await?;
        store::log(&s.db, lead, "call", &format!("{word}. Next try {}", at.with_timezone(&india()).format("%-d %b, %-I:%M %P")), None).await?;
    } else {
        store::log(&s.db, lead, "call", &format!("{word} (try {try_no})"), None).await?;
    }
    if let (true, Some(t), true, false) = (set.auto_missed, set.missed_template, try_no == 1 && matches!(end.status.as_str(), "no_answer" | "busy"), blocked) {
        automatic(s, lead, t, set).await?;
    }
    Ok(())
}

/// The assistant can report its own result in variables of these names.
fn notes_from_variables(v: &Value) -> Option<CallNotes> {
    let outcome: Outcome = serde_json::from_value(v["outcome"].clone()).ok()?;
    let text = |k: &str| v[k].as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
    Some(CallNotes {
        summary: text("summary").unwrap_or_default(),
        outcome,
        budget: v["budget"].as_f64().or_else(|| rules::rupees(v["budget"].as_str()?)),
        city: None,
        requirement: None,
        visit_at: text("visit_at"),
        call_back_at: text("call_back_at"),
        concerns: vec![],
        to_do: vec![],
    })
}

/// "2026-03-14T11:00" in Indian time; only in the coming half year.
fn soon(t: &Option<String>) -> Option<DateTime<Utc>> {
    let t = t.as_deref()?.trim();
    let n = ["%Y-%m-%dT%H:%M", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%d %H:%M"].iter().find_map(|f| NaiveDateTime::parse_from_str(t, f).ok())?;
    let d = india().from_local_datetime(&n).single()?.with_timezone(&Utc);
    (d > Utc::now() && d < Utc::now() + Duration::days(180)).then_some(d)
}

/// Puts the result of a talk where the team works with it.
pub async fn apply_notes(s: &App, call: Uuid, n: &CallNotes, actor: Option<&str>) -> Db<()> {
    let outcome = json!(n.outcome);
    let lead: Option<Uuid> = sqlx::query_scalar("UPDATE mkt_calls SET outcome = $2, summary = COALESCE(NULLIF($3, ''), summary), details = $4 WHERE id = $1 RETURNING lead_id")
        .bind(call)
        .bind(outcome.as_str())
        .bind(&n.summary)
        .bind(json!({ "concerns": n.concerns, "to_do": n.to_do }))
        .fetch_optional(&s.db)
        .await?;
    let Some(lead) = lead else { return Ok(()) };
    let (visit, again) = (soon(&n.visit_at), soon(&n.call_back_at));
    sqlx::query(
        "UPDATE mkt_leads SET budget = COALESCE(budget, $2::float8::numeric), city = COALESCE(city, $3), requirement = COALESCE(requirement, $4), site_visit_at = COALESCE($5, site_visit_at), \
         visit_reminded = CASE WHEN $5::timestamptz IS NULL THEN visit_reminded ELSE FALSE END, follow_up_at = COALESCE($6, follow_up_at), follow_up_note = CASE WHEN $6::timestamptz IS NULL THEN follow_up_note ELSE 'Asked to be called again' END, \
         do_not_contact = do_not_contact OR $7, updated_at = now() WHERE id = $1",
    )
    .bind(lead)
    .bind(n.budget.filter(|b| (1e4..1e11).contains(b)))
    .bind(n.city.as_deref().filter(|x| !x.is_empty()))
    .bind(n.requirement.as_deref().filter(|x| !x.is_empty()))
    .bind(visit)
    .bind(again)
    .bind(n.outcome == Outcome::DoNotCall)
    .execute(&s.db)
    .await?;
    let stage: String = sqlx::query_scalar("SELECT stage FROM mkt_leads WHERE id = $1").bind(lead).fetch_one(&s.db).await?;
    let early = matches!(stage.as_str(), "new" | "contacted" | "qualified");
    let (to, reason) = match n.outcome {
        Outcome::SiteVisit => ("site_visit", None),
        Outcome::Interested if stage != "qualified" => ("qualified", None),
        Outcome::NotInterested => ("lost", Some("Not interested")),
        Outcome::WrongNumber => ("lost", Some("Wrong number")),
        Outcome::DoNotCall => ("lost", Some("Asked not to be contacted")),
        _ => ("", None),
    };
    if early && !to.is_empty() {
        store::set_stage(&s.db, lead, to, reason, actor).await?;
    }
    if !n.summary.is_empty() {
        store::log(&s.db, lead, "call", &n.summary, actor).await?;
    }
    Ok(())
}

/// Claude reads finished talks that have no notes yet.
async fn read_calls(s: &App, tries: &mut HashMap<Uuid, u8>) -> Db<()> {
    let Some(c) = &s.claude else { return Ok(()) };
    let open: Vec<(Uuid, Value)> =
        sqlx::query_as("SELECT c.id, c.transcript FROM mkt_calls c JOIN mkt_leads l ON l.id = c.lead_id WHERE c.status = 'connected' AND c.summary IS NULL AND NOT l.sample AND jsonb_array_length(c.transcript) > 1 AND c.ended_at > now() - interval '2 days' ORDER BY c.ended_at LIMIT 10").fetch_all(&s.db).await?;
    for (id, talk) in open {
        let n = tries.entry(id).or_default();
        if *n >= 3 {
            continue;
        }
        *n += 1;
        let text: String = talk.as_array().into_iter().flatten().map(|t| format!("{}: {}\n", t["who"].as_str().unwrap_or(""), t["text"].as_str().unwrap_or(""))).collect();
        let now = Utc::now().with_timezone(&india()).format("%A %Y-%m-%d %H:%M").to_string();
        match claude::call_notes(c, &now, &text).await {
            Ok(notes) => apply_notes(s, id, &notes, None).await?,
            Err(e) => tracing::warn!(call = %id, error = e.message, "no notes for this call"),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_from_a_talk() {
        let t = (Utc::now() + Duration::days(3)).with_timezone(&india()).format("%Y-%m-%dT%H:%M").to_string();
        assert!(soon(&Some(t)).is_some());
        assert!(soon(&Some("2020-01-01T10:00".into())).is_none() && soon(&Some("tomorrow".into())).is_none() && soon(&None).is_none());
        assert!(notes_from_variables(&json!({ "outcome": "interested", "budget": "50 lakh" })).is_some_and(|n| n.budget == Some(5e6)));
        assert!(notes_from_variables(&json!({ "outcome": "" })).is_none());
    }
}
