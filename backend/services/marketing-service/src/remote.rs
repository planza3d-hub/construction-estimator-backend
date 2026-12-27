//! Meta (Facebook, Instagram, WhatsApp), Google Ads (YouTube) and Sarvam:
//! only what the feature needs, turned into our own words at the border.

use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use serde_json::{Map, Value, json};
use service_kit::env_or;
use web::{Method, RequestBuilder, StatusCode};

#[derive(Debug, Clone)]
pub struct Fault {
    /// In words for the user.
    pub text: String,
    /// The account's access ended: only connecting again helps.
    pub access: bool,
    /// Worth trying again by itself.
    pub again: bool,
}

pub type Got<T> = Result<T, Fault>;

pub fn fault(text: impl Into<String>) -> Fault {
    Fault { text: text.into(), access: false, again: false }
}

#[derive(Clone)]
pub struct Remote {
    pub http: web::Client,
    meta: String,
    pub meta_upload: String,
    pub gemini: String,
    pub picture_model: String,
    pub film_model: String,
    pub speech: String,
    pub youtube: String,
    google: String,
    google_token: String,
    google_login: String,
    sarvam: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AdDay {
    pub campaign: String,
    pub day: NaiveDate,
    pub platform: &'static str,
    pub spend: f64,
    pub impressions: i64,
    pub clicks: i64,
    pub views: i64,
    pub leads: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Campaign {
    pub id: String,
    pub name: String,
    pub active: bool,
    pub objective: String,
}

/// A lead as it arrives from any form.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Incoming {
    pub id: String,
    pub source: String,
    pub campaign: Option<String>,
    pub at: Option<DateTime<Utc>>,
    pub answers: Map<String, Value>,
}

#[derive(Debug, Clone, Default)]
pub struct CallEnd {
    pub status: String,
    pub interaction_id: Option<String>,
    pub seconds: Option<f64>,
    pub reason: Option<String>,
    pub transcript: Value,
    pub variables: Value,
}

pub fn s(v: &Value) -> String {
    match v {
        Value::String(x) => x.clone(),
        Value::Number(x) => x.to_string(),
        _ => String::new(),
    }
}
fn num(v: &Value) -> f64 {
    v.as_f64().or_else(|| v.as_str().and_then(|x| x.parse().ok())).unwrap_or(0.0)
}

fn time(t: &str) -> Option<DateTime<Utc>> {
    // Meta writes +0000, Google a space instead of T
    let t = t.trim().replacen(' ', "T", 1);
    DateTime::parse_from_rfc3339(&t).or_else(|_| DateTime::parse_from_str(&t, "%Y-%m-%dT%H:%M:%S%z")).ok().map(|d| d.with_timezone(&Utc))
}

pub fn digits(v: &str) -> String {
    v.chars().filter(char::is_ascii_digit).collect()
}

impl Remote {
    pub fn new() -> anyhow::Result<Self> {
        let url = |k: &str, d: &str| env_or(k, d).trim_end_matches('/').to_string();
        Ok(Self {
            http: web::Client::builder().connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(60)).redirect(web::redirect::Policy::none()).build()?,
            meta: url("META_API_URL", "https://graph.facebook.com/v27.0"),
            meta_upload: url("META_UPLOAD_URL", "https://rupload.facebook.com"),
            gemini: url("GEMINI_URL", "https://generativelanguage.googleapis.com/v1beta"),
            picture_model: url("PICTURE_MODEL", "gemini-nano-banana-3"),
            film_model: url("FILM_MODEL", "gemini-omni-1.2-flash"),
            speech: url("SARVAM_SPEECH_URL", "https://api.sarvam.ai"),
            youtube: url("YOUTUBE_URL", "https://youtube.googleapis.com"),
            google: url("GOOGLE_ADS_URL", "https://googleads.googleapis.com/v26"),
            google_token: url("GOOGLE_TOKEN_URL", "https://www.googleapis.com/oauth2/v3/token"),
            google_login: url("GOOGLE_LOGIN_URL", "https://accounts.google.com/o/oauth2/v2/auth"),
            sarvam: url("SARVAM_URL", "https://apps.sarvam.ai"),
        })
    }

