//! Permit letters, stamped drawings and the papers of the property.

use axum::body::Body;
use axum::extract::Multipart;
use axum::http::{HeaderValue, header};
use axum::response::Response;
use serde::de::DeserializeOwned;
use service_kit::{ApiError, ApiResult};

pub const FILE_MAX: usize = 25 * 1024 * 1024;
pub const FILES_MAX: usize = 6;

pub struct Upload {
    pub name: String,
    pub kind: &'static str,
    pub bytes: Vec<u8>,
}

/// By content, not by what the browser says.
pub fn file_type(b: &[u8], name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.').map(|x| x.1.to_ascii_lowercase()).unwrap_or_default();
    Some(match b {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xFF, 0xD8, 0xFF, ..] => "image/jpeg",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "image/webp",
        [b'%', b'P', b'D', b'F', ..] => "application/pdf",
        [b'A', b'C', b'1', b'0', ..] if ext == "dwg" => "application/octet-stream",
        _ if ext == "dxf" && !b.contains(&0) => "text/plain",
        _ => return None,
    })
}

/// A form with one field `data` (JSON) and some files.
pub async fn form<T: DeserializeOwned>(mut m: Multipart) -> ApiResult<(T, Vec<Upload>)> {
    let (mut data, mut files) = (None, vec![]);
    while let Some(f) = m.next_field().await? {
        if f.name() == Some("data") {
            data = Some(serde_json::from_str(&f.text().await?).map_err(|e| ApiError::bad_request(format!("unexpected data: {e}")))?);
        } else if f.name() == Some("file") {
            let name: String = f.file_name().unwrap_or("file").chars().filter(|c| !c.is_control()).take(120).collect();
            let bytes = f.bytes().await?.to_vec();
            if files.len() == FILES_MAX {
                return Err(ApiError::validation(format!("At most {FILES_MAX} files at once.")));
            }
            if bytes.len() > FILE_MAX {
                return Err(ApiError::validation(format!("“{name}” is larger than {} MB.", FILE_MAX / 1024 / 1024)));
            }
            let kind = file_type(&bytes, &name).ok_or_else(|| ApiError::validation(format!("“{name}” cannot be added. Send PDF, pictures, DWG or DXF.")))?;
            files.push(Upload { name, kind, bytes });
        }
    }
    Ok((data.ok_or_else(|| ApiError::bad_request("data is missing"))?, files))
}

pub async fn send(store: &storage::LocalStore, (name, kind, path): (String, String, String)) -> ApiResult<Response> {
    let bytes = store.get(&path).await.map_err(|_| ApiError::not_found("file"))?;
    let shown = kind.starts_with("image/");
    let safe: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || " ._-".contains(c) { c } else { '_' }).collect();
    let place = format!("{}; filename=\"{safe}\"", if shown { "inline" } else { "attachment" });
    Response::builder()
        .header(header::CONTENT_TYPE, kind)
        .header(header::CONTENT_DISPOSITION, HeaderValue::from_str(&place).map_err(ApiError::internal)?)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CONTENT_SECURITY_POLICY, "sandbox; default-src 'none'")
        .header(header::CACHE_CONTROL, "private, max-age=86400")
        .body(Body::from(bytes))
        .map_err(ApiError::internal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_files_by_what_is_in_them() {
        assert_eq!(file_type(b"%PDF-1.7", "x.exe"), Some("application/pdf"));
        assert_eq!(file_type(b"MZ\x90", "permit.pdf"), None);
        assert_eq!(file_type(b"AC1027", "plan.dwg"), Some("application/octet-stream"));
        assert_eq!(file_type(b"<html>", "a.html"), None);
        assert_eq!(file_type(b"  0\r\nSECTION", "a.dxf"), Some("text/plain"));
    }
}
