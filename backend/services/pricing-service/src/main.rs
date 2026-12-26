//! Pricing service – the material catalogue and the rate master. Owns `rates`.

use axum::extract::{Multipart, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::NaiveDate;
use intake::RateSource;
use pricing::repo::{self, ImportResult, RateRow, RateUpsert, RepoError};
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::{Do, ApiError, ApiResult, AuthUser, InternalCall, Keys, ServiceClient, WithKeys};
use uuid::Uuid;

#[derive(Clone)]
struct App {
    db: sqlx::PgPool,
    keys: Keys,
    projects: ServiceClient,
}

impl WithKeys for App {
    fn keys(&self) -> &Keys {
        &self.keys
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let keys = service_kit::init()?;
    let db = database::connect("pricing", 5).await?;
    let seeded = repo::seed_missing(&db).await?;
    if seeded > 0 {
        tracing::warn!(count = seeded, "added SAMPLE rates – replace them with company rates before relying on costs");
    }
    let projects = ServiceClient::new("projects", "PROJECTS_URL", "http://127.0.0.1:8102", &keys)?;
    let app = Router::new()
        .route("/api/v1/rates", get(list).put(save))
        .route("/api/v1/rates/materials", get(materials))
        .route("/api/v1/rates/import", post(import))
        .route("/api/v1/rates/export.csv", get(export))
        .route("/internal/rates", get(for_location))
        .with_state(App { db, keys, projects });
    service_kit::serve("pricing", "PRICING_PORT", 8104, app).await
}

fn err(e: RepoError) -> ApiError {
    match e {
        RepoError::Invalid(m) => ApiError::validation(m),
        RepoError::Db(d) => ApiError::internal(d),
    }
}

fn today() -> NaiveDate {
    chrono::Local::now().date_naive()
}

async fn audit(s: &App, actor: Uuid, action: &str, detail: Value) {
    let body = json!({ "actor": actor, "action": action, "entity": "rates", "entity_id": "", "detail": detail });
    if let Err(e) = s.projects.post::<Value>("/internal/audit", &body).await {
        tracing::error!(error = %e.message, action, "audit entry was not recorded");
    }
}

#[derive(Deserialize)]
struct RatesQ {
    #[serde(default)]
    state: String,
    #[serde(default)]
    city: String,
    source: Option<String>,
}

fn parse_source(s: Option<&str>) -> ApiResult<RateSource> {
    match s.filter(|s| !s.is_empty()) {
        None => Ok(RateSource::CompanyRates),
        Some(v) => serde_json::from_value(Value::String(v.to_string())).map_err(|_| ApiError::bad_request("source must be company_rates, state_sor or cpwd_dsr")),
    }
}

async fn list(State(s): State<App>, u: AuthUser, Query(q): Query<RatesQ>) -> ApiResult<Json<Vec<RateRow>>> {
    u.require(Do::SeeCost)?;
    let source = parse_source(q.source.as_deref())?;
    Ok(Json(repo::effective_rows(&s.db, &q.state, &q.city, source, today()).await.map_err(err)?))
}

async fn materials(_u: AuthUser) -> Json<&'static [pricing::CatalogItem]> {
    Json(pricing::catalog())
}

async fn save(State(s): State<App>, u: AuthUser, Json(items): Json<Vec<RateUpsert>>) -> ApiResult<Json<Vec<RateRow>>> {
    u.require(Do::Rates)?;
    let first = items.first().ok_or_else(|| ApiError::validation("no rates to save"))?;
    let n = repo::upsert(&s.db, &items, Some(u.id)).await.map_err(err)?;
    audit(&s, u.id, "upsert", json!({ "count": n })).await;
    let (state, city) = (first.state_code.as_deref().unwrap_or(""), first.city.as_deref().unwrap_or(""));
    Ok(Json(repo::effective_rows(&s.db, state, city, first.source, today()).await.map_err(err)?))
}

async fn import(State(s): State<App>, u: AuthUser, mut mp: Multipart) -> ApiResult<Json<ImportResult>> {
    u.require(Do::Rates)?;
    let mut csv = None;
    while let Some(f) = mp.next_field().await? {
        if f.name() == Some("file") {
            csv = Some(f.text().await?);
        }
    }
    let csv = csv.ok_or_else(|| ApiError::bad_request("attach the CSV in the 'file' field"))?;
    let res = repo::import_csv(&s.db, csv.trim_start_matches('\u{feff}'), Some(u.id)).await.map_err(err)?;
    audit(&s, u.id, "import", json!({ "imported": res.imported, "errors": res.errors.len() })).await;
    Ok(Json(res))
}

async fn export(State(s): State<App>, u: AuthUser, Query(q): Query<RatesQ>) -> ApiResult<Response> {
    u.require(Do::SeeCost)?;
    let source = parse_source(q.source.as_deref())?;
    let rows = repo::effective_rows(&s.db, &q.state, &q.city, source, today()).await.map_err(err)?;
    Ok(([(header::CONTENT_TYPE, "text/csv; charset=utf-8"), (header::CONTENT_DISPOSITION, "attachment; filename=\"rates.csv\"")], repo::to_csv(&rows)).into_response())
}

/// Every rate that can apply at a location, for the estimation service.
async fn for_location(State(s): State<App>, _c: InternalCall, Query(q): Query<RatesQ>) -> ApiResult<Json<Vec<pricing::Rate>>> {
    Ok(Json(repo::for_location(&s.db, &q.state, &q.city).await.map_err(err)?))
}
