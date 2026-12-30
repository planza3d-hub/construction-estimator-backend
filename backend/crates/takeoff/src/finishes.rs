//! Masonry, plaster, painting, flooring, waterproofing, doors & windows.

use std::collections::BTreeMap;

use geometry::{OpeningKind, RoomKind, WallKind};
use intake::{FlooringMaterial, InteriorPaint, MasonrySpec, MasonryUnit};
use norms::{Bedding, Bonding};
use rules::{Storey, StoreyKind};
use shared::{Confidence, Derivation, Unit, ceil_count};

use crate::{Acc, BoqItem, Ctx, MaterialQty, WorkHead};

fn masonry_spec(ctx: &Ctx, kind: WallKind) -> MasonrySpec {
    let m = &ctx.i.materials;
    match kind {
        WallKind::External => m.external_masonry.clone(),
        WallKind::Internal => m.internal_masonry.clone(),
        WallKind::Partition => m.partition_masonry.clone(),
    }
}

/// Units + mortar/adhesive for `vol` m³ of masonry `t` m thick.
pub(crate) fn masonry_materials(ctx: &Ctx, spec: MasonrySpec, t: f64, vol: f64) -> Vec<MaterialQty> {
    let Some(norm) = ctx.n.masonry.get(&spec.unit) else { return vec![] };
    let size = spec.size_mm.unwrap_or(norm.size_mm);
    let (l, h, w) = (size[0] / 1000.0, size[1] / 1000.0, size[2] / 1000.0);
    let j = norm.joint_mm / 1000.0;
    let is_block = !matches!(spec.unit, MasonryUnit::RedClayBrick | MasonryUnit::FlyAshBrick);
    let single_leaf = is_block || t < 1.5 * (w + j);
    let w_eff = if is_block { t } else { w };
    let count = if single_leaf { (vol / t) / ((l + j) * (h + j)) } else { vol / ((l + j) * (h + j) * (w + j)) };
    let unit_vol = count * l * h * w_eff;

    let mut out = Vec::new();
    let mut main = if norm.priced_per_m3 {
        let mut m = ctx.mq(&norm.material_code, unit_vol, Unit::M3);
        m.alt_quantity = Some(count);
        m.alt_unit = Some(Unit::Nos);
        m
    } else {
        ctx.mq(&norm.material_code, count, Unit::Nos)
    };
    main.tag = Some(format!("{}×{}×{} mm", size[0], size[1], if is_block { (t * 1000.0).round() } else { size[2] }));
    out.push(main);
    match norm.bonding {
        Bonding::CementMortar => {
            let wet = (vol - unit_vol).max(0.0) * (1.0 + ctx.n.mortar.extra_fraction);
            out.extend(ctx.mortar(wet, ctx.i.materials.mortar_ratio, ctx.n.mortar.dry_factor));
        }
        Bonding::ThinBedAdhesive { adhesive_kg_per_m3 } => {
            out.push(ctx.mq("aac_adhesive", vol * adhesive_kg_per_m3, Unit::Kg));
        }
    }
    out
}

fn wall_height(ctx: &Ctx, st: &Storey, kind: WallKind, own: Option<f64>) -> f64 {
    if let Some(h) = own {
        return h;
    }
    let s = &ctx.i.structure;
    if ctx.r.has_frame && kind != WallKind::Partition { st.height - s.beam_depth } else { st.height - s.slab_thickness }
}

