//! Earthwork, foundations and the RCC super-structure.

use std::f64::consts::PI;

use geometry::{FloorPlan, WallKind};
use intake::{FoundationType, StructuralSystem};
use rules::{Storey, StoreyKind};
use shared::{Confidence, Derivation, Issue, Unit};

use crate::{Acc, BoqItem, Ctx, WorkHead};

/// Columns of a plan: (width, depth) list and whether the count was estimated
/// from area alone (no walls to lay columns on). Drawn columns, or the
/// automatic layout of the structural model, are real positions.
pub(crate) fn columns(ctx: &Ctx, pi: usize) -> (Vec<(f64, f64)>, bool) {
    let p = &ctx.plans[pi];
    if let Some(f) = ctx.st.floor(&p.id).filter(|f| !f.columns.is_empty()) {
        return (f.columns.iter().map(|c| (c.width, c.depth)).collect(), false);
    }
    if !p.columns.is_empty() {
        return (p.columns.iter().map(|c| (c.width, c.depth)).collect(), false);
    }
    let per = ctx.n.foundation.area_per_column_m2.get(&ctx.r.category).copied().unwrap_or(14.0);
    let n = (ctx.metrics[pi].built_up_area / per).ceil().max(4.0) as usize;
    let s = &ctx.i.structure;
    (vec![(s.column_width, s.column_depth); n], true)
}

/// Length of load-carrying walls (beam lines): external + internal.
fn beam_line_length(ctx: &Ctx, pi: usize) -> f64 {
    ctx.metrics[pi].walls.iter().filter(|w| w.kind != WallKind::Partition).map(|w| w.net_length).sum()
}

