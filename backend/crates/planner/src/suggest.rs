//! From a brief to a few good, different plans, or to words that say what
//! does not fit and what would.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use geometry::{FloorPlan, RoomKind, analyze};
use geometry::analysis::polygon_area;
use serde::{Deserialize, Serialize};

use crate::brief::{Brief, Parking, Wish, WishRoom};
use crate::build::{self, House};
use crate::check::{Check, VastuPoint, check, counted, vastu_points};
use crate::engine::{Floor, Form, MAX_ROOMS, R, Rng, STEP, Tree, Verdict};
use crate::program::{K, Program, Spec, Way, comfortable_most, dining_ways, fill, grow, least_area, most_area, program, usual_area};
use crate::rules::{Setbacks, Usual, usual};
use crate::vastu::{self, Dir, dir_of};

/// How long one request may think.
const LIMIT: Duration = Duration::from_millis(9_000);
const SHOW: usize = 6;
/// Ground floors that get upper floors.
const KEEP: usize = 150;

const NEW_LAYOUTS: &str = "The change did not fit into this layout, so here are new ones with it.";

/// A finished option, as data to come back to for changes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    way: Way,
    w: i32,
    h: i32,
    x: f64,
    y: f64,
    entry: usize,
    floors: Vec<Form>,
    /// What had been wished, and how large those rooms became (m², the mean
    /// of rooms of a kind): "bigger" means bigger than this.
    #[serde(default)]
    wishes: Vec<Wish>,
    #[serde(default)]
    areas: Vec<(WishRoom, f32)>,
    /// Set when the plot was too small for the wishes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    basis: Option<Box<Basis>>,
}

/// What was asked and what the plan was really made for. A later change starts
/// from the plan on the screen, not from the wishes that did not fit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Basis {
    asked: Brief,
    used: Brief,
    left_out: String,
}

impl Saved {
    /// `b` with everything the client did not change now as in the plan shown.
    fn carry(&self, b: &Brief) -> Brief {
        let Some(k) = &self.basis else { return b.clone() };
        let json = |b: &Brief| serde_json::to_value(b).unwrap_or_default();
        let (mut now, asked, used) = (json(b), json(&k.asked), json(&k.used));
        if let Some(o) = now.as_object_mut() {
            for (key, v) in o.iter_mut() {
                if key != "wishes" && *v == asked[key] {
                    *v = used[key].clone();
                }
            }
        }
        serde_json::from_value(now).unwrap_or_else(|_| b.clone())
    }

