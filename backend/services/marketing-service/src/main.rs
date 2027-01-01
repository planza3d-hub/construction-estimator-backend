//! Marketing service – ads, leads, calls by an assistant, WhatsApp and texts.
//! Owns every `mkt_` table. Works without any account connected: leads can be
//! typed in, imported or sent by the website, and nothing leaves this service
//! until an account is connected and a person sends or switches it on.

mod accounts;
mod art;
mod channels;
mod claude;
mod director;
mod example;
mod hooks;
mod publish;
mod remote;
mod rules;
mod store;
mod studio;
mod vault;
mod work;

use std::sync::Arc;
use std::time::Duration as Wait;

use anthropic::{Client, ClientBuilder};
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::{Do, InternalCall, ApiError, ApiResult, AuthUser, Keys, ServiceClient, WithKeys, env_or};
use uuid::Uuid;

use crate::accounts::{Account, load, ready};
use crate::remote::{Fault, Incoming, Remote};
use crate::rules::{Settings, blocked, india};

#[derive(Clone)]
pub struct App {
    db: sqlx::PgPool,
    keys: Keys,
    projects: ServiceClient,
    remote: Remote,
    vault: vault::Vault,
    claude: Option<Client>,
    google: Arc<tokio::sync::Mutex<Option<(String, DateTime<Utc>)>>>,
    /// Address of the API as the internet sees it, `https://…/api/v1`.
    public: Option<String>,
    /// The same as the user's browser sees it.
    api: String,
    web_app: String,
    /// Seconds between two rounds of background work.
    pause: u64,
}

impl WithKeys for App {
    fn keys(&self) -> &Keys {
        &self.keys
    }
}

impl App {
    fn google_back(&self) -> String {
        format!("{}/hooks/google/callback", self.api)
    }
}

pub fn wrong(e: sqlx::Error) -> ApiError {
    ApiError::internal(e)
}

impl From<Fault> for ApiError {
    fn from(f: Fault) -> Self {
        ApiError::new(StatusCode::BAD_GATEWAY, if f.access { "account_access" } else { "account_answer" }, f.text)
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let keys = service_kit::init()?;
    let db = database::connect("marketing", 8).await?;
    store::first_run(&db).await?;
    let claude = if env_or("ANTHROPIC_API_KEY", "").is_empty() { None } else { Some(ClientBuilder::from_env().timeout(Wait::from_secs(175)).total_timeout(Wait::from_secs(190)).build()?) };
    let public = Some(env_or("PUBLIC_API_URL", "").trim_end_matches('/').to_string()).filter(|u| u.starts_with("https://") && !u.starts_with("https:///"));
    let app = App {
        projects: ServiceClient::new("projects", "PROJECTS_URL", "http://127.0.0.1:8102", &keys)?,
        remote: Remote::new()?,
        vault: vault::Vault::new(&keys.internal),
        google: Default::default(),
        api: public.clone().unwrap_or_else(|| format!("http://localhost:{}/api/v1", env_or("GATEWAY_PORT", "8080"))),
        public,
        web_app: env_or("CORS_ORIGINS", "http://localhost:3030").split(',').next().unwrap_or_default().trim().trim_end_matches('/').to_string(),
        pause: env_or("MARKETING_PAUSE_SECS", "15").parse()?,
        db,
        keys,
        claude,
    };
    work::start(app.clone());
    publish::start(app.clone());
    let m = "/api/v1/marketing";
    let p = |x: &str| format!("{m}/{x}");
    let hooks = Router::new()
        .route("/internal/leads", post(visit_lead))
        .route("/api/v1/hooks/meta", get(hooks::meta_hello).post(hooks::meta))
        .route("/api/v1/hooks/google", post(hooks::google))
        .route("/api/v1/hooks/google/callback", get(hooks::google_back))
        .route("/api/v1/hooks/sarvam/{id}/{key}", post(hooks::sarvam))
        .route("/api/v1/hooks/lead/{key}", post(hooks::lead))
        .route("/api/v1/hooks/media/{id}/{key}", get(studio::public_media))
        .layer(DefaultBodyLimit::max(1024 * 1024));
    let router = Router::new()
        .route(&p("overview"), get(overview))
        .route(&p("advice"), post(advice))
        .route(&p("campaigns"), get(campaigns))
        .route(&p("campaigns/{id}"), patch(switch_campaign))
        .route(&p("leads"), get(leads).post(add_lead))
        .route(&p("leads/import"), post(import_leads))
        .route(&p("leads/{id}"), get(lead).patch(change_lead).delete(delete_lead))
        .route(&p("leads/{id}/notes"), post(add_note))
        .route(&p("leads/{id}/messages"), post(send_message))
        .route(&p("leads/{id}/text"), post(filled_text))
        .route(&p("leads/{id}/reply"), post(suggest_reply))
        .route(&p("leads/{id}/read"), post(mark_read))
        .route(&p("calls"), get(calls).post(call_leads))
        .route(&p("calls/{id}"), get(call).patch(call_result).delete(stop_call))
        .route(&p("calls/{id}/recording"), get(recording))
        .route(&p("assistant"), get(assistant))
        .route(&p("chats"), get(chats))
        .route(&p("broadcasts"), get(broadcasts).post(broadcast))
        .route(&p("templates"), get(templates).post(save_template))
        .route(&p("templates/{id}"), delete(delete_template))
        .route(&p("templates/{id}/submit"), post(submit_template))
        .route(&p("write"), post(write))
        .route(&p("settings"), get(get_settings).put(put_settings))
        .route(&p("connections"), get(connections))
        .route(&p("connections/{provider}"), post(connect).delete(disconnect))
        .route(&p("sync"), post(sync))
        .route(&p("example"), post(load_example).delete(remove_example))
        .merge(studio::routes())
        .merge(hooks)
        .with_state(app);
    service_kit::serve("marketing", "MARKETING_PORT", 8107, router).await
}

/// Record in the audit log (owned by the projects service).
async fn audit(s: &App, u: &AuthUser, action: &str, entity: &str, id: &str, detail: Value) {
    let body = json!({ "actor": u.id, "action": action, "entity": entity, "entity_id": id, "detail": detail });
    if let Err(e) = s.projects.post::<Value>("/internal/audit", &body).await {
        tracing::error!(error = %e.message, action, "audit entry was not recorded");
    }
}

async fn settings(s: &App) -> ApiResult<Settings> {
    store::settings(&s.db).await.map_err(wrong)
}

// ── overview ──

#[derive(Deserialize)]
struct Period {
    days: Option<i32>,
}
impl Period {
    fn days(&self) -> i32 {
        self.days.unwrap_or(30).clamp(1, 365)
    }
}

/// All figures of the first page. Days are Indian days, today included. The
/// period before has the same length.
async fn figures(s: &App, days: i32) -> ApiResult<Value> {
    sqlx::query_scalar(
        "WITH d AS (SELECT (now() AT TIME ZONE 'Asia/Kolkata')::date AS today), \
         span AS (SELECT today - $1 + 1 AS a, today AS b, today - 2 * $1 + 1 AS a0, today - $1 AS b0 FROM d), \
         l AS (SELECT m.*, (enquired_at AT TIME ZONE 'Asia/Kolkata')::date AS eday, (created_at AT TIME ZONE 'Asia/Kolkata')::date AS cday FROM mkt_leads m), \
         cur AS (SELECT l.* FROM l, span WHERE cday BETWEEN a AND b), \
         ads AS (SELECT x.* FROM mkt_ad_days x, span WHERE day BETWEEN a AND b), \
         src AS (SELECT DISTINCT source AS k FROM cur UNION SELECT platform FROM ads) \
         SELECT jsonb_build_object( \
           'from', (SELECT a FROM span), 'to', (SELECT b FROM span), \
           'spend', (SELECT COALESCE(sum(spend), 0) FROM ads), \
           'spend_before', (SELECT COALESCE(sum(spend), 0) FROM mkt_ad_days, span WHERE day BETWEEN a0 AND b0), \
           'leads', (SELECT count(*) FROM cur), \
           'ad_leads', (SELECT count(*) FROM cur WHERE source IN ('facebook', 'instagram', 'youtube', 'google')), \
           'leads_before', (SELECT count(*) FROM l, span WHERE cday BETWEEN a0 AND b0), \
           'ad_leads_before', (SELECT count(*) FROM l, span WHERE cday BETWEEN a0 AND b0 AND source IN ('facebook', 'instagram', 'youtube', 'google')), \
           'won', (SELECT count(*) FROM cur WHERE stage = 'won'), \
           'won_value', (SELECT COALESCE(sum(deal_value), 0) FROM cur WHERE stage = 'won'), \
           'open_value', (SELECT COALESCE(sum(COALESCE(deal_value, budget)), 0) FROM l WHERE stage IN ('qualified', 'site_visit', 'quoted')), \
           'answer_minutes', (SELECT round(percentile_cont(0.5) WITHIN GROUP (ORDER BY extract(epoch FROM first_contact_at - created_at) / 60)) FROM cur WHERE first_contact_at >= created_at), \
           'calls', (SELECT count(*) FROM mkt_calls k, span WHERE k.status IN ('connected', 'no_answer', 'busy', 'failed') AND (k.created_at AT TIME ZONE 'Asia/Kolkata')::date BETWEEN a AND b), \
           'talks', (SELECT count(*) FROM mkt_calls k, span WHERE k.status = 'connected' AND (k.created_at AT TIME ZONE 'Asia/Kolkata')::date BETWEEN a AND b), \
           'stages', (SELECT COALESCE(jsonb_object_agg(stage, n), '{}') FROM (SELECT stage, count(*) AS n FROM cur GROUP BY stage) x), \
           'days', (SELECT jsonb_agg(jsonb_build_object('day', g::date, \
                'spend', (SELECT COALESCE(sum(spend), 0) FROM ads WHERE day = g::date), \
                'leads', (SELECT count(*) FROM cur WHERE cday = g::date)) ORDER BY g) FROM span, generate_series(a, b, interval '1 day') g), \
           'sources', (SELECT COALESCE(jsonb_agg(x ORDER BY (x->>'leads')::int DESC, x->>'source'), '[]') FROM (SELECT jsonb_build_object('source', k, \
                'spend', (SELECT COALESCE(sum(spend), 0) FROM ads WHERE platform = k), \
                'leads', (SELECT count(*) FROM cur WHERE source = k), \
                'good', (SELECT count(*) FROM cur WHERE source = k AND stage IN ('qualified', 'site_visit', 'quoted', 'won')), \
                'won', (SELECT count(*) FROM cur WHERE source = k AND stage = 'won'), \
                'won_value', (SELECT COALESCE(sum(deal_value), 0) FROM cur WHERE source = k AND stage = 'won')) AS x FROM src) y))",
    )
    .bind(days)
    .fetch_one(&s.db)
    .await
    .map_err(wrong)
}

async fn overview(State(s): State<App>, u: AuthUser, Query(q): Query<Period>) -> ApiResult<Json<Value>> {
    u.require(Do::SeeMarketing)?;
    let mut v = figures(&s, q.days()).await?;
    let extra: Value = sqlx::query_scalar(
        "SELECT jsonb_build_object( \
           'sample', EXISTS (SELECT 1 FROM mkt_leads WHERE sample) OR EXISTS (SELECT 1 FROM mkt_campaigns WHERE sample), \
           'empty', NOT EXISTS (SELECT 1 FROM mkt_leads) AND NOT EXISTS (SELECT 1 FROM mkt_campaigns), \
           'connected', (SELECT COALESCE(jsonb_agg(provider), '[]') FROM mkt_connections WHERE status = 'connected'), \
           'currency', (SELECT config->>'currency' FROM mkt_connections WHERE provider IN ('meta', 'google') AND config->>'currency' <> '' ORDER BY provider DESC LIMIT 1), \
           'waiting', (SELECT count(*) FROM mkt_leads WHERE stage = 'new' AND first_contact_at IS NULL AND NOT do_not_contact AND created_at < now() - interval '15 minutes'), \
           'overdue', (SELECT count(*) FROM mkt_leads WHERE follow_up_at < now() AND stage NOT IN ('won', 'lost')), \
           'visits', (SELECT COALESCE(jsonb_agg(jsonb_build_object('id', id, 'name', name, 'at', site_visit_at, 'owner', owner) ORDER BY site_visit_at), '[]') FROM (SELECT * FROM mkt_leads WHERE site_visit_at BETWEEN now() - interval '1 hour' AND now() + interval '7 days' AND stage NOT IN ('won', 'lost') ORDER BY site_visit_at LIMIT 6) x), \
           'unread', (SELECT count(*) FROM mkt_leads l WHERE EXISTS (SELECT 1 FROM mkt_messages m WHERE m.lead_id = l.id AND m.incoming AND m.created_at > COALESCE(l.read_at, 'epoch'))), \
           'broken', (SELECT COALESCE(jsonb_agg(jsonb_build_object('provider', provider, 'error', error)), '[]') FROM mkt_connections WHERE status = 'error'), \
           'refused', (SELECT count(*) FROM mkt_templates WHERE status = 'REJECTED'), \
           'costly', (SELECT COALESCE(jsonb_agg(jsonb_build_object('id', id, 'name', name, 'spend', spend, 'leads', leads)), '[]') FROM ( \
                SELECT c.id, c.name, sum(d.spend) AS spend, (SELECT count(*) FROM mkt_leads l WHERE l.campaign_id = c.id AND l.created_at > now() - interval '14 days') AS leads \
                FROM mkt_campaigns c JOIN mkt_ad_days d ON d.campaign_id = c.id WHERE c.active AND d.day > current_date - 14 GROUP BY c.id, c.name) x \
                WHERE spend > 500 AND spend / GREATEST(leads, 1) > 2 * (SELECT sum(d.spend) / GREATEST((SELECT count(*) FROM mkt_leads l WHERE l.campaign_id IS NOT NULL AND l.created_at > now() - interval '14 days'), 1) FROM mkt_ad_days d WHERE d.day > current_date - 14)))",
    )
    .fetch_one(&s.db)
    .await
    .map_err(wrong)?;
    v["now"] = extra;
    v["writer"] = json!(s.claude.is_some());
    Ok(Json(v))
}

fn writer(s: &App) -> ApiResult<&Client> {
    s.claude.as_ref().ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "claude_key", "Writing with AI is not switched on yet: it needs a Claude API key in backend/.env."))
}

