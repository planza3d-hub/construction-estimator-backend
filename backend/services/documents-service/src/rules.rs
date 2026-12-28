//! Checks and small sums of this service, without database or network.

use chrono::{Datelike, Duration, NaiveDate, Utc};
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser, Do, Role};
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// Kinds of papers: key, start of the number, who may read it. The web app has
/// the same list with names and pictures in `src/lib/documents/kinds.ts`.
pub const KINDS: &[(&str, &str, &str)] = &[
    ("proposal", "PR", "money"),
    ("quotation", "QT", "money"),
    ("boq", "BOQ", "money"),
    ("agreement", "AGR", "money"),
    ("subcontract", "SUB", "money"),
    ("intent", "LOI", "money"),
    ("purchase_order", "PO", "money"),
    ("enquiry", "RFQ", "open"),
    ("comparison", "CMP", "money"),
    ("work_order", "WO", "money"),
    ("invoice", "INV", "money"),
    ("proforma", "PI", "money"),
    ("payment_request", "PAY", "money"),
    ("receipt", "RCT", "money"),
    ("credit_note", "CN", "money"),
    ("ra_bill", "RA", "money"),
    ("extra_work", "EW", "money"),
    ("challan", "DC", "open"),
    ("measurement", "MB", "open"),
    ("site_report", "DSR", "open"),
    ("minutes", "MOM", "open"),
    ("instruction", "SI", "open"),
    ("notice", "NTC", "open"),
    ("letter", "LTR", "open"),
    ("handover", "HO", "open"),
    ("completion", "CC", "open"),
    ("no_dues", "NDC", "money"),
    ("offer", "OFR", "people"),
    ("appointment", "APT", "people"),
    ("experience", "EXP", "people"),
    ("salary", "SAL", "people"),
    ("other", "DOC", "open"),
];

pub fn kind(key: &str) -> ApiResult<(&'static str, &'static str, &'static str)> {
    KINDS.iter().find(|k| k.0 == key).copied().ok_or_else(|| ApiError::validation("This kind of document is not known."))
}

