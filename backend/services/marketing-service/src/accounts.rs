//! The connected accounts: reading and saving them, and what is fetched from them.

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::App;
use crate::remote::{AdDay, Campaign, Fault, Got, digits};
use crate::rules::india;
use crate::store::{self, Db};

pub struct Account {
    pub config: Value,
    pub secret: Value,
    pub status: String,
}

impl Account {
    pub fn get(&self, k: &str) -> &str {
        self.config[k].as_str().unwrap_or("")
    }
    pub fn key(&self, k: &str) -> &str {
        self.secret[k].as_str().unwrap_or("")
    }
}

pub async fn load(s: &App, provider: &str) -> Db<Option<Account>> {
    let row: Option<(Value, Option<Vec<u8>>, String)> = sqlx::query_as("SELECT config, secret, status FROM mkt_connections WHERE provider = $1").bind(provider).fetch_optional(&s.db).await?;
    let Some((config, sealed, status)) = row else { return Ok(None) };
    let Some(secret) = sealed.and_then(|b| s.vault.open(provider, &b)) else {
        failed(s, provider, &Fault { text: "The saved key can no longer be read. Connect the account again.".into(), access: true, again: false }).await;
        return Ok(None);
    };
    Ok(Some(Account { config, secret, status }))
}

/// Only accounts that work.
pub async fn ready(s: &App, provider: &str) -> Option<Account> {
    load(s, provider).await.ok().flatten().filter(|a| a.status == "connected")
}

pub async fn save(s: &App, provider: &str, config: &Value, secret: &Value, status: &str) -> Db<()> {
    sqlx::query(
        "INSERT INTO mkt_connections (provider, config, secret, status) VALUES ($1, $2, $3, $4) \
         ON CONFLICT (provider) DO UPDATE SET config = $2, secret = $3, status = $4, error = NULL, updated_at = now()",
    )
    .bind(provider)
    .bind(config)
    .bind(s.vault.lock(provider, secret))
    .bind(status)
    .execute(&s.db)
    .await?;
    Ok(())
}

pub async fn failed(s: &App, provider: &str, f: &Fault) {
    let status = if f.access { "error" } else { "connected" };
    let q = sqlx::query("UPDATE mkt_connections SET error = $2, status = CASE WHEN status = 'pending' THEN status ELSE $3 END WHERE provider = $1").bind(provider).bind(&f.text).bind(status);
    if let Err(e) = q.execute(&s.db).await {
        tracing::error!(error = %e, "connection state was not saved");
    }
}

async fn worked(s: &App, provider: &str) -> Db<()> {
    sqlx::query("UPDATE mkt_connections SET error = NULL, status = 'connected', synced_at = now() WHERE provider = $1").bind(provider).execute(&s.db).await?;
    Ok(())
}

fn broken(e: sqlx::Error) -> Fault {
    tracing::error!(error = %e, "database");
    Fault { text: "The figures could not be saved. The error has been logged.".into(), access: false, again: true }
}

/// Google hands out a key that lasts an hour for the one the user gave us.
pub async fn google_key(s: &App, a: &Account) -> Got<String> {
    if let Some((t, until)) = s.google.lock().await.clone()
        && until > Utc::now()
    {
        return Ok(t);
    }
    let (t, secs) = fresh_google_key(s, a).await?;
    *s.google.lock().await = Some((t.clone(), Utc::now() + Duration::seconds(secs)));
    Ok(t)
}

/// The key and the seconds it lasts. YouTube has a sign-in of its own.
pub async fn fresh_google_key(s: &App, a: &Account) -> Got<(String, i64)> {
    let v = s.remote.google_token(&[("grant_type", "refresh_token"), ("client_id", a.get("client_id")), ("client_secret", a.key("client_secret")), ("refresh_token", a.key("refresh_token"))]).await?;
    let t = v["access_token"].as_str().unwrap_or("").to_string();
    Ok((t, v["expires_in"].as_i64().unwrap_or(3600) - 120))
}

pub async fn sync_leads(s: &App, provider: &str) -> Got<usize> {
    let r = fetch_leads(s, provider).await;
    match &r {
        Ok(_) => worked(s, provider).await.map_err(broken)?,
        Err(f) => failed(s, provider, f).await,
    }
    r
}

