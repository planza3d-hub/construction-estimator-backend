use serde::{Deserialize, Serialize};

/// How trustworthy a computed quantity is. Shown next to every BOQ line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    /// Measured directly from drawing geometry (walls, openings, rooms).
    Measured,
    /// Drawing geometry combined with user-entered dimensions (slab thickness, heights).
    Derived,
    /// Engineering thumb rule (e.g. steel kg/m³) – structural drawings would improve it.
    Estimated,
    /// Per-point / per-area norms for services – indicative only.
    Indicative,
}

/// A human-readable explanation of how a number was produced, so a quantity
/// surveyor can audit every line of the BOQ.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Derivation {
    /// e.g. "net wall volume × bricks per m³ × (1 + wastage)"
    pub formula: String,
    /// Named inputs with their values, in order of use.
    pub inputs: Vec<TraceInput>,
    /// Standard clauses / norm keys this line relies on, e.g. "IS 1200 (Part 3)".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraceInput {
    pub name: String,
    pub value: f64,
    pub unit: String,
}

impl Derivation {
    pub fn new(formula: impl Into<String>) -> Self {
        Self { formula: formula.into(), ..Default::default() }
    }
    pub fn input(mut self, name: impl Into<String>, value: f64, unit: impl Into<String>) -> Self {
        self.inputs.push(TraceInput { name: name.into(), value: crate::round3(value), unit: unit.into() });
        self
    }
    pub fn reference(mut self, r: impl Into<String>) -> Self {
        self.references.push(r.into());
        self
    }
}
