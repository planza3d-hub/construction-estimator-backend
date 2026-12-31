//! Connection pool and migrations for the services that own tables
//! (identity, projects, pricing, marketing, works, documents, visits, support, structure, permit). Services without data do not link this.
//!
//! All of them may start together: PostgreSQL advisory locking inside the
//! migrator lets one apply the migrations while the others wait.

use anyhow::Context;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;

/// Connect using `{SERVICE}_DATABASE_URL`, falling back to `DATABASE_URL`.
pub async fn connect(service: &str, max_connections: u32) -> anyhow::Result<PgPool> {
    let own = format!("{}_DATABASE_URL", service.to_ascii_uppercase());
    let url = std::env::var(&own)
        .or_else(|_| std::env::var("DATABASE_URL"))
        .with_context(|| format!("set {own} or DATABASE_URL (see backend/.env.example)"))?;
    let db = PgPoolOptions::new().max_connections(max_connections).connect(&url).await.context("cannot connect to PostgreSQL")?;
    sqlx::migrate!("../../migrations").run(&db).await.context("database migration failed")?;
    Ok(db)
}
