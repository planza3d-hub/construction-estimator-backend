//! Reads and writes that more than one part of the service needs.

use chrono::{DateTime, Utc};
use serde_json::{Map, Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::remote::Incoming;
use crate::rules::{self, Contact, Heat, Settings};
use crate::vault::random_word;

pub type Db<T> = Result<T, sqlx::Error>;

pub async fn first_run(db: &PgPool) -> Db<()> {
    sqlx::query("INSERT INTO mkt_settings (id, data, lead_key, google_key, meta_word) VALUES (1, $1, $2, $3, $4) ON CONFLICT DO NOTHING")
        .bind(json!(Settings::default()))
        .bind(random_word())
        .bind(random_word())
        .bind(random_word())
        .execute(db)
        .await?;
    let starters: Vec<Value> = serde_json::from_str(include_str!("starters.json")).expect("starters.json is valid");
    for t in starters {
        sqlx::query(
            "INSERT INTO mkt_templates (id, channel, moment, title, name, language, category, subject, body, footer, buttons, starter) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12) ON CONFLICT (starter) DO NOTHING",
        )
        .bind(Uuid::new_v4())
        .bind(t["channel"].as_str())
        .bind(t["moment"].as_str())
        .bind(t["title"].as_str())
        .bind(t["name"].as_str())
        .bind(t["language"].as_str().unwrap_or("en"))
        .bind(t["category"].as_str())
        .bind(t["subject"].as_str())
        .bind(t["body"].as_str())
        .bind(t["footer"].as_str())
        .bind(if t["buttons"].is_array() { t["buttons"].clone() } else { json!([]) })
        .bind(t["key"].as_str())
        .execute(db)
        .await?;
    }
    Ok(())
}

pub async fn settings(db: &PgPool) -> Db<Settings> {
    let v: Value = sqlx::query_scalar("SELECT data FROM mkt_settings").fetch_one(db).await?;
    Ok(serde_json::from_value(v).unwrap_or_else(|e| {
        tracing::error!(error = %e, "saved settings are not readable, using the defaults");
        Settings::default()
    }))
}

pub async fn log(db: &PgPool, lead: Uuid, kind: &str, text: &str, actor: Option<&str>) -> Db<()> {
    sqlx::query("INSERT INTO mkt_activities (id, lead_id, kind, text, actor, created_at) VALUES ($1, $2, $3, $4, $5, clock_timestamp())")
        .bind(Uuid::new_v4())
        .bind(lead)
        .bind(kind)
        .bind(text)
        .bind(actor)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn contact(db: &PgPool, lead: Uuid) -> Db<Option<Contact>> {
    let row: Option<(Option<String>, DateTime<Utc>, bool, bool, bool, bool, String)> =
        sqlx::query_as("SELECT phone, enquired_at, source NOT IN ('import', 'manual', 'referral', 'walk_in') OR enquired_at > created_at, consent, do_not_contact, sample, stage FROM mkt_leads WHERE id = $1").bind(lead).fetch_optional(db).await?;
    Ok(row.map(|(phone, enquired_at, came, consent, do_not_contact, sample, stage)| Contact { phone, enquired_at, came, consent, do_not_contact, sample, stage }))
}

/// Example data goes as soon as something real arrives, so the two never mix.
pub async fn drop_example(db: &PgPool) -> Db<()> {
    sqlx::query("DELETE FROM mkt_leads WHERE sample").execute(db).await?;
    sqlx::query("DELETE FROM mkt_campaigns WHERE sample").execute(db).await?;
    Ok(())
}

pub struct Added {
    pub lead: Uuid,
    /// False when the person was already in the list, or this enquiry was.
    pub new: bool,
}

/// Files an enquiry: one person stays one lead, however often they write.
pub async fn add_enquiry(db: &PgPool, e: &Incoming, s: &Settings) -> Db<Added> {
    let p = rules::person(&e.answers);
    let mut tx = db.begin().await?;
    // The same lead can come as a notice and from the regular check at once.
    sqlx::query("SELECT pg_advisory_xact_lock(710201)").execute(&mut *tx).await?;
    if let Some(lead) = sqlx::query_scalar::<_, Uuid>("SELECT lead_id FROM mkt_enquiries WHERE external_id = $1").bind(&e.id).fetch_optional(&mut *tx).await? {
        return Ok(Added { lead, new: false });
    }
    let at = e.at.unwrap_or_else(Utc::now).min(Utc::now());
    let known: Option<Uuid> = match &p.phone {
        Some(n) => sqlx::query_scalar("SELECT id FROM mkt_leads WHERE phone = $1").bind(n).fetch_optional(&mut *tx).await?,
        None => None,
    };
    let campaign: Option<Uuid> = match &e.campaign {
        Some(c) => sqlx::query_scalar("SELECT id FROM mkt_campaigns WHERE external_id = $1 AND NOT sample LIMIT 1").bind(c).fetch_optional(&mut *tx).await?,
        None => None,
    };
    let lead = match known {
        Some(id) => {
            sqlx::query(
                "UPDATE mkt_leads SET enquired_at = GREATEST(enquired_at, $2), email = COALESCE(email, $3), city = COALESCE(city, $4), requirement = COALESCE($5, requirement), \
                 budget = COALESCE($6::float8::numeric, budget), answers = answers || $7, stage = CASE WHEN stage = 'lost' THEN 'new' ELSE stage END, \
                 lost_reason = CASE WHEN stage = 'lost' THEN NULL ELSE lost_reason END, campaign_id = COALESCE(campaign_id, $8), updated_at = now() WHERE id = $1",
            )
            .bind(id)
            .bind(at)
            .bind(&p.email)
            .bind(&p.city)
            .bind(&p.requirement)
            .bind(p.budget)
            .bind(Value::Object(e.answers.clone()))
            .bind(campaign)
            .execute(&mut *tx)
            .await?;
            id
        }
        None => {
            let owner = if s.share_leads && !s.team.is_empty() {
                let n: i64 = sqlx::query_scalar("SELECT count(*) FROM mkt_leads WHERE NOT sample").fetch_one(&mut *tx).await?;
                s.team.get(n as usize % s.team.len()).map(|m| m.name.clone())
            } else {
                None
            };
            let id = Uuid::new_v4();
            sqlx::query(
                "INSERT INTO mkt_leads (id, name, phone, email, city, requirement, budget, source, campaign_id, answers, owner, language, enquired_at, created_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7::float8::numeric, $8, $9, $10, $11, $12, $13, $13)",
            )
            .bind(id)
            .bind(if p.name.is_empty() { "Unknown name" } else { &p.name })
            .bind(&p.phone)
            .bind(&p.email)
            .bind(&p.city)
            .bind(&p.requirement)
            .bind(p.budget)
            .bind(&e.source)
            .bind(campaign)
            .bind(Value::Object(e.answers.clone()))
            .bind(owner)
            .bind(&s.language)
            .bind(at)
            .execute(&mut *tx)
            .await?;
            id
        }
    };
    sqlx::query("INSERT INTO mkt_enquiries (external_id, lead_id, created_at) VALUES ($1, $2, $3)").bind(&e.id).bind(lead).bind(at).execute(&mut *tx).await?;
    let text = if known.is_some() { format!("Enquired again through {}", place(&e.source)) } else {
        match e.source.as_str() {
            "manual" => "Added by the team".into(),
            "import" => "Added from an imported list".into(),
            _ => format!("Enquiry from {}", place(&e.source)),
        }
    };
    sqlx::query("INSERT INTO mkt_activities (id, lead_id, kind, text, created_at) VALUES ($1, $2, 'enquiry', $3, $4)").bind(Uuid::new_v4()).bind(lead).bind(text).bind(at).execute(&mut *tx).await?;
    tx.commit().await?;
    drop_example(db).await?;
    // An old enquiry read in with the first connection is no reason to ring now.
    if known.is_none() && s.auto_call && p.phone.is_some() && Utc::now() - at < chrono::Duration::days(1) {
        queue_call(db, lead, "enquiry", 1, s.next_call_time(Utc::now() + chrono::Duration::minutes(s.call_after_minutes)), true).await?;
    }
    Ok(Added { lead, new: known.is_none() })
}

pub fn place(source: &str) -> &str {
    match source {
        "facebook" => "Facebook",
        "instagram" => "Instagram",
        "youtube" => "YouTube",
        "google" => "Google",
        "website" => "the website",
        "whatsapp" => "WhatsApp",
        "referral" => "a referral",
        "walk_in" => "a walk-in",
        "portal" => "a property portal",
        "import" => "a list",
        _ => "the team",
    }
}

/// One open call for one lead. None when there is one already.
pub async fn queue_call(db: &PgPool, lead: Uuid, purpose: &str, try_no: i32, due: DateTime<Utc>, automatic: bool) -> Db<Option<Uuid>> {
    sqlx::query_scalar(
        "INSERT INTO mkt_calls (id, lead_id, purpose, try_no, due_at, hook_key, automatic) \
         SELECT $1, $2, $3, $4, $5, $6, $7 WHERE NOT EXISTS (SELECT 1 FROM mkt_calls WHERE lead_id = $2 AND status IN ('queued', 'dialing')) RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(lead)
    .bind(purpose)
    .bind(try_no)
    .bind(due)
    .bind(random_word())
    .bind(automatic)
    .fetch_optional(db)
    .await
}

/// Leads as the web app shows them, newest first; one when `id` is given.
pub async fn leads(db: &PgPool, id: Option<Uuid>) -> Db<Vec<Value>> {
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT to_jsonb(l) || jsonb_build_object( \
            'campaign', c.name, \
            'unread', EXISTS (SELECT 1 FROM mkt_messages m WHERE m.lead_id = l.id AND m.incoming AND m.created_at > COALESCE(l.read_at, 'epoch')), \
            'last_call', (SELECT jsonb_build_object('id', k.id, 'status', k.status, 'outcome', k.outcome, 'due_at', k.due_at) FROM mkt_calls k WHERE k.lead_id = l.id ORDER BY k.created_at DESC LIMIT 1), \
            'heat', jsonb_build_object( \
                'has_phone', l.phone IS NOT NULL, 'budget', l.budget, 'requirement', l.requirement IS NOT NULL, 'city', l.city IS NOT NULL, \
                'replied', l.last_reply_at IS NOT NULL, \
                'talked', EXISTS (SELECT 1 FROM mkt_calls k WHERE k.lead_id = l.id AND k.status = 'connected'), \
                'outcome', (SELECT k.outcome FROM mkt_calls k WHERE k.lead_id = l.id AND k.outcome IS NOT NULL ORDER BY k.created_at DESC LIMIT 1), \
                'site_visit', l.site_visit_at IS NOT NULL OR l.stage = 'site_visit', 'quoted', l.stage = 'quoted', \
                'no_answers', (SELECT count(*) FROM mkt_calls k WHERE k.lead_id = l.id AND k.status IN ('no_answer', 'busy')), \
                'days_quiet', floor(extract(epoch FROM now() - GREATEST(l.enquired_at, l.last_reply_at, l.last_contact_at)) / 86400)::int, \
                'do_not_contact', l.do_not_contact)) \
         FROM mkt_leads l LEFT JOIN mkt_campaigns c ON c.id = l.campaign_id \
         WHERE $1::uuid IS NULL OR l.id = $1 ORDER BY l.enquired_at DESC LIMIT 5000",
    )
    .bind(id)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(with_score).collect())
}

fn with_score(mut v: Value) -> Value {
    let h: Heat = serde_json::from_value(v["heat"].take()).unwrap_or_default();
    let (score, why) = rules::score(&h);
    if let Some(o) = v.as_object_mut() {
        o.remove("heat");
        o.insert("score".into(), json!(score));
        o.insert("why".into(), json!(why));
    }
    v
}

/// Moves a lead forward or to lost, never silently back.
pub async fn set_stage(db: &PgPool, lead: Uuid, stage: &str, reason: Option<&str>, actor: Option<&str>) -> Db<()> {
    let changed = sqlx::query("UPDATE mkt_leads SET stage = $2, lost_reason = CASE WHEN $2 = 'lost' THEN $3 END, updated_at = now() WHERE id = $1 AND stage <> $2").bind(lead).bind(stage).bind(reason).execute(db).await?;
    if changed.rows_affected() > 0 {
        let to = stage_name(stage);
        log(db, lead, "stage", &match reason { Some(r) => format!("Moved to {to}: {r}"), None => format!("Moved to {to}") }, actor).await?;
    }
    Ok(())
}

pub fn stage_name(s: &str) -> &str {
    match s {
        "new" => "New",
        "contacted" => "Contacted",
        "qualified" => "Interested",
        "site_visit" => "Site visit",
        "quoted" => "Quotation",
        "won" => "Won",
        "lost" => "Lost",
        _ => s,
    }
}

pub async fn touched(db: &PgPool, lead: Uuid) -> Db<()> {
    sqlx::query("UPDATE mkt_leads SET first_contact_at = COALESCE(first_contact_at, now()), last_contact_at = now(), stage = CASE WHEN stage = 'new' THEN 'contacted' ELSE stage END, updated_at = now() WHERE id = $1")
        .bind(lead)
        .execute(db)
        .await?;
    Ok(())
}

/// Values for the fields of a template. An empty one names the field that is missing.
pub fn field_values(body: &str, lead: &Value, s: &Settings, extra: &str) -> Result<Map<String, Value>, String> {
    let text = |k: &str| lead[k].as_str().unwrap_or("").trim().to_string();
    let mut out = Map::new();
    for f in rules::fields(body)? {
        let v = match f {
            "name" => Some(text("name")).filter(|n| n != "Unknown name").unwrap_or_else(|| "Sir/Madam".into()),
            "company" => s.company.clone(),
            "requirement" | "project" => Some(text("requirement")).filter(|r| !r.is_empty()).unwrap_or_else(|| "your project".into()),
            "city" => Some(text("city")).filter(|c| !c.is_empty()).unwrap_or_else(|| s.cities.clone()),
            "agent" => Some(text("owner")).filter(|o| !o.is_empty()).unwrap_or_else(|| s.agent_name.clone()),
            "phone" => s.company_phone.clone(),
            "website" => s.website.clone(),
            "address" => s.address.clone(),
            "visit_time" => lead["site_visit_at"].as_str().and_then(|t| DateTime::parse_from_rfc3339(t).ok()).map(|t| t.with_timezone(&rules::india()).format("%A %-d %B, %-I:%M %P").to_string()).unwrap_or_default(),
            "amount" => lead["deal_value"].as_f64().map(rupee_text).unwrap_or_default(),
            _ => extra.trim().to_string(),
        };
        if v.trim().is_empty() {
            let say = match f {
                "visit_time" => "This message needs a site visit date. Set it on the lead first.",
                "amount" => "This message needs an amount. Enter the deal value on the lead first.",
                "offer" => "Write the offer first.",
                "city" => "This message needs a city. Enter it on the lead or in the company details.",
                _ => return Err(format!("Fill in your company's {} under Set up first.", if f == "company" { "name" } else { f })),
            };
            return Err(say.into());
        }
        // WhatsApp refuses line breaks inside a field
        out.insert(f.to_string(), json!(v.split_whitespace().collect::<Vec<_>>().join(" ")));
    }
    Ok(out)
}

/// ₹48,50,000
pub fn rupee_text(v: f64) -> String {
    let d = format!("{:.0}", v.abs());
    let (head, tail) = d.split_at(d.len().saturating_sub(3));
    let mut parts = vec![];
    let mut h = head;
    while h.len() > 2 {
        let (a, b) = h.split_at(h.len() - 2);
        parts.insert(0, b);
        h = a;
    }
    if !h.is_empty() {
        parts.insert(0, h);
    }
    parts.push(tail);
    format!("₹{}", parts.join(","))
}

/// Puts a template message in the queue; the sender works it off.
pub async fn queue_template(db: &PgPool, lead: Uuid, template: Uuid, s: &Settings, extra: &str, broadcast: Option<Uuid>, actor: Option<&str>) -> Result<Uuid, String> {
    let oops = |e: sqlx::Error| {
        tracing::error!(error = %e, "message was not queued");
        "The message could not be saved.".to_string()
    };
    let t: Option<(String, String)> = sqlx::query_as("SELECT body, status FROM mkt_templates WHERE id = $1 AND channel = 'whatsapp'").bind(template).fetch_optional(db).await.map_err(oops)?;
    let (body, status) = t.ok_or("This template no longer exists.")?;
    if status != "APPROVED" {
        return Err("WhatsApp has not approved this template yet.".into());
    }
    let row = leads(db, Some(lead)).await.map_err(oops)?.pop().ok_or("This lead no longer exists.")?;
    let values = field_values(&body, &row, s, extra)?;
    let value = |f: &str| values.get(f).and_then(Value::as_str).unwrap_or("").to_string();
    let text = rules::fill(&body, value)?;
    let params: Vec<Value> = rules::fields(&body)?.into_iter().map(|f| values[f].clone()).collect();
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO mkt_messages (id, lead_id, broadcast_id, template_id, incoming, text, fields, actor) VALUES ($1, $2, $3, $4, FALSE, $5, $6, $7)")
        .bind(id)
        .bind(lead)
        .bind(broadcast)
        .bind(template)
        .bind(text)
        .bind(Value::Array(params))
        .bind(actor)
        .execute(db)
        .await
        .map_err(oops)?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_rupees() {
        for (v, t) in [(4850000.0, "₹48,50,000"), (950.0, "₹950"), (12345678.0, "₹1,23,45,678"), (50000.0, "₹50,000")] {
            assert_eq!(rupee_text(v), t);
        }
    }

    #[test]
    fn fields_need_values() {
        let s = Settings { company: "Shree".into(), ..Default::default() };
        let lead = json!({ "name": "Asha", "site_visit_at": "2026-03-14T05:30:00+00:00" });
        let v = field_values("{{name}} {{company}} {{visit_time}} {{requirement}}", &lead, &s, "").unwrap();
        assert_eq!((v["visit_time"].as_str(), v["requirement"].as_str()), (Some("Saturday 14 March, 11:00 am"), Some("your project")));
        assert!(field_values("{{amount}}", &lead, &s, "").unwrap_err().contains("deal value"));
        assert!(field_values("{{website}}", &lead, &s, "").unwrap_err().contains("website"));
    }

    #[test]
    fn starters_are_sound() {
        let all: Vec<Value> = serde_json::from_str(include_str!("starters.json")).unwrap();
        let mut keys = std::collections::HashSet::new();
        for t in &all {
            let key = t["key"].as_str().unwrap();
            assert!(keys.insert(key), "{key} twice");
            let body = t["body"].as_str().unwrap();
            rules::fields(body).unwrap_or_else(|e| panic!("{key}: {e}"));
            if t["channel"] == "whatsapp" {
                rules::check_whatsapp(t["name"].as_str().unwrap(), body, t["footer"].as_str().unwrap_or(""), t["category"].as_str().unwrap()).unwrap_or_else(|e| panic!("{key}: {e}"));
            }
        }
        assert!(all.len() > 40);
    }
}