pub(crate) fn foundation(ctx: &Ctx, acc: &mut Acc, issues: &mut Vec<Issue>) {
    let Some(ground_idx) = ctx.r.storeys.iter().position(|s| s.kind != StoreyKind::Basement) else { return };
    let lowest_pi = ctx.r.storeys.first().map(|s| s.plan_index).unwrap_or(0);
    let m0 = &ctx.metrics[lowest_pi];
    let fl = "Foundation";
    let s = &ctx.i.structure;
    let b = &ctx.i.building;
    let g = &ctx.r.grades;
    let fnd = &ctx.n.foundation;
    let footprint = m0.built_up_area;
    let perimeter = m0.external_face_length.max(4.0 * footprint.sqrt());

    // Total floor area carried, for load-based footing sizing.
    let total_area: f64 = ctx.r.storeys.iter().map(|st| ctx.metrics[st.plan_index].built_up_area).sum();
    let load_int = fnd.load_kn_m2_per_storey.get(&ctx.r.category).copied().unwrap_or(12.0);

    // Anti-termite treatment on the plinth area.
    if ctx.i.materials.anti_termite_treatment {
        acc.push(
            BoqItem::new("misc-anti-termite", WorkHead::Waterproofing, "Pre-construction anti-termite treatment (IS 6313)", fl, footprint, Unit::M2, Confidence::Derived,
                Derivation::new("plinth (built-up) area of the lowest floor").input("plinth area", footprint, "m²").reference("IS 6313 (Part 2)"))
                .with(vec![ctx.mq("anti_termite", footprint, Unit::M2)]),
        );
    }

    // Basement excavation & retaining walls.
    let basements = b.basements as f64;
    if b.basements > 0 {
        let depth = basements * b.basement_height + 0.1;
        let area = footprint + perimeter * fnd.working_space;
        let vol = area * depth;
        acc.push(
            BoqItem::new("earth-basement-excavation", WorkHead::Earthwork, "Bulk excavation for basement incl. disposal", fl, vol, Unit::M3, Confidence::Derived,
                Derivation::new("(footprint + perimeter × working space) × (basements × height + 0.1)")
                    .input("footprint", footprint, "m²").input("perimeter", perimeter, "m").input("depth", depth, "m"))
                .with(vec![ctx.mq("earthwork_excavation", vol, Unit::M3)]),
        );
        let t = fnd.retaining_wall_thickness;
        let rw = perimeter * basements * b.basement_height * t;
        let (steel, _) = ctx.steel("retaining_wall", rw, 1.0);
        let mut mats = ctx.concrete(g.footing, rw);
        mats.extend(steel);
        mats.push(ctx.mq("formwork_conventional", perimeter * basements * b.basement_height * 2.0, Unit::M2));
        acc.push(
            BoqItem::new("fnd-retaining-wall", WorkHead::Foundation, format!("RCC basement retaining wall {} mm, {}", (t * 1000.0).round(), g.footing.label()), fl, rw, Unit::M3, Confidence::Estimated,
                Derivation::new("perimeter × basements × basement height × wall thickness")
                    .input("perimeter", perimeter, "m").input("height", basements * b.basement_height, "m").input("thickness", t, "m"))
                .with(mats),
        );
        let wp_area = perimeter * basements * b.basement_height + footprint;
        let wp_code = ctx.n.joinery.waterproofing.get(&intake::WaterproofingSystem::AppMembrane).cloned().unwrap_or_default();
        acc.push(
            BoqItem::new("wp-basement", WorkHead::Waterproofing, "Basement waterproofing – membrane to retaining walls and raft", fl, wp_area, Unit::M2, Confidence::Derived,
                Derivation::new("retaining wall outer face + basement floor area").input("walls", perimeter * basements * b.basement_height, "m²").input("floor", footprint, "m²"))
                .with(vec![ctx.mq(&wp_code, wp_area, Unit::M2)]),
        );
    }

    if ctx.r.system == StructuralSystem::LoadBearing || s.foundation == FoundationType::Strip {
        strip_foundation(ctx, lowest_pi, acc);
        if !ctx.r.has_frame {
            return;
        }
    }

    let (cols, estimated) = columns(ctx, ground_idx_plan(ctx, ground_idx));
    let n_cols = cols.len().max(1) as f64;
    if estimated {
        issues.push(Issue::warn(
            "frame.columns_estimated",
            format!("No columns in the ground plan – {} columns estimated from built-up area. Mark columns in the editor for accuracy.", cols.len()),
        ));
    }

    match s.foundation {
        // columns of a framed building rise from the strip footing (0.4 m of PCC + RCC)
        FoundationType::Strip => {
            let h = (s.foundation_depth - 0.4).max(0.0) + b.plinth_height;
            column_stubs(ctx, cols.iter().map(|(w, d)| w * d * h).sum(), cols.iter().map(|(w, d)| 2.0 * (w + d) * h).sum(), n_cols, acc, fl);
        }
        FoundationType::Isolated | FoundationType::Combined if !ctx.st.footings.is_empty() => {
            footings_by_column(ctx, acc, fl);
        }
        FoundationType::Isolated | FoundationType::Combined => {
            let p = total_area * load_int / n_cols;
            let area_req = 1.1 * p / ctx.r.sbc_kn_m2;
            let bside = area_req.sqrt().clamp(fnd.min_footing_m, fnd.max_footing_m);
            let d = (0.3 + 0.12 * bside).clamp(0.45, 1.2);
            let combined_factor = if s.foundation == FoundationType::Combined { 1.15 } else { 1.0 };
            let vol = n_cols * bside * bside * d * combined_factor;
            let pcc_side = bside + 2.0 * fnd.pcc_offset;
            let pcc = n_cols * pcc_side * pcc_side * fnd.pcc_thickness * combined_factor;
            let exc_side = pcc_side + 2.0 * fnd.working_space;
            let exc = n_cols * exc_side * exc_side * s.foundation_depth * combined_factor;
            let (cb, cd) = (s.column_width, s.column_depth);
            let stub_below_gl = (s.foundation_depth - fnd.pcc_thickness - d).max(0.0);
            let stub = n_cols * cb * cd * (stub_below_gl + b.plinth_height);
            let backfill = (exc - pcc - vol - n_cols * cb * cd * stub_below_gl).max(0.0);

            acc.push(
                BoqItem::new("earth-footing-excavation", WorkHead::Earthwork, "Excavation for footings incl. working space", fl, exc, Unit::M3, Confidence::Estimated,
                    Derivation::new("columns × (footing + 2 × PCC offset + 2 × working space)² × foundation depth")
                        .input("columns", n_cols, "nos").input("footing side", bside, "m").input("depth", s.foundation_depth, "m"))
                    .with(vec![ctx.mq("earthwork_excavation", exc, Unit::M3)]),
            );
            acc.push(
                BoqItem::new("earth-backfill", WorkHead::Earthwork, "Backfilling with excavated earth in layers, compacted", fl, backfill, Unit::M3, Confidence::Estimated,
                    Derivation::new("excavation − PCC − footings − column stubs below ground").input("excavation", exc, "m³"))
                    .with(vec![ctx.mq("earth_backfill", backfill, Unit::M3)]),
            );
            acc.push(
                BoqItem::new("fnd-pcc", WorkHead::Foundation, format!("PCC {} below footings, {} mm", g.pcc.label(), (fnd.pcc_thickness * 1000.0).round()), fl, pcc, Unit::M3, Confidence::Estimated,
                    Derivation::new("columns × (footing + 2 × offset)² × thickness").input("columns", n_cols, "nos").input("side", pcc_side, "m").input("thickness", fnd.pcc_thickness, "m"))
                    .with(ctx.concrete(g.pcc, pcc)),
            );
            let (steel, kg) = ctx.steel("footing", vol, 1.0);
            let mut mats = ctx.concrete(g.footing, vol);
            mats.extend(steel);
            mats.push(ctx.mq("formwork_conventional", n_cols * 4.0 * bside * d * combined_factor, Unit::M2));
            acc.push(
                BoqItem::new("fnd-footings", WorkHead::Foundation, format!("RCC {} footings {:.2} × {:.2} × {:.2} m (estimated sizing)", if s.foundation == FoundationType::Combined { "combined" } else { "isolated" }, bside, bside, d), fl, vol, Unit::M3, Confidence::Estimated,
                    Derivation::new("column load P = total floor area × load intensity ÷ columns; footing area = 1.1 P ÷ SBC")
                        .input("total floor area", total_area, "m²").input("load intensity", load_int, "kN/m²").input("columns", n_cols, "nos")
                        .input("P", p, "kN").input("SBC", ctx.r.sbc_kn_m2, "kN/m²").input("footing side", bside, "m").input("depth", d, "m").input("steel", kg, "kg")
                        .reference("IS 456 cl. 34").reference("IS 1904"))
                    .with(mats),
            );
            column_stubs(ctx, stub, stub * 2.0 * (cb + cd) / (cb * cd), n_cols, acc, fl);
        }
        FoundationType::Raft => {
            let area = footprint + perimeter * fnd.raft_projection;
            let vol = area * s.raft_thickness;
            let pcc = area * fnd.pcc_thickness;
            if b.basements == 0 {
                let exc = (area + perimeter * fnd.working_space) * (s.foundation_depth.max(s.raft_thickness + 0.1));
                acc.push(
                    BoqItem::new("earth-raft-excavation", WorkHead::Earthwork, "Excavation for raft incl. working space", fl, exc, Unit::M3, Confidence::Derived,
                        Derivation::new("(raft area + perimeter × working space) × depth").input("raft area", area, "m²").input("depth", s.foundation_depth, "m"))
                        .with(vec![ctx.mq("earthwork_excavation", exc, Unit::M3)]),
                );
            }
            acc.push(
                BoqItem::new("fnd-pcc", WorkHead::Foundation, format!("PCC {} below raft", g.pcc.label()), fl, pcc, Unit::M3, Confidence::Derived,
                    Derivation::new("raft area × PCC thickness").input("raft area", area, "m²").input("thickness", fnd.pcc_thickness, "m"))
                    .with(ctx.concrete(g.pcc, pcc)),
            );
            let (steel, kg) = ctx.steel("raft", vol, ctx.r.steel_seismic_factor);
            let mut mats = ctx.concrete(g.footing, vol);
            mats.extend(steel);
            mats.push(ctx.mq("formwork_conventional", perimeter * s.raft_thickness, Unit::M2));
            acc.push(
                BoqItem::new("fnd-raft", WorkHead::Foundation, format!("RCC raft {} mm thick, {}", (s.raft_thickness * 1000.0).round(), g.footing.label()), fl, vol, Unit::M3, Confidence::Estimated,
                    Derivation::new("(footprint + perimeter × projection) × raft thickness")
                        .input("footprint", footprint, "m²").input("projection", fnd.raft_projection, "m").input("thickness", s.raft_thickness, "m").input("steel", kg, "kg"))
                    .with(mats),
            );
            let (cb, cd) = (s.column_width, s.column_depth);
            column_stubs(ctx, n_cols * cb * cd * b.plinth_height, n_cols * 2.0 * (cb + cd) * b.plinth_height, n_cols, acc, fl);
        }
        FoundationType::Pile => {
            let npc = s.piles_per_column.max(1) as f64;
            let n_piles = n_cols * npc;
            let d = s.pile_diameter;
            let pile_vol = n_piles * PI * d * d / 4.0 * s.pile_depth;
            let (steel, kg) = ctx.steel("pile", pile_vol, 1.0);
            let mut mats = ctx.concrete(g.footing, pile_vol);
            mats.extend(steel);
            mats.push(ctx.mq("pile_boring", n_piles * s.pile_depth, Unit::M));
            acc.push(
                BoqItem::new("fnd-piles", WorkHead::Foundation, format!("Bored cast-in-situ piles Ø{} mm, {} m deep ({} nos)", (d * 1000.0).round(), s.pile_depth, n_piles), fl, pile_vol, Unit::M3, Confidence::Estimated,
                    Derivation::new("columns × piles per column × π d²/4 × depth").input("piles", n_piles, "nos").input("diameter", d, "m").input("depth", s.pile_depth, "m").input("steel", kg, "kg").reference("IS 2911 (Part 1/Sec 2)"))
                    .with(mats),
            );
            let per_row = npc.sqrt().ceil();
            let rows = (npc / per_row).ceil();
            let (cx, cy) = if npc <= 1.0 { (d + 0.3, d + 0.3) } else { (3.0 * d * per_row, 3.0 * d * rows.max(1.0)) };
            let cap_d = (1.5 * d + 0.1).max(0.6);
            let cap = n_cols * cx * cy * cap_d;
            let (steel, _) = ctx.steel("pile_cap", cap, 1.0);
            let mut mats = ctx.concrete(g.footing, cap);
            mats.extend(steel);
            mats.push(ctx.mq("formwork_conventional", n_cols * 2.0 * (cx + cy) * cap_d, Unit::M2));
            acc.push(
                BoqItem::new("fnd-pile-caps", WorkHead::Foundation, format!("RCC pile caps {:.2} × {:.2} × {:.2} m", cx, cy, cap_d), fl, cap, Unit::M3, Confidence::Estimated,
                    Derivation::new("columns × cap length × width × depth (3d spacing)").input("columns", n_cols, "nos"))
                    .with(mats),
            );
            let exc = n_cols * (cx + 0.6) * (cy + 0.6) * (cap_d + 0.3);
            acc.push(
                BoqItem::new("earth-pilecap-excavation", WorkHead::Earthwork, "Excavation for pile caps", fl, exc, Unit::M3, Confidence::Estimated,
                    Derivation::new("columns × (cap + 0.6)² × (cap depth + 0.3)").input("columns", n_cols, "nos"))
                    .with(vec![ctx.mq("earthwork_excavation", exc, Unit::M3)]),
            );
            let (cb, cd) = (s.column_width, s.column_depth);
            let h = s.foundation_depth.min(1.0) + b.plinth_height;
            column_stubs(ctx, n_cols * cb * cd * h, n_cols * 2.0 * (cb + cd) * h, n_cols, acc, fl);
        }
    }

    // Plinth beams along load-carrying walls of the ground plan (frame buildings).
    if ctx.r.has_frame || ctx.r.system == StructuralSystem::SteelPeb {
        let gpi = ground_idx_plan(ctx, ground_idx);
        let len = beam_line_length(ctx, gpi);
        let vol = len * s.plinth_beam_width * s.plinth_beam_depth;
        let (steel, kg) = ctx.steel("plinth_beam", vol, ctx.r.steel_seismic_factor);
        let mut mats = ctx.concrete(g.beam, vol);
        mats.extend(steel);
        mats.push(ctx.mq("formwork_conventional", len * (2.0 * s.plinth_beam_depth + s.plinth_beam_width), Unit::M2));
        acc.push(
            BoqItem::new("fnd-plinth-beam", WorkHead::Foundation, format!("RCC plinth beams {}×{} mm, {}", (s.plinth_beam_width * 1000.0).round(), (s.plinth_beam_depth * 1000.0).round(), g.beam.label()), fl, vol, Unit::M3, Confidence::Derived,
                Derivation::new("length of external + internal walls (net) × width × depth").input("length", len, "m").input("width", s.plinth_beam_width, "m").input("depth", s.plinth_beam_depth, "m").input("steel", kg, "kg"))
                .with(mats)
                .plan(&ctx.plans[gpi].id),
        );
    }
}