async fn fetch_leads(s: &App, provider: &str) -> Got<usize> {
    let Some(a) = load(s, provider).await.map_err(broken)? else { return Ok(0) };
    let settings = store::settings(&s.db).await.map_err(broken)?;
    let last: Option<DateTime<Utc>> = sqlx::query_scalar("SELECT synced_at FROM mkt_connections WHERE provider = $1").bind(provider).fetch_one(&s.db).await.map_err(broken)?;
    // Meta keeps leads for 90 days; later checks look back a day for late ones.
    let since = last.map(|t| t - Duration::days(1)).unwrap_or_else(|| Utc::now() - Duration::days(89));
    let mut found = vec![];
    if provider == "meta" {
        if a.get("page_id").is_empty() {
            return Ok(0);
        }
        let page_token = s.remote.page_token(a.key("token"), a.get("page_id")).await?;
        for form in s.remote.meta_forms(a.get("page_id"), &page_token).await? {
            found.extend(s.remote.meta_leads(&form, &page_token, since).await?);
        }
    } else {
        let t = google_key(s, &a).await?;
        found = s.remote.google_leads(&t, a.get("customer_id"), a.get("manager_id")).await?;
    }
    let mut new = 0;
    found.sort_by_key(|e| e.at);
    for e in &found {
        let added = store::add_enquiry(&s.db, e, &settings).await.map_err(broken)?;
        new += usize::from(added.new);
    }
    Ok(new)
}

pub async fn sync_ads(s: &App, provider: &str, days: i64) -> Got<()> {
    let r = fetch_ads(s, provider, days).await;
    if let Err(f) = &r {
        failed(s, provider, f).await;
    }
    r
}

async fn fetch_ads(s: &App, provider: &str, days: i64) -> Got<()> {
    let Some(a) = load(s, provider).await.map_err(broken)? else { return Ok(()) };
    let to = Utc::now().with_timezone(&india()).date_naive();
    let from = to - Duration::days(days);
    let (campaigns, rows) = if provider == "meta" {
        let (t, acc) = (a.key("token"), a.get("account_id"));
        (s.remote.meta_campaigns(t, acc).await?, s.remote.meta_days(t, acc, from, to).await?)
    } else {
        let (t, c, m) = (google_key(s, &a).await?, a.get("customer_id"), a.get("manager_id"));
        (s.remote.google_campaigns(&t, c, m).await?, s.remote.google_days(&t, c, m, from, to).await?)
    };
    store_ads(s, provider, &campaigns, &rows, from).await.map_err(broken)?;
    if !campaigns.is_empty() {
        store::drop_example(&s.db).await.map_err(broken)?;
    }
    Ok(())
}

async fn store_ads(s: &App, source: &str, campaigns: &[Campaign], rows: &[AdDay], from: chrono::NaiveDate) -> Db<()> {
    let mut tx = s.db.begin().await?;
    for c in campaigns {
        sqlx::query(
            "INSERT INTO mkt_campaigns (id, source, external_id, name, active, objective) VALUES ($1, $2, $3, $4, $5, $6) \
             ON CONFLICT (source, external_id) DO UPDATE SET name = $4, active = $5, objective = $6, synced_at = now()",
        )
        .bind(Uuid::new_v4())
        .bind(source)
        .bind(&c.id)
        .bind(&c.name)
        .bind(c.active)
        .bind(&c.objective)
        .execute(&mut *tx)
        .await?;
    }
    // Both correct past days later on, so the days are replaced, not added to.
    sqlx::query("DELETE FROM mkt_ad_days d USING mkt_campaigns c WHERE c.id = d.campaign_id AND c.source = $1 AND NOT c.sample AND d.day >= $2").bind(source).bind(from).execute(&mut *tx).await?;
    for r in rows {
        sqlx::query(
            "INSERT INTO mkt_ad_days (campaign_id, day, platform, spend, impressions, clicks, views, leads) \
             SELECT id, $3, $4, $5::float8::numeric, $6, $7, $8, $9 FROM mkt_campaigns WHERE source = $1 AND external_id = $2 \
             ON CONFLICT (campaign_id, day, platform) DO UPDATE SET spend = mkt_ad_days.spend + excluded.spend, impressions = mkt_ad_days.impressions + excluded.impressions, \
             clicks = mkt_ad_days.clicks + excluded.clicks, views = mkt_ad_days.views + excluded.views, leads = mkt_ad_days.leads + excluded.leads",
        )
        .bind(source)
        .bind(&r.campaign)
        .bind(r.day)
        .bind(r.platform)
        .bind(r.spend)
        .bind(r.impressions)
        .bind(r.clicks)
        .bind(r.views)
        .bind(r.leads)
        .execute(&mut *tx)
        .await?;
    }
    // leads that came before their campaign was known
    tx.commit().await
}

