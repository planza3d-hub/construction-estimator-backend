//! Projects service – projects, floor plans, uploaded files, saved estimate
//! revisions and the audit log. Reading drawings is delegated to the CAD
//! service; calculating is the estimation service's job.

mod files;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use geometry::{FloorPlan, PlanSource, SourceKind};
use intake::ProjectIntake;
use projects::{EstimateSummary, PlanDoc, Project, ProjectSummary, RepoError};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser, InternalCall, Keys, ServiceClient, WithKeys, env_or};
use uuid::Uuid;

#[derive(Clone)]
pub struct App {
    pub db: sqlx::PgPool,
    pub keys: Keys,
    pub store: storage::LocalStore,
    pub cad: ServiceClient,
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
        db: database::connect("projects", 10).await?,
        store: storage::LocalStore::new(env_or("STORAGE_DIR", "./data/files"), service_kit::max_upload_bytes()?),
        cad: ServiceClient::new("CAD", "CAD_URL", "http://127.0.0.1:8103", &keys)?,
        keys,
    };
    let routes = Router::new()
        .route("/api/v1/dashboard/stats", get(stats))
        .route("/api/v1/projects", get(list).post(create))
        .route("/api/v1/projects/{id}", get(read).patch(update).delete(remove))
        .route("/api/v1/projects/{id}/intake", put(save_intake))
        .route("/api/v1/projects/{id}/plans", get(plans).post(add_plan))
        .route("/api/v1/projects/{id}/plans/import", post(files::import_plan))
        .route("/api/v1/projects/{id}/plans/underlay", post(files::underlay_plan))
        .route("/api/v1/projects/{id}/references", post(files::add_reference))
        .route("/api/v1/projects/{id}/plans/order", put(order_plans))
        .route("/api/v1/projects/{id}/plans/{plan_id}", put(update_plan).delete(delete_plan))
        .route("/api/v1/projects/{id}/estimates", get(estimates))
        .route("/api/v1/estimates/{id}", get(estimate))
        .route("/api/v1/files/{id}", get(files::get_file))
        .route("/internal/projects/{id}/estimates", post(save_estimate))
        .route("/internal/estimates/{id}", get(stored_estimate))
        .route("/internal/audit", post(record_audit))
        .with_state(app);
    service_kit::serve("projects", "PROJECTS_PORT", 8102, routes).await
}

// ── errors ──

/// Turn a repository error into a reply; `what` names the missing thing.
pub fn err(what: &'static str) -> impl Fn(RepoError) -> ApiError {
    move |e| match e {
        RepoError::NotFound => ApiError::not_found(what),
        RepoError::Invalid(m) => ApiError::validation(m),
        RepoError::Changed => ApiError::new(StatusCode::CONFLICT, "changed", format!("Someone else changed this {what} after you opened it")),
        RepoError::Db(d) => ApiError::internal(d),
        RepoError::Json(j) => ApiError::internal(format!("stored data could not be read: {j}")),
    }
}

pub async fn ensure_project(s: &App, id: Uuid) -> ApiResult<()> {
    if projects::exists(&s.db, id).await.map_err(err("project"))? { Ok(()) } else { Err(ApiError::not_found("project")) }
}

// ── projects ──

async fn stats(State(s): State<App>, _u: AuthUser) -> ApiResult<Json<projects::Stats>> {
    Ok(Json(projects::stats(&s.db).await.map_err(err("statistics"))?))
}

async fn list(State(s): State<App>, _u: AuthUser) -> ApiResult<Json<Vec<ProjectSummary>>> {
    Ok(Json(projects::list(&s.db).await.map_err(err("project"))?))
}

#[derive(Deserialize)]
struct NewProject {
    name: String,
    client_name: Option<String>,
    intake: Option<ProjectIntake>,
}

async fn create(State(s): State<App>, u: AuthUser, Json(b): Json<NewProject>) -> ApiResult<(StatusCode, Json<Project>)> {
    u.require_edit()?;
    let p = projects::create(&s.db, &b.name, b.client_name.as_deref(), &b.intake.unwrap_or_default(), u.id).await.map_err(err("project"))?;
    projects::audit(&s.db, u.id, "create", "project", &p.id.to_string(), json!({ "name": p.name })).await;
    Ok((StatusCode::CREATED, Json(p)))
}

