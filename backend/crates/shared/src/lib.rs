//! Shared kernel: units of measure, money helpers, confidence levels,
//! calculation traces and the common error type used by every service.

pub mod money;
pub mod trace;
pub mod units;

pub use money::{format_inr, round_money};
pub use trace::{Confidence, Derivation};
pub use units::Unit;

use serde::{Deserialize, Serialize};

/// Error type shared by the pure domain services.
#[derive(Debug, thiserror::Error)]
pub enum DomainError {
    #[error("validation failed: {0}")]
    Validation(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("parse error: {0}")]
    Parse(String),
}

pub type DomainResult<T> = Result<T, DomainError>;

/// Severity of a validation message shown to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Warning,
    Error,
}

/// A message raised during intake validation, parsing or estimation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Issue {
    pub severity: Severity,
    /// Stable machine code, e.g. `exposure.grade_upgraded`.
    pub code: String,
    pub message: String,
    /// Intake field / geometry element the issue refers to, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

impl Issue {
    pub fn new(severity: Severity, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self { severity, code: code.into(), message: message.into(), field: None }
    }
    pub fn info(code: impl Into<String>, msg: impl Into<String>) -> Self {
        Self::new(Severity::Info, code, msg)
    }
    pub fn warn(code: impl Into<String>, msg: impl Into<String>) -> Self {
        Self::new(Severity::Warning, code, msg)
    }
    pub fn error(code: impl Into<String>, msg: impl Into<String>) -> Self {
        Self::new(Severity::Error, code, msg)
    }
    pub fn on(mut self, field: impl Into<String>) -> Self {
        self.field = Some(field.into());
        self
    }
}

/// Round a quantity for display / BOQ output (3 decimals).
pub fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// Round up to a whole purchasable count (bricks, bags, tiles ...).
pub fn ceil_count(v: f64) -> f64 {
    // Guard against floating noise such as 500.0000000001.
    (v - 1e-9).ceil().max(0.0)
}