    /// Rooms that should have become bigger or smaller than in this plan and
    /// did not, in words.
    fn not_done(&self, b: &Brief, c: &Choice) -> Vec<String> {
        let mut out = Vec::new();
        for (room, was) in &self.areas {
            let step = step(b, self, *room);
            let Some((_, now)) = c.saved.areas.iter().find(|a| a.0 == *room) else { continue };
            if step == 0 || (step > 0 && *now > was * 1.02) || (step < 0 && *now < was * 0.98) {
                continue;
            }
            let name = serde_json::to_value(room).ok().and_then(|v| v.as_str().map(|s| s.replace('_', " "))).unwrap_or_default();
            let (many, how) = (name.ends_with('s') && *room != WishRoom::Stairs, if step > 0 { "bigger" } else { "smaller" });
            out.push(format!(
                "The {name} could not get {how} on this plot: {}{} sq ft here, {} sq ft in the plan before.",
                if many { "about " } else { "" }, sqft(*now as f64), sqft(*was as f64)
            ));
        }
        out
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Choice {
    pub id: String,
    /// "Best vastu", "Biggest living room"…
    pub label: String,
    pub labels: Vec<String>,
    pub plans: Vec<FloorPlan>,
    pub house: House,
    /// All floors together without open terraces, m².
    pub built_up: f64,
    /// Share of the plot under the house, %.
    pub cover: u32,
    /// Counted floor area ÷ plot area.
    pub far: f64,
    pub checks: Vec<Check>,
    pub notes: Vec<String>,
    pub vastu: Vec<VastuPoint>,
    pub vastu_score: u32,
    pub saved: Saved,
    #[serde(skip)]
    cost: f32,
    /// Rooms that do not lie on the side asked for.
    #[serde(skip)]
    unmet: Vec<WishRoom>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Suggestion {
    pub choices: Vec<Choice>,
    /// The open spaces used.
    pub setbacks: Setbacks,
    /// The usual ones for the place, with their source.
    pub usual: Usual,
    /// Which way each side of the plot looks: front, right, back, left.
    pub sides: [Dir; 4],
    /// Ground the house may stand on, m².
    pub buildable: f64,
    /// What was assumed or could not be done, in words.
    pub advice: Vec<Advice>,
    pub tried: usize,
    /// What these plans had to leave out, in words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left_out: Option<String>,
    /// Changes of a room's size that the plot does not allow.
    pub not_done: Vec<String>,
    /// The smaller wishes, when these had to be used.
    #[serde(skip)]
    used: Option<Brief>,
}

/// Words for the client, and the change that would help.
#[derive(Debug, Clone, Serialize)]
pub struct Advice {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change: Option<serde_json::Value>,
}

struct Job {
    way: Way,
    prog: Program,
    house: House,
    w: i32,
    h: i32,
    light: [bool; 4],
    walk: [bool; 4],
    bias: f32,
}

fn snap(v: f64) -> f64 {
    ((v - build::OUTER_T) / STEP + 1e-6).floor() * STEP + build::OUTER_T
}

/// Everything tried for one brief.
fn jobs(b: &Brief, set: &Setbacks, compact: bool) -> (Vec<Job>, Option<Want>) {
    let bw = b.plot_width - set.left - set.right;
    let mut out = Vec::new();
    let mut short: Option<Want> = None;
    let grounds: Vec<u32> = if b.home_per_floor || b.floors == 1 {
        vec![b.bedrooms]
    } else {
        let least = u32::from(b.ground_bedroom);
        // the ground floor carries as many bedrooms as the floors above need
        (least..=b.bedrooms).filter(|g| *g <= least + 2 || b.bedrooms - g <= 2 * (b.floors - 1)).take(4).collect()
    };
    // bikes stand in front of the house only where it is too narrow to take them in
    let car = matches!(b.parking, Parking::Car | Parking::TwoCars) || (b.parking == Parking::Bikes && bw < NARROW);
    let yard_deep = yard_deep(b);
    let plot = b.plot_width * b.plot_depth;
    let (_, cover) = b.limits();
    let stairs_ways: &[bool] = if bw < NARROW && !b.lift && !b.home_per_floor && (b.floors > 1 || b.roof_stairs) { &[false, true] } else { &[false] };
    for open_dining in dining_ways(b) {
        for passage in [false, true] {
            for ground in &grounds {
                for (yard, straight) in [false, true].into_iter().flat_map(|y| stairs_ways.iter().map(move |s| (y, *s))) {
                    if yard && !car {
                        continue;
                    }
                    let way = Way { yard, open_dining, passage, ground: *ground, compact, straight };
                    let prog = program(b, way);
                    if prog.floors.iter().any(|f| f.len() >= MAX_ROOMS - 1) {
                        continue;
                    }
                    let front = if yard { set.front.max(yard_deep) } else { set.front };
                    let depth = b.plot_depth - front - set.back;
                    if depth < 4.0 || bw < 2.5 {
                        continue;
                    }
                    let least = prog.floors.iter().map(|f| least_area(f)).fold(0.0, f32::max) as f64;
                    let usual = prog.floors.iter().map(|f| usual_area(f)).fold(0.0, f32::max) as f64;
                    let most = prog.floors.iter().map(|f| most_area(f)).fold(0.0, f32::max) as f64;
                    let room = (bw * depth).min(cover.map_or(f64::MAX, |c| c / 100.0 * plot));
                    if least > room * 1.03 {
                        if short.as_ref().is_none_or(|s| least - room < s.least - s.room) {
                            short = Some(Want { least, room });
                        }
                        continue;
                    }
                    let room = room.max(least);
                    // the ground floor sets the size of the house: what the floors
                    // above do not need becomes an open terrace. The size asked for
                    // is tried too, as far as any floor can use it.
                    let cosy = comfortable_most(&prog.floors[0]) as f64;
                    let widest = prog.floors.iter().map(|f| comfortable_most(f)).fold(0.0, f32::max) as f64;
                    let wish = b.built_up.map(|a| (a / b.floors as f64).min(widest));
                    let mut areas: Vec<f64> = match wish {
                        // rooms that need more than was asked may take it: better than no plan
                        Some(a) if a < usual * 0.98 => vec![a.clamp(least, room), ((a + usual) / 2.0).clamp(least, room), usual.clamp(least, room)],
                        Some(a) => vec![a.min(cosy).clamp(least, room), a.clamp(least, room)],
                        // a narrow house needs its whole length to pass the stairs
                        None if bw < NARROW => vec![usual.clamp(least, room), (usual * 1.18).min(most).clamp(least, room), room.min(most).max(least)],
                        None => vec![usual.clamp(least, room), (usual * 1.18).min(most).clamp(least, room), (usual * 0.88).max(least * 1.06).min(room)],
                    };
                    // no more than the area rule allows: the largest house within it is tried
                    if let Some(most) = b.allowed() {
                        let fits = |a: f64| counts(b, &prog, a) <= most * 1.01;
                        if areas.iter().any(|a| !fits(*a)) {
                            let (mut lo, mut hi) = (0.0, room);
                            for _ in 0..20 {
                                let mid = (lo + hi) / 2.0;
                                if counts(b, &prog, mid) <= most * 0.99 { lo = mid } else { hi = mid }
                            }
                            areas.retain(|a| fits(*a));
                            if lo >= least * 0.98 {
                                areas.push(lo);
                            }
                        }
                    }
                    areas.sort_by(f64::total_cmp);
                    areas.dedup_by(|a, b| (*a - *b).abs() < 1.5);
                    for a in areas {
                        let mut shapes: Vec<(f64, f64)> = vec![(bw, a / bw), (a / depth, depth)];
                        let f = (a / room).sqrt();
                        shapes.push((bw * f, depth * f));
                        for r in [1.0, 1.3, 0.77, 1.6, 0.62] {
                            // as wide as r times its depth, as far as the ground allows
                            let w = (a * r).sqrt().min(bw).max(a / depth);
                            shapes.push((w, a / w));
                        }
                        // a long thin house only where the ground asks for it
                        let thin = |w: f64, d: f64| (w / d).max(d / w);
                        let best = shapes.iter().map(|s| thin(s.0, s.1)).fold(f64::MAX, f64::min);
                        shapes.retain(|s| thin(s.0, s.1) <= best.max(1.9));
                        let mut seen: Vec<(i32, i32)> = Vec::new();
                        for (w, d) in shapes {
                            let (w, d) = (snap(w.min(bw)), snap(d.min(depth)));
                            if w < 2.5 || d < 4.0 || w * d < least * 0.97 {
                                continue;
                            }
                            let key = ((w / 0.4) as i32, (d / 0.4) as i32);
                            if seen.contains(&key) {
                                continue;
                            }
                            seen.push(key);
                            out.push(job(b, set, way, prog.clone(), w, d, front));
                        }
                    }
                }
            }
        }
    }
    // the sizes nearest to the usual ones first
    out.sort_by(|a, b| a.bias.total_cmp(&b.bias));
    out.truncate(130);
    (out, short)
}

/// Inner width of plots that need a straight stair, m.
const NARROW: f64 = 5.6;

/// Open ground in front that takes the cars or bikes.
fn yard_deep(b: &Brief) -> f64 {
    match b.parking {
        Parking::TwoCars if b.plot_width < 6.6 => 99.0,
        Parking::Bikes => 2.15,
        _ => 5.3,
    }
}

/// About how much of a house with floors of `a` m² counts for the FAR.
fn counts(b: &Brief, p: &Program, a: f64) -> f64 {
    let stairs = b.stairs_free();
    p.floors.iter().enumerate().map(|(i, f)| {
        let parking: f32 = f.iter().filter(|s| s.k == K::Parking || (stairs && s.k == K::Core)).map(|s| s.target).sum();
        // what an upper floor does not need becomes an open terrace
        let used = if i > 0 { usual_area(f) as f64 * 1.18 } else { f64::MAX };
        a.min(used) - parking as f64
    }).sum()
}

struct Want {
    least: f64,
    room: f64,
}

/// Puts a house of the given size on the plot.
fn job(b: &Brief, set: &Setbacks, way: Way, mut prog: Program, w: f64, d: f64, front: f64) -> Job {
    let spare = (b.plot_width - set.left - set.right - w, b.plot_depth - front - set.back - d);
    let (mut x, mut y) = (set.left, front);
    // A little spare ground goes to one side, where it is of use; much of it is
    // shared, so that the house does not stand in a corner of a large plot.
    let part = |spare: f64, more: f64| if spare < 2.4 { more.round() * spare } else { more * spare };
    if b.vastu {
        // more open ground in the north and the east
        x += part(spare.0, if matches!(dir_of(b.facing, 3), Dir::N | Dir::E) { 0.62 } else { 0.38 });
        y += part(spare.1, if matches!(b.facing, Dir::N | Dir::E) { 0.62 } else { 0.38 });
    } else {
        x += part(spare.0, if set.right > set.left { 0.4 } else { 0.6 });
        y += part(spare.1, 0.45);
    }
    let house = House { x, y, width: w, depth: d };
    let open = [f64::MAX, b.plot_width - x - w, b.plot_depth - y - d, x];
    let area = (w * d) as f32;
    if b.built_up.is_some() {
        prog.floors.iter_mut().for_each(|f| grow(f, area));
    }
    for f in prog.floors.iter_mut().skip(1) {
        fill(f, b, area);
    }
    let g = |v: f64| ((v - build::OUTER_T) / STEP).round() as i32;
    // much bigger than needed or tight: later in the row
    let usual = prog.floors.iter().map(|f| usual_area(f)).fold(0.0, f32::max);
    let mut bias = ((area - usual) / usual).abs();
    if let Some(a) = b.built_up {
        // the wanted area counts more than anything else about the size
        bias += 9.0 * ((area * b.floors as f32 / a as f32 - 1.0).abs() - 0.015).max(0.0);
    }
    Job { way, prog, house, w: g(w), h: g(d), light: open.map(|v| v >= 0.595), walk: open.map(|v| v >= 0.75), bias }
}

struct Found {
    trees: Vec<(Tree, Vec<R>)>,
    entry: usize,
    cost: f32,
}

fn floor<'a>(b: &Brief, j: &'a Job, nth: usize, below: Option<(&'a [Spec], &'a [R], usize)>) -> Floor<'a> {
    Floor {
        specs: &j.prog.floors[nth],
        w: j.w,
        h: j.h,
        facing: b.facing,
        vastu: b.vastu && (nth == 0 || !b.home_per_floor),
        pull: 1.0,
        ground: nth == 0,
        home_per_floor: b.home_per_floor,
        light: j.light,
        walk: j.walk,
        lift: b.lift,
        straight: j.way.straight,
        up: nth + 1 < j.prog.floors.len() || b.roof_stairs,
        below,
    }
}

fn turns(n: usize) -> u32 {
    16_000 + 4_500 * n as u32
}

fn stairs(j: &Job, floor: usize, r: &[R]) -> Option<R> {
    j.prog.floors[floor].iter().position(|s| s.k == K::Core).map(|i| r[i])
}

fn solve(b: &Brief, j: &Job, rng: &mut Rng, old: Option<&Saved>, ground: Option<(Tree, Verdict)>, until: Instant) -> Option<Found> {
    let mut trees: Vec<(Tree, Vec<R>)> = Vec::new();
    let mut cost = 0.0;
    let mut entry = 0;
    for i in 0..j.prog.floors.len() {
        let specs = &j.prog.floors[i];
        let below = (i > 0).then(|| (j.prog.floors[i - 1].as_slice(), trees[i - 1].1.clone()));
        let f = floor(b, j, i, below.as_ref().map(|(s, r)| (*s, r.as_slice(), entry)));
        let mut best = ground.filter(|_| i == 0);
        let tries = if old.is_some() { 6 } else if i == 0 { 0 } else { 6 };
        for t in 0..tries {
            if Instant::now() > until {
                break;
            }
            let start = old.and_then(|o| o.floors.get(i)).filter(|_| t < 5).and_then(|form| {
                if i == 0 { Tree::from_form(form, specs, rng) } else { stairs(j, i - 1, &trees[i - 1].1).and_then(|c| Tree::stand_on(form, c, j.w, j.h, specs, rng)) }
            });
            let got = match start {
                Some(s) => {
                    let at = s.place(j.w, j.h);
                    let as_is = f.judge(&at[..specs.len()]);
                    let content = specs.iter().zip(&at).all(|(s, r)| on_side(s, r, j) && (s.k.wish_room().is_none_or(|w| b.wish(w).0 >= 0)));
                    if t == 0 && content && as_is.broken == 0 && old.is_some_and(|o| o.floors.get(i).is_some_and(|x| x.names().len() == specs.len())) && i > 0 {
                        // upstairs is still right: leave it
                        Some((s, as_is))
                    } else {
                        Some(f.improve(s, rng, turns(specs.len())))
                    }
                }
                None if i == 0 => Some(f.solve(rng, turns(specs.len()))), // the old form no longer fits
                None => f.above(rng, turns(specs.len())),
            };
            if let Some(g) = got
                && best.as_ref().is_none_or(|x| (g.1.broken, g.1.cost) < (x.1.broken, x.1.cost))
            {
                best = Some(g);
            }
            // good enough upstairs: spend the time elsewhere
            if old.is_none() && i > 0 && t >= 2 && best.as_ref().is_some_and(|x| x.1.broken == 0) {
                break;
            }
        }
        let (tree, v) = best?;
        if v.broken > 0 {
            return None;
        }
        cost += v.cost;
        if i == 0 {
            entry = v.entry;
        }
        trees.push((tree, tree.place(j.w, j.h)[..specs.len()].to_vec()));
    }
    Some(Found { trees, entry, cost })
}

/// Draws and checks. Nothing that fails leaves this function.
fn finish(b: &Brief, set: &Setbacks, j: &Job, f: &Found) -> Option<Choice> {
    let n = j.prog.floors.len();
    let mut plans = Vec::new();
    for i in 0..n {
        let below = (i > 0).then(|| (j.prog.floors[i - 1].as_slice(), f.trees[i - 1].1.as_slice(), f.entry));
        let fl = floor(b, j, i, below);
        let up = i + 1 < n || b.roof_stairs;
        plans.push(build::draw(&fl, &f.trees[i].1, f.entry, i, up, j.house, if j.way.yard { Parking::None } else { b.parking })?);
    }
    if b.site_works {
        build::site(&mut plans[0], b, j.house, j.way.yard);
    }
    let report = check(b, set, &plans);
    if !report.passed() {
        if std::env::var_os("PLANNER_TRACE").is_some() {
            eprintln!("dropped: {:?}", report.checks.iter().filter(|c| !c.ok).map(|c| &c.text).collect::<Vec<_>>());
        }
        return None;
    }
    let (vastu, vastu_score) = vastu_points(b, &plans);
    // an open terrace is not built-up area
    let terrace: f64 = plans.iter().flat_map(|p| &p.rooms).filter(|r| r.kind == RoomKind::Terrace).map(|r| r.area()).sum();
    let built_up = plans.iter().map(|p| analyze(p).outline_area).sum::<f64>() - terrace;
    let mut notes = report.notes;
    if !j.prog.added.is_empty() {
        notes.push(format!("A home of this size has room for more, so we added: {}. Take off some area if you do not want them.", j.prog.added.join(", ")));
    }
    if j.way.straight {
        notes.push("The stairs go up in one straight flight, 1 m wide, to save width on this narrow plot.".into());
    }
    let miss = b.built_up.map_or(0.0, |a| ((built_up / a - 1.0).abs() - 0.02).max(0.0)) as f32;
    let areas = areas(j, &plans);
    let unmet = unmet(j, f);
    let forms = f.trees.iter().zip(&j.prog.floors).map(|((t, _), s)| t.form(s)).collect();
    Some(Choice {
        id: String::new(),
        label: String::new(),
        labels: Vec::new(),
        house: j.house,
        built_up: (built_up * 10.0).round() / 10.0,
        cover: (j.house.width * j.house.depth / (b.plot_width * b.plot_depth) * 100.0).round() as u32,
        far: (counted(b, &plans) / (b.plot_width * b.plot_depth) * 100.0).round() / 100.0,
        checks: report.checks,
        notes,
        vastu,
        vastu_score,
        saved: Saved { way: j.way, w: j.w, h: j.h, x: j.house.x, y: j.house.y, entry: f.entry, floors: forms, wishes: b.wishes.clone(), areas, basis: None },
        cost: f.cost / n as f32 + 6.0 * j.bias.max(0.0) + 60.0 * unmet.len() as f32 + 260.0 * miss,
        unmet,
        plans,
    })
}

/// Whether a room lies on the outer wall the client asked for.
fn on_side(s: &Spec, r: &R, j: &Job) -> bool {
    s.side.is_none_or(|x| [r.y0 == 0, r.x1 == j.w, r.y1 == j.h, r.x0 == 0][x])
}

fn unmet(j: &Job, f: &Found) -> Vec<WishRoom> {
    let mut asked: Vec<(WishRoom, bool)> = Vec::new();
    for (specs, (_, rects)) in j.prog.floors.iter().zip(&f.trees) {
        for (s, r) in specs.iter().zip(rects) {
            let (Some(w), Some(_)) = (s.k.wish_room(), s.side) else { continue };
            let ok = on_side(s, r, j);
            match asked.iter_mut().find(|a| a.0 == w) {
                Some(a) => a.1 |= ok,
                None => asked.push((w, ok)),
            }
        }
    }
    asked.into_iter().filter(|a| !a.1).map(|a| a.0).collect()
}

fn areas(j: &Job, plans: &[FloorPlan]) -> Vec<(WishRoom, f32)> {
    let mut all: Vec<(WishRoom, f32, f32)> = Vec::new();
    for (specs, p) in j.prog.floors.iter().zip(plans) {
        for s in specs {
            let (Some(w), Some(r)) = (s.k.wish_room(), p.rooms.iter().find(|r| r.name == s.name)) else { continue };
            let a = polygon_area(&r.polygon) as f32;
            match all.iter_mut().find(|x| x.0 == w) {
                Some(x) => (x.1, x.2) = (x.1 + a, x.2 + 1.0),
                None => all.push((w, a, 1.0)),
            }
        }
    }
    all.into_iter().map(|(w, a, n)| (w, a / n)).collect()
}

/// New size wishes measured against the plan they were said about.
/// By how much the size of this room is to change from the plan `s`; 0 = as it is.
fn step(b: &Brief, s: &Saved, room: WishRoom) -> i8 {
    if matches!(room, WishRoom::Parking | WishRoom::Stairs) {
        return 0;
    }
    b.wish(room).0 - s.wishes.iter().rev().find(|w| w.room == room).map_or(0, |w| w.size)
}

fn from_here(prog: &mut Program, b: &Brief, s: &Saved) -> bool {
    let mut any = false;
    for (room, was) in &s.areas {
        let step = step(b, s, *room);
        if step == 0 || !was.is_finite() {
            continue;
        }
        any = true;
        for x in prog.floors.iter_mut().flatten().filter(|x| x.k.wish_room() == Some(*room)) {
            if step > 0 {
                let goal = was * (1.0 + 0.2 * step as f32);
                x.target = x.target.max(goal);
                x.min_a = x.min_a.max(was * 1.12);
                x.max_a = x.max_a.max(goal * 1.25);
            } else {
                x.max_a = x.max_a.min(was * 0.92).max(x.min_a * 1.05);
                x.target = x.target.min(was * 0.82).clamp(x.min_a, x.max_a);
            }
        }
    }
    any
}

fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get()).saturating_sub(4).clamp(2, 20)
}

