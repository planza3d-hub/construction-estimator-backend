//! Uploads: drawings, pictures to trace, and serving stored files.

use std::collections::HashMap;

use axum::Json;
use axum::body::Body;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use geometry::{FloorPlan, PlanSource, Point, SourceKind, Underlay};
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser, Do, InternalCall};
use uuid::Uuid;

use crate::{App, ensure_project, err};

/// A multipart upload: the `file` part plus text fields.
struct Upload {
    bytes: Vec<u8>,
    file_name: String,
    fields: HashMap<String, String>,
}

impl Upload {
    async fn read(mut mp: Multipart) -> ApiResult<Self> {
        let mut up = Upload { bytes: Vec::new(), file_name: String::new(), fields: HashMap::new() };
        while let Some(f) = mp.next_field().await? {
            let name = f.name().unwrap_or_default().to_string();
            if name == "file" {
                up.file_name = f.file_name().unwrap_or("upload").to_string();
                up.bytes = f.bytes().await?.to_vec();
            } else {
                up.fields.insert(name, f.text().await?);
            }
        }
        if up.bytes.is_empty() { Err(ApiError::bad_request("attach a file in the 'file' field")) } else { Ok(up) }
    }

    fn field(&self, k: &str) -> Option<&str> {
        self.fields.get(k).map(|s| s.trim()).filter(|s| !s.is_empty())
    }

    fn extension(&self) -> String {
        std::path::Path::new(&self.file_name).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
    }

    fn levels(&self) -> ApiResult<u32> {
        match self.field("levels") {
            None => Ok(1),
            Some(v) => v.parse::<u32>().ok().filter(|n| (1..=200).contains(n)).ok_or_else(|| ApiError::validation("levels must be a whole number from 1 to 200")),
        }
    }
}

fn storage_err(e: storage::StorageError) -> ApiError {
    use storage::StorageError as E;
    match e {
        E::TooLarge(..) => ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "file_too_large", e.to_string()),
        E::BadPath => ApiError::bad_request("invalid file path"),
        E::Io(io) if io.kind() == std::io::ErrorKind::NotFound => ApiError::not_found("file"),
        E::Io(io) => ApiError::internal(io),
    }
}

/// What is being stored, besides the bytes.
struct FileInfo<'a> {
    name: &'a str,
    ext: &'a str,
    kind: &'a str,
    content_type: &'a str,
}

/// Store bytes and record them against the project.
async fn save(s: &App, u: &AuthUser, project: Uuid, bytes: &[u8], f: FileInfo<'_>) -> ApiResult<Uuid> {
    let st = s.store.put(bytes, f.ext).await.map_err(storage_err)?;
    let recorded = projects::add_file(&s.db, st.id, project, f.kind, f.name, f.content_type, st.size as i64, &st.sha256, &st.relative_path, u.id).await;
    if let Err(e) = recorded {
        let _ = s.store.remove(&st.relative_path).await;
        return Err(err("file")(e));
    }
    Ok(st.id)
}

/// Reply of the CAD service. Reports are passed on to the UI untouched.
#[derive(Deserialize)]
struct Imported {
    format: String,
    floors: Vec<Floor>,
    scan: Option<Scan>,
}

#[derive(Deserialize)]
struct Floor {
    plan: FloorPlan,
    report: Value,
}

#[derive(Deserialize)]
struct Scan {
    image_base64: String,
    ext: String,
    issues: Value,
}

