//! Roles and signed session tokens. Every service can check a token with this
//! small crate; only the identity service issues them.

use chrono::Utc;
use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Admin,
    Estimator,
    Viewer,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Admin => "admin",
            Role::Estimator => "estimator",
            Role::Viewer => "viewer",
        }
    }
    pub fn parse(s: &str) -> Option<Role> {
        match s {
            "admin" => Some(Role::Admin),
            "estimator" => Some(Role::Estimator),
            "viewer" => Some(Role::Viewer),
            _ => None,
        }
    }
    /// Can create / change projects, plans, estimates and rates.
    pub fn can_edit(self) -> bool {
        matches!(self, Role::Admin | Role::Estimator)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    pub sub: Uuid,
    pub role: Role,
    pub name: String,
    pub exp: usize,
    pub iat: usize,
}

#[derive(Debug, thiserror::Error)]
#[error("invalid or expired token")]
pub struct BadToken;

pub fn issue(sub: Uuid, role: Role, name: &str, secret: &[u8], ttl_hours: i64) -> Result<String, BadToken> {
    let now = Utc::now();
    let claims = Claims {
        sub,
        role,
        name: name.to_string(),
        iat: now.timestamp() as usize,
        exp: (now + chrono::Duration::hours(ttl_hours)).timestamp() as usize,
    };
    let key = EncodingKey::from_secret(secret).map_err(|_| BadToken)?;
    encode(&Header::default(), &claims, &key).map_err(|_| BadToken)
}

pub fn verify(token: &str, secret: &[u8]) -> Result<Claims, BadToken> {
    let key = DecodingKey::from_secret(secret).map_err(|_| BadToken)?;
    decode::<Claims>(token, &key, &Validation::default()).map(|d| d.claims).map_err(|_| BadToken)
}
