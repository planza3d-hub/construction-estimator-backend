//! Support service – the help center: requests with pictures and films, the
//! talk about them, the team's inbox and the alerts by WhatsApp and email.
//! Owns the `hlp_` tables.
//!
//! The team is every administrator. A person sees their own requests; one sent
//! without signing in is opened by the key in its link.

mod accounts;
mod alerts;
mod desk;
mod files;
mod requests;
mod rules;
mod settings;
mod vault;

use axum::Router;
use axum::routing::{get, patch, post, put};
use serde_json::{Value, json};
use service_kit::{ApiError, AuthUser, Keys, ServiceClient, WithKeys, env_or};
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Clone)]
pub struct App {
    pub db: PgPool,
    pub keys: Keys,
    pub projects: ServiceClient,
    pub identity: ServiceClient,
    pub store: storage::LocalStore,
    pub vault: vault::Vault,
    pub remote: accounts::Remote,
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
        db: database::connect("support", 8).await?,
        projects: ServiceClient::new("projects", "PROJECTS_URL", "http://127.0.0.1:8102", &keys)?,
        identity: ServiceClient::new("identity", "IDENTITY_URL", "http://127.0.0.1:8101", &keys)?,
        store: storage::LocalStore::new(std::path::Path::new(&env_or("STORAGE_DIR", "./data/files")).join("help"), rules::FILE_MAX),
        vault: vault::Vault::new(&keys.internal),
        remote: accounts::Remote::new()?,
        keys,
    };
    tokio::spawn(alerts::work(app.clone()));
    let h = |p: &str| format!("/api/v1/help/{p}");
    let open = |p: &str| format!("/api/v1/support/{p}");
    let router = Router::new()
        // the person who is signed in
        .route(&h("requests"), get(requests::mine).post(requests::add))
        .route(&h("requests/{id}"), get(requests::read))
        .route(&h("requests/{id}/messages"), post(requests::write))
        .route(&h("requests/{id}/solved"), post(requests::solved))
        .route(&h("requests/{id}/stars"), post(requests::stars))
        .route(&h("files/{id}"), get(requests::file))
        .route(&h("badge"), get(requests::badge))
        // the team
        .route(&h("desk"), get(desk::list))
        .route(&h("desk/people"), get(desk::people))
        .route(&h("desk/{id}"), patch(desk::change).delete(desk::remove))
        .route(&h("settings"), get(settings::read).put(settings::save))
        .route(&h("settings/{channel}"), put(settings::connect).delete(settings::disconnect))
        .route(&h("settings/{channel}/test"), post(settings::test))
        .route(&h("alerts/{id}/send"), post(settings::again))
        // without an account
        .route(&open("requests"), post(requests::add_open))
        .route(&open("{key}"), get(requests::read_open))
        .route(&open("{key}/messages"), post(requests::write_open))
        .route(&open("{key}/solved"), post(requests::solved_open))
        .route(&open("{key}/stars"), post(requests::stars_open))
        .route(&open("{key}/files/{id}"), get(requests::file_open))
        .with_state(app);
    service_kit::serve("support", "SUPPORT_PORT", 8113, router).await
}

pub fn wrong(e: sqlx::Error) -> ApiError {
    match e {
        sqlx::Error::RowNotFound => ApiError::not_found("request"),
        e => ApiError::internal(e),
    }
}

/// Record in the audit log (owned by the projects service). A failure is
/// logged and does not undo the change.
pub async fn note(s: &App, u: &AuthUser, action: &str, id: Uuid, detail: Value) {
    let body = json!({ "actor": u.id, "action": action, "entity": "help", "entity_id": id, "detail": detail });
    if let Err(e) = s.projects.post::<Value>("/internal/audit", &body).await {
        tracing::error!(error = %e.message, action, "audit entry was not recorded");
    }
}