/// Runs `work` for 0..n on all threads until the time is over.
fn each<T: Send>(n: usize, until: Instant, work: impl Fn(usize) -> Option<T> + Sync) -> (Vec<T>, usize) {
    let (next, out) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..threads() {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= n || Instant::now() > until {
                        break;
                    }
                    if let Some(x) = work(i) {
                        out.lock().unwrap_or_else(|e| e.into_inner()).push((i, x));
                    }
                }
            });
        }
    });
    let mut v = out.into_inner().unwrap_or_else(|e| e.into_inner());
    v.sort_by_key(|x| x.0);
    (v.into_iter().map(|x| x.1).collect(), next.into_inner().min(n))
}

/// Up to six different plans. `seed` gives others for the same brief; `from`
/// starts from an earlier option and stays close to it.
pub fn suggest(b: &Brief, seed: u64, from: Option<&Saved>) -> Result<Suggestion, String> {
    suggest_with(b, seed, from, 600)
}

/// `effort`: how many ground floors to try.
pub fn suggest_with(b: &Brief, seed: u64, from: Option<&Saved>, effort: usize) -> Result<Suggestion, String> {
    let shown = from.map_or_else(|| b.clone(), |s| s.carry(b));
    let mut out = make(&shown, seed, from, effort)?;
    let mut left_out = out.left_out.clone();
    if let Some(s) = from {
        // plans that do what was asked, when there are any
        if out.choices.iter().any(|c| s.not_done(b, c).is_empty()) {
            out.choices.retain(|c| s.not_done(b, c).is_empty());
        } else if let Some(c) = out.choices.first() {
            out.not_done = s.not_done(b, c);
            for a in out.advice.iter_mut().filter(|a| a.text == NEW_LAYOUTS) {
                a.text = "The change did not fit into this layout, so here are the nearest new ones.".into();
            }
        }
        if left_out.is_none() && shown != *b && let Some(k) = &s.basis {
            out.advice.push(Advice { text: format!("As in the plan before: {}.", k.left_out), change: None });
            left_out = Some(k.left_out.clone());
        }
    }
    out.left_out = left_out.clone();
    if let Some(left_out) = left_out {
        let basis = Basis { asked: b.clone(), used: out.used.take().unwrap_or(shown), left_out };
        for c in &mut out.choices {
            c.saved.basis = Some(Box::new(basis.clone()));
        }
    }
    Ok(out)
}

