//! Weights on every beam and slab, and what the building weighs per floor.

use geometry::model::{FloorPlan, OpeningKind, RoomKind, Wall, WallKind};
use geometry::primitives::{dist_to_segment, point_in_polygon, project};
use geometry::Point;

use crate::basis::Basis;
use crate::codes::RCC;
use crate::frame::SLICES;
use crate::layout::{Layout, PanelUse, raster, room_at};

/// Weight with its first and second moments, for the centre of mass.
#[derive(Debug, Clone, Copy, Default)]
pub struct Mass {
    pub w: f64,
    x: f64,
    y: f64,
    rr: f64,
}

impl Mass {
    pub fn add(&mut self, p: Point, w: f64) {
        self.w += w;
        self.x += w * p.x;
        self.y += w * p.y;
        self.rr += w * (p.x * p.x + p.y * p.y);
    }
    pub fn join(&mut self, o: &Mass, k: f64) {
        self.w += o.w * k;
        self.x += o.x * k;
        self.y += o.y * k;
        self.rr += o.rr * k;
    }
    pub fn centre(&self) -> Point {
        if self.w <= 0.0 { Point::new(0.0, 0.0) } else { Point::new(self.x / self.w, self.y / self.w) }
    }
    /// Σ w r² about the centre of mass.
    pub fn polar(&self) -> f64 {
        let c = self.centre();
        (self.rr - self.w * (c.x * c.x + c.y * c.y)).max(self.w * 0.01)
    }
}

/// Loads of one slab panel, kN/m².
#[derive(Debug, Clone, Copy, Default)]
pub struct PanelLoad {
    pub dead: f64,
    pub live: f64,
    /// Share of `dead` from walls standing on the slab.
    pub walls: f64,
}

#[derive(Debug, Clone, Default)]
pub struct LevelLoad {
    pub dead: Vec<[f64; SLICES]>,
    pub live: Vec<[f64; SLICES]>,
    pub panels: Vec<PanelLoad>,
    /// Per ledge: dead and live kN/m², edge wall kN/m.
    pub ledges: Vec<(f64, f64, f64)>,
    pub slab: Mass,
    pub walls: Mass,
    pub imposed: Mass,
    pub dead_total: f64,
    pub live_total: f64,
}

pub struct Sizes<'a> {
    /// Beam width and depth per line of each level, mm.
    pub beams: &'a [Vec<(f64, f64)>],
    /// Slab thickness per panel of each level, mm.
    pub slabs: &'a [Vec<f64>],
    pub ledges: &'a [Vec<f64>],
}

/// Heights of an opening above the floor: sill and top.
fn hole(plan: &FloorPlan, w: &Wall, s: f64, height: f64) -> f64 {
    plan.openings
        .iter()
        .filter(|o| o.wall_id == w.id && (s - o.position).abs() <= o.width / 2.0)
        .map(|o| {
            o.height.unwrap_or(match o.kind {
                OpeningKind::Door | OpeningKind::SlidingDoor | OpeningKind::Opening => 2.1,
                OpeningKind::Window => 1.2,
                OpeningKind::Ventilator => 0.6,
            })
        })
        .fold(0.0, f64::max)
        .min(height)
}

pub fn wall_weight(b: &Basis, w: &Wall) -> f64 {
    let d = b.masonry[match w.kind {
        WallKind::External => 0,
        WallKind::Internal => 1,
        WallKind::Partition => 2,
    }];
    // plaster on both faces, 27 mm together at 20.4 kN/m³
    d * w.thickness + if d >= RCC { 0.0 } else { 0.55 }
}

struct Lay<'a> {
    l: &'a crate::layout::Level,
    out: LevelLoad,
}

impl Lay<'_> {
    fn ends(&self, p: usize) -> (Point, Point) {
        let p = &self.l.pieces[p];
        (self.l.joints[p.i], self.l.joints[p.j])
    }
    /// Put a weight of `kn` on a beam piece at the point nearest `at`.
    fn put(&mut self, piece: usize, at: Point, kn: f64, live: bool) {
        let (a, b) = self.ends(piece);
        let len = a.dist(b);
        let t = (project(at, a, b).0 / len).clamp(0.0, 0.999_999);
        let q = kn / (len / SLICES as f64);
        let v = if live { &mut self.out.live } else { &mut self.out.dead };
        v[piece][(t * SLICES as f64) as usize] += q;
        if live { self.out.live_total += kn } else { self.out.dead_total += kn }
    }
    fn nearest(&self, at: Point, among: &[usize]) -> Option<usize> {
        among
            .iter()
            .map(|p| {
                let (a, b) = self.ends(*p);
                (dist_to_segment(at, a, b), *p)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|x| x.1)
    }
}

