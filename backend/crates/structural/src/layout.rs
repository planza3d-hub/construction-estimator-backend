//! Where columns, beams and slabs go, worked out from the architect's plans.
//!
//! * A column stands only where every storey below it has a wall (or an open
//!   parking floor) and no door or window.
//! * Beams run under the walls of the floor above and over the main walls of
//!   the floor below. A beam that would end in the air runs on to the next one.
//! * The slabs are the closed shapes between the beams.

use geometry::model::{FloorPlan, Room, RoomKind, Wall, WallKind};
use geometry::primitives::{area, centroid, dist_to_segment, point_in_polygon, project};
use geometry::Point;
use serde::{Deserialize, Serialize};

/// Two lines closer than this are one line of beams.
const SNAP: f64 = 0.22;
const TOUCH: f64 = 0.03;
/// Walls this low are balcony and terrace edges.
const LOW: f64 = 1.5;

/// A column given by the engineer or drawn by the architect.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GivenColumn {
    pub x: f64,
    pub y: f64,
    /// Size along X and along Y, m.
    #[serde(default)]
    pub bx: Option<f64>,
    #[serde(default)]
    pub by: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub max_span: f64,
    /// Slabs wider than this get a beam below them.
    pub max_slab: f64,
    pub given: Vec<GivenColumn>,
    /// Columns may stand inside rooms of the open parking floor.
    pub stilt: bool,
}

#[derive(Debug, Clone)]
pub struct Stack {
    pub at: Point,
    /// Highest floor it reaches (1 = the slab over the lowest storey).
    pub top: usize,
    /// The long side runs along X.
    pub along_x: bool,
    pub size: Option<(f64, f64)>,
}

/// One straight line of beams on a floor.
#[derive(Debug, Clone)]
pub struct Line {
    pub a: Point,
    pub b: Point,
    /// Under or over a main wall; the rest were added to carry something.
    pub main: bool,
}

