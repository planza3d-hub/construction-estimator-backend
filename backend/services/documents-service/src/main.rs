//! Documents service – the company's papers: quotations, orders, agreements,
//! invoices, letters. Owns the `doc_` tables.
//!
//! What a paper looks like is the web app's business; it is kept here as it
//! comes. This service decides who may read and change it, gives the numbers,
//! keeps old versions, and lets the other side sign with a link.

mod ai;
mod claude;
mod company;
mod open;
mod papers;
mod rules;

use std::time::Duration;

use anthropic::{Client, ClientBuilder};
use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{delete, get, post, put};
use service_kit::{ApiError, ApiResult, Keys, WithKeys};
use sqlx::PgPool;

#[derive(Clone)]
pub struct App {
    pub db: PgPool,
    pub keys: Keys,
    /// None until ANTHROPIC_API_KEY is set.
    pub claude: Option<Client>,
}

impl WithKeys for App {
    fn keys(&self) -> &Keys {
        &self.keys
    }
}

/// A long paper with its tables; pictures are kept as files of their own.
const PAPER: usize = 6 * 1024 * 1024;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let keys = service_kit::init()?;
    let claude = if service_kit::env_or("ANTHROPIC_API_KEY", "").is_empty() {
        tracing::warn!("ANTHROPIC_API_KEY is not set: the writing assistant is off");
        None
    } else {
        // the gateway gives up after 200 s
        Some(ClientBuilder::from_env().timeout(Duration::from_secs(170)).total_timeout(Duration::from_secs(190)).build()?)
    };
    let app = App { db: database::connect("documents", 8).await?, keys, claude };
    let d = |p: &str| format!("/api/v1/docs/{p}");
    let link = |p: &str| format!("/api/v1/paper/{{key}}{p}");
    let router = Router::new()
        .route("/api/v1/docs", get(papers::all).post(papers::create))
        .route(&d("company"), get(company::read).put(company::save))
        .route(&d("templates"), get(company::templates).post(company::add_template))
        .route(&d("templates/{id}"), put(company::change_template).delete(company::delete_template))
        .route(&d("clauses"), get(company::clauses).post(company::add_clause))
        .route(&d("clauses/{id}"), delete(company::delete_clause))
        .route(&d("files"), post(company::add_file))
        .route(&d("files/{id}"), get(company::file))
        .route(&d("versions/{id}"), get(papers::version))
        .route(&d("ai"), get(ai::status))
        .route(&d("ai/write"), post(ai::write).layer(DefaultBodyLimit::max(40 * 1024 * 1024)))
        .route(&d("ai/change"), post(ai::change))
        .route(&d("ai/edit"), post(ai::edit))
        .route(&d("ai/check"), post(ai::check))
        .route(&d("{id}"), get(papers::read).put(papers::save).delete(papers::remove))
        .route(&d("{id}/restore"), post(papers::restore))
        .route(&d("{id}/versions"), get(papers::versions).post(papers::keep_version))
        .route(&d("{id}/steps/{step}"), post(papers::step))
        .route(&d("{id}/share"), post(papers::share))
        .route(&d("{id}/sign"), post(papers::sign).delete(papers::unsign))
        // the other side, with the key in the link
        .route(&link(""), get(open::page))
        .route(&link("/files/{file}"), get(open::file))
        .route(&link("/sign"), post(open::sign).layer(DefaultBodyLimit::max(400 * 1024)))
        .route(&link("/decline"), post(open::decline).layer(DefaultBodyLimit::max(16 * 1024)))
        .layer(DefaultBodyLimit::max(PAPER))
        .with_state(app);
    service_kit::serve("documents", "DOCUMENTS_PORT", 8110, router).await
}

pub fn wrong(e: sqlx::Error) -> ApiError {
    match e {
        sqlx::Error::RowNotFound => ApiError::not_found("document"),
        sqlx::Error::Database(ref d) if d.is_unique_violation() => conflict("Someone else did this at the same moment. Try again."),
        e => ApiError::internal(e),
    }
}

pub fn conflict(message: impl Into<String>) -> ApiError {
    ApiError::new(axum::http::StatusCode::CONFLICT, "not_now", message)
}

pub async fn event(db: impl sqlx::PgExecutor<'_>, id: uuid::Uuid, what: &str, note: &str, by: &str) -> ApiResult<()> {
    sqlx::query("INSERT INTO doc_events (document_id, what, note, by_name) VALUES ($1, $2, $3, $4)").bind(id).bind(what).bind(note).bind(by).execute(db).await.map_err(wrong)?;
    Ok(())
}