fn make(b: &Brief, seed: u64, from: Option<&Saved>, effort: usize) -> Result<Suggestion, String> {
    if let Some(p) = b.problem() {
        return Err(p);
    }
    // more than the rules allow is not planned: say so and stay within them
    let mut lawful = b.clone();
    let mut over = None;
    if let (Some(a), Some(most)) = (b.built_up, b.allowed()) {
        // covered parking comes on top, in some places the stairs too
        let parking = if b.home_per_floor || b.floors > 1 { match b.parking { Parking::Car => 14.5, Parking::TwoCars => 27.0, Parking::Bikes => 5.0, Parking::None => 0.0 } } else { 0.0 };
        let stairs = if b.floors > 1 && b.stairs_free() { if b.lift { 15.5 } else { 8.0 } } else { 0.0 };
        let most = most + parking + stairs * b.floors as f64;
        if a > most * 1.01 {
            lawful.built_up = Some(most * 0.98);
            over = Some(Advice {
                text: format!("The rules here allow about {} sq ft on this plot (FAR {:.2}), so the plans are made for that instead of {} sq ft.", sqft(most), b.limits().0.unwrap_or_default(), sqft(a)),
                change: None,
            });
        }
    }
    let b = &lawful;
    let known = usual(&b.state_code, &b.city, b.plot_width, b.plot_depth, b.floors, b.facing, b.road_width);
    let set = b.setbacks.unwrap_or(known.setbacks);
    let buildable = (b.plot_width - set.left - set.right).max(0.0) * (b.plot_depth - set.front - set.back).max(0.0);
    let mut out = Suggestion {
        choices: Vec::new(),
        setbacks: set,
        usual: known,
        sides: [0, 1, 2, 3].map(|s| dir_of(b.facing, s)),
        buildable,
        advice: over.into_iter().collect(),
        tried: 0,
        left_out: None,
        not_done: Vec::new(),
        used: None,
    };
    // Tests run side by side, and a search uses every core until its time is up:
    // one after the other, or they starve each other and fail by chance.
    #[cfg(test)]
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    #[cfg(test)]
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let until = Instant::now() + LIMIT;
    if let Some(s) = from {
        revise(b, &set, s, seed, until, &mut out);
        if out.choices.iter().any(|c| s.not_done(b, c).is_empty()) {
            return Ok(out);
        }
        // the size asked for, in any other layout
        let until = Instant::now() + LIMIT;
        for compact in [false, true] {
            let mut list = jobs(b, &set, compact).0;
            let sized = list.iter_mut().fold(false, |any, j| from_here(&mut j.prog, b, s) || any);
            if !sized {
                break;
            }
            let mut found = search(b, &set, &list, seed, effort / 2, until, &mut out.tried);
            found.retain(|c| s.not_done(b, c).is_empty());
            if !found.is_empty() {
                found.sort_by(|a, b| a.cost.total_cmp(&b.cost));
                out.choices = different(found);
                label(b, &mut out.choices);
                out.advice.push(Advice { text: NEW_LAYOUTS.into(), change: None });
                out.advice.extend(remarks(b, &set, &out.choices));
                return Ok(out);
            }
        }
        if !out.choices.is_empty() {
            return Ok(out);
        }
        out.advice.push(Advice { text: NEW_LAYOUTS.into(), change: None });
    }
    let mut tight = false;
    // a change that did not fit has used up its time: new layouts get their own
    let until = if from.is_some() { Instant::now() + LIMIT } else { until };
    let mut found = both(b, &set, seed, effort, until, &mut out.tried, &mut tight);
    // a slow computer gets through fewer layouts: look on while there is no plan
    // of the wanted size yet
    let off = |c: &Choice| b.built_up.is_some_and(|a| (c.built_up / a - 1.0).abs() > 0.03);
    let mut end = until;
    for more in 1..=3u64 {
        if tight || Instant::now() < end || !found.iter().all(off) {
            break;
        }
        end = Instant::now() + LIMIT * 2 / 3;
        found.extend(both(b, &set, seed ^ (0x5bd1_e995 * more), effort, end, &mut out.tried, &mut tight));
        found.sort_by(|a, b| a.cost.total_cmp(&b.cost));
    }
    let mut used = b.clone();
    if found.is_empty() {
        // a very large home first gets a little smaller, with every room kept
        if let Some(a) = b.built_up {
            for part in [0.88, 0.76, 0.64] {
                let less = Brief { built_up: Some(a * part), ..b.clone() };
                let ground = a * part / b.floors as f64;
                if ground < program(&less, Way { yard: false, open_dining: true, passage: true, ground: b.bedrooms.min(1), compact: false, straight: false }).floors.iter().map(|f| usual_area(f) as f64).fold(0.0, f64::max) {
                    break;
                }
                let until = Instant::now() + LIMIT * 2 / 3;
                found = both(&less, &set, seed, effort, until, &mut out.tried, &mut tight);
                if !found.is_empty() {
                    break;
                }
            }
        }
    }
    if found.is_empty() {
        // leave out what is easiest to miss, and say so
        let until = until.max(Instant::now() + LIMIT / 3);
        for (less, words) in easier(b) {
            if Instant::now() > until {
                break;
            }
            found = both(&less, &set, seed, effort, until + LIMIT / 3, &mut out.tried, &mut tight);
            if !found.is_empty() {
                out.advice.push(Advice { text: format!("Everything together does not fit on this plot. These plans are {words}."), change: None });
                out.left_out = Some(words.into());
                used = less;
                break;
            }
        }
    }
    if found.is_empty() {
        // the nearest home that does fit, instead of none: worth a longer wait
        let until = Instant::now() + LIMIT * 2;
        for (less, words) in nearest(b) {
            if Instant::now() > until {
                break;
            }
            found = both(&less, &set, seed, effort.min(400), until, &mut out.tried, &mut tight);
            if !found.is_empty() {
                out.advice.push(Advice { text: format!("Your wishes need more room than this plot has. These plans are the nearest that work: {words}."), change: None });
                if less.bedrooms < b.bedrooms && b.floors < 4 && !b.home_per_floor {
                    let more = Brief { bedrooms: b.bedrooms, bathrooms: b.bathrooms, floors: b.floors + 1, built_up: None, ..less.clone() };
                    let until = Instant::now() + LIMIT / 3;
                    if !both(&more, &set, seed, 200, until, &mut out.tried, &mut false).is_empty() {
                        out.advice.push(Advice {
                            text: format!("Build {} floors to keep all {} bedrooms", more.floors, b.bedrooms),
                            change: Some(serde_json::json!({ "floors": more.floors, "parking": more.parking, "ground_bedroom": false })),
                        });
                    }
                }
                out.left_out = Some(words);
                used = less;
                break;
            }
        }
    }
    if found.is_empty() {
        let (_, short) = jobs(b, &set, false);
        out.advice = no_fit(b, &set, short, seed, &mut out.tried);
        return Ok(out);
    }
    if out.left_out.is_some() {
        out.used = Some(used.clone());
    }
    let b = &used;
    found.sort_by(|a, b| a.cost.total_cmp(&b.cost));
    out.choices = different(found);
    label(b, &mut out.choices);
    if tight {
        out.advice.push(Advice { text: "Your wishes fill this plot, so some rooms are smaller than usual. They still follow the National Building Code.".into(), change: None });
    }
    out.advice.extend(remarks(b, &set, &out.choices));
    Ok(out)
}