/// Piece of a line between two joints.
#[derive(Debug, Clone)]
pub struct Piece {
    pub i: usize,
    pub j: usize,
    pub line: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelUse {
    Floor,
    Roof,
    /// Stairs pass through it.
    Stair,
    /// Lift, duct or open to the sky.
    Open,
}

#[derive(Debug, Clone)]
pub struct Panel {
    pub polygon: Vec<Point>,
    /// (piece index, length) along the edge.
    pub pieces: Vec<usize>,
    pub usage: PanelUse,
    /// Rooms standing on it, with the share of its area.
    pub rooms: Vec<(RoomKind, f64)>,
}

/// Floor that reaches out past the last beam.
#[derive(Debug, Clone)]
pub struct Ledge {
    pub polygon: Vec<Point>,
    pub reach: f64,
    pub length: f64,
    /// Beam pieces that hold it.
    pub pieces: Vec<usize>,
    pub kind: RoomKind,
    pub has_back_span: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Level {
    pub joints: Vec<Point>,
    /// Stack standing under each joint.
    pub column: Vec<Option<usize>>,
    pub lines: Vec<Line>,
    pub pieces: Vec<Piece>,
    pub panels: Vec<Panel>,
    pub ledges: Vec<Ledge>,
}

/// A column that needs a door or window to move a little.
#[derive(Debug, Clone)]
pub struct Clash {
    pub stack: usize,
    pub storey: usize,
    pub what: String,
    pub kind: String,
    pub by: f64,
}

#[derive(Debug, Clone, Default)]
pub struct Layout {
    pub stacks: Vec<Stack>,
    /// `levels[0]` are the plinth beams, `levels[k]` the slab over storey k.
    pub levels: Vec<Level>,
    pub clashes: Vec<Clash>,
    pub notes: Vec<(bool, String)>,
}

fn full(w: &Wall) -> bool {
    w.height.is_none_or(|h| h > LOW) && w.length() > 0.3
}
fn main_wall(w: &Wall) -> bool {
    full(w) && w.kind != WallKind::Partition
}
/// Main walls, and the light ones around stairs, lifts and ducts: the slab
/// stops there, so its edge needs a beam.
fn bearing(plan: &FloorPlan, w: &Wall) -> bool {
    if !full(w) || w.kind != WallKind::Partition {
        return main_wall(w);
    }
    let n = w.dir().perp();
    let beside = |side: f64| {
        let hits = (1..8).filter(|i| {
            let p = w.at(w.length() * *i as f64 / 8.0).add(n.scale(side * (w.thickness / 2.0 + 0.15)));
            plan.rooms.iter().any(|r| matches!(r.kind, RoomKind::Staircase | RoomKind::Lift | RoomKind::Duct) && r.polygon.len() > 2 && point_in_polygon(p, &r.polygon))
        });
        hits.count() >= 3
    };
    w.length() > 0.9 && (beside(1.0) || beside(-1.0))
}

/// Common lines for walls that nearly line up, over all floors.
struct Grid {
    xs: Vec<f64>,
    ys: Vec<f64>,
}

impl Grid {
    fn new(plans: &[&FloorPlan]) -> Grid {
        let (mut xs, mut ys) = (Vec::new(), Vec::new());
        for w in plans.iter().flat_map(|p| &p.walls).filter(|w| full(w)) {
            let d = w.dir();
            let weight = w.length() * if main_wall(w) { 10.0 } else { 1.0 };
            if d.y.abs() < 0.03 {
                ys.push(((w.start.y + w.end.y) / 2.0, weight));
            } else if d.x.abs() < 0.03 {
                xs.push(((w.start.x + w.end.x) / 2.0, weight));
            }
        }
        Grid { xs: Self::merge(xs), ys: Self::merge(ys) }
    }
    /// The heaviest line keeps its place and takes in its neighbours.
    fn merge(mut v: Vec<(f64, f64)>) -> Vec<f64> {
        let mut sums: Vec<(f64, f64)> = Vec::new();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (x, w) in v {
            match sums.last_mut() {
                Some(l) if (x - l.0).abs() < 0.02 => l.1 += w,
                _ => sums.push((x, w)),
            }
        }
        sums.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut out: Vec<f64> = Vec::new();
        for (x, _) in sums {
            if out.iter().all(|o| (o - x).abs() >= SNAP) {
                out.push(x);
            }
        }
        out
    }
    fn snap(v: &[f64], x: f64) -> f64 {
        v.iter().copied().min_by(|a, b| (a - x).abs().total_cmp(&(b - x).abs())).filter(|n| (n - x).abs() < SNAP).unwrap_or(x)
    }
    fn point(&self, p: Point) -> Point {
        Point::new(Self::snap(&self.xs, p.x), Self::snap(&self.ys, p.y))
    }
}

fn along(l: &Line, p: Point) -> f64 {
    project(p, l.a, l.b).0
}
fn on(l: &Line, p: Point) -> bool {
    dist_to_segment(p, l.a, l.b) < TOUCH
}
/// Strictly inside the line, not at its ends.
fn through(l: &Line, p: Point) -> bool {
    on(l, p) && p.dist(l.a) > TOUCH && p.dist(l.b) > TOUCH
}
fn dir(l: &Line) -> Point {
    l.b.sub(l.a).unit()
}

/// Join pieces that lie on each other or continue each other.
fn join(mut lines: Vec<Line>) -> Vec<Line> {
    lines.retain(|l| l.a.dist(l.b) > 0.3);
    let mut again = true;
    while again {
        again = false;
        'outer: for i in 0..lines.len() {
            for j in i + 1..lines.len() {
                let (p, q) = (&lines[i], &lines[j]);
                let d = dir(p);
                if d.cross(dir(q)).abs() > 0.02 || d.cross(q.a.sub(p.a)).abs() > TOUCH {
                    continue;
                }
                let len = p.a.dist(p.b);
                let (s, t) = (q.a.sub(p.a).dot(d), q.b.sub(p.a).dot(d));
                let (lo, hi) = (s.min(t), s.max(t));
                if hi < -TOUCH || lo > len + TOUCH {
                    continue;
                }
                let (lo, hi) = (lo.min(0.0), hi.max(len));
                lines[i] = Line { a: p.a.add(d.scale(lo)), b: p.a.add(d.scale(hi)), main: p.main || q.main };
                lines.remove(j);
                again = true;
                break 'outer;
            }
        }
    }
    lines
}

fn crossing(p: &Line, q: &Line) -> Option<Point> {
    let (d, e) = (dir(p), dir(q));
    let den = d.cross(e);
    if den.abs() < 0.05 {
        return None;
    }
    let w = q.a.sub(p.a);
    let s = w.cross(e) / den;
    let t = w.cross(d) / den;
    let (lp, lq) = (p.a.dist(p.b), q.a.dist(q.b));
    ((-TOUCH..=lp + TOUCH).contains(&s) && (-TOUCH..=lq + TOUCH).contains(&t)).then(|| p.a.add(d.scale(s)))
}

/// First beam met going from `from` along `d`.
fn next_beam(lines: &[Line], from: Point, d: Point, limit: f64) -> Option<(f64, usize)> {
    let mut best: Option<(f64, usize)> = None;
    for (k, l) in lines.iter().enumerate() {
        let e = dir(l);
        let den = d.cross(e);
        if den.abs() < 0.1 {
            continue;
        }
        let w = l.a.sub(from);
        let s = w.cross(e) / den;
        let t = w.cross(d) / den;
        if s > 0.1 && s <= limit && t >= -TOUCH && t <= l.a.dist(l.b) + TOUCH && best.is_none_or(|(b, _)| s < b) {
            best = Some((s, k));
        }
    }
    best
}

/// Run every loose end on until it meets a support.
fn settle(lines: &mut Vec<Line>, held: &dyn Fn(Point) -> bool) {
    for _ in 0..80 {
        let mut change: Option<(usize, bool, f64)> = None;
        let mut hang = Vec::new();
        for (i, l) in lines.iter().enumerate() {
            for at_a in [true, false] {
                let p = if at_a { l.a } else { l.b };
                if held(p) || lines.iter().enumerate().any(|(j, o)| j != i && through(o, p)) {
                    continue;
                }
                let d = dir(l).scale(if at_a { -1.0 } else { 1.0 });
                let others: Vec<Line> = lines.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, o)| o.clone()).collect();
                match next_beam(&others, p, d, 7.0) {
                    Some((s, _)) if change.is_none_or(|(_, _, b)| s < b) => change = Some((i, at_a, s)),
                    Some(_) => {}
                    None => hang.push((i, at_a)),
                }
            }
        }
        if change.is_none() {
            // a free end needs a stiff other end: a column, or the beam going on
            for (i, at_a) in hang {
                let l = &lines[i];
                let len = l.a.dist(l.b);
                let columns = (0..=(len / 0.05) as usize).any(|t| held(l.a.add(dir(l).scale((t as f64 * 0.05).min(len)))) );
                let other = if at_a { l.b } else { l.a };
                let supports = lines.iter().enumerate().filter(|(j, o)| *j != i && crossing(o, l).is_some_and(|c| c.dist(if at_a { l.a } else { l.b }) > 0.1)).count();
                if !columns && supports < 2 {
                    let d = dir(l).scale(if at_a { 1.0 } else { -1.0 });
                    if let Some((s, _)) = next_beam(lines, other, d, 7.0) {
                        change = Some((i, !at_a, s));
                        break;
                    }
                }
            }
        }
        let Some((i, at_a, s)) = change else { return };
        let l = &mut lines[i];
        let d = dir(l);
        if at_a {
            l.a = l.a.sub(d.scale(s));
        } else {
            l.b = l.b.add(d.scale(s));
        }
        *lines = join(std::mem::take(lines));
    }
}

