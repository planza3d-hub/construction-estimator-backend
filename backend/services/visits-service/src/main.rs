//! Property visits: a house that was filmed becomes a place to walk through,
//! opened with a link. Owns the `vst_` tables and the films and 3D files.
//!
//! The heavy work is done by `visit-builder`, a separate program on a machine
//! with a graphics card. It asks for work here (`builder.rs`), so it can run on
//! this PC or on a rented one without any change.

mod builder;
mod files;
mod homes;
mod links;
mod live;
mod moved;
mod reader;
mod rules;
mod tour;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anthropic::{Client, ClientBuilder};
use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{delete, get, post, put};
use service_kit::{ApiError, Keys, ServiceClient, WithKeys, env_or};
use sqlx::PgPool;

#[derive(Clone)]
pub struct App {
    pub db: PgPool,
    pub keys: Keys,
    pub root: Arc<PathBuf>,
    pub live: live::Live,
    pub marketing: ServiceClient,
    /// Names the rooms. None until ANTHROPIC_API_KEY is set.
    pub claude: Option<Client>,
    /// Lets a rented machine build. None: only one with the internal key may.
    pub builder_key: Option<Arc<str>>,
}

impl WithKeys for App {
    fn keys(&self) -> &Keys {
        &self.keys
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let keys = service_kit::init()?;
    let claude = if env_or("ANTHROPIC_API_KEY", "").is_empty() {
        tracing::warn!("ANTHROPIC_API_KEY is not set: rooms get no names by themselves");
        None
    } else {
        Some(ClientBuilder::from_env().timeout(Duration::from_secs(150)).total_timeout(Duration::from_secs(170)).build()?)
    };
    let builder_key = Some(env_or("BUILDER_KEY", "")).filter(|k| !k.is_empty()).map(Arc::from);
    anyhow::ensure!(builder_key.as_ref().is_none_or(|k: &Arc<str>| k.len() >= 32), "BUILDER_KEY must be at least 32 characters");
    let root = PathBuf::from(env_or("STORAGE_DIR", "./data/files")).join("visits");
    tokio::fs::create_dir_all(&root).await?;
    let app = App { db: database::connect("visits", 8).await?, marketing: ServiceClient::new("marketing", "MARKETING_URL", "http://127.0.0.1:8107", &keys)?, keys, root: Arc::new(root), live: live::Live::default(), claude, builder_key };
    let v = |p: &str| format!("/api/v1/visits{p}");
    let t = |p: &str| format!("/api/v1/tour/{{key}}{p}");
    let router = Router::new()
        .route(&v(""), get(homes::all).post(homes::create))
        .route(&v("/builder"), get(builder::status))
        .route(&v("/scans/{id}/film"), put(files::take_film).layer(DefaultBodyLimit::max(files::PIECE + 1024)))
        .route(&v("/scans/{id}/start"), post(homes::start_scan))
        .route(&v("/scans/{id}/read"), post(homes::read_rooms))
        .route(&v("/scans/{id}"), delete(homes::remove_scan))
        .route(&v("/links/{id}"), put(links::change).delete(links::remove))
        .route(&v("/links/{id}/live"), get(live::host_hears).post(live::host_says))
        .route(&v("/notes/{id}"), put(links::answer))
        .route(&v("/{id}"), get(homes::read).put(homes::save).delete(homes::remove))
        .route(&v("/{id}/scans"), post(homes::add_scan))
        .route(&v("/{id}/links"), get(links::all).post(links::add))
        // the visitor, with the key in the link
        .route(&t(""), get(tour::open))
        .route(&t("/files/{scan}/{name}"), get(files::send))
        .route(&t("/here"), post(tour::here))
        .route(&t("/notes"), post(tour::note))
        .route(&t("/live"), get(live::guest_hears).post(live::guest_says))
        // the machine that builds: from inside, or from outside with a key of its own
        .nest("/internal/builder", building())
        .nest("/api/v1/builder", building())
        .layer(DefaultBodyLimit::max(1024 * 1024))
        .with_state(app);
    service_kit::serve("visits", "VISITS_PORT", 8111, router).await
}

fn building() -> Router<App> {
    Router::new()
        .route("/claim", post(builder::claim))
        .route("/{run}/film", get(builder::film))
        .route("/{run}/beat", post(builder::beat))
        .route("/{run}/files/{name}", put(builder::take_file).layer(DefaultBodyLimit::max(files::PIECE + 1024)))
        .route("/{run}/end", post(builder::end))
}

pub fn wrong(e: sqlx::Error) -> ApiError {
    match e {
        sqlx::Error::RowNotFound => ApiError::not_found("visit"),
        e => ApiError::internal(e),
    }
}

pub fn conflict(message: impl Into<String>) -> ApiError {
    ApiError::new(axum::http::StatusCode::CONFLICT, "not_now", message)
}
