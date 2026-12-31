//! The finished design, as it is stored, shown and drawn.

use serde::{Deserialize, Serialize};

use crate::basis::Basis;
use crate::bbs::{BarLine, SteelTotal};
use crate::design::Check;
use crate::design::beam::SpanDesign;
use crate::design::column::ColumnDesign;
use crate::design::footing::FootingDesign;
use crate::design::slab::{LedgeDesign, SlabDesign};
use crate::design::stair::StairDesign;
use crate::lateral::Lateral;
use crate::layout::PanelUse;

pub type P = [f64; 2];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Floor {
    pub index: usize,
    pub name: String,
    /// Top of the slab or beams above the ground, m.
    pub level: f64,
    /// Height of the storey standing on it (0 for the roof).
    pub height: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BeamOut {
    pub id: String,
    /// Same mark: same size and steel.
    pub mark: String,
    pub floor: usize,
    /// Line of beams it belongs to and its place in it.
    pub line: usize,
    pub span: usize,
    pub a: P,
    pub b: P,
    pub width: f64,
    pub depth: f64,
    pub length: f64,
    pub clear: f64,
    /// What holds the ends: a column id, "beam" or "free".
    pub ends: [String; 2],
    pub design: SpanDesign,
    /// Along the beam: distance, sagging and hogging envelope, shear.
    pub curve: Vec<[f64; 4]>,
    pub used: f64,
    pub ok: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnOut {
    pub id: String,
    /// Where it stands on the grid: "B2". The mark is its type.
    pub name: String,
    pub mark: String,
    pub at: P,
    /// Size along X and Y, mm.
    pub bx: f64,
    pub by: f64,
    /// Reaches this floor.
    pub top: usize,
    pub footing: usize,
    pub storeys: Vec<ColumnStorey>,
    pub used: f64,
    pub ok: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnStorey {
    /// Floor it carries: 0 is the plinth.
    pub floor: usize,
    pub from: f64,
    pub to: f64,
    pub design: ColumnDesign,
    pub used: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlabOut {
    pub id: String,
    pub mark: String,
    pub floor: usize,
    pub polygon: Vec<P>,
    pub usage: PanelUse,
    pub area: f64,
    pub rooms: Vec<String>,
    pub design: Option<SlabDesign>,
    /// Not a rectangle: designed for the rectangle around it.
    pub irregular: bool,
    pub used: f64,
    pub ok: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LedgeOut {
    pub id: String,
    pub mark: String,
    pub floor: usize,
    pub polygon: Vec<P>,
    /// Direction it reaches out.
    pub out: P,
    pub design: LedgeDesign,
    pub used: f64,
    pub ok: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FootingOut {
    pub id: String,
    pub mark: String,
    pub kind: String,
    /// Columns on it.
    pub columns: Vec<String>,
    pub design: FootingDesign,
    pub used: f64,
    pub ok: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Joint {
    pub column: String,
    pub floor: usize,
    pub checks: Vec<Check>,
    pub used: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weight {
    /// The design cannot be used until this is settled.
    Stop,
    /// The engineer has to look at it.
    Look,
    Note,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Remark {
    pub weight: Weight,
    pub text: String,
    /// Member it is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
}

/// The design checks itself: what goes in must come out at the foundation.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Balance {
    pub applied: f64,
    pub reactions: f64,
    pub sideways: f64,
    pub sideways_reactions: f64,
    pub rounds: usize,
    pub combinations: usize,
    pub members: usize,
    pub checks: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Volume {
    pub part: String,
    pub concrete: f64,
    pub steel: f64,
    pub formwork: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Design {
    pub version: u32,
    pub basis: Basis,
    pub floors: Vec<Floor>,
    pub columns: Vec<ColumnOut>,
    pub beams: Vec<BeamOut>,
    pub slabs: Vec<SlabOut>,
    pub ledges: Vec<LedgeOut>,
    pub footings: Vec<FootingOut>,
    pub stairs: Vec<StairDesign>,
    pub joints: Vec<Joint>,
    pub lateral: Lateral,
    pub balance: Balance,
    pub bars: Vec<BarLine>,
    pub steel: Vec<SteelTotal>,
    pub volumes: Vec<Volume>,
    pub remarks: Vec<Remark>,
    /// Every member passes every check.
    pub ok: bool,
}
