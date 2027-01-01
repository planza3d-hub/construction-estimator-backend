//! Shared PostgreSQL pools. SQLx uses session advisory locks to serialize migrations
//! across the ten services that own tables.

use anyhow::{Context, ensure};
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgSslMode};
use std::time::Duration;

// Supabase publishes this CA under Database Settings > SSL Configuration.
// https://supabase-downloads.s3-ap-southeast-1.amazonaws.com/prod/ssl/prod-ca-2021.crt
const SUPABASE_CA: &[u8] = include_bytes!("../supabase-prod-ca-2021.crt");

fn connection_options(service: &str, url: &str, max: u32) -> anyhow::Result<(PgConnectOptions, PgPoolOptions)> {
    let mut options: PgConnectOptions = url.parse().context("invalid database URL")?;
    let mut pool = PgPoolOptions::new().max_connections(max);
    if options.get_host().ends_with(".pooler.supabase.com") {
        ensure!(options.get_port() == 5432, "use the Supabase session pooler on port 5432 for SQLx migrations");
        options = options.ssl_mode(PgSslMode::VerifyFull).ssl_root_cert_from_pem(SUPABASE_CA.to_vec());
        // Marketing's publishing and lead workers each hold a session lock while
        // querying the pool. Leave two further slots for those queries.
        let limit = if service == "marketing" { 4 } else { 2 };
        pool = pool.max_connections(max.min(limit)).idle_timeout(Duration::from_secs(45)).after_connect(|conn, _| {
            Box::pin(async move {
                sqlx::query("SET search_path TO planza").execute(&mut *conn).await?;
                // Fail closed if the role has no access to the private schema.
                let schema: String = sqlx::query_scalar("SELECT current_schema()::text").fetch_one(conn).await?;
                if schema != "planza" {
                    return Err(sqlx::Error::Protocol("private database schema unavailable".into()));
                }
                Ok(())
            })
        });
    }
    Ok((options, pool))
}

/// Connect using `{SERVICE}_DATABASE_URL`, falling back to `DATABASE_URL`.
pub async fn connect(service: &str, max_connections: u32) -> anyhow::Result<PgPool> {
    let own = format!("{}_DATABASE_URL", service.to_ascii_uppercase());
    let url = std::env::var(&own)
        .or_else(|_| std::env::var("DATABASE_URL"))
        .with_context(|| format!("set {own} or DATABASE_URL (see backend/.env.example)"))?;
    let (options, pool) = connection_options(service, &url, max_connections)?;
    let db = pool.connect_with(options).await.context("cannot connect to PostgreSQL")?;
    sqlx::migrate!("../../migrations").run(&db).await.context("database migration failed")?;
    Ok(db)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supabase_session_pool_enforces_tls_and_bounds_connections() {
        let (options, pool) = connection_options(
            "projects", "postgres://app.test@aws-1-eu-west-1.pooler.supabase.com:5432/postgres?sslmode=disable", 10,
        ).unwrap();
        assert!(matches!(options.get_ssl_mode(), PgSslMode::VerifyFull));
        assert_eq!(pool.get_max_connections(), 2);
    }

    #[test]
    fn marketing_pool_can_query_while_both_session_locks_are_held() {
        let url = "postgres://app.test@aws-1-eu-west-1.pooler.supabase.com:5432/postgres";
        let (_, pool) = connection_options("marketing", url, 8).unwrap();
        assert_eq!(pool.get_max_connections(), 4);
    }

    #[test]
    fn rejects_transaction_pooler_before_migrations() {
        assert!(connection_options("identity", "postgres://app.test@aws-1-eu-west-1.pooler.supabase.com:6543/postgres", 5).is_err());
    }

    #[test]
    fn preserves_existing_pool_for_other_hosts() {
        let (options, pool) = connection_options("marketing", "postgres://app@postgres.railway.internal:5432/railway", 8).unwrap();
        assert_eq!(pool.get_max_connections(), 8);
        assert_eq!(options.get_host(), "postgres.railway.internal");
    }
}