/// Isolated / combined footings, one per column, from the structural model's
/// footing schedule (each sized for the load its column carries).
fn footings_by_column(ctx: &Ctx, acc: &mut Acc, fl: &str) {
    let s = &ctx.i.structure;
    let b = &ctx.i.building;
    let g = &ctx.r.grades;
    let fnd = &ctx.n.foundation;
    let st = &ctx.st;
    let combined = if s.foundation == FoundationType::Combined { 1.15 } else { 1.0 };
    let n = st.footings.len() as f64;
    let cols: Vec<(f64, f64)> = st.floors.iter().find(|f| f.columns.iter().any(|c| st.footings.iter().any(|x| x.column_id == c.id)))
        .map(|f| f.columns.iter().map(|c| (c.width, c.depth)).collect()).unwrap_or_default();
    let (mut vol, mut pcc, mut exc, mut fw, mut stub_below) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for f in &st.footings {
        vol += f.length * f.breadth * f.depth;
        let (pl, pb) = (f.length + 2.0 * fnd.pcc_offset, f.breadth + 2.0 * fnd.pcc_offset);
        pcc += pl * pb * fnd.pcc_thickness;
        exc += (pl + 2.0 * fnd.working_space) * (pb + 2.0 * fnd.working_space) * s.foundation_depth;
        fw += 2.0 * (f.length + f.breadth) * f.depth;
        stub_below += (s.foundation_depth - fnd.pcc_thickness - f.depth).max(0.0);
    }
    let (vol, pcc, exc, fw) = (vol * combined, pcc * combined, exc * combined, fw * combined);
    let col_area: f64 = if cols.is_empty() { n * s.column_width * s.column_depth } else { cols.iter().map(|(w, d)| w * d).sum() };
    let avg_col = col_area / n.max(1.0);
    let stub = avg_col * (stub_below + n * b.plinth_height);
    let backfill = (exc - pcc - vol - avg_col * stub_below).max(0.0);
    let schedule = st.footing_types.iter().map(|t| format!("{} {:.2}×{:.2}×{:.2} m ×{}", t.mark, t.length, t.breadth, t.depth, t.count)).collect::<Vec<_>>().join(", ");
    let max_load = st.footings.iter().map(|f| f.load_kn).fold(0.0, f64::max);
    let min_load = st.footings.iter().map(|f| f.load_kn).fold(f64::INFINITY, f64::min);

    acc.push(
        BoqItem::new("earth-footing-excavation", WorkHead::Earthwork, "Excavation for footings incl. working space", fl, exc, Unit::M3, Confidence::Derived,
            Derivation::new("Σ per footing (footing + 2 × PCC offset + 2 × working space)² × foundation depth")
                .input("footings", n, "nos").input("depth", s.foundation_depth, "m").input("working space", fnd.working_space, "m"))
            .with(vec![ctx.mq("earthwork_excavation", exc, Unit::M3)]),
    );
    acc.push(
        BoqItem::new("earth-backfill", WorkHead::Earthwork, "Backfilling with excavated earth in layers, compacted", fl, backfill, Unit::M3, Confidence::Derived,
            Derivation::new("excavation − PCC − footings − column stubs below ground").input("excavation", exc, "m³"))
            .with(vec![ctx.mq("earth_backfill", backfill, Unit::M3)]),
    );
    acc.push(
        BoqItem::new("fnd-pcc", WorkHead::Foundation, format!("PCC {} below footings, {} mm", g.pcc.label(), (fnd.pcc_thickness * 1000.0).round()), fl, pcc, Unit::M3, Confidence::Derived,
            Derivation::new("Σ per footing (L + 2 × offset) × (B + 2 × offset) × thickness").input("footings", n, "nos").input("thickness", fnd.pcc_thickness, "m"))
            .with(ctx.concrete(g.pcc, pcc)),
    );
    let (steel, kg) = ctx.steel("footing", vol, 1.0);
    let mut mats = ctx.concrete(g.footing, vol);
    mats.extend(steel);
    mats.push(ctx.mq("formwork_conventional", fw, Unit::M2));
    acc.push(
        BoqItem::new(
            "fnd-footings",
            WorkHead::Foundation,
            format!("RCC {} footings, {} – {} types: {}", if s.foundation == FoundationType::Combined { "combined" } else { "isolated" }, g.footing.label(), st.footing_types.len(), schedule),
            fl, vol, Unit::M3, Confidence::Derived,
            Derivation::new("per column: load P = tributary floor area ÷ Σ tributary × total floor area × load intensity; footing area = 1.1 P ÷ SBC (rounded up to 150 mm); depth = 0.3 + 0.12 × side")
                .input("footings", n, "nos").input("total floor area", st.total_floor_area, "m²").input("load intensity", st.load_kn_m2_per_storey, "kN/m²")
                .input("SBC", st.sbc_kn_m2, "kN/m²").input("lightest column load", min_load, "kN").input("heaviest column load", max_load, "kN").input("steel", kg, "kg")
                .reference("IS 456 cl. 34").reference("IS 1904"),
        )
        .with(mats),
    );
    let col_girth: f64 = if cols.is_empty() { n * 2.0 * (s.column_width + s.column_depth) } else { cols.iter().map(|(w, d)| 2.0 * (w + d)).sum() };
    column_stubs(ctx, stub, col_girth / n.max(1.0) * (stub_below + n * b.plinth_height), n, acc, fl);
}