async fn read(State(s): State<App>, _u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Project>> {
    Ok(Json(projects::get(&s.db, id).await.map_err(err("project"))?))
}

/// PATCH with `{ name?, client_name?, status? }`; `client_name: null` clears it.
async fn update(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Value>) -> ApiResult<Json<Project>> {
    u.require_edit()?;
    let obj = b.as_object().ok_or_else(|| ApiError::bad_request("expected a JSON object"))?;
    let name = obj.get("name").and_then(Value::as_str);
    let client = obj.get("client_name").map(|v| v.as_str());
    let status = obj.get("status").and_then(Value::as_str);
    let p = projects::update(&s.db, id, name, client, status).await.map_err(err("project"))?;
    projects::audit(&s.db, u.id, "update", "project", &id.to_string(), b).await;
    Ok(Json(p))
}

async fn remove(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    u.require_edit()?;
    let stored = projects::delete(&s.db, id).await.map_err(err("project"))?;
    for path in &stored {
        if let Err(e) = s.store.remove(path).await {
            tracing::error!(error = %e, path, "file of a deleted project could not be removed");
        }
    }
    projects::audit(&s.db, u.id, "delete", "project", &id.to_string(), json!({ "files": stored.len() })).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Saves the answers even when they have issues (the wizard autosaves
/// drafts) and returns the issues. Only calculating an estimate is blocked.
async fn save_intake(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<ProjectIntake>) -> ApiResult<Json<Value>> {
    u.require_edit()?;
    let plans = projects::plans(&s.db, id).await.map_err(err("project"))?;
    let issues = intake::validate(&b, &plans);
    let p = projects::set_intake(&s.db, id, &b).await.map_err(err("project"))?;
    Ok(Json(json!({ "project": p, "issues": issues })))
}

// ── plans ──

async fn plans(State(s): State<App>, _u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Vec<PlanDoc>>> {
    ensure_project(&s, id).await?;
    Ok(Json(projects::plan_docs(&s.db, id).await.map_err(err("plan"))?))
}

async fn add_plan(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(mut plan): Json<FloorPlan>) -> ApiResult<(StatusCode, Json<PlanDoc>)> {
    u.require_edit()?;
    ensure_project(&s, id).await?;
    if plan.source.is_none() {
        plan.source = Some(PlanSource { kind: SourceKind::Manual, file_id: None, file_name: None, detected_unit: None });
    }
    Ok((StatusCode::CREATED, Json(projects::add_plan(&s.db, id, plan).await.map_err(err("plan"))?)))
}

#[derive(Deserialize)]
struct Base {
    /// The `version` the edited plan was loaded with.
    version: Option<String>,
}

async fn update_plan(
    State(s): State<App>,
    u: AuthUser,
    Path((id, plan_id)): Path<(Uuid, Uuid)>,
    Query(base): Query<Base>,
    Json(plan): Json<FloorPlan>,
) -> ApiResult<Json<PlanDoc>> {
    u.require_edit()?;
    Ok(Json(projects::update_plan(&s.db, id, plan_id, plan, base.version.as_deref()).await.map_err(err("plan"))?))
}

async fn delete_plan(State(s): State<App>, u: AuthUser, Path((id, plan_id)): Path<(Uuid, Uuid)>) -> ApiResult<StatusCode> {
    u.require_edit()?;
    projects::delete_plan(&s.db, id, plan_id).await.map_err(err("plan"))?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Order {
    plan_ids: Vec<Uuid>,
}

async fn order_plans(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Order>) -> ApiResult<Json<Vec<PlanDoc>>> {
    u.require_edit()?;
    ensure_project(&s, id).await?;
    Ok(Json(projects::reorder_plans(&s.db, id, &b.plan_ids).await.map_err(err("plan"))?))
}

// ── estimate revisions ──

async fn estimates(State(s): State<App>, _u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Vec<EstimateSummary>>> {
    ensure_project(&s, id).await?;
    Ok(Json(projects::estimates(&s.db, id).await.map_err(err("estimate"))?))
}

/// The stored result with its revision details on top.
async fn estimate(State(s): State<App>, _u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (sum, mut result, _) = projects::estimate(&s.db, id).await.map_err(err("estimate"))?;
    if let Some(o) = result.as_object_mut() {
        o.insert("id".into(), json!(sum.id));
        o.insert("project_id".into(), json!(sum.project_id));
        o.insert("revision".into(), json!(sum.revision));
        o.insert("label".into(), json!(sum.label));
        o.insert("created_at".into(), json!(sum.created_at));
    }
    Ok(Json(result))
}

#[derive(Deserialize)]
struct NewEstimate {
    by: Uuid,
    label: Option<String>,
    basis: Value,
    result: Value,
    grand_total: Decimal,
    built_up_area_m2: f64,
}

async fn save_estimate(State(s): State<App>, _c: InternalCall, Path(id): Path<Uuid>, Json(b): Json<NewEstimate>) -> ApiResult<Json<EstimateSummary>> {
    ensure_project(&s, id).await?;
    let sum = projects::add_estimate(&s.db, id, b.label.as_deref(), &b.basis, &b.result, b.grand_total, b.built_up_area_m2, b.by).await.map_err(err("estimate"))?;
    projects::audit(&s.db, b.by, "create", "estimate", &sum.id.to_string(), json!({ "project_id": id, "revision": sum.revision, "grand_total": sum.grand_total })).await;
    Ok(Json(sum))
}

async fn stored_estimate(State(s): State<App>, _c: InternalCall, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (summary, result, basis) = projects::estimate(&s.db, id).await.map_err(err("estimate"))?;
    Ok(Json(json!({ "summary": summary, "result": result, "basis": basis })))
}

// ── audit ──

#[derive(Deserialize)]
struct AuditEntry {
    actor: Uuid,
    action: String,
    entity: String,
    entity_id: String,
    detail: Value,
}

async fn record_audit(State(s): State<App>, _c: InternalCall, Json(b): Json<AuditEntry>) -> Json<Value> {
    projects::audit(&s.db, b.actor, &b.action, &b.entity, &b.entity_id, b.detail).await;
    Json(json!({ "ok": true }))
}
