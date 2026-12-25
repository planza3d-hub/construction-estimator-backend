//! Identity service – users, roles, password hashing (Argon2id) and JWTs.
//! Owns the `users` table.

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};
use uuid::Uuid;

pub use auth_token::{Claims, Role};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub id: Uuid,
    pub email: String,
    pub name: String,
    pub role: Role,
    pub active: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, thiserror::Error)]
pub enum IdentityError {
    #[error("invalid email or password")]
    BadCredentials,
    #[error("invalid or expired token")]
    BadToken,
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
    #[error("password hashing failed")]
    Hash,
}

pub fn hash_password(pw: &str) -> Result<String, IdentityError> {
    Argon2::default().hash_password(pw.as_bytes()).map(|h| h.to_string()).map_err(|_| IdentityError::Hash)
}

pub fn verify_password(pw: &str, hash: &str) -> bool {
    PasswordHash::new(hash).map(|h| Argon2::default().verify_password(pw.as_bytes(), &h).is_ok()).unwrap_or(false)
}

pub fn issue_token(user: &User, secret: &[u8], ttl_hours: i64) -> Result<String, IdentityError> {
    auth_token::issue(user.id, user.role, &user.name, secret, ttl_hours).map_err(|_| IdentityError::BadToken)
}

pub fn verify_token(token: &str, secret: &[u8]) -> Result<Claims, IdentityError> {
    auth_token::verify(token, secret).map_err(|_| IdentityError::BadToken)
}

fn validate_password(pw: &str) -> Result<(), IdentityError> {
    let ok = pw.len() >= 8 && pw.chars().any(|c| c.is_ascii_digit()) && pw.chars().any(|c| c.is_alphabetic());
    if ok { Ok(()) } else { Err(IdentityError::Invalid("password must be at least 8 characters with letters and digits".into())) }
}

fn row_user(r: &sqlx::postgres::PgRow) -> Result<User, sqlx::Error> {
    let role: String = r.try_get("role")?;
    Ok(User {
        id: r.try_get("id")?,
        email: r.try_get("email")?,
        name: r.try_get("name")?,
        role: Role::parse(&role).unwrap_or(Role::Viewer),
        active: r.try_get("active")?,
        created_at: r.try_get("created_at")?,
    })
}

pub async fn create_user(db: &PgPool, email: &str, name: &str, password: &str, role: Role) -> Result<User, IdentityError> {
    let email = email.trim().to_lowercase();
    if !email.contains('@') || email.len() < 5 {
        return Err(IdentityError::Invalid("enter a valid email".into()));
    }
    if name.trim().is_empty() {
        return Err(IdentityError::Invalid("name is required".into()));
    }
    validate_password(password)?;
    let hash = hash_password(password)?;
    let row = sqlx::query("INSERT INTO users (id, email, name, password_hash, role) VALUES ($1,$2,$3,$4,$5) RETURNING *")
        .bind(Uuid::new_v4())
        .bind(&email)
        .bind(name.trim())
        .bind(hash)
        .bind(role.as_str())
        .fetch_one(db)
        .await
        .map_err(|e| match &e {
            sqlx::Error::Database(d) if d.is_unique_violation() => IdentityError::Invalid("a user with this email already exists".into()),
            _ => IdentityError::Db(e),
        })?;
    Ok(row_user(&row)?)
}

pub async fn login(db: &PgPool, email: &str, password: &str) -> Result<User, IdentityError> {
    let row = sqlx::query("SELECT * FROM users WHERE email = $1 AND active")
        .bind(email.trim().to_lowercase())
        .fetch_optional(db)
        .await?;
    let Some(row) = row else {
        // Spend comparable time to avoid user enumeration by timing.
        let _ = hash_password(password);
        return Err(IdentityError::BadCredentials);
    };
    let hash: String = row.try_get("password_hash")?;
    if !verify_password(password, &hash) {
        return Err(IdentityError::BadCredentials);
    }
    Ok(row_user(&row)?)
}

