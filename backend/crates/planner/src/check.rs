//! Measures finished plans again. Works only from the drawing (walls, rooms,
//! doors), not from what the engine believed, so a mistake there shows here.

use std::collections::VecDeque;

use geometry::{FloorPlan, Opening, OpeningKind, Point, Room, RoomKind, WallKind, detect_rooms, validate_plan};
use serde::Serialize;

use crate::brief::{Brief, Parking};
use crate::rules::Setbacks;
use crate::vastu::{self, Thing, dir_of};

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub text: String,
    pub ok: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct VastuPoint {
    pub room: String,
    pub floor: String,
    pub place: String,
    /// good, fair, avoid
    pub mark: &'static str,
    pub why: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub checks: Vec<Check>,
    /// Things to know that are no fault, e.g. a toilet that needs a fan.
    pub notes: Vec<String>,
}

impl Report {
    pub fn passed(&self) -> bool {
        self.checks.iter().all(|c| c.ok)
    }
}

struct Box4 {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

fn bounds(r: &Room) -> Box4 {
    let mut b = Box4 { x0: f64::MAX, y0: f64::MAX, x1: f64::MIN, y1: f64::MIN };
    for p in &r.polygon {
        b.x0 = b.x0.min(p.x);
        b.y0 = b.y0.min(p.y);
        b.x1 = b.x1.max(p.x);
        b.y1 = b.y1.max(p.y);
    }
    b
}

fn size(r: &Room) -> (f64, f64) {
    let b = bounds(r);
    ((b.x1 - b.x0).min(b.y1 - b.y0), (b.x1 - b.x0).max(b.y1 - b.y0))
}

fn holds(r: &Room, p: Point) -> bool {
    let b = bounds(r);
    p.x > b.x0 && p.x < b.x1 && p.y > b.y0 && p.y < b.y1
}

/// The rooms on both sides of an opening; `None` is outdoors.
fn sides(p: &FloorPlan, o: &Opening) -> [Option<usize>; 2] {
    let Some(w) = p.wall(&o.wall_id) else { return [None, None] };
    let c = w.at(o.position);
    [1.0, -1.0].map(|s| {
        let q = c.add(w.dir().perp().scale(s * (w.thickness / 2.0 + 0.1)));
        p.rooms.iter().position(|r| holds(r, q))
    })
}

fn open_air(k: RoomKind) -> bool {
    matches!(k, RoomKind::Balcony | RoomKind::Terrace | RoomKind::Verandah | RoomKind::Parking)
}

/// Rooms one may cross on the way to another.
fn way(k: RoomKind) -> bool {
    matches!(k, RoomKind::Living | RoomKind::Dining | RoomKind::Hall | RoomKind::Passage | RoomKind::Staircase | RoomKind::Verandah | RoomKind::Parking)
}

/// Rooms that cannot be reached without crossing a private one.
fn cut_off(p: &FloorPlan, ground: bool) -> Vec<String> {
    let links: Vec<[Option<usize>; 2]> = p.openings.iter().filter(|o| !matches!(o.kind, OpeningKind::Window | OpeningKind::Ventilator)).map(|o| sides(p, o)).collect();
    let mut seen = vec![false; p.rooms.len()];
    let mut todo = VecDeque::new();
    if ground {
        for l in &links {
            for (a, b) in [(l[0], l[1]), (l[1], l[0])] {
                if a.is_none()
                    && let Some(b) = b
                {
                    todo.push_back(b);
                }
            }
        }
    } else {
        todo.extend(p.rooms.iter().position(|r| r.kind == RoomKind::Staircase));
    }
    while let Some(i) = todo.pop_front() {
        if std::mem::replace(&mut seen[i], true) {
            continue;
        }
        let k = p.rooms[i].kind;
        for l in &links {
            for (a, b) in [(l[0], l[1]), (l[1], l[0])] {
                let (Some(a), Some(b)) = (a, b) else { continue };
                if a != i || seen[b] {
                    continue;
                }
                let to = p.rooms[b].kind;
                let fine = way(k)
                    || (k == RoomKind::Kitchen && matches!(to, RoomKind::Utility | RoomKind::Store))
                    || (k == RoomKind::Bedroom && p.rooms[b].name.starts_with("Walk-in wardrobe"))
                    || (k == RoomKind::Bedroom && matches!(to, RoomKind::Toilet | RoomKind::Balcony | RoomKind::Terrace));
                if fine {
                    todo.push_back(b);
                }
            }
        }
    }
    p.rooms.iter().zip(seen).filter(|(_, s)| !s).map(|(r, _)| format!("{} ({})", r.name, p.name)).collect()
}

pub fn check(b: &Brief, set: &Setbacks, plans: &[FloorPlan]) -> Report {
    let mut checks = Vec::new();
    let mut notes = Vec::new();
    let mut add = |ok: bool, good: &str, bad: String| checks.push(Check { text: if ok { good.to_string() } else { bad }, ok });
    let homes = if b.home_per_floor { b.floors } else { 1 };
    let rooms: Vec<(&FloorPlan, &Room)> = plans.iter().flat_map(|p| p.rooms.iter().map(move |r| (p, r))).collect();
    let count = |k: RoomKind| rooms.iter().filter(|r| r.1.kind == k).count() as u32;

    // drawing
    let faults: Vec<String> = plans.iter().flat_map(|p| validate_plan(p).into_iter().map(|i| i.message)).collect();
    let same = plans.iter().all(|p| {
        let again = detect_rooms(&FloorPlan { rooms: Vec::new(), ..p.clone() }, &[]);
        again.len() == p.rooms.len() && (again.iter().map(Room::area).sum::<f64>() - p.rooms.iter().map(Room::area).sum::<f64>()).abs() < 0.05
    });
    add(faults.is_empty() && same, "All walls are closed and every space is a room", format!("The drawing has a fault. {}", faults.join(" ")));

    // what was asked
    let (beds, baths) = (count(RoomKind::Bedroom), count(RoomKind::Toilet));
    add(beds == b.bedrooms * homes, &format!("{beds} bedroom{}, as asked", if beds == 1 { "" } else { "s" }), format!("{beds} bedrooms instead of {}", b.bedrooms * homes));
    add(baths == b.bathrooms * homes, &format!("{baths} bathroom{}, as asked", if baths == 1 { "" } else { "s" }), format!("{baths} bathrooms instead of {}", b.bathrooms * homes));
    let mut missing = Vec::new();
    for (wanted, k, n, what) in [
        (true, RoomKind::Kitchen, homes, "kitchen"),
        (true, RoomKind::Living, homes, "living room"),
        (b.pooja, RoomKind::Pooja, homes, "pooja room"),
        (b.study, RoomKind::Study, homes, "study"),
        (b.utility, RoomKind::Utility, homes, "utility"),
        (b.store, RoomKind::Store, homes, "store"),
        (b.family, RoomKind::Hall, homes, "family lounge"),
        (b.sitout, RoomKind::Verandah, 1, "sit-out"),
    ] {
        if wanted && count(k) < n {
            missing.push(what);
        }
    }
    add(missing.is_empty(), "Every room you asked for is there", format!("Missing: {}", missing.join(", ")));

    // sizes
    let mut small = Vec::new();
    for (p, r) in &rooms {
        let (short, _) = size(r);
        let a = r.area();
        let (w, m) = match r.kind {
            RoomKind::Living => (2.4, 9.5),
            RoomKind::Bedroom if r.name.starts_with("Master") => (2.4, 9.5),
            RoomKind::Bedroom => (2.1, 7.5),
            RoomKind::Dining | RoomKind::Hall => (2.1, 7.5),
            RoomKind::Study => (2.0, 5.8),
            RoomKind::Kitchen => (1.8, 5.0),
            RoomKind::Toilet => (1.2, 2.8),
            RoomKind::Passage => (1.0, 1.0),
            RoomKind::Balcony => (0.9, 1.5),
            RoomKind::Other => (1.4, 3.0),
            _ => (0.9, 1.0),
        };
        if short < w - 0.005 || a < m - 0.01 {
            small.push(format!("{} ({}) {:.1} m²", r.name, p.name, a));
        }
    }
    add(small.is_empty(), "All rooms are at least the size the National Building Code gives", format!("Too small: {}", small.join(", ")));

    // ways
    let lost: Vec<String> = plans.iter().enumerate().flat_map(|(i, p)| cut_off(p, i == 0)).collect();
    add(lost.is_empty(), "You reach every room without crossing a bedroom or a toilet", format!("No good way to: {}", lost.join(", ")));

    // daylight
    let open = free_sides(b, plans);
    let mut dark = Vec::new();
    let mut fans = 0;
    for p in plans {
        for (i, r) in p.rooms.iter().enumerate() {
            let lit: f64 = p
                .openings
                .iter()
                .filter(|o| matches!(o.kind, OpeningKind::Window | OpeningKind::Ventilator | OpeningKind::SlidingDoor))
                .filter(|o| {
                    let s = sides(p, o);
                    let Some(w) = p.wall(&o.wall_id) else { return false };
                    let other = if s[0] == Some(i) { s[1] } else if s[1] == Some(i) { s[0] } else { return false };
                    match other {
                        Some(j) => open_air(p.rooms[j].kind),
                        // the open space beside this wall
                        None => {
                            let c = w.at(o.position);
                            let side = match (w.is_horizontal(), if w.is_horizontal() { bounds(r).y0 > c.y } else { bounds(r).x0 > c.x }) {
                                (true, true) => 0,
                                (true, false) => 2,
                                (false, true) => 3,
                                (false, false) => 1,
                            };
                            open[side] >= 0.59
                        }
                    }
                })
                .map(|o| o.width * o.height.unwrap_or(1.2))
                .sum();
            match r.kind {
                RoomKind::Living | RoomKind::Bedroom | RoomKind::Kitchen | RoomKind::Study if lit < r.area() * 0.1 - 0.005 => dark.push(format!("{} ({}) {:.1} m² of window for {:.1} m²", r.name, p.name, lit, r.area())),
                RoomKind::Toilet if lit <= 0.0 => fans += 1,
                _ => {}
            }
        }
    }
    add(dark.is_empty(), "Every living room, bedroom and kitchen has a window of at least a tenth of its floor", format!("Too little daylight: {}", dark.join(", ")));
    if fans > 0 {
        notes.push(format!("{fans} bathroom{} no outside wall: plan an exhaust fan with a duct to the roof.", if fans == 1 { " has" } else { "s have" }));
    }

    // stairs above stairs
    if b.floors > 1 {
        let cores: Vec<Box4> = plans.iter().filter_map(|p| p.rooms.iter().find(|r| r.kind == RoomKind::Staircase)).map(bounds).collect();
        let over = cores.len() == plans.len()
            && cores.iter().all(|c| {
                // at least a dog-leg fits into the part all floors share
                let s = (c.x1.min(cores[0].x1) - c.x0.max(cores[0].x0), c.y1.min(cores[0].y1) - c.y0.max(cores[0].y0));
                (s.0.min(s.1) >= 1.78 && s.0.max(s.1) >= 4.0) || (s.0.min(s.1) >= 0.98 && s.0.max(s.1) >= 6.0)
            });
        add(over, "The stairs are in the same place on every floor", "The stairs do not stand above each other".into());
    }

    // place on the plot
    if let Some((lo, hi)) = plans.iter().filter_map(FloorPlan::bounds).reduce(|a, b| (Point::new(a.0.x.min(b.0.x), a.0.y.min(b.0.y)), Point::new(a.1.x.max(b.1.x), a.1.y.max(b.1.y)))) {
        let t = 0.115;
        let e = 0.011;
        let fits = lo.x - t >= set.left - e && lo.y - t >= set.front - e && hi.x + t <= b.plot_width - set.right + e && hi.y + t <= b.plot_depth - set.back + e;
        add(fits, "The house keeps the open space on all four sides", "The house stands in the open space".into());
    }

    // how much may be built
    let plot = b.plot_width * b.plot_depth;
    let (far, cover) = b.limits();
    if let Some(far) = far {
        let got = counted(b, plans) / plot;
        add(got <= far + 0.004, &format!("Within the area limit: FAR {got:.2} of {far:.2} allowed, covered parking{} not counted", if b.stairs_free() { " and stairs" } else { "" }), format!("FAR {got:.2}, only {far:.2} is allowed"));
    }
    if let (Some(most), Some((lo, hi))) = (cover, plans[0].bounds()) {
        let got = (hi.x - lo.x + 0.23) * (hi.y - lo.y + 0.23) / plot * 100.0;
        add(got <= most + 0.3, &format!("The house covers {got:.0}% of the plot, {most:.0}% is allowed"), format!("The house covers {got:.0}% of the plot, only {most:.0}% is allowed"));
    }

    // cars
    let need = match b.parking {
        Parking::None => None,
        Parking::Bikes => Some((1.35, 2.0, "Room for bikes")),
        Parking::Car => Some((2.5, 4.8, "A car of 4.5 m fits in the parking")),
        Parking::TwoCars => Some((2.5, 4.8, "Two cars fit in the parking")),
    };
    if let Some((w, d, text)) = need {
        let room = plans[0].rooms.iter().find(|r| r.kind == RoomKind::Parking).map(|r| {
            let c = bounds(r);
            (c.x1 - c.x0, c.y1 - c.y0)
        });
        // or in front of the house
        let (x, y) = room.unwrap_or_else(|| (b.plot_width, plans[0].bounds().map_or(0.0, |v| v.0.y - 0.115)));
        let ok = x >= w && y >= d && (b.parking != Parking::TwoCars || x >= 4.8 || y >= 9.3);
        add(ok, text, "The car does not fit".into());
    }
    if b.balconies > 0 && b.floors > 1 {
        let n = count(RoomKind::Balcony);
        add(n >= b.balconies.min(b.floors - 1), "Balconies as asked", format!("{n} balconies instead of {}", b.balconies));
    }
    if let Some(w) = plans.iter().flat_map(|p| &p.walls).find(|w| w.kind == WallKind::External && w.height.is_none() && w.thickness < 0.2) {
        add(false, "", format!("Outer wall {} is too thin", w.id));
    }
    Report { checks, notes }
}

/// Floor area that counts for the FAR, m²: all floors with their walls, without
/// open terraces and covered parking, and without the stairs where the place says so.
pub fn counted(b: &Brief, plans: &[FloorPlan]) -> f64 {
    let stairs = b.stairs_free();
    let free: f64 = plans.iter().flat_map(|p| &p.rooms).filter(|r| matches!(r.kind, RoomKind::Terrace | RoomKind::Parking) || (stairs && r.kind == RoomKind::Staircase)).map(Room::area).sum();
    plans.iter().map(|p| geometry::analyze(p).outline_area).sum::<f64>() - free
}

/// Free depth beside each side of the house; the road is open.
fn free_sides(b: &Brief, plans: &[FloorPlan]) -> [f64; 4] {
    let (lo, hi) = plans[0].bounds().unwrap_or((Point::new(0.0, 0.0), Point::new(0.0, 0.0)));
    [99.0, b.plot_width - hi.x - 0.115, b.plot_depth - hi.y - 0.115, lo.x - 0.115]
}

fn thing(r: &Room) -> Option<(Thing, &'static str, f32)> {
    let master = r.name.starts_with("Master");
    Some(match r.kind {
        RoomKind::Kitchen => (Thing::Kitchen, "Best in the south-east, next best north-west", 3.0),
        RoomKind::Bedroom if master => (Thing::Master, "Best in the south-west, next best south or west", 3.0),
        RoomKind::Bedroom => (Thing::Bedroom, "Best in the west, north-west or south", 1.0),
        RoomKind::Pooja => (Thing::Pooja, "Best in the north-east, next best north or east", 3.0),
        RoomKind::Living => (Thing::Living, "Best in the north, east or north-east", 2.0),
        RoomKind::Dining => (Thing::Dining, "Best in the west or east", 1.0),
        RoomKind::Toilet => (Thing::Toilet, "Best in the north-west or west, never north-east or centre", 2.0),
        RoomKind::Staircase => (Thing::Stairs, "Best in the south, west or south-west, never north-east or centre", 2.0),
        RoomKind::Store => (Thing::Store, "Best in the south-west, south or west", 1.0),
        RoomKind::Study => (Thing::Study, "Best in the east, north or north-east", 1.0),
        _ => return None,
    })
}

/// Every room against its zone, and the main door. The score is the weighted
/// average, 0–100.
pub fn vastu_points(b: &Brief, plans: &[FloorPlan]) -> (Vec<VastuPoint>, u32) {
    let mut out = Vec::new();
    let (mut sum, mut all) = (0.0f32, 0.0f32);
    let mut mark = |v: f32, w: f32| {
        sum += v * w;
        all += w;
        if v >= 0.75 { "good" } else if v >= 0.4 { "fair" } else { "avoid" }
    };
    let Some((lo, hi)) = plans[0].bounds() else { return (out, 0) };
    let (w, d) = (hi.x - lo.x, hi.y - lo.y);
    if let Some((v, side, part)) = main_door(b, &plans[0], lo, w, d) {
        let dir = dir_of(b.facing, side);
        let name = dir.word();
        out.push(VastuPoint {
            room: "Main door".into(),
            floor: plans[0].name.clone(),
            place: format!("{name} side, part {part} of 8"),
            mark: mark(v, 3.0),
            why: format!("Parts are counted clockwise. Good on the {name}: {}", match dir {
                vastu::Dir::N => "3, 4 and 5",
                _ => "3 and 4",
            }),
        });
    }
    for p in plans {
        for r in &p.rooms {
            let Some((t, why, weight)) = thing(r) else { continue };
            let q = bounds(r);
            let f = |x: f64, y: f64| vastu::compass(b.facing, ((x - lo.x) / w) as f32, ((y - lo.y) / d) as f32);
            let (s, e) = (f(q.x0, q.y0), f(q.x1, q.y1));
            let z = [s.0.min(e.0), s.1.min(e.1), s.0.max(e.0), s.1.max(e.1)];
            let v = vastu::suits(t, z);
            out.push(VastuPoint {
                room: r.name.clone(),
                floor: p.name.clone(),
                place: vastu::zone_name((z[0] + z[2]) / 2.0, (z[1] + z[3]) / 2.0).into(),
                mark: mark(v, weight),
                why: why.into(),
            });
        }
    }
    (out, if all > 0.0 { (sum / all * 100.0).round() as u32 } else { 0 })
}

fn main_door(b: &Brief, p: &FloorPlan, lo: Point, w: f64, d: f64) -> Option<(f32, usize, usize)> {
    p.openings.iter().filter(|o| o.kind == OpeningKind::Door && o.width > 1.01).find_map(|o| {
        let s = sides(p, o);
        let i = s.iter().flatten().find(|i| p.rooms[**i].kind == RoomKind::Living)?;
        let wall = p.wall(&o.wall_id)?;
        let (c, q) = (wall.at(o.position), bounds(&p.rooms[*i]));
        let (side, at) = if wall.is_horizontal() { (if c.y < q.y0 { 0 } else { 2 }, (c.x - lo.x) / w) } else { (if c.x < q.x0 { 3 } else { 1 }, (c.y - lo.y) / d) };
        let part = vastu::eighth(side, at as f32);
        Some((vastu::door(dir_of(b.facing, side), part), side, part))
    })
}