fn ground_idx_plan(ctx: &Ctx, storey_idx: usize) -> usize {
    ctx.r.storeys[storey_idx].plan_index
}

fn column_stubs(ctx: &Ctx, vol: f64, formwork: f64, n_cols: f64, acc: &mut Acc, fl: &str) {
    let g = ctx.r.grades.column;
    let (steel, _) = ctx.steel("column", vol, ctx.r.steel_seismic_factor);
    let mut mats = ctx.concrete(g, vol);
    mats.extend(steel);
    mats.push(ctx.mq("formwork_conventional", formwork, Unit::M2));
    acc.push(
        BoqItem::new("fnd-column-stubs", WorkHead::Foundation, format!("RCC column stubs from footing to plinth, {}", g.label()), fl, vol, Unit::M3, Confidence::Estimated,
            Derivation::new("columns × section × (depth below ground to footing top + plinth height)").input("columns", n_cols, "nos"))
            .with(mats),
    );
}

fn strip_foundation(ctx: &Ctx, pi: usize, acc: &mut Acc) {
    let s = &ctx.i.structure;
    let fnd = &ctx.n.foundation;
    let st = &ctx.n.structure;
    let m = &ctx.metrics[pi];
    let fl = "Foundation";
    let len: f64 = m.walls.iter().filter(|w| w.kind != WallKind::Partition).map(|w| w.net_length).sum();
    let w = st.strip_footing_width;
    let exc = len * (w + 2.0 * fnd.working_space) * s.foundation_depth;
    let pcc = len * w * 0.15;
    let rcc = len * w * 0.25;
    let t_wall = m.external_thickness.max(0.23);
    let fnd_masonry = len * (t_wall + 0.115) * (s.foundation_depth - 0.4 + ctx.i.building.plinth_height).max(0.3);
    acc.push(
        BoqItem::new("earth-strip-excavation", WorkHead::Earthwork, "Trench excavation for strip foundation", fl, exc, Unit::M3, Confidence::Estimated,
            Derivation::new("wall length × (footing width + 2 × working space) × depth").input("length", len, "m").input("depth", s.foundation_depth, "m"))
            .with(vec![ctx.mq("earthwork_excavation", exc, Unit::M3)]),
    );
    acc.push(
        BoqItem::new("fnd-pcc", WorkHead::Foundation, format!("PCC {} bed for strip foundation, 150 mm", ctx.r.grades.pcc.label()), fl, pcc, Unit::M3, Confidence::Estimated,
            Derivation::new("wall length × width × 0.15").input("length", len, "m").input("width", w, "m"))
            .with(ctx.concrete(ctx.r.grades.pcc, pcc)),
    );
    let (steel, _) = ctx.steel("footing", rcc, 1.0);
    let mut mats = ctx.concrete(ctx.r.grades.footing, rcc);
    mats.extend(steel);
    acc.push(
        BoqItem::new("fnd-strip-rcc", WorkHead::Foundation, "RCC strip footing 250 mm", fl, rcc, Unit::M3, Confidence::Estimated,
            Derivation::new("wall length × width × 0.25").input("length", len, "m")).with(mats),
    );
    let mats = crate::finishes::masonry_materials(ctx, ctx.i.materials.external_masonry.clone(), t_wall, fnd_masonry);
    acc.push(
        BoqItem::new("fnd-masonry", WorkHead::Foundation, "Foundation & plinth masonry", fl, fnd_masonry, Unit::M3, Confidence::Estimated,
            Derivation::new("wall length × (wall thickness + 115 mm offset) × (depth − 0.4 + plinth height)").input("length", len, "m"))
            .with(mats),
    );
    let backfill = (exc - pcc - rcc - fnd_masonry * 0.7).max(0.0);
    acc.push(
        BoqItem::new("earth-backfill", WorkHead::Earthwork, "Backfilling with excavated earth", fl, backfill, Unit::M3, Confidence::Estimated,
            Derivation::new("excavation − PCC − footing − masonry below ground").input("excavation", exc, "m³"))
            .with(vec![ctx.mq("earth_backfill", backfill, Unit::M3)]),
    );
    if ctx.r.site.seismic_zone >= 3 {
        let t = m.external_thickness.max(0.2);
        let vol = len * t * st.seismic_band_depth;
        let (steel, _) = ctx.steel("seismic_band", vol, 1.0);
        let mut mats = ctx.concrete(ctx.r.grades.lintel, vol);
        mats.extend(steel);
        acc.push(
            BoqItem::new("fnd-plinth-band", WorkHead::Foundation, "RCC plinth band (IS 4326)", fl, vol, Unit::M3, Confidence::Derived,
                Derivation::new("wall length × thickness × band depth").input("length", len, "m").reference("IS 4326")).with(mats),
        );
    }
}