    pub async fn send(&self, who: &str, req: RequestBuilder) -> Got<Value> {
        let res = req.send().await.map_err(|e| {
            tracing::warn!(who, error = %e.without_url(), "not reachable");
            Fault { again: true, ..fault(format!("{who} could not be reached. It will be tried again.")) }
        })?;
        let status = res.status();
        let body: Value = res.json().await.unwrap_or(Value::Null);
        if status.is_success() && body["error"].is_null() {
            return Ok(body);
        }
        Err(explain(who, status, &body))
    }

    // ── Meta ──

    /// `v27.0`, as the upload addresses repeat it.
    pub fn meta_version(&self) -> &str {
        self.meta.rsplit('/').next().unwrap_or_default()
    }

    pub fn graph(&self, m: Method, path: &str, token: &str) -> RequestBuilder {
        self.http.request(m, format!("{}/{path}", self.meta)).bearer_auth(token)
    }

    /// Every row of a list that Meta hands out in pages.
    async fn pages(&self, path: &str, token: &str, query: &[(&str, String)]) -> Got<Vec<Value>> {
        let mut rows = vec![];
        let mut after = String::new();
        for _ in 0..200 {
            let mut q = query.to_vec();
            if !after.is_empty() {
                q.push(("after", after.clone()));
            }
            let mut page = self.send("Meta", self.graph(Method::GET, path, token).query(&q)).await?;
            if let Some(d) = page["data"].as_array_mut() {
                rows.append(d);
            }
            let next = s(&page["paging"]["cursors"]["after"]);
            if page["paging"]["next"].is_null() || next.is_empty() || next == after {
                return Ok(rows);
            }
            after = next;
        }
        Err(fault("Meta returned more rows than expected. Choose a shorter time."))
    }

    /// Ad accounts and pages this access can see, for the user to pick.
    pub async fn meta_assets(&self, token: &str) -> Got<Value> {
        let q = |f: &str| vec![("fields", f.to_string()), ("limit", "100".to_string())];
        let accounts = self.pages("me/adaccounts", token, &q("id,name,currency")).await?;
        let pages = self.pages("me/accounts", token, &q("id,name")).await?;
        let list = |v: Vec<Value>| v.iter().map(|x| json!({ "id": s(&x["id"]), "name": s(&x["name"]), "currency": x["currency"] })).collect::<Vec<_>>();
        Ok(json!({ "accounts": list(accounts), "pages": list(pages) }))
    }

    pub async fn page_token(&self, token: &str, page: &str) -> Got<String> {
        let v = self.send("Meta", self.graph(Method::GET, page, token).query(&[("fields", "access_token")])).await?;
        let t = s(&v["access_token"]);
        if t.is_empty() { Err(fault("Meta gave no access to this Facebook page. Give the system user full control of the page.")) } else { Ok(t) }
    }

    /// Ask Meta to tell us about new leads at once.
    pub async fn watch_page(&self, page: &str, page_token: &str) -> Got<Value> {
        self.send("Meta", self.graph(Method::POST, &format!("{page}/subscribed_apps"), page_token).query(&[("subscribed_fields", "leadgen")])).await
    }

    pub async fn meta_campaigns(&self, token: &str, account: &str) -> Got<Vec<Campaign>> {
        let rows = self.pages(&format!("{account}/campaigns"), token, &[("fields", "id,name,effective_status,objective".into()), ("limit", "200".into())]).await?;
        Ok(rows.iter().map(|r| Campaign { id: s(&r["id"]), name: s(&r["name"]), active: r["effective_status"] == "ACTIVE", objective: s(&r["objective"]) }).collect())
    }

    pub async fn meta_days(&self, token: &str, account: &str, from: NaiveDate, to: NaiveDate) -> Got<Vec<AdDay>> {
        let rows = self
            .pages(
                &format!("{account}/insights"),
                token,
                &[
                    ("level", "campaign".into()),
                    ("time_increment", "1".into()),
                    ("breakdowns", "publisher_platform".into()),
                    ("time_range", json!({ "since": from, "until": to }).to_string()),
                    ("fields", "campaign_id,spend,impressions,clicks,actions".into()),
                    ("limit", "500".into()),
                ],
            )
            .await?;
        Ok(rows.iter().filter_map(meta_day).collect())
    }