struct Work<'a> {
    /// Plan of each storey, lowest first.
    plans: Vec<&'a FloorPlan>,
    grid: Grid,
    o: Options,
    notes: Vec<(bool, String)>,
}

impl<'a> Work<'a> {
    /// Beam line of a wall, on the common grid.
    fn line(&self, w: &Wall) -> Line {
        let d = w.dir();
        let (mut a, mut b) = (self.grid.point(w.start), self.grid.point(w.end));
        if d.y.abs() < 0.03 {
            let y = Grid::snap(&self.grid.ys, (w.start.y + w.end.y) / 2.0);
            (a.y, b.y) = (y, y);
        } else if d.x.abs() < 0.03 {
            let x = Grid::snap(&self.grid.xs, (w.start.x + w.end.x) / 2.0);
            (a.x, b.x) = (x, x);
        }
        Line { a, b, main: main_wall(w) }
    }

    /// Plan standing on floor `k` and plan below it.
    fn around(&self, k: usize) -> (Option<&'a FloorPlan>, Option<&'a FloorPlan>) {
        (self.plans.get(k).copied(), k.checked_sub(1).and_then(|b| self.plans.get(b).copied()))
    }

    fn walls(&self, k: usize, pick: fn(&FloorPlan, &Wall) -> bool) -> Vec<Line> {
        let (up, down) = self.around(k);
        join(up.into_iter().chain(down).flat_map(|p| p.walls.iter().filter(move |w| pick(p, w)).map(move |w| Line { main: bearing(p, w), ..self.line(w) })).collect())
    }

    /// Whether a column can stand here in storey `s`. `give`: how far a door or
    /// window may have to move for it.
    fn free(&self, s: usize, p: Point, give: f64) -> bool {
        let plan = self.plans[s];
        let mut on_wall = false;
        for w in plan.walls.iter().filter(|w| full(w)) {
            let l = self.line(w);
            if dist_to_segment(p, l.a, l.b) > 0.12 {
                continue;
            }
            on_wall = true;
            let at = project(p, w.start, w.end).0;
            if plan.openings.iter().any(|o| o.wall_id == w.id && (at - o.position).abs() < o.width / 2.0 + 0.10 - give) {
                return false;
            }
        }
        on_wall || (self.o.stilt && plan.rooms.iter().any(|r| r.kind == RoomKind::Parking && point_in_polygon(p, &r.polygon)))
    }

    /// Storeys a column can rise through from the foundation.
    fn rise(&self, p: Point) -> usize {
        self.rise_with(p, 0.0)
    }
    fn rise_with(&self, p: Point, give: f64) -> usize {
        (0..self.plans.len()).take_while(|s| self.free(*s, p, give)).count()
    }

    /// Doors and windows in the way of a column.
    fn clashes(&self, stack: usize, p: Point, top: usize) -> Vec<Clash> {
        let mut out = Vec::new();
        for (s, plan) in self.plans.iter().enumerate().take(top) {
            for w in plan.walls.iter().filter(|w| full(w)) {
                let l = self.line(w);
                if dist_to_segment(p, l.a, l.b) > 0.12 {
                    continue;
                }
                let at = project(p, w.start, w.end).0;
                for o in plan.openings.iter().filter(|o| o.wall_id == w.id) {
                    let by = o.width / 2.0 + 0.10 - (at - o.position).abs();
                    if by > 0.01 {
                        let kind = match o.kind {
                            geometry::model::OpeningKind::Door | geometry::model::OpeningKind::SlidingDoor => "door",
                            geometry::model::OpeningKind::Opening => "opening",
                            _ => "window",
                        };
                        let what = format!("the {:.2} m wide {kind}{}", o.width, o.tag.as_ref().map(|t| format!(" {t}")).unwrap_or_default());
                        out.push(Clash { stack, storey: s, what, kind: kind.into(), by: (by * 20.0).ceil() / 20.0 });
                    }
                }
            }
        }
        out
    }

