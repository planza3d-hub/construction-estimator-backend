//! What every service needs and nothing more: configuration, logging, the
//! uniform error body, token checks, calls to other services and start-up.
//! It has no database and no business code, so services stay small.

pub mod auth;
pub mod client;
pub mod error;

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Context;
use axum::Router;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use tower_http::trace::TraceLayer;

pub use auth::{AuthUser, InternalCall, Keys, WithKeys};
pub use auth_token::{Do, Role};
pub use client::ServiceClient;
pub use error::{ApiError, ApiResult};

pub fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| default.to_string())
}

fn secret(key: &str) -> anyhow::Result<String> {
    let v = std::env::var(key).with_context(|| format!("{key} is not set (see backend/.env.example)"))?;
    anyhow::ensure!(v.trim().len() >= 32, "{key} must be at least 32 characters");
    Ok(v.trim().to_string())
}

/// Read `.env`, start logging and load the two shared secrets. A service
/// refuses to start without them: there is no built-in default.
pub fn init() -> anyhow::Result<Keys> {
    let _ = dotenvy::dotenv();
    logs();
    Ok(Keys { jwt: Arc::from(secret("JWT_SECRET")?.into_bytes()), internal: Arc::from(secret("INTERNAL_KEY")?) })
}

pub fn logs() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,sqlx=warn,tower_http=info".into()))
        .init();
}

pub fn max_upload_bytes() -> anyhow::Result<usize> {
    let mb: usize = env_or("MAX_UPLOAD_MB", "50").parse().context("MAX_UPLOAD_MB must be a number")?;
    Ok(mb * 1024 * 1024)
}

/// Run an internal service: adds `/health`, request logging and a body limit.
/// Listens on this machine only unless `BIND_ADDR` says otherwise (containers).
pub async fn serve(name: &'static str, port_key: &str, default_port: u16, app: Router) -> anyhow::Result<()> {
    let version = env!("CARGO_PKG_VERSION");
    let limit = max_upload_bytes()? * 2;
    let app = app
        .route("/health", get(move || async move { axum::Json(serde_json::json!({ "status": "ok", "service": name, "version": version })) }))
        // Multipart framing and base64 make bodies larger than the file itself.
        .layer(DefaultBodyLimit::max(limit))
        .layer(middleware::from_fn_with_state(limit, whole_upload))
        .layer(TraceLayer::new_for_http());
    listen(name, &env_or("BIND_ADDR", "127.0.0.1"), port_key, default_port, app).await
}

/// Take in an upload before anything answers. A refusal sent while the file is
/// still coming breaks the connection, and the gateway would report the service
/// as down instead of passing on the reason.
async fn whole_upload(State(limit): State<usize>, req: Request, next: Next) -> Response {
    if !req.headers().get(header::CONTENT_TYPE).is_some_and(|v| v.as_bytes().starts_with(b"multipart/")) {
        return next.run(req).await;
    }
    let (parts, body) = req.into_parts();
    match axum::body::to_bytes(body, limit).await {
        Ok(all) => next.run(Request::from_parts(parts, all.into())).await,
        Err(_) => ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "The file is too large.").into_response(),
    }
}

pub async fn listen(name: &str, host: &str, port_key: &str, default_port: u16, app: Router) -> anyhow::Result<()> {
    let port: u16 = env_or(port_key, &default_port.to_string()).parse().with_context(|| format!("{port_key} must be a number"))?;
    let addr: SocketAddr = format!("{host}:{port}").parse().with_context(|| format!("bad address {host}:{port}"))?;
    let listener = tokio::net::TcpListener::bind(addr).await.with_context(|| format!("port {port} is in use"))?;
    tracing::info!("{name} listening on http://{addr}");
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(stop_requested())
        .await?;
    Ok(())
}

/// Ctrl+C, or the stop signal a container host sends before an update, so
/// requests in progress can finish.
async fn stop_requested() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        tokio::select! { _ = ctrl_c => {}, _ = term.recv() => {} }
        return;
    }
    ctrl_c.await;
}
