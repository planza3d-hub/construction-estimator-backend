//! Gateway – the one address the web app talks to. It checks the session,
//! then passes the request to the service that owns the path. No business
//! logic lives here.
//!
//! Adding a service: add it to `Service` and its paths to `route`.

mod limiter;

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::{Map, Value, json};
use service_kit::auth::{INTERNAL_HEADER, bearer};
use service_kit::{ApiError, ApiResult, Keys, env_or};
use tower_http::cors::CorsLayer;
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
use tower_http::trace::TraceLayer;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Service {
    Identity,
    Projects,
    Cad,
    Pricing,
    Estimation,
    Design,
    Marketing,
    Works,
    Planner,
    Documents,
    Visits,
    Trends,
    Support,
    Structure,
    Permit,
}

impl Service {
    const ALL: [Service; 15] = [Service::Identity, Service::Projects, Service::Cad, Service::Pricing, Service::Estimation, Service::Design, Service::Marketing, Service::Works, Service::Planner, Service::Documents, Service::Visits, Service::Trends, Service::Support, Service::Structure, Service::Permit];

    /// Name, environment variable with its URL, default URL.
    fn info(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Service::Identity => ("identity", "IDENTITY_URL", "http://127.0.0.1:8101"),
            Service::Projects => ("projects", "PROJECTS_URL", "http://127.0.0.1:8102"),
            Service::Cad => ("cad", "CAD_URL", "http://127.0.0.1:8103"),
            Service::Pricing => ("pricing", "PRICING_URL", "http://127.0.0.1:8104"),
            Service::Estimation => ("estimation", "ESTIMATION_URL", "http://127.0.0.1:8105"),
            Service::Design => ("design", "DESIGN_URL", "http://127.0.0.1:8106"),
            Service::Marketing => ("marketing", "MARKETING_URL", "http://127.0.0.1:8107"),
            Service::Works => ("works", "WORKS_URL", "http://127.0.0.1:8108"),
            Service::Planner => ("planner", "PLANNER_URL", "http://127.0.0.1:8109"),
            Service::Documents => ("documents", "DOCUMENTS_URL", "http://127.0.0.1:8110"),
            Service::Visits => ("visits", "VISITS_URL", "http://127.0.0.1:8111"),
            Service::Trends => ("trends", "TRENDS_URL", "http://127.0.0.1:8112"),
            Service::Support => ("support", "SUPPORT_URL", "http://127.0.0.1:8113"),
            Service::Structure => ("structure", "STRUCTURE_URL", "http://127.0.0.1:8114"),
            Service::Permit => ("permit", "PERMIT_URL", "http://127.0.0.1:8115"),
        }
    }
}

/// Which service answers a path (the part after `/api/v1/`).
fn route(method: &Method, path: &str) -> Option<Service> {
    let seg: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    Some(match seg.as_slice() {
        ["auth" | "users", ..] => Service::Identity,
        ["capabilities"] | ["geometry", ..] => Service::Cad,
        ["rates", ..] => Service::Pricing,
        ["designs", ..] => Service::Design,
        ["planner", ..] => Service::Planner,
        ["marketing" | "hooks", ..] => Service::Marketing,
        ["works" | "shared", ..] => Service::Works,
        ["docs" | "paper", ..] => Service::Documents,
        ["visits" | "tour" | "builder", ..] => Service::Visits,
        ["trends", ..] => Service::Trends,
        ["help" | "support", ..] => Service::Support,
        ["structural", ..] => Service::Structure,
        ["permits", ..] => Service::Permit,
        ["projects", _, "estimates"] if method == Method::POST => Service::Estimation,
        ["estimates", "compare"] | ["estimates", _, "export.xlsx"] => Service::Estimation,
        ["locations" | "intake" | "norms" | "structure" | "estimate", ..] => Service::Estimation,
        ["projects" | "files" | "estimates" | "dashboard", ..] => Service::Projects,
        _ => return None,
    })
}

struct Gateway {
    http: reqwest::Client,
    urls: Vec<String>,
    keys: Keys,
    logins: limiter::Limiter,
    /// Notices from Meta, Google, Sarvam and websites come without a session.
    hooks: limiter::Limiter,
    /// Customers open their page with a secret link instead of an account.
    shared: limiter::Limiter,
    /// Asking for help without an account.
    asks: limiter::Limiter,
    /// Behind a proxy every visitor has the proxy's address; it passes the real one on.
    behind_proxy: bool,
}