/// Import a DWG, DXF or PDF. Fields: `name`, `levels`, `unit` (DXF/DWG),
/// `scale` (PDF, the N of 1:N), `part` (only drawing N). The file is stored
/// only after it has been read successfully.
pub async fn import_plan(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, mp: Multipart) -> ApiResult<(StatusCode, Json<Value>)> {
    u.require(Do::Projects)?;
    ensure_project(&s, id).await?;
    let up = Upload::read(mp).await?;
    let levels = up.levels()?;
    if up.field("unit").is_some_and(|v| !["mm", "cm", "m", "in", "ft"].contains(&v)) {
        return Err(ApiError::validation("unit must be one of mm, cm, m, in, ft"));
    }
    let scale = match up.field("scale") {
        None => None,
        Some(v) => Some(v.trim_start_matches("1:").trim().parse::<f64>().ok().filter(|n| (1.0..=5000.0).contains(n)).ok_or_else(|| ApiError::validation("scale must be the N of 1:N, e.g. 100"))?),
    };
    let part = match up.field("part") {
        None => None,
        Some(v) => Some(v.parse::<usize>().ok().filter(|n| *n >= 1).ok_or_else(|| ApiError::validation("part must be a drawing number (1, 2, …)"))?),
    };
    let stem = std::path::Path::new(&up.file_name).file_stem().and_then(|s| s.to_str()).unwrap_or("Imported plan");
    let name = up.field("name").unwrap_or(stem).to_string();

    let mut query = vec![("file_name", up.file_name.clone()), ("name", name.clone()), ("levels", levels.to_string())];
    query.extend(up.field("unit").map(|v| ("unit", v.to_string())));
    query.extend(scale.map(|v| ("scale", v.to_string())));
    query.extend(part.map(|v| ("part", v.to_string())));
    let req = s.cad.internal(Method::POST, "/internal/import").query(&query).body(up.bytes.clone());
    let found: Imported = s.cad.send(req).await?;
    if found.floors.is_empty() && found.scan.is_none() {
        return Err(ApiError::validation("no floor plan found in the drawing"));
    }

    let content_type = match found.format.as_str() {
        "dwg" => "application/acad",
        "pdf" => "application/pdf",
        _ => "application/dxf",
    };
    let file_id = save(&s, &u, id, &up.bytes, FileInfo { name: &up.file_name, ext: &up.extension(), kind: &found.format, content_type }).await?;
    let mut saved = Vec::new();
    if let Some(scan) = found.scan {
        let image = base64::engine::general_purpose::STANDARD.decode(&scan.image_base64).map_err(ApiError::internal)?;
        let content_type = if scan.ext == "png" { "image/png" } else { "image/jpeg" };
        let img = save(&s, &u, id, &image, FileInfo { name: &format!("{name}.{}", scan.ext), ext: &scan.ext, kind: "underlay", content_type }).await?;
        let plan = FloorPlan {
            name,
            levels,
            source: Some(PlanSource { kind: SourceKind::Pdf, file_id: Some(file_id.to_string()), file_name: Some(up.file_name.clone()), detected_unit: None }),
            underlay: Some(underlay(img)),
            ..Default::default()
        };
        let plan = projects::add_plan(&s.db, id, plan).await.map_err(err("plan"))?;
        let report = json!({ "detected_unit": "", "scale_to_m": 0.0, "walls": 0, "openings": 0, "rooms": 0, "columns": 0, "layers": [], "issues": scan.issues, "drawings": [], "drawing": null, "scanned": true });
        projects::audit(&s.db, u.id, "import", "plan", &plan.plan.id, json!({ "file_id": file_id, "scanned": true })).await;
        saved.push(json!({ "plan": plan, "report": report }));
    }
    for Floor { mut plan, report } in found.floors {
        if let Some(src) = plan.source.as_mut() {
            src.file_id = Some(file_id.to_string());
        }
        let plan = projects::add_plan(&s.db, id, plan).await.map_err(err("plan"))?;
        projects::audit(&s.db, u.id, "import", "plan", &plan.plan.id, json!({ "file_id": file_id, "walls": report["walls"], "rooms": report["rooms"], "drawing": report["drawing"] })).await;
        saved.push(json!({ "plan": plan, "report": report }));
    }
    let (plan, report) = (saved[0]["plan"].clone(), saved[0]["report"].clone());
    Ok((StatusCode::CREATED, Json(json!({ "plan": plan, "report": report, "plans": saved }))))
}

/// The scale is set when the user marks two points a known distance apart.
fn underlay(file: Uuid) -> Underlay {
    Underlay { file_id: file.to_string(), metres_per_pixel: 0.01, origin: Point { x: 0.0, y: 0.0 }, opacity: 0.5 }
}

pub async fn underlay_plan(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, mp: Multipart) -> ApiResult<(StatusCode, Json<projects::PlanDoc>)> {
    u.require(Do::Projects)?;
    ensure_project(&s, id).await?;
    let up = Upload::read(mp).await?;
    let content_type = match up.extension().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "pdf" => return Err(ApiError::validation("Upload PDF drawings with 'Import CAD' – vector PDFs are read directly and scanned PDFs are placed for tracing automatically.")),
        _ => return Err(ApiError::validation("Upload a PNG, JPG or WebP image of the floor plan")),
    };
    if !looks_like_image(&up.bytes) {
        return Err(ApiError::validation("The file is not a valid PNG, JPG or WebP image"));
    }
    let levels = up.levels()?;
    let file_id = save(&s, &u, id, &up.bytes, FileInfo { name: &up.file_name, ext: &up.extension(), kind: "underlay", content_type }).await?;
    let plan = FloorPlan {
        name: up.field("name").unwrap_or("Traced plan").to_string(),
        levels,
        source: Some(PlanSource { kind: SourceKind::Image, file_id: Some(file_id.to_string()), file_name: Some(up.file_name.clone()), detected_unit: None }),
        underlay: Some(underlay(file_id)),
        ..Default::default()
    };
    Ok((StatusCode::CREATED, Json(projects::add_plan(&s.db, id, plan).await.map_err(err("plan"))?)))
}