/// Weights on level `k` from the storey above it (`up`) and its own members.
#[allow(clippy::too_many_arguments)]
pub fn level(b: &Basis, lay: &Layout, k: usize, up: Option<(&FloorPlan, f64)>, down: Option<&FloorPlan>, z: &Sizes, tank_here: bool, notes: &mut Vec<(bool, String)>) -> LevelLoad {
    let l = &lay.levels[k];
    let n = l.pieces.len();
    let mut s = Lay { l, out: LevelLoad { dead: vec![[0.0; SLICES]; n], live: vec![[0.0; SLICES]; n], ..Default::default() } };
    let all: Vec<usize> = (0..n).collect();
    let slab = |u: PanelUse| matches!(u, PanelUse::Floor | PanelUse::Roof);

    // walls of the storey above
    let mut on_panel = vec![0.0; l.panels.len()];
    let mut on_ledge = vec![0.0; l.ledges.len()];
    if let Some((plan, storey)) = up {
        let mut lost = 0.0;
        for w in &plan.walls {
            let low = w.height.is_some_and(|h| h < storey - 0.3);
            // a full wall stops below the beam over it
            let h = if low { w.height.unwrap_or(1.0) } else { storey - 0.40 };
            let per = wall_weight(b, w);
            let steps = (w.length() / 0.1).ceil().max(1.0);
            let ds = w.length() / steps;
            for i in 0..steps as usize {
                let t = (i as f64 + 0.5) * ds;
                let p = w.at(t);
                let kn = per * (h - hole(plan, w, t, h)).max(0.0) * ds;
                if kn <= 0.0 {
                    continue;
                }
                let along = all.iter().copied().filter(|p| {
                    let (a, c) = s.ends(*p);
                    a.sub(c).unit().cross(w.dir()).abs() < 0.2
                });
                let near = along
                    .map(|q| {
                        let (a, c) = s.ends(q);
                        (dist_to_segment(p, a, c), q)
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                match near {
                    Some((d, q)) if d < 0.30 => {
                        s.put(q, p, kn, false);
                        s.out.walls.add(p, kn);
                        continue;
                    }
                    _ => {}
                }
                if k == 0 {
                    // light walls of the lowest floor stand on the thickened ground slab
                    continue;
                }
                s.out.walls.add(p, kn);
                if let Some(i) = l.panels.iter().position(|q| slab(q.usage) && point_in_polygon(p, &q.polygon)) {
                    on_panel[i] += kn;
                } else if let Some(i) = l.ledges.iter().position(|q| point_in_polygon(p, &q.polygon) || geometry::primitives::dist_to_polygon_boundary(p, &q.polygon) < 0.25) {
                    on_ledge[i] += kn;
                } else if let Some(q) = s.nearest(p, &all) {
                    let (a, c) = s.ends(q);
                    if dist_to_segment(p, a, c) > 0.6 {
                        lost += ds;
                    }
                    s.put(q, p, kn, false);
                }
            }
        }
        if lost > 0.3 {
            notes.push((true, format!("{}: {lost:.1} m of wall stands away from every beam. Its weight went to the nearest beam. Check this place by hand.", crate::layout::floor_name(k))));
        }
    }

    // slabs, their finishes and people
    for (i, p) in l.panels.iter().enumerate() {
        let cells = raster(&p.polygon, 0.1);
        let cell = geometry::primitives::area(&p.polygon) / cells.len() as f64;
        let area = cell * cells.len() as f64;
        let mut load = PanelLoad::default();
        let sides: Vec<usize> = p.pieces.clone();
        match p.usage {
            PanelUse::Open => {}
            PanelUse::Stair => {
                // waist, steps and finish on the slope; flights run the long way
                let (dead, live) = (stair_dead(), b.live[&RoomKind::Staircase]);
                let (lo, hi) = crate::layout::bounds(&p.polygon);
                let long_x = hi.x - lo.x >= hi.y - lo.y;
                let mut ends: Vec<usize> = sides
                    .iter()
                    .copied()
                    .filter(|q| {
                        let (a, c) = s.ends(*q);
                        let d = a.sub(c).unit();
                        if long_x { d.x.abs() < 0.5 } else { d.y.abs() < 0.5 }
                    })
                    .collect();
                if ends.is_empty() {
                    ends = sides;
                }
                for c in &cells {
                    if let Some(q) = s.nearest(*c, &ends) {
                        s.put(q, *c, dead * cell, false);
                        s.put(q, *c, live * cell, true);
                    }
                    s.out.slab.add(*c, dead * cell);
                    s.out.imposed.add(*c, live * cell);
                }
                load = PanelLoad { dead, live, walls: 0.0 };
            }
            PanelUse::Floor | PanelUse::Roof => {
                let own = z.slabs[k][i] / 1000.0 * RCC;
                load.walls = on_panel[i] / area;
                for c in &cells {
                    let kind = up.filter(|_| p.usage == PanelUse::Floor).and_then(|(u, _)| room_at(u, *c)).map(|r| r.kind);
                    let below = down.and_then(|d| room_at(d, *c)).map(|r| r.kind);
                    let (mut finish, live) = match kind {
                        Some(RoomKind::Terrace) => (b.roof_finish, b.roof_live),
                        Some(r) => (b.floor_finish + if matches!(r, RoomKind::Toilet | RoomKind::Bathroom) { b.sunken / 1000.0 * 16.0 } else { 0.0 }, b.live[&r]),
                        None if p.usage == PanelUse::Floor => (b.floor_finish, b.live[&RoomKind::Other]),
                        None if below == Some(RoomKind::Lift) => (b.roof_finish, b.live[&RoomKind::Lift]),
                        None => (b.roof_finish, b.roof_live),
                    };
                    if tank_here && below == Some(RoomKind::Staircase) {
                        finish += b.tank / stair_area(down);
                    }
                    let dead = own + finish + load.walls;
                    if let Some(q) = s.nearest(*c, &sides) {
                        s.put(q, *c, dead * cell, false);
                        s.put(q, *c, live * cell, true);
                    }
                    s.out.slab.add(*c, (own + finish) * cell);
                    s.out.imposed.add(*c, if p.usage == PanelUse::Roof || kind == Some(RoomKind::Terrace) { 0.0 } else { live * cell });
                    load.dead += dead * cell / area;
                    load.live += live * cell / area;
                }
            }
        }
        s.out.panels.push(load);
    }

    // balconies past the last beam: all their weight goes to the root
    for (i, g) in l.ledges.iter().enumerate() {
        let finish = if g.kind == RoomKind::Terrace { b.roof_finish } else { b.floor_finish };
        let dead = z.ledges[k][i] / 1000.0 * RCC + finish;
        let live = if g.kind == RoomKind::Terrace { b.roof_live } else { b.live[&g.kind] };
        let cells = raster(&g.polygon, 0.1);
        let cell = geometry::primitives::area(&g.polygon) / cells.len() as f64;
        let edge = on_ledge[i] / cells.len() as f64;
        for c in &cells {
            if let Some(q) = s.nearest(*c, &g.pieces) {
                s.put(q, *c, dead * cell + edge, false);
                s.put(q, *c, live * cell, true);
            }
            s.out.slab.add(*c, dead * cell);
            s.out.imposed.add(*c, live * cell);
        }
        // a railing or edge wall on the free side, at least 1 kN/m
        s.out.ledges.push((dead, live, (on_ledge[i] / (g.length + 2.0 * g.reach)).max(1.0)));
    }

    // the beams themselves below the slab, and the parapet round the roof
    for (i, p) in l.pieces.iter().enumerate() {
        let (a, c) = s.ends(i);
        let (bw, d) = z.beams[k][p.line];
        let beside: Vec<usize> = l.panels.iter().enumerate().filter(|(_, q)| slab(q.usage) && q.pieces.contains(&i)).map(|(j, _)| j).collect();
        let t = beside.iter().map(|j| z.slabs[k][*j]).fold(f64::INFINITY, f64::min);
        let under = if t.is_finite() { d - t } else { d };
        let roof = beside.len() == 1 && l.panels[beside[0]].usage == PanelUse::Roof;
        let rail = if roof && s.out.dead[i].iter().sum::<f64>() >= 0.0 && !wall_above(up, a, c) { b.parapet * (0.115 * b.masonry[0].min(20.0) + 0.55) } else { 0.0 };
        let len = a.dist(c);
        let own = bw * under / 1e6 * RCC;
        for j in 0..SLICES {
            let at = a.add(c.sub(a).scale((j as f64 + 0.5) / SLICES as f64));
            let kn = len / SLICES as f64;
            s.put(i, at, own * kn, false);
            s.out.slab.add(at, own * kn);
            if rail > 0.0 {
                s.put(i, at, rail * kn, false);
                s.out.walls.add(at, rail * kn);
            }
        }
    }
    s.out
}

fn wall_above(up: Option<(&FloorPlan, f64)>, a: Point, c: Point) -> bool {
    let m = a.add(c).scale(0.5);
    up.is_some_and(|(p, _)| p.walls.iter().any(|w| w.dir().cross(c.sub(a).unit()).abs() < 0.2 && dist_to_segment(m, w.start, w.end) < 0.3))
}

fn stair_area(p: Option<&FloorPlan>) -> f64 {
    p.map(|p| p.rooms.iter().filter(|r| r.kind == RoomKind::Staircase).map(|r| r.area()).sum::<f64>()).unwrap_or(0.0).max(4.0)
}

/// Dead load of a flight on plan, kN/m²: 150 mm waist on the slope, 165 × 260
/// steps, 1.2 finish.
pub fn stair_dead() -> f64 {
    let slope = (0.165f64.powi(2) + 0.26f64.powi(2)).sqrt() / 0.26;
    0.150 * RCC * slope + 0.165 / 2.0 * RCC + 1.2
}