/// Columns, beams, slab, lintels, sunshades and staircases of one storey.
pub(crate) fn superstructure(ctx: &Ctx, st: &Storey, acc: &mut Acc, issues: &mut Vec<Issue>) {
    let pi = st.plan_index;
    let plan: &FloorPlan = &ctx.plans[pi];
    let m = &ctx.metrics[pi];
    let s = &ctx.i.structure;
    let g = &ctx.r.grades;
    let fl = ctx.floor_label(pi);
    let pid = plan.id.as_str();
    let h = st.height;
    let seismic = ctx.r.steel_seismic_factor;

    if ctx.r.system == StructuralSystem::SteelPeb {
        if st.kind == StoreyKind::Ground || st.is_top {
            if st.is_top {
                let area = m.built_up_area;
                let kg = area * ctx.n.structure.peb_steel_kg_m2;
                acc.push(
                    BoqItem::new("rcc-peb-steel", WorkHead::RccFrame, "Pre-engineered structural steel frame (supply & erection)", fl.clone(), kg, Unit::Kg, Confidence::Estimated,
                        Derivation::new("covered area × kg/m²").input("area", area, "m²").input("kg per m²", ctx.n.structure.peb_steel_kg_m2, "kg/m²"))
                        .with(vec![ctx.mq("structural_steel", kg, Unit::Kg)]).plan(pid),
                );
                let sheet = area * ctx.n.structure.roof_sheeting_factor;
                acc.push(
                    BoqItem::new("rcc-roof-sheeting", WorkHead::RccFrame, "Profiled metal roof sheeting incl. laps", fl.clone(), sheet, Unit::M2, Confidence::Estimated,
                        Derivation::new("covered area × slope & lap factor").input("area", area, "m²"))
                        .with(vec![ctx.mq("roof_sheeting", sheet, Unit::M2)]).plan(pid),
                );
            }
        }
        lintels(ctx, st, acc);
        return;
    }

    // RCC walls (aluminium formwork) replace masonry, columns and beams.
    if ctx.r.walls_are_rcc {
        let mut vol = 0.0;
        let mut area = 0.0;
        for wm in &m.walls {
            let w = plan.wall(&wm.id).unwrap();
            if st.kind == StoreyKind::Basement && w.kind == WallKind::External {
                continue; // measured as the retaining wall
            }
            let t = if (0.1..=0.3).contains(&w.thickness) { w.thickness } else { s.rcc_wall_thickness };
            let wh = w.height.unwrap_or(h - s.slab_thickness);
            let openings: f64 = plan.openings.iter().filter(|o| o.wall_id == w.id).map(|o| {
                let d = ctx.opening_dims(o);
                d.width * d.height.min(wh)
            }).sum();
            let face = (wm.net_length * wh - openings).max(0.0);
            area += face;
            vol += face * t;
        }
        let (steel, kg) = ctx.steel("rcc_wall", vol, seismic);
        let mut mats = ctx.concrete(g.column, vol);
        mats.extend(steel);
        mats.push(ctx.mq("formwork_aluminium", area * 2.0, Unit::M2));
        acc.push(
            BoqItem::new(format!("rcc-walls-{pid}"), WorkHead::RccFrame, format!("RCC load-bearing walls (aluminium formwork), {}", g.column.label()), fl.clone(), vol, Unit::M3, Confidence::Derived,
                Derivation::new("Σ wall net length × clear height × thickness − openings").input("wall face area", area, "m²").input("steel", kg, "kg"))
                .with(mats).plan(pid),
        );
    } else if ctx.r.has_frame {
        let (cols, est) = columns(ctx, pi);
        let vol: f64 = cols.iter().map(|(b, d)| b * d * h).sum();
        let fw: f64 = cols.iter().map(|(b, d)| 2.0 * (b + d) * h).sum();
        let (steel, kg) = ctx.steel("column", vol, seismic * ctx.r.column_steel_height_factor);
        let mut mats = ctx.concrete(g.column, vol);
        mats.extend(steel);
        mats.push(ctx.mq("formwork_conventional", fw, Unit::M2));
        acc.push(
            BoqItem::new(format!("rcc-columns-{pid}"), WorkHead::RccFrame, format!("RCC columns, {} ({} nos per floor{})", g.column.label(), cols.len(), if est { ", estimated count" } else if ctx.st.floor(pid).is_some_and(|f| f.auto) { ", auto layout" } else { "" }), fl.clone(), vol, Unit::M3,
                if est { Confidence::Estimated } else { Confidence::Derived },
                Derivation::new("Σ column b × d × floor height").input("columns", cols.len() as f64, "nos").input("floor height", h, "m").input("steel", kg, "kg").reference("IS 456"))
                .with(mats).plan(pid),
        );

        let len = beam_line_length(ctx, pi);
        let bw = s.beam_width.unwrap_or(m.external_thickness.max(0.2));
        let below = (s.beam_depth - s.slab_thickness).max(0.0);
        let vol = len * bw * below;
        let (steel, kg) = ctx.steel("beam", vol, seismic);
        let mut mats = ctx.concrete(g.beam, vol);
        mats.extend(steel);
        mats.push(ctx.mq("formwork_conventional", len * (bw + 2.0 * below), Unit::M2));
        acc.push(
            BoqItem::new(format!("rcc-beams-{pid}"), WorkHead::RccFrame, format!("RCC beams {}×{} mm (below slab), {}", (bw * 1000.0).round(), (s.beam_depth * 1000.0).round(), g.beam.label()), fl.clone(), vol, Unit::M3, Confidence::Derived,
                Derivation::new("beam lines (net length of external + internal walls) × width × (beam depth − slab)")
                    .input("beam length", len, "m").input("width", bw, "m").input("depth below slab", below, "m").input("steel", kg, "kg"))
                .with(mats).plan(pid),
        );
    } else if ctx.r.system == StructuralSystem::LoadBearing && ctx.r.site.seismic_zone >= 3 {
        let len = beam_line_length(ctx, pi);
        let t = m.external_thickness.max(0.2);
        let vol = len * t * ctx.n.structure.seismic_band_depth;
        let (steel, _) = ctx.steel("seismic_band", vol, 1.0);
        let mut mats = ctx.concrete(g.lintel, vol);
        mats.extend(steel);
        acc.push(
            BoqItem::new(format!("rcc-lintel-band-{pid}"), WorkHead::RccFrame, "RCC lintel band (IS 4326)", fl.clone(), vol, Unit::M3, Confidence::Derived,
                Derivation::new("wall length × thickness × band depth").input("length", len, "m").reference("IS 4326")).with(mats).plan(pid),
        );
    }

    // Slab over this storey.
    let over = ctx.slab_over(st);
    let area = over.net;
    if area > 0.0 {
        let vol = area * s.slab_thickness;
        let (steel, kg) = ctx.steel("slab", vol, 1.0);
        let mut mats = ctx.concrete(g.slab, vol);
        mats.extend(steel);
        let fw_code = if ctx.r.walls_are_rcc { "formwork_aluminium" } else { "formwork_conventional" };
        // soffit between the walls, less the openings; beam soffits are with the beams
        let soffit = (over.gross - m.wall_footprint_area - over.voids).max(0.0);
        mats.push(ctx.mq(fw_code, soffit, Unit::M2));
        acc.push(
            BoqItem::new(format!("rcc-slab-{pid}"), WorkHead::RccFrame, format!("RCC slab {} mm, {}", (s.slab_thickness * 1000.0).round(), g.slab.label()), fl.clone(), vol, Unit::M3, Confidence::Derived,
                Derivation::new("(floor area covered or carried above − stair, lift and duct openings) × slab thickness").input("floor area", over.gross, "m²").input("openings", over.voids, "m²").input("thickness", s.slab_thickness, "m").input("steel", kg, "kg"))
                .with(mats).plan(pid),
        );
    }

    if !ctx.r.walls_are_rcc && !(ctx.r.system == StructuralSystem::LoadBearing && ctx.r.site.seismic_zone >= 3) {
        lintels(ctx, st, acc);
    }
    sunshades(ctx, st, acc);

    if plan.staircases > 0 {
        let n = plan.staircases as f64;
        let k = h / 3.0;
        let vol = n * ctx.n.structure.staircase_m3_per_storey * k;
        let (steel, _) = ctx.steel("staircase", vol, 1.0);
        let mut mats = ctx.concrete(g.slab, vol);
        mats.extend(steel);
        mats.push(ctx.mq("formwork_conventional", n * ctx.n.structure.staircase_formwork_m2_per_storey * k, Unit::M2));
        acc.push(
            BoqItem::new(format!("rcc-stairs-{pid}"), WorkHead::RccFrame, format!("RCC dog-legged staircase ({} nos)", plan.staircases), fl.clone(), vol, Unit::M3, Confidence::Estimated,
                Derivation::new("staircases × concrete per storey × (floor height ÷ 3.0)").input("staircases", n, "nos").input("m³ per storey", ctx.n.structure.staircase_m3_per_storey, "m³"))
                .with(mats).plan(pid),
        );
    } else if st.kind == StoreyKind::Ground && ctx.r.total_storeys > 1 && !issues.iter().any(|x| x.code == "frame.no_staircase") {
        issues.push(Issue::warn("frame.no_staircase", "Multi-storey building but no staircase set on any plan – set 'staircases' on the plans."));
    }
}

