//! Permit service – the building permission of a project: the plot, the
//! drawing sets handed in, the papers, and what the office answered. Owns the
//! `per_` tables. The measuring and the rules are the `permit` crate.

mod files;
mod marks;
mod state;

use axum::extract::{Multipart, Path, State};
use axum::response::Response;
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use chrono::{DateTime, NaiveDate, Utc};
use files::{Upload, form};
use geometry::FloorPlan;
use intake::ProjectIntake;
use marks::Marks;
use permit::{Facts, Setup};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use service_kit::{ApiError, ApiResult, AuthUser, Do, Keys, ServiceClient, WithKeys, env_or};
use sqlx::types::Json as Db;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

#[derive(Clone)]
pub struct App {
    db: PgPool,
    keys: Keys,
    projects: ServiceClient,
    store: storage::LocalStore,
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
        db: database::connect("permit", 5).await?,
        projects: ServiceClient::new("projects", "PROJECTS_URL", "http://127.0.0.1:8102", &keys)?,
        store: storage::LocalStore::new(std::path::Path::new(&env_or("STORAGE_DIR", "./data/files")).join("permit"), files::FILE_MAX),
        keys,
    };
    let p = |p: &str| format!("/api/v1/permits/{{project}}{p}");
    let router = Router::new()
        .route(&p(""), get(read))
        .route(&p("/status"), get(status))
        .route(&p("/setup"), put(save))
        .route(&p("/try"), post(attempt))
        .route(&p("/sets"), post(keep_set))
        .route(&p("/sets/{n}"), get(set))
        .route(&p("/events"), post(add_event))
        .route(&p("/events/{id}"), delete(drop_event))
        .route(&p("/papers/{key}"), put(paper))
        .route(&p("/files/{id}"), get(file).delete(drop_file))
        .with_state(app);
    service_kit::serve("permit", "PERMIT_PORT", 8115, router).await
}

fn wrong(e: sqlx::Error) -> ApiError {
    match e {
        sqlx::Error::RowNotFound => ApiError::not_found("entry"),
        e => ApiError::internal(e),
    }
}

// ── what the drawings are made from ──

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

    async fn setup(&self, id: Uuid) -> ApiResult<Setup> {
        let s: Option<Db<Setup>> = sqlx::query_scalar("SELECT setup FROM per_setup WHERE project_id = $1").bind(id).fetch_optional(&self.db).await.map_err(wrong)?;
        Ok(s.map(|s| s.0).unwrap_or_default())
    }

    async fn note(&self, u: &AuthUser, action: &str, id: Uuid, detail: Value) {
        let body = json!({ "actor": u.id, "action": action, "entity": "permit", "entity_id": id, "detail": detail });
        if let Err(e) = self.projects.post::<Value>("/internal/audit", &body).await {
            tracing::error!(error = %e.message, action, "audit entry was not recorded");
        }
    }

    async fn steps(&self, id: Uuid) -> ApiResult<Vec<Event>> {
        sqlx::query_as("SELECT id, kind, revision, on_date, number, office, text, valid_until, by_name, at FROM per_events WHERE project_id = $1 ORDER BY on_date, at").bind(id).fetch_all(&self.db).await.map_err(wrong)
    }
}

async fn measure(g: Ground, s: Setup) -> ApiResult<(Result<Facts, String>, Marks)> {
    tokio::task::spawn_blocking(move || (permit::facts(&g.intake, &g.plans, &s), marks::of(&g.intake, &g.plans, &s))).await.map_err(|e| {
        tracing::error!(error = %e, "the drawings broke off");
        ApiError::validation("These plans could not be measured. Check that the walls of each floor form closed rooms, then try again.")
    })
}

// ── reading ──

#[derive(Serialize, sqlx::FromRow)]
struct Event {
    id: Uuid,
    kind: String,
    revision: Option<i32>,
    on_date: NaiveDate,
    number: String,
    office: String,
    text: String,
    valid_until: Option<NaiveDate>,
    by_name: String,
    at: DateTime<Utc>,
}

#[derive(Serialize, sqlx::FromRow)]
struct SetLine {
    revision: i32,
    note: String,
    against: i32,
    by_name: String,
    at: DateTime<Utc>,
}

