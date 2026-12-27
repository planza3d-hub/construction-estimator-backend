//! Design of the street side of a house. The web app fits it to the walls and
//! openings that are there (`frontend/src/lib/design/front-fit.ts`) and writes
//! down what it takes to build; the BOQ prices that list.

use serde::{Deserialize, Serialize};

use crate::DesignFinish;
use crate::model::{FloorPlan, Wall, WallKind};
use crate::primitives::Point;

/// Side of the plan that faces the street.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrontSide {
    #[default]
    Bottom,
    Right,
    Top,
    Left,
}

impl FrontSide {
    /// Along the front, and away from the street.
    pub fn turn(self, p: Point) -> (f64, f64) {
        match self {
            FrontSide::Bottom => (p.x, p.y),
            FrontSide::Top => (-p.x, -p.y),
            FrontSide::Right => (p.y, -p.x),
            FrontSide::Left => (-p.y, p.x),
        }
    }
}

/// One thing on the front. Metres: x from the left end as seen from the street, z above the ground.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FrontElement {
    pub name: String,
    pub kind: String,
    pub style: String,
    pub x0: f64,
    pub x1: f64,
    pub z0: f64,
    pub z1: f64,
    pub out: f64,
    #[serde(default)]
    pub size: f64,
    #[serde(default)]
    pub pitch: f64,
    #[serde(default)]
    pub count: f64,
    pub material: String,
    pub color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second: Option<String>,
    #[serde(default)]
    pub glow: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrontOpening {
    pub id: String,
    pub width: f64,
    pub height: f64,
    pub sill: f64,
    /// Middle along its wall, when it had to move.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FrontFrame {
    /// Edges along the front.
    pub x: Vec<f64>,
    /// Ground, floors, roof, top of the parapet.
    pub z: Vec<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FrontWindows {
    pub frame: String,
    pub bars: String,
    pub surround: String,
    pub surround_color: String,
    pub shade: String,
}

/// Door and gate.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FrontLeaf {
    pub style: String,
    pub material: String,
    pub color: String,
}

/// Balcony railings and the parapet.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FrontRailing {
    pub style: String,
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrontQuantity {
    pub code: String,
    pub quantity: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FrontDesign {
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub references: Vec<String>,
    #[serde(default)]
    pub side: FrontSide,
    #[serde(default)]
    pub made_for: FrontFrame,
    pub wall: DesignFinish,
    #[serde(default)]
    pub ground: Option<DesignFinish>,
    pub plinth: DesignFinish,
    pub trim: String,
    pub windows: FrontWindows,
    pub door: FrontLeaf,
    pub railing: FrontRailing,
    pub parapet: FrontRailing,
    pub gate: FrontLeaf,
    pub compound: DesignFinish,
    #[serde(default)]
    pub elements: Vec<FrontElement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub openings: Vec<FrontOpening>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before: Vec<FrontOpening>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub measured: Vec<FrontQuantity>,
}

fn walls(plans: &[FloorPlan]) -> impl Iterator<Item = &Wall> {
    plans.iter().flat_map(|p| &p.walls)
}

/// Width of the front over all storeys.
pub fn front_width(plans: &[FloorPlan], side: FrontSide) -> f64 {
    let (mut a, mut b) = (f64::INFINITY, f64::NEG_INFINITY);
    for w in walls(plans) {
        for p in [w.start, w.end] {
            let (u, _) = side.turn(p);
            a = a.min(u - w.thickness / 2.0);
            b = b.max(u + w.thickness / 2.0);
        }
    }
    (b - a).max(0.0)
}

/// Balcony walls that the front design replaces by railings on a kerb: plan and wall numbers.
pub fn railed_walls(plans: &[FloorPlan], side: FrontSide) -> Vec<(usize, usize)> {
    let v = |w: &Wall| side.turn(w.start).1.min(side.turn(w.end).1);
    let front = walls(plans).filter(|w| w.kind == WallKind::External).map(|w| v(w) - w.thickness / 2.0).fold(f64::INFINITY, f64::min);
    let low = |w: &Wall| w.kind == WallKind::External && w.height.is_some_and(|h| (0.5..1.6).contains(&h)) && v(w) <= front + 4.5;
    plans.iter().enumerate().flat_map(|(i, p)| p.walls.iter().enumerate().filter(|(_, w)| low(w)).map(move |(k, _)| (i, k))).collect()
}
