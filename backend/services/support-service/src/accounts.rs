//! WhatsApp (Meta's Cloud API) and the mail server.

use std::time::Duration;

use lettre::message::{Mailbox, MultiPart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use service_kit::env_or;

use crate::alerts::Trouble;

/// WhatsApp lets a business write first only with a text it has approved.
pub const TEMPLATE: &str = "help_request_alert";
pub const TEMPLATE_BODY: &str = "Help center: {{1}}\nFrom: {{2}}\nAbout: {{3}}\n\n{{4}}\n\nOpen the help center to answer.";

#[derive(Clone, Serialize, Deserialize)]
pub struct WhatsApp {
    pub token: String,
    /// "Phone number ID" and "WhatsApp Business Account ID" in Meta's words.
    pub number_id: String,
    pub account_id: String,
    #[serde(default)]
    pub shown: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Mail {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    pub from: String,
    pub from_name: String,
}

#[derive(Clone)]
pub struct Remote {
    http: web::Client,
    meta: String,
}

fn stop(text: impl Into<String>) -> Trouble {
    Trouble { text: text.into(), again: false }
}

impl Remote {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self {
            http: web::Client::builder().connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(30)).redirect(web::redirect::Policy::none()).build()?,
            meta: env_or("META_API_URL", "https://graph.facebook.com/v27.0").trim_end_matches('/').to_string(),
        })
    }

    async fn call(&self, req: web::RequestBuilder) -> Result<Value, Trouble> {
        let res = req.send().await.map_err(|e| {
            tracing::warn!(error = %e.without_url(), "WhatsApp not reachable");
            Trouble { text: "WhatsApp could not be reached.".into(), again: true }
        })?;
        let status = res.status();
        let v: Value = res.json().await.unwrap_or(Value::Null);
        if status.is_success() && v["error"].is_null() {
            return Ok(v);
        }
        Err(explain(status.as_u16(), &v["error"]))
    }

    /// Looks the number up and hands in the text of the alerts.
    pub async fn check(&self, w: &mut WhatsApp) -> Result<(), Trouble> {
        let v = self.call(self.http.get(format!("{}/{}", self.meta, w.number_id)).bearer_auth(&w.token).query(&[("fields", "display_phone_number,verified_name")])).await?;
        w.shown = [v["verified_name"].as_str(), v["display_phone_number"].as_str()].into_iter().flatten().collect::<Vec<_>>().join(", ");
        if self.approved(w).await?.is_empty() {
            let body = json!({ "name": TEMPLATE, "language": "en", "category": "UTILITY", "components": [{ "type": "BODY", "text": TEMPLATE_BODY,
                "example": { "body_text": [["Problem #1001", "Asha Rao", "The 3D view stays white", "Since this morning the 3D view of my plan is empty."]] } }] });
            self.call(self.http.post(format!("{}/{}/message_templates", self.meta, w.account_id)).bearer_auth(&w.token).json(&body)).await?;
        }
        Ok(())
    }

    /// `APPROVED`, `PENDING`, `REJECTED` …, or nothing when it was never handed in.
    pub async fn approved(&self, w: &WhatsApp) -> Result<String, Trouble> {
        let v = self.call(self.http.get(format!("{}/{}/message_templates", self.meta, w.account_id)).bearer_auth(&w.token).query(&[("name", TEMPLATE), ("fields", "name,language,status")])).await?;
        Ok(v["data"].as_array().into_iter().flatten().find(|t| t["name"] == TEMPLATE && t["language"] == "en").and_then(|t| t["status"].as_str()).unwrap_or_default().to_string())
    }

    pub async fn whatsapp(&self, w: &WhatsApp, to: &str, content: &Value) -> Result<(), Trouble> {
        let params: Vec<Value> = content["params"].as_array().into_iter().flatten().map(|p| json!({ "type": "text", "text": p })).collect();
        let body = json!({ "messaging_product": "whatsapp", "recipient_type": "individual", "to": to, "type": "template",
            "template": { "name": TEMPLATE, "language": { "code": "en" }, "components": [{ "type": "body", "parameters": params }] } });
        self.call(self.http.post(format!("{}/{}/messages", self.meta, w.number_id)).bearer_auth(&w.token).json(&body)).await.map(|_| ())
    }
}

