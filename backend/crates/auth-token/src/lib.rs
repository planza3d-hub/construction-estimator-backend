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
    SiteEngineer,
    Purchase,
    Accounts,
    Sales,
    Viewer,
}

/// What a role may do. Reading a project's plans is open to every role.
/// The web app has the same table in `src/lib/auth.tsx`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Do {
    /// Projects, plans, room designs and estimates.
    Projects,
    Rates,
    /// See estimates, rates, bills and payments.
    SeeCost,
    /// Ads, leads and customers.
    Marketing,
    SeeMarketing,
    /// Photos, stages, checklists, defects and measured work.
    Site,
    /// Contractors and work orders, and making their bills.
    Orders,
    /// Approve and pay contractors' bills.
    PayBills,
    /// The customer's payment plan and money received.
    Payments,
    /// Extra work and its price.
    Changes,
    /// The customer's page and the link to it.
    Customer,
    /// Write company papers. Papers with prices also need `SeeCost`.
    Documents,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Admin => "admin",
            Role::Estimator => "estimator",
            Role::SiteEngineer => "site_engineer",
            Role::Purchase => "purchase",
            Role::Accounts => "accounts",
            Role::Sales => "sales",
            Role::Viewer => "viewer",
        }
    }
    pub fn parse(s: &str) -> Option<Role> {
        match s {
            "admin" => Some(Role::Admin),
            "estimator" => Some(Role::Estimator),
            "site_engineer" => Some(Role::SiteEngineer),
            "purchase" => Some(Role::Purchase),
            "accounts" => Some(Role::Accounts),
            "sales" => Some(Role::Sales),
            "viewer" => Some(Role::Viewer),
            _ => None,
        }
    }
    pub fn may(self, what: Do) -> bool {
        use Do::*;
        match self {
            Role::Admin => true,
            // everything but approving and paying bills
            Role::Estimator => what != PayBills,
            Role::SiteEngineer => matches!(what, Site | Documents),
            Role::Purchase => matches!(what, Rates | SeeCost | Orders | Documents),
            Role::Accounts => matches!(what, SeeCost | PayBills | Payments | Documents),
            Role::Sales => matches!(what, SeeCost | Marketing | SeeMarketing | Changes | Customer | Documents),
            Role::Viewer => matches!(what, SeeCost | SeeMarketing),
        }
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
