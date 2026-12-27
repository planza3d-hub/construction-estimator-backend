//! Takeoff service – the deterministic quantity engine.
//!
//! Input: resolved specification + intake + norms + floor plans.
//! Output: BOQ items grouped by work head, each with its materials, a
//! confidence level and a derivation explaining exactly how it was computed.
//! Pure functions only – no I/O – so every result is reproducible and testable.

mod frame;
mod finishes;
mod front;
mod interiors;
mod library;
mod materials;
mod services;
pub mod structure;

use std::collections::HashMap;

use geometry::{FloorMetrics, FloorPlan, Opening, OpeningKind};
use intake::ProjectIntake;
use norms::NormsBook;
use rules::Resolved;
use serde::{Deserialize, Serialize};
use shared::{Confidence, Derivation, Issue, Unit};

pub use materials::grade_code;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkHead {
    Earthwork,
    Foundation,
    RccFrame,
    Masonry,
    Plaster,
    Flooring,
    Waterproofing,
    DoorsWindows,
    Painting,
    Electrical,
    Plumbing,
    Interiors,
    ExternalWorks,
    Miscellaneous,
}

impl WorkHead {
    pub const ALL: [WorkHead; 14] = [
        WorkHead::Earthwork,
        WorkHead::Foundation,
        WorkHead::RccFrame,
        WorkHead::Masonry,
        WorkHead::Plaster,
        WorkHead::Flooring,
        WorkHead::Waterproofing,
        WorkHead::DoorsWindows,
        WorkHead::Painting,
        WorkHead::Electrical,
        WorkHead::Plumbing,
        WorkHead::Interiors,
        WorkHead::ExternalWorks,
        WorkHead::Miscellaneous,
    ];
    pub fn title(self) -> &'static str {
        match self {
            WorkHead::Earthwork => "Earthwork & site preparation",
            WorkHead::Foundation => "Foundation & sub-structure",
            WorkHead::RccFrame => "RCC super-structure",
            WorkHead::Masonry => "Masonry",
            WorkHead::Plaster => "Plastering",
            WorkHead::Flooring => "Flooring, skirting & dado",
            WorkHead::Waterproofing => "Waterproofing & anti-termite",
            WorkHead::DoorsWindows => "Doors & windows",
            WorkHead::Painting => "Painting",
            WorkHead::Electrical => "Electrical (indicative)",
            WorkHead::Plumbing => "Plumbing & sanitary (indicative)",
            WorkHead::Interiors => "Furniture & interiors",
            WorkHead::ExternalWorks => "External & site works",
            WorkHead::Miscellaneous => "Miscellaneous",
        }
    }
}

/// A material consumed by a BOQ item (net, before wastage).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialQty {
    pub code: String,
    pub quantity: f64,
    pub unit: Unit,
    pub wastage_pct: f64,
    /// Sub-classification, e.g. bar diameter "Ø12".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// Secondary count, e.g. number of AAC blocks or tiles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alt_quantity: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alt_unit: Option<Unit>,
}

