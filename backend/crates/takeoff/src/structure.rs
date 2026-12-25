//! The structural frame as one model – columns per floor, beams, footings –
//! shared by the BOQ (quantities) and the 3D view (what the client sees).
//!
//! Columns: those drawn on the plan; when a floor has none, a layout is
//! proposed at wall junctions and along walls within the maximum beam span
//! (see `geometry::structure`). Footings: one per ground-floor column, sized
//! for the load that column actually carries (its tributary floor area ×
//! storeys × load intensity) against the safe bearing capacity, then grouped
//! into footing types F1, F2… as on a foundation drawing.

use geometry::structure::{beam_spans, corners_without_column, propose_columns, tributary_areas, BeamSpan, ColumnLayoutOptions, ColumnRole};
use geometry::{FloorPlan, Point};
use intake::{FoundationType, ProjectIntake, StructuralSystem};
use norms::NormsBook;
use rules::{Resolved, StoreyKind};
use serde::{Deserialize, Serialize};
use shared::Issue;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrameColumn {
    pub id: String,
    pub center: Point,
    /// Size along plan X, metres.
    pub width: f64,
    /// Size along plan Y, metres.
    pub depth: f64,
    /// True when laid out automatically (not drawn on the plan).
    pub auto: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<ColumnRole>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FloorFrame {
    pub plan_id: String,
    pub name: String,
    pub columns: Vec<FrameColumn>,
    /// Floor beams on load-carrying walls, cut at the columns.
    pub beams: Vec<BeamSpan>,
    /// Columns of this floor were laid out automatically.
    pub auto: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Footing {
    pub column_id: String,
    pub center: Point,
    /// Plan X size, metres.
    pub length: f64,
    /// Plan Y size, metres.
    pub breadth: f64,
    pub depth: f64,
    /// Service load on the footing, kN.
    pub load_kn: f64,
    /// Floor area carried per storey, m².
    pub tributary_m2: f64,
    /// Type mark, e.g. "F2".
    pub mark: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FootingType {
    pub mark: String,
    pub length: f64,
    pub breadth: f64,
    pub depth: f64,
    pub count: usize,
    pub max_load_kn: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StructuralModel {
    pub system: StructuralSystem,
    pub foundation: FoundationType,
    pub has_frame: bool,
    pub sbc_kn_m2: f64,
    pub load_kn_m2_per_storey: f64,
    /// Floor area carried by the foundation (all storeys), m².
    pub total_floor_area: f64,
    pub floors: Vec<FloorFrame>,
    /// Isolated / combined footings (empty for raft, pile or strip foundations).
    pub footings: Vec<Footing>,
    pub footing_types: Vec<FootingType>,
    /// Plinth beams of the lowest floor.
    pub plinth_beams: Vec<BeamSpan>,
    pub foundation_depth: f64,
    pub pcc_thickness: f64,
    pub pcc_offset: f64,
    pub plinth_height: f64,
    pub slab_thickness: f64,
    pub beam_width: f64,
    pub beam_depth: f64,
    pub plinth_beam_width: f64,
    pub plinth_beam_depth: f64,
    pub raft_thickness: f64,
    pub max_column_span: f64,
    /// IS 1893 seismic zone of the site.
    pub seismic_zone: u8,
    /// IS 456 exposure condition and the nominal cover it requires, mm.
    pub exposure: intake::Exposure,
    pub nominal_cover_mm: u32,
    /// Concrete grades after the IS 456 durability check.
    pub grades: intake::ElementGrades,
    pub issues: Vec<Issue>,
}

impl StructuralModel {
    pub fn floor(&self, plan_id: &str) -> Option<&FloorFrame> {
        self.floors.iter().find(|f| f.plan_id == plan_id)
    }
}

fn round_up(v: f64, step: f64) -> f64 {
    ((v / step) - 1e-9).ceil() * step
}

/// Build the frame model for the resolved building.
pub fn design(i: &ProjectIntake, n: &NormsBook, r: &Resolved, plans: &[FloorPlan]) -> StructuralModel {
    let s = &i.structure;
    let fnd = &n.foundation;
    let mut issues = Vec::new();
    let metrics: Vec<_> = plans.iter().map(geometry::analyze).collect();
    let load_int = fnd.load_kn_m2_per_storey.get(&r.category).copied().unwrap_or(12.0);
    let total_floor_area: f64 = r.storeys.iter().map(|st| metrics[st.plan_index].built_up_area).sum();
    let max_span = if s.max_column_span > 1.5 { s.max_column_span } else { 4.5 };

    // Floors bottom-up, each plan once (a typical-floor plan repeats).
    let mut order: Vec<usize> = Vec::new();
    for st in &r.storeys {
        if !order.contains(&st.plan_index) {
            order.push(st.plan_index);
        }
    }
    let frame_columns = r.has_frame || r.system == StructuralSystem::SteelPeb;
    let mut floors: Vec<FloorFrame> = Vec::new();
    let mut seeds: Vec<Point> = Vec::new();
    let mut auto_floors = Vec::new();
    for &pi in &order {
        let p = &plans[pi];
        let (columns, auto) = if !p.columns.is_empty() {
            (
                p.columns.iter().map(|c| FrameColumn { id: c.id.clone(), center: c.center, width: c.width, depth: c.depth, auto: false, role: None }).collect::<Vec<_>>(),
                false,
            )
        } else if frame_columns {
            let opts = ColumnLayoutOptions { width: s.column_width, depth: s.column_depth, max_span, min_gap: 1.0, seeds: seeds.clone() };
            let proposed = propose_columns(p, &opts);
            (
                proposed
                    .into_iter()
                    .map(|c| FrameColumn { id: format!("{}-{}", p.id, c.column.id), center: c.column.center, width: c.column.width, depth: c.column.depth, auto: true, role: Some(c.role) })
                    .collect(),
                true,
            )
        } else {
            (Vec::new(), false)
        };
        if auto && !columns.is_empty() {
            auto_floors.push(format!("{} ({} columns)", p.name, columns.len()));
        }
        let pts: Vec<Point> = columns.iter().map(|c| c.center).collect();
        let beams = if frame_columns { beam_spans(p, &pts) } else { Vec::new() };
        if frame_columns && !auto {
            let bare = corners_without_column(p, &pts).len();
            let low = |id: &str| p.wall(id).and_then(|w| w.height).is_some_and(|h| h <= 1.5);
            let long = beams.iter().filter(|b| b.length > max_span + 0.05 && !low(&b.wall_id)).count();
            if bare > 0 {
                issues.push(Issue::warn(
                    "structure.columns_missing",
                    format!(
                        "'{}' has {} columns, but {bare} outside corner{} none{}. Footings, columns and steel are counted only for the columns on the plan, so they may be too low. Add the missing columns in the Structure step.",
                        p.name,
                        columns.len(),
                        if bare == 1 { " has" } else { "s have" },
                        if long > 0 { format!(" and {long} beam{} longer than {max_span:.1} m", if long == 1 { " is" } else { "s are" }) } else { String::new() },
                    ),
                ));
            }
        }
        seeds = pts;
        floors.push(FloorFrame { plan_id: p.id.clone(), name: p.name.clone(), columns, beams, auto });
    }
    if !auto_floors.is_empty() {
        issues.push(Issue::info(
            "frame.columns_auto",
            format!(
                "Columns were not drawn, so they were laid out automatically at wall corners and junctions and at most {:.1} m apart: {}. Review them in the Structure step – the BOQ follows whatever is on the plan.",
                max_span,
                auto_floors.join(", ")
            ),
        ));
    }

    // Footings under the lowest floor's columns.
    let lowest = r.storeys.iter().find(|st| st.kind != StoreyKind::Basement).or(r.storeys.first()).map(|st| st.plan_index);
    let mut footings = Vec::new();
    let mut footing_types: Vec<FootingType> = Vec::new();
    let isolated = matches!(r.foundation, FoundationType::Isolated | FoundationType::Combined) && frame_columns;
    if let (Some(pi), true) = (lowest, isolated) {
        if let Some(fl) = floors.iter().find(|f| f.plan_id == plans[pi].id) {
            let pts: Vec<Point> = fl.columns.iter().map(|c| c.center).collect();
            let mut trib = tributary_areas(&plans[pi], &pts);
            let sum: f64 = trib.iter().sum();
            if sum <= 1e-6 {
                let each = metrics[pi].built_up_area / pts.len().max(1) as f64;
                trib = vec![each; pts.len()];
            }
            let sum: f64 = trib.iter().sum::<f64>().max(1e-6);
            let sbc = r.sbc_kn_m2.max(25.0);
            for (c, a) in fl.columns.iter().zip(&trib) {
                // share of the whole building's load in proportion to this column's tributary area
                let p = a / sum * total_floor_area * load_int;
                let area = 1.1 * p / sbc;
                // equal projections beyond the column on all sides: (B + Δ) × B = area
                let delta = (c.width - c.depth).abs();
                let b = ((-delta + (delta * delta + 4.0 * area).sqrt()) / 2.0).max(0.0);
                let (short, long) = (round_up(b.max(fnd.min_footing_m), 0.15).min(fnd.max_footing_m), round_up((b + delta).max(fnd.min_footing_m), 0.15).min(fnd.max_footing_m));
                let (length, breadth) = if c.width >= c.depth { (long, short) } else { (short, long) };
                let depth = round_up((0.3 + 0.12 * long).clamp(0.45, 1.2), 0.05);
                footings.push(Footing { column_id: c.id.clone(), center: c.center, length, breadth, depth, load_kn: p, tributary_m2: *a, mark: String::new() });
            }
            let too_big = footings.iter().filter(|f| 1.1 * f.load_kn / sbc > fnd.max_footing_m * fnd.max_footing_m).count();
            let covered: f64 = footings.iter().map(|f| f.length * f.breadth).sum();
            if too_big > 0 || covered > 0.5 * metrics[pi].built_up_area {
                issues.push(Issue::warn(
                    "structure.footings_too_big",
                    format!(
                        "Separate footings do not suit this load and soil: they cover {:.0} % of the building footprint{}. Choose a raft or piles in the Structure step.",
                        covered / metrics[pi].built_up_area.max(1.0) * 100.0,
                        if too_big > 0 { format!(", and {too_big} would need more than {:.1} m a side", fnd.max_footing_m) } else { String::new() }
                    ),
                ));
            }
            // footing types by size, smallest first
            let mut sizes: Vec<(f64, f64, f64)> = footings.iter().map(|f| (f.length.max(f.breadth), f.length.min(f.breadth), f.depth)).collect();
            sizes.sort_by(|a, b| (a.0 * a.1, a.2).partial_cmp(&(b.0 * b.1, b.2)).unwrap());
            sizes.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6 && (a.2 - b.2).abs() < 1e-6);
            for (k, (l, b, d)) in sizes.iter().enumerate() {
                let mark = format!("F{}", k + 1);
                let mut count = 0;
                let mut max_load: f64 = 0.0;
                for f in footings.iter_mut() {
                    if (f.length.max(f.breadth) - l).abs() < 1e-6 && (f.length.min(f.breadth) - b).abs() < 1e-6 && (f.depth - d).abs() < 1e-6 {
                        f.mark = mark.clone();
                        count += 1;
                        max_load = max_load.max(f.load_kn);
                    }
                }
                footing_types.push(FootingType { mark, length: *l, breadth: *b, depth: *d, count, max_load_kn: max_load });
            }
        }
    }

    let plinth_beams = match lowest {
        Some(pi) if frame_columns => floors.iter().find(|f| f.plan_id == plans[pi].id).map(|f| f.beams.clone()).unwrap_or_default(),
        _ => Vec::new(),
    };
    let beam_width = s.beam_width.unwrap_or_else(|| lowest.map(|pi| metrics[pi].external_thickness).unwrap_or(0.23).max(0.2));

    StructuralModel {
        system: r.system,
        foundation: r.foundation,
        has_frame: r.has_frame,
        sbc_kn_m2: r.sbc_kn_m2,
        load_kn_m2_per_storey: load_int,
        total_floor_area,
        floors,
        footings,
        footing_types,
        plinth_beams,
        foundation_depth: s.foundation_depth,
        pcc_thickness: fnd.pcc_thickness,
        pcc_offset: fnd.pcc_offset,
        plinth_height: i.building.plinth_height,
        slab_thickness: s.slab_thickness,
        beam_width,
        beam_depth: s.beam_depth,
        plinth_beam_width: s.plinth_beam_width,
        plinth_beam_depth: s.plinth_beam_depth,
        raft_thickness: s.raft_thickness,
        max_column_span: max_span,
        seismic_zone: r.site.seismic_zone as u8,
        exposure: r.exposure,
        nominal_cover_mm: r.nominal_cover_mm,
        grades: r.grades.clone(),
        issues,
    }
}
