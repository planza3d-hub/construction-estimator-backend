//! Estimation service – requirements reference data, the structural preview
//! and the BOQ calculation. It stores nothing: plans and saved revisions
//! belong to the projects service, rates to the pricing service.

mod reference;

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, NaiveDate, Utc};
use estimation::EstimateResult;
use geometry::FloorPlan;
use intake::ProjectIntake;
use pricing::RateBook;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use service_kit::{Do, ApiError, ApiResult, AuthUser, Keys, ServiceClient, WithKeys};
use uuid::Uuid;

#[derive(Clone)]
pub struct App {
    pub keys: Keys,
    pub norms: Arc<norms::NormsBook>,
    projects: ServiceClient,
    pricing: ServiceClient,
}

impl WithKeys for App {
    fn keys(&self) -> &Keys {
        &self.keys
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let keys = service_kit::init()?;
    let app = App {
        norms: Arc::new(norms::NormsBook::default()),
        projects: ServiceClient::new("projects", "PROJECTS_URL", "http://127.0.0.1:8102", &keys)?,
        pricing: ServiceClient::new("pricing", "PRICING_URL", "http://127.0.0.1:8104", &keys)?,
        keys,
    };
    let routes = Router::new()
        .route("/api/v1/locations", get(reference::locations))
        .route("/api/v1/locations/resolve", get(reference::resolve_location))
        .route("/api/v1/intake/options", get(reference::intake_options))
        .route("/api/v1/intake/defaults", get(reference::intake_defaults))
        .route("/api/v1/intake/validate", post(reference::intake_validate))
        .route("/api/v1/norms", get(reference::norms))
        .route("/api/v1/structure/preview", post(structure))
        .route("/api/v1/estimate/preview", post(preview))
        .route("/api/v1/projects/{id}/estimates", post(create))
        .route("/api/v1/estimates/compare", get(compare))
        .route("/api/v1/estimates/{id}/export.xlsx", get(export))
        .with_state(app);
    service_kit::serve("estimation", "ESTIMATION_PORT", 8105, routes).await
}

fn today() -> NaiveDate {
    chrono::Local::now().date_naive()
}

/// The parts of a project this service reads.
#[derive(Deserialize)]
struct ProjectDoc {
    name: String,
    client_name: Option<String>,
    intake: ProjectIntake,
}

/// A saved revision's headline figures, as the projects service returns them.
#[derive(Serialize, Deserialize)]
struct RevisionSummary {
    id: Uuid,
    project_id: Uuid,
    revision: i32,
    label: Option<String>,
    created_at: DateTime<Utc>,
    grand_total: Decimal,
    cost_per_sqft: Option<String>,
    built_up_area_sqft: Option<f64>,
}

#[derive(Deserialize)]
struct Stored {
    summary: RevisionSummary,
    result: EstimateResult,
    basis: ProjectIntake,
}

impl App {
    async fn project(&self, u: &AuthUser, id: Uuid) -> ApiResult<ProjectDoc> {
        self.projects.get_as(&u.token, &format!("/api/v1/projects/{id}")).await
    }

    async fn stored(&self, id: Uuid) -> ApiResult<Stored> {
        self.projects.send(self.projects.internal(Method::GET, &format!("/internal/estimates/{id}"))).await
    }