    pub async fn meta_forms(&self, page: &str, page_token: &str) -> Got<Vec<String>> {
        let rows = self.pages(&format!("{page}/leadgen_forms"), page_token, &[("fields", "id".into()), ("limit", "100".into())]).await?;
        Ok(rows.iter().map(|r| s(&r["id"])).collect())
    }

    pub async fn meta_leads(&self, form: &str, page_token: &str, since: DateTime<Utc>) -> Got<Vec<Incoming>> {
        let filter = json!([{ "field": "time_created", "operator": "GREATER_THAN", "value": since.timestamp() }]).to_string();
        let rows = self.pages(&format!("{form}/leads"), page_token, &[("fields", LEAD_FIELDS.into()), ("filtering", filter), ("limit", "100".into())]).await?;
        Ok(rows.iter().map(meta_lead).collect())
    }

    pub async fn meta_lead(&self, id: &str, page_token: &str) -> Got<Incoming> {
        Ok(meta_lead(&self.send("Meta", self.graph(Method::GET, id, page_token).query(&[("fields", LEAD_FIELDS)])).await?))
    }

    pub async fn meta_switch(&self, token: &str, campaign: &str, on: bool) -> Got<Value> {
        self.send("Meta", self.graph(Method::POST, campaign, token).json(&json!({ "status": if on { "ACTIVE" } else { "PAUSED" } }))).await
    }

    // ── WhatsApp ──

    pub async fn wa_numbers(&self, token: &str, account: &str) -> Got<Vec<Value>> {
        let rows = self.pages(&format!("{account}/phone_numbers"), token, &[("fields", "id,display_phone_number,verified_name".into())]).await?;
        Ok(rows.iter().map(|r| json!({ "id": s(&r["id"]), "name": format!("{} · {}", s(&r["verified_name"]), s(&r["display_phone_number"])) })).collect())
    }

    pub async fn wa_watch(&self, token: &str, account: &str) -> Got<Value> {
        self.send("WhatsApp", self.graph(Method::POST, &format!("{account}/subscribed_apps"), token)).await
    }

    pub async fn wa_templates(&self, token: &str, account: &str) -> Got<Vec<Value>> {
        self.pages(&format!("{account}/message_templates"), token, &[("fields", "id,name,language,category,status,rejected_reason".into()), ("limit", "200".into())]).await
    }

    pub async fn wa_submit(&self, token: &str, account: &str, template: &Value) -> Got<Value> {
        self.send("WhatsApp", self.graph(Method::POST, &format!("{account}/message_templates"), token).json(template)).await
    }

    /// The id WhatsApp gives the message.
    pub async fn wa_send(&self, token: &str, number: &str, to: &str, content: Value) -> Got<String> {
        let mut body = json!({ "messaging_product": "whatsapp", "recipient_type": "individual", "to": to });
        if let (Some(b), Some(c)) = (body.as_object_mut(), content.as_object()) {
            b.extend(c.clone());
        }
        let v = self.send("WhatsApp", self.graph(Method::POST, &format!("{number}/messages"), token).json(&body)).await?;
        Ok(s(&v["messages"][0]["id"]))
    }

    // ── Google Ads ──

    pub fn google_login(&self, client: &str, back: &str, state: &str, scope: &str) -> String {
        let q = [("client_id", client), ("redirect_uri", back), ("response_type", "code"), ("scope", scope), ("access_type", "offline"), ("prompt", "consent"), ("state", state)];
        web::Url::parse_with_params(&self.google_login, q).map(String::from).unwrap_or_default()
    }

    pub async fn google_token(&self, form: &[(&str, &str)]) -> Got<Value> {
        self.send("Google", self.http.post(&self.google_token).form(form)).await
    }

    fn ads(&self, m: Method, path: &str, token: &str, manager: &str) -> RequestBuilder {
        let r = self.http.request(m, format!("{}/{path}", self.google)).bearer_auth(token);
        if manager.is_empty() { r } else { r.header("login-customer-id", manager) }
    }