    /// How far the beams, run on to their supports, pass the longest span:
    /// summed over the floors that differ.
    fn excess(&self, lines: &[(usize, Vec<Line>)], stacks: &[(Point, usize)]) -> f64 {
        let mut sum = 0.0;
        for (k, level) in lines {
            let here: Vec<Point> = stacks.iter().filter(|(_, top)| *top >= (*k).max(1)).map(|s| s.0).collect();
            let mut level = level.clone();
            settle(&mut level, &|p| here.iter().any(|q| q.dist(p) < TOUCH));
            for (i, l) in level.iter().enumerate() {
                let len = l.a.dist(l.b);
                let mut at: Vec<f64> = here.iter().filter(|p| on(l, **p)).map(|p| along(l, *p)).collect();
                for (e, t) in [(l.a, 0.0), (l.b, len)] {
                    if level.iter().enumerate().any(|(j, o)| j != i && through(o, e)) {
                        at.push(t);
                    }
                }
                at.sort_by(f64::total_cmp);
                let (Some(first), Some(last)) = (at.first().copied(), at.last().copied()) else {
                    sum += 3.0 * len;
                    continue;
                };
                // a length past the last support hangs free: count it double
                sum += 2.0 * first + 2.0 * (len - last);
                sum += at.windows(2).map(|w| (w[1] - w[0] - 1.08 * self.o.max_span).max(0.0)).sum::<f64>();
                // beams resting on beams rather than on columns cost a little
                sum += 0.05 * at.iter().filter(|t| !here.iter().any(|p| p.dist(l.a.add(dir(l).scale(**t))) < TOUCH)).count() as f64;
            }
        }
        sum
    }

    fn columns(&mut self) -> Vec<Stack> {
        let n = self.plans.len();
        let lines: Vec<Vec<Line>> = (0..=n).map(|k| self.walls(k, bearing)).collect();
        let every: Vec<Vec<Line>> = (0..=n).map(|k| self.walls(k, |_, w| full(w))).collect();
        // how far up a beam passes over this point
        let needed = |p: Point, rise: usize| (1..=rise).rev().find(|k| every[*k].iter().any(|l| on(l, p))).unwrap_or(rise.max(1));

        let mut found: Vec<(Point, usize)> = Vec::new();
        if !self.o.given.is_empty() {
            for g in &self.o.given {
                let c = Point::new(g.x, g.y);
                // stands on the nearest beam line, if one is close
                let mut p = self.grid.point(c);
                if (p.x - c.x).abs() > SNAP || (p.y - c.y).abs() > SNAP {
                    p = c;
                }
                let near = every.iter().flatten().map(|l| (dist_to_segment(p, l.a, l.b), l)).min_by(|a, b| a.0.total_cmp(&b.0));
                if let Some((d, l)) = near
                    && d > TOUCH
                    && d < 0.45
                {
                    p = l.a.add(dir(l).scale(along(l, p).clamp(0.0, l.a.dist(l.b))));
                }
                let top = (1..=n).rev().find(|k| every[*k].iter().any(|l| on(l, p))).unwrap_or(1);
                // never through a room of an upper floor
                let clear = (1..top).take_while(|s| self.plans[*s].walls.iter().any(|w| full(w) && dist_to_segment(p, w.start, w.end) < 0.3)).count() + 1;
                if found.iter().all(|(q, _)| q.dist(p) > 0.2) {
                    found.push((p, clear));
                }
            }
        } else {
            let mut spots: Vec<Point> = Vec::new();
            for level in &every {
                for (i, l) in level.iter().enumerate() {
                    spots.extend([l.a, l.b]);
                    spots.extend(level[i + 1..].iter().filter(|m| l.main || m.main).filter_map(|m| crossing(l, m)));
                }
            }
            for p in spots {
                let rise = self.rise(p);
                if rise > 0 && found.iter().all(|(q, _)| q.dist(p) > 0.3) {
                    found.push((p, needed(p, rise)));
                }
            }
            // beams still too long get a column near the middle, clear of openings
            for _ in 0..40 {
                let mut worst: Option<(f64, Point, usize)> = None;
                for (k, level) in lines.iter().enumerate() {
                    for l in level.iter().filter(|l| l.main) {
                        let mut at: Vec<f64> = found.iter().filter(|(p, top)| *top >= k.max(1) && on(l, *p)).map(|(p, _)| along(l, *p)).collect();
                        at.extend([0.0, l.a.dist(l.b)]);
                        at.sort_by(f64::total_cmp);
                        for w in at.windows(2) {
                            let gap = w[1] - w[0];
                            if gap <= self.o.max_span || worst.as_ref().is_some_and(|(g, ..)| *g >= gap) {
                                continue;
                            }
                            let mid = (w[0] + w[1]) / 2.0;
                            let spot = (0..(gap / 0.1) as usize)
                                .map(|i| mid + 0.05 * i as f64 * if i % 2 == 0 { 1.0 } else { -1.0 })
                                .filter(|t| *t > w[0] + 1.0 && *t < w[1] - 1.0)
                                .map(|t| self.grid.point(l.a.add(dir(l).scale(t))))
                                .filter(|p| on(l, *p))
                                .find(|p| self.rise(*p) >= k.max(1));
                            if let Some(p) = spot {
                                worst = Some((gap, p, needed(p, self.rise(p))));
                            }
                        }
                    }
                }
                let Some((_, p, top)) = worst else { break };
                found.push((p, top));
            }
            // still too long: a column where a window can make room for it
            let mut close: Vec<(Point, usize)> = Vec::new();
            for level in &every {
                for (i, l) in level.iter().enumerate().filter(|(_, l)| l.main) {
                    for p in [l.a, l.b].into_iter().chain(level[i + 1..].iter().filter_map(|m| crossing(l, m))) {
                        let rise = self.rise_with(p, 0.45);
                        if rise > self.rise(p) && close.iter().all(|(q, _)| q.dist(p) > 0.3) {
                            close.push((p, needed(p, rise)));
                        }
                    }
                }
            }
            let differ = self.differ(&lines);
            loop {
                let now = self.excess(&differ, &found);
                let best = close
                    .iter()
                    .map(|c| {
                        let mut more: Vec<(Point, usize)> = found.iter().copied().filter(|(q, _)| q.dist(c.0) > 0.3).collect();
                        more.push(*c);
                        (self.excess(&differ, &more), more)
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                match best {
                    Some((e, more)) if e < now - 1.0 => found = more,
                    _ => break,
                }
            }
            self.thin(&lines, &mut found);
        }

        let mut out: Vec<Stack> = found
            .into_iter()
            .map(|(p, top)| {
                // the long side hides in the longest wall
                let run = |x: bool| -> f64 { lines.iter().flatten().filter(|l| on(l, p) && (dir(l).y.abs() < 0.5) == x).map(|l| l.a.dist(l.b)).sum() };
                let given = self.o.given.iter().filter(|g| Point::new(g.x, g.y).dist(p) < 0.5).min_by(|a, b| Point::new(a.x, a.y).dist(p).total_cmp(&Point::new(b.x, b.y).dist(p)));
                let size = given.and_then(|g| Some((g.bx?, g.by?)));
                Stack { at: p, top, along_x: size.map_or(run(true) >= run(false), |(x, y)| x >= y), size }
            })
            .collect();
        out.sort_by(|a, b| b.at.y.total_cmp(&a.at.y).then(a.at.x.total_cmp(&b.at.x)));
        // rows read left to right, top to bottom, as on a drawing
        let mut rows: Vec<Vec<Stack>> = Vec::new();
        for s in out {
            match rows.last_mut() {
                Some(r) if (r[0].at.y - s.at.y).abs() < 0.4 => r.push(s),
                _ => rows.push(vec![s]),
            }
        }
        rows.iter_mut().for_each(|r| r.sort_by(|a, b| a.at.x.total_cmp(&b.at.x)));
        rows.into_iter().flatten().collect()
    }

    /// Floors with the same plans above and below need one look.
    fn differ(&self, lines: &[Vec<Line>]) -> Vec<(usize, Vec<Line>)> {
        let key = |k: usize| {
            let (a, b) = self.around(k);
            (a.map(|p| p as *const FloorPlan), b.map(|p| p as *const FloorPlan))
        };
        (0..lines.len()).filter(|k| (k + 1..lines.len()).all(|j| key(j) != key(*k))).map(|k| (k, lines[k].clone())).collect()
    }

    /// Take away columns the beams can do without, the least useful first.
    fn thin(&self, lines: &[Vec<Line>], found: &mut Vec<(Point, usize)>) {
        let differ = self.differ(lines);
        let corner = |p: Point| {
            let e = |l: &Line| l.a.dist(p) < TOUCH || l.b.dist(p) < TOUCH;
            lines[1..].iter().chain(std::iter::once(&lines[0])).any(|lv| {
                let ends: Vec<&Line> = lv.iter().filter(|l| l.main && e(l)).collect();
                ends.iter().enumerate().any(|(i, a)| ends[i + 1..].iter().any(|b| dir(a).cross(dir(b)).abs() > 0.3)) && !lv.iter().any(|l| l.main && through(l, p))
            })
        };
        let use_of = |found: &[(Point, usize)], i: usize| {
            let (p, top) = found[i];
            let near = found.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, (q, _))| q.dist(p)).fold(9.0, f64::min);
            let ways = lines.iter().map(|lv| lv.iter().filter(|l| l.main && on(l, p)).count()).max().unwrap_or(0);
            near + 0.9 * ways as f64 + 0.3 * top as f64
        };
        let mut base = self.excess(&differ, found);
        loop {
            let mut order: Vec<usize> = (0..found.len()).filter(|i| !corner(found[*i].0)).collect();
            order.sort_by(|a, b| use_of(found, *a).total_cmp(&use_of(found, *b)));
            let mut gone = None;
            for i in order {
                let mut less = found.clone();
                less.remove(i);
                let e = self.excess(&differ, &less);
                if less.len() >= 4 && e <= base + 0.21 {
                    gone = Some((i, e));
                    break;
                }
            }
            let Some((i, e)) = gone else { break };
            found.remove(i);
            base = e;
        }
    }

