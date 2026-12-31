//! Structure service – the structural design of a project: what the engineer
//! set, every design made from the plans, and who approved it. Owns the `str_`
//! tables. The calculation itself is the `structural` crate.

mod marks;
mod rules;

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use geometry::FloorPlan;
use intake::ProjectIntake;
use marks::Marks;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser, Do, Keys, ServiceClient, WithKeys};
use sqlx::PgPool;
use sqlx::types::Json as Db;
use structural::{Design, Settings};
use tokio::sync::Semaphore;
use uuid::Uuid;

#[derive(Clone)]
pub struct App {
    db: PgPool,
    keys: Keys,
    projects: ServiceClient,
    norms: Arc<norms::NormsBook>,
    /// A design keeps one processor busy: a few at a time.
    room: Arc<Semaphore>,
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
        db: database::connect("structure", 5).await?,
        projects: ServiceClient::new("projects", "PROJECTS_URL", "http://127.0.0.1:8102", &keys)?,
        norms: Arc::new(norms::NormsBook::default()),
        room: Arc::new(Semaphore::new(std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).max(1)))),
        keys,
    };
    let p = |p: &str| format!("/api/v1/structural/{{project}}{p}");
    let router = Router::new()
        .route(&p(""), get(read))
        .route(&p("/settings"), put(save))
        .route(&p("/try"), post(attempt))
        .route(&p("/run"), post(run))
        .route(&p("/revisions/{n}"), get(revision))
        .route(&p("/revisions/{n}/approval"), put(approve).delete(withdraw))
        .with_state(app);
    service_kit::serve("structure", "STRUCTURE_PORT", 8114, router).await
}

fn wrong(e: sqlx::Error) -> ApiError {
    match e {
        sqlx::Error::RowNotFound => ApiError::not_found("design"),
        e => ApiError::internal(e),
    }
}

// ── what a design is made from ──

#[derive(Deserialize)]
struct ProjectDoc {
    intake: ProjectIntake,
}

struct Ground {
    intake: ProjectIntake,
    plans: Vec<FloorPlan>,
}

impl App {
    /// The project as it is now. Read as the user, so that projects they may
    /// not open stay closed here too.
    async fn ground(&self, u: &AuthUser, id: Uuid) -> ApiResult<Ground> {
        let (at, plans) = (format!("/api/v1/projects/{id}"), format!("/api/v1/projects/{id}/plans"));
        let (p, plans) = tokio::try_join!(self.projects.get_as::<ProjectDoc>(&u.token, &at), self.projects.get_as::<Vec<FloorPlan>>(&u.token, &plans))?;
        Ok(Ground { intake: p.intake, plans })
    }

    async fn settings(&self, id: Uuid) -> ApiResult<Settings> {
        let s: Option<Db<Settings>> = sqlx::query_scalar("SELECT settings FROM str_settings WHERE project_id = $1").bind(id).fetch_optional(&self.db).await.map_err(wrong)?;
        Ok(s.map(|s| s.0).unwrap_or_default())
    }

    async fn design(&self, g: Ground, s: Settings) -> ApiResult<Design> {
        let _place = self.room.acquire().await.map_err(ApiError::internal)?;
        let norms = self.norms.clone();
        tokio::task::spawn_blocking(move || structural::run(&g.intake, &g.plans, &s, &norms))
            .await
            .map_err(|e| {
                tracing::error!(error = %e, "the design broke off");
                ApiError::validation("This building could not be designed. Check that the walls of each floor form closed rooms, then try again.")
            })?
            .map_err(ApiError::validation)
    }

    /// Record in the audit log (owned by the projects service). A failure is
    /// logged and does not undo the change.
    async fn note(&self, u: &AuthUser, action: &str, id: Uuid, detail: Value) {
        let body = json!({ "actor": u.id, "action": action, "entity": "structure", "entity_id": id, "detail": detail });
        if let Err(e) = self.projects.post::<Value>("/internal/audit", &body).await {
            tracing::error!(error = %e.message, action, "audit entry was not recorded");
        }
    }
}

// ── reading ──

#[derive(Serialize, sqlx::FromRow)]
struct Line {
    revision: i32,
    note: String,
    ok: bool,
    steel_kg: f64,
    concrete_m3: f64,
    by_name: String,
    at: DateTime<Utc>,
    engineer: Option<String>,
    registration: Option<String>,
    remarks: String,
    approved_at: Option<DateTime<Utc>>,
}