    pub async fn google_accounts(&self, token: &str) -> Got<Vec<String>> {
        let v = self.send("Google Ads", self.ads(Method::GET, "customers:listAccessibleCustomers", token, "")).await?;
        Ok(v["resourceNames"].as_array().into_iter().flatten().map(|x| digits(&s(x))).collect())
    }

    async fn gaql(&self, token: &str, customer: &str, manager: &str, query: &str) -> Got<Vec<Value>> {
        let v = self.send("Google Ads", self.ads(Method::POST, &format!("customers/{customer}/googleAds:searchStream"), token, manager).json(&json!({ "query": query }))).await?;
        let batches = match v {
            Value::Array(a) => a,
            one => vec![one],
        };
        Ok(batches.into_iter().flat_map(|mut b| b["results"].as_array_mut().map(std::mem::take).unwrap_or_default()).collect())
    }

    pub async fn google_currency(&self, token: &str, customer: &str, manager: &str) -> Got<(String, String)> {
        let rows = self.gaql(token, customer, manager, "SELECT customer.descriptive_name, customer.currency_code FROM customer LIMIT 1").await?;
        let c = rows.first().map(|r| r["customer"].clone()).unwrap_or_default();
        Ok((s(&c["descriptiveName"]), s(&c["currencyCode"])))
    }

    pub async fn google_campaigns(&self, token: &str, customer: &str, manager: &str) -> Got<Vec<Campaign>> {
        let q = "SELECT campaign.id, campaign.name, campaign.status, campaign.advertising_channel_type FROM campaign WHERE campaign.status != 'REMOVED'";
        Ok(self.gaql(token, customer, manager, q).await?.iter().map(|r| &r["campaign"]).map(|c| Campaign { id: s(&c["id"]), name: s(&c["name"]), active: c["status"] == "ENABLED", objective: s(&c["advertisingChannelType"]) }).collect())
    }

    pub async fn google_days(&self, token: &str, customer: &str, manager: &str, from: NaiveDate, to: NaiveDate) -> Got<Vec<AdDay>> {
        let q = format!(
            "SELECT campaign.id, campaign.advertising_channel_type, segments.date, metrics.cost_micros, metrics.impressions, metrics.clicks, metrics.conversions, metrics.video_trueview_views \
             FROM campaign WHERE segments.date BETWEEN '{from}' AND '{to}' AND campaign.status != 'REMOVED'"
        );
        Ok(self.gaql(token, customer, manager, &q).await?.iter().filter_map(google_day).collect())
    }

    pub async fn google_leads(&self, token: &str, customer: &str, manager: &str) -> Got<Vec<Incoming>> {
        let q = "SELECT lead_form_submission_data.id, lead_form_submission_data.submission_date_time, lead_form_submission_data.lead_form_submission_fields, campaign.id, campaign.advertising_channel_type \
                 FROM lead_form_submission_data ORDER BY lead_form_submission_data.submission_date_time DESC LIMIT 500";
        Ok(self.gaql(token, customer, manager, q).await?.iter().map(google_lead).collect())
    }

    pub async fn google_switch(&self, token: &str, customer: &str, manager: &str, campaign: &str, on: bool) -> Got<Value> {
        let body = json!({ "operations": [{ "update": { "resourceName": format!("customers/{customer}/campaigns/{campaign}"), "status": if on { "ENABLED" } else { "PAUSED" } }, "updateMask": "status" }] });
        self.send("Google Ads", self.ads(Method::POST, &format!("customers/{customer}/campaigns:mutate"), token, manager).json(&body)).await
    }

    // ── Sarvam ──

    fn analytics(&self, c: &Value, key: &str, path: &str) -> RequestBuilder {
        self.http.get(format!("{}/api/analytics/v1/{}/{}/{}/{path}", self.sarvam, s(&c["org_id"]), s(&c["workspace_id"]), s(&c["app_id"]))).header("X-API-Key", key)
    }