async fn advice(State(s): State<App>, u: AuthUser, Query(q): Query<Period>) -> ApiResult<Json<claude::Advice>> {
    u.require(Do::Marketing)?;
    let c = writer(&s)?;
    // figures only: no names, numbers or messages of customers
    let mut v = figures(&s, q.days()).await?;
    v["campaigns"] = campaign_rows(&s, q.days()).await?;
    if let Some(o) = v.as_object_mut() {
        o.remove("days");
    }
    Ok(Json(claude::advise(c, &v.to_string()).await?))
}

// ── ads ──

async fn campaign_rows(s: &App, days: i32) -> ApiResult<Value> {
    sqlx::query_scalar(
        "WITH span AS (SELECT (now() AT TIME ZONE 'Asia/Kolkata')::date - $1 + 1 AS a), \
         r AS (SELECT c.id, c.source, c.name, c.active, c.objective, c.synced_at, \
           (SELECT COALESCE(array_agg(DISTINCT platform ORDER BY platform), '{}') FROM mkt_ad_days d WHERE d.campaign_id = c.id) AS platforms, \
           (SELECT COALESCE(jsonb_agg(jsonb_build_object('platform', platform, 'spend', sp, 'impressions', im, 'clicks', cl, 'views', vi, 'leads', le) ORDER BY sp DESC), '[]') FROM \
             (SELECT platform, sum(spend) AS sp, sum(impressions) AS im, sum(clicks) AS cl, sum(views) AS vi, sum(leads) AS le FROM mkt_ad_days d, span WHERE d.campaign_id = c.id AND day >= a GROUP BY platform) x) AS split, \
           (SELECT count(*) FROM mkt_leads l, span WHERE l.campaign_id = c.id AND (l.created_at AT TIME ZONE 'Asia/Kolkata')::date >= a) AS filed, \
           (SELECT count(*) FROM mkt_leads l, span WHERE l.campaign_id = c.id AND (l.created_at AT TIME ZONE 'Asia/Kolkata')::date >= a AND l.stage IN ('qualified', 'site_visit', 'quoted', 'won')) AS good, \
           (SELECT count(*) FROM mkt_leads l, span WHERE l.campaign_id = c.id AND (l.created_at AT TIME ZONE 'Asia/Kolkata')::date >= a AND l.stage = 'won') AS won, \
           (SELECT COALESCE(jsonb_agg(COALESCE((SELECT sum(leads) FROM mkt_ad_days d WHERE d.campaign_id = c.id AND d.day = g::date), 0) ORDER BY g), '[]') FROM generate_series((now() AT TIME ZONE 'Asia/Kolkata')::date - 13, (now() AT TIME ZONE 'Asia/Kolkata')::date, interval '1 day') g) AS trend \
         FROM mkt_campaigns c) \
         SELECT COALESCE(jsonb_agg(to_jsonb(r) ORDER BY r.active DESC, r.name), '[]') FROM r",
    )
    .bind(days)
    .fetch_one(&s.db)
    .await
    .map_err(wrong)
}