impl Gateway {
    fn url(&self, s: Service) -> &str {
        &self.urls[s as usize]
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let keys = service_kit::init()?;
    let gw = Arc::new(Gateway {
        http: reqwest::Client::builder().connect_timeout(Duration::from_secs(3)).timeout(Duration::from_secs(200)).no_proxy().redirect(reqwest::redirect::Policy::none()).build()?,
        urls: Service::ALL.iter().map(|s| env_or(s.info().1, s.info().2).trim_end_matches('/').to_string()).collect(),
        keys,
        logins: limiter::Limiter::new(10, Duration::from_secs(60)),
        hooks: limiter::Limiter::new(600, Duration::from_secs(60)),
        shared: limiter::Limiter::new(600, Duration::from_secs(60)),
        asks: limiter::Limiter::new(8, Duration::from_secs(600)),
        behind_proxy: env_or("BEHIND_PROXY", "false") == "true",
    });

    let origins: Vec<HeaderValue> = env_or("CORS_ORIGINS", "http://localhost:3000").split(',').filter_map(|o| o.trim().parse().ok()).collect();
    let cors = CorsLayer::new()
        .allow_origin(origins)
        .allow_methods([Method::GET, Method::POST, Method::PUT, Method::PATCH, Method::DELETE, Method::OPTIONS])
        .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE, header::ACCEPT])
        .expose_headers([header::CONTENT_DISPOSITION]);

    let app = Router::new()
        .route("/api/v1/health", get(health))
        .fallback(proxy)
        .with_state(gw)
        .layer(RequestBodyLimitLayer::new(service_kit::max_upload_bytes()? + 1024 * 1024))
        .layer(PropagateRequestIdLayer::x_request_id())
        .layer(TraceLayer::new_for_http())
        .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
        .layer(cors);
    service_kit::listen("gateway", &env_or("GATEWAY_BIND_ADDR", "0.0.0.0"), "PORT", 8080, app).await
}

/// "ok" only when every service answers.
async fn health(State(gw): State<Arc<Gateway>>) -> Json<Value> {
    let checks = Service::ALL.map(|s| {
        let req = gw.http.get(format!("{}/health", gw.url(s))).timeout(Duration::from_secs(3));
        tokio::spawn(async move { req.send().await.is_ok_and(|r| r.status().is_success()) })
    });
    let mut services = Map::new();
    let mut all = true;
    for (s, check) in Service::ALL.iter().zip(checks) {
        let up = check.await.unwrap_or(false);
        all &= up;
        services.insert(s.info().0.into(), json!(up));
    }
    Json(json!({ "status": if all { "ok" } else { "degraded" }, "version": env!("CARGO_PKG_VERSION"), "services": services }))
}

async fn proxy(State(gw): State<Arc<Gateway>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, req: Request) -> Response {
    let visitor = if gw.behind_proxy { real_ip(req.headers()).unwrap_or(peer.ip()) } else { peer.ip() };
    forward(&gw, visitor, req).await.unwrap_or_else(IntoResponse::into_response)
}

async fn forward(gw: &Gateway, peer: IpAddr, req: Request) -> ApiResult<Response> {
    let (parts, body) = req.into_parts();
    let path = parts.uri.path().strip_prefix("/api/v1/").ok_or_else(|| ApiError::not_found("page"))?;
    // Encoded or relative segments could be read differently by the next service.
    if path.contains('%') || path.split('/').any(|s| s == ".." || s == ".") {
        return Err(ApiError::bad_request("invalid path"));
    }
    let service = route(&parts.method, path).ok_or_else(|| ApiError::not_found("page"))?;

    if path == "auth/login" {
        if !gw.logins.allow(peer) {
            return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "too_many_attempts", "Too many sign-in attempts. Wait a minute and try again."));
        }
    } else if path.starts_with("hooks/") {
        // The marketing service checks the signature or key of each one itself.
        if !gw.hooks.allow(peer) {
            return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "too_many_requests", "Too many requests. Try again in a minute."));
        }
    } else if path == "support/requests" {
        if !gw.asks.allow(peer) {
            return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "too_many_requests", "You sent several requests just now. Wait ten minutes, or add to one of them with its link."));
        }
    } else if path.starts_with("support/") || path.starts_with("shared/") || path.starts_with("paper/") || path.starts_with("tour/") || path.starts_with("builder/") {
        // The works, documents, visits and support services check the key in the link; a
        // rented machine that builds property visits shows a key as well.
        if !gw.shared.allow(peer) {
            return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "too_many_requests", "Too many requests. Try again in a minute."));
        }
    } else {
        // `<img src=".../files/{id}?token=…">` cannot send headers.
        let from_query = if path.starts_with("files/") { parts.uri.query().and_then(query_token) } else { None };
        let token = bearer(&parts.headers).map(str::to_string).or(from_query).ok_or_else(ApiError::unauthorized)?;
        check_session(gw, &token).await?;
    }

    let (name, _, _) = service.info();
    let target = format!("{}{}", gw.url(service), parts.uri.path_and_query().map(|p| p.as_str()).unwrap_or("/"));
    // a film or a 3D home may take long on a slow phone connection
    let patience = Duration::from_secs(if path.starts_with("tour/") && path.contains("/files/") || path.ends_with("/film") { 3600 } else { 200 });
    let res = gw
        .http
        .request(parts.method, target)
        .timeout(patience)
        .headers(clean(parts.headers))
        .body(reqwest::Body::wrap_stream(body.into_data_stream()))
        .send()
        .await
        .map_err(|e| {
            tracing::error!(service = name, error = %e, "forwarding failed");
            ApiError::unavailable(name)
        })?;
    let mut out = Response::builder().status(res.status());
    if let Some(h) = out.headers_mut() {
        *h = clean(res.headers().clone());
        if let Some(len) = res.headers().get(header::CONTENT_LENGTH) {
            h.insert(header::CONTENT_LENGTH, len.clone());
        }
    }
    out.body(Body::from_stream(res.bytes_stream())).map_err(ApiError::internal)
}