    /// Calls the agent made since then. Also the test that key and ids are right.
    pub async fn sarvam_calls(&self, c: &Value, key: &str, since: DateTime<Utc>) -> Got<Vec<Value>> {
        let q = [("start_datetime", since.to_rfc3339()), ("end_datetime", Utc::now().to_rfc3339()), ("limit", "200".into()), ("include_transcript", "true".into())];
        let mut v = self.send("Sarvam", self.analytics(c, key, "interactions").query(&q)).await?;
        Ok(v["items"].as_array_mut().map(std::mem::take).unwrap_or_default())
    }

    /// The attempt's id.
    pub async fn sarvam_call(&self, c: &Value, key: &str, to: &str, language: &str, variables: Value, hook: Option<String>) -> Got<String> {
        let mut body = json!({
            "app_config": {
                "app_id": c["app_id"], "app_version": num(&c["app_version"]) as i64,
                "connection_config": { "connection_id": c["connection_id"], "agent_phone_number": c["agent_phone"] },
                "agent_variables": variables,
                "app_overrides": { "initial_language_name": language }
            },
            "user_config": { "user_phone_number": to }
        });
        if let Some(url) = hook {
            body["webhook_config"] = json!({ "url": url });
        }
        let url = format!("{}/api/outbounds/v1/orgs/{}/workspaces/{}/outbounds", self.sarvam, s(&c["org_id"]), s(&c["workspace_id"]));
        let v = self.send("Sarvam", self.http.post(url).header("X-API-Key", key).json(&body)).await?;
        let id = s(&v["attempt_id"]);
        if id.is_empty() { Err(fault("Sarvam accepted the call but gave it no number.")) } else { Ok(id) }
    }

    pub async fn sarvam_recording(&self, c: &Value, key: &str, interaction: &str) -> Got<web::Response> {
        let res = self.analytics(c, key, &format!("recordings/{interaction}")).send().await.map_err(|_| fault("Sarvam could not be reached."))?;
        match res.status() {
            x if x.is_success() => Ok(res),
            StatusCode::NOT_FOUND => Err(fault("There is no recording for this call.")),
            _ => Err(fault("Sarvam did not give out the recording.")),
        }
    }
}

const LEAD_FIELDS: &str = "id,created_time,campaign_id,platform,field_data";

pub fn explain(who: &str, status: StatusCode, body: &Value) -> Fault {
    let e = if body.is_array() { &body[0]["error"] } else { &body["error"] };
    let said = [&e["error_user_msg"], &e["message"], &body["error_description"], &body["detail"][0]["msg"], &body["detail"]].into_iter().map(s).find(|t| !t.is_empty()).unwrap_or_default();
    let code = e["code"].as_i64().unwrap_or(0);
    tracing::warn!(who, status = status.as_u16(), code, said, "refused");
    let said: String = said.chars().take(300).collect();
    if status == StatusCode::UNAUTHORIZED || (code == 190 && who != "Google Ads") || e == "invalid_grant" {
        return Fault { access: true, ..fault(format!("{who} no longer accepts the key. Connect the account again. {said}").trim_end().to_string()) };
    }
    let busy = status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() || (matches!(who, "Meta" | "Facebook" | "Instagram") && matches!(code, 4 | 17 | 32 | 613 | 80000..=80014));
    if busy {
        return Fault { again: true, ..fault(format!("{who} is busy at the moment. It will be tried again.")) };
    }
    fault(if said.is_empty() { format!("{who} refused the request ({status}).") } else { format!("{who} says: {said}") })
}

fn meta_platform(p: &str) -> &'static str {
    match p {
        "instagram" | "ig" => "instagram",
        "facebook" | "fb" | "messenger" | "audience_network" | "" => "facebook",
        "whatsapp" => "whatsapp",
        _ => "facebook",
    }
}

fn meta_day(r: &Value) -> Option<AdDay> {
    let action = |names: &[&str]| {
        // the names overlap: take the first that is present, never the sum
        names.iter().find_map(|n| r["actions"].as_array()?.iter().find(|a| a["action_type"] == *n).map(|a| num(&a["value"]) as i64)).unwrap_or(0)
    };
    Some(AdDay {
        campaign: s(&r["campaign_id"]),
        day: s(&r["date_start"]).parse().ok()?,
        platform: meta_platform(&s(&r["publisher_platform"])),
        spend: num(&r["spend"]),
        impressions: num(&r["impressions"]) as i64,
        clicks: num(&r["clicks"]) as i64,
        views: action(&["video_view"]),
        leads: action(&["lead", "onsite_conversion.lead_grouped", "leadgen_grouped"]),
    })
}

