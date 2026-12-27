//! Notices from outside. These paths need no sign-in, so each one proves in
//! its own way who is calling: a signature, a key or a secret address.

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use service_kit::{ApiError, ApiResult};
use uuid::Uuid;

use crate::accounts::{self, load};
use crate::remote::{Incoming, call_end, digits, google_notice};
use crate::store;
use crate::vault::{same, sign};
use crate::{App, work, wrong};

async fn word(s: &App, column: &str) -> ApiResult<String> {
    let row: Value = sqlx::query_scalar("SELECT jsonb_build_object('lead_key', lead_key, 'google_key', google_key, 'meta_word', meta_word) FROM mkt_settings").fetch_one(&s.db).await.map_err(wrong)?;
    Ok(row[column].as_str().unwrap_or("").to_string())
}

#[derive(Deserialize)]
pub struct MetaHello {
    #[serde(rename = "hub.verify_token", default)]
    token: String,
    #[serde(rename = "hub.challenge", default)]
    challenge: String,
}

/// Meta asks once whether this address is ours.
pub async fn meta_hello(State(s): State<App>, Query(q): Query<MetaHello>) -> ApiResult<String> {
    if same(&q.token, &word(&s, "meta_word").await?) { Ok(q.challenge) } else { Err(ApiError::forbidden()) }
}

pub async fn meta(State(s): State<App>, headers: HeaderMap, body: Bytes) -> ApiResult<StatusCode> {
    let given = headers.get("x-hub-signature-256").and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("sha256=")).unwrap_or("");
    let mut known = false;
    for p in ["meta", "whatsapp"] {
        if let Some(a) = load(&s, p).await.map_err(wrong)? {
            known |= !a.key("app_secret").is_empty() && same(given, &sign(a.key("app_secret"), &body));
        }
    }
    if !known {
        return Err(ApiError::forbidden());
    }
    let v: Value = serde_json::from_slice(&body).map_err(|_| ApiError::bad_request("not JSON"))?;
    // Meta waits only briefly for the answer, so the work goes on afterwards.
    tokio::spawn(async move {
        for change in v["entry"].as_array().into_iter().flatten().flat_map(|e| e["changes"].as_array().into_iter().flatten()) {
            let r = match change["field"].as_str() {
                Some("leadgen") => new_lead(&s, &change["value"]).await,
                Some("messages") => chat(&s, &change["value"]).await,
                Some("message_template_status_update") => {
                    let _ = accounts::sync_templates(&s).await;
                    Ok(())
                }
                _ => Ok(()),
            };
            if let Err(e) = r {
                tracing::error!(error = %e, "notice from Meta");
            }
        }
    });
    Ok(StatusCode::OK)
}

async fn new_lead(s: &App, v: &Value) -> store::Db<()> {
    let Some(a) = accounts::ready(s, "meta").await else { return Ok(()) };
    let id = v["leadgen_id"].as_str().map(str::to_string).or_else(|| v["leadgen_id"].as_u64().map(|n| n.to_string())).unwrap_or_default();
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(());
    }
    let lead = async { s.remote.meta_lead(&id, &s.remote.page_token(a.key("token"), a.get("page_id")).await?).await }.await;
    match lead {
        Ok(e) => {
            store::add_enquiry(&s.db, &e, &store::settings(&s.db).await?).await?;
        }
        // the regular check brings it within minutes
        Err(f) => tracing::warn!(error = f.text, "lead not read yet"),
    }
    Ok(())
}

async fn chat(s: &App, v: &Value) -> store::Db<()> {
    let Some(a) = accounts::ready(s, "whatsapp").await else { return Ok(()) };
    if v["metadata"]["phone_number_id"].as_str() != Some(a.get("number_id")) {
        return Ok(());
    }
    for m in v["messages"].as_array().into_iter().flatten() {
        let (id, from) = (m["id"].as_str().unwrap_or(""), digits(m["from"].as_str().unwrap_or("")));
        if id.is_empty() || from.is_empty() {
            continue;
        }
        let kind = m["type"].as_str().unwrap_or("message");
        let text = [&m["text"]["body"], &m["button"]["text"], &m["interactive"]["button_reply"]["title"], &m["interactive"]["list_reply"]["title"], &m[kind]["caption"]]
            .into_iter()
            .find_map(|t| t.as_str().map(str::to_string))
            .unwrap_or_else(|| format!("[{kind}] Open WhatsApp on your phone to see it."));
        let at = m["timestamp"].as_str().and_then(|t| t.parse().ok()).and_then(|t| DateTime::from_timestamp(t, 0)).unwrap_or_else(Utc::now);
        incoming(s, id, &format!("+{from}"), v["contacts"][0]["profile"]["name"].as_str().unwrap_or(""), &text, at).await?;
    }
    for st in v["statuses"].as_array().into_iter().flatten() {
        let status = match st["status"].as_str() {
            Some("played") => "read",
            Some(x @ ("sent" | "delivered" | "read" | "failed")) => x,
            _ => continue,
        };
        let e = &st["errors"][0];
        let error = [&e["error_data"]["details"], &e["message"], &e["title"]].into_iter().find_map(|t| t.as_str());
        // notices can overtake each other: never go back from read to delivered
        sqlx::query(
            "UPDATE mkt_messages SET status = $2, error = $3 WHERE remote_id = $1 AND array_position(ARRAY['queued','sending','sent','delivered','read'], status) < COALESCE(array_position(ARRAY['queued','sending','sent','delivered','read'], $2), 9)",
        )
        .bind(st["id"].as_str())
        .bind(status)
        .bind(error)
        .execute(&s.db)
        .await?;
    }
    Ok(())
}