/// The usual room sizes, and on a tight plot smaller ones too. A short look
/// first, so that wishes that cannot fit do not take the whole time.
fn both(b: &Brief, set: &Setbacks, seed: u64, effort: usize, until: Instant, tried: &mut usize, tight: &mut bool) -> Vec<Choice> {
    let mut found = Vec::new();
    *tight = false;
    for compact in [false, true] {
        let (list, _) = jobs(b, set, compact);
        let seed = seed ^ if compact { 0x5bd1 } else { 0 };
        let first = search(b, set, &list, seed, effort / 3, until, tried);
        if !first.is_empty() {
            *tight = compact && found.is_empty();
            found.extend(first);
            found.extend(search(b, set, &list, seed ^ 0xa001, effort - effort / 3, until, tried));
        }
        if found.len() >= 4 {
            break;
        }
    }
    found
}

/// Smaller wishes, the least painful first.
fn easier(b: &Brief) -> Vec<(Brief, &'static str)> {
    let mut v: Vec<(Brief, &str)> = Vec::new();
    let mut now = b.clone();
    if now.utility || now.store {
        now = Brief { utility: false, store: false, ..now };
        v.push((now.clone(), if b.store && b.utility { "without the utility and the store" } else if b.store { "without the store" } else { "without the utility" }));
    }
    if now.study || now.family || now.sitout {
        now = Brief { study: false, family: false, sitout: false, ..now };
        v.push((now.clone(), "without the extra rooms (utility, store, study, lounge, sit-out)"));
    }
    if now.ground_bedroom && now.floors > 1 && !now.home_per_floor {
        now.ground_bedroom = false;
        v.push((now.clone(), "with all bedrooms upstairs and without the extra rooms"));
    }
    if now.pooja {
        now.pooja = false;
        v.push((now.clone(), "without a separate pooja room, utility and store"));
    }
    if now.balconies > 0 && now.floors > 1 {
        now.balconies = 0;
        v.push((now.clone(), "without a balcony and the small extra rooms"));
    }
    if matches!(now.parking, Parking::Car | Parking::TwoCars) {
        now.parking = Parking::Bikes;
        v.push((now.clone(), "with parking for bikes instead of a car, and without the small extra rooms"));
    }
    if now.parking == Parking::Bikes {
        now.parking = Parking::None;
        v.push((now.clone(), "without parking inside the house and without the small extra rooms"));
    }
    v
}

/// Smaller homes for a plot that cannot carry the wishes even without the
/// extras: first fewer bathrooms, then fewer bedrooms.
fn nearest(b: &Brief) -> Vec<(Brief, String)> {
    let mut least = easier(b).pop().map_or_else(|| b.clone(), |e| e.0);
    least.built_up = None;
    if b.floors == 1 && !b.lift {
        // on one floor the way to the roof can be a ladder or a stair outside
        least.roof_stairs = false;
    }
    let mut out = Vec::new();
    if least.roof_stairs != b.roof_stairs {
        out.push((least.clone(), "all bedrooms, but no stairs to the roof inside the house and no extra rooms".to_string()));
    }
    let s = |n: u32| if n == 1 { "" } else { "s" };
    for beds in (1..=b.bedrooms).rev() {
        for baths in [b.bathrooms.min(beds + u32::from(b.floors > 1)), 1] {
            if baths > b.bathrooms || out.iter().any(|(x, _): &(Brief, String)| x.bedrooms == beds && x.bathrooms == baths) || (beds == b.bedrooms && baths == b.bathrooms) {
                continue;
            }
            // the usual count of bathrooms first; one only for the smallest homes
            if baths == 1 && beds > 2 {
                continue;
            }
            // every floor needs something to be there for
            let floors = if b.home_per_floor { b.floors } else { b.floors.min(beds + 1) };
            let lower = if floors < b.floors { format!("{floors} floor{}, ", s(floors)) } else { String::new() };
            out.push((Brief { bedrooms: beds, bathrooms: baths, floors, ..least.clone() }, format!("{lower}{beds} bedroom{}, {baths} bathroom{} and no extra rooms", s(beds), s(baths))));
        }
    }
    out
}

fn search(b: &Brief, set: &Setbacks, list: &[Job], seed: u64, effort: usize, until: Instant, tried: &mut usize) -> Vec<Choice> {
    let Some(most) = list.iter().map(|j| j.prog.floors[0].len()).max() else { return Vec::new() };
    // the ground floors first; only the better ones get their upper floors
    let effort = (effort as f32 * (11.0 / most.max(8) as f32).powf(1.6)) as usize;
    // a narrow house has few rooms and few ways to place them: they are quick to try
    let least = if list[0].house.width < NARROW { 14 } else { 2 };
    let rounds = effort.div_ceil(list.len()).clamp(least, 160);
    let rng = |i: usize| Rng::new(seed.wrapping_mul(1_000_003).wrapping_add(i as u64 + 1));
    let (mut grounds, n) = each(list.len() * rounds, (Instant::now() + LIMIT / 2).min(until), |i| {
        let j = &list[i % list.len()];
        let specs = &j.prog.floors[0];
        let mut f = floor(b, j, 0, None);
        let narrow = j.house.width < NARROW;
        if narrow && (i / list.len()) % 2 == 1 {
            f.pull = 0.3;
        }
        // rows first in a narrow house, now and then anything
        let (tree, mut v) = if narrow && (i / list.len()) % 4 != 3 { f.rows(&mut rng(i), turns(specs.len())) } else { f.solve(&mut rng(i), turns(specs.len())) };
        if f.pull < 1.0 {
            // compared with the others by the full weight
            f.pull = 1.0;
            v = f.judge(&tree.place(j.w, j.h)[..specs.len()]);
        }
        (v.broken == 0).then_some((i, tree, v, v.cost + 6.0 * j.bias))
    });
    if std::env::var_os("PLANNER_TRACE").is_some() && grounds.is_empty() {
        for (nth, f) in list[0].prog.floors.iter().enumerate() {
            eprintln!("floor {nth}: {}", f.iter().map(|s| format!("{} {:.0}", s.name, s.target)).collect::<Vec<_>>().join(", "));
        }
        let j = &list[0];
        let (tree, v) = floor(b, j, 0, None).solve(&mut rng(1), 4 * turns(j.prog.floors[0].len()));
        let at = tree.place(j.w, j.h);
        eprintln!("house {:.1}x{:.1}, best broken {} cost {}: {}", j.house.width, j.house.depth, v.broken, v.cost, j.prog.floors[0].iter().zip(&at).map(|(s, r)| format!("{} {:.1}x{:.1}@{:.1},{:.1}", s.name, r.w() as f32 * 0.05, r.h() as f32 * 0.05, r.x0 as f32 * 0.05, r.y0 as f32 * 0.05)).collect::<Vec<_>>().join("; "));
    }
    *tried += n;
    grounds.sort_by(|a, b| a.3.total_cmp(&b.3));
    let (found, _) = each(grounds.len().min(KEEP), until, |g| {
        let (i, tree, v, _) = grounds[g];
        let j = &list[i % list.len()];
        solve(b, j, &mut rng(i + 7_000_000), None, Some((tree, v)), until).and_then(|f| finish(b, set, j, &f))
    });
    if std::env::var_os("PLANNER_TRACE").is_some() {
        eprintln!("jobs {} grounds {} found {}", list.len(), grounds.len(), found.len());
    }
    found
}