    /// Beam lines of one floor, each end held by a column or another beam.
    fn beams(&mut self, k: usize, stacks: &[Stack]) -> Vec<Line> {
        let held = |p: Point| stacks.iter().any(|s| s.top >= k.max(1) && s.at.dist(p) < TOUCH);
        let mut lines = self.walls(k, bearing);
        let light: Vec<Line> = self.walls(k, |p, w| full(w) && !bearing(p, w));

        // columns with a beam one way only get one the other way
        let add = |lines: &mut Vec<Line>, l: Line| {
            lines.push(l);
            *lines = join(std::mem::take(lines));
        };
        let here: Vec<Point> = stacks.iter().filter(|s| s.top >= k.max(1)).map(|s| s.at).collect();
        for p in &here {
            for want_x in [true, false] {
                let has = |ls: &[Line]| ls.iter().any(|l| on(l, *p) && (dir(l).y.abs() < 0.5) == want_x);
                if has(&lines) {
                    continue;
                }
                // a beam already runs beside it
                let beside = |l: &Line| {
                    let off = dir(l).cross(p.sub(l.a)).abs();
                    let t = p.sub(l.a).dot(dir(l));
                    (dir(l).y.abs() < 0.5) == want_x && off < 0.7 && t > -0.3 && t < l.a.dist(l.b) + 0.3
                };
                if lines.iter().any(beside) {
                    continue;
                }
                if let Some(l) = light.iter().find(|l| on(l, *p) && (dir(l).y.abs() < 0.5) == want_x) {
                    add(&mut lines, l.clone());
                } else {
                    // straight to a column that faces it
                    let facing = here
                        .iter()
                        .filter(|q| if want_x { (q.y - p.y).abs() < TOUCH && (q.x - p.x).abs() > 0.5 } else { (q.x - p.x).abs() < TOUCH && (q.y - p.y).abs() > 0.5 })
                        .filter(|q| q.dist(*p) <= self.o.max_span + 1.5)
                        .min_by(|a, b| a.dist(*p).total_cmp(&b.dist(*p)));
                    if let Some(q) = facing {
                        add(&mut lines, Line { a: *p, b: *q, main: false });
                    }
                }
            }
        }
        // a column put into a room by hand: beams through it, from wall to wall
        if !self.o.given.is_empty() {
            for p in here.iter().filter(|p| !lines.iter().any(|l| on(l, **p))).copied().collect::<Vec<_>>() {
                let through: Vec<Line> = [Point::new(1.0, 0.0), Point::new(0.0, 1.0)]
                    .into_iter()
                    .filter_map(|d| {
                        let (s, _) = next_beam(&lines, p, d, 12.0)?;
                        let (t, _) = next_beam(&lines, p, d.scale(-1.0), 12.0)?;
                        Some(Line { a: p.sub(d.scale(t)), b: p.add(d.scale(s)), main: false })
                    })
                    .collect();
                through.into_iter().for_each(|l| add(&mut lines, l));
            }
        }
        settle(&mut lines, &held);

        // wide slabs get a beam, under a partition when there is one
        if k > 0 {
            for _ in 0..30 {
                let (_, _, pieces, pts) = cut(&lines, &[]);
                let mut extra = None;
                for (poly, _) in faces(&pts, &pieces) {
                    if !matches!(self.usage(k, &poly).0, PanelUse::Floor | PanelUse::Roof) {
                        continue;
                    }
                    let (lo, hi) = bounds(&poly);
                    let (w, h) = (hi.x - lo.x, hi.y - lo.y);
                    if w.min(h) <= self.o.max_slab {
                        continue;
                    }
                    // cut the longer side so the new panels are closest to square
                    let cut_x = w >= h;
                    let (from, to) = if cut_x { (lo.x, hi.x) } else { (lo.y, hi.y) };
                    let mid = (from + to) / 2.0;
                    let mut at: Vec<(f64, f64)> = light
                        .iter()
                        .filter(|l| (dir(l).x.abs() < 0.5) == cut_x)
                        .map(|l| if cut_x { l.a.x } else { l.a.y })
                        .map(|v| (v, 0.0))
                        .chain(here.iter().filter(|p| point_in_polygon(**p, &poly) || dist_edge(**p, &poly) < TOUCH).map(|p| (if cut_x { p.x } else { p.y }, 0.4)))
                        .chain([(mid, 1.2)])
                        .filter(|(v, _)| *v > from + 0.25 * (to - from) && *v < to - 0.25 * (to - from))
                        .map(|(v, cost)| (v, cost + (v - mid).abs()))
                        .collect();
                    at.sort_by(|a, b| a.1.total_cmp(&b.1));
                    if let Some((v, _)) = at.first() {
                        let c = centroid(&poly);
                        let (p, d) = if cut_x { (Point::new(*v, c.y), Point::new(0.0, 1.0)) } else { (Point::new(c.x, *v), Point::new(1.0, 0.0)) };
                        if let (Some((s, _)), Some((t, _))) = (next_beam(&lines, p, d, 20.0), next_beam(&lines, p, d.scale(-1.0), 20.0)) {
                            extra = Some(Line { a: p.sub(d.scale(t)), b: p.add(d.scale(s)), main: false });
                            break;
                        }
                    }
                }
                let Some(l) = extra else { break };
                add(&mut lines, l);
            }
        }
        lines
    }