async fn incoming(s: &App, id: &str, phone: &str, name: &str, text: &str, at: DateTime<Utc>) -> store::Db<()> {
    let seen: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM mkt_messages WHERE remote_id = $1)").bind(id).fetch_one(&s.db).await?;
    if seen {
        return Ok(());
    }
    let known: Option<Uuid> = sqlx::query_scalar("SELECT id FROM mkt_leads WHERE phone = $1").bind(phone).fetch_optional(&s.db).await?;
    let lead = match known {
        Some(l) => l,
        None => {
            let answers = json!({ "name": name, "phone": phone, "message": text }).as_object().cloned().unwrap_or_default();
            let e = Incoming { id: format!("whatsapp:{id}"), source: "whatsapp".into(), campaign: None, at: Some(at), answers };
            store::add_enquiry(&s.db, &e, &store::settings(&s.db).await?).await?.lead
        }
    };
    sqlx::query("INSERT INTO mkt_messages (id, lead_id, incoming, text, status, remote_id, created_at) VALUES ($1, $2, TRUE, $3, 'received', $4, $5) ON CONFLICT (remote_id) DO NOTHING")
        .bind(Uuid::new_v4())
        .bind(lead)
        .bind(text)
        .bind(id)
        .bind(at)
        .execute(&s.db)
        .await?;
    // A person who writes to us may be answered, however old the enquiry is.
    sqlx::query("UPDATE mkt_leads SET last_reply_at = GREATEST(last_reply_at, $2), enquired_at = GREATEST(enquired_at, $2), updated_at = now() WHERE id = $1").bind(lead).bind(at).execute(&s.db).await?;
    if crate::rules::wants_stop(text) {
        sqlx::query("UPDATE mkt_leads SET do_not_contact = TRUE, consent = FALSE WHERE id = $1").bind(lead).execute(&s.db).await?;
        sqlx::query("UPDATE mkt_calls SET status = 'cancelled', reason = 'The person asked not to be contacted.', ended_at = now() WHERE lead_id = $1 AND status = 'queued'").bind(lead).execute(&s.db).await?;
        store::log(&s.db, lead, "change", "Asked on WhatsApp not to be contacted any more", None).await?;
    }
    Ok(())
}

pub async fn google(State(s): State<App>, Json(v): Json<Value>) -> Response {
    let answer = |c: StatusCode, m: &str| (c, Json(if m.is_empty() { json!({}) } else { json!({ "message": m }) })).into_response();
    let Ok(key) = word(&s, "google_key").await else { return answer(StatusCode::SERVICE_UNAVAILABLE, "try again") };
    if !same(v["google_key"].as_str().unwrap_or(""), &key) {
        return answer(StatusCode::FORBIDDEN, "wrong key");
    }
    if v["is_test"] == true || v["lead_id"].as_str().unwrap_or("").is_empty() {
        return answer(StatusCode::OK, "");
    }
    let r = async { store::add_enquiry(&s.db, &google_notice(&v), &store::settings(&s.db).await?).await }.await;
    match r {
        Ok(_) => answer(StatusCode::OK, ""),
        Err(e) => {
            tracing::error!(error = %e, "lead from Google");
            answer(StatusCode::SERVICE_UNAVAILABLE, "try again")
        }
    }
}

#[derive(Deserialize)]
pub struct Back {
    #[serde(default)]
    code: String,
    #[serde(default)]
    state: String,
}