fn revise(b: &Brief, set: &Setbacks, s: &Saved, seed: u64, until: Instant, out: &mut Suggestion) {
    let ok = |v: f64| v.is_finite();
    if s.floors.len() != b.floors as usize || !ok(s.x) || !ok(s.y) || !(45..2000).contains(&s.w) || !(60..2000).contains(&s.h) {
        return;
    }
    let mut way = s.way;
    way.ground = way.ground.min(b.bedrooms);
    if b.home_per_floor || b.floors == 1 {
        way.ground = b.bedrooms;
    }
    way.yard &= b.parking != Parking::None;
    if !dining_ways(b).contains(&way.open_dining) {
        way.open_dining = !way.open_dining;
    }
    let mut prog = program(b, way);
    if prog.floors.iter().any(|f| f.len() >= MAX_ROOMS - 1) {
        return;
    }
    let front = if way.yard { set.front.max(yard_deep(b)) } else { set.front };
    let (bw, bd) = (b.plot_width - set.left - set.right, b.plot_depth - front - set.back);
    let (w0, d0) = (s.w as f64 * STEP + build::OUTER_T, s.h as f64 * STEP + build::OUTER_T);
    let scale = b.built_up.map_or(1.0, |a| (a / b.floors as f64 / (w0 * d0)).sqrt());
    let near = |prog: &Program| {
        let mut list = Vec::new();
        for f in [1.0, 1.05, 1.1] {
            let (w, d) = (snap((w0 * scale * f).min(bw)), snap((d0 * scale * f).min(bd)));
            if w >= 2.5 && d >= 4.0 {
                list.push(job(b, set, way, prog.clone(), w, d, front));
            }
            if b.built_up.is_some() {
                break;
            }
        }
        list
    };
    let plain = near(&prog);
    if plain.is_empty() {
        return;
    }
    let asked = from_here(&mut prog, b, s);
    let list = if asked { near(&prog) } else { plain };
    let (mut found, mut tried) = look_near(b, set, s, seed, &list, until);
    if found.is_empty() && asked {
        // not all of it is possible: as much as the plan allows
        let more = look_near(b, set, s, seed, &near(&program(b, way)), until);
        found = more.0;
        tried += more.1;
    }
    if !found.is_empty() && found.iter().all(|c| !c.unmet.is_empty()) {
        // the room cannot go there in this layout: look for others in which it can
        let more: Vec<Choice> = both(b, set, seed, 360, until, &mut tried, &mut false).into_iter().filter(|c| c.unmet.is_empty()).collect();
        if !more.is_empty() {
            out.advice.push(Advice { text: "The room could not move there in the plan you had, so the rooms around it are arranged anew.".into(), change: None });
            found = more;
        }
    }
    out.tried = tried;
    found.sort_by(|a, b| a.cost.total_cmp(&b.cost));
    out.choices = different(found);
    out.choices.truncate(3);
    label(b, &mut out.choices);
    if !out.choices.is_empty() {
        out.advice.extend(remarks(b, set, &out.choices));
    }
}

fn look_near(b: &Brief, set: &Setbacks, s: &Saved, seed: u64, list: &[Job], until: Instant) -> (Vec<Choice>, usize) {
    each(list.len() * 14, until, |i| {
        let j = &list[i % list.len()];
        let mut rng = Rng::new(seed.wrapping_mul(7_919).wrapping_add(i as u64 + 1));
        solve(b, j, &mut rng, Some(s), None, until).and_then(|f| finish(b, set, j, &f)).map(|mut c| {
            // staying close to the plan the client chose counts too
            c.cost += 4.0 * (i % list.len()) as f32;
            c
        })
    })
}

/// Where the main rooms lie, on a coarse grid: plans that agree look alike.
fn look(c: &Choice) -> Vec<(String, i32, i32)> {
    let mut v = Vec::new();
    for p in &c.plans {
        for r in &p.rooms {
            if matches!(r.kind, RoomKind::Living | RoomKind::Kitchen | RoomKind::Bedroom | RoomKind::Staircase | RoomKind::Dining | RoomKind::Parking) {
                let n = r.polygon.len() as f64;
                let x = r.polygon.iter().map(|q| q.x).sum::<f64>() / n - c.house.x;
                let y = r.polygon.iter().map(|q| q.y).sum::<f64>() / n - c.house.y;
                v.push((format!("{}{}", p.id, r.name), (x / c.house.width * 100.0) as i32, (y / c.house.depth * 100.0) as i32));
            }
        }
    }
    v
}

fn far(a: &[(String, i32, i32)], b: &[(String, i32, i32)]) -> f32 {
    let mut sum = 0.0;
    for x in a {
        sum += b.iter().find(|y| y.0 == x.0).map_or(60.0, |y| ((x.1 - y.1).abs() + (x.2 - y.2).abs()) as f32);
    }
    sum / a.len().max(1) as f32
}

/// The best one, then the best of those that differ from all chosen before.
fn different(all: Vec<Choice>) -> Vec<Choice> {
    let mut out: Vec<Choice> = Vec::new();
    let mut looks: Vec<Vec<(String, i32, i32)>> = Vec::new();
    let Some(top) = all.first().map(|c| c.cost) else { return out };
    for c in all {
        if out.len() >= SHOW || c.cost > top * 1.9 + 22.0 {
            break;
        }
        let l = look(&c);
        if looks.iter().all(|o| far(&l, o) >= 13.0) {
            looks.push(l);
            out.push(c);
        }
    }
    for (i, c) in out.iter_mut().enumerate() {
        c.id = format!("c{}", i + 1);
    }
    out
}

fn area_of(c: &Choice, f: impl Fn(RoomKind) -> bool) -> f64 {
    c.plans.iter().flat_map(|p| &p.rooms).filter(|r| f(r.kind)).map(|r| r.area()).sum()
}

fn label(b: &Brief, all: &mut [Choice]) {
    if all.is_empty() {
        return;
    }
    all[0].labels.push("Best match".into());
    if all.len() > 1 {
        let mut give = |name: &str, score: &dyn Fn(&Choice) -> f64| {
            let v: Vec<f64> = all.iter().map(score).collect();
            let best = v.iter().copied().fold(f64::MIN, f64::max);
            let second = v.iter().copied().filter(|x| *x < best - 1e-9).fold(f64::MIN, f64::max);
            // only a clear winner carries the label
            if v.iter().filter(|x| **x >= best - 1e-9).count() == 1 && best > second * 1.03 + 0.01 * f64::from(second == 0.0)
                && let Some(i) = v.iter().position(|x| *x == best)
            {
                all[i].labels.push(name.into());
            }
        };
        if b.vastu {
            give("Best vastu", &|c| c.vastu_score as f64);
        }
        give("Biggest living room", &|c| area_of(c, |k| matches!(k, RoomKind::Living)));
        give("Biggest bedrooms", &|c| area_of(c, |k| k == RoomKind::Bedroom));
        give("Smallest house, lowest cost", &|c| 1000.0 / c.built_up);
        give("Most garden", &|c| 100.0 - c.cover as f64);
    }
    for c in all.iter_mut() {
        c.label = c.labels.first().cloned().unwrap_or_else(|| "Another layout".into());
    }
}

fn sqft(v: f64) -> i64 {
    (v * 10.763_910_4).round() as i64
}