#[derive(Serialize, sqlx::FromRow)]
struct Paper {
    paper: String,
    state: String,
    note: String,
    by_name: String,
    at: DateTime<Utc>,
}

#[derive(Serialize, sqlx::FromRow)]
struct FileLine {
    id: Uuid,
    event_id: Option<Uuid>,
    paper: Option<String>,
    name: String,
    size: i64,
    by_name: String,
    at: DateTime<Utc>,
}

fn state_of(events: &[Event]) -> state::State {
    let steps: Vec<_> = events.iter().map(|e| state::Step { kind: &e.kind, on: e.on_date, number: &e.number, valid_until: e.valid_until, revision: e.revision }).collect();
    state::of(&steps, Utc::now().date_naive())
}

async fn marks_of(s: &App, id: Uuid, n: Option<i32>) -> ApiResult<Option<Marks>> {
    let m: Option<Db<Marks>> = sqlx::query_scalar("SELECT marks FROM per_sets WHERE project_id = $1 AND ($2::int IS NULL OR revision = $2) ORDER BY revision DESC LIMIT 1").bind(id).bind(n).fetch_optional(&s.db).await.map_err(wrong)?;
    Ok(m.map(|m| m.0))
}

/// Everything the page shows.
async fn page(s: &App, u: &AuthUser, id: Uuid) -> ApiResult<Json<Value>> {
    let (g, setup) = tokio::try_join!(s.ground(u, id), s.setup(id))?;
    let events = s.steps(id).await?;
    let sets: Vec<SetLine> = sqlx::query_as("SELECT revision, note, against, by_name, at FROM per_sets WHERE project_id = $1 ORDER BY revision DESC").bind(id).fetch_all(&s.db).await.map_err(wrong)?;
    let papers: Vec<Paper> = sqlx::query_as("SELECT paper, state, note, by_name, at FROM per_papers WHERE project_id = $1").bind(id).fetch_all(&s.db).await.map_err(wrong)?;
    let files: Vec<FileLine> = sqlx::query_as("SELECT id, event_id, paper, name, size, by_name, at FROM per_files WHERE project_id = $1 ORDER BY at").bind(id).fetch_all(&s.db).await.map_err(wrong)?;
    let state = state_of(&events);
    let last = marks_of(s, id, None).await?;
    let approved = match state.revision {
        Some(n) => marks_of(s, id, Some(n)).await?,
        None => None,
    };
    let (facts, now) = measure(g, setup.clone()).await?;
    let changed = last.map(|m| marks::changed(&m, &now)).unwrap_or_default();
    let differs = approved.map(|m| marks::built(&marks::changed(&m, &now))).unwrap_or_default();
    let (facts, problem) = match facts {
        Ok(f) => (Some(f), None),
        Err(e) => (None, Some(e)),
    };
    Ok(Json(json!({
        "setup": setup, "facts": facts, "problem": problem, "sets": sets, "changed": changed, "events": events, "papers": papers, "files": files,
        "state": state, "may_build": state::may_build(&state, Utc::now().date_naive()), "differs": differs, "may_change": u.require(Do::Projects).is_ok(),
    })))
}

async fn read(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    page(&s, &u, id).await
}

/// The short answer for other pages: may building start?
async fn status(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (g, setup) = tokio::try_join!(s.ground(&u, id), s.setup(id))?;
    let state = state_of(&s.steps(id).await?);
    let mut differs = Vec::new();
    if let Some(n) = state.revision
        && let Some(m) = marks_of(&s, id, Some(n)).await?
    {
        differs = marks::built(&marks::changed(&m, &marks::of(&g.intake, &g.plans, &setup)));
    }
    Ok(Json(json!({ "may_build": state::may_build(&state, Utc::now().date_naive()), "state": state, "differs": differs })))
}

