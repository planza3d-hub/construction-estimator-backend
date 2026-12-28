//! Token and internal-key checks as axum extractors.

use std::sync::Arc;

use auth_token::{Do, Role};
use axum::extract::FromRequestParts;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use uuid::Uuid;

use crate::error::ApiError;

pub const INTERNAL_HEADER: &str = "x-internal-key";

/// Secrets shared by all services.
#[derive(Clone)]
pub struct Keys {
    pub jwt: Arc<[u8]>,
    pub internal: Arc<str>,
}

/// Implemented by each service's state so the extractors can find the keys.
pub trait WithKeys {
    fn keys(&self) -> &Keys;
}

impl WithKeys for Keys {
    fn keys(&self) -> &Keys {
        self
    }
}

/// The signed-in user, read from the token. The gateway has already confirmed
/// with the identity service that the account is still active.
#[derive(Debug, Clone)]
pub struct AuthUser {
    pub id: Uuid,
    pub role: Role,
    pub name: String,
    /// The token itself, to call another service as the same user.
    pub token: String,
}

impl AuthUser {
    pub fn require(&self, what: Do) -> Result<(), ApiError> {
        if self.role.may(what) { Ok(()) } else { Err(ApiError::forbidden()) }
    }
    pub fn require_admin(&self) -> Result<(), ApiError> {
        if self.role == Role::Admin { Ok(()) } else { Err(ApiError::forbidden()) }
    }
    pub fn from_token(keys: &Keys, token: &str) -> Result<Self, ApiError> {
        let c = auth_token::verify(token, &keys.jwt).map_err(|_| ApiError::unauthorized())?;
        Ok(Self { id: c.sub, role: c.role, name: c.name, token: token.to_string() })
    }
}

pub fn bearer(headers: &axum::http::HeaderMap) -> Option<&str> {
    let h = headers.get(AUTHORIZATION)?.to_str().ok()?;
    h.strip_prefix("Bearer ").or_else(|| h.strip_prefix("bearer ")).map(str::trim)
}

impl<S: WithKeys + Send + Sync> FromRequestParts<S> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let token = bearer(&parts.headers).ok_or_else(ApiError::unauthorized)?;
        Self::from_token(state.keys(), token)
    }
}

/// Proof that the caller is another service, not a browser.
pub struct InternalCall;

impl<S: WithKeys + Send + Sync> FromRequestParts<S> for InternalCall {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let given = parts.headers.get(INTERNAL_HEADER).map(|v| v.as_bytes()).unwrap_or_default();
        if same(given, state.keys().internal.as_bytes()) { Ok(Self) } else { Err(ApiError::forbidden()) }
    }
}

/// Compare without stopping at the first difference.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_and_keys() {
        let keys = Keys { jwt: Arc::from(&b"0123456789012345678901234567890123"[..]), internal: Arc::from("k") };
        let id = Uuid::new_v4();
        let t = auth_token::issue(id, Role::Viewer, "V", &keys.jwt, 1).unwrap();
        let u = AuthUser::from_token(&keys, &t).unwrap();
        assert_eq!(u.id, id);
        assert!(u.require(Do::Projects).is_err() && u.require(Do::SeeCost).is_ok());
        assert!(AuthUser::from_token(&keys, "nonsense").is_err());
        assert!(same(b"abc", b"abc") && !same(b"abc", b"abd") && !same(b"", b"a"));
    }
}
