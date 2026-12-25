//! Identity service – sign-in, sessions and user accounts. Owns `users`.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post, put};
use axum::{Json, Router};
use identity::{IdentityError, User, UserChange};
use serde::Deserialize;
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser, InternalCall, Keys, ServiceClient, WithKeys, env_or};
use uuid::Uuid;

const TOKEN_HOURS: i64 = 12;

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
    let db = database::connect("identity", 5).await?;
    let email = env_or("ADMIN_EMAIL", "admin@example.com");
    let admin_password = std::env::var("ADMIN_PASSWORD").map_err(|_| anyhow::anyhow!("set ADMIN_PASSWORD (see .env.example)"))?;
    if identity::ensure_admin(&db, &email, &admin_password).await? {
        tracing::warn!("created the first admin user – change its password under Settings");
    }
    let projects = ServiceClient::new("projects", "PROJECTS_URL", "http://127.0.0.1:8102", &keys)?;
    let app = Router::new()
        .route("/api/v1/auth/login", post(login))
        .route("/api/v1/auth/me", get(me))
        .route("/api/v1/auth/password", put(password))
        .route("/api/v1/users", get(list).post(create))
        .route("/api/v1/users/{id}", patch(update))
        .route("/internal/session", post(session))
        .with_state(App { db, keys, projects });
    service_kit::serve("identity", "IDENTITY_PORT", 8101, app).await
}

fn err(e: IdentityError) -> ApiError {
    use IdentityError as E;
    match e {
        E::BadCredentials => ApiError::new(StatusCode::UNAUTHORIZED, "invalid_credentials", e.to_string()),
        E::BadToken => ApiError::unauthorized(),
        E::Invalid(m) => ApiError::validation(m),
        E::Db(d) => ApiError::internal(d),
        E::Hash => ApiError::internal("password hashing failed"),
    }
}

/// Record in the audit log (owned by the projects service). A failure is
/// logged and does not undo the change.
async fn audit(s: &App, actor: Uuid, action: &str, id: Uuid, detail: Value) {
    let body = json!({ "actor": actor, "action": action, "entity": "user", "entity_id": id.to_string(), "detail": detail });
    if let Err(e) = s.projects.post::<Value>("/internal/audit", &body).await {
        tracing::error!(error = %e.message, action, "audit entry was not recorded");
    }
}

#[derive(Deserialize)]
struct Login {
    email: String,
    password: String,
}

async fn login(State(s): State<App>, Json(b): Json<Login>) -> ApiResult<Json<Value>> {
    let user = identity::login(&s.db, &b.email, &b.password).await.map_err(err)?;
    let token = identity::issue_token(&user, &s.keys.jwt, TOKEN_HOURS).map_err(err)?;
    Ok(Json(json!({ "token": token, "user": user })))
}

async fn me(State(s): State<App>, u: AuthUser) -> ApiResult<Json<User>> {
    identity::get(&s.db, u.id).await.map_err(err)?.map(Json).ok_or_else(ApiError::unauthorized)
}

#[derive(Deserialize)]
struct Password {
    current: String,
    new: String,
}

async fn password(State(s): State<App>, u: AuthUser, Json(b): Json<Password>) -> ApiResult<StatusCode> {
    identity::change_password(&s.db, u.id, &b.current, &b.new).await.map_err(err)?;
    audit(&s, u.id, "change_password", u.id, Value::Null).await;
    Ok(StatusCode::NO_CONTENT)
}

async fn list(State(s): State<App>, u: AuthUser) -> ApiResult<Json<Vec<User>>> {
    u.require_admin()?;
    Ok(Json(identity::list(&s.db).await.map_err(err)?))
}

#[derive(Deserialize)]
struct NewUser {
    email: String,
    name: String,
    password: String,
    role: identity::Role,
}

async fn create(State(s): State<App>, u: AuthUser, Json(b): Json<NewUser>) -> ApiResult<Json<User>> {
    u.require_admin()?;
    let user = identity::create_user(&s.db, &b.email, &b.name, &b.password, b.role).await.map_err(err)?;
    audit(&s, u.id, "create", user.id, json!({ "email": user.email, "role": user.role })).await;
    Ok(Json(user))
}

async fn update(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<UserChange>) -> ApiResult<Json<User>> {
    u.require_admin()?;
    let user = identity::update_user(&s.db, u.id, id, &b).await.map_err(err)?;
    audit(&s, u.id, "update", id, json!({ "role": b.role, "active": b.active, "password_reset": b.password.is_some() })).await;
    Ok(Json(user))
}

#[derive(Deserialize)]
struct Session {
    token: String,
}

async fn session(State(s): State<App>, _c: InternalCall, Json(b): Json<Session>) -> ApiResult<StatusCode> {
    identity::session(&s.db, &b.token, &s.keys.jwt).await.map_err(err)?;
    Ok(StatusCode::NO_CONTENT)
}
