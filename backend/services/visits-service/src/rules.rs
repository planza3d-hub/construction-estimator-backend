//! What may be stored, and what a film must be.

use serde_json::Value;
use service_kit::{ApiError, ApiResult};
use uuid::Uuid;

pub const BIGGEST: i64 = 6 * 1024 * 1024 * 1024;
pub const FILMS: [&str; 5] = ["mp4", "mov", "m4v", "mkv", "webm"];

pub fn text(s: &str, what: &str, most: usize) -> ApiResult<String> {
    let t = s.trim();
    if t.chars().count() > most { Err(ApiError::validation(format!("Please shorten {what}: at most {most} letters."))) } else { Ok(t.to_string()) }
}
pub fn needed(s: &str, what: &str, most: usize) -> ApiResult<String> {
    let t = text(s, what, most)?;
    if t.is_empty() { Err(ApiError::validation(format!("Please fill in {what}."))) } else { Ok(t) }
}

/// A key nobody can guess.
pub fn new_key() -> String {
    format!("{}{}", Uuid::new_v4().simple(), &Uuid::new_v4().simple().to_string()[..8])
}

/// What the visitor sees about the house. The web app decides the details.
pub fn check_data(d: &Value) -> ApiResult<()> {
    const KNOWN: [&str; 15] = ["place", "price", "about", "facts", "contact", "company", "logo", "rooms", "tags", "start", "scale", "hide", "accent", "lifts", "part"];
    let o = d.as_object().ok_or_else(|| ApiError::validation("These details cannot be read."))?;
    if let Some(k) = o.keys().find(|k| !KNOWN.contains(&k.as_str())) {
        return Err(ApiError::validation(format!("Unknown detail: {k}")));
    }
    if d.to_string().len() > 600 * 1024 || d["rooms"].as_array().is_some_and(|r| r.len() > 80) || d["tags"].as_array().is_some_and(|t| t.len() > 200) {
        return Err(ApiError::validation("That is too much for one property."));
    }
    Ok(())
}

pub fn film_ext(name: &str) -> ApiResult<String> {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    if FILMS.contains(&ext.as_str()) { Ok(ext) } else { Err(ApiError::validation("Add a video: MP4, MOV, M4V, MKV or WebM.")) }
}

/// A plain file name, never a path.
pub fn file_name(n: &str) -> ApiResult<&str> {
    let ok = !n.is_empty() && n.len() <= 60 && !n.starts_with('.') && !n.contains("..") && n.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b));
    if ok { Ok(n) } else { Err(ApiError::not_found("file")) }
}

/// `bytes=a-b` of a file: first and last byte. None: send it all.
pub fn range(h: Option<&str>, size: u64) -> Option<Result<(u64, u64), ()>> {
    let (a, b) = h?.strip_prefix("bytes=")?.split_once('-')?;
    if b.contains(',') || size == 0 {
        return None;
    }
    let last = size - 1;
    Some(match (a.trim().parse::<u64>().ok(), b.trim().parse::<u64>().ok()) {
        (Some(a), b) if a <= last => {
            let b = b.unwrap_or(last).min(last);
            if a <= b { Ok((a, b)) } else { Err(()) }
        }
        (None, Some(n)) if a.trim().is_empty() && n > 0 => Ok((size - n.min(size), last)),
        _ => Err(()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ranges() {
        assert_eq!(range(Some("bytes=0-"), 10), Some(Ok((0, 9))));
        assert_eq!(range(Some("bytes=2-5"), 10), Some(Ok((2, 5))));
        assert_eq!(range(Some("bytes=-3"), 10), Some(Ok((7, 9))));
        assert_eq!(range(Some("bytes=-30"), 10), Some(Ok((0, 9))));
        assert_eq!(range(Some("bytes=10-"), 10), Some(Err(())));
        assert_eq!(range(Some("bytes=5-2"), 10), Some(Err(())));
        assert_eq!(range(Some("bytes=0-1,3-4"), 10), None);
        assert_eq!(range(None, 10), None);
    }
    #[test]
    fn names_are_never_paths() {
        assert!(file_name("part0.spz").is_ok());
        for n in ["", ".env", "../a", "a/b", "a\\b", "a..b", "c:x"] {
            assert!(file_name(n).is_err(), "{n}");
        }
    }
    #[test]
    fn films_and_details() {
        assert_eq!(film_ext("House.MOV").ok().as_deref(), Some("mov"));
        assert!(film_ext("house.exe").is_err());
        assert!(check_data(&json!({ "about": "x", "rooms": [] })).is_ok());
        assert!(check_data(&json!({ "secret": 1 })).is_err() && check_data(&json!([])).is_err());
        assert_eq!(new_key().len(), 40);
    }
}