    /// What a closed shape between beams is.
    fn usage(&self, k: usize, poly: &[Point]) -> (PanelUse, Vec<(RoomKind, f64)>) {
        let (up, down) = self.around(k);
        let cells = raster(poly, 0.2);
        let share = |plan: Option<&FloorPlan>| -> Vec<(RoomKind, f64)> {
            let mut out: Vec<(RoomKind, f64)> = Vec::new();
            let Some(plan) = plan else { return out };
            for c in &cells {
                if let Some(r) = room_at(plan, *c) {
                    match out.iter_mut().find(|(k, _)| *k == r.kind) {
                        Some(o) => o.1 += 1.0 / cells.len() as f64,
                        None => out.push((r.kind, 1.0 / cells.len() as f64)),
                    }
                }
            }
            out.sort_by(|a, b| b.1.total_cmp(&a.1));
            out
        };
        let sum = |v: &[(RoomKind, f64)], f: &dyn Fn(RoomKind) -> bool| v.iter().filter(|(k, _)| f(*k)).map(|(_, s)| s).sum::<f64>();
        let (above, below) = (share(up), share(down));
        if up.is_none_or(|p| p.rooms.is_empty()) && down.is_none_or(|p| p.rooms.is_empty()) {
            return (if up.is_some() { PanelUse::Floor } else { PanelUse::Roof }, vec![]);
        }
        let shaft = |k: RoomKind| matches!(k, RoomKind::Lift | RoomKind::Duct);
        if up.is_some() {
            if sum(&above, &|k| k == RoomKind::Staircase) > 0.5 && sum(&below, &|k| k == RoomKind::Staircase) > 0.3 {
                return (PanelUse::Stair, above);
            }
            if sum(&above, &shaft) > 0.5 {
                return (PanelUse::Open, above);
            }
            if sum(&above, &|k| !shaft(k)) > 0.4 {
                return (PanelUse::Floor, above);
            }
        }
        if sum(&below, &|k| !shaft(k) && !matches!(k, RoomKind::Terrace | RoomKind::Balcony)) > 0.4 {
            return (PanelUse::Roof, below);
        }
        if up.is_none() && sum(&below, &|k| k == RoomKind::Lift) > 0.5 {
            return (PanelUse::Roof, below);
        }
        (PanelUse::Open, below)
    }

