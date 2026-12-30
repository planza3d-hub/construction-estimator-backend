//! What a room design adds to the BOQ besides furniture: panelling on the
//! feature wall, wall finishes, hidden light, spots, lamps and curtains.
//! (Its floor and false ceiling are measured with the other rooms' in
//! `finishes`.) The walls follow the same rules as the 3D view
//! (`frontend/src/components/plan3d/room-surfaces.ts`).

use std::collections::BTreeMap;

use geometry::primitives::{point_in_polygon, project};
use geometry::{FloorPlan, KitchenDesign, Opening, OpeningKind, Point, Room, RoomDesign, RoomKind, WallKind};
use intake::FlooringMaterial;
use rules::Storey;
use shared::{Confidence, Derivation, Unit};

use crate::{Acc, BoqItem, Ctx, WorkHead};

/// Floor of a design in the terms of the flooring norms.
pub(crate) fn flooring(material: &str) -> Option<FlooringMaterial> {
    Some(match material {
        "marble_white" | "marble_beige" | "marble_black" | "travertine" | "checker" => FlooringMaterial::Marble,
        "terrazzo" => FlooringMaterial::Terrazzo,
        "pattern_tile" => FlooringMaterial::PatternTile,
        "terracotta" => FlooringMaterial::TerracottaTile,
        "kota" => FlooringMaterial::KotaStone,
        "microcement" => FlooringMaterial::CementConcrete,
        "hexagon" | "matte_tile" => FlooringMaterial::AntiSkidTile,
        "pavers" | "grass_pavers" => FlooringMaterial::PaverBlock,
        "cobble" => FlooringMaterial::CobbleStone,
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

const DESCRIPTIONS: [(&str, &str, Unit); 25] = [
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
    ("int_ceiling_wood", "Wooden slats / beams on ceiling", Unit::M2),
    ("int_cove_light", "Hidden LED strip light", Unit::M),
    ("int_spot_light", "LED ceiling spotlights", Unit::Nos),
    ("int_pendant", "Pendant light", Unit::Nos),
    ("int_chandelier", "Chandelier", Unit::Nos),
    ("int_globe_light", "Hanging light – cluster of 3 glass globes", Unit::Nos),
    ("int_curtain", "Curtains with track", Unit::M2),
    ("int_curtain_sheer", "Sheer curtains with track", Unit::M2),
    ("int_blind", "Blinds", Unit::M2),
    ("int_top_granite", "Granite kitchen worktop, polished edge", Unit::M2),
    ("int_top_quartz", "Quartz kitchen worktop, polished edge", Unit::M2),
    ("int_top_marble", "Marble kitchen worktop, polished edge", Unit::M2),
    ("int_top_wood", "Solid wood kitchen worktop, oiled", Unit::M2),
    ("int_shutter_acrylic", "Glossy acrylic shutters (extra over laminate)", Unit::M2),
    ("int_shutter_veneer", "Wood veneer shutters (extra over laminate)", Unit::M2),
];

/// Worktop height, underside of the wall units and depth of the worktop
/// (same sizes as `KITCHEN` in `arrange-kitchen.ts` of the web app).
const TOP: f64 = 0.86;
const WALL_FROM: f64 = 1.46;
const WORKTOP: f64 = 0.6;

/// Whether the kitchen units of this room are measured one by one, which
/// replaces the standard platform and its tiles.
pub(crate) fn fitted_kitchen(ctx: &Ctx, plan: &FloorPlan, room: &str) -> bool {
    ctx.i.services.interiors
        && plan.designs.iter().any(|d| d.room_id == room && d.kitchen.is_some())
        && plan.rooms.iter().find(|r| r.id == room && r.kind == RoomKind::Kitchen).is_some_and(|r| {
            plan.objects.iter().any(|o| o.item.starts_with("counter") && point_in_polygon(Point::new(o.x, o.y), &r.polygon))
        })
}

/// Worktops, the wall above them, light below the wall units and better shutters.
fn kitchen(ctx: &Ctx, plan: &FloorPlan, room: &Room, ids: &[String], k: &KitchenDesign, add: &mut impl FnMut(&'static str, f64)) {
    let units = || plan.objects.iter().filter(|o| point_in_polygon(Point::new(o.x, o.y), &room.polygon));
    let mut top = 0.0;
    let mut splash = 0.0;
    let better = |finish: &str, area: f64, add: &mut dyn FnMut(&'static str, f64)| match finish {
        "gloss" => add("int_shutter_acrylic", area),
        "walnut" | "oak" | "teak" => add("int_shutter_veneer", area),
        _ => {}
    };
    for o in units() {
        let h = o.height.unwrap_or(TOP);
        match o.item.as_str() {
            "counter" | "counter-l" => {
                let run = if o.item == "counter-l" { o.width + o.depth - WORKTOP } else { o.width };
                top += run * WORKTOP;
                better(&k.lower_finish.material, run * (TOP - 0.1), add);
                // windows above the worktop have no covering; it stops at their sill
                let a = o.rotation.to_radians();
                let back = Point::new(o.x - a.sin() * o.depth / 2.0, o.y + a.cos() * o.depth / 2.0);
                let glass: f64 = plan
                    .openings
                    .iter()
                    .filter(|w| ids.contains(&w.id) && matches!(w.kind, OpeningKind::Window | OpeningKind::Ventilator))
                    .filter_map(|w| {
                        let wall = plan.wall(&w.wall_id)?;
                        let c = wall.start.add(wall.end.sub(wall.start).unit().scale(w.position)).sub(back);
                        let (along, off) = (c.x * a.cos() + c.y * a.sin(), c.y * a.cos() - c.x * a.sin());
                        let d = ctx.opening_dims(w);
                        let wide = (o.width / 2.0).min(along + d.width / 2.0) - (-o.width / 2.0).max(along - d.width / 2.0);
                        (off.abs() < 0.35 && wide > 0.0).then(|| wide * (WALL_FROM.min(d.sill + d.height) - d.sill.max(TOP)).max(0.0))
                    })
                    .sum();
                splash += (run * (WALL_FROM - TOP) - glass).max(0.0);
            }
            // the slab runs down to the floor at both ends
            "island" => {
                top += o.width * o.depth + 2.0 * h * o.depth;
                better(&k.lower_finish.material, 2.0 * o.width * h, add);
            }
            "wall-cabinet" => {
                // above 0.72 m, and above the fridge, comes the loft row
                let over = o.elevation.unwrap_or(WALL_FROM) > WALL_FROM + 0.2;
                let loft = if over { h } else if h > 1.0 { h - 0.72 } else { 0.0 };
                better(&k.upper_finish.material, o.width * (h - loft), add);
                better(&k.loft_finish.as_ref().unwrap_or(&k.upper_finish).material, o.width * loft, add);
                // not the one above the fridge
                if k.glow && o.elevation.unwrap_or(WALL_FROM) < 1.6 {
                    add("int_cove_light", o.width);
                }
            }
            // tiles go up behind the shelves
            "wall-shelf" => {
                splash += o.width * h;
                if k.glow {
                    add("int_cove_light", 2.0 * o.width);
                }
            }
            "tall-unit" => better(&k.tall_finish.material, o.width * h, add),
            "chimney" if k.hood != "chimney" => better(&k.upper_finish.material, o.width * h, add),
            _ => {}
        }
    }
    add(
        match k.counter.material.as_str() {
            "granite" => "int_top_granite",
            "marble_white" | "marble_beige" | "marble_black" | "travertine" => "int_top_marble",
            "walnut" | "oak" | "teak" => "int_top_wood",
            _ => "int_top_quartz",
        },
        top,
    );
    let cover = match k.splash.material.as_str() {
        "granite" | "quartz" => Some("int_wall_marble"),
        m => wall_code(m, "plain"),
    };
    if let Some(code) = cover {
        add(code, splash);
    }
}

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
    // light strips in the wall storage: one along every row
    for o in plan.objects.iter().filter(|o| o.item == "wall-storage" && o.style.as_deref().is_some_and(|s| s.ends_with("-lit")) && point_in_polygon(Point::new(o.x, o.y), &room.polygon)) {
        let rows = if o.style.as_deref() == Some("design:closed-lit") { 1.0 } else { (o.height.unwrap_or(0.75) / 0.36).round().max(1.0) };
        add("int_cove_light", o.width * rows);
    }
    let around: f64 = edges.iter().map(|e| e.len).sum();
    // same border and spacing as `ceilingPlan` in the web app
    let area = room.area();
    match d.ceiling.style.as_str() {
        "slats" => add("int_ceiling_wood", (area - around * 0.55 + 4.0 * 0.55 * 0.55).max(0.0)),
        // two sides and the underside of a beam every 0.9 m
        "beams" => add("int_ceiling_wood", area / 0.9 * 0.44),
        "lines" => {
            let (a, b) = room.polygon.iter().fold(((f64::MAX, f64::MAX), (f64::MIN, f64::MIN)), |(a, b), p| ((a.0.min(p.x), a.1.min(p.y)), (b.0.max(p.x), b.1.max(p.y))));
            add("int_cove_light", 1.8 * (b.0 - a.0).max(b.1 - a.1));
        }
        _ => {}
    }
    if d.ceiling.glow && !matches!(d.ceiling.style.as_str(), "plain" | "beams" | "lines") {
        add("int_cove_light", (around - 8.0 * 0.55).max(0.0));
    }
    let round = d.ceiling.style == "round";
    if round && d.ceiling.spots {
        // lines of light between the corner lamps
        add("int_cove_light", edges.iter().map(|e| e.len - 0.55).filter(|l| *l >= 1.2).map(|l| l - 0.6).sum());
        add("int_spot_light", edges.len() as f64);
    }
    if d.ceiling.spots && !round {
        let inset = if matches!(d.ceiling.style.as_str(), "plain" | "beams" | "lines") { 0.55 } else { 0.275 };
        add("int_spot_light", edges.iter().filter(|e| e.len > 2.0 * inset).map(|e| ((e.len - 2.0 * inset) / 1.15).round().max(1.0)).sum());
    }
    let fitted = d.kitchen.as_ref().filter(|_| fitted_kitchen(ctx, plan, &room.id));
    if let Some(k) = fitted {
        kitchen(ctx, plan, room, ids, k, add);
    }
    let island = fitted.and_then(|_| plan.objects.iter().find(|o| o.item == "island" && point_in_polygon(Point::new(o.x, o.y), &room.polygon))).map(|o| o.width);
    match d.light.fixture.as_str() {
        // over an island hang two or three
        "pendant" => add("int_pendant", island.map_or(1.0, |w| if w > 1.7 { 3.0 } else { 2.0 })),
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

#[cfg(test)]
mod floor_words {
    /// Every floor of the web app is measured and priced as some flooring.
    #[test]
    fn every_floor_has_a_norm() {
        let ts = include_str!("../../../../frontend/src/lib/design/room-design.ts");
        let from = &ts[ts.find("export const FLOOR_MATERIALS").unwrap()..];
        let names: Vec<&str> = from[..from.find("\n};").unwrap()].lines().skip(1).map(|l| l.trim().split(':').next().unwrap()).collect();
        assert!(names.len() > 15);
        let norms = norms::NormsBook::default();
        for n in names {
            let f = super::flooring(n).unwrap_or_else(|| panic!("{n} is not measured"));
            assert!(norms.flooring.contains_key(&f), "{n} has no norm");
        }
    }
}
