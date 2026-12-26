//! Works service – what happens after the order: stages and photos, payments,
//! extra work, contractors, quality and the customer's own page. Owns the
//! `wrk_` tables. Pictures and documents are kept by the projects service.
//!
//! Every change of money or approval happens here, on the server; the browser
//! sends quantities and rates, never sums.

mod labour;
mod money;
mod quality;
mod rules;
mod shared;
mod site;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{delete, get, patch, post, put};
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser, Keys, ServiceClient, WithKeys};
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Clone)]
pub struct App {
    pub db: PgPool,
    pub keys: Keys,
    pub projects: ServiceClient,
}

impl WithKeys for App {
    fn keys(&self) -> &Keys {
        &self.keys
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let keys = service_kit::init()?;
    let app = App { db: database::connect("works", 8).await?, projects: ServiceClient::new("projects", "PROJECTS_URL", "http://127.0.0.1:8102", &keys)?, keys };
    let w = |p: &str| format!("/api/v1/works/{p}");
    let open = |p: &str| format!("/api/v1/shared/{{key}}{p}");
    let router = Router::new()
        // the site
        .route(&w("sites"), get(site::all))
        .route(&w("projects/{id}"), get(site::read).post(site::start).patch(site::change))
        .route(&w("projects/{id}/link"), post(site::new_link))
        .route(&w("projects/{id}/stages"), put(site::save_stages))
        .route(&w("stages/{id}"), patch(site::progress))
        .route(&w("projects/{id}/photos"), get(site::photos).post(site::add_photo))
        .route(&w("photos/{id}"), patch(site::change_photo).delete(site::delete_photo))
        .route(&w("projects/{id}/documents"), get(site::documents).post(site::add_document))
        .route(&w("documents/{id}"), patch(site::change_document).delete(site::delete_document))
        // the customer's money and extra work
        .route(&w("projects/{id}/payments"), get(money::payments).post(money::add_payment))
        .route(&w("projects/{id}/payments/plan"), post(money::plan))
        .route(&w("projects/{id}/receipts"), post(money::receive))
        .route(&w("payments/{id}"), patch(money::change_payment).delete(money::delete_payment))
        .route(&w("receipts/{id}"), delete(money::delete_receipt))
        .route(&w("projects/{id}/changes"), get(money::changes).post(money::add_change))
        .route(&w("changes/{id}"), put(money::edit_change).delete(money::delete_change))
        .route(&w("changes/{id}/{step}"), post(money::step_change))
        // contractors
        .route(&w("parties"), get(labour::parties).post(labour::add_party))
        .route(&w("parties/{id}"), put(labour::change_party))
        .route(&w("projects/{id}/orders"), get(labour::orders).post(labour::add_order))
        .route(&w("orders/{id}"), get(labour::order).put(labour::change_order).delete(labour::delete_order))
        .route(&w("orders/{id}/status"), post(labour::order_status))
        .route(&w("orders/{id}/bills"), post(labour::make_bill))
        .route(&w("orders/{id}/retention"), post(labour::release_retention))
        .route(&w("items/{id}/measures"), post(labour::measure))
        .route(&w("measures/{id}"), delete(labour::delete_measure))
        .route(&w("bills/{id}"), delete(labour::delete_bill))
        .route(&w("bills/{id}/{step}"), post(labour::step_bill))
        // quality
        .route(&w("lists"), get(quality::lists))
        .route(&w("projects/{id}/checks"), get(quality::checks).post(quality::add_check))
        .route(&w("checks/{id}"), patch(quality::save_check).delete(quality::delete_check))
        .route(&w("projects/{id}/defects"), get(quality::defects).post(quality::add_defect))
        .route(&w("defects/{id}"), patch(quality::change_defect).delete(quality::delete_defect))
        .route(&w("defects/{id}/photo"), post(quality::defect_photo))
        // the customer, with the key in the link
        .route(&open(""), get(shared::page))
        .route(&open("/home"), get(shared::home))
        .route(&open("/files/{file}"), get(shared::file))
        .route(&open("/changes/{id}"), post(shared::answer).layer(DefaultBodyLimit::max(16 * 1024)))
        .route(&open("/defects"), post(shared::report).layer(DefaultBodyLimit::max(16 * 1024)))
        .route("/internal/projects/{id}/forget", post(site::forget))
        .with_state(app);
    service_kit::serve("works", "WORKS_PORT", 8108, router).await
}

pub fn wrong(e: sqlx::Error) -> ApiError {
    match e {
        sqlx::Error::RowNotFound => ApiError::not_found("entry"),
        sqlx::Error::Database(ref d) if d.is_unique_violation() => ApiError::new(axum::http::StatusCode::CONFLICT, "changed", "Someone else did this at the same moment. Try again."),
        e => ApiError::internal(e),
    }
}

pub fn conflict(message: impl Into<String>) -> ApiError {
    ApiError::new(axum::http::StatusCode::CONFLICT, "not_now", message)
}

/// Rows as JSON for a query with one id in it.
pub async fn rows(db: &PgPool, sql: &'static str, id: Uuid) -> ApiResult<Vec<Value>> {
    sqlx::query_scalar(sql).bind(id).fetch_all(db).await.map_err(wrong)
}

/// The project a site was started for, or 404.
pub async fn on_site(s: &App, project: Uuid) -> ApiResult<()> {
    let there: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM wrk_sites WHERE project_id = $1)").bind(project).fetch_one(&s.db).await.map_err(wrong)?;
    if there { Ok(()) } else { Err(ApiError::not_found("site")) }
}

/// Record in the audit log (owned by the projects service). `Uuid::nil()` is
/// the customer. A failure is logged and does not undo the change.
pub async fn audit(s: &App, by: Uuid, action: &str, entity: &str, id: Uuid, detail: Value) {
    let body = json!({ "actor": by, "action": action, "entity": entity, "entity_id": id, "detail": detail });
    if let Err(e) = s.projects.post::<Value>("/internal/audit", &body).await {
        tracing::error!(error = %e.message, action, "audit entry was not recorded");
    }
}

pub async fn note(s: &App, u: &AuthUser, action: &str, entity: &str, id: Uuid, detail: Value) {
    audit(s, u.id, action, entity, id, detail).await;
}