    /// Calculate off the async workers. Problems that block the estimate come
    /// back as 422 with `details.issues`.
    async fn calculate(&self, intake: ProjectIntake, plans: Vec<FloorPlan>) -> ApiResult<EstimateResult> {
        let at = [("state", &intake.location.state_code), ("city", &intake.location.city)];
        let rates: Vec<pricing::Rate> = self.pricing.send(self.pricing.internal(Method::GET, "/internal/rates").query(&at)).await?;
        let norms = self.norms.clone();
        tokio::task::spawn_blocking(move || estimation::estimate(&intake, &plans, &norms, &RateBook::new(rates), today()))
            .await
            .map_err(ApiError::internal)?
            .map_err(|issues| {
                let n = estimation::blocking(&issues).len().max(1);
                ApiError::validation(format!("{n} problem{} must be fixed before the estimate can be calculated", if n == 1 { "" } else { "s" })).with_details(json!({ "issues": issues }))
            })
    }
}

#[derive(Deserialize, Default)]
struct CreateBody {
    label: Option<String>,
}

/// Calculate from the saved requirements and plans, and save a new revision.
async fn create(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, body: Option<Json<CreateBody>>) -> ApiResult<(StatusCode, Json<Value>)> {
    u.require(Do::Projects)?;
    let plans_path = format!("/api/v1/projects/{id}/plans");
    let (project, plans) = tokio::try_join!(s.project(&u, id), s.projects.get_as::<Vec<FloorPlan>>(&u.token, &plans_path))?;
    let result = s.calculate(project.intake.clone(), plans).await?;
    let mut doc = serde_json::to_value(&result).map_err(ApiError::internal)?;
    let body = json!({
        "by": u.id,
        "label": body.and_then(|b| b.0.label),
        "basis": project.intake,
        "result": doc,
        "grand_total": result.summary.grand_total,
        "built_up_area_m2": result.summary.built_up_area_m2,
    });
    let sum: RevisionSummary = s.projects.post(&format!("/internal/projects/{id}/estimates"), &body).await?;
    if let Some(o) = doc.as_object_mut() {
        o.insert("id".into(), json!(sum.id));
        o.insert("project_id".into(), json!(sum.project_id));
        o.insert("revision".into(), json!(sum.revision));
        o.insert("label".into(), json!(sum.label));
        o.insert("created_at".into(), json!(sum.created_at));
    }
    Ok((StatusCode::CREATED, Json(doc)))
}

#[derive(Deserialize)]
struct DraftBody {
    intake: ProjectIntake,
    #[serde(default)]
    plans: Vec<FloorPlan>,
}

/// Calculate without saving.
async fn preview(State(s): State<App>, u: AuthUser, Json(b): Json<DraftBody>) -> ApiResult<Json<Value>> {
    u.require(Do::SeeCost)?;
    let result = s.calculate(b.intake, b.plans).await?;
    let mut v = serde_json::to_value(&result).map_err(ApiError::internal)?;
    if let Some(o) = v.as_object_mut() {
        o.insert("id".into(), Value::Null);
        o.insert("revision".into(), Value::Null);
    }
    Ok(Json(v))
}

/// The columns, beams and footings the BOQ will use, for the engineer's
/// review screen and the 3D structure view.
async fn structure(State(s): State<App>, _u: AuthUser, Json(mut b): Json<DraftBody>) -> ApiResult<Json<takeoff::structure::StructuralModel>> {
    let norms = s.norms.clone();
    tokio::task::spawn_blocking(move || {
        // the same rooms as the BOQ, so both show the same slab
        geometry::complete_rooms(&mut b.plans);
        let (resolved, issues) = rules::resolve(&b.intake, &b.plans, &norms);
        resolved.map(|r| takeoff::structure::design(&b.intake, &norms, &r, &b.plans)).ok_or(issues)
    })
    .await
    .map_err(ApiError::internal)?
    .map(Json)
    .map_err(|issues| ApiError::validation("Set the project location (state and city) before designing the structure").with_details(json!({ "issues": issues })))
}

#[derive(Deserialize)]
struct CompareQ {
    a: Uuid,
    b: Uuid,
}

async fn compare(State(s): State<App>, u: AuthUser, Query(q): Query<CompareQ>) -> ApiResult<Json<Value>> {
    u.require(Do::SeeCost)?;
    let (a, b) = tokio::try_join!(s.stored(q.a), s.stored(q.b))?;
    Ok(Json(json!({ "a": a.summary, "b": b.summary, "materials": estimation::compare(&a.result, &b.result) })))
}

async fn export(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Response> {
    u.require(Do::SeeCost)?;
    let e = s.stored(id).await?;
    let project = s.project(&u, e.summary.project_id).await?;
    let stem: String = project.name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let file = format!("{}_BOQ_R{}.xlsx", stem.trim_matches('_'), e.summary.revision);
    let bytes = tokio::task::spawn_blocking(move || {
        let meta = reporting::ReportMeta {
            project_name: &project.name,
            client_name: project.client_name.as_deref(),
            revision: e.summary.revision,
            label: e.summary.label.as_deref(),
            generated_on: today(),
        };
        reporting::boq_workbook(&meta, &e.result, &e.basis)
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::internal)?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{file}\"")),
        ],
        bytes,
    )
        .into_response())
}