/// Meta's error codes in plain words.
fn explain(status: u16, e: &Value) -> Trouble {
    let said = e["error_user_msg"].as_str().or(e["message"].as_str()).unwrap_or("no reason given");
    match e["code"].as_i64().unwrap_or_default() {
        190 => stop("WhatsApp does not accept the access token. It may be mistyped or have run out; a permanent one keeps working."),
        10 | 200 => stop("The access token has no right to send WhatsApp messages. It needs whatsapp_business_messaging and whatsapp_business_management."),
        132001 | 132015 | 132016 => Trouble { text: "WhatsApp has not approved the alert text yet. That usually takes a few minutes.".into(), again: true },
        131030 => stop("This number is not on the list of test numbers in Meta. Add it there, or use a real business number."),
        131026 => stop("This number has no WhatsApp."),
        4 | 80007 | 130429 | 131048 | 131056 => Trouble { text: "WhatsApp asks to wait before more messages are sent.".into(), again: true },
        _ => Trouble { text: format!("WhatsApp: {}", crate::rules::short(said, 220)), again: status >= 500 },
    }
}

// ── mail ──

fn transport(m: &Mail) -> Result<AsyncSmtpTransport<Tokio1Executor>, Trouble> {
    type T = AsyncSmtpTransport<Tokio1Executor>;
    let b = if matches!(m.host.as_str(), "localhost" | "127.0.0.1") {
        // a mail program on this very machine; everything else is encrypted
        Ok(T::builder_dangerous(&m.host))
    } else if m.port == 465 {
        T::relay(&m.host)
    } else {
        T::starttls_relay(&m.host)
    };
    let b = b.map_err(|_| stop("This mail server address is not right."))?.port(m.port).timeout(Some(Duration::from_secs(20)));
    Ok(if m.user.is_empty() { b } else { b.credentials(Credentials::new(m.user.clone(), m.password.clone())) }.build())
}

fn mail_trouble(e: lettre::transport::smtp::Error) -> Trouble {
    let code = e.status().map(|c| c.to_string()).unwrap_or_default();
    tracing::warn!(error = %e, "mail server");
    match code.as_str() {
        "534" | "535" | "530" => stop("The mail server refused the user name or password. Gmail and Outlook need an app password, not the usual one."),
        _ if e.is_permanent() => stop(format!("The mail server refused it: {}", crate::rules::short(&e.to_string(), 200))),
        _ if e.is_transient() => Trouble { text: "The mail server asks to try again later.".into(), again: true },
        _ => Trouble { text: "The mail server could not be reached. Check its address and port.".into(), again: true },
    }
}

pub async fn check_mail(m: &Mail) -> Result<(), Trouble> {
    match transport(m)?.test_connection().await {
        Ok(true) => Ok(()),
        Ok(false) => Err(Trouble { text: "The mail server did not answer.".into(), again: true }),
        Err(e) => Err(mail_trouble(e)),
    }
}

pub async fn mail(m: &Mail, to: &str, c: &Value) -> Result<(), Trouble> {
    let from = Mailbox::new(Some(m.from_name.clone()).filter(|n| !n.is_empty()), m.from.parse().map_err(|_| stop("The sender address is not right."))?);
    let to = Mailbox::new(None, to.parse().map_err(|_| stop("This email address is not right."))?);
    let msg = Message::builder().from(from).to(to).subject(c["subject"].as_str().unwrap_or("Help center"))
        .multipart(MultiPart::alternative_plain_html(plain(c), html(c, &m.from_name)))
        .map_err(|e| stop(format!("The mail could not be written: {e}")))?;
    transport(m)?.send(msg).await.map(|_| ()).map_err(mail_trouble)
}

fn facts(c: &Value) -> impl Iterator<Item = (&str, &str)> {
    c["facts"].as_array().into_iter().flatten().filter_map(|f| Some((f[0].as_str()?, f[1].as_str()?))).filter(|f| !f.1.is_empty())
}