pub(crate) fn masonry(ctx: &Ctx, st: &Storey, acc: &mut Acc) {
    if ctx.r.walls_are_rcc {
        return;
    }
    let pi = st.plan_index;
    let plan = &ctx.plans[pi];
    let m = &ctx.metrics[pi];
    let s = &ctx.i.structure;
    // group: (kind, thickness mm) → (volume, gross, openings deducted, lintels deducted, length)
    let mut groups: BTreeMap<(u8, i64), [f64; 5]> = BTreeMap::new();
    for wm in &m.walls {
        let w = plan.wall(&wm.id).unwrap();
        if st.kind == StoreyKind::Basement && w.kind == WallKind::External {
            continue; // measured as the RCC retaining wall
        }
        let mut hw = wall_height(ctx, st, w.kind, w.height);
        // load-bearing walls in zone III+ carry an RCC band (measured with the RCC)
        if ctx.r.system == intake::StructuralSystem::LoadBearing && ctx.r.site.seismic_zone >= 3 && w.kind != WallKind::Partition && w.height.is_none() {
            hw -= ctx.n.structure.seismic_band_depth;
        }
        let gross = wm.net_length * hw * w.thickness;
        let mut open = 0.0;
        let mut lint = 0.0;
        for o in plan.openings.iter().filter(|o| o.wall_id == w.id) {
            let d = ctx.opening_dims(o);
            let a = d.width * d.height.min(hw - d.sill).max(0.0);
            if a > 0.1 {
                open += a * w.thickness; // IS 1200 (Part 3): deduct openings > 0.1 m²
            }
            if !(ctx.r.system == intake::StructuralSystem::LoadBearing && ctx.r.site.seismic_zone >= 3) {
                lint += (d.width + 2.0 * s.lintel_bearing) * s.lintel_depth * w.thickness;
            }
        }
        let k = match w.kind {
            WallKind::External => 0,
            WallKind::Internal => 1,
            WallKind::Partition => 2,
        };
        let e = groups.entry((k, (w.thickness * 1000.0).round() as i64)).or_insert([0.0; 5]);
        e[0] += (gross - open - lint).max(0.0);
        e[1] += gross;
        e[2] += open;
        e[3] += lint;
        e[4] += wm.net_length;
    }
    for ((k, t_mm), [vol, gross, open, lint, len]) in groups {
        let kind = [WallKind::External, WallKind::Internal, WallKind::Partition][k as usize];
        let spec = masonry_spec(ctx, kind);
        let t = t_mm as f64 / 1000.0;
        let mats = masonry_materials(ctx, spec.clone(), t, vol);
        let bond = match ctx.n.masonry.get(&spec.unit).map(|n| n.bonding) {
            Some(Bonding::ThinBedAdhesive { .. }) => "thin-bed adhesive".to_string(),
            _ => format!("CM 1:{}", ctx.i.materials.mortar_ratio),
        };
        let kind_label = ["external", "internal", "partition"][k as usize];
        acc.push(
            BoqItem::new(
                format!("mas-{}-{}-{}", kind_label, t_mm, plan.id),
                WorkHead::Masonry,
                format!("{t_mm} mm {kind_label} wall – {} in {bond}", spec.unit.label()),
                ctx.floor_label(pi),
                vol,
                Unit::M3,
                Confidence::Derived,
                Derivation::new("Σ net wall length × wall height × thickness − openings > 0.1 m² − lintels")
                    .input("net length", len, "m")
                    .input("gross volume", gross, "m³")
                    .input("openings", open, "m³")
                    .input("lintels", lint, "m³")
                    .reference("IS 1200 (Part 3)"),
            )
            .with(mats)
            .plan(&plan.id),
        );
    }
}

/// IS 1200 (Part 12) plaster deduction for an opening of area `a`, for one of
/// the two faces of the wall. 0.5–3 m² is deducted for one face only, i.e. half
/// on each side (also when the two sides get different plaster and the reveals
/// are equal). Returns (deduction, jamb addition) for this face.
fn plaster_rule(ctx: &Ctx, a: f64, jamb_area: f64) -> (f64, f64) {
    let p = &ctx.n.plaster;
    if a <= p.no_deduction_upto_m2 {
        (0.0, 0.0)
    } else if a <= p.one_face_upto_m2 {
        (a / 2.0, 0.0)
    } else {
        (a, jamb_area / 2.0)
    }
}

/// Wall-face area missing in a room because some of its walls are lower than
/// the ceiling (balcony parapets).
fn low_wall_gap(plan: &geometry::FloorPlan, room_id: &str, hc: f64) -> f64 {
    let low: Vec<_> = plan.walls.iter().filter_map(|w| w.height.filter(|h| *h < hc).map(|h| (w, h))).collect();
    let Some(r) = plan.rooms.iter().find(|r| r.id == room_id).filter(|_| !low.is_empty()) else { return 0.0 };
    let n = r.polygon.len();
    (0..n)
        .map(|k| {
            let (a, b) = (r.polygon[k], r.polygon[(k + 1) % n]);
            let (mid, len) = (a.add(b).scale(0.5), a.dist(b));
            low.iter()
                .find(|(w, _)| {
                    let (t, d) = geometry::primitives::project(mid, w.start, w.end);
                    d <= w.thickness / 2.0 + 0.03 && t >= 0.0 && t <= w.length() && w.dir().cross(b.sub(a).unit()).abs() < 0.05
                })
                .map_or(0.0, |(_, h)| len * (hc - h))
        })
        .sum()
}