impl MaterialQty {
    pub fn gross(&self) -> f64 {
        self.quantity * (1.0 + self.wastage_pct / 100.0)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoqItem {
    pub id: String,
    pub work_head: WorkHead,
    pub description: String,
    /// Plan this item belongs to (None for building-level items such as foundations).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_id: Option<String>,
    pub floor: String,
    pub quantity: f64,
    pub unit: Unit,
    pub confidence: Confidence,
    pub derivation: Derivation,
    pub materials: Vec<MaterialQty>,
    #[serde(skip)]
    merged: u32,
}

impl BoqItem {
    pub fn new(
        id: impl Into<String>,
        work_head: WorkHead,
        description: impl Into<String>,
        floor: impl Into<String>,
        quantity: f64,
        unit: Unit,
        confidence: Confidence,
        derivation: Derivation,
    ) -> Self {
        Self {
            id: id.into(),
            work_head,
            description: description.into(),
            plan_id: None,
            floor: floor.into(),
            quantity,
            unit,
            confidence,
            derivation,
            materials: Vec::new(),
            merged: 1,
        }
    }
    pub fn plan(mut self, plan_id: &str) -> Self {
        self.plan_id = Some(plan_id.to_string());
        self
    }
    pub fn with(mut self, mats: Vec<MaterialQty>) -> Self {
        self.materials.extend(mats);
        self
    }
}

/// Result of a takeoff run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Takeoff {
    pub items: Vec<BoqItem>,
    pub issues: Vec<Issue>,
    pub floors: Vec<FloorArea>,
    pub total_built_up_area: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FloorArea {
    pub plan_id: String,
    pub name: String,
    pub levels: u32,
    pub built_up_area_per_level: f64,
    pub carpet_area_per_level: f64,
}

/// Accumulates items across storeys: the same item id on several storeys is
/// summed into one BOQ line.
#[derive(Default)]
pub(crate) struct Acc {
    items: Vec<BoqItem>,
    index: HashMap<String, usize>,
}

impl Acc {
    pub fn push(&mut self, item: BoqItem) {
        if item.quantity <= 0.0 && item.materials.iter().all(|m| m.quantity <= 0.0) {
            return;
        }
        match self.index.get(&item.id) {
            Some(&i) => {
                let cur = &mut self.items[i];
                cur.quantity += item.quantity;
                cur.merged += 1;
                for m in item.materials {
                    match cur.materials.iter_mut().find(|x| x.code == m.code && x.tag == m.tag) {
                        Some(x) => {
                            x.quantity += m.quantity;
                            if let (Some(a), Some(b)) = (x.alt_quantity.as_mut(), m.alt_quantity) {
                                *a += b;
                            }
                        }
                        None => cur.materials.push(m),
                    }
                }
            }
            None => {
                self.index.insert(item.id.clone(), self.items.len());
                self.items.push(item);
            }
        }
    }

    fn finish(self) -> Vec<BoqItem> {
        let mut items = self.items;
        for it in &mut items {
            if it.merged > 1 {
                it.derivation.formula = format!("{} — summed over {} storeys", it.derivation.formula, it.merged);
            }
            it.quantity = shared::round3(it.quantity);
            for m in &mut it.materials {
                m.quantity = shared::round3(m.quantity);
                m.alt_quantity = m.alt_quantity.map(shared::round3);
            }
        }
        items.sort_by(|a, b| a.work_head.cmp(&b.work_head));
        items
    }
}

/// Everything the calculators need.
pub(crate) struct Ctx<'a> {
    pub i: &'a ProjectIntake,
    pub n: &'a NormsBook,
    pub r: &'a Resolved,
    pub plans: &'a [FloorPlan],
    pub metrics: Vec<FloorMetrics>,
    /// The structural frame (columns, footings, beams) shared with the 3D view.
    pub st: structure::StructuralModel,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct SlabOver {
    pub gross: f64,
    /// Stair, lift and duct openings.
    pub voids: f64,
    pub net: f64,
    /// Roof left open to the sky because the floor above is smaller.
    pub exposed: f64,
}

/// Resolved opening dimensions.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OpeningDims {
    pub width: f64,
    pub height: f64,
    pub sill: f64,
}

impl<'a> Ctx<'a> {
    pub fn floor_label(&self, pi: usize) -> String {
        let p = &self.plans[pi];
        if p.levels > 1 { format!("{} ×{}", p.name, p.levels) } else { p.name.clone() }
    }

    pub fn opening_dims(&self, o: &Opening) -> OpeningDims {
        let d = &self.i.openings;
        let sched = o.tag.as_ref().and_then(|t| d.schedule.iter().find(|s| s.tag.eq_ignore_ascii_case(t)));
        let (def_h, def_sill) = match o.kind {
            OpeningKind::Door | OpeningKind::SlidingDoor | OpeningKind::Opening => (d.door_height, 0.0),
            OpeningKind::Window => (d.window_height, d.window_sill),
            OpeningKind::Ventilator => (d.ventilator_height, d.ventilator_sill),
        };
        OpeningDims {
            width: if o.width > 0.0 { o.width } else { sched.map(|s| s.width).unwrap_or(0.0) },
            height: o.height.or(sched.map(|s| s.height)).unwrap_or(def_h),
            sill: o.sill.or(sched.map(|s| s.sill)).unwrap_or(def_sill),
        }
    }

