//! Turns an arrangement into floor plans as the drawing editor, the 3D view
//! and the quantities use them: walls, doors, windows, stairs and the site.
//! x runs along the road, y away from it; the plot's front-left corner is 0,0.

use geometry::{Annotation, AnnotationKind, FloorPlan, Opening, OpeningKind, PlacedObject, PlanSource, Point, Room, SourceKind, Wall, WallKind, detect_rooms};

use crate::brief::{Brief, Parking};
use crate::engine::{Floor, INNER, LANDING, OUTER, R, STEP, landing, windows_in};
use crate::program::{FLIGHT_L, FLIGHT_W, K, LIFT_W, STAIR_W, Spec};
use crate::vastu::{Dir, dir_of};

pub const OUTER_T: f64 = 0.23;
pub const INNER_T: f64 = 0.115;
/// Low walls around balconies and open terraces.
pub const PARAPET: f64 = 1.05;

/// Where the house stands on the plot: outer faces, metres.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct House {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub depth: f64,
}

struct Line {
    wall: usize,
    /// Doors and windows already there: from, to along the wall.
    used: Vec<(f64, f64)>,
}

struct Drawing<'a> {
    floor: &'a Floor<'a>,
    r: &'a [R],
    /// Centre line of the front-left corner.
    at: (f64, f64),
    plan: FloorPlan,
    lines: Vec<Line>,
}

#[derive(Clone, Copy, PartialEq)]
enum Put {
    Corner,
    Middle,
}

/// A straight piece of wall between a room and its neighbour, along x on
/// front and back and along y on the sides; without the crossing walls.
#[derive(Clone, Copy, Debug)]
struct Piece {
    side: usize,
    line: i32,
    lo: f64,
    hi: f64,
}

impl Piece {
    fn len(&self) -> f64 {
        self.hi - self.lo
    }
}