pub(crate) fn plaster_and_paint(ctx: &Ctx, st: &Storey, acc: &mut Acc) {
    let pi = st.plan_index;
    let plan = &ctx.plans[pi];
    let m = &ctx.metrics[pi];
    let s = &ctx.i.structure;
    let f = &ctx.i.finishes;
    let fl = ctx.floor_label(pi);
    let pid = plan.id.as_str();
    let hc = st.height - s.slab_thickness;

    // ── internal wall faces ──
    let mut internal = 0.0;
    let mut tiled = 0.0; // dado + skirting (not painted)
    let mut ceiling = 0.0;
    let opening_area = |oid: &str| -> Option<(f64, f64, bool, f64)> {
        let o = plan.openings.iter().find(|o| o.id == oid)?;
        let w = plan.wall(&o.wall_id)?;
        let d = ctx.opening_dims(o);
        let a = d.width * d.height.min(hc - d.sill).max(0.0);
        let jamb = (2.0 * d.height + d.width) * w.thickness;
        Some((a, jamb, w.kind == WallKind::External, d.width))
    };
    if !m.rooms.is_empty() {
        for r in m.rooms.iter().filter(|r| !r.kind.is_open()) {
            let mut face = r.perimeter * hc - low_wall_gap(plan, &r.id, hc);
            let mut door_w = 0.0;
            for oid in &r.opening_ids {
                let Some((a, jamb, _, w)) = opening_area(oid) else { continue };
                let (ded, add) = plaster_rule(ctx, a, jamb);
                face += add - ded;
                if plan.openings.iter().any(|o| &o.id == oid && matches!(o.kind, OpeningKind::Door | OpeningKind::SlidingDoor | OpeningKind::Opening)) {
                    door_w += w;
                }
            }
            internal += face.max(0.0);
            ceiling += r.area;
            if r.kind.is_wet() {
                tiled += (r.perimeter - door_w).max(0.0) * f.toilet_dado_height.min(hc);
            } else if r.kind == RoomKind::Kitchen {
                tiled += f.kitchen_platform_length * f.kitchen_dado_height + (r.perimeter - door_w).max(0.0) * f.skirting_height;
            } else {
                tiled += (r.perimeter - door_w).max(0.0) * f.skirting_height;
            }
        }
    } else {
        for wm in &m.walls {
            let faces = if wm.kind == WallKind::External { 1.0 } else { 2.0 };
            internal += wm.net_length * hc * faces;
        }
        for o in &plan.openings {
            let Some((a, jamb, ext, _)) = opening_area(&o.id) else { continue };
            let faces = if ext { 1.0 } else { 2.0 };
            let (ded, add) = plaster_rule(ctx, a, jamb);
            internal += (add - ded) * faces;
        }
        ceiling = m.carpet_area;
        tiled = internal * 0.04;
    }

    // ── external face ──
    // parapets of balconies are lower than the storey
    let mut external = m.external_face_length * st.height - m.low_external.iter().map(|(l, h)| l * (st.height - h).max(0.0)).sum::<f64>();
    if st.kind == StoreyKind::Ground {
        external += m.external_face_length * ctx.i.building.plinth_height;
    }
    for o in &plan.openings {
        let Some((a, jamb, ext, _)) = opening_area(&o.id) else { continue };
        if ext {
            let (ded, add) = plaster_rule(ctx, a, jamb);
            external += add - ded;
        }
    }
    if st.kind == StoreyKind::Basement {
        external = 0.0;
    }

    let p = &ctx.i.materials.plaster;
    let pn = &ctx.n.plaster;
    let deriv = |what: &str, area: f64| {
        Derivation::new(format!("{what} – openings per IS 1200 (Part 12): ≤ 0.5 m² no deduction; 0.5–3 m² one face; > 3 m² both faces + jambs"))
            .input("area", area, "m²")
            .input("clear height", hc, "m")
            .reference("IS 1200 (Part 12)")
    };

    if ctx.r.walls_are_rcc {
        // Aluminium-formwork walls get a skim coat / putty instead of plaster.
        let area = internal + ceiling;
        acc.push(
            BoqItem::new(format!("pl-skim-{pid}"), WorkHead::Plaster, "Skim coat / punning on RCC walls & ceiling (no plaster)", fl.clone(), area, Unit::M2, Confidence::Derived, deriv("internal faces + ceiling", area))
                .with(vec![ctx.mq("wall_putty", area * 0.8, Unit::Kg)])
                .plan(pid),
        );
    } else {
        if p.gypsum_internal {
            acc.push(
                BoqItem::new(format!("pl-int-{pid}"), WorkHead::Plaster, format!("Gypsum plaster {} mm on internal walls", p.internal_mm), fl.clone(), internal, Unit::M2, Confidence::Derived, deriv("Σ room perimeter × clear height", internal))
                    .with(vec![ctx.mq("gypsum_plaster", internal * p.internal_mm * pn.gypsum_kg_per_m2_mm, Unit::Kg)])
                    .plan(pid),
            );
        } else {
            let wet = internal * p.internal_mm / 1000.0 * (1.0 + pn.joint_fill_fraction);
            acc.push(
                BoqItem::new(format!("pl-int-{pid}"), WorkHead::Plaster, format!("{} mm internal cement plaster CM 1:{}", p.internal_mm, p.internal_ratio), fl.clone(), internal, Unit::M2, Confidence::Derived, deriv("Σ room perimeter × clear height", internal))
                    .with(ctx.mortar(wet, p.internal_ratio, pn.dry_factor))
                    .plan(pid),
            );
        }
        let wet = ceiling * p.ceiling_mm / 1000.0 * (1.0 + pn.joint_fill_fraction);
        acc.push(
            BoqItem::new(format!("pl-ceiling-{pid}"), WorkHead::Plaster, format!("{} mm ceiling plaster CM 1:{}", p.ceiling_mm, p.ceiling_ratio), fl.clone(), ceiling, Unit::M2, Confidence::Derived,
                Derivation::new("Σ room areas (covered rooms)").input("area", ceiling, "m²"))
                .with(ctx.mortar(wet, p.ceiling_ratio, pn.dry_factor))
                .plan(pid),
        );
        if external > 0.0 {
            let wet = external * p.external_mm / 1000.0 * (1.0 + pn.joint_fill_fraction);
            acc.push(
                BoqItem::new(format!("pl-ext-{pid}"), WorkHead::Plaster, format!("{} mm external cement plaster CM 1:{} (two coats)", p.external_mm, p.external_ratio), fl.clone(), external, Unit::M2, Confidence::Derived,
                    deriv("outer face length × floor height (+ plinth on ground floor)", external).input("outer face length", m.external_face_length, "m"))
                    .with(ctx.mortar(wet, p.external_ratio, pn.dry_factor))
                    .plan(pid),
            );
        }
    }

    // ── painting ──
    let pnorm = &ctx.n.paint;
    let int_area = (internal - tiled).max(0.0) + ceiling;
    let ip = f.interior_paint();
    let prod = &pnorm.interior[&ip];
    let unit_of = |u: &str| if u == "kg" { Unit::Kg } else { Unit::Litre };
    let mut mats = vec![];
    if ip != InteriorPaint::Distemper || pnorm.putty_on_distemper {
        mats.push(ctx.mq(&pnorm.putty.material_code, int_area * pnorm.putty.per_m2, Unit::Kg));
    }
    mats.push(ctx.mq(&pnorm.interior_primer.material_code, int_area * pnorm.interior_primer.per_m2, Unit::Litre));
    mats.push(ctx.mq(&prod.material_code, int_area * prod.per_m2, unit_of(&prod.unit)));
    acc.push(
        BoqItem::new(format!("paint-int-{pid}"), WorkHead::Painting, format!("Interior: putty, primer + {} ({} coats)", ip.label(), prod.coats), fl.clone(), int_area, Unit::M2, Confidence::Derived,
            Derivation::new("internal plaster − dado/skirting + ceiling").input("walls", internal, "m²").input("tiled (dado/skirting)", tiled, "m²").input("ceiling", ceiling, "m²"))
            .with(mats)
            .plan(pid),
    );
    if external > 0.0 {
        let ep = f.exterior_paint();
        let prod = &pnorm.exterior[&ep];
        // stone, wood and the like on the front need no paint
        let external = (external - crate::front::covered(ctx)).max(external * 0.2);
        acc.push(
            BoqItem::new(format!("paint-ext-{pid}"), WorkHead::Painting, format!("Exterior: primer + {} ({} coats)", ep.label(), prod.coats), fl.clone(), external, Unit::M2, Confidence::Derived,
                Derivation::new("external plaster area").input("area", external, "m²"))
                .with(vec![
                    ctx.mq(&pnorm.exterior_primer.material_code, external * pnorm.exterior_primer.per_m2, Unit::Litre),
                    ctx.mq(&prod.material_code, external * prod.per_m2, unit_of(&prod.unit)),
                ])
                .plan(pid),
        );
    }
}