/// The visitor's address as reported by the proxy in front. Only trusted when
/// `BEHIND_PROXY=true`: without a proxy anyone could write this header.
fn real_ip(h: &HeaderMap) -> Option<IpAddr> {
    h.get("x-real-ip")?.to_str().ok()?.trim().parse().ok()
}

fn query_token(q: &str) -> Option<String> {
    q.split('&').find_map(|kv| kv.strip_prefix("token=")).filter(|t| !t.is_empty()).map(str::to_string)
}

/// Ask the identity service whether this session is still valid, so
/// deactivating a user or changing their role takes effect at once.
async fn check_session(gw: &Gateway, token: &str) -> ApiResult<()> {
    let res = gw
        .http
        .post(format!("{}/internal/session", gw.url(Service::Identity)))
        .header(INTERNAL_HEADER, &*gw.keys.internal)
        .json(&json!({ "token": token }))
        .send()
        .await
        .map_err(|_| ApiError::unavailable("identity"))?;
    match res.status() {
        s if s.is_success() => Ok(()),
        StatusCode::UNAUTHORIZED => Err(ApiError::unauthorized()),
        _ => Err(ApiError::unavailable("identity")),
    }
}

/// Drop headers that belong to one connection, and the internal key: a browser
/// must never be able to pretend to be a service.
fn clean(mut h: HeaderMap) -> HeaderMap {
    for k in ["host", "connection", "keep-alive", "proxy-connection", "te", "trailer", "transfer-encoding", "upgrade", "content-length", "expect", INTERNAL_HEADER] {
        h.remove(HeaderName::from_static(k));
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_api_path_has_an_owner() {
        use Service::*;
        let (g, p) = (Method::GET, Method::POST);
        for (m, path, want) in [
            (&p, "auth/login", Identity),
            (&g, "users", Identity),
            (&g, "capabilities", Cad),
            (&p, "geometry/detect-rooms", Cad),
            (&g, "projects", Projects),
            (&p, "projects/1/plans/import", Projects),
            (&g, "projects/1/estimates", Projects),
            (&p, "projects/1/estimates", Estimation),
            (&g, "estimates/1", Projects),
            (&g, "estimates/compare", Estimation),
            (&g, "estimates/1/export.xlsx", Estimation),
            (&p, "estimate/preview", Estimation),
            (&p, "structure/preview", Estimation),
            (&g, "intake/options", Estimation),
            (&g, "locations/resolve", Estimation),
            (&g, "norms", Estimation),
            (&g, "rates/export.csv", Pricing),
            (&g, "files/1", Projects),
            (&p, "projects/1/references", Projects),
            (&p, "designs/read", Design),
            (&p, "designs/revise", Design),
            (&g, "dashboard/stats", Projects),
            (&g, "marketing/leads", Marketing),
            (&p, "hooks/meta", Marketing),
            (&g, "works/projects/1", Works),
            (&g, "shared/key", Works),
            (&p, "planner/suggest", Planner),
            (&g, "docs/1", Documents),
            (&p, "paper/key/sign", Documents),
            (&g, "visits/1", Visits),
            (&g, "tour/key/files/1/part0.spz", Visits),
            (&p, "builder/claim", Visits),
            (&g, "trends/pulse", Trends),
            (&p, "help/requests", Support),
            (&g, "support/key", Support),
            (&p, "structural/1/run", Structure),
            (&g, "permits/1/status", Permit),
            (&p, "structure/preview", Estimation),
        ] {
            assert_eq!(route(m, path), Some(want), "{m} {path}");
        }
        assert_eq!(route(&g, "internal/session"), None);
    }

    #[test]
    fn internal_key_never_passes_through() {
        let mut h = HeaderMap::new();
        h.insert(INTERNAL_HEADER, "guess".parse().unwrap());
        h.insert("accept", "*/*".parse().unwrap());
        let h = clean(h);
        assert!(h.get(INTERNAL_HEADER).is_none() && h.get("accept").is_some());
    }

    #[test]
    fn reads_the_visitor_address() {
        let mut h = HeaderMap::new();
        assert_eq!(real_ip(&h), None);
        h.insert("x-real-ip", "203.0.113.7".parse().unwrap());
        assert_eq!(real_ip(&h), Some(IpAddr::from([203, 0, 113, 7])));
        h.insert("x-real-ip", "not an address".parse().unwrap());
        assert_eq!(real_ip(&h), None);
    }

    #[test]
    fn service_order_matches_urls() {
        for (i, s) in Service::ALL.iter().enumerate() {
            assert_eq!(*s as usize, i);
        }
    }
}