async fn set(State(s): State<App>, u: AuthUser, Path((id, n)): Path<(Uuid, i32)>) -> ApiResult<Json<Value>> {
    s.ground(&u, id).await?;
    let (facts, setup): (Value, Value) = sqlx::query_as("SELECT facts, setup FROM per_sets WHERE project_id = $1 AND revision = $2").bind(id).bind(n).fetch_one(&s.db).await.map_err(wrong)?;
    let line: SetLine = sqlx::query_as("SELECT revision, note, against, by_name, at FROM per_sets WHERE project_id = $1 AND revision = $2").bind(id).bind(n).fetch_one(&s.db).await.map_err(wrong)?;
    Ok(Json(json!({ "facts": facts, "setup": setup, "line": line })))
}

// ── changing ──

fn check(b: &Setup) -> ApiResult<()> {
    permit::wrong(b).map_or(Ok(()), |w| Err(ApiError::validation(w)))
}

async fn keep(db: &mut PgConnection, u: &AuthUser, id: Uuid, b: &Setup) -> ApiResult<()> {
    sqlx::query("INSERT INTO per_setup (project_id, setup, by, by_name) VALUES ($1, $2, $3, $4) ON CONFLICT (project_id) DO UPDATE SET setup = $2, by = $3, by_name = $4, at = now()").bind(id).bind(Db(b)).bind(u.id).bind(&u.name).execute(db).await.map_err(wrong)?;
    Ok(())
}

async fn save(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Setup>) -> ApiResult<Json<Value>> {
    u.require(Do::Projects)?;
    check(&b)?;
    s.ground(&u, id).await?;
    let mut db = s.db.acquire().await.map_err(wrong)?;
    keep(&mut db, &u, id, &b).await?;
    drop(db);
    page(&s, &u, id).await
}

/// Measure with another setup and keep nothing: used while something is dragged.
async fn attempt(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Setup>) -> ApiResult<Json<Facts>> {
    check(&b)?;
    let g = s.ground(&u, id).await?;
    Ok(Json(measure(g, b).await?.0.map_err(ApiError::validation)?))
}

#[derive(Deserialize)]
struct Keep {
    #[serde(default)]
    note: String,
}

/// Freeze the drawings as they are, to hand them in.
async fn keep_set(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, Json(b): Json<Keep>) -> ApiResult<Json<Value>> {
    u.require(Do::Projects)?;
    let note = b.note.trim();
    if note.chars().count() > 200 {
        return Err(ApiError::validation("Keep the note below 200 letters"));
    }
    let (g, setup) = tokio::try_join!(s.ground(&u, id), s.setup(id))?;
    let (facts, now) = measure(g, setup.clone()).await?;
    let facts = facts.map_err(ApiError::validation)?;
    if !facts.plot.given {
        return Err(ApiError::validation("Enter the plot first. The drawings need its real size."));
    }
    if marks_of(&s, id, None).await?.is_some_and(|m| m == now) {
        return Err(ApiError::validation("Nothing changed since the last drawing set. Use that one."));
    }
    let against = facts.checks.iter().filter(|c| c.status == permit::Status::Fail && c.settled.is_none()).count() as i32;
    let mut tx = s.db.begin().await.map_err(wrong)?;
    keep(&mut tx, &u, id, &setup).await?;
    let n: i32 = sqlx::query_scalar(
        "INSERT INTO per_sets (id, project_id, revision, note, setup, marks, facts, against, by, by_name)
         SELECT $1, $2, COALESCE(max(revision), 0) + 1, $3, $4, $5, $6, $7, $8, $9 FROM per_sets WHERE project_id = $2 RETURNING revision",
    )
    .bind(Uuid::new_v4())
    .bind(id)
    .bind(note)
    .bind(Db(&setup))
    .bind(Db(&now))
    .bind(Db(&facts))
    .bind(against)
    .bind(u.id)
    .bind(&u.name)
    .fetch_one(&mut *tx)
    .await
    .map_err(wrong)?;
    tx.commit().await.map_err(wrong)?;
    s.note(&u, "keep_set", id, json!({ "revision": n, "against": against })).await;
    page(&s, &u, id).await
}

#[derive(Deserialize)]
struct NewEvent {
    kind: String,
    on: NaiveDate,
    revision: Option<i32>,
    #[serde(default)]
    number: String,
    #[serde(default)]
    office: String,
    #[serde(default)]
    text: String,
    valid_until: Option<NaiveDate>,
}