fn bedding_materials(ctx: &Ctx, bedding: &Bedding, area: f64, slurry: f64) -> Vec<MaterialQty> {
    let mut out = match bedding {
        Bedding::Mortar { thickness_mm, ratio } => ctx.mortar(area * thickness_mm / 1000.0, *ratio, ctx.n.mortar.dry_factor),
        Bedding::Adhesive { kg_m2 } => vec![ctx.mq("tile_adhesive", area * kg_m2, Unit::Kg)],
        Bedding::Concrete { thickness_mm, grade } => ctx.concrete(*grade, area * thickness_mm / 1000.0),
        Bedding::None => vec![],
    };
    if slurry > 0.0 {
        out.push(ctx.mq(&ctx.cement_code(), area * slurry / 50.0, Unit::Bag));
    }
    out
}

pub(crate) fn flooring(ctx: &Ctx, st: &Storey, acc: &mut Acc) {
    let pi = st.plan_index;
    let plan = &ctx.plans[pi];
    let m = &ctx.metrics[pi];
    let f = &ctx.i.finishes;
    let fl = ctx.floor_label(pi);
    let pid = plan.id.as_str();

    // material → (floor area, skirting area, rooms)
    let mut groups: BTreeMap<FlooringMaterial, (f64, f64, u32)> = BTreeMap::new();
    let mut dado_toilet = 0.0;
    let mut dado_kitchen = 0.0;
    let mut kitchens = 0u32;
    let mut false_ceiling = 0.0;
    let door_width = |oids: &Vec<String>| -> f64 {
        plan.openings
            .iter()
            .filter(|o| oids.contains(&o.id) && matches!(o.kind, OpeningKind::Door | OpeningKind::SlidingDoor | OpeningKind::Opening))
            .map(|o| ctx.opening_dims(o).width)
            .sum()
    };
    if m.rooms.is_empty() {
        if let Some(mat) = f.flooring_for(RoomKind::Living) {
            groups.insert(mat, (m.carpet_area, 0.0, 0));
        }
    }
    for r in &m.rooms {
        let design = plan.designs.iter().find(|d| d.room_id == r.id);
        if f.false_ceiling_rooms.contains(&r.kind) || design.is_some_and(|d| !matches!(d.ceiling.style.as_str(), "plain" | "beams")) {
            false_ceiling += r.area;
        }
        let dw = door_width(&r.opening_ids);
        if r.kind.is_wet() {
            dado_toilet += (r.perimeter - dw).max(0.0) * f.toilet_dado_height;
        }
        // a designed kitchen is measured unit by unit in `interiors`
        if r.kind == RoomKind::Kitchen && !crate::interiors::fitted_kitchen(ctx, plan, &r.id) {
            kitchens += 1;
            dado_kitchen += f.kitchen_platform_length * f.kitchen_dado_height;
        }
        let Some(mat) = design.and_then(|d| d.floor.as_ref()).and_then(|d| crate::interiors::flooring(&d.material)).or_else(|| f.flooring_for(r.kind)) else { continue };
        let e = groups.entry(mat).or_insert((0.0, 0.0, 0));
        e.0 += r.area;
        if !r.kind.is_wet() && !matches!(r.kind, RoomKind::Terrace | RoomKind::Parking) && mat != FlooringMaterial::CementConcrete {
            e.1 += (r.perimeter - dw).max(0.0) * f.skirting_height;
        }
        e.2 += 1;
    }

    for (mat, (area, skirt, rooms)) in groups {
        let Some(norm) = ctx.n.flooring.get(&mat) else { continue };
        let total = area + skirt;
        let mut mats = Vec::new();
        if mat != FlooringMaterial::CementConcrete {
            let mut main = ctx.mq(&norm.material_code, total, Unit::M2);
            main.wastage_pct = ctx.i.cost.wastage_overrides.get(&norm.material_code).copied().unwrap_or(norm.wastage_pct);
            if let Some([l, w]) = norm.tile_mm {
                main.alt_quantity = Some(ceil_count(main.gross() / (l * w / 1e6)));
                main.alt_unit = Some(Unit::Nos);
            }
            mats.push(main);
        }
        mats.extend(bedding_materials(ctx, &norm.bedding, area, norm.cement_slurry_kg_m2));
        if skirt > 0.0 && matches!(norm.bedding, Bedding::Mortar { .. }) {
            mats.extend(ctx.mortar(skirt * 0.012, 3.0, ctx.n.mortar.dry_factor));
        } else if skirt > 0.0 && matches!(norm.bedding, Bedding::Adhesive { .. }) {
            mats.push(ctx.mq("tile_adhesive", skirt * 4.0, Unit::Kg));
        }
        if norm.grout_kg_m2 > 0.0 {
            mats.push(ctx.mq("tile_grout", total * norm.grout_kg_m2, Unit::Kg));
        }
        let code = serde_json::to_value(mat).unwrap().as_str().unwrap_or("floor").to_string();
        acc.push(
            BoqItem::new(format!("floor-{code}-{pid}"), WorkHead::Flooring, format!("{} flooring{}", mat.label(), if skirt > 0.0 { " incl. skirting" } else { "" }), fl.clone(), total, Unit::M2, Confidence::Measured,
                Derivation::new("Σ room floor area + skirting (perimeter − door widths) × skirting height")
                    .input("floor area", area, "m²").input("skirting", skirt, "m²").input("rooms", rooms as f64, "nos").input("wastage", norm.wastage_pct, "%"))
                .with(mats)
                .plan(pid),
        );
    }

    let wt = &ctx.n.wall_tile;
    for (key, label, area) in [("toilet", "Toilet / bath wall dado tiles", dado_toilet), ("kitchen", "Kitchen dado tiles above platform", dado_kitchen)] {
        if area <= 0.0 {
            continue;
        }
        let mut main = ctx.mq(&wt.material_code, area, Unit::M2);
        main.wastage_pct = wt.wastage_pct;
        main.alt_quantity = Some(ceil_count(main.gross() / (wt.tile_mm[0] * wt.tile_mm[1] / 1e6)));
        main.alt_unit = Some(Unit::Nos);
        acc.push(
            BoqItem::new(format!("floor-dado-{key}-{pid}"), WorkHead::Flooring, format!("{label} {}×{} mm", wt.tile_mm[0], wt.tile_mm[1]), fl.clone(), area, Unit::M2, Confidence::Measured,
                Derivation::new(if key == "toilet" { "(room perimeter − door widths) × dado height" } else { "platform length × dado height × kitchens" }).input("area", area, "m²"))
                .with(vec![main, ctx.mq("tile_adhesive", area * wt.adhesive_kg_m2, Unit::Kg), ctx.mq("tile_grout", area * wt.grout_kg_m2, Unit::Kg)])
                .plan(pid),
        );
    }

    if kitchens > 0 {
        let len = kitchens as f64 * f.kitchen_platform_length;
        acc.push(
            BoqItem::new(format!("misc-kitchen-platform-{pid}"), WorkHead::Miscellaneous, "Kitchen platform – granite top 600 mm wide with support", fl.clone(), len, Unit::M, Confidence::Measured,
                Derivation::new("kitchens × platform length").input("kitchens", kitchens as f64, "nos").input("length each", f.kitchen_platform_length, "m"))
                .with(vec![ctx.mq("kitchen_platform_granite", len, Unit::M)])
                .plan(pid),
        );
    }
    if false_ceiling > 0.0 {
        acc.push(
            BoqItem::new(format!("misc-false-ceiling-{pid}"), WorkHead::Miscellaneous, "Gypsum board false ceiling", fl.clone(), false_ceiling, Unit::M2, Confidence::Measured,
                Derivation::new("Σ area of rooms with a false ceiling").input("area", false_ceiling, "m²"))
                .with(vec![ctx.mq("false_ceiling_gypsum", false_ceiling, Unit::M2)])
                .plan(pid),
        );
    }

    // Ground floor on grade: plinth filling + bed concrete.
    if st.kind == StoreyKind::Ground && ctx.i.building.basements == 0 {
        let fnd = &ctx.n.foundation;
        let carpet = m.carpet_area;
        let bed = carpet * fnd.floor_bed_thickness;
        let fill = carpet * (ctx.i.building.plinth_height - fnd.floor_bed_thickness - 0.05).max(0.0);
        acc.push(
            BoqItem::new("earth-plinth-filling", WorkHead::Earthwork, "Plinth filling with murrum / sand in layers, compacted", fl.clone(), fill, Unit::M3, Confidence::Derived,
                Derivation::new("carpet area × (plinth height − bed concrete − floor finish)").input("carpet area", carpet, "m²").input("plinth height", ctx.i.building.plinth_height, "m"))
                .with(vec![ctx.mq("murrum_filling", fill, Unit::M3)])
                .plan(pid),
        );
        acc.push(
            BoqItem::new("fnd-floor-bed", WorkHead::Foundation, format!("PCC {} bed below ground-floor flooring, {} mm", fnd.floor_bed_grade.label(), (fnd.floor_bed_thickness * 1000.0).round()), fl.clone(), bed, Unit::M3, Confidence::Derived,
                Derivation::new("carpet area × bed thickness").input("carpet area", carpet, "m²"))
                .with(ctx.concrete(fnd.floor_bed_grade, bed))
                .plan(pid),
        );
    }
}