    fn level(&mut self, k: usize, stacks: &[Stack]) -> Level {
        let lines = self.beams(k, stacks);
        let here: Vec<(usize, Point)> = stacks.iter().enumerate().filter(|(_, s)| s.top >= k.max(1)).map(|(i, s)| (i, s.at)).collect();
        let (lines, _, pieces, joints) = cut(&lines, &here.iter().map(|h| h.1).collect::<Vec<_>>());
        let column = joints.iter().map(|p| here.iter().find(|(_, q)| q.dist(*p) < TOUCH).map(|h| h.0)).collect();
        let mut lv = Level { joints, column, lines, pieces, ..Default::default() };
        if k == 0 {
            return lv;
        }
        for (polygon, edge) in faces(&lv.joints, &lv.pieces) {
            let (usage, rooms) = self.usage(k, &polygon);
            lv.panels.push(Panel { polygon, pieces: edge, usage, rooms });
        }
        // floor of the storey above that no panel covers hangs from its beam
        if let Some(plan) = self.around(k).0 {
            for r in plan.rooms.iter().filter(|r| !matches!(r.kind, RoomKind::Duct | RoomKind::Lift | RoomKind::Staircase)) {
                let cells: Vec<Point> = raster(&r.polygon, 0.15).into_iter().filter(|c| !lv.panels.iter().any(|p| point_in_polygon(*c, &p.polygon))).collect();
                if (cells.len() as f64) * 0.0225 < 0.35 {
                    continue;
                }
                let (lo, hi) = cells.iter().fold((cells[0], cells[0]), |(l, h), c| (Point::new(l.x.min(c.x), l.y.min(c.y)), Point::new(h.x.max(c.x), h.y.max(c.y))));
                let (lo, hi) = (Point::new(lo.x - 0.075, lo.y - 0.075), Point::new(hi.x + 0.075, hi.y + 0.075));
                // the side with most beam along it is the root
                let sides = [
                    (Line { a: lo, b: Point::new(hi.x, lo.y), main: false }, hi.y - lo.y),
                    (Line { a: Point::new(lo.x, hi.y), b: hi, main: false }, hi.y - lo.y),
                    (Line { a: lo, b: Point::new(lo.x, hi.y), main: false }, hi.x - lo.x),
                    (Line { a: Point::new(hi.x, lo.y), b: hi, main: false }, hi.x - lo.x),
                ];
                let mut best: Option<(f64, f64, f64, Vec<usize>)> = None;
                for (s, reach) in &sides {
                    let mut got = Vec::new();
                    let (mut held, mut off) = (0.0, 0.0f64);
                    for (pi, p) in lv.pieces.iter().enumerate() {
                        let (a, b) = (lv.joints[p.i], lv.joints[p.j]);
                        if dir(s).cross(b.sub(a).unit()).abs() > 0.05 {
                            continue;
                        }
                        let away = dir(s).cross(a.sub(s.a)).abs();
                        let (t, u) = (a.sub(s.a).dot(dir(s)), b.sub(s.a).dot(dir(s)));
                        let over = t.max(u).min(s.a.dist(s.b)) - t.min(u).max(0.0);
                        if away < 0.45 && over > 0.2 {
                            held += over;
                            off = off.max(away);
                            got.push(pi);
                        }
                    }
                    let share = held / s.a.dist(s.b);
                    if share > 0.5 && best.as_ref().is_none_or(|b| reach + off < b.0) {
                        best = Some((reach + off, s.a.dist(s.b), share, got));
                    }
                }
                match best {
                    Some((reach, length, _, pieces)) => {
                        let polygon = vec![lo, Point::new(hi.x, lo.y), hi, Point::new(lo.x, hi.y)];
                        let has_back_span = pieces.iter().all(|p| lv.panels.iter().any(|q| q.pieces.contains(p) && matches!(q.usage, PanelUse::Floor | PanelUse::Roof)));
                        lv.ledges.push(Ledge { polygon, reach, length, pieces, kind: r.kind, has_back_span });
                    }
                    None => self.notes.push((true, format!("{}: part of {} on {} has no beam around it. Draw its outer walls on the plan, or design this part by hand.", floor_name(k), r.name, plan.name))),
                }
            }
        }
        lv
    }
}

pub fn floor_name(k: usize) -> String {
    match k {
        0 => "Plinth".into(),
        k => format!("Floor {k}"),
    }
}

fn dist_edge(p: Point, poly: &[Point]) -> f64 {
    geometry::primitives::dist_to_polygon_boundary(p, poly)
}