/// WhatsApp's decision about each submitted template.
pub async fn sync_templates(s: &App) -> Got<()> {
    let Some(a) = ready(s, "whatsapp").await else { return Ok(()) };
    let rows = s.remote.wa_templates(a.key("token"), a.get("account_id")).await.inspect_err(|f| tracing::warn!(error = f.text, "templates"))?;
    for r in rows {
        let reason = r["rejected_reason"].as_str().filter(|x| !x.is_empty() && *x != "NONE");
        // languages come back as en, en_US …
        sqlx::query("UPDATE mkt_templates SET status = $3, reason = $4, remote_id = $5, category = COALESCE($6, category) WHERE channel = 'whatsapp' AND name = $1 AND split_part($2, '_', 1) = language AND status NOT IN ('DRAFT', 'HIDDEN')")
            .bind(r["name"].as_str())
            .bind(r["language"].as_str())
            .bind(r["status"].as_str().unwrap_or("PENDING"))
            .bind(reason)
            .bind(r["id"].as_str())
            .bind(r["category"].as_str())
            .execute(&s.db)
            .await
            .map_err(broken)?;
    }
    Ok(())
}

/// Checks an account before it is saved. Gives back its details, or `choose`
/// with the possible ones when there are several.
pub async fn check(s: &App, provider: &str, config: &mut Value, secret: &Value) -> Got<Option<Value>> {
    let key = |k: &str| secret[k].as_str().unwrap_or("");
    let cfg = |c: &Value, k: &str| c[k].as_str().unwrap_or("").to_string();
    match provider {
        "meta" => {
            let assets = s.remote.meta_assets(key("token")).await?;
            let (accounts, pages) = (assets["accounts"].as_array().cloned().unwrap_or_default(), assets["pages"].as_array().cloned().unwrap_or_default());
            if accounts.is_empty() {
                return Err(Fault { text: "This access token sees no ad account. In Meta Business settings give the system user your ad account and your page, then create a new token.".into(), access: false, again: false });
            }
            let pick = |list: &[Value], id: String| list.iter().find(|x| x["id"] == id.as_str()).cloned().or_else(|| (list.len() == 1).then(|| list[0].clone()));
            let (Some(account), page) = (pick(&accounts, cfg(config, "account_id")), pick(&pages, cfg(config, "page_id"))) else {
                return Ok(Some(assets));
            };
            if page.is_none() && !pages.is_empty() {
                return Ok(Some(assets));
            }
            let page = page.unwrap_or_default();
            *config = json!({ "account_id": account["id"], "account_name": account["name"], "currency": account["currency"], "page_id": page["id"].as_str().unwrap_or(""), "page_name": page["name"].as_str().unwrap_or("") });
            if !cfg(config, "page_id").is_empty() {
                let t = s.remote.page_token(key("token"), &cfg(config, "page_id")).await?;
                // Without this, leads still arrive with the regular check.
                config["instant"] = json!(s.public.is_some() && s.remote.watch_page(&cfg(config, "page_id"), &t).await.is_ok());
            }
        }
        "whatsapp" => {
            let numbers = s.remote.wa_numbers(key("token"), &cfg(config, "account_id")).await?;
            let Some(n) = numbers.iter().find(|n| n["id"] == config["number_id"]).or_else(|| (numbers.len() == 1).then(|| &numbers[0])) else {
                if numbers.is_empty() {
                    return Err(Fault { text: "This WhatsApp account has no phone number yet. Add one in Meta's WhatsApp Manager.".into(), access: false, again: false });
                }
                return Ok(Some(json!({ "numbers": numbers })));
            };
            *config = json!({ "account_id": config["account_id"], "number_id": n["id"], "number_name": n["name"] });
            s.remote.wa_watch(key("token"), &cfg(config, "account_id")).await?;
        }
        "sarvam" => {
            s.remote.sarvam_calls(config, key("api_key"), Utc::now() - Duration::minutes(5)).await?;
        }
        "pictures" => {
            s.remote.gemini_check(key("api_key")).await?;
        }
        "voice" => {
            // the only way to ask whether the key works; costs a few paise
            s.remote.speak(key("api_key"), "Hi", "en-IN", "priya").await?;
        }
        "youtube" => {
            let a = Account { config: config.clone(), secret: secret.clone(), status: String::new() };
            let (t, _) = fresh_google_key(s, &a).await?;
            config["channel"] = json!(s.remote.channel(&t).await?);
        }
        "google" => {
            let a = Account { config: config.clone(), secret: secret.clone(), status: String::new() };
            *s.google.lock().await = None;
            let t = google_key(s, &a).await?;
            let mut customer = digits(&cfg(config, "customer_id"));
            if customer.is_empty() {
                let all = s.remote.google_accounts(&t).await?;
                match all.as_slice() {
                    [one] => customer = one.clone(),
                    [] => return Err(Fault { text: "This Google sign-in has no Google Ads account.".into(), access: false, again: false }),
                    _ => return Ok(Some(json!({ "customers": all }))),
                }
            }
            let manager = digits(&cfg(config, "manager_id"));
            let (name, currency) = s.remote.google_currency(&t, &customer, &manager).await?;
            config["customer_id"] = json!(customer);
            config["manager_id"] = json!(manager);
            config["account_name"] = json!(name);
            config["currency"] = json!(currency);
        }
        _ => {}
    }
    Ok(None)
}