impl Drawing<'_> {
    /// The walls on one grid line, joined where they are alike.
    fn walls(&mut self) {
        let (w, h) = (self.floor.w, self.floor.h);
        let n = self.floor.specs.len();
        for upright in [false, true] {
            let mut lines: Vec<i32> = self.r[..n].iter().flat_map(|q| if upright { [q.x0, q.x1] } else { [q.y0, q.y1] }).collect();
            lines.sort_unstable();
            lines.dedup();
            let end = if upright { w } else { h };
            for c in lines {
                let mut cuts: Vec<i32> = self.r[..n].iter().flat_map(|q| if upright { [q.y0, q.y1] } else { [q.x0, q.x1] }).collect();
                cuts.sort_unstable();
                cuts.dedup();
                // (from, to, thickness, kind, height)
                let mut run: Option<(i32, i32, Style)> = None;
                for p in cuts.windows(2) {
                    let m = (p[0] + p[1]) as f32 / 2.0;
                    let room = |before: bool| {
                        let v = if before { c as f32 - 0.5 } else { c as f32 + 0.5 };
                        let (x, y) = if upright { (v, m) } else { (m, v) };
                        self.r[..n].iter().position(|q| x > q.x0 as f32 && x < q.x1 as f32 && y > q.y0 as f32 && y < q.y1 as f32)
                    };
                    let style = self.style(room(true), room(false), c == 0 || c == end);
                    match (&mut run, style) {
                        (Some(r), Some(s)) if r.2 == s && r.1 == p[0] => r.1 = p[1],
                        (_, s) => {
                            if let Some(r) = run.take() {
                                self.wall(upright, c, r);
                            }
                            run = s.map(|s| (p[0], p[1], s));
                        }
                    }
                }
                if let Some(r) = run {
                    self.wall(upright, c, r);
                }
            }
        }
    }

    fn style(&self, a: Option<usize>, b: Option<usize>, _edge: bool) -> Option<Style> {
        if a == b {
            return None;
        }
        let open = |i: Option<usize>| i.is_none_or(|i| self.floor.specs[i].k.open());
        // balconies and terraces have a low wall, porches carry the floor above
        let light = |i: Option<usize>| i.is_none_or(|i| matches!(self.floor.specs[i].k, K::Balcony | K::Terrace));
        Some(match (open(a), open(b)) {
            (false, false) => Style::Inner,
            (true, true) if light(a) && light(b) => Style::Low,
            (true, true) if a.is_some() && b.is_some() => Style::Low,
            _ => Style::Outer,
        })
    }

    fn point(&self, x: i32, y: i32) -> Point {
        let f = |v: f64| (v * 1000.0).round() / 1000.0;
        Point::new(f(self.at.0 + x as f64 * STEP), f(self.at.1 + y as f64 * STEP))
    }

    fn wall(&mut self, upright: bool, c: i32, (from, to, style): (i32, i32, Style)) {
        let (start, end) = if upright { (self.point(c, from), self.point(c, to)) } else { (self.point(from, c), self.point(to, c)) };
        let (thickness, kind, height) = match style {
            Style::Outer => (OUTER_T, WallKind::External, None),
            Style::Inner => (INNER_T, WallKind::Partition, None),
            Style::Low => (INNER_T, WallKind::External, Some(PARAPET)),
        };
        let id = format!("w{}", self.plan.walls.len() + 1);
        self.lines.push(Line { wall: self.plan.walls.len(), used: Vec::new() });
        self.plan.walls.push(Wall { id, start, end, thickness, kind, height });
    }

    /// The clear stretch between two rooms, seen from `i`.
    fn between(&self, i: usize, j: usize) -> Option<Piece> {
        let (side, a, b) = self.r[i].touch(self.r[j])?;
        let line = match side {
            0 => self.r[i].y0,
            1 => self.r[i].x1,
            2 => self.r[i].y1,
            _ => self.r[i].x0,
        };
        Some(self.piece(side, line, a, b, &[i, j]))
    }
    /// The stretch of `i` on the outside of the house.
    fn outside(&self, i: usize, side: usize) -> Option<Piece> {
        let q = self.r[i];
        let on = [q.y0 == 0, q.x1 == self.floor.w, q.y1 == self.floor.h, q.x0 == 0][side];
        let (line, a, b) = match side {
            0 => (q.y0, q.x0, q.x1),
            1 => (q.x1, q.y0, q.y1),
            2 => (q.y1, q.x0, q.x1),
            _ => (q.x0, q.y0, q.y1),
        };
        on.then(|| self.piece(side, line, a, b, &[i]))
    }
    fn piece(&self, side: usize, line: i32, a: i32, b: i32, rooms: &[usize]) -> Piece {
        let mut lo = a as f64 * STEP + INNER as f64;
        let mut hi = b as f64 * STEP - INNER as f64;
        for i in rooms {
            let (t, q) = (self.floor.halves(self.r, *i), self.r[*i]);
            let (l, h, tl, th) = if side % 2 == 0 { (q.x0, q.x1, t[3], t[1]) } else { (q.y0, q.y1, t[0], t[2]) };
            lo = lo.max(l as f64 * STEP + tl as f64);
            hi = hi.min(h as f64 * STEP - th as f64);
        }
        Piece { side, line, lo, hi }
    }

    /// Puts an opening on a stretch, clear of the others. True when it fits.
    #[allow(clippy::too_many_arguments)]
    fn put(&mut self, p: Piece, kind: OpeningKind, want: f64, least: f64, height: f64, sill: f64, put: Put) -> Option<f64> {
        let upright = p.side % 2 == 1;
        let line = p.line as f64 * STEP + if upright { self.at.0 } else { self.at.1 };
        let along = if upright { self.at.1 } else { self.at.0 };
        let mid = (p.lo + p.hi) / 2.0 + along;
        let l = self.lines.iter().position(|l| {
            let w = &self.plan.walls[l.wall];
            let (c, a, b, ok) = if upright { (w.start.x, w.start.y, w.end.y, !w.is_horizontal()) } else { (w.start.y, w.start.x, w.end.x, w.is_horizontal()) };
            ok && (c - line).abs() < 0.002 && a < mid && mid < b
        })?;
        let w = &self.plan.walls[self.lines[l].wall];
        let start = if upright { w.start.y } else { w.start.x };
        let (lo, hi) = (p.lo + along - start, p.hi + along - start);
        // free stretches
        let gap = 0.1;
        let mut used = self.lines[l].used.clone();
        used.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut free = Vec::new();
        let mut from = lo;
        for (a, b) in used {
            if a - gap > from {
                free.push((from, (a - gap).min(hi)));
            }
            from = from.max(b + gap);
        }
        if hi > from {
            free.push((from, hi));
        }
        let best = free.into_iter().max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)))?;
        let room = best.1 - best.0;
        if room + 1e-6 < least {
            return None;
        }
        // whole 5 cm
        let width = ((want.min(room) + 1e-6) / STEP).floor() * STEP;
        let spare = room - width;
        let centre = match put {
            Put::Middle => (best.0 + best.1) / 2.0,
            Put::Corner => best.0 + width / 2.0 + spare.min(0.1) * if spare < 0.2 { 0.5 } else { 1.0 },
        };
        // the corner nearer to the end of the room
        let centre = if put == Put::Corner && (hi - best.1).abs() < 0.01 && (best.0 - lo).abs() > 0.01 { best.1 - (centre - best.0) } else { centre };
        self.lines[l].used.push((centre - width / 2.0, centre + width / 2.0));
        let wall_id = self.plan.walls[self.lines[l].wall].id.clone();
        self.plan.openings.push(Opening {
            id: format!("o{}", self.plan.openings.len() + 1),
            wall_id,
            kind,
            tag: None,
            position: (centre * 1000.0).round() / 1000.0,
            width: (width * 1000.0).round() / 1000.0,
            height: Some(height),
            sill: (sill > 0.0).then_some(sill),
        });
        Some(width)
    }

    /// The best neighbour of `i` to walk to: first by `rank`, then by length.
    fn neighbour(&self, i: usize, least: f64, rank: impl Fn(usize) -> Option<u32>) -> Option<usize> {
        (0..self.floor.specs.len())
            .filter(|j| *j != i)
            .filter_map(|j| Some((rank(j)?, self.between(i, j)?.len(), j)))
            .filter(|(_, l, _)| *l >= least - 1e-6)
            .min_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)))
            .map(|x| x.2)
    }

    /// False when a way through does not fit: then the arrangement is dropped.
    fn doors(&mut self, entry: usize) -> Option<()> {
        let s = self.floor.specs;
        let n = s.len();
        use OpeningKind::*;
        let find = |f: &dyn Fn(K) -> bool| (0..n).filter(|i| f(s[*i].k)).collect::<Vec<_>>();

        if self.floor.ground {
            let (_, side, a, b) = self.floor.doors(self.r)?;
            let living = find(&|k| matches!(k, K::Living | K::LivingDining));
            let i = *living.iter().find(|i| {
                let q = self.r[**i];
                let (l, lo, hi) = match side {
                    0 => (q.y0, q.x0, q.x1),
                    1 => (q.x1, q.y0, q.y1),
                    2 => (q.y1, q.x0, q.x1),
                    _ => (q.x0, q.y0, q.y1),
                };
                lo <= a && b <= hi && (l == 0 || (0..n).any(|j| matches!(s[j].k, K::Sitout | K::Parking) && q.touch(self.r[j]).is_some_and(|t| t.0 == side && t.1 <= a && b <= t.2)))
            })?;
            let q = self.r[i];
            let line = [q.y0, q.x1, q.y1, q.x0][side];
            let c = (a + b) as f64 / 2.0 * STEP;
            self.put(Piece { side, line, lo: c - 0.525, hi: c + 0.525 }, Door, 1.05, 1.05, 2.1, 0.0, Put::Middle)?;
        }

        // the front of a car porch and of a sit-out stays open
        for i in find(&|k| matches!(k, K::Parking | K::Sitout)) {
            for side in [0, 1, 3] {
                let free = self.floor.light[side] && (side == 0 || s[i].k == K::Sitout);
                if let Some(p) = self.outside(i, side).filter(|_| free) {
                    let v = self.put(p, Opening, p.len() - 0.1, 1.0, 2.4, 0.0, Put::Middle);
                    if side == 0 {
                        v?;
                    }
                }
            }
        }

        // rooms one walks through: the widest ways first, until all hang together
        let hubs = find(&K::hub);
        let mut done: Vec<usize> = hubs.iter().copied().filter(|i| matches!(s[*i].k, K::Living | K::LivingDining)).take(1).collect();
        if done.is_empty() {
            done.extend(hubs.first());
        }
        while done.len() < hubs.len() {
            let mut best: Option<(f64, usize, usize)> = None;
            for i in &done {
                for j in hubs.iter().filter(|j| !done.contains(j)) {
                    if let Some(l) = self.between(*i, *j).map(|p| p.len())
                        && l >= 0.95
                        && best.is_none_or(|b| l > b.0)
                    {
                        best = Some((l, *i, *j));
                    }
                }
            }
            let (_, i, j) = best?;
            let wide = if [i, j].iter().any(|x| s[*x].k == K::Passage) { 1.2 } else { 2.7 };
            let p = self.between(i, j)?;
            self.put(p, Opening, wide, 0.9, if wide > 2.0 { 2.4 } else { 2.1 }, 0.0, Put::Middle)?;
            done.push(j);
        }

        // the stairs
        for c in find(&|k| k == K::Core) {
            let apart = self.floor.ground && self.floor.home_per_floor;
            let ok = |j: usize| if apart { matches!(s[j].k, K::Parking | K::Sitout) } else { s[j].k.hub() };
            for entry in self.floor.ends(entry) {
            let j = (0..n).filter(|j| *j != c && ok(*j)).map(|j| (landing(self.r[c], entry, self.r[j]), j)).filter(|x| x.0 >= 0.9).max_by(|a, b| a.0.total_cmp(&b.0));
            let mut p = match j {
                Some((_, j)) => self.between(c, j)?,
                None if apart && self.floor.walk[entry] => self.outside(c, entry)?,
                None => return None,
            };
            // only in front of the first step
            if p.side != entry {
                let q = self.r[c];
                let deep = LANDING as f64 + 0.05;
                let t = self.floor.halves(self.r, c)[entry] as f64;
                match entry {
                    0 => p.hi = p.hi.min(q.y0 as f64 * STEP + t + deep),
                    2 => p.lo = p.lo.max(q.y1 as f64 * STEP - t - deep),
                    1 => p.lo = p.lo.max(q.x1 as f64 * STEP - t - deep),
                    _ => p.hi = p.hi.min(q.x0 as f64 * STEP + t + deep),
                }
            }
            let door = self.floor.home_per_floor;
            let want = if door { 1.0 } else { 1.5 };
            self.put(p, if door { Door } else { Opening }, want, 0.85, 2.1, 0.0, Put::Middle)?;
            }
        }

        let hub = |j: usize| match s[j].k {
            K::Passage => Some(0),
            K::Family => Some(1),
            K::Dining => Some(2),
            K::LivingDining => Some(3),
            K::Living => Some(4),
            _ => None,
        };
        for i in 0..n {
            let (j, wide) = match s[i].k {
                K::Master | K::Bed | K::Study | K::Den => (self.neighbour(i, 0.95, hub), 0.9),
                K::Kitchen => (
                    self.neighbour(i, 0.95, |j| match s[j].k {
                        K::Dining | K::LivingDining => Some(0),
                        k => k.hub().then_some(1),
                    }),
                    0.9,
                ),
                K::Pooja => (self.neighbour(i, 0.8, |j| s[j].k.hub().then_some(0)), 0.75),
                K::Common => (self.neighbour(i, 0.8, hub), 0.75),
                K::Bath | K::Dressing => (s[i].owner, 0.75),
                K::Utility => (self.neighbour(i, 0.8, |j| (s[j].k == K::Kitchen).then_some(0)), 0.8),
                K::Store => (self.neighbour(i, 0.8, |j| if s[j].k == K::Kitchen { Some(1) } else { s[j].k.hub().then_some(0) }), 0.75),
                K::Balcony | K::Terrace => (
                    self.neighbour(i, 1.0, |j| match s[j].k {
                        k if k.hub() => Some(if s[i].k == K::Terrace { 0 } else { 2 }),
                        K::Master => Some(1),
                        K::Bed => Some(2),
                        _ => None,
                    }),
                    1.8,
                ),
                _ => continue,
            };
            let j = j?;
            let p = self.between(i, j)?;
            if s[i].k.open() {
                self.put(p, SlidingDoor, wide, 0.9, 2.1, 0.0, Put::Middle)?;
            } else {
                self.put(p, Door, wide, wide.min(0.75), 2.1, 0.0, Put::Corner)?;
            }
        }
        Some(())
    }

    fn windows(&mut self) {
        let s = self.floor.specs;
        for i in 0..s.len() {
            let k = s[i].k;
            if k.open() {
                continue;
            }
            let (w, h) = self.floor.clear(self.r, i);
            let area = (w * h) as f64;
            // outside walls with light, the longest first; then walls to a balcony or porch
            let mut sides: Vec<Piece> = (0..4).filter(|x| self.floor.light[*x]).filter_map(|x| self.outside(i, x)).collect();
            sides.sort_by(|a, b| b.len().total_cmp(&a.len()));
            let mut open: Vec<Piece> = (0..s.len()).filter(|j| s[*j].k.open()).filter_map(|j| self.between(i, j)).collect();
            open.sort_by(|a, b| b.len().total_cmp(&a.len()));
            sides.extend(open);
            match k {
                K::Bath | K::Common | K::Store | K::Dressing => {
                    for p in sides {
                        if self.put(p, OpeningKind::Ventilator, 0.6, 0.45, 0.6, 1.5, Put::Middle).is_some() {
                            break;
                        }
                    }
                }
                K::Utility | K::Pooja => {
                    if let Some(p) = sides.first() {
                        self.put(*p, OpeningKind::Window, 0.9, 0.6, 1.2, 0.9, Put::Middle);
                    }
                }
                K::Core => {
                    if let Some(p) = sides.first() {
                        self.put(*p, OpeningKind::Window, 0.9, 0.6, 0.9, 1.2, Put::Middle);
                    }
                }
                K::Passage => {
                    if let Some(p) = sides.first() {
                        self.put(*p, OpeningKind::Window, 1.0, 0.6, 1.2, 0.9, Put::Middle);
                    }
                }
                _ => {
                    // a tenth of the floor, and air from two sides where there are two
                    let sill = if k == K::Kitchen { 1.05 } else { 0.75 };
                    let high = 2.1 - sill;
                    let mut left = area * 0.115 / high;
                    let sides: Vec<Piece> = sides
                        .iter()
                        .flat_map(|p| {
                            let n = windows_in(p.len());
                            let l = p.len() / n as f64;
                            (0..n).map(move |i| Piece { lo: p.lo + l * i as f64, hi: p.lo + l * (i + 1) as f64, ..*p })
                        })
                        .collect();
                    // twice: a door may leave free wall on both sides of it
                    for (nth, p) in sides.iter().chain(&sides).copied().enumerate() {
                        if nth > 1.min(sides.len() - 1) && left <= 0.0 {
                            break;
                        }
                        let want = ((left.max(0.9) * 1.15) / 0.3).ceil() * 0.3;
                        let want = want.min(if matches!(k, K::Living | K::LivingDining) { 2.7 } else if area > 20.0 { 2.4 } else { 1.8 }).min((p.len() - 0.3).max(0.6));
                        if let Some(w) = self.put(p, OpeningKind::Window, want, 0.6, high, sill, Put::Middle) {
                            left -= w;
                        }
                    }
                }
            }
        }
    }

    fn object(&mut self, item: &str, x: f64, y: f64, rotation: f64, width: f64, depth: f64) {
        let r = |v: f64| (v * 1000.0).round() / 1000.0;
        self.plan.objects.push(object(self.plan.objects.len(), item, r(x), r(y), rotation, r(width), r(depth)));
    }

    /// The clear inside of a room: from, to, metres on the plan.
    fn inside(&self, i: usize) -> (f64, f64, f64, f64) {
        let (t, q) = (self.floor.halves(self.r, i).map(f64::from), self.r[i]);
        (
            self.at.0 + q.x0 as f64 * STEP + t[3],
            self.at.1 + q.y0 as f64 * STEP + t[0],
            self.at.0 + q.x1 as f64 * STEP - t[1],
            self.at.1 + q.y1 as f64 * STEP - t[2],
        )
    }

    fn stairs(&mut self, entry: usize, goes_up: bool) {
        let Some(c) = self.floor.specs.iter().position(|s| s.k == K::Core) else { return };
        let (x0, y0, x1, y1) = self.inside(c);
        let (across, along) = if entry % 2 == 0 { (x1 - x0, y1 - y0) } else { (y1 - y0, x1 - x0) };
        let turn = entry as f64 * 90.0;
        let lift = if self.floor.lift { LIFT_W as f64 } else { 0.0 };
        if self.floor.straight {
            if goes_up {
                let (width, depth) = (across.clamp(FLIGHT_W as f64 - 0.01, 1.2), FLIGHT_L as f64 - 2.0 * LANDING as f64);
                let (x, y) = match entry {
                    0 => (x0 + across / 2.0, y0 + LANDING as f64 + depth / 2.0),
                    1 => (x1 - LANDING as f64 - depth / 2.0, y0 + across / 2.0),
                    2 => (x1 - across / 2.0, y1 - LANDING as f64 - depth / 2.0),
                    _ => (x0 + LANDING as f64 + depth / 2.0, y1 - across / 2.0),
                };
                self.plan.staircases = 1;
                self.object("stair-straight", x, y, turn, width, depth);
            }
            return;
        }
        let width = (across - lift).clamp(STAIR_W as f64 - 0.01, 2.4);
        let depth = (along - LANDING as f64).min(3.6);
        // middle of a piece given across from its left and along from the entry
        let place = |u: f64, v: f64| match entry {
            0 => (x0 + u, y0 + v),
            1 => (x1 - v, y0 + u),
            2 => (x1 - u, y1 - v),
            _ => (x0 + v, y1 - u),
        };
        if goes_up {
            self.plan.staircases = 1;
            let (x, y) = place(width / 2.0, LANDING as f64 + depth / 2.0);
            self.object("stair-dogleg", x, y, turn, width, depth);
        }
        if self.floor.lift {
            let (x, y) = place(across - 0.8, 1.35 + 0.8);
            self.object("lift", x, y, turn, 1.6, 1.6);
        }
    }

    fn cars(&mut self, parking: Parking) {
        let Some(i) = self.floor.specs.iter().position(|s| s.k == K::Parking) else { return };
        let (x0, y0, x1, y1) = self.inside(i);
        let (w, d, y) = (x1 - x0, y1 - y0, (y0 + y1) / 2.0);
        match parking {
            Parking::TwoCars if w >= 4.85 => {
                self.object("car-suv", x0 + w * 0.26, y, 0.0, 1.9, 4.5);
                self.object("car-hatch", x0 + w * 0.74, y, 0.0, 1.7, 3.85);
            }
            Parking::TwoCars => {
                self.object("car-suv", (x0 + x1) / 2.0, y0 + d * 0.26, 0.0, 1.9, 4.5);
                self.object("car-hatch", (x0 + x1) / 2.0, y0 + d * 0.76, 0.0, 1.7, 3.85);
            }
            Parking::Car => self.object("car-suv", (x0 + x1) / 2.0, y, 0.0, 1.9, 4.5),
            _ => {}
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Style {
    Outer,
    Inner,
    Low,
}

fn object(nth: usize, item: &str, x: f64, y: f64, rotation: f64, width: f64, depth: f64) -> PlacedObject {
    PlacedObject {
        id: format!("b{}", nth + 1),
        item: item.into(),
        x,
        y,
        rotation,
        width,
        depth,
        height: None,
        elevation: None,
        label: None,
        color: None,
        material: None,
        style: None,
        second: None,
        mirrored: false,
        parts: Vec::new(),
    }
}

pub fn floor_name(i: usize) -> String {
    ["Ground floor", "First floor", "Second floor", "Third floor"].get(i).map_or_else(|| format!("Floor {i}"), |s| s.to_string())
}

/// Degrees from "up" on the drawing to north, clockwise.
pub fn north(facing: Dir) -> f64 {
    // the road is drawn at the bottom, so "up" looks away from it
    match facing {
        Dir::S => 0.0,
        Dir::E => 90.0,
        Dir::N => 180.0,
        Dir::W => 270.0,
    }
}

/// One floor, or nothing when a door does not fit.
pub fn draw(floor: &Floor, r: &[R], entry: usize, nth: usize, goes_up: bool, house: House, parking: Parking) -> Option<FloorPlan> {
    let at = (house.x + OUTER as f64, house.y + OUTER as f64);
    let plan = FloorPlan {
        id: format!("f{nth}"),
        name: floor_name(nth),
        levels: 1,
        source: Some(PlanSource { kind: SourceKind::Manual, file_id: None, file_name: None, detected_unit: None }),
        north: Some(north(floor.facing)),
        ..FloorPlan::default()
    };
    let mut d = Drawing { floor, r, at, plan, lines: Vec::new() };
    d.walls();
    d.doors(entry)?;
    d.windows();
    d.stairs(entry, goes_up);
    d.cars(parking);
    let rooms: Vec<Room> = floor
        .specs
        .iter()
        .enumerate()
        .map(|(i, s): (usize, &Spec)| {
            let (x0, y0, x1, y1) = d.inside(i);
            let polygon = vec![Point::new(x0, y0), Point::new(x1, y0), Point::new(x1, y1), Point::new(x0, y1)];
            Room { id: format!("r{}", i + 1), name: s.name.clone(), kind: s.k.kind(), polygon }
        })
        .collect();
    d.plan.rooms = rooms;
    // the same outlines the editor would find
    d.plan.rooms = detect_rooms(&d.plan, &[]);
    Some(d.plan)
}

/// Compound wall, gates, drive, borewell and tanks around the ground floor.
pub fn site(plan: &mut FloorPlan, b: &Brief, h: House, yard: bool) {
    let (w, d) = (b.plot_width, b.plot_depth);
    let r = |v: f64| (v * 1000.0).round() / 1000.0;
    // middles of the cars that stand in the house
    let cars: Vec<f64> = plan.objects.iter().filter(|o| o.item.starts_with("car-")).map(|o| o.x).collect();
    let mut add = |item: &str, x: f64, y: f64, turn: f64, width: f64, depth: f64| {
        let n = plan.objects.len();
        plan.objects.push(object(n, item, r(x), r(y), turn, r(width), r(depth)));
    };
    let space = [h.y, w - h.x - h.width, d - h.y - h.depth, h.x];
    let t = 0.15;
    // where cars drive in
    let car = b.parking == Parking::Car || b.parking == Parking::TwoCars;
    // where the car goes: from, to, depth
    let mut drive = (0.0, 0.0, 0.0);
    if space[0] >= 0.6 {
        let gate_w = if car { if b.parking == Parking::TwoCars && if yard { w > 6.6 } else { cars.len() > 1 && cars[0] != cars[1] } { 4.9f64 } else { 3.3 } } else { 0.0 }.min(w - 2.0);
        let gate_x = if yard { if b.vastu && !east_or_north_right(b.facing) { gate_w / 2.0 + 0.2 } else { w - gate_w / 2.0 - 0.2 } } else if cars.is_empty() { w / 2.0 } else { cars.iter().sum::<f64>() / cars.len() as f64 };
        let gate_x = gate_x.clamp(gate_w / 2.0 + 0.1, (w - gate_w / 2.0 - 0.1).max(gate_w / 2.0 + 0.1));
        // the small gate goes where more room is left
        let (left, right) = (gate_x - gate_w / 2.0, w - gate_x - gate_w / 2.0);
        let mut gaps = Vec::new();
        if gate_w > 2.0 {
            add("gate-double", gate_x, t / 2.0, 0.0, gate_w, 0.3);
            gaps.push((gate_x - gate_w / 2.0, gate_x + gate_w / 2.0));
        }
        if left.max(right) > 1.8 {
            let x = if gate_w <= 2.0 { w / 2.0 } else if left > right { left / 2.0 } else { w - right / 2.0 };
            add("gate-wicket", x, t / 2.0, 0.0, 1.3, 0.3);
            gaps.push((x - 0.65, x + 0.65));
        }
        gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut from = 0.0;
        for (a, z) in gaps.into_iter().chain([(w, w)]) {
            if a - from > 0.3 {
                add("compound-wall", (from + a) / 2.0, t / 2.0, 0.0, a - from, t);
            }
            from = z;
        }
        if car && gate_w > 2.0 {
            let deep = if yard { space[0] - 0.1 } else { h.y };
            if deep - t > 0.4 {
                add("driveway", gate_x, t + (deep - t) / 2.0, 0.0, gate_w - 0.5, deep - t);
            }
            if yard {
                let y = (t + deep.min(t + 5.2)) / 2.0;
                if gate_w > 4.0 {
                    add("car-suv", gate_x - 1.15, y, 0.0, 1.9, 4.5);
                    add("car-hatch", gate_x + 1.15, y, 0.0, 1.7, 3.85);
                } else {
                    add("car-suv", gate_x, y, 0.0, 1.9, 4.5);
                }
            }
            drive = (gate_x - gate_w / 2.0 - 0.2, gate_x + gate_w / 2.0 + 0.2, deep + 0.2);
        }
    }
    for side in 1..4 {
        if space[side] < 0.3 {
            continue; // the house wall stands there
        }
        match side {
            1 => add("compound-wall", w - t / 2.0, d / 2.0, 90.0, d - 2.0 * t, t),
            2 => add("compound-wall", w / 2.0, d - t / 2.0, 0.0, w, t),
            _ => add("compound-wall", t / 2.0, d / 2.0, 90.0, d - 2.0 * t, t),
        }
    }
    // a strip around the house, by direction: water north-east, septic tank north-west
    let mut corner = |item: &str, dirs: [Dir; 2], long: f64, short: f64| {
        let sides: Vec<usize> = (0..4).filter(|s| dirs.contains(&dir_of(b.facing, *s))).collect();
        let (a, z) = (sides[0], sides[1]);
        for (s, other) in [(z, a), (a, z)] {
            if s == 0 || space[s] < short + t + 0.25 {
                continue;
            }
            let near = t + 0.15 + long / 2.0;
            let mid = t + (space[s] - t) / 2.0;
            let (x, y, turn) = match (s, other) {
                (2, 1) => (w - near, d - mid, 0.0),
                (2, _) => (near, d - mid, 0.0),
                (1, 2) => (w - mid, d - near, 90.0),
                (1, _) => (w - mid, near, 90.0),
                (_, 2) => (mid, d - near, 90.0),
                (_, _) => (mid, near, 90.0),
            };
            // not where the car drives: further back beside the house
            let (hx, hy) = if turn == 0.0 { (long / 2.0, short / 2.0) } else { (short / 2.0, long / 2.0) };
            let y = if x + hx > drive.0 && x - hx < drive.1 && y - hy < drive.2 { drive.2 + hy } else { y };
            if y + hy > d - t {
                continue;
            }
            add(item, x, y, turn, long, short);
            return;
        }
    };
    corner("borewell", [Dir::N, Dir::E], 0.45, 0.45);
    corner("septic", [Dir::N, Dir::W], 2.2, 1.1);
    plan.annotations.push(Annotation {
        id: "a1".into(),
        kind: AnnotationKind::Text,
        a: Point::new(r(w / 2.0), -1.2),
        b: None,
        text: Some("ROAD".into()),
        size: Some(0.45),
        offset: None,
    });
}

fn east_or_north_right(f: Dir) -> bool {
    matches!(dir_of(f, 1), Dir::N | Dir::E)
}
