//! What may come in: lengths, phone numbers, files and the details the browser
//! adds by itself.

use serde_json::{Map, Value, json};
use service_kit::{ApiError, ApiResult};
use uuid::Uuid;

pub const FILE_MAX: usize = 25 * 1024 * 1024;
pub const FILES_MAX: usize = 5;

pub fn new_key() -> String {
    format!("{}{}", Uuid::new_v4().simple(), &Uuid::new_v4().simple().to_string()[..8])
}

pub fn text(v: &str, what: &str, most: usize) -> ApiResult<String> {
    let v = v.trim();
    if v.chars().count() > most {
        return Err(ApiError::validation(format!("Please shorten {what}: at most {most} characters.")));
    }
    Ok(v.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect())
}

pub fn needed(v: &str, what: &str, most: usize) -> ApiResult<String> {
    let t = text(v, what, most)?;
    if t.is_empty() { Err(ApiError::validation(format!("Please write {what}."))) } else { Ok(t) }
}

pub fn one_of(v: &str, list: &[&str], what: &str) -> ApiResult<String> {
    if list.contains(&v) { Ok(v.to_string()) } else { Err(ApiError::validation(format!("Choose {what}."))) }
}

pub fn email(v: &str) -> ApiResult<String> {
    let v = v.trim();
    if v.is_empty() {
        return Ok(String::new());
    }
    match v.parse::<lettre::Address>() {
        Ok(a) if a.domain().contains('.') && v.len() <= 200 => Ok(v.to_lowercase()),
        _ => Err(ApiError::validation("This email address is not complete.")),
    }
}

/// With country code and without signs, as WhatsApp wants it. Ten digits are
/// an Indian mobile number.
pub fn phone(v: &str) -> ApiResult<String> {
    let d: String = v.chars().filter(char::is_ascii_digit).collect();
    if v.trim().is_empty() {
        return Ok(String::new());
    }
    let d = d.trim_start_matches('0');
    match d.len() {
        10 if !v.trim().starts_with('+') && d.starts_with(['6', '7', '8', '9']) => Ok(format!("91{d}")),
        11..=15 => Ok(d.to_string()),
        _ => Err(ApiError::validation("This phone number is not complete. Write it with the country code.")),
    }
}

/// The type, read from the first bytes. Drawings and tables are taken too, but
/// only ever handed out as a download.
pub fn file_type(b: &[u8], name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.').map(|x| x.1.to_ascii_lowercase()).unwrap_or_default();
    Some(match b {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xFF, 0xD8, 0xFF, ..] => "image/jpeg",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "image/webp",
        [_, _, _, _, b'f', b't', b'y', b'p', b'h', b'e', ..] | [_, _, _, _, b'f', b't', b'y', b'p', b'm', b'i', b'f', ..] => "image/heic",
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => "video/mp4",
        [0x1A, 0x45, 0xDF, 0xA3, ..] => "video/webm",
        [b'%', b'P', b'D', b'F', ..] => "application/pdf",
        [b'A', b'C', b'1', b'0', ..] if ext == "dwg" => "application/octet-stream",
        [b'P', b'K', 3, 4, ..] if matches!(ext.as_str(), "xlsx" | "docx" | "zip") => "application/octet-stream",
        _ if matches!(ext.as_str(), "dxf" | "csv" | "txt") && !b.contains(&0) => "text/plain",
        _ => return None,
    })
}

/// Only what is known, and only short: the rest of what a browser sends is dropped.
pub fn context(v: &Value) -> Value {
    let cut = |v: &Value, most: usize| v.as_str().map(|t| t.chars().filter(|c| !c.is_control()).take(most).collect::<String>()).filter(|t| !t.is_empty());
    let mut out = Map::new();
    for (k, most) in [("page", 300), ("browser", 300), ("screen", 60), ("language", 40), ("version", 60)] {
        if let Some(t) = cut(&v[k], most) {
            out.insert(k.into(), t.into());
        }
    }
    let errors: Vec<Value> = v["errors"].as_array().into_iter().flatten().rev().take(12).filter_map(|e| Some(json!({ "at": cut(&e["at"], 40)?, "text": cut(&e["text"], 400)? }))).collect();
    if !errors.is_empty() {
        out.insert("errors".into(), errors.into_iter().rev().collect());
    }
    Value::Object(out)
}

/// The start of a text on one line.
pub fn short(t: &str, most: usize) -> String {
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() <= most { t } else { format!("{}…", t.chars().take(most - 1).collect::<String>().trim_end()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phones_get_a_country_code() {
        assert_eq!(phone("98765 43210").unwrap(), "919876543210");
        assert_eq!(phone("098765-43210").unwrap(), "919876543210");
        assert_eq!(phone("+971 50 123 4567").unwrap(), "971501234567");
        assert_eq!(phone(" ").unwrap(), "");
        assert!(phone("12345").is_err() && phone("call me").is_err());
    }

    #[test]
    fn emails() {
        assert_eq!(email(" A@Firm.in ").unwrap(), "a@firm.in");
        assert!(email("a@firm").is_err() && email("a@b.c\r\nBcc: x@y.z").is_err());
    }

    #[test]
    fn a_page_is_no_picture() {
        assert_eq!(file_type(b"\x89PNG\r\n", "a.png"), Some("image/png"));
        assert_eq!(file_type(b"<svg onload=alert(1)>", "a.svg"), None);
        assert_eq!(file_type(b"<html>", "a.png"), None);
        assert_eq!(file_type(b"MZ\x90", "a.exe"), None);
        assert_eq!(file_type(b"0\nSECTION", "plan.DXF"), Some("text/plain"));
        assert_eq!(file_type(b"\0\0\0\x18ftypmp42", "a.mov"), Some("video/mp4"));
    }

    #[test]
    fn keeps_only_known_details() {
        let c = context(&json!({ "page": "/design/1", "token": "secret", "errors": [{ "at": "t", "text": "x".repeat(900) }, "no"] }));
        assert!(c["token"].is_null() && c["page"] == "/design/1");
        assert_eq!(c["errors"].as_array().unwrap().len(), 1);
        assert_eq!(c["errors"][0]["text"].as_str().unwrap().len(), 400);
        assert_eq!(context(&Value::Null), json!({}));
    }

    #[test]
    fn shortens_to_one_line() {
        assert_eq!(short("a\n\n  b", 9), "a b");
        assert_eq!(short("abcdefgh", 5), "abcd…");
    }
}