pub(crate) fn waterproofing(ctx: &Ctx, st: &Storey, acc: &mut Acc) {
    let pi = st.plan_index;
    let m = &ctx.metrics[pi];
    let code = ctx.n.joinery.waterproofing.get(&ctx.i.materials.waterproofing).cloned().unwrap_or_default();
    let up = ctx.n.structure.wet_area_upturn;
    let (mut area, mut rooms) = (0.0, 0.0);
    for r in m.rooms.iter().filter(|r| r.kind.is_wet() || matches!(r.kind, RoomKind::Balcony | RoomKind::Terrace)) {
        area += r.area + r.perimeter * up;
        rooms += 1.0;
    }
    // Lower roof left open where the floor above is smaller.
    let open = ctx.slab_over(st).exposed;
    if open > 3.0 && open > 0.05 * m.built_up_area {
        acc.push(
            BoqItem::new(format!("wp-setback-{}", ctx.plans[pi].id), WorkHead::Waterproofing, format!("Waterproofing of the roof left open by the smaller floor above – {}", ctx.i.materials.waterproofing.label()), ctx.floor_label(pi), open, Unit::M2, Confidence::Derived,
                Derivation::new("covered area of this floor − built-up area of the floor above").input("open roof", open, "m²"))
                .with(vec![ctx.mq(&code, open, Unit::M2)])
                .plan(&ctx.plans[pi].id),
        );
    }
    if area > 0.0 {
        let pid = &ctx.plans[pi].id;
        acc.push(
            BoqItem::new(format!("wp-wet-{pid}"), WorkHead::Waterproofing, format!("Waterproofing of toilets, utility & balconies – {}", ctx.i.materials.waterproofing.label()), ctx.floor_label(pi), area, Unit::M2, Confidence::Measured,
                Derivation::new("Σ (room area + perimeter × upturn) for wet rooms and balconies").input("rooms", rooms, "nos").input("upturn", up, "m"))
                .with(vec![ctx.mq(&code, area, Unit::M2)])
                .plan(pid),
        );
    }
}