async fn campaigns(State(s): State<App>, u: AuthUser, Query(q): Query<Period>) -> ApiResult<Json<Value>> {
    u.require(Do::SeeMarketing)?;
    Ok(Json(campaign_rows(&s, q.days()).await?))
}

#[derive(Deserialize)]
struct Switch {
    active: bool,
}

/// Pauses or starts the campaign in the real ad account.
async fn switch_campaign(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Switch>) -> ApiResult<StatusCode> {
    u.require(Do::Marketing)?;
    let row: Option<(String, String, bool)> = sqlx::query_as("SELECT source, external_id, sample FROM mkt_campaigns WHERE id = $1").bind(id).fetch_optional(&s.db).await.map_err(wrong)?;
    let (source, external, sample) = row.ok_or_else(|| ApiError::not_found("campaign"))?;
    if !sample {
        let a = ready(&s, &source).await.ok_or_else(|| ApiError::validation("Connect the ad account again first."))?;
        if source == "meta" {
            s.remote.meta_switch(a.key("token"), &external, b.active).await?;
        } else {
            let t = accounts::google_key(&s, &a).await?;
            s.remote.google_switch(&t, a.get("customer_id"), a.get("manager_id"), &external, b.active).await?;
        }
        audit(&s, &u, if b.active { "start" } else { "pause" }, "campaign", &external, Value::Null).await;
    }
    sqlx::query("UPDATE mkt_campaigns SET active = $2 WHERE id = $1").bind(id).bind(b.active).execute(&s.db).await.map_err(wrong)?;
    Ok(StatusCode::NO_CONTENT)
}

// ── leads ──

async fn leads(State(s): State<App>, u: AuthUser) -> ApiResult<Json<Vec<Value>>> {
    u.require(Do::SeeMarketing)?;
    Ok(Json(store::leads(&s.db, None).await.map_err(wrong)?))
}

async fn one_lead(s: &App, id: Uuid) -> ApiResult<Value> {
    store::leads(&s.db, Some(id)).await.map_err(wrong)?.pop().ok_or_else(|| ApiError::not_found("lead"))
}

async fn lead(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    u.require(Do::SeeMarketing)?;
    let mut v = one_lead(&s, id).await?;
    let more: Value = sqlx::query_scalar(
        "SELECT jsonb_build_object( \
          'activities', (SELECT COALESCE(jsonb_agg(to_jsonb(a) ORDER BY a.created_at DESC), '[]') FROM (SELECT id, kind, text, actor, created_at FROM mkt_activities WHERE lead_id = $1 ORDER BY created_at DESC LIMIT 200) a), \
          'calls', (SELECT COALESCE(jsonb_agg(to_jsonb(c) - 'hook_key' ORDER BY c.created_at DESC), '[]') FROM mkt_calls c WHERE c.lead_id = $1), \
          'messages', (SELECT COALESCE(jsonb_agg(to_jsonb(m) ORDER BY m.created_at), '[]') FROM (SELECT id, incoming, text, status, error, actor, created_at, template_id FROM mkt_messages WHERE lead_id = $1 ORDER BY created_at DESC LIMIT 500) m))",
    )
    .bind(id)
    .fetch_one(&s.db)
    .await
    .map_err(wrong)?;
    if let (Some(a), Some(b)) = (v.as_object_mut(), more.as_object()) {
        a.extend(b.clone());
    }
    let c = store::contact(&s.db, id).await.map_err(wrong)?.ok_or_else(|| ApiError::not_found("lead"))?;
    v["blocked"] = json!(blocked(&c, &settings(&s).await?, Utc::now()));
    let last: Option<DateTime<Utc>> = v["last_reply_at"].as_str().and_then(|t| t.parse().ok());
    v["window_open"] = json!(rules::window_open(last, Utc::now()));
    Ok(Json(v))
}

#[derive(Deserialize)]
struct NewLead {
    name: String,
    #[serde(default)]
    phone: String,
    #[serde(default)]
    email: String,
    #[serde(default)]
    city: String,
    #[serde(default)]
    requirement: String,
    #[serde(default)]
    budget: Option<f64>,
    #[serde(default)]
    source: String,
    #[serde(default)]
    consent: bool,
}

const SOURCES: [&str; 11] = ["facebook", "instagram", "youtube", "google", "website", "whatsapp", "referral", "walk_in", "portal", "import", "manual"];

fn to_enquiry(b: &NewLead, fallback: &str) -> Result<Incoming, String> {
    let name = b.name.trim();
    if name.is_empty() && b.phone.trim().is_empty() {
        return Err("A name or a phone number is needed.".into());
    }
    if !b.phone.trim().is_empty() && rules::phone(&b.phone).is_none() {
        return Err(format!("\"{}\" is not a complete phone number.", b.phone.trim()));
    }
    if b.email.trim().is_empty() && b.phone.trim().is_empty() {
        return Err("A phone number or an email address is needed.".into());
    }
    let mut answers = serde_json::Map::new();
    for (k, v) in [("name", name), ("phone", b.phone.trim()), ("email", b.email.trim()), ("city", b.city.trim()), ("requirement", b.requirement.trim())] {
        if !v.is_empty() {
            answers.insert(k.into(), json!(v));
        }
    }
    let source = if SOURCES.contains(&b.source.as_str()) { b.source.clone() } else { fallback.to_string() };
    Ok(Incoming { id: format!("hand:{}", Uuid::new_v4()), source, campaign: None, at: None, answers })
}

async fn file_lead(s: &App, b: &NewLead, fallback: &str, set: &Settings) -> Result<store::Added, String> {
    let e = to_enquiry(b, fallback)?;
    let oops = |e: sqlx::Error| {
        tracing::error!(error = %e, "lead was not saved");
        "It could not be saved.".to_string()
    };
    // typed in or imported: a person decides about the call
    let r = store::add_enquiry(&s.db, &e, &Settings { auto_call: false, ..set.clone() }).await.map_err(oops)?;
    sqlx::query("UPDATE mkt_leads SET consent = consent OR $2, budget = COALESCE($3::float8::numeric, budget), answers = '{}' WHERE id = $1 AND source IN ('import', 'manual', 'referral', 'walk_in', 'portal') OR id = $1 AND $2")
        .bind(r.lead)
        .bind(b.consent)
        .bind(b.budget.filter(|x| (1.0..1e12).contains(x)))
        .execute(&s.db)
        .await
        .map_err(oops)?;
    Ok(r)
}

async fn add_lead(State(s): State<App>, u: AuthUser, Json(b): Json<NewLead>) -> ApiResult<Json<Value>> {
    u.require(Do::Marketing)?;
    let r = file_lead(&s, &b, "manual", &settings(&s).await?).await.map_err(ApiError::validation)?;
    Ok(Json(json!({ "id": r.lead, "new": r.new })))
}

/// A visitor of a property wants to come: from visits-service.
async fn visit_lead(State(s): State<App>, _i: InternalCall, Json(b): Json<NewLead>) -> ApiResult<Json<Value>> {
    let r = file_lead(&s, &b, "website", &settings(&s).await?).await.map_err(ApiError::validation)?;
    Ok(Json(json!({ "id": r.lead, "new": r.new })))
}

async fn import_leads(State(s): State<App>, u: AuthUser, Json(rows): Json<Vec<NewLead>>) -> ApiResult<Json<Value>> {
    u.require(Do::Marketing)?;
    if rows.is_empty() || rows.len() > 5000 {
        return Err(ApiError::validation("A list can have 1 to 5000 people."));
    }
    let set = settings(&s).await?;
    let (mut new, mut known, mut errors) = (0, 0, vec![]);
    for (i, b) in rows.iter().enumerate() {
        match file_lead(&s, b, "import", &set).await {
            Ok(r) if r.new => new += 1,
            Ok(_) => known += 1,
            Err(e) => errors.push(json!({ "row": i + 1, "error": e })),
        }
    }
    audit(&s, &u, "import", "leads", "", json!({ "new": new, "known": known, "errors": errors.len() })).await;
    Ok(Json(json!({ "new": new, "known": known, "errors": errors })))
}