fn meta_lead(r: &Value) -> Incoming {
    let answers = r["field_data"].as_array().into_iter().flatten().map(|f| (s(&f["name"]), json!(f["values"].as_array().into_iter().flatten().map(s).collect::<Vec<_>>().join(", ")))).collect();
    let campaign = Some(s(&r["campaign_id"])).filter(|c| !c.is_empty());
    Incoming { id: format!("meta:{}", s(&r["id"])), source: meta_platform(&s(&r["platform"])).into(), campaign, at: time(&s(&r["created_time"])), answers }
}

/// Google shows video and Demand Gen campaigns on YouTube.
fn google_platform(channel: &Value) -> &'static str {
    if matches!(channel.as_str(), Some("VIDEO" | "DEMAND_GEN")) { "youtube" } else { "google" }
}

fn google_day(r: &Value) -> Option<AdDay> {
    let m = &r["metrics"];
    Some(AdDay {
        campaign: s(&r["campaign"]["id"]),
        day: s(&r["segments"]["date"]).parse().ok()?,
        platform: google_platform(&r["campaign"]["advertisingChannelType"]),
        spend: num(&m["costMicros"]) / 1e6,
        impressions: num(&m["impressions"]) as i64,
        clicks: num(&m["clicks"]) as i64,
        views: num(&m["videoTrueviewViews"]) as i64,
        leads: num(&m["conversions"]).round() as i64,
    })
}

fn google_lead(r: &Value) -> Incoming {
    let d = &r["leadFormSubmissionData"];
    let answers = d["leadFormSubmissionFields"].as_array().into_iter().flatten().map(|f| (s(&f["fieldType"]).to_lowercase(), json!(s(&f["fieldValue"])))).collect();
    Incoming { id: format!("google:{}", s(&d["id"])), source: google_platform(&r["campaign"]["advertisingChannelType"]).into(), campaign: Some(s(&r["campaign"]["id"])), at: time(&s(&d["submissionDateTime"])), answers }
}

/// Google's own notice about a lead form.
pub fn google_notice(v: &Value) -> Incoming {
    let answers = v["user_column_data"].as_array().into_iter().flatten().map(|f| (s(&f["column_id"]).to_lowercase(), json!(s(&f["string_value"])))).collect();
    let video = !matches!(s(&v["creative_id"]).as_str(), "" | "0");
    Incoming { id: format!("google:{}", s(&v["lead_id"])), source: if video { "youtube" } else { "google" }.into(), campaign: Some(s(&v["campaign_id"])).filter(|c| !c.is_empty()), at: time(&s(&v["lead_submit_time"])), answers }
}

