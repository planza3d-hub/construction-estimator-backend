//! What a room design adds to the BOQ besides furniture: panelling on the
//! feature wall, wall finishes, hidden light, spots, lamps and curtains.
//! (Its floor and false ceiling are measured with the other rooms' in
//! `finishes`.) The walls follow the same rules as the 3D view
//! (`frontend/src/components/plan3d/room-surfaces.ts`).

use std::collections::BTreeMap;

use geometry::primitives::{point_in_polygon, project};
use geometry::{FloorPlan, Opening, OpeningKind, Point, Room, RoomDesign, WallKind};
use intake::FlooringMaterial;
use rules::Storey;
use shared::{Confidence, Derivation, Unit};

use crate::{Acc, BoqItem, Ctx, WorkHead};

/// Floor of a design in the terms of the flooring norms.
pub(crate) fn flooring(material: &str) -> Option<FlooringMaterial> {
    Some(match material {
        "marble_white" | "marble_beige" | "marble_black" | "travertine" => FlooringMaterial::Marble,
        "granite" => FlooringMaterial::Granite,
        "vitrified" => FlooringMaterial::Vitrified800,
        "planks" | "herringbone" => FlooringMaterial::Wooden,
        _ => return None,
    })
}

/// Catalogue code for covering a wall. Plain paint is in the painting items.
fn wall_code(material: &str, style: &str) -> Option<&'static str> {
    if style == "mural" {
        return Some("int_wallpaper");
    }
    Some(match material {
        "walnut" | "oak" | "teak" => "int_wall_veneer",
        "marble_white" | "marble_beige" | "marble_black" | "travertine" => "int_wall_marble",
        "brick" | "stone" => "int_wall_cladding",
        "stone_sheet" => "int_wall_sheet",
        "wallpaper" | "grasscloth" => "int_wallpaper",
        "texture_paint" => "int_texture_paint",
        "linen" => "int_wall_fabric",
        "tile" => "int_wall_tile",
        _ if matches!(style, "moulding" | "panels" | "fluted" | "arch") => "int_wall_moulding",
        _ => return None,
    })
}

const DESCRIPTIONS: [(&str, &str, Unit); 18] = [
    ("int_wall_veneer", "Wood veneer wall panelling", Unit::M2),
    ("int_wall_marble", "Marble / stone slab on wall", Unit::M2),
    ("int_wall_cladding", "Brick / stone wall cladding", Unit::M2),
    ("int_wallpaper", "Wallpaper", Unit::M2),
    ("int_wall_sheet", "Stone-look glossy sheet on wall", Unit::M2),
    ("int_wall_boxing", "Gypsum boxing around wall niche", Unit::M2),
    ("int_texture_paint", "Texture paint finish", Unit::M2),
    ("int_wall_fabric", "Fabric wall panels", Unit::M2),
    ("int_wall_tile", "Glazed wall tiles", Unit::M2),
    ("int_wall_moulding", "Wall mouldings / wainscot", Unit::M2),
    ("int_cove_light", "Hidden LED strip light", Unit::M),
    ("int_spot_light", "LED ceiling spotlights", Unit::Nos),
    ("int_pendant", "Pendant light", Unit::Nos),
    ("int_chandelier", "Chandelier", Unit::Nos),
    ("int_globe_light", "Hanging light – cluster of 3 glass globes", Unit::Nos),
    ("int_curtain", "Curtains with track", Unit::M2),
    ("int_curtain_sheer", "Sheer curtains with track", Unit::M2),
    ("int_blind", "Blinds", Unit::M2),
];

struct Edge {
    a: Point,
    b: Point,
    len: f64,
}

/// An opening of this room: on which edge, how wide, its height and area.
struct Hole<'a> {
    edge: usize,
    width: f64,
    height: f64,
    area: f64,
    outside_window: bool,
    #[allow(dead_code)]
    opening: &'a Opening,
}

