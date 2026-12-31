//! Pictures, films and papers that come with a message.

use axum::body::Body;
use axum::extract::Multipart;
use axum::http::{HeaderValue, header};
use axum::response::Response;
use serde::de::DeserializeOwned;
use service_kit::{ApiError, ApiResult};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::rules::{FILE_MAX, FILES_MAX, file_type, short};
use crate::{App, wrong};

pub struct Upload {
    name: String,
    kind: &'static str,
    bytes: Vec<u8>,
}

/// A form with one field `data` (JSON) and up to five files.
pub async fn form<T: DeserializeOwned>(mut m: Multipart) -> ApiResult<(T, Vec<Upload>)> {
    let (mut data, mut files) = (None, vec![]);
    while let Some(f) = m.next_field().await? {
        if f.name() == Some("data") {
            data = Some(serde_json::from_str(&f.text().await?).map_err(|e| ApiError::bad_request(format!("unexpected data: {e}")))?);
        } else if f.name() == Some("file") {
            let name = short(f.file_name().unwrap_or("file"), 120);
            let bytes = f.bytes().await?.to_vec();
            if files.len() == FILES_MAX {
                return Err(ApiError::validation(format!("At most {FILES_MAX} files at once.")));
            }
            if bytes.len() > FILE_MAX {
                return Err(ApiError::validation(format!("“{name}” is larger than {} MB.", FILE_MAX / 1024 / 1024)));
            }
            let kind = file_type(&bytes, &name).ok_or_else(|| ApiError::validation(format!("“{name}” cannot be added. Send pictures, videos, PDF, DWG, DXF, Excel or text files.")))?;
            files.push(Upload { name, kind, bytes });
        }
    }
    Ok((data.ok_or_else(|| ApiError::bad_request("data is missing"))?, files))
}

/// Puts the files on disk. Returns their paths, to take them away again when
/// the message could not be saved.
pub async fn keep(s: &App, db: &mut PgConnection, message: Uuid, files: Vec<Upload>, paths: &mut Vec<String>) -> ApiResult<()> {
    for f in files {
        let ext = f.name.rsplit_once('.').map(|x| x.1).unwrap_or_default();
        let kept = s.store.put(&f.bytes, ext).await.map_err(ApiError::internal)?;
        paths.push(kept.relative_path.clone());
        sqlx::query("INSERT INTO hlp_files (id, message_id, name, type, size, path) VALUES ($1, $2, $3, $4, $5, $6)")
            .bind(kept.id).bind(message).bind(&f.name).bind(f.kind).bind(f.bytes.len() as i64).bind(&kept.relative_path).execute(&mut *db).await.map_err(wrong)?;
    }
    Ok(())
}

pub async fn drop_all(s: &App, paths: &[String]) {
    for p in paths {
        if let Err(e) = s.store.remove(p).await {
            tracing::error!(error = %e, "a file of a request was left behind");
        }
    }
}

pub async fn send(s: &App, (name, kind, path): (String, String, String)) -> ApiResult<Response> {
    let bytes = s.store.get(&path).await.map_err(|_| ApiError::not_found("file"))?;
    let shown = kind.starts_with("image/") || kind.starts_with("video/");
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