    /// Floor area of the rooms of one kind-group on a plan, m².
    pub fn rooms_area(&self, pi: usize, f: impl Fn(geometry::RoomKind) -> bool) -> f64 {
        self.metrics[pi].rooms.iter().filter(|r| f(r.kind)).map(|r| r.area).sum()
    }

    /// The slab over a storey: it covers the storey below it and carries the one above.
    pub fn slab_over(&self, st: &rules::Storey) -> SlabOver {
        use geometry::RoomKind;
        let pi = st.plan_index;
        let covered = (self.metrics[pi].built_up_area - self.rooms_area(pi, |k| k == RoomKind::Terrace)).max(0.0);
        let above = self.r.storeys.iter().find(|s| s.index == st.index + 1).map(|s| self.metrics[s.plan_index].built_up_area);
        let gross = covered.max(above.unwrap_or(0.0));
        // stairs and lifts pass through every slab but the roof
        let voids = if above.is_some() {
            let stairs = if self.plans[pi].staircases > 0 { self.rooms_area(pi, |k| k == RoomKind::Staircase) } else { 0.0 };
            stairs + self.rooms_area(pi, |k| matches!(k, RoomKind::Lift | RoomKind::Duct))
        } else {
            0.0
        };
        SlabOver { gross, voids, net: (gross - voids).max(0.0), exposed: above.map_or(0.0, |a| (covered - a).max(0.0)) }
    }

    pub fn wastage(&self, code: &str) -> f64 {
        self.i.cost.wastage_overrides.get(code).copied().unwrap_or_else(|| self.n.wastage(code))
    }
}

/// Run the full takeoff.
pub fn compute(i: &ProjectIntake, n: &NormsBook, r: &Resolved, plans: &[FloorPlan]) -> Takeoff {
    let railed = front::with_railings(plans);
    let plans = railed.as_deref().unwrap_or(plans);
    let st = structure::design(i, n, r, plans);
    // Columns laid out automatically stand in the walls just like drawn ones,
    // so they are taken out of the masonry too.
    let metrics: Vec<FloorMetrics> = plans
        .iter()
        .map(|p| match st.floor(&p.id).filter(|f| r.has_frame && p.columns.is_empty() && !f.columns.is_empty()) {
            Some(f) => {
                let columns = f.columns.iter().map(|c| geometry::Column { id: c.id.clone(), center: c.center, width: c.width, depth: c.depth }).collect();
                geometry::analyze(&FloorPlan { columns, ..p.clone() })
            }
            None => geometry::analyze(p),
        })
        .collect();
    let mut issues = st.issues.clone();
    let ctx = Ctx { i, n, r, plans, metrics, st };
    let mut acc = Acc::default();

    frame::foundation(&ctx, &mut acc, &mut issues);
    for st in &r.storeys {
        frame::superstructure(&ctx, st, &mut acc, &mut issues);
        finishes::masonry(&ctx, st, &mut acc);
        finishes::plaster_and_paint(&ctx, st, &mut acc);
        finishes::flooring(&ctx, st, &mut acc);
        finishes::waterproofing(&ctx, st, &mut acc);
        finishes::joinery(&ctx, st, &mut acc);
        services::per_storey(&ctx, st, &mut acc);
        library::per_storey(&ctx, st, &mut acc);
        interiors::per_storey(&ctx, st, &mut acc);
    }
    finishes::roof_and_parapet(&ctx, &mut acc);
    front::items(&ctx, &mut acc);
    services::building_level(&ctx, &mut acc, &mut issues);
    library::notes(&ctx, &mut issues);

    let floors: Vec<FloorArea> = plans
        .iter()
        .zip(&ctx.metrics)
        .map(|(p, m)| FloorArea {
            plan_id: p.id.clone(),
            name: p.name.clone(),
            levels: p.levels,
            built_up_area_per_level: shared::round3(m.built_up_area),
            carpet_area_per_level: shared::round3(m.carpet_area),
        })
        .collect();
    let total_built_up_area = r.storeys.iter().map(|s| ctx.metrics[s.plan_index].built_up_area).sum();

    Takeoff { items: acc.finish(), issues, floors, total_built_up_area }
}

#[cfg(test)]
mod tests;
