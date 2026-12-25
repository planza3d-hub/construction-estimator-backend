//! CAD service – reads drawings (DWG, DXF, PDF) and analyses plan geometry.
//! Keeps nothing: bytes in, floor plans out, so more copies can be run when
//! many drawings are imported at once.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use cad_parser::{DwgConverter, ImportOptions, ImportReport, PdfImport};
use geometry::{FloorPlan, Point, SourceKind};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser, InternalCall, Keys, WithKeys};
use shared::Issue;

#[derive(Clone)]
struct App {
    keys: Keys,
    /// `None` when DWG import is not configured.
    dwg: Option<Arc<DwgConverter>>,
}

impl WithKeys for App {
    fn keys(&self) -> &Keys {
        &self.keys
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let keys = service_kit::init()?;
    let dwg = DwgConverter::from_env().map_err(anyhow::Error::msg)?;
    match &dwg {
        Some(c) => tracing::info!(converter = c.name(), "DWG import enabled"),
        None => tracing::warn!("DWG import is off – set DWG_CONVERTER and DWG_CONVERTER_PATH to accept .dwg uploads"),
    }
    let app = Router::new()
        .route("/api/v1/capabilities", get(capabilities))
        .route("/api/v1/geometry/detect-rooms", post(detect_rooms))
        .route("/api/v1/geometry/analyze", post(analyze))
        .route("/internal/import", post(import))
        .with_state(App { keys, dwg: dwg.map(Arc::new) });
    service_kit::serve("cad", "CAD_PORT", 8103, app).await
}

/// What can be imported, so the UI offers the right file types.
async fn capabilities(State(s): State<App>, _u: AuthUser) -> Json<Value> {
    let formats: &[&str] = if s.dwg.is_some() { &["dwg", "dxf", "pdf"] } else { &["dxf", "pdf"] };
    Json(json!({
        "plan_import_formats": formats,
        "dwg_converter": s.dwg.as_ref().map(|c| c.name()),
        "underlay_formats": ["png", "jpg", "jpeg", "webp"],
    }))
}

#[derive(Deserialize)]
struct PlanBody {
    plan: FloorPlan,
}

async fn detect_rooms(_u: AuthUser, Json(b): Json<PlanBody>) -> Json<Value> {
    // Keep the names of rooms already labelled: each existing room's centre
    // becomes a label for the newly detected faces.
    let labels: Vec<(Point, String)> = b.plan.rooms.iter().filter(|r| r.polygon.len() >= 3).map(|r| (geometry::primitives::centroid(&r.polygon), r.name.clone())).collect();
    Json(json!({ "rooms": geometry::detect_rooms(&b.plan, &labels) }))
}

async fn analyze(_u: AuthUser, Json(b): Json<PlanBody>) -> Json<Value> {
    Json(json!({ "metrics": geometry::analyze(&b.plan), "issues": geometry::validate_plan(&b.plan) }))
}

#[derive(Deserialize)]
struct ImportQ {
    file_name: String,
    name: String,
    levels: u32,
    unit: Option<String>,
    scale: Option<f64>,
    part: Option<usize>,
}

#[derive(Serialize)]
struct Floor {
    plan: FloorPlan,
    report: ImportReport,
}

#[derive(Serialize)]
struct Scan {
    image_base64: String,
    ext: &'static str,
    issues: Vec<Issue>,
}

#[derive(Serialize)]
struct Imported {
    /// "dwg", "dxf" or "pdf", from the file's content.
    format: &'static str,
    floors: Vec<Floor>,
    /// A scanned PDF page to trace over instead of floors.
    #[serde(skip_serializing_if = "Option::is_none")]
    scan: Option<Scan>,
}

/// Read one drawing. Every floor found becomes a plan; copies, elevations and
/// title blocks are skipped and listed in the report.
async fn import(State(s): State<App>, _c: InternalCall, Query(q): Query<ImportQ>, bytes: Bytes) -> ApiResult<Json<Imported>> {
    // Trust the file's content over its name.
    let is_dwg = cad_parser::is_dwg(&bytes);
    let is_pdf = cad_parser::is_pdf(&bytes);
    let ext = std::path::Path::new(&q.file_name).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        _ if is_dwg || is_pdf => {}
        "dxf" => {}
        "png" | "jpg" | "jpeg" | "webp" => return Err(ApiError::validation("This is a picture of a drawing. Use 'Trace over image' to place it under the editor and draw the walls.")),
        _ => return Err(ApiError::validation("Upload a .dwg, .dxf or .pdf drawing")),
    }
    let converter = match (is_dwg, &s.dwg) {
        (true, None) => {
            return Err(ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "dwg_not_enabled",
                "DWG import is not enabled on this server. In AutoCAD use Save As → DXF (or plot to PDF) and upload that, or ask the administrator to enable DWG import.",
            ));
        }
        (true, Some(c)) => Some(c.clone()),
        (false, _) => None,
    };
    let opts = ImportOptions { name: q.name, levels: q.levels, unit: q.unit, scale: q.scale, part: q.part, file_name: Some(q.file_name), ..Default::default() };
    // CPU-bound: keep it off the async workers.
    let out = tokio::task::spawn_blocking(move || read(&bytes, is_pdf, converter.as_deref(), &opts)).await.map_err(ApiError::internal)?.map_err(ApiError::validation)?;
    Ok(Json(out))
}

fn floors(v: Vec<(FloorPlan, ImportReport)>) -> Vec<Floor> {
    v.into_iter().map(|(plan, report)| Floor { plan, report }).collect()
}

fn read(bytes: &[u8], is_pdf: bool, converter: Option<&DwgConverter>, opts: &ImportOptions) -> Result<Imported, String> {
    if is_pdf {
        return Ok(match cad_parser::import_pdf(bytes, opts)? {
            PdfImport::Vector(f) => Imported { format: "pdf", floors: floors(f), scan: None },
            PdfImport::Raster { image, ext, issues, .. } => {
                let image_base64 = base64::engine::general_purpose::STANDARD.encode(&image);
                Imported { format: "pdf", floors: vec![], scan: Some(Scan { image_base64, ext, issues }) }
            }
        });
    }
    let Some(c) = converter else {
        return Ok(Imported { format: "dxf", floors: floors(cad_parser::import_dxf_all(bytes, opts)?), scan: None });
    };
    let conv = c.convert(bytes)?;
    let mut found = cad_parser::import_dxf_all(&conv.dxf, opts)?;
    for (plan, report) in &mut found {
        if let Some(src) = plan.source.as_mut() {
            src.kind = SourceKind::Dwg;
        }
        report.issues.insert(0, Issue::info("import.dwg_converted", format!("{} drawing converted to DXF with {} before import.", conv.dwg_version, conv.converter)));
    }
    Ok(Imported { format: "dwg", floors: floors(found), scan: None })
}