/// The stricter of what the kind asks for and what the paper shows: a letter
/// with prices in it is a paper with prices.
pub fn guard(kind: &'static str, amount: bool) -> &'static str {
    if kind == "open" && amount { "money" } else { kind }
}

pub fn may_read(u: &AuthUser, guard: &str, made_by: Uuid) -> bool {
    u.role == Role::Admin
        || match guard {
            "open" => true,
            "money" => u.role.may(Do::SeeCost),
            _ => made_by == u.id,
        }
}

pub fn text(v: &str, what: &str, max: usize) -> ApiResult<String> {
    let t = v.trim();
    if t.chars().count() > max { Err(ApiError::validation(format!("{what} is too long (at most {max} letters)."))) } else { Ok(t.to_string()) }
}

pub fn needed(v: &str, what: &str, max: usize) -> ApiResult<String> {
    let t = text(v, what, max)?;
    if t.is_empty() { Err(ApiError::validation(format!("Fill in: {what}."))) } else { Ok(t) }
}

pub fn today() -> NaiveDate {
    (Utc::now() + Duration::minutes(330)).date_naive()
}

/// Indian financial year, April to March: "26-27".
pub fn year(on: NaiveDate) -> String {
    let from = if on.month() >= 4 { on.year() } else { on.year() - 1 };
    format!("{:02}-{:02}", from % 100, (from + 1) % 100)
}

/// A pattern may hold {YEAR}, {MONTH} and must hold {N} (or {N:4} with zeros in front).
pub fn check_pattern(p: &str) -> ApiResult<()> {
    let sample = number(p, "00-00", 12, 9999);
    if sample == number(p, "00-00", 12, 1) {
        return Err(ApiError::validation(format!("The number pattern “{p}” needs {{N}}, the running number.")));
    }
    if p.chars().count() > 40 || !p.chars().all(|c| c.is_ascii_alphanumeric() || "/-_.{}: ".contains(c)) {
        return Err(ApiError::validation(format!("The number pattern “{p}” may only have letters, digits, / - _ and .")));
    }
    Ok(())
}

pub fn number(pattern: &str, year: &str, month: u32, n: i32) -> String {
    let mut s = pattern.replace("{YEAR}", year).replace("{MONTH}", &format!("{month:02}")).replace("{N}", &format!("{n:04}"));
    for w in 1..=8usize {
        s = s.replace(&format!("{{N:{w}}}"), &format!("{n:0w$}"));
    }
    s
}

/// Letters of the last four digits of a phone number, when there are that many.
pub fn code(phone: &str) -> Option<String> {
    let d: String = phone.chars().filter(char::is_ascii_digit).collect();
    (d.len() >= 8).then(|| d[d.len() - 4..].to_string())
}

pub fn fingerprint(data: &Value) -> String {
    // keys come sorted out of serde_json, so the same paper has the same print
    Sha256::digest(data.to_string().as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// The start of a paper for the gallery: enough blocks to fill one page.
pub fn preview(data: &Value) -> Value {
    let mut out = Vec::new();
    for n in data["content"]["content"].as_array().into_iter().flatten().take(26) {
        let mut n = n.clone();
        if n["type"] == "pageBreak" {
            break;
        }
        if n["type"] == "table"
            && let Some(rows) = n["content"].as_array_mut()
        {
            rows.truncate(24);
        }
        out.push(n);
    }
    json!({ "content": { "type": "doc", "content": out }, "page": data["page"], "fields": used_fields(data) })
}

/// Only what is printed on the paper: other values of the project stay inside.
pub fn used_fields(data: &Value) -> Value {
    let on_paper = format!("{}{}", data["content"], data["page"]);
    let all = data["fields"].as_object();
    Value::Object(all.into_iter().flatten().filter(|(k, _)| on_paper.contains(k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect())
}

/// Places to sign, as (id, who). Who: company, client or witness.
pub fn slots(data: &Value) -> Vec<(String, String, String)> {
    fn walk(n: &Value, out: &mut Vec<(String, String, String)>) {
        if n["type"] == "signs" {
            for s in n["attrs"]["slots"].as_array().into_iter().flatten() {
                if let Some(id) = s["id"].as_str() {
                    out.push((id.into(), s["who"].as_str().unwrap_or("client").into(), s["label"].as_str().unwrap_or("").into()));
                }
            }
        }
        for c in n["content"].as_array().into_iter().flatten() {
            walk(c, out);
        }
    }
    let mut out = Vec::new();
    walk(&data["content"], &mut out);
    out
}

pub fn check_data(data: &Value) -> ApiResult<()> {
    if data["content"]["type"] != "doc" || !data["page"].is_object() || !data["fields"].is_object() {
        return Err(ApiError::validation("This is not a document."));
    }
    Ok(())
}

pub fn check_signature(image: &str) -> ApiResult<()> {
    use base64::Engine;
    let raw = image.strip_prefix("data:image/png;base64,").ok_or_else(|| ApiError::validation("Sign in the box first."))?;
    if image.len() > 300 * 1024 {
        return Err(ApiError::validation("The signature picture is too large."));
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(raw).map_err(|_| ApiError::validation("Sign in the box first."))?;
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") { Ok(()) } else { Err(ApiError::validation("Sign in the box first.")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_follow_the_pattern_and_the_financial_year() {
        let d = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap();
        assert_eq!((year(d(2027, 3, 31)), year(d(2027, 4, 1)), year(d(2099, 5, 1))), ("26-27".into(), "27-28".into(), "99-00".into()));
        assert_eq!(number("PO/{YEAR}/{N}", "26-27", 12, 7), "PO/26-27/0007");
        assert_eq!(number("INV-{MONTH}-{N:3}", "26-27", 4, 1234), "INV-04-1234");
        assert!(check_pattern("PO/{YEAR}/{N}").is_ok() && check_pattern("PO/{YEAR}").is_err() && check_pattern("PO<{N}>").is_err());
        for k in KINDS {
            assert!(number(&format!("{}/{{YEAR}}/{{N}}", k.1), "26-27", 12, 1).len() <= 16, "GST allows 16 characters");
        }
    }

    #[test]
    fn only_printed_values_leave() {
        let data = json!({ "content": { "type": "doc", "content": [{ "type": "paragraph", "content": [{ "type": "field", "attrs": { "key": "client.name" } }] }, { "type": "signs", "attrs": { "slots": [{ "id": "a", "who": "company", "label": "For us" }, { "id": "b", "who": "client" }] } }, { "type": "pageBreak" }, { "type": "paragraph" }] }, "page": { "footer": "{{company.phone}}" }, "fields": { "client.name": "A", "company.phone": "1", "project.cost": "secret" }, "notes": ["inside"] });
        assert_eq!(used_fields(&data), json!({ "client.name": "A", "company.phone": "1" }));
        let p = preview(&data);
        assert_eq!(p["content"]["content"].as_array().unwrap().len(), 2, "stops at the page break");
        assert!(p.get("notes").is_none());
        assert_eq!(slots(&data).iter().map(|s| s.1.as_str()).collect::<Vec<_>>(), ["company", "client"]);
        assert_eq!(fingerprint(&data), fingerprint(&data.clone()));
    }

    #[test]
    fn who_may_read_what() {
        let u = |role| AuthUser { id: Uuid::from_u128(1), role, name: String::new(), token: String::new() };
        let other = Uuid::from_u128(2);
        assert!(may_read(&u(Role::SiteEngineer), "open", other) && !may_read(&u(Role::SiteEngineer), "money", other));
        assert!(may_read(&u(Role::Accounts), "money", other) && !may_read(&u(Role::Accounts), "people", other));
        assert!(may_read(&u(Role::Accounts), "people", Uuid::from_u128(1)) && may_read(&u(Role::Admin), "people", other));
        assert_eq!((guard("open", true), guard("open", false), guard("people", true)), ("money", "open", "people"));
    }

    #[test]
    fn a_signature_is_a_small_png() {
        assert!(check_signature("data:image/png;base64,iVBORw0KGgoAAAA=").is_ok());
        assert!(check_signature("data:image/svg+xml;base64,AAAA").is_err() && check_signature("data:image/png;base64,AAAA").is_err());
        assert_eq!((code("+91 98450 12345").as_deref(), code("123")), (Some("2345"), None));
    }
}