/// Present and null empties a field; a missing one stays as it is.
async fn change_lead(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Value>) -> ApiResult<Json<Value>> {
    u.require(Do::Marketing)?;
    let old = one_lead(&s, id).await?;
    let text = |k: &str, max: usize| -> ApiResult<Option<String>> {
        match &b[k] {
            Value::Null => Ok(if b.get(k).is_some() { None } else { old[k].as_str().map(str::to_string) }),
            Value::String(t) if t.chars().count() <= max => Ok(Some(t.trim().to_string()).filter(|t| !t.is_empty())),
            _ => Err(ApiError::validation(format!("{k} is not valid"))),
        }
    };
    let time = |k: &str| -> ApiResult<Option<DateTime<Utc>>> {
        text(k, 40)?.map(|t| DateTime::parse_from_rfc3339(&t).map(|d| d.with_timezone(&Utc)).map_err(|_| ApiError::validation(format!("{k} is not a valid time")))).transpose()
    };
    let money = |k: &str| -> ApiResult<Option<f64>> {
        match b.get(k).unwrap_or(&old[k]) {
            Value::Null => Ok(None),
            v => v.as_f64().filter(|n| (0.0..1e12).contains(n)).map(Some).ok_or_else(|| ApiError::validation(format!("{k} is not a valid amount"))),
        }
    };
    let yes = |k: &str| b[k].as_bool().or(old[k].as_bool()).unwrap_or(false);
    let phone = match text("phone", 30)? {
        Some(p) if b.get("phone").is_some() => Some(rules::phone(&p).ok_or_else(|| ApiError::validation("This is not a complete phone number."))?),
        p => p,
    };
    let name = text("name", 120)?.ok_or_else(|| ApiError::validation("The name cannot be empty."))?;
    let language = text("language", 20)?.filter(|l| rules::LANGUAGES.contains(&l.as_str())).ok_or_else(|| ApiError::validation("Choose a language from the list."))?;
    let project = text("project_id", 40)?.map(|p| p.parse::<Uuid>().map_err(|_| ApiError::validation("project_id is not valid"))).transpose()?;
    let visit = time("site_visit_at")?;
    sqlx::query(
        "UPDATE mkt_leads SET name = $2, phone = $3, email = $4, city = $5, requirement = $6, budget = $7::float8::numeric, deal_value = $8::float8::numeric, owner = $9, language = $10, consent = $11, \
         do_not_contact = $12, follow_up_at = $13, follow_up_note = $14, visit_reminded = visit_reminded AND site_visit_at IS NOT DISTINCT FROM $15, site_visit_at = $15, project_id = $16, updated_at = now() WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(&phone)
    .bind(text("email", 200)?)
    .bind(text("city", 100)?)
    .bind(text("requirement", 500)?)
    .bind(money("budget")?)
    .bind(money("deal_value")?)
    .bind(text("owner", 100)?)
    .bind(language)
    .bind(yes("consent"))
    .bind(yes("do_not_contact"))
    .bind(time("follow_up_at")?)
    .bind(text("follow_up_note", 300)?)
    .bind(visit)
    .bind(project)
    .execute(&s.db)
    .await
    .map_err(|e| match e.as_database_error().and_then(|d| d.constraint()) {
        Some("mkt_leads_phone_idx") => ApiError::validation("Another lead already has this phone number."),
        _ => wrong(e),
    })?;
    if yes("do_not_contact") {
        sqlx::query("UPDATE mkt_calls SET status = 'cancelled', reason = 'The person asked not to be contacted.', ended_at = now() WHERE lead_id = $1 AND status = 'queued'").bind(id).execute(&s.db).await.map_err(wrong)?;
    }
    if let Some(v) = visit.filter(|v| old["site_visit_at"].as_str().and_then(|t| t.parse::<DateTime<Utc>>().ok()) != Some(*v)) {
        let at = v.with_timezone(&india()).format("%A %-d %B, %-I:%M %P").to_string();
        store::log(&s.db, id, "follow_up", &format!("Site visit fixed for {at}"), Some(&u.name)).await.map_err(wrong)?;
    }
    if let Some(stage) = b["stage"].as_str() {
        if !["new", "contacted", "qualified", "site_visit", "quoted", "won", "lost"].contains(&stage) {
            return Err(ApiError::validation("unknown stage"));
        }
        let reason = b["lost_reason"].as_str().map(str::trim).filter(|r| !r.is_empty());
        store::set_stage(&s.db, id, stage, reason, Some(&u.name)).await.map_err(wrong)?;
        if !matches!(stage, "new" | "lost") {
            sqlx::query("UPDATE mkt_leads SET first_contact_at = COALESCE(first_contact_at, now()) WHERE id = $1").bind(id).execute(&s.db).await.map_err(wrong)?;
        }
    }
    Ok(Json(one_lead(&s, id).await?))
}

/// For good, with chats and calls: people may ask for that.
async fn delete_lead(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require(Do::Marketing)?;
    let n = sqlx::query("DELETE FROM mkt_leads WHERE id = $1").bind(id).execute(&s.db).await.map_err(wrong)?.rows_affected();
    if n == 0 {
        return Err(ApiError::not_found("lead"));
    }
    audit(&s, &u, "delete", "lead", &id.to_string(), Value::Null).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Note {
    text: String,
    /// "note", or "call" for a talk a person had.
    #[serde(default)]
    kind: String,
}

async fn add_note(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Note>) -> ApiResult<StatusCode> {
    u.require(Do::Marketing)?;
    let text = b.text.trim();
    if text.is_empty() || text.chars().count() > 4000 {
        return Err(ApiError::validation("Write a note of up to 4000 characters."));
    }
    one_lead(&s, id).await?;
    let kind = if matches!(b.kind.as_str(), "call" | "message") { b.kind.as_str() } else { "note" };
    store::log(&s.db, id, kind, text, Some(&u.name)).await.map_err(wrong)?;
    if kind != "note" {
        store::touched(&s.db, id).await.map_err(wrong)?;
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn mark_read(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require(Do::Marketing)?;
    sqlx::query("UPDATE mkt_leads SET read_at = now() WHERE id = $1").bind(id).execute(&s.db).await.map_err(wrong)?;
    Ok(StatusCode::NO_CONTENT)
}

// ── messages ──

#[derive(Deserialize)]
struct Outgoing {
    text: Option<String>,
    template: Option<Uuid>,
    #[serde(default)]
    extra: String,
}

async fn send_message(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Outgoing>) -> ApiResult<StatusCode> {
    u.require(Do::Marketing)?;
    let c = store::contact(&s.db, id).await.map_err(wrong)?.ok_or_else(|| ApiError::not_found("lead"))?;
    let set = settings(&s).await?;
    // a person sends this one, so the age of the enquiry is theirs to judge
    if let Some(why) = blocked(&rules::Contact { consent: true, ..c }, &set, Utc::now()) {
        return Err(ApiError::validation(why));
    }
    if ready(&s, "whatsapp").await.is_none() {
        return Err(ApiError::validation("WhatsApp is not connected yet. You can still send it from your own WhatsApp with \"Open in WhatsApp\"."));
    }
    match (b.template, b.text.as_deref().map(str::trim).filter(|t| !t.is_empty())) {
        (Some(t), _) => {
            store::queue_template(&s.db, id, t, &set, &b.extra, None, Some(&u.name)).await.map_err(ApiError::validation)?;
        }
        (None, Some(text)) => {
            let last: Option<DateTime<Utc>> = sqlx::query_scalar("SELECT last_reply_at FROM mkt_leads WHERE id = $1").bind(id).fetch_one(&s.db).await.map_err(wrong)?;
            if !rules::window_open(last, Utc::now()) {
                return Err(ApiError::validation("WhatsApp allows free text only within 24 hours of the customer's last message. Send a template instead."));
            }
            if text.chars().count() > 4096 {
                return Err(ApiError::validation("The message is too long for WhatsApp."));
            }
            sqlx::query("INSERT INTO mkt_messages (id, lead_id, incoming, text, actor) VALUES ($1, $2, FALSE, $3, $4)").bind(Uuid::new_v4()).bind(id).bind(text).bind(&u.name).execute(&s.db).await.map_err(wrong)?;
        }
        _ => return Err(ApiError::validation("Write a message first.")),
    }
    Ok(StatusCode::ACCEPTED)
}

/// Any template with this lead's details filled in, to copy or to open in the
/// user's own WhatsApp or mail program. Missing details stay visible.
async fn filled_text(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Outgoing>) -> ApiResult<Json<Value>> {
    u.require(Do::SeeMarketing)?;
    let row: Option<(String, Option<String>)> = sqlx::query_as("SELECT body, subject FROM mkt_templates WHERE id = $1").bind(b.template).fetch_optional(&s.db).await.map_err(wrong)?;
    let (body, subject) = row.ok_or_else(|| ApiError::not_found("template"))?;
    let (lead, set) = (one_lead(&s, id).await?, settings(&s).await?);
    let mut missing = vec![];
    let mut fill = |t: &str| {
        let mut one = |f: &str| {
            store::field_values(&format!("{{{{{f}}}}}"), &lead, &set, &b.extra).ok().and_then(|v| v[f].as_str().map(str::to_string)).unwrap_or_else(|| {
                missing.push(f.to_string());
                format!("[{f}]")
            })
        };
        let known: std::collections::HashMap<String, String> = rules::fields(t).unwrap_or_default().into_iter().map(|f| (f.to_string(), one(f))).collect();
        rules::fill(t, |f| known.get(f).cloned().unwrap_or_default()).unwrap_or_default()
    };
    let (text, subject) = (fill(&body), fill(subject.as_deref().unwrap_or("")));
    missing.sort();
    missing.dedup();
    Ok(Json(json!({ "text": text, "subject": subject, "missing": missing })))
}

fn about_company(set: &Settings) -> String {
    [("Name", &set.company), ("Services", &set.services), ("Works in", &set.cities), ("Prices", &set.price_note), ("Phone", &set.company_phone), ("Website", &set.website), ("Address", &set.address)]
        .iter()
        .filter(|(_, v)| !v.trim().is_empty())
        .map(|(k, v)| format!("{k}: {v}\n"))
        .collect()
}

async fn suggest_reply(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<claude::Reply>> {
    u.require(Do::Marketing)?;
    let c = writer(&s)?;
    let l = one_lead(&s, id).await?;
    let chat: Vec<(bool, String)> = sqlx::query_as("SELECT incoming, text FROM (SELECT incoming, text, created_at FROM mkt_messages WHERE lead_id = $1 ORDER BY created_at DESC LIMIT 20) x ORDER BY created_at").bind(id).fetch_all(&s.db).await.map_err(wrong)?;
    if chat.is_empty() {
        return Err(ApiError::validation("There is no chat yet to answer."));
    }
    let chat: String = chat.iter().map(|(i, t)| format!("{}: {t}\n", if *i { "customer" } else { "us" })).collect();
    // no phone number or email: they are not needed for an answer
    let about: String = ["name", "requirement", "city", "budget", "stage", "site_visit_at", "language"].iter().filter(|k| !l[**k].is_null()).map(|k| format!("{k}: {}\n", l[*k])).collect();
    Ok(Json(claude::reply(c, &about_company(&settings(&s).await?), &about, &chat).await?))
}

async fn chats(State(s): State<App>, u: AuthUser) -> ApiResult<Json<Value>> {
    u.require(Do::SeeMarketing)?;
    let v: Value = sqlx::query_scalar(
        "SELECT COALESCE(jsonb_agg(x ORDER BY x->>'at' DESC), '[]') FROM (SELECT jsonb_build_object('id', l.id, 'name', l.name, 'phone', l.phone, 'stage', l.stage, 'last_reply_at', l.last_reply_at, \
           'text', m.text, 'incoming', m.incoming, 'status', m.status, 'at', m.created_at, \
           'unread', (SELECT count(*) FROM mkt_messages u WHERE u.lead_id = l.id AND u.incoming AND u.created_at > COALESCE(l.read_at, 'epoch'))) AS x \
         FROM mkt_leads l JOIN LATERAL (SELECT * FROM mkt_messages m WHERE m.lead_id = l.id ORDER BY m.created_at DESC LIMIT 1) m ON TRUE ORDER BY m.created_at DESC LIMIT 500) y",
    )
    .fetch_one(&s.db)
    .await
    .map_err(wrong)?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct Broadcast {
    name: String,
    template: Uuid,
    #[serde(default)]
    extra: String,
    leads: Vec<Uuid>,
    /// Only count who would get it.
    #[serde(default)]
    dry_run: bool,
}

/// One template to many leads. Whoever may not be written to is left out.
async fn broadcast(State(s): State<App>, u: AuthUser, Json(b): Json<Broadcast>) -> ApiResult<Json<Value>> {
    u.require(Do::Marketing)?;
    if b.leads.is_empty() || b.leads.len() > 2000 {
        return Err(ApiError::validation("Choose 1 to 2000 people."));
    }
    let set = settings(&s).await?;
    let mut to = vec![];
    let mut skipped = std::collections::BTreeMap::<&str, usize>::new();
    for id in &b.leads {
        match store::contact(&s.db, *id).await.map_err(wrong)? {
            Some(c) => match blocked(&c, &set, Utc::now()) {
                None => to.push(*id),
                Some(why) => *skipped.entry(why).or_default() += 1,
            },
            None => *skipped.entry("The lead was deleted.").or_default() += 1,
        }
    }
    let left: Vec<Value> = skipped.iter().map(|(w, n)| json!({ "why": w, "count": n })).collect();
    if b.dry_run {
        return Ok(Json(json!({ "send": to.len(), "skipped": left })));
    }
    if ready(&s, "whatsapp").await.is_none() {
        return Err(ApiError::validation("Connect WhatsApp under Set up first."));
    }
    if b.name.trim().is_empty() {
        return Err(ApiError::validation("Give this message a name, so that you find its results later."));
    }
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO mkt_broadcasts (id, name, template_id, extra, created_by) VALUES ($1, $2, $3, $4, $5)").bind(id).bind(b.name.trim()).bind(b.template).bind(&b.extra).bind(&u.name).execute(&s.db).await.map_err(wrong)?;
    let (mut sent, mut problem) = (0, None);
    for lead in &to {
        match store::queue_template(&s.db, *lead, b.template, &set, &b.extra, Some(id), Some(&u.name)).await {
            Ok(_) => sent += 1,
            Err(e) => problem = Some(e),
        }
    }
    if sent == 0 {
        sqlx::query("DELETE FROM mkt_broadcasts WHERE id = $1").bind(id).execute(&s.db).await.map_err(wrong)?;
        return Err(ApiError::validation(problem.unwrap_or_else(|| "None of these people may be written to.".into())));
    }
    sqlx::query("UPDATE mkt_broadcasts SET skipped = $2 WHERE id = $1").bind(id).bind((b.leads.len() - sent) as i32).execute(&s.db).await.map_err(wrong)?;
    audit(&s, &u, "send", "broadcast", &id.to_string(), json!({ "people": sent })).await;
    Ok(Json(json!({ "send": sent, "skipped": left, "problem": problem })))
}

async fn broadcasts(State(s): State<App>, u: AuthUser) -> ApiResult<Json<Value>> {
    u.require(Do::SeeMarketing)?;
    let v: Value = sqlx::query_scalar(
        "SELECT COALESCE(jsonb_agg(x ORDER BY x->>'created_at' DESC), '[]') FROM (SELECT to_jsonb(b) || jsonb_build_object('template', t.title, 'total', count(m.id), \
          'sent', count(m.id) FILTER (WHERE m.status IN ('sent', 'delivered', 'read')), 'delivered', count(m.id) FILTER (WHERE m.status IN ('delivered', 'read')), \
          'read', count(m.id) FILTER (WHERE m.status = 'read'), 'failed', count(m.id) FILTER (WHERE m.status = 'failed'), \
          'answered', count(m.id) FILTER (WHERE EXISTS (SELECT 1 FROM mkt_messages r WHERE r.lead_id = m.lead_id AND r.incoming AND r.created_at BETWEEN m.created_at AND m.created_at + interval '3 days'))) AS x \
         FROM mkt_broadcasts b LEFT JOIN mkt_templates t ON t.id = b.template_id LEFT JOIN mkt_messages m ON m.broadcast_id = b.id GROUP BY b.id, t.title ORDER BY b.created_at DESC LIMIT 100) y",
    )
    .fetch_one(&s.db)
    .await
    .map_err(wrong)?;
    Ok(Json(v))
}

// ── calls ──

async fn calls(State(s): State<App>, u: AuthUser) -> ApiResult<Json<Value>> {
    u.require(Do::SeeMarketing)?;
    let v: Value = sqlx::query_scalar(
        "SELECT COALESCE(jsonb_agg(x), '[]') FROM (SELECT to_jsonb(c) - 'hook_key' - 'transcript' || jsonb_build_object('name', l.name, 'phone', l.phone, 'requirement', l.requirement, 'language', l.language) AS x \
         FROM mkt_calls c JOIN mkt_leads l ON l.id = c.lead_id ORDER BY (c.status IN ('queued', 'dialing')) DESC, c.created_at DESC LIMIT 500) y",
    )
    .fetch_one(&s.db)
    .await
    .map_err(wrong)?;
    Ok(Json(v))
}

async fn call(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    u.require(Do::SeeMarketing)?;
    let v: Option<Value> = sqlx::query_scalar("SELECT to_jsonb(c) - 'hook_key' || jsonb_build_object('name', l.name, 'phone', l.phone, 'sample', l.sample) FROM mkt_calls c JOIN mkt_leads l ON l.id = c.lead_id WHERE c.id = $1").bind(id).fetch_optional(&s.db).await.map_err(wrong)?;
    v.map(Json).ok_or_else(|| ApiError::not_found("call"))
}

#[derive(Deserialize)]
struct CallAsk {
    leads: Vec<Uuid>,
    #[serde(default)]
    purpose: String,
    at: Option<DateTime<Utc>>,
}

async fn call_leads(State(s): State<App>, u: AuthUser, Json(b): Json<CallAsk>) -> ApiResult<Json<Value>> {
    u.require(Do::Marketing)?;
    if b.leads.is_empty() || b.leads.len() > 500 {
        return Err(ApiError::validation("Choose 1 to 500 people."));
    }
    let set = settings(&s).await?;
    let purpose = if matches!(b.purpose.as_str(), "follow_up" | "site_visit") { b.purpose.as_str() } else { "enquiry" };
    let mut skipped = std::collections::BTreeMap::<&str, usize>::new();
    let mut allowed = vec![];
    for id in &b.leads {
        let why = store::contact(&s.db, *id).await.map_err(wrong)?.map_or(Some("The lead was deleted."), |c| blocked(&c, &set, Utc::now()));
        match why {
            Some(w) => *skipped.entry(w).or_default() += 1,
            None => allowed.push(*id),
        }
    }
    if let (true, Some(why)) = (allowed.is_empty(), skipped.keys().next()) {
        return Err(ApiError::validation(*why));
    }
    if ready(&s, "sarvam").await.is_none() {
        return Err(ApiError::validation("Connect the calling assistant (Sarvam) under Set up first."));
    }
    if set.company.trim().is_empty() {
        return Err(ApiError::validation("Enter your company name under Set up first: the assistant introduces itself with it."));
    }
    if !set.calls_declared {
        return Err(ApiError::validation("Confirm under Set up that your phone operator knows about the automated calls."));
    }
    let at = set.next_call_time(b.at.unwrap_or_else(Utc::now).max(Utc::now()));
    let mut queued = 0;
    for id in allowed {
        match store::queue_call(&s.db, id, purpose, 1, at, false).await.map_err(wrong)? {
            Some(_) => queued += 1,
            None => *skipped.entry("A call is already waiting.").or_default() += 1,
        }
    }
    audit(&s, &u, "queue", "calls", "", json!({ "people": queued })).await;
    let left: Vec<Value> = skipped.iter().map(|(w, n)| json!({ "why": w, "count": n })).collect();
    Ok(Json(json!({ "queued": queued, "at": at, "skipped": left })))
}

async fn stop_call(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require(Do::Marketing)?;
    if work::cancel_call(&s, id, &format!("Cancelled by {}", u.name)).await.map_err(wrong)? { Ok(StatusCode::NO_CONTENT) } else { Err(ApiError::validation("This call has already started.")) }
}

/// A person reads the talk and says how it ended, or corrects the assistant.
async fn call_result(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<claude::CallNotes>) -> ApiResult<StatusCode> {
    u.require(Do::Marketing)?;
    let ok: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM mkt_calls WHERE id = $1 AND status = 'connected')").bind(id).fetch_one(&s.db).await.map_err(wrong)?;
    if !ok {
        return Err(ApiError::validation("Only a finished talk can have a result."));
    }
    work::apply_notes(&s, id, &b, Some(&u.name)).await.map_err(wrong)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn recording(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Response> {
    u.require(Do::SeeMarketing)?;
    let talk: Option<Option<String>> = sqlx::query_scalar("SELECT interaction_id FROM mkt_calls WHERE id = $1").bind(id).fetch_optional(&s.db).await.map_err(wrong)?;
    let talk = talk.flatten().filter(|t| t.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_/".contains(&b))).ok_or_else(|| ApiError::not_found("recording"))?;
    let a = ready(&s, "sarvam").await.ok_or_else(|| ApiError::validation("Sarvam is not connected."))?;
    let res = s.remote.sarvam_recording(&a.config, a.key("api_key"), &talk).await?;
    Ok(([(header::CONTENT_TYPE, "audio/wav")], Body::from_stream(res.bytes_stream())).into_response())
}

/// What to paste into the agent at Sarvam, with the names of the values each call brings.
async fn assistant(State(s): State<App>, u: AuthUser) -> ApiResult<Json<Value>> {
    u.require(Do::SeeMarketing)?;
    let set = settings(&s).await?;
    let mut variables: Vec<String> = work::call_variables(&json!({}), "", "", &set).as_object().into_iter().flatten().map(|(k, _)| k.clone()).collect();
    variables.sort();
    Ok(Json(json!({
        "first": "Hello, am I speaking with {{customer_name}}? I am {{agent_name}}, the automated assistant of {{company}}. You had enquired with us. Is this a good time?",
        "instructions": include_str!("assistant.txt"),
        "variables": variables,
        "results": ["outcome", "summary", "budget", "visit_at", "call_back_at"],
    })))
}

// ── templates ──

async fn templates(State(s): State<App>, u: AuthUser) -> ApiResult<Json<Value>> {
    u.require(Do::SeeMarketing)?;
    let rows: Value = sqlx::query_scalar("SELECT COALESCE(jsonb_agg(to_jsonb(t) ORDER BY t.channel, t.moment, t.title, t.language), '[]') FROM mkt_templates t WHERE status <> 'HIDDEN'").fetch_one(&s.db).await.map_err(wrong)?;
    let fields: Vec<Value> = rules::FIELDS.iter().map(|(k, e)| json!({ "name": k, "example": e })).collect();
    Ok(Json(json!({ "templates": rows, "fields": fields })))
}

#[derive(Deserialize)]
struct Template {
    id: Option<Uuid>,
    channel: String,
    moment: String,
    title: String,
    #[serde(default)]
    name: String,
    language: String,
    #[serde(default)]
    category: String,
    #[serde(default)]
    subject: String,
    body: String,
    #[serde(default)]
    footer: String,
    #[serde(default)]
    buttons: Vec<String>,
}

async fn save_template(State(s): State<App>, u: AuthUser, Json(b): Json<Template>) -> ApiResult<Json<Value>> {
    u.require(Do::Marketing)?;
    if !["whatsapp", "ad", "post", "video", "email", "sms", "call"].contains(&b.channel.as_str()) {
        return Err(ApiError::validation("unknown kind of text"));
    }
    if b.title.trim().is_empty() || b.title.chars().count() > 120 {
        return Err(ApiError::validation("Give the text a title of up to 120 characters."));
    }
    if b.body.trim().is_empty() || b.body.chars().count() > 5000 {
        return Err(ApiError::validation("The text must have 1 to 5000 characters."));
    }
    if b.language.len() > 5 || !b.language.chars().all(|c| c.is_ascii_lowercase()) || b.moment.len() > 40 {
        return Err(ApiError::validation("unknown language or occasion"));
    }
    rules::fields(&b.body).and_then(|_| rules::fields(&b.subject)).map_err(ApiError::validation)?;
    let wa = b.channel == "whatsapp";
    let mut name = b.name.trim().to_string();
    if wa {
        if name.is_empty() {
            let plain: String = b.title.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
            name = format!("{}_{}", plain.trim_matches('_').chars().take(40).collect::<String>(), &vault::random_word()[..4]);
        }
        rules::check_whatsapp(&name, &b.body, &b.footer, &b.category).map_err(ApiError::validation)?;
        if b.buttons.len() > 3 || b.buttons.iter().any(|x| x.trim().is_empty() || x.chars().count() > 25) {
            return Err(ApiError::validation("Up to 3 buttons with 1 to 25 characters each."));
        }
    }
    let id = b.id.unwrap_or_else(Uuid::new_v4);
    if b.id.is_some() {
        let old: Option<String> = sqlx::query_scalar("SELECT status FROM mkt_templates WHERE id = $1").bind(id).fetch_optional(&s.db).await.map_err(wrong)?;
        match old.as_deref() {
            None => return Err(ApiError::not_found("template")),
            Some("DRAFT" | "HIDDEN" | "REJECTED") => {}
            Some(_) => return Err(ApiError::validation("WhatsApp already has this template, so its text is fixed. Make a copy and change that.")),
        }
    }
    sqlx::query(
        "INSERT INTO mkt_templates (id, channel, moment, title, name, language, category, subject, body, footer, buttons) VALUES ($1, $2, $3, $4, NULLIF($5, ''), $6, NULLIF($7, ''), $8, $9, $10, $11) \
         ON CONFLICT (id) DO UPDATE SET moment = $3, title = $4, name = NULLIF($5, ''), language = $6, category = NULLIF($7, ''), subject = $8, body = $9, footer = $10, buttons = $11, status = 'DRAFT', reason = NULL, updated_at = now()",
    )
    .bind(id)
    .bind(&b.channel)
    .bind(&b.moment)
    .bind(b.title.trim())
    .bind(if wa { name.as_str() } else { "" })
    .bind(&b.language)
    .bind(if wa { b.category.as_str() } else { "" })
    .bind(b.subject.trim())
    .bind(b.body.trim())
    .bind(b.footer.trim())
    .bind(json!(b.buttons))
    .execute(&s.db)
    .await
    .map_err(wrong)?;
    Ok(Json(json!({ "id": id })))
}

/// Hidden, not erased: a ready-made text would otherwise come back at the next start.
async fn delete_template(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require(Do::Marketing)?;
    let set = settings(&s).await?;
    let used = [(set.auto_welcome, set.welcome_template), (set.auto_missed, set.missed_template), (set.auto_visit, set.visit_template)].contains(&(true, Some(id))) || set.auto_sequence && set.sequence.iter().any(|x| x.template == Some(id));
    if used {
        return Err(ApiError::validation("An automatic message uses this template. Choose another one there first."));
    }
    sqlx::query("UPDATE mkt_templates SET status = 'HIDDEN' WHERE id = $1").bind(id).execute(&s.db).await.map_err(wrong)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn submit_template(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    u.require(Do::Marketing)?;
    let a = ready(&s, "whatsapp").await.ok_or_else(|| ApiError::validation("Connect WhatsApp under Set up first. Then WhatsApp can check this template."))?;
    let t: Value = sqlx::query_scalar("SELECT to_jsonb(t) FROM mkt_templates t WHERE id = $1 AND channel = 'whatsapp' AND status IN ('DRAFT', 'REJECTED')").bind(id).fetch_optional(&s.db).await.map_err(wrong)?.ok_or_else(|| ApiError::validation("This template was already sent to WhatsApp."))?;
    let get = |k: &str| t[k].as_str().unwrap_or("");
    rules::check_whatsapp(get("name"), get("body"), get("footer"), get("category")).map_err(ApiError::validation)?;
    let (text, examples) = rules::numbered(get("body")).map_err(ApiError::validation)?;
    let mut body = json!({ "type": "BODY", "text": text });
    if !examples.is_empty() {
        body["example"] = json!({ "body_text": [examples] });
    }
    let mut parts = vec![body];
    if !get("footer").is_empty() {
        parts.push(json!({ "type": "FOOTER", "text": get("footer") }));
    }
    let buttons: Vec<Value> = t["buttons"].as_array().into_iter().flatten().map(|x| json!({ "type": "QUICK_REPLY", "text": x })).collect();
    if !buttons.is_empty() {
        parts.push(json!({ "type": "BUTTONS", "buttons": buttons }));
    }
    let v = s.remote.wa_submit(a.key("token"), a.get("account_id"), &json!({ "name": get("name"), "language": get("language"), "category": get("category"), "components": parts })).await?;
    let status = v["status"].as_str().unwrap_or("PENDING");
    sqlx::query("UPDATE mkt_templates SET status = $2, remote_id = $3, reason = NULL, updated_at = now() WHERE id = $1").bind(id).bind(status).bind(v["id"].as_str()).execute(&s.db).await.map_err(wrong)?;
    Ok(Json(json!({ "status": status })))
}

#[derive(Deserialize)]
struct Wish {
    channel: String,
    #[serde(default)]
    about: String,
    language: String,
    #[serde(default)]
    base: String,
}

async fn write(State(s): State<App>, u: AuthUser, Json(b): Json<Wish>) -> ApiResult<Json<claude::Drafts>> {
    u.require(Do::Marketing)?;
    let c = writer(&s)?;
    if b.about.trim().is_empty() && b.base.trim().is_empty() {
        return Err(ApiError::validation("Say in a few words what the text is for."));
    }
    if b.about.chars().count() > 2000 || b.base.chars().count() > 5000 || !rules::LANGUAGES.contains(&b.language.as_str()) {
        return Err(ApiError::validation("The wish is too long or the language is unknown."));
    }
    let set = settings(&s).await?;
    let fields = rules::FIELDS.iter().map(|(k, e)| format!("{{{{{k}}}}} (such as {e})")).collect::<Vec<_>>().join(", ");
    let mut d = claude::write(c, claude::Brief { channel: &b.channel, about: b.about.trim(), language: &b.language, company: &about_company(&set), fields: &fields, base: b.base.trim() }).await?;
    // a draft with an invented field could not be sent
    d.drafts.retain(|x| rules::fields(&x.body).is_ok() && rules::fields(&x.subject).is_ok() && !x.body.trim().is_empty());
    if d.drafts.is_empty() {
        return Err(ApiError::new(StatusCode::BAD_GATEWAY, "claude_failed", "Claude's texts could not be used. Please try again."));
    }
    Ok(Json(d))
}

// ── set up ──

async fn get_settings(State(s): State<App>, u: AuthUser) -> ApiResult<Json<Settings>> {
    u.require(Do::SeeMarketing)?;
    Ok(Json(settings(&s).await?))
}

async fn put_settings(State(s): State<App>, u: AuthUser, Json(b): Json<Settings>) -> ApiResult<Json<Settings>> {
    u.require_admin()?;
    b.check().map_err(ApiError::validation)?;
    let chosen: Vec<Uuid> = [b.auto_welcome.then_some(b.welcome_template), b.auto_missed.then_some(b.missed_template), b.auto_visit.then_some(b.visit_template)].into_iter().flatten().flatten().chain(b.sequence.iter().filter(|_| b.auto_sequence).filter_map(|x| x.template)).collect();
    let open: Option<String> = sqlx::query_scalar("SELECT title FROM mkt_templates WHERE id = ANY($1) AND status <> 'APPROVED' LIMIT 1").bind(&chosen).fetch_optional(&s.db).await.map_err(wrong)?;
    if let Some(t) = open {
        return Err(ApiError::validation(format!("WhatsApp has not approved \"{t}\" yet. Send it for approval under Templates first.")));
    }
    let old = settings(&s).await?;
    sqlx::query("UPDATE mkt_settings SET data = $1, updated_at = now()").bind(json!(b)).execute(&s.db).await.map_err(wrong)?;
    if b.auto_sequence && !old.auto_sequence {
        // Switched on now: nobody gets the messages of days gone by all at once.
        for (i, x) in b.sequence.iter().enumerate() {
            sqlx::query("UPDATE mkt_leads SET sequence_step = $1 + 1 WHERE sequence_step = $1 AND enquired_at < now() - make_interval(days => $2)").bind(i as i32).bind(x.after_days as i32).execute(&s.db).await.map_err(wrong)?;
        }
    }
    audit(&s, &u, "update", "marketing_settings", "", json!({ "auto_call": b.auto_call, "calls_declared": b.calls_declared, "auto_welcome": b.auto_welcome, "auto_sequence": b.auto_sequence })).await;
    Ok(Json(b))
}

async fn connections(State(s): State<App>, u: AuthUser) -> ApiResult<Json<Value>> {
    // keys never leave the service, not even hidden ones
    let rows: Value = sqlx::query_scalar("SELECT COALESCE(jsonb_object_agg(provider, jsonb_build_object('config', config, 'status', status, 'error', error, 'synced_at', synced_at)), '{}') FROM mkt_connections").fetch_one(&s.db).await.map_err(wrong)?;
    let mut out = json!({ "accounts": rows, "public": s.public.is_some(), "google_back": s.google_back() });
    if u.require_admin().is_ok() {
        let (lead, google, meta): (String, String, String) = sqlx::query_as("SELECT lead_key, google_key, meta_word FROM mkt_settings").fetch_one(&s.db).await.map_err(wrong)?;
        out["addresses"] = json!({
            "website": format!("{}/hooks/lead/{lead}", s.api), "google": format!("{}/hooks/google", s.api), "google_key": google,
            "meta": format!("{}/hooks/meta", s.api), "meta_word": meta,
        });
    }
    Ok(Json(out))
}

const PARTS: [(&str, &[&str], &[&str]); 7] = [
    ("meta", &["account_id", "page_id"], &["token", "app_secret"]),
    ("whatsapp", &["account_id", "number_id"], &["token", "app_secret"]),
    ("google", &["client_id", "customer_id", "manager_id"], &["client_secret"]),
    ("sarvam", &["org_id", "workspace_id", "app_id", "app_version", "connection_id", "agent_phone"], &["api_key"]),
    ("pictures", &[], &["api_key"]),
    ("voice", &[], &["api_key"]),
    ("youtube", &["client_id"], &["client_secret"]),
];

const ADS: &str = "https://www.googleapis.com/auth/adwords";
const YOUTUBE: &str = "https://www.googleapis.com/auth/youtube.upload https://www.googleapis.com/auth/youtube.readonly";

/// Saves an account after asking it whether the key works. A key left empty
/// keeps the saved one.
async fn connect(State(s): State<App>, u: AuthUser, Path(provider): Path<String>, Json(b): Json<Value>) -> ApiResult<Json<Value>> {
    u.require_admin()?;
    let (name, open, hidden) = PARTS.iter().find(|p| p.0 == provider).ok_or_else(|| ApiError::not_found("account"))?;
    let old = load(&s, name).await.map_err(wrong)?;
    let value = |k: &str| b[k].as_str().unwrap_or("").trim().to_string();
    let (mut config, mut secret) = (json!({}), json!({}));
    for k in *open {
        // These become part of addresses, so nothing else may be in them.
        let v = value(k);
        if v.len() > 200 || !v.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_.+ ".contains(&c)) {
            return Err(ApiError::validation("One of the ids has characters that do not belong there. Copy it again."));
        }
        config[*k] = json!(v.replace(' ', ""));
    }
    for k in *hidden {
        let v = value(k);
        let kept = old.as_ref().map(|a: &Account| a.key(k).to_string()).unwrap_or_default();
        secret[*k] = json!(if v.is_empty() { kept } else { v });
    }
    if *name == "whatsapp" && secret["token"] == "" {
        // usually the same system user as for the ads
        if let Some(m) = load(&s, "meta").await.map_err(wrong)? {
            secret = json!({ "token": m.key("token"), "app_secret": m.key("app_secret") });
        }
    }
    if *name == "youtube" && secret["client_secret"] == "" {
        // the same Google Cloud project serves both
        if let Some(g) = load(&s, "google").await.map_err(wrong)? {
            config["client_id"] = json!(g.get("client_id"));
            secret["client_secret"] = json!(g.key("client_secret"));
        }
    }
    if *name == "meta" && !config["account_id"].as_str().unwrap_or("").is_empty() && !config["account_id"].as_str().unwrap_or("").starts_with("act_") {
        config["account_id"] = json!(format!("act_{}", config["account_id"].as_str().unwrap_or("")));
    }
    let empty = hidden.iter().any(|k| secret[*k] == "") || (*name == "whatsapp" && config["account_id"] == "") || (matches!(*name, "google" | "youtube") && config["client_id"] == "") || (*name == "sarvam" && open.iter().any(|k| config[*k] == ""));
    if empty {
        return Err(ApiError::validation("Fill in all the fields first."));
    }
    if *name == "sarvam" {
        config["agent_phone"] = json!(rules::phone(config["agent_phone"].as_str().unwrap_or("")).or_else(|| Some(value("agent_phone").replace(' ', "")).filter(|p| p.len() > 6)).ok_or_else(|| ApiError::validation("The phone number of the assistant is not complete."))?);
    }
    if matches!(*name, "google" | "youtube") {
        let keep = old.as_ref().filter(|a| a.get("client_id") == config["client_id"] && a.key("client_secret") == secret["client_secret"].as_str().unwrap_or("")).map(|a| a.key("refresh_token").to_string()).filter(|t| !t.is_empty());
        let Some(token) = keep else {
            // first the user signs in at Google; the rest follows when they come back
            let state = vault::random_word();
            secret["state"] = json!(state);
            accounts::save(&s, name, &config, &secret, "pending").await.map_err(wrong)?;
            return Ok(Json(json!({ "go": s.remote.google_login(config["client_id"].as_str().unwrap_or(""), &s.google_back(), &state, if *name == "youtube" { YOUTUBE } else { ADS }) })));
        };
        secret["refresh_token"] = json!(token);
    }
    if let Some(choose) = accounts::check(&s, name, &mut config, &secret).await? {
        return Ok(Json(json!({ "choose": choose })));
    }
    accounts::save(&s, name, &config, &secret, "connected").await.map_err(wrong)?;
    if matches!(*name, "meta" | "google") {
        store::drop_example(&s.db).await.map_err(wrong)?;
        sqlx::query("UPDATE mkt_connections SET synced_at = NULL WHERE provider = $1").bind(name).execute(&s.db).await.map_err(wrong)?;
    }
    audit(&s, &u, "connect", "account", name, Value::Null).await;
    Ok(Json(json!({ "ok": true })))
}

async fn disconnect(State(s): State<App>, u: AuthUser, Path(provider): Path<String>) -> ApiResult<StatusCode> {
    u.require_admin()?;
    sqlx::query("DELETE FROM mkt_connections WHERE provider = $1").bind(&provider).execute(&s.db).await.map_err(wrong)?;
    if provider == "google" {
        *s.google.lock().await = None;
    }
    if provider == "sarvam" {
        sqlx::query("UPDATE mkt_calls SET status = 'cancelled', reason = 'The calling assistant was disconnected.', ended_at = now() WHERE status = 'queued'").execute(&s.db).await.map_err(wrong)?;
    }
    audit(&s, &u, "disconnect", "account", &provider, Value::Null).await;
    Ok(StatusCode::NO_CONTENT)
}

/// "Refresh now".
async fn sync(State(s): State<App>, u: AuthUser) -> ApiResult<Json<Value>> {
    u.require(Do::Marketing)?;
    let (mut new, mut problems, mut asked) = (0, vec![], 0);
    for p in ["meta", "google"] {
        if load(&s, p).await.map_err(wrong)?.is_none_or(|a| a.status == "pending") {
            continue;
        }
        asked += 1;
        let r = async {
            accounts::sync_ads(&s, p, 30).await?;
            accounts::sync_leads(&s, p).await
        };
        match r.await {
            Ok(n) => new += n,
            Err(f) => problems.push(f.text),
        }
    }
    let _ = accounts::sync_templates(&s).await;
    Ok(Json(json!({ "new": new, "accounts": asked, "problems": problems })))
}

async fn load_example(State(s): State<App>, u: AuthUser) -> ApiResult<StatusCode> {
    u.require(Do::Marketing)?;
    let real: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM mkt_leads WHERE NOT sample) OR EXISTS (SELECT 1 FROM mkt_campaigns WHERE NOT sample)").fetch_one(&s.db).await.map_err(wrong)?;
    if real {
        return Err(ApiError::validation("You already have your own data here, so the example is not mixed in."));
    }
    store::drop_example(&s.db).await.map_err(wrong)?;
    example::load(&s.db).await.map_err(wrong)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_example(State(s): State<App>, u: AuthUser) -> ApiResult<StatusCode> {
    u.require(Do::Marketing)?;
    store::drop_example(&s.db).await.map_err(wrong)?;
    Ok(StatusCode::NO_CONTENT)
}