async fn add_event(State(s): State<App>, u: AuthUser, Path(id): Path<Uuid>, m: Multipart) -> ApiResult<Json<Value>> {
    u.require(Do::Projects)?;
    let (b, files): (NewEvent, _) = form(m).await?;
    const KINDS: [&str; 9] = ["submitted", "query", "replied", "approved", "rejected", "started", "plinth", "completed", "occupancy"];
    if !KINDS.contains(&b.kind.as_str()) {
        return Err(ApiError::validation("Choose what happened"));
    }
    let long = |t: &str, n: usize| t.chars().count() > n;
    if long(&b.number, 80) || long(&b.office, 160) || long(&b.text, 4000) {
        return Err(ApiError::validation("One of the texts is too long"));
    }
    if b.on > Utc::now().date_naive() + chrono::Days::new(1) {
        return Err(ApiError::validation("The date lies in the future"));
    }
    s.ground(&u, id).await?;
    let before = state_of(&s.steps(id).await?);
    match b.kind.as_str() {
        "submitted" | "approved" if b.revision.is_none() => return Err(ApiError::validation("Say which drawing set it was")),
        "approved" if b.number.trim().is_empty() => return Err(ApiError::validation("Enter the number of the permit")),
        "approved" if b.valid_until.is_some_and(|d| d <= b.on) => return Err(ApiError::validation("The permit must be valid until after its date")),
        "query" | "replied" | "rejected" if before.now == "draft" => return Err(ApiError::validation("Record first that the drawings were handed in")),
        "started" | "plinth" | "completed" | "occupancy" if before.revision.is_none() => return Err(ApiError::validation("Record the approval first")),
        "query" if b.text.trim().is_empty() => return Err(ApiError::validation("Write down what the office asks for")),
        _ => {}
    }
    if let Some(n) = b.revision {
        let there: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM per_sets WHERE project_id = $1 AND revision = $2)").bind(id).bind(n).fetch_one(&s.db).await.map_err(wrong)?;
        if !there {
            return Err(ApiError::not_found("drawing set"));
        }
    }
    let new = Uuid::new_v4();
    let mut tx = s.db.begin().await.map_err(wrong)?;
    sqlx::query("INSERT INTO per_events (id, project_id, kind, revision, on_date, number, office, text, valid_until, by, by_name) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)")
        .bind(new)
        .bind(id)
        .bind(&b.kind)
        .bind(b.revision)
        .bind(b.on)
        .bind(b.number.trim())
        .bind(b.office.trim())
        .bind(b.text.trim())
        .bind(b.valid_until.filter(|_| b.kind == "approved"))
        .bind(u.id)
        .bind(&u.name)
        .execute(&mut *tx)
        .await
        .map_err(wrong)?;
    let done = store(&s, &mut tx, &u, id, Some(new), None, files).await?;
    if let Err(e) = tx.commit().await {
        clear(&s, &done).await;
        return Err(wrong(e));
    }
    s.note(&u, "permit_step", id, json!({ "kind": b.kind, "on": b.on, "number": b.number.trim() })).await;
    page(&s, &u, id).await
}

/// Puts files on disk and in the list. On an error nothing stays behind.
async fn store(s: &App, db: &mut PgConnection, u: &AuthUser, id: Uuid, event: Option<Uuid>, paper: Option<&str>, files: Vec<Upload>) -> ApiResult<Vec<String>> {
    let mut paths = Vec::new();
    for f in files {
        let ext = f.name.rsplit_once('.').map(|x| x.1).unwrap_or_default();
        let r: ApiResult<()> = async {
            let kept = s.store.put(&f.bytes, ext).await.map_err(ApiError::internal)?;
            paths.push(kept.relative_path.clone());
            sqlx::query("INSERT INTO per_files (id, project_id, event_id, paper, name, type, size, path, by_name) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)")
                .bind(kept.id)
                .bind(id)
                .bind(event)
                .bind(paper)
                .bind(&f.name)
                .bind(f.kind)
                .bind(f.bytes.len() as i64)
                .bind(&kept.relative_path)
                .bind(&u.name)
                .execute(&mut *db)
                .await
                .map_err(wrong)?;
            Ok(())
        }
        .await;
        if let Err(e) = r {
            clear(s, &paths).await;
            return Err(e);
        }
    }
    Ok(paths)
}