/// Keep a reference picture for a room design. The app sends photos and the
/// chosen frames of a video, already made smaller.
pub async fn add_reference(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, mp: Multipart) -> ApiResult<(StatusCode, Json<Value>)> {
    u.require(Do::Projects)?;
    ensure_project(&s, id).await?;
    let up = Upload::read(mp).await?;
    let (ext, content_type) = match up.bytes.as_slice() {
        [0x89, ..] => ("png", "image/png"),
        [0xFF, ..] => ("jpg", "image/jpeg"),
        _ => ("webp", "image/webp"),
    };
    if !looks_like_image(&up.bytes) {
        return Err(ApiError::validation("Use a JPG, PNG or WebP picture"));
    }
    let file = save(&s, &u, id, &up.bytes, FileInfo { name: &up.file_name, ext, kind: "reference", content_type }).await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": file }))))
}

#[derive(Deserialize)]
pub struct Kept {
    by: Uuid,
    name: String,
    kind: String,
}

/// Keep a picture or PDF for another service (site photos, documents).
pub async fn keep_file(State(s): State<App>, _c: InternalCall, Path(id): Path<Uuid>, Query(q): Query<Kept>, bytes: axum::body::Bytes) -> ApiResult<Json<Value>> {
    ensure_project(&s, id).await?;
    let (ext, content_type) = match &bytes[..] {
        b if b.starts_with(b"%PDF-") => ("pdf", "application/pdf"),
        b if !looks_like_image(b) => return Err(ApiError::validation("Use a photo (JPG, PNG, WebP) or a PDF")),
        [0x89, ..] => ("png", "image/png"),
        [0xFF, ..] => ("jpg", "image/jpeg"),
        _ => ("webp", "image/webp"),
    };
    let st = s.store.put(&bytes, ext).await.map_err(storage_err)?;
    let recorded = projects::add_file(&s.db, st.id, id, &q.kind, &q.name, content_type, st.size as i64, &st.sha256, &st.relative_path, q.by).await;
    if let Err(e) = recorded {
        let _ = s.store.remove(&st.relative_path).await;
        return Err(err("file")(e));
    }
    Ok(Json(json!({ "id": st.id, "content_type": content_type })))
}

/// Only for services: they have checked who asks.
pub async fn stored_file(State(s): State<App>, _c: InternalCall, Path(id): Path<Uuid>) -> ApiResult<Response> {
    send_file(&s, id).await
}

pub async fn drop_file(State(s): State<App>, _c: InternalCall, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let path = projects::remove_file(&s.db, id).await.map_err(err("file"))?;
    s.store.remove(&path).await.map_err(storage_err)?;
    Ok(Json(json!({ "ok": true })))
}

fn looks_like_image(b: &[u8]) -> bool {
    b.starts_with(&[0x89, b'P', b'N', b'G']) || b.starts_with(&[0xFF, 0xD8, 0xFF]) || (b.len() > 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP")
}

#[derive(Deserialize)]
pub struct FileQ {
    /// Allows `<img src=".../files/{id}?token=…">`, which cannot send headers.
    token: Option<String>,
}

pub async fn get_file(State(s): State<App>, headers: HeaderMap, Path(id): Path<Uuid>, Query(q): Query<FileQ>) -> ApiResult<Response> {
    let token = service_kit::auth::bearer(&headers).map(str::to_string).or(q.token).ok_or_else(ApiError::unauthorized)?;
    let u = AuthUser::from_token(&s.keys, &token)?;
    // contracts and warranties can hold prices
    let rec = projects::get_file(&s.db, id).await.map_err(err("file"))?;
    if rec.kind == "document" {
        u.require(Do::SeeCost)?;
    }
    send_file(&s, id).await
}

async fn send_file(s: &App, id: Uuid) -> ApiResult<Response> {
    let rec = projects::get_file(&s.db, id).await.map_err(err("file"))?;
    let bytes = s.store.get(&rec.storage_path).await.map_err(storage_err)?;
    let safe_name: String = rec.file_name.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ')).collect();
    Ok((
        [
            (header::CONTENT_TYPE, rec.content_type),
            (header::CONTENT_DISPOSITION, format!("inline; filename=\"{safe_name}\"")),
            (header::CACHE_CONTROL, "private, max-age=86400".to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        Body::from(bytes),
    )
        .into_response())
}