fn lintels(ctx: &Ctx, st: &Storey, acc: &mut Acc) {
    let pi = st.plan_index;
    let plan = &ctx.plans[pi];
    let s = &ctx.i.structure;
    let mut vol = 0.0;
    let mut fw = 0.0;
    let mut count = 0.0;
    for o in &plan.openings {
        let Some(w) = plan.wall(&o.wall_id) else { continue };
        let d = ctx.opening_dims(o);
        let l = d.width + 2.0 * s.lintel_bearing;
        vol += l * w.thickness * s.lintel_depth;
        fw += d.width * w.thickness + 2.0 * l * s.lintel_depth;
        count += 1.0;
    }
    if vol <= 0.0 {
        return;
    }
    let g = ctx.r.grades.lintel;
    let (steel, _) = ctx.steel("lintel", vol, 1.0);
    let mut mats = ctx.concrete(g, vol);
    mats.extend(steel);
    mats.push(ctx.mq("formwork_conventional", fw, Unit::M2));
    acc.push(
        BoqItem::new(format!("rcc-lintels-{}", plan.id), WorkHead::RccFrame, format!("RCC lintels over openings, {} mm deep, {}", (s.lintel_depth * 1000.0).round(), g.label()), ctx.floor_label(pi), vol, Unit::M3, Confidence::Measured,
            Derivation::new("Σ (opening width + 2 × bearing) × wall thickness × lintel depth").input("openings", count, "nos").input("bearing", s.lintel_bearing, "m").input("depth", s.lintel_depth, "m"))
            .with(mats).plan(&plan.id),
    );
}