const LINE: &str = "SELECT revision, note, ok, steel_kg, concrete_m3, by_name, at, engineer, registration, remarks, approved_at FROM str_designs WHERE project_id = $1 AND ($2::int IS NULL OR revision = $2) ORDER BY revision DESC";

/// Everything the page shows: settings, the latest design, what changed since,
/// and the older ones.
async fn page(s: &App, u: &AuthUser, id: Uuid) -> ApiResult<Json<Value>> {
    let (g, settings) = tokio::try_join!(s.ground(u, id), s.settings(id))?;
    let lines: Vec<Line> = sqlx::query_as(LINE).bind(id).bind(None::<i32>).fetch_all(&s.db).await.map_err(wrong)?;
    let latest: Option<(Value, Db<Marks>)> = sqlx::query_as("SELECT result, marks FROM str_designs WHERE project_id = $1 ORDER BY revision DESC LIMIT 1").bind(id).fetch_optional(&s.db).await.map_err(wrong)?;
    let now = marks::of(&g.intake, &g.plans, &settings);
    let changed = latest.as_ref().map(|(_, m)| marks::changed(m, &now)).unwrap_or_default();
    Ok(Json(json!({ "settings": settings, "design": latest.map(|l| l.0), "changed": changed, "revisions": lines, "may_change": u.require(Do::Projects).is_ok() })))
}

async fn read(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    page(&s, &u, id).await
}

async fn revision(State(s): State<App>, u: AuthUser, Path((id, n)): Path<(Uuid, i32)>) -> ApiResult<Json<Value>> {
    s.ground(&u, id).await?;
    let (result, settings): (Value, Value) = sqlx::query_as("SELECT result, settings FROM str_designs WHERE project_id = $1 AND revision = $2").bind(id).bind(n).fetch_one(&s.db).await.map_err(wrong)?;
    let line: Line = sqlx::query_as(LINE).bind(id).bind(n).fetch_one(&s.db).await.map_err(wrong)?;
    Ok(Json(json!({ "design": result, "settings": settings, "line": line })))
}

// ── changing ──

async fn keep(s: &App, u: &AuthUser, id: Uuid, b: &Settings) -> ApiResult<()> {
    sqlx::query("INSERT INTO str_settings (project_id, settings, by, by_name) VALUES ($1, $2, $3, $4) ON CONFLICT (project_id) DO UPDATE SET settings = $2, by = $3, by_name = $4, at = now()")
        .bind(id)
        .bind(Db(b))
        .bind(u.id)
        .bind(&u.name)
        .execute(&s.db)
        .await
        .map_err(wrong)?;
    Ok(())
}

async fn save(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Settings>) -> ApiResult<Json<Value>> {
    u.require(Do::Projects)?;
    rules::check(&b)?;
    s.ground(&u, id).await?;
    keep(&s, &u, id, &b).await?;
    page(&s, &u, id).await
}

/// Design with other settings and keep nothing: "what if".
async fn attempt(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Settings>) -> ApiResult<Json<Design>> {
    u.require(Do::Projects)?;
    rules::check(&b)?;
    let g = s.ground(&u, id).await?;
    Ok(Json(s.design(g, b).await?))
}

#[derive(Deserialize)]
struct Run {
    /// Left out: the saved ones.
    settings: Option<Settings>,
    #[serde(default)]
    note: String,
}