pub async fn get(db: &PgPool, id: Uuid) -> Result<Option<User>, IdentityError> {
    let row = sqlx::query("SELECT * FROM users WHERE id = $1 AND active").bind(id).fetch_optional(db).await?;
    Ok(row.as_ref().map(row_user).transpose()?)
}

pub async fn list(db: &PgPool) -> Result<Vec<User>, IdentityError> {
    let rows = sqlx::query("SELECT * FROM users ORDER BY created_at").fetch_all(db).await?;
    Ok(rows.iter().map(row_user).collect::<Result<_, _>>()?)
}

/// The user behind a token, if the account is active and its role is
/// unchanged since the token was issued.
pub async fn session(db: &PgPool, token: &str, secret: &[u8]) -> Result<User, IdentityError> {
    let claims = verify_token(token, secret)?;
    let user = get(db, claims.sub).await?.ok_or(IdentityError::BadToken)?;
    if user.role == claims.role { Ok(user) } else { Err(IdentityError::BadToken) }
}

/// Change one's own password; the current one must be given.
pub async fn change_password(db: &PgPool, id: Uuid, current: &str, new: &str) -> Result<(), IdentityError> {
    let hash: Option<String> = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1 AND active").bind(id).fetch_optional(db).await?;
    if !hash.is_some_and(|h| verify_password(current, &h)) {
        return Err(IdentityError::Invalid("the current password is not correct".into()));
    }
    set_password(db, id, new).await
}

async fn set_password(db: &PgPool, id: Uuid, new: &str) -> Result<(), IdentityError> {
    validate_password(new)?;
    sqlx::query("UPDATE users SET password_hash = $2 WHERE id = $1").bind(id).bind(hash_password(new)?).execute(db).await?;
    Ok(())
}

/// Admin changes to an account. `None` leaves a field as it is.
#[derive(Debug, Default, Deserialize)]
pub struct UserChange {
    pub role: Option<Role>,
    pub active: Option<bool>,
    pub password: Option<String>,
}

/// Admins cannot demote or deactivate themselves, so one always remains.
pub async fn update_user(db: &PgPool, by: Uuid, id: Uuid, c: &UserChange) -> Result<User, IdentityError> {
    if by == id && (c.active == Some(false) || c.role.is_some_and(|r| r != Role::Admin)) {
        return Err(IdentityError::Invalid("you cannot remove your own admin access; ask another admin".into()));
    }
    if let Some(p) = &c.password {
        validate_password(p)?;
    }
    let row = sqlx::query("UPDATE users SET role = COALESCE($2, role), active = COALESCE($3, active) WHERE id = $1 RETURNING *")
        .bind(id)
        .bind(c.role.map(Role::as_str))
        .bind(c.active)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| IdentityError::Invalid("user not found".into()))?;
    if let Some(p) = &c.password {
        set_password(db, id, p).await?;
    }
    Ok(row_user(&row)?)
}

/// Create the first admin user if the table is empty.
pub async fn ensure_admin(db: &PgPool, email: &str, password: &str) -> Result<bool, IdentityError> {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users").fetch_one(db).await?;
    if n > 0 {
        return Ok(false);
    }
    create_user(db, email, "Administrator", password, Role::Admin).await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_roundtrip() {
        let h = hash_password("Sample-pass-1").unwrap();
        assert!(h.starts_with("$argon2id$"));
        assert!(verify_password("Sample-pass-1", &h));
        assert!(!verify_password("wrong", &h));
    }

    #[test]
    fn token_roundtrip() {
        let u = User { id: Uuid::new_v4(), email: "a@b.co".into(), name: "A".into(), role: Role::Estimator, active: true, created_at: Utc::now() };
        let t = issue_token(&u, b"secret-key-for-tests", 1).unwrap();
        let c = verify_token(&t, b"secret-key-for-tests").unwrap();
        assert_eq!(c.sub, u.id);
        assert_eq!(c.role, Role::Estimator);
        assert!(verify_token(&t, b"other").is_err());
    }
}