pub fn bounds(poly: &[Point]) -> (Point, Point) {
    poly.iter().fold((poly[0], poly[0]), |(l, h), c| (Point::new(l.x.min(c.x), l.y.min(c.y)), Point::new(h.x.max(c.x), h.y.max(c.y))))
}

pub fn room_at(plan: &FloorPlan, p: Point) -> Option<&Room> {
    plan.rooms.iter().find(|r| r.polygon.len() > 2 && point_in_polygon(p, &r.polygon)).or_else(|| {
        // on a wall between rooms: the nearest room
        plan.rooms.iter().filter(|r| r.polygon.len() > 2).map(|r| (dist_edge(p, &r.polygon), r)).filter(|(d, _)| *d < 0.2).min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1)
    })
}

/// Points on a square grid inside a shape.
pub fn raster(poly: &[Point], step: f64) -> Vec<Point> {
    let (lo, hi) = bounds(poly);
    let nx = ((hi.x - lo.x) / step).ceil().max(1.0) as usize;
    let ny = ((hi.y - lo.y) / step).ceil().max(1.0) as usize;
    let mut out = Vec::new();
    for j in 0..ny {
        for i in 0..nx {
            let p = Point::new(lo.x + (hi.x - lo.x) * (i as f64 + 0.5) / nx as f64, lo.y + (hi.y - lo.y) * (j as f64 + 0.5) / ny as f64);
            if point_in_polygon(p, poly) {
                out.push(p);
            }
        }
    }
    if out.is_empty() {
        out.push(centroid(poly));
    }
    out
}

type Cut = (Vec<Line>, usize, Vec<Piece>, Vec<Point>);

/// Cut the lines where they meet each other and the columns.
fn cut(lines: &[Line], columns: &[Point]) -> Cut {
    let mut joints: Vec<Point> = Vec::new();
    let mut add = |p: Point| -> usize {
        if let Some(i) = joints.iter().position(|q| q.dist(p) < TOUCH) {
            return i;
        }
        joints.push(p);
        joints.len() - 1
    };
    for c in columns {
        add(*c);
    }
    let mut pieces = Vec::new();
    for (li, l) in lines.iter().enumerate() {
        let mut at: Vec<(f64, usize)> = vec![(0.0, add(l.a)), (l.a.dist(l.b), add(l.b))];
        for (k, o) in lines.iter().enumerate() {
            if k != li
                && let Some(p) = crossing(l, o)
            {
                at.push((along(l, p), add(p)));
            }
        }
        for c in columns {
            if on(l, *c) {
                at.push((along(l, *c), add(*c)));
            }
        }
        at.sort_by(|a, b| a.0.total_cmp(&b.0));
        at.dedup_by_key(|a| a.1);
        for w in at.windows(2) {
            if w[0].1 != w[1].1 {
                pieces.push(Piece { i: w[0].1, j: w[1].1, line: li });
            }
        }
    }
    (lines.to_vec(), 0, pieces, joints)
}

/// Closed shapes between the beams, by walking around each of them.
fn faces(joints: &[Point], pieces: &[Piece]) -> Vec<(Vec<Point>, Vec<usize>)> {
    // half edges leaving each joint, by angle
    let mut out_of: Vec<Vec<(f64, usize, usize)>> = vec![vec![]; joints.len()];
    for (k, p) in pieces.iter().enumerate() {
        for (from, to) in [(p.i, p.j), (p.j, p.i)] {
            let d = joints[to].sub(joints[from]);
            out_of[from].push((d.y.atan2(d.x), to, k));
        }
    }
    out_of.iter_mut().for_each(|v| v.sort_by(|a, b| a.0.total_cmp(&b.0)));
    let mut seen = std::collections::HashSet::new();
    let mut found = Vec::new();
    for (k, p) in pieces.iter().enumerate() {
        for start in [(p.i, p.j), (p.j, p.i)] {
            if seen.contains(&(start.0, k)) {
                continue;
            }
            let (mut from, mut to, mut piece) = (start.0, start.1, k);
            let (mut poly, mut edge) = (Vec::new(), Vec::new());
            for _ in 0..4 * pieces.len() + 4 {
                if !seen.insert((from, piece)) {
                    break;
                }
                poly.push(joints[from]);
                edge.push(piece);
                // next edge clockwise from the one we came along: keeps the face on the left
                let v = &out_of[to];
                let back = v.iter().position(|e| e.2 == piece && e.1 == from).unwrap_or(0);
                let n = v[(back + v.len() - 1) % v.len()];
                (from, to, piece) = (to, n.1, n.2);
            }
            if geometry::primitives::signed_area(&poly) > 0.25 {
                // a beam that sticks into the panel is walked twice: not part of its edge
                let edge: Vec<usize> = edge.iter().copied().filter(|e| edge.iter().filter(|x| *x == e).count() == 1).collect();
                found.push((poly, edge));
            }
        }
    }
    found
}

/// Work out the whole layout. `plans`: one entry per storey, lowest first.
pub fn layout(plans: Vec<&FloorPlan>, o: Options) -> Layout {
    let n = plans.len();
    let mut w = Work { grid: Grid::new(&plans), plans, o, notes: vec![] };
    let stacks = w.columns();
    let levels = (0..=n).map(|k| w.level(k, &stacks)).collect();
    let clashes = stacks.iter().enumerate().flat_map(|(i, s)| w.clashes(i, s.at, s.top)).collect();
    Layout { stacks, levels, clashes, notes: w.notes }
}

pub fn panel_area(p: &Panel) -> f64 {
    area(&p.polygon)
}
