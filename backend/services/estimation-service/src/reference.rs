//! Reference data behind the requirements wizard.

use axum::Json;
use axum::extract::{Query, State};
use geometry::FloorPlan;
use intake::{ProjectIntake, PropertySubtype};
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser};
use shared::Issue;

use crate::App;

pub async fn locations(_u: AuthUser) -> Json<&'static location::LocationDb> {
    Json(location::db())
}

#[derive(Deserialize)]
pub struct ResolveQ {
    state: String,
    #[serde(default)]
    city: String,
}

pub async fn resolve_location(_u: AuthUser, Query(q): Query<ResolveQ>) -> ApiResult<Json<Value>> {
    let (site, exact) = location::db().resolve(&q.state, &q.city).ok_or_else(|| ApiError::not_found("state"))?;
    Ok(Json(json!({ "site": site, "exact_match": exact })))
}

pub async fn intake_options(_u: AuthUser) -> Json<Value> {
    Json(intake::options())
}

#[derive(Deserialize)]
pub struct DefaultsQ {
    subtype: Option<String>,
}

pub async fn intake_defaults(_u: AuthUser, Query(q): Query<DefaultsQ>) -> ApiResult<Json<ProjectIntake>> {
    let Some(s) = q.subtype else { return Ok(Json(ProjectIntake::default())) };
    let subtype = serde_json::from_value::<PropertySubtype>(Value::String(s)).map_err(|_| ApiError::bad_request("unknown property subtype"))?;
    Ok(Json(ProjectIntake::defaults_for(subtype)))
}

#[derive(Deserialize)]
pub struct ValidateBody {
    intake: ProjectIntake,
    #[serde(default)]
    plans: Vec<FloorPlan>,
}

pub async fn intake_validate(_u: AuthUser, Json(b): Json<ValidateBody>) -> Json<Vec<Issue>> {
    Json(intake::validate(&b.intake, &b.plans))
}

pub async fn norms(State(s): State<App>, _u: AuthUser) -> Json<norms::NormsBook> {
    Json((*s.norms).clone())
}