fn plain(c: &Value) -> String {
    let t = |k: &str| c[k].as_str().unwrap_or_default().to_string();
    let facts: Vec<String> = facts(c).map(|(k, v)| format!("{k}: {v}")).collect();
    [t("heading"), t("tag"), t("title"), t("text"), facts.join("\n"), format!("{}: {}", t("button"), t("link"))].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("\n\n")
}

fn esc(t: &str) -> String {
    t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\n', "<br>")
}

/// Tables and styles on every element: mail programs know nothing newer.
fn html(c: &Value, brand: &str) -> String {
    let t = |k: &str| esc(c[k].as_str().unwrap_or_default());
    let part = |v: String, open: &str| if v.is_empty() { v } else { format!("<p style=\"{open}\">{v}</p>") };
    let rows: String = facts(c).map(|(k, v)| format!("<tr><td style=\"padding:4px 16px 4px 0;color:#596069\">{}</td><td style=\"padding:4px 0;color:#14181c\">{}</td></tr>", esc(k), esc(v))).collect();
    format!(
        "<!doctype html><html><body style=\"margin:0;background:#f1f1ee;font-family:-apple-system,'Segoe UI',Roboto,Arial,sans-serif\">\
         <table role=\"presentation\" width=\"100%\" cellspacing=\"0\" cellpadding=\"0\"><tr><td align=\"center\" style=\"padding:32px 16px\">\
         <table role=\"presentation\" width=\"560\" cellspacing=\"0\" cellpadding=\"0\" style=\"max-width:560px;width:100%;background:#ffffff;border-radius:12px;overflow:hidden\">\
         <tr><td style=\"background:#14181c;padding:18px 28px;color:#f7ce51;font-size:15px;font-weight:700\">{}</td></tr>\
         <tr><td style=\"padding:28px;font-size:15px;line-height:1.55;color:#14181c\">\
         <h1 style=\"margin:0 0 12px;font-size:22px;line-height:1.25\">{}</h1>{}{}{}\
         <table role=\"presentation\" cellspacing=\"0\" cellpadding=\"0\" style=\"margin:20px 0;font-size:14px\">{rows}</table>\
         <a href=\"{}\" style=\"display:inline-block;background:#f7ce51;color:#14181c;text-decoration:none;font-weight:700;padding:12px 22px;border-radius:8px\">{}</a>\
         </td></tr></table></td></tr></table></body></html>",
        esc(if brand.is_empty() { "Help center" } else { brand }),
        t("heading"),
        part(t("tag"), "display:inline-block;margin:0 0 12px;padding:3px 10px;border-radius:99px;background:#fbe3df;color:#9b1c12;font-size:13px;font-weight:600"),
        part(t("title"), "margin:0 0 8px;font-weight:600"),
        part(t("text"), "margin:0;color:#3a4147"),
        t("link"),
        t("button"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mail_shows_words_and_never_runs_them() {
        let c = json!({ "heading": "Asha needs help", "title": "<img src=x onerror=alert(1)>", "text": "a & b\nc", "facts": [["From", "\"Asha\""], ["Email", ""]], "button": "Open", "link": "https://x.in/help" });
        let h = html(&c, "Planza3D");
        assert!(!h.contains("<img") && h.contains("&lt;img") && h.contains("a &amp; b<br>c") && !h.contains(">Email<"));
        assert!(plain(&c).ends_with("Open: https://x.in/help"));
    }

    #[test]
    fn troubles_that_pass_are_tried_again() {
        assert!(explain(400, &json!({ "code": 132001 })).again);
        assert!(!explain(401, &json!({ "code": 190 })).again);
        assert!(explain(503, &Value::Null).again);
    }

    /// Meta refuses a text that starts or ends with a field.
    #[test]
    fn the_template_is_one_meta_takes() {
        assert!(!TEMPLATE_BODY.starts_with("{{") && !TEMPLATE_BODY.trim_end().ends_with("}}"));
    }
}