pub(crate) fn joinery(ctx: &Ctx, st: &Storey, acc: &mut Acc) {
    let pi = st.plan_index;
    let plan = &ctx.plans[pi];
    let f = &ctx.i.finishes;
    let jn = &ctx.n.joinery;
    let fl = ctx.floor_label(pi);
    // (kind, tag, w mm, h mm) → count
    let mut groups: BTreeMap<(u8, String, i64, i64), u32> = BTreeMap::new();
    for o in &plan.openings {
        if o.kind == OpeningKind::Opening {
            continue;
        }
        let d = ctx.opening_dims(o);
        let k = match o.kind {
            OpeningKind::Door => 0,
            OpeningKind::SlidingDoor => 1,
            OpeningKind::Window => 2,
            OpeningKind::Ventilator => 3,
            OpeningKind::Opening => 4,
        };
        let tag = o.tag.clone().unwrap_or_default().to_uppercase();
        *groups.entry((k, tag, (d.width * 1000.0).round() as i64, (d.height * 1000.0).round() as i64)).or_insert(0) += 1;
    }
    for ((k, tag, w_mm, h_mm), count) in groups {
        let (w, h, n) = (w_mm as f64 / 1000.0, h_mm as f64 / 1000.0, count as f64);
        let tag_label = if tag.is_empty() { String::new() } else { format!("{tag} – ") };
        let id = format!("dw-{k}-{tag}-{w_mm}x{h_mm}-{}", plan.id);
        let deriv = Derivation::new("count of openings of this type and size on the plan").input("count", n, "nos").input("width", w, "m").input("height", h, "m");
        let item = match k {
            0 => {
                let frame = f.door_frame();
                let shutter = f.door_shutter();
                BoqItem::new(id, WorkHead::DoorsWindows, format!("{tag_label}Door {w:.2} × {h:.2} m – {} frame, {} shutter", frame.label(), shutter.label()), fl.clone(), n, Unit::Nos, Confidence::Measured, deriv)
                    .with(vec![
                        ctx.mq(&jn.frame[&frame], n * (2.0 * h + w), Unit::M),
                        ctx.mq(&jn.shutter[&shutter], n * w * h, Unit::M2),
                        ctx.mq(&jn.hardware_code, n, Unit::Set),
                    ])
            }
            1 => {
                let wm = f.window_material();
                BoqItem::new(id, WorkHead::DoorsWindows, format!("{tag_label}Sliding door {w:.2} × {h:.2} m – {}", wm.label()), fl.clone(), n, Unit::Nos, Confidence::Measured, deriv)
                    .with(vec![ctx.mq(&jn.window[&wm], n * w * h, Unit::M2)])
            }
            2 => {
                let wm = f.window_material();
                let mut mats = vec![ctx.mq(&jn.window[&wm], n * w * h, Unit::M2)];
                if f.window_grills {
                    mats.push(ctx.mq(&jn.grill_code, n * w * h * jn.grill_kg_m2, Unit::Kg));
                }
                BoqItem::new(id, WorkHead::DoorsWindows, format!("{tag_label}Window {w:.2} × {h:.2} m – {}{}", wm.label(), if f.window_grills { " with MS grill" } else { "" }), fl.clone(), n, Unit::Nos, Confidence::Measured, deriv)
                    .with(mats)
            }
            _ => BoqItem::new(id, WorkHead::DoorsWindows, format!("{tag_label}Ventilator {w:.2} × {h:.2} m – louvered"), fl.clone(), n, Unit::Nos, Confidence::Measured, deriv)
                .with(vec![ctx.mq(&jn.ventilator_code, n * w * h, Unit::M2)]),
        };
        acc.push(item.plan(&plan.id));
    }
}