/// The result of a call, from Sarvam's notice or from its list of calls.
pub fn call_end(v: &Value) -> CallEnd {
    let listed = !v["attempted_at"].is_null() || !v["duration_in_seconds"].is_null();
    let reason = Some(s(&v["failure_reason"])).filter(|r| !r.is_empty());
    let seconds = v["duration"].as_f64().or(v["duration_in_seconds"].as_f64());
    let status = match v["status"].as_str() {
        Some(x @ ("connected" | "no_answer" | "busy")) => x,
        Some(_) => "failed",
        None if listed && seconds.unwrap_or(0.0) > 0.0 => "connected",
        None if reason.as_deref().is_some_and(|r| r.to_lowercase().contains("busy")) => "busy",
        None if reason.as_deref().is_some_and(|r| r.to_lowercase().contains("answer")) => "no_answer",
        None => "failed",
    };
    let talk = if v["interaction_transcript"].is_array() { &v["interaction_transcript"] } else { &v["transcript"] };
    let transcript = talk.as_array().into_iter().flatten().map(|t| {
        let who = if t["role"] == "user" { "customer" } else { "agent" };
        let text = [&t["en_text"], &t["content"], &t["text"]].into_iter().map(s).find(|x| !x.is_empty()).unwrap_or_default();
        json!({ "who": who, "text": text })
    });
    let vars = if v["final_agent_variables"].is_object() { &v["final_agent_variables"] } else { &v["agent_variables"] };
    CallEnd { status: status.into(), interaction_id: Some(s(&v["interaction_id"])).filter(|x| !x.is_empty()), seconds, reason, transcript: transcript.collect(), variables: vars.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_meta() {
        let d = meta_day(&json!({ "campaign_id": "7", "date_start": "2026-12-01", "publisher_platform": "instagram", "spend": "412.50", "impressions": "900", "clicks": "31",
            "actions": [{ "action_type": "onsite_conversion.lead_grouped", "value": "4" }, { "action_type": "lead", "value": "4" }, { "action_type": "video_view", "value": "120" }] })).unwrap();
        assert_eq!((d.platform, d.spend, d.leads, d.views), ("instagram", 412.5, 4, 120));
        let l = meta_lead(&json!({ "id": "55", "created_time": "2026-12-01T08:49:14+0000", "platform": "ig", "field_data": [{ "name": "full_name", "values": ["Asha R"] }] }));
        assert_eq!((l.id.as_str(), l.source.as_str(), l.at.is_some(), &l.answers["full_name"]), ("meta:55", "instagram", true, &json!("Asha R")));
    }

    #[test]
    fn reads_google() {
        let d = google_day(&json!({ "campaign": { "id": "9", "advertisingChannelType": "VIDEO" }, "segments": { "date": "2026-12-01" }, "metrics": { "costMicros": "1500000", "impressions": "10", "clicks": "2", "conversions": 1.0, "videoTrueviewViews": "7" } })).unwrap();
        assert_eq!((d.platform, d.spend, d.leads, d.views), ("youtube", 1.5, 1, 7));
        let l = google_lead(&json!({ "leadFormSubmissionData": { "id": "x", "submissionDateTime": "2026-01-01 12:32:45+05:30", "leadFormSubmissionFields": [{ "fieldType": "PHONE_NUMBER", "fieldValue": "+919876543210" }] }, "campaign": { "id": "9", "advertisingChannelType": "SEARCH" } }));
        assert_eq!((l.source.as_str(), l.at.is_some(), &l.answers["phone_number"]), ("google", true, &json!("+919876543210")));
        assert_eq!(google_notice(&json!({ "lead_id": "q", "campaign_id": 12, "creative_id": 0, "user_column_data": [{ "column_id": "EMAIL", "string_value": "a@b.in" }] })).campaign.as_deref(), Some("12"));
    }

    #[test]
    fn reads_call_results() {
        let a = call_end(&json!({ "status": "connected", "duration": 16.8, "interaction_id": "20261220/x", "interaction_transcript": [{ "role": "agent", "en_text": "Hello" }, { "role": "user", "en_text": "Yes" }], "final_agent_variables": { "outcome": "interested" } }));
        assert_eq!((a.status.as_str(), &a.transcript[1]["who"], &a.variables["outcome"]), ("connected", &json!("customer"), &json!("interested")));
        assert_eq!(call_end(&json!({ "status": "no_answer", "duration": null })).status, "no_answer");
        assert_eq!(call_end(&json!({ "attempted_at": "x", "duration_in_seconds": 40 })).status, "connected");
        assert_eq!(call_end(&json!({ "attempted_at": "x", "duration_in_seconds": 0, "failure_reason": "exotel: busy" })).status, "busy");
    }

    #[test]
    fn explains() {
        let e = explain("Meta", StatusCode::BAD_REQUEST, &json!({ "error": { "message": "Session has expired", "code": 190 } }));
        assert!(e.access && !e.again);
        assert!(explain("Meta", StatusCode::BAD_REQUEST, &json!({ "error": { "message": "limit", "code": 17 } })).again);
        assert!(explain("Google", StatusCode::BAD_REQUEST, &json!({ "error": "invalid_grant", "error_description": "Token has been revoked." })).access);
        assert_eq!(explain("Google Ads", StatusCode::BAD_REQUEST, &json!([{ "error": { "message": "bad query" } }])).text, "Google Ads says: bad query");
    }
}
