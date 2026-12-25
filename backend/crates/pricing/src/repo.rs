//! PostgreSQL repository for the `rates` table (owned by the pricing service).

use chrono::NaiveDate;
use intake::RateSource;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::{Rate, catalog_item, parse_unit, sample_rates};

#[derive(Debug, thiserror::Error)]
pub enum RepoError {
    #[error(transparent)]
    Db(#[from] sqlx::Error),
    #[error("{0}")]
    Invalid(String),
}

/// A rate row as returned by the API (joined with the catalogue).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RateRow {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub category: String,
    pub state_code: Option<String>,
    pub city: Option<String>,
    pub unit: shared::Unit,
    pub rate: Decimal,
    pub gst_pct: Decimal,
    pub effective_from: NaiveDate,
    pub source: RateSource,
    pub sample: bool,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RateUpsert {
    pub code: String,
    pub state_code: Option<String>,
    pub city: Option<String>,
    pub unit: shared::Unit,
    pub rate: Decimal,
    pub effective_from: NaiveDate,
    pub source: RateSource,
}

fn source_str(s: RateSource) -> String {
    serde_json::to_value(s).unwrap().as_str().unwrap().to_string()
}

fn unit_str(u: shared::Unit) -> String {
    serde_json::to_value(u).unwrap().as_str().unwrap().to_string()
}

fn row_to_rate(r: &sqlx::postgres::PgRow) -> Result<Rate, RepoError> {
    let unit: String = r.try_get("unit")?;
    let source: String = r.try_get("source")?;
    Ok(Rate {
        id: Some(r.try_get("id")?),
        code: r.try_get("code")?,
        state_code: r.try_get("state_code")?,
        city: r.try_get("city")?,
        unit: serde_json::from_value(serde_json::Value::String(unit)).map_err(|e| RepoError::Invalid(e.to_string()))?,
        rate: r.try_get("rate")?,
        effective_from: r.try_get("effective_from")?,
        source: serde_json::from_value(serde_json::Value::String(source)).map_err(|e| RepoError::Invalid(e.to_string()))?,
        sample: r.try_get("sample")?,
    })
}

/// Insert the shipped sample rates that are missing from the table.
///
/// Idempotent per (code, state, city): a sample row is inserted only when the
/// table holds no row at all for that code at that location (any date, any
/// source, sample or not). Existing – possibly user-edited – rates are never
/// touched, so this runs safely on every start-up and back-fills codes added
/// to the catalogue later (e.g. the labour trades).
pub async fn seed_missing(db: &PgPool) -> Result<usize, RepoError> {
    let mut n = 0;
    for r in sample_rates() {
        let res = sqlx::query(
            "INSERT INTO rates (id, code, state_code, city, unit, rate, effective_from, source, sample, updated_by)
             SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9,NULL
             WHERE NOT EXISTS (
                 SELECT 1 FROM rates
                 WHERE code = $2
                   AND COALESCE(upper(state_code), '') = COALESCE(upper($3), '')
                   AND COALESCE(lower(city), '') = COALESCE(lower($4), ''))
             ON CONFLICT DO NOTHING",
        )
        .bind(Uuid::new_v4())
        .bind(&r.code)
        .bind(&r.state_code)
        .bind(&r.city)
        .bind(unit_str(r.unit))
        .bind(r.rate)
        .bind(r.effective_from)
        .bind(source_str(r.source))
        .bind(r.sample)
        .execute(db)
        .await?;
        n += res.rows_affected() as usize;
    }
    Ok(n)
}

/// Back-compat alias: seeds whatever sample rates are missing (see [`seed_missing`]).
pub async fn seed_if_empty(db: &PgPool) -> Result<usize, RepoError> {
    seed_missing(db).await
}

async fn insert(db: &PgPool, r: &Rate, by: Option<Uuid>) -> Result<Uuid, RepoError> {
    let id = Uuid::new_v4();
    let rec = sqlx::query(
        "INSERT INTO rates (id, code, state_code, city, unit, rate, effective_from, source, sample, updated_by)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)
         ON CONFLICT (code, COALESCE(state_code, ''), COALESCE(city, ''), effective_from, source)
         DO UPDATE SET rate = EXCLUDED.rate, unit = EXCLUDED.unit, sample = EXCLUDED.sample,
                       updated_by = EXCLUDED.updated_by, updated_at = now()
         RETURNING id",
    )
    .bind(id)
    .bind(&r.code)
    .bind(&r.state_code)
    .bind(&r.city)
    .bind(unit_str(r.unit))
    .bind(r.rate)
    .bind(r.effective_from)
    .bind(source_str(r.source))
    .bind(r.sample)
    .bind(by)
    .fetch_one(db)
    .await?;
    Ok(rec.try_get("id")?)
}

/// All rates applicable to a location (city, state and national rows).
pub async fn for_location(db: &PgPool, state: &str, city: &str) -> Result<Vec<Rate>, RepoError> {
    let rows = sqlx::query(
        "SELECT * FROM rates
         WHERE (state_code IS NULL AND city IS NULL)
            OR (upper(state_code) = upper($1) AND city IS NULL)
            OR (upper(state_code) = upper($1) AND lower(city) = lower($2))",
    )
    .bind(state)
    .bind(city)
    .fetch_all(db)
    .await?;
    rows.iter().map(row_to_rate).collect()
}

/// Effective rate rows for the rates screen: best match per material for
/// the location and date.
pub async fn effective_rows(db: &PgPool, state: &str, city: &str, source: RateSource, on: NaiveDate) -> Result<Vec<RateRow>, RepoError> {
    let book = crate::RateBook::new(for_location(db, state, city).await?);
    let updated: Vec<(Uuid, chrono::DateTime<chrono::Utc>)> =
        sqlx::query_as("SELECT id, updated_at FROM rates").fetch_all(db).await?;
    let mut out = Vec::new();
    for c in crate::catalog() {
        if let Some((r, _)) = book.lookup(&c.code, state, city, on, source) {
            let id = r.id.unwrap_or_default();
            out.push(RateRow {
                id,
                code: c.code.clone(),
                name: c.name.clone(),
                category: c.category.clone(),
                state_code: r.state_code.clone(),
                city: r.city.clone(),
                unit: r.unit,
                rate: r.rate,
                gst_pct: c.gst_pct,
                effective_from: r.effective_from,
                source: r.source,
                sample: r.sample,
                updated_at: updated.iter().find(|(i, _)| *i == id).map(|(_, t)| *t).unwrap_or_default(),
            });
        }
    }
    Ok(out)
}

pub async fn upsert(db: &PgPool, items: &[RateUpsert], by: Option<Uuid>) -> Result<usize, RepoError> {
    for u in items {
        if catalog_item(&u.code).is_none() {
            return Err(RepoError::Invalid(format!("unknown material code '{}'", u.code)));
        }
        if u.rate < Decimal::ZERO {
            return Err(RepoError::Invalid(format!("negative rate for '{}'", u.code)));
        }
        let r = Rate {
            id: None,
            code: u.code.clone(),
            state_code: u.state_code.clone().filter(|s| !s.is_empty()).map(|s| s.to_uppercase()),
            city: u.city.clone().filter(|s| !s.is_empty()),
            unit: u.unit,
            rate: u.rate,
            effective_from: u.effective_from,
            source: u.source,
            sample: false,
        };
        insert(db, &r, by).await?;
    }
    Ok(items.len())
}

#[derive(Debug, Serialize)]
pub struct ImportResult {
    pub imported: usize,
    pub errors: Vec<ImportError>,
}

#[derive(Debug, Serialize)]
pub struct ImportError {
    pub row: usize,
    pub message: String,
}

/// Import CSV: `code,state_code,city,unit,rate,effective_from,source`.
pub async fn import_csv(db: &PgPool, csv: &str, by: Option<Uuid>) -> Result<ImportResult, RepoError> {
    let mut ok = Vec::new();
    let mut errors = Vec::new();
    for (i, line) in csv.lines().enumerate().skip(1) {
        if line.trim().is_empty() {
            continue;
        }
        let c: Vec<&str> = line.split(',').map(str::trim).collect();
        let row = i + 1;
        let parsed = (|| -> Result<RateUpsert, String> {
            if c.len() < 7 {
                return Err("expected 7 columns".into());
            }
            if catalog_item(c[0]).is_none() {
                return Err(format!("unknown material code '{}'", c[0]));
            }
            Ok(RateUpsert {
                code: c[0].into(),
                state_code: (!c[1].is_empty()).then(|| c[1].to_uppercase()),
                city: (!c[2].is_empty()).then(|| c[2].to_string()),
                unit: parse_unit(c[3]).ok_or(format!("unknown unit '{}'", c[3]))?,
                rate: c[4].parse::<Decimal>().map_err(|_| format!("bad rate '{}'", c[4]))?,
                effective_from: NaiveDate::parse_from_str(c[5], "%Y-%m-%d").map_err(|_| format!("bad date '{}' (use YYYY-MM-DD)", c[5]))?,
                source: serde_json::from_value(serde_json::Value::String(c[6].to_string())).map_err(|_| format!("bad source '{}'", c[6]))?,
            })
        })();
        match parsed {
            Ok(u) => ok.push(u),
            Err(message) => errors.push(ImportError { row, message }),
        }
    }
    let imported = if errors.is_empty() { upsert(db, &ok, by).await? } else { 0 };
    Ok(ImportResult { imported, errors })
}

/// CSV export of effective rates.
pub fn to_csv(rows: &[RateRow]) -> String {
    let mut s = String::from("code,state_code,city,unit,rate,effective_from,source\n");
    for r in rows {
        s.push_str(&format!(
            "{},{},{},{},{},{},{}\n",
            r.code,
            r.state_code.clone().unwrap_or_default(),
            r.city.clone().unwrap_or_default(),
            unit_str(r.unit),
            r.rate,
            r.effective_from,
            source_str(r.source)
        ));
    }
    s
}