/// Terrace waterproofing, parapet and coping on the top storey.
pub(crate) fn roof_and_parapet(ctx: &Ctx, acc: &mut Acc) {
    let Some(top) = ctx.r.storeys.last() else { return };
    if ctx.r.system == intake::StructuralSystem::SteelPeb {
        return;
    }
    let pi = top.plan_index;
    let m = &ctx.metrics[pi];
    let ns = &ctx.n.structure;
    let b = &ctx.i.building;
    let fl = "Terrace";
    let len = m.external_face_length;

    let wp_code = ctx.n.joinery.waterproofing.get(&ctx.i.materials.waterproofing).cloned().unwrap_or_default();
    let roof = ctx.slab_over(top).gross;
    let area = roof + len * ns.terrace_upturn;
    acc.push(
        BoqItem::new("wp-terrace", WorkHead::Waterproofing, format!("Terrace waterproofing – {}", ctx.i.materials.waterproofing.label()), fl, area, Unit::M2, Confidence::Derived,
            Derivation::new("roof area + parapet length × upturn").input("roof area", roof, "m²").input("parapet length", len, "m"))
            .with(vec![ctx.mq(&wp_code, area, Unit::M2)]),
    );

    if b.parapet_height <= 0.0 || len <= 0.0 {
        return;
    }
    let t = ns.parapet_thickness;
    let vol = len * b.parapet_height * t;
    let mats = if ctx.r.walls_are_rcc {
        let (steel, _) = ctx.steel("rcc_wall", vol, 1.0);
        let mut v = ctx.concrete(ctx.r.grades.slab, vol);
        v.extend(steel);
        v
    } else {
        masonry_materials(ctx, ctx.i.materials.external_masonry.clone(), t, vol)
    };
    acc.push(
        BoqItem::new("mas-parapet", WorkHead::Masonry, format!("Parapet wall {} mm, {} m high", (t * 1000.0).round(), b.parapet_height), fl, vol, Unit::M3, Confidence::Derived,
            Derivation::new("outer face length × parapet height × thickness").input("length", len, "m").input("height", b.parapet_height, "m"))
            .with(mats),
    );
    let cvol = len * ns.coping_width * ns.coping_thickness;
    let (steel, _) = ctx.steel("coping", cvol, 1.0);
    let mut mats = ctx.concrete(ctx.r.grades.lintel, cvol);
    mats.extend(steel);
    acc.push(
        BoqItem::new("rcc-coping", WorkHead::RccFrame, "RCC coping over parapet", fl, cvol, Unit::M3, Confidence::Derived,
            Derivation::new("length × coping width × thickness").input("length", len, "m")).with(mats),
    );
    let parea = len * b.parapet_height * 2.0 + len * ns.coping_width;
    if !ctx.r.walls_are_rcc {
        let p = &ctx.i.materials.plaster;
        let wet = parea * p.external_mm / 1000.0 * (1.0 + ctx.n.plaster.joint_fill_fraction);
        acc.push(
            BoqItem::new("pl-parapet", WorkHead::Plaster, format!("{} mm cement plaster to parapet (both faces + top)", p.external_mm), fl, parea, Unit::M2, Confidence::Derived,
                Derivation::new("length × height × 2 faces + top").input("length", len, "m"))
                .with(ctx.mortar(wet, p.external_ratio, ctx.n.plaster.dry_factor)),
        );
    }
    let ep = ctx.i.finishes.exterior_paint();
    let prod = &ctx.n.paint.exterior[&ep];
    acc.push(
        BoqItem::new("paint-parapet", WorkHead::Painting, format!("Parapet painting – {}", ep.label()), fl, parea, Unit::M2, Confidence::Derived,
            Derivation::new("parapet plastered area").input("area", parea, "m²"))
            .with(vec![
                ctx.mq(&ctx.n.paint.exterior_primer.material_code, parea * ctx.n.paint.exterior_primer.per_m2, Unit::Litre),
                ctx.mq(&prod.material_code, parea * prod.per_m2, if prod.unit == "kg" { Unit::Kg } else { Unit::Litre }),
            ]),
    );
}