/// The user comes back from Google's sign-in page.
pub async fn google_back(State(s): State<App>, Query(q): Query<Back>) -> Redirect {
    let done = |r: &str| Redirect::to(&format!("{}/marketing/setup?google={r}", s.web_app));
    // ads and YouTube each have a sign-in; the state tells which one comes back
    let mut found = None;
    for p in ["google", "youtube"] {
        if let Ok(Some(a)) = load(&s, p).await
            && !q.code.is_empty()
            && same(&q.state, a.key("state"))
        {
            found = Some((p, a));
        }
    }
    let Some((provider, a)) = found else { return done("failed") };
    let back = s.google_back();
    let form = [("grant_type", "authorization_code"), ("code", q.code.as_str()), ("client_id", a.get("client_id")), ("client_secret", a.key("client_secret")), ("redirect_uri", back.as_str())];
    let token = match s.remote.google_token(&form).await {
        Ok(v) => v["refresh_token"].as_str().unwrap_or("").to_string(),
        Err(f) => {
            accounts::failed(&s, provider, &f).await;
            return done("failed");
        }
    };
    if token.is_empty() {
        return done("failed");
    }
    let (mut config, secret) = (a.config.clone(), json!({ "client_secret": a.key("client_secret"), "refresh_token": token }));
    let choice = accounts::check(&s, provider, &mut config, &secret).await;
    let status = match &choice {
        Ok(None) => "connected",
        Ok(Some(c)) => {
            config["choose"] = c.clone();
            "pending"
        }
        Err(_) => "pending",
    };
    if accounts::save(&s, provider, &config, &secret, status).await.is_err() {
        return done("failed");
    }
    if let Err(f) = &choice {
        accounts::failed(&s, provider, f).await;
    }
    done(match (choice, status) {
        (Err(_), _) => "failed",
        (_, "connected") => "connected",
        _ => "choose",
    })
}

pub async fn sarvam(State(s): State<App>, Path((id, key)): Path<(Uuid, String)>, Json(v): Json<Value>) -> ApiResult<StatusCode> {
    let row: Option<(String, Option<String>)> = sqlx::query_as("SELECT hook_key, attempt_id FROM mkt_calls WHERE id = $1").bind(id).fetch_optional(&s.db).await.map_err(wrong)?;
    let (want, attempt) = row.ok_or_else(ApiError::forbidden)?;
    if !same(&key, &want) || attempt.is_some_and(|a| v["attempt_id"].as_str().is_some_and(|b| a != b)) {
        return Err(ApiError::forbidden());
    }
    let settings = store::settings(&s.db).await.map_err(wrong)?;
    work::finish_call(&s, id, call_end(&v), &settings).await.map_err(wrong)?;
    Ok(StatusCode::OK)
}

#[derive(Deserialize)]
pub struct From {
    source: Option<String>,
}

/// Leads from the company's website, a property portal or any other tool.
pub async fn lead(State(s): State<App>, Path(key): Path<String>, Query(q): Query<From>, headers: HeaderMap, body: Bytes) -> ApiResult<Response> {
    if !same(&key, &word(&s, "lead_key").await?) {
        return Err(ApiError::forbidden());
    }
    let kind = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
    let answers: Map<String, Value> = if kind.starts_with("application/x-www-form-urlencoded") {
        let req = axum::http::Request::builder().method("POST").header(header::CONTENT_TYPE, "application/x-www-form-urlencoded").body(axum::body::Body::from(body.clone())).map_err(ApiError::internal)?;
        let axum::Form(m) = <axum::Form<Map<String, Value>> as axum::extract::FromRequest<()>>::from_request(req, &()).await.map_err(|_| ApiError::bad_request("the form could not be read"))?;
        m
    } else {
        serde_json::from_slice(&body).map_err(|_| ApiError::bad_request("send the answers as JSON or as a form"))?
    };
    if answers.len() > 60 {
        return Err(ApiError::validation("too many fields"));
    }
    let p = crate::rules::person(&answers);
    if p.phone.is_none() && p.email.is_none() {
        return Err(ApiError::validation("a phone number or an email address is needed"));
    }
    // a double click or a repeat on the same day is the same enquiry
    let id = answers.get("id").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| sign(&Utc::now().format("%F").to_string(), &body));
    let source = match q.source.as_deref() {
        Some(x @ ("portal" | "facebook" | "instagram" | "youtube" | "google" | "referral")) => x,
        _ => "website",
    };
    let e = Incoming { id: format!("form:{}", id.chars().take(120).collect::<String>()), source: source.into(), campaign: None, at: None, answers };
    let r = async { store::add_enquiry(&s.db, &e, &store::settings(&s.db).await?).await }.await.map_err(wrong)?;
    // A plain form on a website shows whatever comes back to the visitor.
    if kind.starts_with("application/x-www-form-urlencoded") && headers.get(header::ACCEPT).and_then(|v| v.to_str().ok()).is_some_and(|a| a.contains("text/html")) {
        return Ok(Html(THANKS).into_response());
    }
    Ok(Json(json!({ "ok": true, "new": r.new })).into_response())
}

const THANKS: &str = "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>Thank you</title>\
<body style=\"font:18px system-ui,sans-serif;display:grid;place-content:center;min-height:90vh;margin:0;padding:24px;text-align:center\"><h1 style=\"font-size:28px;margin:0\">Thank you</h1><p>We have your enquiry and will contact you soon.</p>";
