//! Projects service – projects, floor plans, uploaded-file records, estimate
//! revisions and the audit log (PostgreSQL repositories).

use chrono::{DateTime, Utc};
use geometry::FloorPlan;
use intake::ProjectIntake;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};
use uuid::Uuid;

#[derive(Debug, thiserror::Error)]
pub enum RepoError {
    #[error("not found")]
    NotFound,
    #[error("{0}")]
    Invalid(String),
    /// Someone else saved this after the caller loaded it.
    #[error("changed by someone else")]
    Changed,
    #[error(transparent)]
    Db(#[from] sqlx::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, RepoError>;

pub const STATUSES: [&str; 4] = ["draft", "in_review", "approved", "archived"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EstimateSummary {
    pub id: Uuid,
    pub project_id: Uuid,
    pub revision: i32,
    pub label: Option<String>,
    pub created_at: DateTime<Utc>,
    pub grand_total: Decimal,
    pub cost_per_sqft: Option<String>,
    pub built_up_area_sqft: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Project {
    pub id: Uuid,
    pub name: String,
    pub client_name: Option<String>,
    pub status: String,
    pub intake: ProjectIntake,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub latest_estimate: Option<EstimateSummary>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectSummary {
    pub id: Uuid,
    pub name: String,
    pub client_name: Option<String>,
    pub status: String,
    pub city: String,
    pub state_code: String,
    pub subtype: serde_json::Value,
    pub floors: u32,
    pub updated_at: DateTime<Utc>,
    pub latest_total: Option<Decimal>,
    pub latest_estimate_at: Option<DateTime<Utc>>,
    pub latest_cost_per_sqft: Option<String>,
    pub latest_built_up_area_sqft: Option<f64>,
}

const SUMMARY_COLS: &str = "e.id, e.project_id, e.revision, e.label, e.created_at, e.grand_total,
     e.result->'summary'->>'cost_per_sqft' AS cost_per_sqft,
     (e.result->'summary'->>'built_up_area_sqft')::float8 AS built_up_area_sqft";

fn row_summary(r: &sqlx::postgres::PgRow) -> Result<EstimateSummary> {
    Ok(EstimateSummary {
        id: r.try_get("id")?,
        project_id: r.try_get("project_id")?,
        revision: r.try_get("revision")?,
        label: r.try_get("label")?,
        created_at: r.try_get("created_at")?,
        grand_total: r.try_get("grand_total")?,
        cost_per_sqft: r.try_get("cost_per_sqft")?,
        built_up_area_sqft: r.try_get("built_up_area_sqft")?,
    })
}

async fn latest_summary(db: &PgPool, project_id: Uuid) -> Result<Option<EstimateSummary>> {
    let row = sqlx::query(sqlx::AssertSqlSafe(format!("SELECT {SUMMARY_COLS} FROM estimates e WHERE e.project_id = $1 ORDER BY e.revision DESC LIMIT 1")))
        .bind(project_id)
        .fetch_optional(db)
        .await?;
    row.as_ref().map(row_summary).transpose()
}

async fn row_project(db: &PgPool, r: &sqlx::postgres::PgRow) -> Result<Project> {
    let id: Uuid = r.try_get("id")?;
    let intake: serde_json::Value = r.try_get("intake")?;
    Ok(Project {
        id,
        name: r.try_get("name")?,
        client_name: r.try_get("client_name")?,
        status: r.try_get("status")?,
        intake: serde_json::from_value(intake)?,
        created_by: r.try_get("created_by")?,
        created_at: r.try_get("created_at")?,
        updated_at: r.try_get("updated_at")?,
        latest_estimate: latest_summary(db, id).await?,
    })
}

// ───────────────────────────── projects ─────────────────────────────

pub async fn create(db: &PgPool, name: &str, client: Option<&str>, intake: &ProjectIntake, by: Uuid) -> Result<Project> {
    if name.trim().is_empty() {
        return Err(RepoError::Invalid("project name is required".into()));
    }
    let row = sqlx::query("INSERT INTO projects (id, name, client_name, intake, created_by) VALUES ($1,$2,$3,$4,$5) RETURNING *")
        .bind(Uuid::new_v4())
        .bind(name.trim())
        .bind(client.map(str::trim).filter(|s| !s.is_empty()))
        .bind(serde_json::to_value(intake)?)
        .bind(by)
        .fetch_one(db)
        .await?;
    row_project(db, &row).await
}

pub async fn get(db: &PgPool, id: Uuid) -> Result<Project> {
    let row = sqlx::query("SELECT * FROM projects WHERE id = $1").bind(id).fetch_optional(db).await?.ok_or(RepoError::NotFound)?;
    row_project(db, &row).await
}

pub async fn list(db: &PgPool) -> Result<Vec<ProjectSummary>> {
    let rows = sqlx::query(
        "SELECT p.*, le.grand_total AS latest_total, le.created_at AS latest_at, le.cps, le.bua
         FROM projects p
         LEFT JOIN LATERAL (SELECT grand_total, created_at,
                 result->'summary'->>'cost_per_sqft' AS cps,
                 (result->'summary'->>'built_up_area_sqft')::float8 AS bua
                 FROM estimates e WHERE e.project_id = p.id ORDER BY revision DESC LIMIT 1) le ON TRUE
         ORDER BY p.updated_at DESC",
    )
    .fetch_all(db)
    .await?;
    rows.iter()
        .map(|r| {
            let intake: ProjectIntake = serde_json::from_value(r.try_get::<serde_json::Value, _>("intake")?)?;
            Ok(ProjectSummary {
                id: r.try_get("id")?,
                name: r.try_get("name")?,
                client_name: r.try_get("client_name")?,
                status: r.try_get("status")?,
                city: intake.location.city.clone(),
                state_code: intake.location.state_code.clone(),
                subtype: serde_json::to_value(intake.property.subtype)?,
                floors: intake.building.floors_above_ground,
                updated_at: r.try_get("updated_at")?,
                latest_total: r.try_get("latest_total")?,
                latest_estimate_at: r.try_get("latest_at")?,
                latest_cost_per_sqft: r.try_get("cps")?,
                latest_built_up_area_sqft: r.try_get("bua")?,
            })
        })
        .collect()
}

/// Name, client and status. `updated_at` stays: it says when the building last
/// changed, and a BOQ older than it is shown as out of date.
pub async fn update(db: &PgPool, id: Uuid, name: Option<&str>, client: Option<Option<&str>>, status: Option<&str>) -> Result<Project> {
    if let Some(s) = status {
        if !STATUSES.contains(&s) {
            return Err(RepoError::Invalid(format!("status must be one of {STATUSES:?}")));
        }
    }
    if name.is_some_and(|n| n.trim().is_empty()) {
        return Err(RepoError::Invalid("project name is required".into()));
    }
    let res = sqlx::query(
        "UPDATE projects SET
            name = COALESCE($2, name),
            client_name = CASE WHEN $3 THEN $4 ELSE client_name END,
            status = COALESCE($5, status)
         WHERE id = $1",
    )
    .bind(id)
    .bind(name.map(str::trim))
    .bind(client.is_some())
    .bind(client.flatten())
    .bind(status)
    .execute(db)
    .await?;
    if res.rows_affected() == 0 {
        return Err(RepoError::NotFound);
    }
    get(db, id).await
}

/// Deletes the project and returns the stored files that went with it, so the
/// caller can remove them from disk.
pub async fn delete(db: &PgPool, id: Uuid) -> Result<Vec<String>> {
    let files: Vec<String> = sqlx::query_scalar("SELECT storage_path FROM files WHERE project_id = $1").bind(id).fetch_all(db).await?;
    let res = sqlx::query("DELETE FROM projects WHERE id = $1").bind(id).execute(db).await?;
    if res.rows_affected() == 0 { Err(RepoError::NotFound) } else { Ok(files) }
}

pub async fn set_intake(db: &PgPool, id: Uuid, intake: &ProjectIntake) -> Result<Project> {
    let data = serde_json::to_value(intake)?;
    let old: Option<serde_json::Value> = sqlx::query_scalar("SELECT intake FROM projects WHERE id = $1").bind(id).fetch_optional(db).await?.ok_or(RepoError::NotFound)?;
    // Saving the same answers again is not a change (a BOQ stays up to date).
    let changed = !old.is_some_and(|o| same::<ProjectIntake>(o, &data));
    let res = sqlx::query("UPDATE projects SET intake = $2, updated_at = CASE WHEN $3 THEN now() ELSE updated_at END WHERE id = $1")
        .bind(id)
        .bind(data)
        .bind(changed)
        .execute(db)
        .await?;
    if res.rows_affected() == 0 {
        return Err(RepoError::NotFound);
    }
    get(db, id).await
}

/// Compares what is stored with what is being saved. Older records lack fields
/// added since, so the stored one is read and written the same way first.
fn same<T: serde::de::DeserializeOwned + Serialize>(stored: serde_json::Value, new: &serde_json::Value) -> bool {
    serde_json::from_value::<T>(stored).and_then(serde_json::to_value).is_ok_and(|s| s == *new)
}

async fn touch(db: &PgPool, id: Uuid) -> Result<()> {
    sqlx::query("UPDATE projects SET updated_at = now() WHERE id = $1").bind(id).execute(db).await?;
    Ok(())
}

pub async fn exists(db: &PgPool, id: Uuid) -> Result<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM projects WHERE id = $1)").bind(id).fetch_one(db).await?)
}

// ─────────────────────────────── plans ──────────────────────────────

/// A plan with the version it was read at. Send the version back when saving
/// so that work saved by someone else in the meantime is not overwritten.
#[derive(Debug, Clone, Serialize)]
pub struct PlanDoc {
    #[serde(flatten)]
    pub plan: FloorPlan,
    pub version: String,
}

/// Microseconds, the precision Postgres keeps.
fn version(at: DateTime<Utc>) -> String {
    at.timestamp_micros().to_string()
}

pub async fn plans(db: &PgPool, project_id: Uuid) -> Result<Vec<FloorPlan>> {
    Ok(plan_docs(db, project_id).await?.into_iter().map(|d| d.plan).collect())
}

pub async fn plan_docs(db: &PgPool, project_id: Uuid) -> Result<Vec<PlanDoc>> {
    let rows = sqlx::query("SELECT id, data, updated_at FROM plans WHERE project_id = $1 ORDER BY position, created_at").bind(project_id).fetch_all(db).await?;
    rows.iter()
        .map(|r| {
            let mut plan: FloorPlan = serde_json::from_value(r.try_get("data")?)?;
            plan.id = r.try_get::<Uuid, _>("id")?.to_string();
            Ok(PlanDoc { plan, version: version(r.try_get("updated_at")?) })
        })
        .collect()
}

pub async fn add_plan(db: &PgPool, project_id: Uuid, mut plan: FloorPlan) -> Result<PlanDoc> {
    let id = Uuid::new_v4();
    plan.id = id.to_string();
    if plan.name.trim().is_empty() {
        plan.name = "Floor plan".into();
    }
    plan.levels = plan.levels.max(1);
    let pos: i32 = sqlx::query_scalar("SELECT COALESCE(MAX(position), -1) + 1 FROM plans WHERE project_id = $1").bind(project_id).fetch_one(db).await?;
    let at: DateTime<Utc> = sqlx::query_scalar("INSERT INTO plans (id, project_id, position, data) VALUES ($1,$2,$3,$4) RETURNING updated_at")
        .bind(id)
        .bind(project_id)
        .bind(pos)
        .bind(serde_json::to_value(&plan)?)
        .fetch_one(db)
        .await?;
    touch(db, project_id).await?;
    Ok(PlanDoc { plan, version: version(at) })
}

/// `base` is the version the caller started from; without it the plan is
/// replaced whatever it holds now.
pub async fn update_plan(db: &PgPool, project_id: Uuid, plan_id: Uuid, mut plan: FloorPlan, base: Option<&str>) -> Result<PlanDoc> {
    plan.id = plan_id.to_string();
    plan.levels = plan.levels.max(1);
    let data = serde_json::to_value(&plan)?;
    let mut tx = db.begin().await?;
    let row = sqlx::query("SELECT data, updated_at FROM plans WHERE id = $1 AND project_id = $2 FOR UPDATE")
        .bind(plan_id)
        .bind(project_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(RepoError::NotFound)?;
    let at: DateTime<Utc> = row.try_get("updated_at")?;
    if same::<FloorPlan>(row.try_get("data")?, &data) {
        return Ok(PlanDoc { plan, version: version(at) }); // nothing to save
    }
    if base.is_some_and(|b| b != version(at)) {
        return Err(RepoError::Changed);
    }
    let at: DateTime<Utc> = sqlx::query_scalar("UPDATE plans SET data = $2, updated_at = clock_timestamp() WHERE id = $1 RETURNING updated_at")
        .bind(plan_id)
        .bind(&data)
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query("UPDATE projects SET updated_at = now() WHERE id = $1").bind(project_id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(PlanDoc { plan, version: version(at) })
}

pub async fn delete_plan(db: &PgPool, project_id: Uuid, plan_id: Uuid) -> Result<()> {
    let res = sqlx::query("DELETE FROM plans WHERE id = $1 AND project_id = $2").bind(plan_id).bind(project_id).execute(db).await?;
    if res.rows_affected() == 0 {
        return Err(RepoError::NotFound);
    }
    touch(db, project_id).await
}

pub async fn reorder_plans(db: &PgPool, project_id: Uuid, ids: &[Uuid]) -> Result<Vec<PlanDoc>> {
    let mut tx = db.begin().await?;
    for (i, id) in ids.iter().enumerate() {
        sqlx::query("UPDATE plans SET position = $3 WHERE id = $1 AND project_id = $2").bind(id).bind(project_id).bind(i as i32).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    touch(db, project_id).await?;
    plan_docs(db, project_id).await
}

// ─────────────────────────────── files ──────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct FileRecord {
    pub id: Uuid,
    pub project_id: Option<Uuid>,
    pub kind: String,
    pub file_name: String,
    pub content_type: String,
    pub size_bytes: i64,
    pub sha256: String,
    pub storage_path: String,
}

#[allow(clippy::too_many_arguments)]
pub async fn add_file(db: &PgPool, id: Uuid, project_id: Uuid, kind: &str, file_name: &str, content_type: &str, size: i64, sha256: &str, path: &str, by: Uuid) -> Result<()> {
    sqlx::query("INSERT INTO files (id, project_id, kind, file_name, content_type, size_bytes, sha256, storage_path, uploaded_by) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)")
        .bind(id)
        .bind(project_id)
        .bind(kind)
        .bind(file_name)
        .bind(content_type)
        .bind(size)
        .bind(sha256)
        .bind(path)
        .bind(by)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn get_file(db: &PgPool, id: Uuid) -> Result<FileRecord> {
    let r = sqlx::query("SELECT * FROM files WHERE id = $1").bind(id).fetch_optional(db).await?.ok_or(RepoError::NotFound)?;
    Ok(FileRecord {
        id: r.try_get("id")?,
        project_id: r.try_get("project_id")?,
        kind: r.try_get("kind")?,
        file_name: r.try_get("file_name")?,
        content_type: r.try_get("content_type")?,
        size_bytes: r.try_get("size_bytes")?,
        sha256: r.try_get("sha256")?,
        storage_path: r.try_get("storage_path")?,
    })
}

/// Forget a file; returns where it is stored.
pub async fn remove_file(db: &PgPool, id: Uuid) -> Result<String> {
    sqlx::query_scalar("DELETE FROM files WHERE id = $1 RETURNING storage_path").bind(id).fetch_optional(db).await?.ok_or(RepoError::NotFound)
}

// ───────────────────────────── estimates ────────────────────────────

/// Store an estimate as the next revision of the project.
pub async fn add_estimate(
    db: &PgPool,
    project_id: Uuid,
    label: Option<&str>,
    basis: &serde_json::Value,
    result: &serde_json::Value,
    grand_total: Decimal,
    bua_m2: f64,
    by: Uuid,
) -> Result<EstimateSummary> {
    let mut tx = db.begin().await?;
    // Serialise revision numbering per project.
    sqlx::query("SELECT id FROM projects WHERE id = $1 FOR UPDATE").bind(project_id).execute(&mut *tx).await?;
    let rev: i32 = sqlx::query_scalar("SELECT COALESCE(MAX(revision), 0) + 1 FROM estimates WHERE project_id = $1").bind(project_id).fetch_one(&mut *tx).await?;
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO estimates (id, project_id, revision, label, basis, result, grand_total, built_up_area_m2, created_by) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)")
        .bind(id)
        .bind(project_id)
        .bind(rev)
        .bind(label.map(str::trim).filter(|s| !s.is_empty()))
        .bind(basis)
        .bind(result)
        .bind(grand_total)
        .bind(Decimal::try_from(bua_m2).unwrap_or_default().round_dp(3))
        .bind(by)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE projects SET updated_at = now() WHERE id = $1").bind(project_id).execute(&mut *tx).await?;
    tx.commit().await?;
    let row = sqlx::query(sqlx::AssertSqlSafe(format!("SELECT {SUMMARY_COLS} FROM estimates e WHERE e.id = $1"))).bind(id).fetch_one(db).await?;
    row_summary(&row)
}

pub async fn estimates(db: &PgPool, project_id: Uuid) -> Result<Vec<EstimateSummary>> {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!("SELECT {SUMMARY_COLS} FROM estimates e WHERE e.project_id = $1 ORDER BY e.revision DESC"))).bind(project_id).fetch_all(db).await?;
    rows.iter().map(row_summary).collect()
}

/// Returns the summary, the stored result JSON and the stored intake (basis).
pub async fn estimate(db: &PgPool, id: Uuid) -> Result<(EstimateSummary, serde_json::Value, serde_json::Value)> {
    let row = sqlx::query(sqlx::AssertSqlSafe(format!("SELECT {SUMMARY_COLS}, e.result, e.basis FROM estimates e WHERE e.id = $1")))
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or(RepoError::NotFound)?;
    Ok((row_summary(&row)?, row.try_get("result")?, row.try_get("basis")?))
}

// ───────────────────────────── finished house ───────────────────────

/// Real figures of the finished house: group (`cement`, `steel`, …) → amount.
pub type Finished = std::collections::BTreeMap<String, f64>;

pub const FINISHED: [&str; 11] = ["cement", "steel", "sand", "aggregate", "bricks", "blocks", "tiles", "paint", "materials", "labour", "total"];

pub async fn finished(db: &PgPool, project_id: Uuid) -> Result<Finished> {
    let v: Option<serde_json::Value> = sqlx::query_scalar("SELECT data FROM finished_figures WHERE project_id = $1").bind(project_id).fetch_optional(db).await?;
    Ok(v.map(serde_json::from_value).transpose()?.unwrap_or_default())
}

/// Replaces what was kept; nothing given removes it.
pub async fn keep_finished(db: &PgPool, project_id: Uuid, data: &Finished, by: Uuid) -> Result<()> {
    for (k, v) in data {
        if !FINISHED.contains(&k.as_str()) {
            return Err(RepoError::Invalid(format!("'{k}' cannot be compared")));
        }
        if !v.is_finite() || *v <= 0.0 || *v > 1e12 {
            return Err(RepoError::Invalid(format!("give a number above zero for {k}")));
        }
    }
    if data.is_empty() {
        sqlx::query("DELETE FROM finished_figures WHERE project_id = $1").bind(project_id).execute(db).await?;
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO finished_figures (project_id, data, updated_by) VALUES ($1, $2, $3)
         ON CONFLICT (project_id) DO UPDATE SET data = EXCLUDED.data, updated_by = EXCLUDED.updated_by, updated_at = now()",
    )
    .bind(project_id)
    .bind(serde_json::to_value(data)?)
    .bind(by)
    .execute(db)
    .await?;
    Ok(())
}

/// Dashboard figures.
#[derive(Debug, Serialize)]
pub struct Stats {
    pub projects: i64,
    pub estimates_this_month: i64,
    pub total_estimated_value: Decimal,
    pub avg_cost_per_sqft: Option<f64>,
}

pub async fn stats(db: &PgPool) -> Result<Stats> {
    let r = sqlx::query(
        "WITH latest AS (
            SELECT DISTINCT ON (project_id) project_id, grand_total, (result->'summary'->>'cost_per_sqft')::float8 AS cps
            FROM estimates ORDER BY project_id, revision DESC)
         SELECT (SELECT COUNT(*) FROM projects) AS projects,
                (SELECT COUNT(*) FROM estimates WHERE created_at >= date_trunc('month', now())) AS month,
                COALESCE((SELECT SUM(grand_total) FROM latest), 0) AS total,
                (SELECT AVG(cps) FROM latest WHERE cps > 0) AS avg_cps",
    )
    .fetch_one(db)
    .await?;
    Ok(Stats {
        projects: r.try_get("projects")?,
        estimates_this_month: r.try_get("month")?,
        total_estimated_value: r.try_get("total")?,
        avg_cost_per_sqft: r.try_get("avg_cps")?,
    })
}

// ─────────────────────────────── audit ──────────────────────────────

pub async fn audit(db: &PgPool, actor: Uuid, action: &str, entity: &str, entity_id: &str, detail: serde_json::Value) {
    let _ = sqlx::query("INSERT INTO audit_log (actor, action, entity, entity_id, detail) VALUES ($1,$2,$3,$4,$5)")
        .bind((!actor.is_nil()).then_some(actor)) // nobody signed in: the customer
        .bind(action)
        .bind(entity)
        .bind(entity_id)
        .bind(detail)
        .execute(db)
        .await;
}