fn remarks(b: &Brief, set: &Setbacks, c: &[Choice]) -> Vec<Advice> {
    let mut out = Vec::new();
    for w in &c[0].unmet {
        let name = serde_json::to_value(w).ok().and_then(|v| v.as_str().map(|s| s.replace('_', " "))).unwrap_or_default();
        let side = ["front", "right side", "back", "left side"][b.wish(*w).1.unwrap_or(0)];
        out.push(Advice { text: format!("We found no plan with the {name} at the {side} that also passes every check. This is the best without it."), change: None });
    }
    if let Some(a) = b.built_up {
        let got = c[0].built_up;
        if (got - a).abs() > a * 0.03 {
            let carries = (b.plot_width - set.left - set.right) * (b.plot_depth - set.front - set.back) * b.floors as f64;
            let roomy = a <= carries * 0.97;
            let why = if got < a && roomy { "These rooms fit best in this size. Add bedrooms, a study or a lounge for more." } else if got < a { "The plot with its open spaces does not carry more with these floors." } else { "The rooms you asked for need at least this much." };
            out.push(Advice {
                text: format!("You asked for {} sq ft. The best plan has {} sq ft. {why}", sqft(a), sqft(got)),
                change: (got < a && !roomy && b.floors < 4).then(|| serde_json::json!({ "floors": b.floors + 1 })),
            });
        }
    }
    if b.vastu && c.iter().all(|c| c.vastu.iter().any(|v| v.mark == "avoid")) {
        out.push(Advice { text: "Not every room can lie in its best vastu zone on this plot. The vastu list of each plan shows which.".into(), change: None });
    }
    if set.left.max(set.right) < 0.6 {
        out.push(Advice { text: "Both sides are built up to the neighbour, so windows are only at the front and the back.".into(), change: None });
    }
    out
}

/// What would make the wishes fit, smallest change first. Each is tried
/// first and only named when it gives plans.
fn no_fit(b: &Brief, set: &Setbacks, short: Option<Want>, seed: u64, tried: &mut usize) -> Vec<Advice> {
    let until = Instant::now() + LIMIT / 2;
    let mut out = Vec::new();
    match short {
        Some(s) => out.push(Advice {
            text: format!("These rooms need about {} sq ft on one floor. The plot leaves {} sq ft inside the open spaces.", sqft(s.least), sqft(s.room)),
            change: None,
        }),
        None => out.push(Advice { text: "No layout passed every check with these wishes.".into(), change: None }),
    }
    if let Some(most) = b.allowed() {
        let way = Way { yard: false, open_dining: true, passage: false, ground: b.bedrooms.min(1), compact: true, straight: false };
        let p = program(b, way);
        let need: f64 = p.floors.iter().map(|f| least_area(f) as f64).sum::<f64>() - p.floors[0].iter().filter(|s| s.k == K::Parking).map(|s| s.min_a as f64).sum::<f64>();
        if need > most {
            out.push(Advice { text: format!("The rules here allow {} sq ft in all on this plot (FAR {:.2}); these rooms need about {}.", sqft(most), b.limits().0.unwrap_or_default(), sqft(need)), change: None });
        }
    }
    // only what was tried and works is offered
    let mut offer = |text: String, change: serde_json::Value, n: Brief, until: Instant| {
        let mut tight = false;
        let easy = std::iter::once(n.clone())
            .chain(easier(&n).into_iter().map(|e| e.0))
            .any(|n| Instant::now() < until && !both(&n, set, seed, 200, until, tried, &mut tight).is_empty());
        if easy {
            out.push(Advice { text, change: Some(change) });
        }
        easy
    };
    let mut any = false;
    if b.ground_bedroom && b.floors > 1 && !b.home_per_floor {
        any |= offer("Put all bedrooms upstairs".into(), serde_json::json!({ "ground_bedroom": false }), Brief { ground_bedroom: false, ..b.clone() }, until);
    }
    if b.floors < 4 && !b.home_per_floor {
        any |= (b.floors + 1..=4).any(|f| offer(format!("Build {f} floors"), serde_json::json!({ "floors": f }), Brief { floors: f, ..b.clone() }, until));
    }
    if b.parking == Parking::TwoCars {
        any |= offer("Park one car".into(), serde_json::json!({ "parking": "car" }), Brief { parking: Parking::Car, ..b.clone() }, until);
    } else if b.parking == Parking::Car {
        any |= offer("Park bikes only".into(), serde_json::json!({ "parking": "bikes" }), Brief { parking: Parking::Bikes, ..b.clone() }, until);
    }
    if b.bedrooms > 1 {
        let t = b.bathrooms.min(b.bedrooms);
        any |= offer(
            format!("Plan {} bedroom{}", b.bedrooms - 1, if b.bedrooms == 2 { "" } else { "s" }),
            serde_json::json!({ "bedrooms": b.bedrooms - 1, "bathrooms": t }),
            Brief { bedrooms: b.bedrooms - 1, bathrooms: t, ..b.clone() },
            until,
        );
    }
    if b.bathrooms > 1 {
        any |= offer(format!("Plan {} bathroom{}", b.bathrooms - 1, if b.bathrooms == 2 { "" } else { "s" }), serde_json::json!({ "bathrooms": b.bathrooms - 1 }), Brief { bathrooms: b.bathrooms - 1, ..b.clone() }, until);
    }
    if b.utility || b.store || b.study || b.family || b.sitout || b.lift {
        let less = Brief { utility: false, store: false, study: false, family: false, sitout: false, lift: false, ..b.clone() };
        any |= offer(
            "Leave out the extra rooms (utility, store, study, lounge, sit-out, lift)".into(),
            serde_json::json!({ "utility": false, "store": false, "study": false, "family": false, "sitout": false, "lift": false }),
            less,
            until,
        );
    }
    if !any {
        // no single change is enough: several together. One way keeps the
        // bedrooms and builds higher, the other keeps the floors
        let until = Instant::now() + LIMIT;
        let most = if b.home_per_floor { b.floors } else { 4 };
        let parkings: &[Parking] = if b.parking == Parking::None { &[Parking::None] } else { &[Parking::Bikes, Parking::None] };
        let mut try_all = |ways: Vec<(u32, u32)>| {
            for parking in parkings {
                for (beds, floors) in &ways {
                    let baths = b.bathrooms.min(*beds);
                    let n = Brief { bedrooms: *beds, bathrooms: baths, floors: *floors, parking: *parking, ground_bedroom: false, ..b.clone() };
                    // without the extras, which a search leaves out by itself when it must
                    let least = easier(&n).pop().map_or(n, |e| e.0);
                    if Instant::now() > until || both(&least, set, seed, 200, until, tried, &mut false).is_empty() {
                        continue;
                    }
                    let mut words = vec![format!("{beds} bedroom{}", if *beds == 1 { "" } else { "s" }), format!("{floors} floor{}", if *floors == 1 { "" } else { "s" })];
                    if *parking != b.parking {
                        words.push(if *parking == Parking::Bikes { "parking for bikes" } else { "no parking" }.into());
                    }
                    let change = serde_json::json!({ "bedrooms": beds, "bathrooms": baths, "floors": floors, "parking": parking, "ground_bedroom": false });
                    out.push(Advice { text: format!("Plan {}", words.join(", ")), change: Some(change) });
                    return;
                }
            }
        };
        try_all((b.floors..=most).map(|f| (b.bedrooms, f)).collect());
        try_all((1..b.bedrooms).rev().map(|n| (n, b.floors)).collect());
        if out.iter().all(|a| a.change.is_none()) {
            out.push(Advice { text: "This plot is too small or too narrow for our layouts. Check the setbacks, or ask an architect for a special design.".into(), change: None });
        }
    }
    out
}