fn holes<'a>(ctx: &Ctx, plan: &'a FloorPlan, ids: &[String], edges: &[Edge], top: f64) -> Vec<Hole<'a>> {
    plan.openings
        .iter()
        .filter(|o| ids.contains(&o.id))
        .filter_map(|o| {
            let w = plan.wall(&o.wall_id)?;
            let d = ctx.opening_dims(o);
            let u = w.end.sub(w.start).unit();
            let c = w.start.add(u.scale(o.position));
            let edge = edges.iter().enumerate().min_by(|(_, x), (_, y)| project(c, x.a, x.b).1.total_cmp(&project(c, y.a, y.b).1))?.0;
            let height = d.height.min(top - d.sill).max(0.0);
            Some(Hole { edge, width: d.width, height, area: d.width * height, outside_window: w.kind == WallKind::External && matches!(o.kind, OpeningKind::Window | OpeningKind::SlidingDoor), opening: o })
        })
        .collect()
}

/// The room edge behind the television, sofa or bed, and the item's width.
fn feature_edge(plan: &FloorPlan, room: &Room, d: &RoomDesign, edges: &[Edge]) -> Option<(usize, f64)> {
    let start = match d.feature.place.as_str() {
        "tv" => "tv-unit",
        "sofa" => "sofa",
        "bed" => "bed",
        _ => return None,
    };
    let o = plan.objects.iter().find(|o| o.item.starts_with(start) && point_in_polygon(Point::new(o.x, o.y), &room.polygon))?;
    let a = o.rotation.to_radians();
    let back = Point::new(o.x - a.sin() * o.depth / 2.0, o.y + a.cos() * o.depth / 2.0);
    let (k, off) = edges.iter().enumerate().map(|(i, e)| (i, project(back, e.a, e.b).1)).min_by(|x, y| x.1.total_cmp(&y.1))?;
    (off < 0.3).then_some((k, o.width))
}

/// Marble behind the television, between the shelves and below the ribbed band
/// (same sizes as `built-ins.ts` in the web app).
fn tv_marble(width: f64, height: f64) -> f64 {
    let shelves = if width >= 2.3 { 0.68 } else { 0.0 };
    (width - shelves).max(0.0) * (height - 0.55 - 0.47).max(0.0)
}

/// Back of the round-cornered niche behind a television `width` wide, on a
/// wall `len` long (same sizes as `NICHE` in `room-surfaces.ts`).
fn niche(width: f64, len: f64, height: f64) -> f64 {
    let w = (2.0 * ((width / 2.0 + 0.22).max(1.0) + 0.1)).min(len - 0.24);
    if w < 1.2 {
        return 0.0;
    }
    let r = 0.42_f64.min(w / 3.0);
    (w * (height - 0.26) - 2.0 * r * r * (1.0 - std::f64::consts::FRAC_PI_4)).max(0.0)
}