async fn run(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Run>) -> ApiResult<Json<Value>> {
    u.require(Do::Projects)?;
    let note = b.note.trim();
    if note.chars().count() > 200 {
        return Err(ApiError::validation("Keep the note below 200 letters"));
    }
    let settings = match b.settings {
        Some(v) => v,
        None => s.settings(id).await?,
    };
    rules::check(&settings)?;
    let g = s.ground(&u, id).await?;
    let now = marks::of(&g.intake, &g.plans, &settings);
    // nothing changed: the design we have is this one
    let last: Option<Db<Marks>> = sqlx::query_scalar("SELECT marks FROM str_designs WHERE project_id = $1 ORDER BY revision DESC LIMIT 1").bind(id).fetch_optional(&s.db).await.map_err(wrong)?;
    if last.is_some_and(|m| m.0 == now) {
        keep(&s, &u, id, &settings).await?;
        return page(&s, &u, id).await;
    }
    let d = s.design(g, settings.clone()).await?;
    let steel: f64 = d.steel.iter().map(|t| t.weight).sum();
    let concrete: f64 = d.volumes.iter().map(|v| v.concrete).sum();
    keep(&s, &u, id, &settings).await?;
    let mut tx = s.db.begin().await.map_err(wrong)?;
    // two runs at the same time get different numbers
    sqlx::query("SELECT 1 FROM str_settings WHERE project_id = $1 FOR UPDATE").bind(id).execute(&mut *tx).await.map_err(wrong)?;
    let n: i32 = sqlx::query_scalar(
        "INSERT INTO str_designs (id, project_id, revision, note, settings, marks, result, ok, steel_kg, concrete_m3, by, by_name)
         SELECT $1, $2, COALESCE(max(revision), 0) + 1, $3, $4, $5, $6, $7, $8, $9, $10, $11 FROM str_designs WHERE project_id = $2 RETURNING revision",
    )
    .bind(Uuid::new_v4())
    .bind(id)
    .bind(note)
    .bind(Db(&settings))
    .bind(Db(&now))
    .bind(Db(&d))
    .bind(d.ok)
    .bind(steel)
    .bind(concrete)
    .bind(u.id)
    .bind(&u.name)
    .fetch_one(&mut *tx)
    .await
    .map_err(wrong)?;
    tx.commit().await.map_err(wrong)?;
    s.note(&u, "design", id, json!({ "revision": n, "ok": d.ok })).await;
    page(&s, &u, id).await
}

#[derive(Deserialize)]
struct Approval {
    engineer: String,
    registration: String,
    #[serde(default)]
    remarks: String,
}

async fn approve(State(s): State<App>, u: AuthUser, Path((id, n)): Path<(Uuid, i32)>, Json(b): Json<Approval>) -> ApiResult<Json<Value>> {
    u.require(Do::Projects)?;
    let (who, number, remarks) = (b.engineer.trim(), b.registration.trim(), b.remarks.trim());
    if !(3..=120).contains(&who.chars().count()) || !(3..=80).contains(&number.chars().count()) || remarks.chars().count() > 1000 {
        return Err(ApiError::validation("Enter the engineer's full name and registration number"));
    }
    let (g, settings) = tokio::try_join!(s.ground(&u, id), s.settings(id))?;
    let (d, m, last): (Db<Design>, Db<Marks>, i32) =
        sqlx::query_as("SELECT result, marks, (SELECT max(revision) FROM str_designs WHERE project_id = $1) FROM str_designs WHERE project_id = $1 AND revision = $2").bind(id).bind(n).fetch_one(&s.db).await.map_err(wrong)?;
    if n != last {
        return Err(ApiError::validation("Only the latest design can be approved"));
    }
    if let Some(why) = rules::hindrance(&d, &marks::changed(&m, &marks::of(&g.intake, &g.plans, &settings)), &settings.confirmed) {
        return Err(ApiError::validation(why));
    }
    sqlx::query("UPDATE str_designs SET engineer = $3, registration = $4, remarks = $5, approved_by = $6, approved_at = now() WHERE project_id = $1 AND revision = $2")
        .bind(id)
        .bind(n)
        .bind(who)
        .bind(number)
        .bind(remarks)
        .bind(u.id)
        .execute(&s.db)
        .await
        .map_err(wrong)?;
    s.note(&u, "approve", id, json!({ "revision": n, "engineer": who, "registration": number })).await;
    page(&s, &u, id).await
}

async fn withdraw(State(s): State<App>, u: AuthUser, Path((id, n)): Path<(Uuid, i32)>) -> ApiResult<(StatusCode, Json<Value>)> {
    u.require(Do::Projects)?;
    let done = sqlx::query("UPDATE str_designs SET engineer = NULL, registration = NULL, remarks = '', approved_by = NULL, approved_at = NULL WHERE project_id = $1 AND revision = $2 AND approved_at IS NOT NULL").bind(id).bind(n).execute(&s.db).await.map_err(wrong)?;
    if done.rows_affected() == 0 {
        return Err(ApiError::not_found("approval"));
    }
    s.note(&u, "withdraw", id, json!({ "revision": n })).await;
    Ok((StatusCode::OK, page(&s, &u, id).await?))
}