pub fn vastu_note() -> &'static str {
    vastu::NOTE
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brief::{Wish, WishRoom};

    const FT: f64 = 0.3048;

    fn plot(w: f64, d: f64) -> Brief {
        Brief { plot_width: w * FT, plot_depth: d * FT, state_code: "KA".into(), city: "Bengaluru".into(), ..Brief::default() }
    }

    /// The checks once more on what is given out, and nothing outside the plot.
    fn sound(b: &Brief, s: &Suggestion) {
        for c in &s.choices {
            for p in &c.plans {
                assert_eq!(geometry::validate_plan(p), Vec::new(), "{b:?}");
                for o in &p.objects {
                    let r = o.rotation.to_radians();
                    let (x, y) = ((o.width * r.cos()).abs() / 2.0 + (o.depth * r.sin()).abs() / 2.0, (o.width * r.sin()).abs() / 2.0 + (o.depth * r.cos()).abs() / 2.0);
                    assert!(o.x - x > -0.1 && o.x + x < b.plot_width + 0.1 && o.y - y > -0.1 && o.y + y < b.plot_depth + 0.1, "{} {b:?}", o.item);
                }
            }
            assert!(c.checks.iter().all(|c| c.ok));
            assert!(c.plans.len() == b.floors as usize || s.left_out.is_some());
        }
    }

    #[test]
    fn common_plots_get_plans_in_every_direction() {
        let mut briefs = Vec::new();
        for facing in Dir::ALL {
            briefs.push(Brief { facing, ..plot(30.0, 40.0) });
            briefs.push(Brief { facing, floors: 1, bedrooms: 2, bathrooms: 2, ..plot(30.0, 50.0) });
            briefs.push(Brief { facing, floors: 2, bedrooms: 4, bathrooms: 4, parking: Parking::TwoCars, vastu: false, sitout: true, ..plot(40.0, 60.0) });
        }
        briefs.push(Brief { floors: 3, home_per_floor: true, lift: true, bedrooms: 2, bathrooms: 2, ..plot(30.0, 50.0) });
        for b in briefs {
            // three homes with a lift fill this plot: tried as hard as for a client
            let s = suggest_with(&b, 3, None, if b.home_per_floor { 600 } else { 120 }).unwrap();
            assert!(!s.choices.is_empty() && s.left_out.is_none(), "{b:?}");
            sound(&b, &s);
        }
    }

    /// The house follows the wanted area, whatever the plot, and does not
    /// stand in a corner of a large one.
    #[test]
    fn the_house_has_the_wanted_size() {
        for (w, d, floors, bedrooms, sqft) in [(95.0, 70.0, 2, 3, 3500.0), (95.0, 70.0, 2, 5, 5300.0), (37.0, 53.0, 2, 3, 1900.0), (50.0, 80.0, 1, 3, 1900.0)] {
            let b = Brief { floors, bedrooms, bathrooms: bedrooms, built_up: Some(sqft * FT * FT), facing: Dir::W, ..plot(w, d) };
            let s = suggest_with(&b, 5, None, 300).unwrap();
            sound(&b, &s);
            let c = &s.choices[0];
            let got = c.built_up / FT / FT;
            assert!((got / sqft - 1.0).abs() < 0.04, "{w}x{d}: {got} for {sqft}");
            if w > 90.0 {
                let (l, r) = (c.house.x, b.plot_width - c.house.x - c.house.width);
                assert!(l.min(r) > 0.25 * l.max(r), "in the corner: {l} {r}");
            }
        }
    }

    #[test]
    fn narrow_plots_get_a_plan() {
        for (w, d, floors, beds) in [(15.0, 40.0, 2, 2), (15.0, 60.0, 2, 3), (17.0, 45.0, 2, 3)] {
            let b = Brief { floors, bedrooms: beds, bathrooms: beds, parking: Parking::Bikes, facing: Dir::S, ..plot(w, d) };
            let s = suggest_with(&b, 1, None, 600).unwrap();
            assert!(!s.choices.is_empty(), "{w}x{d}: {:?}", s.advice);
            sound(&b, &s);
        }
    }

    #[test]
    fn very_large_homes_get_more_rooms_not_halls() {
        let b = Brief { bedrooms: 6, bathrooms: 6, parking: Parking::TwoCars, built_up: Some(8000.0 * FT * FT), facing: Dir::N, ..plot(80.0, 100.0) };
        let s = suggest_with(&b, 1, None, 600).unwrap();
        sound(&b, &s);
        let c = &s.choices[0];
        assert!((c.built_up / FT / FT / 8000.0 - 1.0).abs() < 0.04, "{}", c.built_up / FT / FT);
        assert!(c.notes.iter().any(|n| n.contains("we added")), "said what was added: {:?}", c.notes);
    }

    /// Never more floor area than the rules of the place allow, and it is said.
    #[test]
    fn the_area_rule_is_kept() {
        let b = Brief { floors: 3, bedrooms: 4, bathrooms: 4, built_up: Some(3000.0 * FT * FT), ..plot(30.0, 40.0) };
        let s = suggest_with(&b, 1, None, 300).unwrap();
        assert!(!s.choices.is_empty() && s.choices.iter().all(|c| c.far <= 1.755), "{:?}", s.choices.iter().map(|c| c.far).collect::<Vec<_>>());
        assert!(s.advice.iter().any(|a| a.text.contains("FAR 1.75")), "{:?}", s.advice);
        // the client's own figure counts instead
        let own = Brief { far: Some(1.0), ..b.clone() };
        assert!(suggest_with(&own, 1, None, 300).unwrap().choices.iter().all(|c| c.far <= 1.005));
        // and a cover limit
        let small = Brief { cover: Some(50.0), floors: 3, built_up: None, ..b };
        let s = suggest_with(&small, 1, None, 300).unwrap();
        assert!(!s.choices.is_empty() && s.choices.iter().all(|c| c.cover <= 50), "{:?}", s.advice);
    }

    /// A change keeps the layout and gives what was asked.
    #[test]
    fn a_change_stays_close() {
        let b = plot(30.0, 50.0);
        let old = suggest_with(&b, 1, None, 150).unwrap().choices.remove(0);
        let kitchen = |c: &Choice| area_of(c, |k| k == RoomKind::Kitchen);
        let new = Brief { wishes: vec![Wish { room: WishRoom::Kitchen, size: 2, side: None }], study: true, ..b.clone() };
        let s = suggest_with(&new, 1, Some(&old.saved), 150).unwrap();
        sound(&new, &s);
        let c = &s.choices[0];
        assert!(kitchen(c) > kitchen(&old).max(9.0), "{} {}", kitchen(c), kitchen(&old));
        assert!(area_of(c, |k| k == RoomKind::Study) > 5.0);
        // sent through JSON it is still the same
        let again: Saved = serde_json::from_str(&serde_json::to_string(&old.saved).unwrap()).unwrap();
        assert_eq!(again, old.saved);
    }

    #[test]
    fn a_change_starts_from_the_plan_shown() {
        // the wishes do not fit, so the plan has fewer rooms; the next change keeps to that
        let b = Brief { bedrooms: 2, bathrooms: 2, parking: Parking::Bikes, ..plot(12.0, 60.0) };
        let first = suggest_with(&b, 1, None, 600).unwrap();
        assert!(first.left_out.is_some());
        let old = &first.choices[0];
        let count = |c: &Choice, k: RoomKind| c.plans.iter().flat_map(|p| &p.rooms).filter(|r| r.kind == k).count();
        let new = Brief { wishes: vec![Wish { room: WishRoom::Kitchen, size: 1, side: None }], ..b };
        let s = suggest_with(&new, 1, Some(&old.saved), 600).unwrap();
        let kitchen = |c: &Choice| area_of(c, |k| k == RoomKind::Kitchen);
        assert!(!s.choices.is_empty() && s.left_out.is_some());
        for c in &s.choices {
            assert_eq!(count(c, RoomKind::Bedroom), count(old, RoomKind::Bedroom));
            assert!(kitchen(c) > kitchen(old) || !s.not_done.is_empty(), "{} {}", kitchen(c), kitchen(old));
        }
    }

    #[test]
    fn says_what_would_help() {
        // too much for the plot: the nearest home that works, and what was left out
        let b = Brief { floors: 1, bedrooms: 4, bathrooms: 4, ..plot(20.0, 40.0) };
        let s = suggest_with(&b, 1, None, 60).unwrap();
        assert!(!s.choices.is_empty() && s.left_out.is_some() && !s.advice.is_empty());
        // nothing works here: words, never silence
        let s = suggest_with(&Brief { floors: 1, ..plot(12.0, 20.0) }, 1, None, 60).unwrap();
        assert!(s.choices.is_empty() && !s.advice.is_empty(), "{:?}", s.advice);
        assert!(suggest(&Brief { floors: 9, ..b }, 1, None).is_err());
    }
}