fn measure(ctx: &Ctx, plan: &FloorPlan, room: &Room, ids: &[String], d: &RoomDesign, top: f64, add: &mut impl FnMut(&'static str, f64)) {
    let n = room.polygon.len();
    let edges: Vec<Edge> = (0..n)
        .map(|i| (room.polygon[i], room.polygon[(i + 1) % n]))
        .map(|(a, b)| Edge { a, b, len: a.dist(b) })
        .filter(|e| e.len > 0.01)
        .collect();
    let holes = holes(ctx, plan, ids, &edges, top);
    let low = if d.ceiling.style == "plain" { top } else { top - 0.17 };
    let net = |k: usize| (edges[k].len * low - holes.iter().filter(|h| h.edge == k).map(|h| h.area).sum::<f64>()).max(0.0);
    let feature = feature_edge(plan, room, d, &edges);
    for k in 0..edges.len() {
        if feature.is_none_or(|f| f.0 != k) {
            if let Some(code) = wall_code(&d.wall.material, "plain") {
                add(code, net(k));
            }
        }
    }
    if let Some((k, width)) = feature {
        let mut rest = net(k);
        let arch = d.feature.style == "arch";
        if arch {
            let inside = niche(width, edges[k].len, low).min(rest);
            add("int_wall_boxing", rest - inside);
            if let Some(code) = wall_code(&d.wall.material, "plain") {
                add(code, rest - inside);
            }
            rest = inside;
        }
        if let Some(c) = d.feature.centre.as_ref().filter(|_| !arch) {
            let half = (width / 2.0 + 0.22).max(1.0).min(edges[k].len * 0.34);
            let slab = (2.0 * half * low).min(rest);
            rest -= slab;
            if let Some(code) = wall_code(&c.material, "plain") {
                add(code, slab);
            }
            if d.feature.glow {
                add("int_cove_light", 2.0 * low);
            }
        }
        if let Some(code) = wall_code(&d.feature.material, &d.feature.style) {
            add(code, rest);
        }
    }
    // a mural is framed by a light strip on three sides
    if let (Some((k, _)), true) = (feature, d.feature.style == "mural" && d.feature.glow) {
        add("int_cove_light", edges[k].len + 2.0 * low);
    }
    // the television wall: its panelling is part of the unit, not of the room's wall
    for o in plan.objects.iter().filter(|o| o.item == "tv-unit" && o.style.as_deref() == Some("design:wall") && point_in_polygon(Point::new(o.x, o.y), &room.polygon)) {
        let h = o.height.unwrap_or(low);
        let marble = tv_marble(o.width, h);
        add("int_wall_marble", marble);
        add("int_wall_veneer", (o.width * h - marble).max(0.0));
        add("int_cove_light", 2.0 * o.width);
    }
    let around: f64 = edges.iter().map(|e| e.len).sum();
    if d.ceiling.glow && d.ceiling.style != "plain" {
        add("int_cove_light", (around - 8.0 * 0.55).max(0.0));
    }
    let round = d.ceiling.style == "round";
    if round && d.ceiling.spots {
        // lines of light between the corner lamps
        add("int_cove_light", edges.iter().map(|e| e.len - 0.55).filter(|l| *l >= 1.2).map(|l| l - 0.6).sum());
        add("int_spot_light", edges.len() as f64);
    }
    if d.ceiling.spots && !round {
        let inset = if d.ceiling.style == "plain" { 0.55 } else { 0.275 };
        add("int_spot_light", edges.iter().filter(|e| e.len > 2.0 * inset).map(|e| ((e.len - 2.0 * inset) / 1.15).round().max(1.0)).sum());
    }
    match d.light.fixture.as_str() {
        "pendant" => add("int_pendant", 1.0),
        "chandelier" => add("int_chandelier", 1.0),
        // three glass globes on one plate
        "globes" => add("int_globe_light", 1.0),
        _ => {}
    }
    for h in holes.iter().filter(|h| h.outside_window) {
        let hung = (h.width + 0.5) * low;
        match d.curtain.style.as_str() {
            "sheer" => add("int_curtain_sheer", hung),
            "drapes" => add("int_curtain", hung),
            "layered" => {
                add("int_curtain_sheer", hung);
                add("int_curtain", hung);
            }
            "blinds" | "slats" => add("int_blind", (h.width + 0.1) * h.height),
            _ => {}
        }
    }
}

pub(crate) fn per_storey(ctx: &Ctx, st: &Storey, acc: &mut Acc) {
    if !ctx.i.services.interiors {
        return;
    }
    let pi = st.plan_index;
    let plan = &ctx.plans[pi];
    let top = st.height - ctx.i.structure.slab_thickness;
    let mut sums: BTreeMap<&'static str, (f64, u32)> = BTreeMap::new();
    for d in &plan.designs {
        let Some(room) = plan.rooms.iter().find(|r| r.id == d.room_id && r.polygon.len() >= 3) else { continue };
        let Some(m) = ctx.metrics[pi].rooms.iter().find(|r| r.id == room.id) else { continue };
        let mut codes: Vec<&'static str> = Vec::new();
        measure(ctx, plan, room, &m.opening_ids, d, top, &mut |code, q| {
            if q > 1e-6 {
                sums.entry(code).or_default().0 += q;
                codes.push(code);
            }
        });
        codes.sort_unstable();
        codes.dedup();
        for c in codes {
            sums.entry(c).or_default().1 += 1;
        }
    }
    for (code, label, unit) in DESCRIPTIONS {
        let Some((q, rooms)) = sums.get(code) else { continue };
        acc.push(
            BoqItem::new(format!("design-{code}-{}", plan.id), WorkHead::Interiors, label, ctx.floor_label(pi), *q, unit, Confidence::Derived, Derivation::new("measured from the room designs").input("designed rooms", *rooms as f64, "nos"))
                .with(vec![ctx.mq(code, *q, unit)])
                .plan(&plan.id),
        );
    }
}