fn sunshades(ctx: &Ctx, st: &Storey, acc: &mut Acc) {
    let s = &ctx.i.structure;
    if !s.provide_sunshades {
        return;
    }
    let pi = st.plan_index;
    let plan = &ctx.plans[pi];
    let ns = &ctx.n.structure;
    let mut area = 0.0;
    for o in &plan.openings {
        let Some(w) = plan.wall(&o.wall_id) else { continue };
        if w.kind != WallKind::External || !matches!(o.kind, geometry::OpeningKind::Window | geometry::OpeningKind::Door | geometry::OpeningKind::SlidingDoor) {
            continue;
        }
        let d = ctx.opening_dims(o);
        area += (d.width + 2.0 * ns.sunshade_extra_each_side) * s.sunshade_projection;
    }
    if area <= 0.0 {
        return;
    }
    let vol = area * ns.sunshade_thickness_avg;
    let g = ctx.r.grades.lintel;
    let (steel, _) = ctx.steel("sunshade", vol, 1.0);
    let mut mats = ctx.concrete(g, vol);
    mats.extend(steel);
    mats.push(ctx.mq("formwork_conventional", area, Unit::M2));
    acc.push(
        BoqItem::new(format!("rcc-sunshades-{}", plan.id), WorkHead::RccFrame, format!("RCC sunshades (chajja) {} mm projection", (s.sunshade_projection * 1000.0).round()), ctx.floor_label(pi), vol, Unit::M3, Confidence::Derived,
            Derivation::new("Σ (opening width + 2 × extra) × projection × average thickness").input("plan area", area, "m²").input("avg thickness", ns.sunshade_thickness_avg, "m"))
            .with(mats).plan(&plan.id),
    );
}
