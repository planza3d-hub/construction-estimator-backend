//! Design of the members. Every rule leaves a [`Check`] behind.

pub mod beam;
pub mod column;
pub mod footing;
pub mod raft;
pub mod slab;
pub mod stair;

use serde::{Deserialize, Serialize};

use crate::codes::area;

/// One rule of the code, applied to one member.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Check {
    pub name: String,
    pub clause: String,
    pub demand: f64,
    pub limit: f64,
    pub unit: String,
    /// Share of the limit used; above 1 it fails.
    pub ratio: f64,
    /// A rule of detailing (spacing, least steel): it passes or fails, and
    /// says nothing about how much strength is left.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub detail: bool,
}

impl Check {
    /// `demand` must stay below `limit`.
    pub fn most(name: &str, clause: &str, demand: f64, limit: f64, unit: &str) -> Check {
        Check { name: name.into(), clause: clause.into(), demand: r3(demand), limit: r3(limit), unit: unit.into(), ratio: r3(if limit > 0.0 { demand / limit } else { 9.0 }), detail: false }
    }
    /// `have` must reach `need`.
    pub fn least(name: &str, clause: &str, have: f64, need: f64, unit: &str) -> Check {
        Check { name: name.into(), clause: clause.into(), demand: r3(need), limit: r3(have), unit: unit.into(), ratio: r3(if have > 0.0 { need / have } else if need > 0.0 { 9.0 } else { 0.0 }), detail: false }
    }
    pub fn detail(mut self) -> Check {
        self.detail = true;
        self
    }
    pub fn ok(&self) -> bool {
        self.ratio <= 1.005
    }
}

pub fn r3(v: f64) -> f64 {
    // adding 0 turns a negative zero into a plain one
    (v * 1000.0).round() / 1000.0 + 0.0
}

/// Highest use of a member, over the checks of strength and stiffness.
pub fn used(c: &[Check]) -> f64 {
    c.iter().filter(|c| !c.detail).map(|c| c.ratio).fold(0.0, f64::max)
}

/// A number of bars of one size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Bars {
    pub n: usize,
    pub dia: f64,
}

impl Bars {
    pub fn area(&self) -> f64 {
        self.n as f64 * area(self.dia)
    }
}

/// Bars spread over a width.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Mesh {
    pub dia: f64,
    pub spacing: f64,
}

impl Mesh {
    /// mm² per metre.
    pub fn area(&self) -> f64 {
        area(self.dia) * 1000.0 / self.spacing
    }
    /// Lightest sensible mesh for `need` mm²/m with spacing up to `widest`.
    pub fn pick(need: f64, dias: &[f64], widest: f64) -> Mesh {
        let mut best: Option<Mesh> = None;
        for &dia in dias {
            let s = ((area(dia) * 1000.0 / need.max(1.0)).min(widest) / 10.0).floor() * 10.0;
            // round spacings that a site can set out
            let s = [300.0, 250.0, 225.0, 200.0, 180.0, 175.0, 150.0, 125.0, 120.0, 110.0, 100.0].into_iter().find(|v| *v <= s + 1e-9);
            if let Some(spacing) = s {
                let m = Mesh { dia, spacing };
                if best.is_none_or(|b| m.area() < b.area() * 0.97) {
                    best = Some(m);
                }
            }
        }
        best.unwrap_or(Mesh { dia: *dias.last().unwrap_or(&12.0), spacing: 100.0 })
    }
}