async fn clear(s: &App, paths: &[String]) {
    for p in paths {
        if let Err(e) = s.store.remove(p).await {
            tracing::error!(error = %e, "a file of a permit was left behind");
        }
    }
}

/// Only the last entry, to put a mistake right.
async fn drop_event(State(s): State<App>, u: AuthUser, Path((id, event)): Path<(Uuid, Uuid)>) -> ApiResult<Json<Value>> {
    u.require(Do::Projects)?;
    s.ground(&u, id).await?;
    let last: Uuid = sqlx::query_scalar("SELECT id FROM per_events WHERE project_id = $1 ORDER BY on_date DESC, at DESC LIMIT 1").bind(id).fetch_one(&s.db).await.map_err(wrong)?;
    if last != event {
        return Err(ApiError::validation("Only the latest entry can be taken back"));
    }
    let paths: Vec<String> = sqlx::query_scalar("SELECT path FROM per_files WHERE event_id = $1").bind(event).fetch_all(&s.db).await.map_err(wrong)?;
    let kind: String = sqlx::query_scalar("DELETE FROM per_events WHERE id = $1 AND project_id = $2 RETURNING kind").bind(event).bind(id).fetch_one(&s.db).await.map_err(wrong)?;
    clear(&s, &paths).await;
    s.note(&u, "permit_step_removed", id, json!({ "kind": kind })).await;
    page(&s, &u, id).await
}

#[derive(Deserialize)]
struct PaperChange {
    state: String,
    #[serde(default)]
    note: String,
}

async fn paper(State(s): State<App>, u: AuthUser, Path((id, key)): Path<(Uuid, String)>, m: Multipart) -> ApiResult<Json<Value>> {
    u.require(Do::Projects)?;
    let (b, files): (PaperChange, _) = form(m).await?;
    if key.len() > 40 || !key.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_') {
        return Err(ApiError::bad_request("unknown paper"));
    }
    if !["todo", "ready", "not_needed"].contains(&b.state.as_str()) || b.note.chars().count() > 400 {
        return Err(ApiError::validation("Keep the remark below 400 letters"));
    }
    s.ground(&u, id).await?;
    let mut tx = s.db.begin().await.map_err(wrong)?;
    sqlx::query("INSERT INTO per_papers (project_id, paper, state, note, by_name) VALUES ($1, $2, $3, $4, $5) ON CONFLICT (project_id, paper) DO UPDATE SET state = $3, note = $4, by_name = $5, at = now()").bind(id).bind(&key).bind(&b.state).bind(b.note.trim()).bind(&u.name).execute(&mut *tx).await.map_err(wrong)?;
    let done = store(&s, &mut tx, &u, id, None, Some(&key), files).await?;
    if let Err(e) = tx.commit().await {
        clear(&s, &done).await;
        return Err(wrong(e));
    }
    page(&s, &u, id).await
}

async fn file(State(s): State<App>, u: AuthUser, Path((id, file)): Path<(Uuid, Uuid)>) -> ApiResult<Response> {
    s.ground(&u, id).await?;
    let f: (String, String, String) = sqlx::query_as("SELECT name, type, path FROM per_files WHERE id = $1 AND project_id = $2").bind(file).bind(id).fetch_one(&s.db).await.map_err(wrong)?;
    files::send(&s.store, f).await
}

async fn drop_file(State(s): State<App>, u: AuthUser, Path((id, file)): Path<(Uuid, Uuid)>) -> ApiResult<Json<Value>> {
    u.require(Do::Projects)?;
    s.ground(&u, id).await?;
    let path: String = sqlx::query_scalar("DELETE FROM per_files WHERE id = $1 AND project_id = $2 RETURNING path").bind(file).bind(id).fetch_one(&s.db).await.map_err(wrong)?;
    clear(&s, &[path]).await;
    page(&s, &u, id).await
}
