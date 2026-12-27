//! What the design of the front elevation adds to the BOQ. The web app measures
//! it on the fitted front; here the list is checked, brought up to date when the
//! house has changed since, and priced.

use geometry::{FloorPlan, FrontDesign, front_width, railed_walls};
use rules::StoreyKind;
use shared::{Confidence, Derivation, Unit};

use crate::{Acc, BoqItem, Ctx, WorkHead};

const ITEMS: [(&str, &str, Unit); 23] = [
    ("fe_stone", "Natural stone cladding on the front", Unit::M2),
    ("fe_granite", "Granite / marble / travertine slabs on the front", Unit::M2),
    ("fe_brick", "Exposed brick facing", Unit::M2),
    ("fe_wood", "Exterior wood-look panels (HPL / WPC) on frame", Unit::M2),
    ("fe_texture", "Exterior texture / concrete-look finish", Unit::M2),
    ("fe_metal_panel", "Metal composite panels (ACP) on frame", Unit::M2),
    ("fe_green", "Green wall with planting", Unit::M2),
    ("fe_projection", "Projecting frames and volumes, blockwork / RCC, plastered and painted", Unit::M2),
    ("fe_moulding", "Bands, mouldings and window trims", Unit::M),
    ("fe_louvre", "Louvres / fins on frame", Unit::M2),
    ("fe_jaali", "Jaali screen", Unit::M2),
    ("fe_rail_glass", "Toughened glass railing with rail", Unit::M),
    ("fe_rail_metal", "Metal railing, painted", Unit::M),
    ("fe_canopy", "RCC canopy / ledge, finished", Unit::M2),
    ("fe_canopy_glass", "Glass canopy on metal brackets", Unit::M2),
    ("fe_pergola", "Pergola", Unit::M2),
    ("fe_roof_tile", "Clay-tile roof on frame", Unit::M2),
    ("fe_column", "Columns, finished", Unit::M),
    ("fe_dome", "Dome / chhatri, ready-made", Unit::Nos),
    ("fe_planter", "Planter box with plants", Unit::M),
    ("fe_lamp", "Outdoor wall / canopy light", Unit::Nos),
    ("fe_strip", "Outdoor LED strip with profile", Unit::M),
    ("fe_plate", "Name plate", Unit::Nos),
];

fn design(plans: &[FloorPlan]) -> Option<&FrontDesign> {
    plans.iter().find_map(|p| p.front.as_ref())
}

/// Balcony walls that became railings are only a kerb.
pub(crate) fn with_railings(plans: &[FloorPlan]) -> Option<Vec<FloorPlan>> {
    let d = design(plans).filter(|d| d.railing.style != "solid" && !d.railing.style.is_empty())?;
    let low = railed_walls(plans, d.side);
    (!low.is_empty()).then(|| {
        let mut out = plans.to_vec();
        for (plan, wall) in low {
            out[plan].walls[wall].height = Some(0.12);
        }
        out
    })
}

/// How much larger the front is now than when it was measured (width, height).
fn grown(ctx: &Ctx, d: &FrontDesign) -> (f64, f64) {
    let ratio = |now: f64, was: Option<f64>| match was {
        Some(w) if w > 0.5 && now > 0.5 => (now / w).clamp(0.2, 5.0),
        _ => 1.0,
    };
    let width = front_width(ctx.plans, d.side);
    let was_wide = d.made_for.x.first().zip(d.made_for.x.last()).map(|(a, b)| b - a);
    let height = ctx.i.building.plinth_height + ctx.r.storeys.iter().filter(|s| s.kind != StoreyKind::Basement).map(|s| s.height).sum::<f64>();
    // the last but one level is the roof
    let was_high = d.made_for.z.len().checked_sub(2).map(|k| d.made_for.z[k]);
    (ratio(width, was_wide), ratio(height, was_high))
}

fn measured(d: &FrontDesign, code: &str) -> f64 {
    let q = d.measured.iter().filter(|q| q.code == code).map(|q| q.quantity).sum::<f64>();
    if q.is_finite() { q.clamp(0.0, 20_000.0) } else { 0.0 }
}

/// Front surface with cladding, which needs no paint, for one storey.
pub(crate) fn covered(ctx: &Ctx) -> f64 {
    let Some(d) = design(ctx.plans) else { return 0.0 };
    let (w, h) = grown(ctx, d);
    let n = ctx.r.storeys.iter().filter(|s| s.kind != StoreyKind::Basement).count().max(1);
    measured(d, "fe_covered") * w * h / n as f64
}

pub(crate) fn items(ctx: &Ctx, acc: &mut Acc) {
    let Some(d) = design(ctx.plans) else { return };
    let (w, h) = grown(ctx, d);
    let same = (w - 1.0).abs() < 0.01 && (h - 1.0).abs() < 0.01;
    for (code, label, unit) in ITEMS {
        let k = match unit {
            Unit::M2 => w * h,
            Unit::M => w,
            _ => 1.0,
        };
        let q = measured(d, code) * k;
        if q < 1e-6 {
            continue;
        }
        let how = if same { "measured on the designed front" } else { "measured on the designed front, scaled to the changed house" };
        acc.push(
            BoqItem::new(format!("front-{code}"), WorkHead::ExternalWorks, label, "Front elevation", q, unit, if same { Confidence::Derived } else { Confidence::Estimated }, Derivation::new(how))
                .with(vec![ctx.mq(code, q, unit)]),
        );
    }
}
