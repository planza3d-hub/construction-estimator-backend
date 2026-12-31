//! The building as it will stand on the plot: every floor turned and moved to
//! its place, with exact outlines, areas, rooms, openings and stairs. All
//! drawings and files are made from this, so their figures agree.

use std::collections::BTreeMap;

use geometry::primitives::{area as poly_area, point_in_polygon, project};
use geometry::{FloorPlan, FrontSide, OpeningKind, Point, RoomKind, Wall, WallKind};
use intake::ProjectIntake;
use serde::Serialize;

use crate::setup::{Mark, Setup};
use crate::shapes::{self, Ring, Shape};

/// Walls up to this height are parapets and railings.
const LOW: f64 = 1.6;

#[derive(Debug, Clone, Serialize)]
pub struct Storey {
    pub name: String,
    /// Floor level above the ground, m.
    pub z: f64,
    pub height: f64,
    /// Number in an eDCR file: 0 = ground floor, −1 = basement.
    pub number: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct RoomOut {
    pub id: String,
    pub name: String,
    pub kind: RoomKind,
    pub polygon: Ring,
    pub area: f64,
    /// Largest clear rectangle: x, y, width, depth.
    pub clear: [f64; 4],
    /// Area of windows to the open air, m².
    pub light: f64,
    /// It gets light through a wide opening from these rooms too.
    pub joined: Vec<usize>,
    /// For toilets: "wc", "bath" or "both".
    pub wet: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OpeningOut {
    pub id: String,
    pub kind: OpeningKind,
    pub tag: String,
    /// Ends on the middle of the wall.
    pub a: [f64; 2],
    pub b: [f64; 2],
    pub thickness: f64,
    pub width: f64,
    pub height: f64,
    pub sill: f64,
    /// Rooms on both sides; the first is the one a door opens into.
    pub rooms: [Option<usize>; 2],
    /// Direction from the wall into the first room.
    pub into: [f64; 2],
    /// The hinge is at `b`.
    pub hinge_b: bool,
    pub outside: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct LowWall {
    pub polygon: Ring,
    pub height: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Stair {
    pub room: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Flights run along x.
    pub along_x: bool,
    /// One walks in at the low end (left or bottom).
    pub from_low: bool,
    pub width: f64,
    /// Depth of the half landing.
    pub landing: f64,
    pub going: f64,
    pub risers: usize,
    /// Riser and tread, mm.
    pub riser: f64,
    pub tread: f64,
    pub flights: usize,
    /// A flight rises from this floor.
    pub up: bool,
    /// One arrives here from below.
    pub down: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Fixture {
    pub item: String,
    pub x: f64,
    pub y: f64,
    /// Degrees, anticlockwise.
    pub rotation: f64,
    pub width: f64,
    pub depth: f64,
    pub mirrored: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Areas {
    /// Covered area of one storey: inside the outer wall faces, with balconies.
    pub covered: f64,
    pub parking: f64,
    pub stairs: f64,
    pub lift: f64,
    pub balconies: f64,
    /// Not covered: open terraces and shafts.
    pub open: f64,
    /// Rooms without walls.
    pub carpet: f64,
    /// What counts towards the floor area ratio.
    pub counted: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Floor {
    pub key: String,
    pub name: String,
    pub storeys: Vec<Storey>,
    /// Rooms and full walls.
    pub body: Vec<Shape>,
    /// Body and balconies: the covered area.
    pub covered: Vec<Shape>,
    /// Flat roof or open terrace on top of the storey below this plan's top.
    pub roof: Vec<Shape>,
    /// Cut walls without the openings.
    pub walls: Vec<Shape>,
    pub low: Vec<LowWall>,
    pub columns: Vec<Ring>,
    pub rooms: Vec<RoomOut>,
    pub openings: Vec<OpeningOut>,
    pub stairs: Vec<Stair>,
    pub fixtures: Vec<Fixture>,
    pub areas: Areas,
}

#[derive(Debug, Clone, Serialize)]
pub struct Joinery {
    pub tag: String,
    pub kind: OpeningKind,
    pub width: f64,
    pub height: f64,
    pub sill: f64,
    pub count: u32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Heights {
    pub plinth: f64,
    pub slab: f64,
    pub parapet: f64,
    /// Top of the roof slab above the ground.
    pub roof: f64,
    /// With the stilt floor left out.
    pub without_stilt: Option<f64>,
    pub mumty: Option<f64>,
    pub beam: f64,
    pub foundation: f64,
    pub shade: f64,
    pub lintel: f64,
}

pub struct Building {
    pub floors: Vec<Floor>,
    pub joinery: Vec<Joinery>,
    pub heights: Heights,
    /// The room over the stairs: outer line.
    pub mumty: Option<Ring>,
    pub north: Option<f64>,
    pub turn: u8,
    /// Width and depth of the ground floor as it stands.
    pub size: [f64; 2],
    /// Where the plan itself says the plot is (compound wall): corners after turning,
    /// measured from the front-left corner of the house.
    pub drawn_plot: Option<[f64; 4]>,
    /// Site things from the plan, measured from the front-left corner of the house.
    pub drawn_marks: Vec<Mark>,
    /// Plans that had to be moved over the floor below.
    pub moved: Vec<String>,
}

fn round(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

pub fn floor_name(n: i32, stilt: bool) -> String {
    match n {
        n if n < -1 => format!("Basement {}", -n),
        -1 => "Basement".into(),
        0 if stilt => "Stilt floor".into(),
        0 => "Ground floor".into(),
        n => {
            const W: [&str; 10] = ["First", "Second", "Third", "Fourth", "Fifth", "Sixth", "Seventh", "Eighth", "Ninth", "Tenth"];
            W.get(n as usize - 1).map_or_else(|| format!("Floor {n}"), |w| format!("{w} floor"))
        }
    }
}

/// Quarter turns so that the street side of the plan lies at the bottom.
fn front_turn(plans: &[FloorPlan]) -> u8 {
    match plans.first().and_then(|p| p.front.as_ref()).map(|f| f.side).unwrap_or_default() {
        FrontSide::Bottom => 0,
        FrontSide::Left => 1,
        FrontSide::Top => 2,
        FrontSide::Right => 3,
    }
}

/// Turns, then moves.
#[derive(Clone, Copy)]
struct Place {
    turn: u8,
    dx: f64,
    dy: f64,
}

impl Place {
    fn spin(&self, x: f64, y: f64) -> (f64, f64) {
        match self.turn % 4 {
            0 => (x, y),
            1 => (-y, x),
            2 => (-x, -y),
            _ => (y, -x),
        }
    }
    fn p(&self, p: Point) -> Point {
        let (x, y) = self.spin(p.x, p.y);
        Point::new(round(x + self.dx), round(y + self.dy))
    }
}

/// The body of a wall. It reaches half a wall further where another one meets its end.
fn solid(w: &Wall, all: &[Wall]) -> Option<Ring> {
    let l = w.length();
    if l < 0.02 {
        return None;
    }
    let d = w.dir();
    let reach = |p: Point| {
        all.iter()
            .filter(|o| o.id != w.id && o.length() > 0.02 && w.dir().cross(o.dir()).abs() > 0.2)
            .filter(|o| o.start.dist(p) < 0.03 || o.end.dist(p) < 0.03)
            // a parapet does not lengthen a full wall
            .filter(|o| o.height.is_none_or(|h| h > LOW) || w.height.is_some_and(|h| h <= LOW))
            .map(|o| o.thickness / 2.0)
            .fold(0.0, f64::max)
    };
    let (a, b) = (w.start.sub(d.scale(reach(w.start))), w.end.add(d.scale(reach(w.end))));
    let n = d.perp().scale(w.thickness / 2.0);
    Some(shapes::ring(&[a.sub(n), b.sub(n), b.add(n), a.add(n)]))
}

fn low(w: &Wall) -> bool {
    w.height.is_some_and(|h| h <= LOW)
}

/// Outside air under a roof or without one.
fn airy(k: RoomKind) -> bool {
    matches!(k, RoomKind::Balcony | RoomKind::Verandah | RoomKind::Terrace | RoomKind::Duct | RoomKind::Parking)
}

fn outline(p: &FloorPlan, with_balconies: bool) -> Vec<Shape> {
    let mut v: Vec<Ring> = p.walls.iter().filter(|w| !low(w)).filter_map(|w| solid(w, &p.walls)).collect();
    v.extend(p.rooms.iter().filter(|r| !matches!(r.kind, RoomKind::Balcony | RoomKind::Terrace | RoomKind::Duct)).map(|r| shapes::ring(&r.polygon)));
    if with_balconies {
        let b: Vec<_> = p.rooms.iter().filter(|r| r.kind == RoomKind::Balcony).collect();
        v.extend(b.iter().map(|r| shapes::ring(&r.polygon)));
        // the parapet of a balcony belongs to it, that of an open terrace does not
        v.extend(p.walls.iter().filter(|w| low(w)).filter(|w| { let m = w.at(w.length() / 2.0); b.iter().any(|r| geometry::primitives::dist_to_polygon_boundary(m, &r.polygon) < w.thickness / 2.0 + 0.08) }).filter_map(|w| solid(w, &p.walls)));
    }
    shapes::join(&v)
}

/// Site things of the plan and what they are here.
fn mark_kind(item: &str) -> Option<&'static str> {
    Some(match item {
        "borewell" => "borewell",
        "sump" => "sump",
        "septic" => "septic",
        "rainwater-pit" => "rwh",
        "transformer" => "transformer",
        "manhole" => "chamber",
        "parking-bay" => "car",
        "gate-wicket" => "wicket",
        i if i.starts_with("gate-") => "gate",
        i if i.starts_with("car-") => "car",
        i if i.starts_with("tree") || i == "palm" => "tree",
        i if i.starts_with("bike") || i.starts_with("scooter") => "two-wheeler",
        _ => return None,
    })
}

const FITTINGS: [&str; 17] = ["wc", "wc-indian", "basin", "vanity", "shower", "sink", "hob", "counter", "counter-l", "urinal", "bathtub", "stove", "washing-machine", "stair-spiral", "ramp", "lift", "pillar"];

pub fn building(i: &ProjectIntake, plans: &[FloorPlan], s: &Setup, free: (bool, bool, bool)) -> Building {
    let b = &i.building;
    let turn = s.turn.unwrap_or_else(|| front_turn(plans));
    let base = Place { turn, dx: 0.0, dy: 0.0 };
    // the lowest plan above the ground sets the place
    let mut level = -(b.basements as i32);
    let mut ground = 0;
    let mut first: Vec<i32> = Vec::new();
    for (k, p) in plans.iter().enumerate() {
        first.push(level);
        if level <= 0 && level + p.levels.max(1) as i32 > 0 {
            ground = k;
        }
        level += p.levels.max(1) as i32;
    }
    let raw: Vec<FloorPlan> = plans.iter().map(|p| turned(p, base)).collect();
    let bodies: Vec<Vec<Shape>> = raw.iter().map(|p| outline(p, false)).collect();
    let at = |k: usize| raw.get(k).and_then(|p| shapes::bounds(&outline(p, true)));
    let (lo, hi) = at(ground).unwrap_or(([0.0, 0.0], [0.0, 0.0]));

    // drawn apart from the ground floor: put over it
    let mut moved = Vec::new();
    let shift: Vec<(f64, f64)> = (0..raw.len())
        .map(|k| {
            let own = shapes::area(&bodies[k]);
            if k == ground || own < 1.0 || shapes::area(&shapes::common(&bodies[k], &bodies[ground])) > 0.3 * own.min(shapes::area(&bodies[ground])) {
                return (0.0, 0.0);
            }
            moved.push(plans[k].name.clone());
            shapes::bounds(&bodies[k]).zip(shapes::bounds(&bodies[ground])).map_or((0.0, 0.0), |(a, g)| (g.0[0] - a.0[0], g.0[1] - a.0[1]))
        })
        .collect();

    let (ox, oy) = s.at.unwrap_or((0.0, 0.0));
    let height = |n: i32| if n < 0 { b.basement_height } else if n == 0 { b.ground_floor_height } else { b.typical_floor_height };
    let base_of = |n: i32| b.plinth_height + if n >= 0 { (0..n).map(height).sum::<f64>() } else { -(n..0).map(height).sum::<f64>() };
    let mut tags = Tags::default();
    let mut floors: Vec<Floor> = Vec::new();
    for (k, p) in raw.iter().enumerate() {
        let go = Place { turn: 0, dx: ox - lo[0] + shift[k].0, dy: oy - lo[1] + shift[k].1 };
        let p = turned(p, go);
        let storeys: Vec<Storey> = (0..p.levels.max(1) as i32).map(|j| first[k] + j).map(|n| Storey { name: floor_name(n, b.stilt_parking), z: round(base_of(n)), height: height(n), number: n }).collect();
        let key = match first[k] { n if n < 0 => format!("B{}", -n), 0 => "GF".into(), n => format!("F{n}") };
        floors.push(floor(i, &p, key, storeys, &mut tags, free));
    }

    // stairs: up where the next plan has one at the same place
    let n = floors.len();
    let wells: Vec<Vec<Ring>> = floors.iter().map(|f| f.rooms.iter().filter(|r| r.kind == RoomKind::Staircase).map(|r| r.polygon.clone()).collect()).collect();
    let over = |a: &Stair, w: &[Ring]| { let c = Point::new(a.x + a.w / 2.0, a.y + a.h / 2.0); w.iter().any(|q| point_in_polygon(c, &shapes::points(q))) };
    let wants = s.mumty.unwrap_or(true);
    let mut mumty = None;
    for k in 0..n {
        for j in 0..floors[k].stairs.len() {
            let st = floors[k].stairs[j].clone();
            let up = k + 1 < n && over(&st, &wells[k + 1]);
            let down = k > 0 && over(&st, &wells[k - 1]);
            let top = k + 1 == n;
            let st = &mut floors[k].stairs[j];
            st.down = down;
            st.up = up || (top && wants) || plans[k].levels > 1;
            if top && wants && mumty.is_none() {
                let t = 0.15;
                let (x, y) = (st.x - t, st.y - t);
                mumty = Some(vec![[x, y], [x + st.w + 2.0 * t, y], [x + st.w + 2.0 * t, y + st.h + 2.0 * t], [x, y + st.h + 2.0 * t]].into_iter().map(|p| [round(p[0]), round(p[1])]).collect::<Ring>());
            }
        }
    }
    // roofs: what the floor above leaves open
    for k in 0..n {
        let next = floors.get(k + 1).map(|f| f.covered.clone()).unwrap_or_default();
        let r = shapes::cut(&floors[k].covered, &next);
        // no slivers where outlines differ by a few centimetres
        floors[k].roof = r.into_iter().filter(|q| { let a = shapes::area(std::slice::from_ref(q)); let l: f64 = (0..q[0].len()).map(|i| { let (a, b) = (q[0][i], q[0][(i + 1) % q[0].len()]); (a[0] - b[0]).hypot(a[1] - b[1]) }).sum(); a > 0.8 && a / l > 0.2 }).collect();
    }

    let top = floors.iter().flat_map(|f| &f.storeys).map(|t| t.z + t.height).fold(b.plinth_height, f64::max);
    let heights = Heights {
        plinth: b.plinth_height,
        slab: i.structure.slab_thickness,
        parapet: b.parapet_height,
        roof: round(top),
        without_stilt: b.stilt_parking.then(|| round(top - b.plinth_height - b.ground_floor_height)),
        mumty: mumty.is_some().then(|| s.mumty_height.unwrap_or(2.4)),
        beam: i.structure.beam_depth,
        foundation: i.structure.foundation_depth,
        shade: if i.structure.provide_sunshades { i.structure.sunshade_projection } else { 0.0 },
        lintel: i.structure.lintel_depth,
    };

    // the compound wall and the things on the site, from the front-left corner of the house
    let mut marks = Vec::new();
    let mut fence: Vec<[f64; 4]> = Vec::new();
    if let Some(p) = plans.get(ground) {
        for o in &p.objects {
            let c = base.p(Point::new(o.x, o.y));
            let (x, y) = (round(c.x - lo[0]), round(c.y - lo[1]));
            let q = ((o.rotation / 90.0).round() as i32 + i32::from(turn)).rem_euclid(4) as u8;
            let (w, d) = if q % 2 == 0 { (o.width, o.depth) } else { (o.depth, o.width) };
            if o.item == "compound-wall" {
                fence.push([x - w / 2.0, y - d / 2.0, x + w / 2.0, y + d / 2.0]);
            } else if let Some(kind) = mark_kind(&o.item) {
                let bay = kind == "car";
                marks.push(Mark { id: format!("p{}", marks.len() + 1), kind: kind.into(), x, y, turn: q, width: Some(if bay { 2.5 } else { round(o.width) }), depth: Some(if bay { 5.0 } else { round(o.depth) }) });
            }
        }
    }
    let drawn_plot = (fence.len() >= 3).then(|| {
        fence.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |a, f| [a[0].min(f[0]), a[1].min(f[1]), a[2].max(f[2]), a[3].max(f[3])]).map(round)
    });

    Building {
        floors,
        joinery: tags.list(),
        heights,
        mumty,
        north: s.north.or_else(|| plans.iter().find_map(|p| p.north).map(|n| (n - 90.0 * f64::from(turn)).rem_euclid(360.0))),
        turn,
        size: [round(hi[0] - lo[0]), round(hi[1] - lo[1])],
        drawn_plot,
        drawn_marks: marks,
        moved,
    }
}

fn turned(p: &FloorPlan, t: Place) -> FloorPlan {
    let mut p = p.clone();
    for w in &mut p.walls {
        (w.start, w.end) = (t.p(w.start), t.p(w.end));
    }
    for r in &mut p.rooms {
        r.polygon.iter_mut().for_each(|q| *q = t.p(*q));
    }
    for c in &mut p.columns {
        c.center = t.p(c.center);
        if t.turn % 2 == 1 {
            std::mem::swap(&mut c.width, &mut c.depth);
        }
    }
    for o in &mut p.objects {
        let q = t.p(Point::new(o.x, o.y));
        (o.x, o.y, o.rotation) = (q.x, q.y, (o.rotation + 90.0 * f64::from(t.turn)).rem_euclid(360.0));
    }
    p
}

/// Doors and windows of one size share one letter and number on all floors.
#[derive(Default)]
struct Tags {
    list: Vec<Joinery>,
}

impl Tags {
    fn tag(&mut self, kind: OpeningKind, given: Option<&str>, size: (f64, f64, f64), n: u32) -> String {
        let same = |a: f64, b: f64| (a - b).abs() < 0.006;
        let fits = |j: &Joinery| j.kind == kind && same(j.width, size.0) && same(j.height, size.1) && same(j.sill, size.2);
        let given = given.map(str::trim).filter(|t| !t.is_empty()).map(str::to_uppercase);
        if let Some(j) = self.list.iter_mut().find(|j| fits(j) && given.as_ref().is_none_or(|g| j.tag.starts_with(g.as_str()))) {
            j.count += n;
            return j.tag.clone();
        }
        let free = |t: &str| !self.list.iter().any(|j| j.tag == t);
        let tag = match given {
            Some(g) if free(&g) => g,
            // one tag, two sizes: tell them apart
            Some(g) => ('A'..='Z').map(|c| format!("{g}{c}")).find(|t| free(t)).unwrap_or(g),
            None => {
                let l = match kind {
                    OpeningKind::Door => "D",
                    OpeningKind::SlidingDoor => "SD",
                    OpeningKind::Window => "W",
                    OpeningKind::Ventilator => "V",
                    OpeningKind::Opening => "O",
                };
                (1..).map(|n| format!("{l}{n}")).find(|t| free(t)).expect("endless")
            }
        };
        self.list.push(Joinery { tag: tag.clone(), kind, width: size.0, height: size.1, sill: size.2, count: n });
        tag
    }
    fn list(self) -> Vec<Joinery> {
        let rank = |k: OpeningKind| match k { OpeningKind::Door => 0, OpeningKind::SlidingDoor => 1, OpeningKind::Window => 2, OpeningKind::Ventilator => 3, OpeningKind::Opening => 4 };
        let mut v = self.list;
        v.sort_by(|a, b| rank(a.kind).cmp(&rank(b.kind)).then(a.tag.len().cmp(&b.tag.len())).then(a.tag.cmp(&b.tag)));
        v
    }
}

fn floor(i: &ProjectIntake, p: &FloorPlan, key: String, storeys: Vec<Storey>, tags: &mut Tags, free: (bool, bool, bool)) -> Floor {
    let body = outline(p, false);
    let covered = outline(p, true);
    let full: Vec<Ring> = p.walls.iter().filter(|w| !low(w)).filter_map(|w| solid(w, &p.walls)).collect();
    let mut holes = Vec::new();
    let rings: Vec<&Vec<Point>> = p.rooms.iter().map(|r| &r.polygon).collect();
    let n = storeys.len() as u32;

    // a corner cut away by the drawing program still belongs to the room
    let mut rooms: Vec<RoomOut> = p
        .rooms
        .iter()
        .map(|r| {
            let (x, y, w, d) = shapes::inside(&r.polygon);
            RoomOut { id: r.id.clone(), name: r.name.trim().into(), kind: r.kind, polygon: shapes::ring(&r.polygon), area: round(r.area()), clear: [x, y, w, d].map(round), light: 0.0, joined: Vec::new(), wet: None }
        })
        .collect();

    let mut openings = Vec::new();
    for o in &p.openings {
        let Some(w) = p.wall(&o.wall_id) else { continue };
        let entry = o.tag.as_ref().and_then(|t| i.openings.schedule.iter().find(|e| e.tag.eq_ignore_ascii_case(t.trim())));
        let q = &i.openings;
        let (h, sill) = match o.kind {
            OpeningKind::Window => (q.window_height, q.window_sill),
            OpeningKind::Ventilator => (q.ventilator_height, q.ventilator_sill),
            _ => (q.door_height, 0.0),
        };
        let h = round(o.height.or(entry.map(|e| e.height)).unwrap_or(h));
        let sill = round(o.sill.or(entry.map(|e| e.sill).filter(|s| *s > 0.0)).unwrap_or(sill));
        let (d, c) = (w.dir(), w.at(o.position));
        let (a, b) = (c.sub(d.scale(o.width / 2.0)), c.add(d.scale(o.width / 2.0)));
        let nn = d.perp();
        let reach = w.thickness / 2.0 + 0.12;
        let find = |s: f64| rings.iter().position(|r| point_in_polygon(c.add(nn.scale(s * reach)), r));
        let (l, r) = (find(1.0), find(-1.0));
        if !low(w) {
            let k = nn.scale(w.thickness / 2.0 + 0.004);
            holes.push(shapes::ring(&[a.sub(k), b.sub(k), b.add(k), a.add(k)]));
        }
        // a door opens into the room it leads to, not into a passage or outside
        let rank = |r: Option<usize>| r.map_or(9, |r| match rooms[r].kind {
            RoomKind::Passage | RoomKind::Lobby => 5,
            RoomKind::Living | RoomKind::Hall | RoomKind::Dining | RoomKind::Staircase => 4,
            k if airy(k) => 7,
            _ => 1,
        });
        let first = if rank(l) <= rank(r) { 1.0 } else { -1.0 };
        let into = nn.scale(first);
        let open_air = |r: Option<usize>| r.is_none_or(|r| airy(rooms[r].kind));
        // hinged at the end nearer to a corner of the room
        let inner = if first > 0.0 { l } else { r };
        let hinge_b = inner.is_some_and(|k| {
            let q = &p.rooms[k].polygon;
            let near = |e: Point| q.iter().map(|v| project(*v, w.start, w.end)).filter(|v| v.1 < w.thickness / 2.0 + 0.1).map(|v| w.at(v.0).dist(e)).fold(f64::MAX, f64::min);
            near(b) < near(a) - 0.01
        });
        let outside = open_air(l) != open_air(r);
        if outside && matches!(o.kind, OpeningKind::Window | OpeningKind::Ventilator | OpeningKind::SlidingDoor) {
            let k = if open_air(l) { r } else { l };
            // a shut car porch gives no light
            let shut = [l, r].iter().flatten().any(|k| rooms[*k].kind == RoomKind::Parking && !opens(p, &p.rooms[*k].polygon));
            if let Some(k) = k.filter(|_| !shut) {
                rooms[k].light += o.width * h;
            }
        }
        if o.kind == OpeningKind::Opening && o.width >= 1.2 && !outside && let (Some(x), Some(y)) = (l, r) {
            rooms[x].joined.push(y);
            rooms[y].joined.push(x);
        }
        let tag = tags.tag(o.kind, o.tag.as_deref(), (round(o.width), h, sill), n);
        let pair = if first > 0.0 { [l, r] } else { [r, l] };
        openings.push(OpeningOut { id: o.id.clone(), kind: o.kind, tag, a: [round(a.x), round(a.y)], b: [round(b.x), round(b.y)], thickness: w.thickness, width: round(o.width), height: h, sill, rooms: pair, into: [round(into.x), round(into.y)], hinge_b, outside });
    }
    rooms.iter_mut().for_each(|r| r.light = round(r.light));

    // what a toilet has in it
    for (k, r) in p.rooms.iter().enumerate().filter(|(_, r)| matches!(r.kind, RoomKind::Toilet | RoomKind::Bathroom)) {
        let has = |list: &[&str]| p.objects.iter().any(|o| list.contains(&o.item.as_str()) && point_in_polygon(Point::new(o.x, o.y), &r.polygon));
        rooms[k].wet = Some(match (has(&["wc", "wc-indian"]), has(&["shower", "bathtub"])) {
            (true, true) => "both",
            (true, false) => "wc",
            (false, true) => "bath",
            // nothing placed: go by the size
            _ if r.area() < 1.8 => "wc",
            _ => "both",
        }.into());
    }

    let kind = |k: RoomKind| p.rooms.iter().filter(|r| r.kind == k).map(|r| r.area()).sum::<f64>();
    let total = shapes::area(&covered);
    let balconies = (total - shapes::area(&body)).max(0.0);
    let mut a = Areas {
        covered: total,
        parking: kind(RoomKind::Parking),
        stairs: kind(RoomKind::Staircase),
        lift: kind(RoomKind::Lift),
        balconies,
        open: kind(RoomKind::Terrace) + kind(RoomKind::Duct),
        carpet: p.rooms.iter().filter(|r| !matches!(r.kind, RoomKind::Balcony | RoomKind::Verandah | RoomKind::Terrace | RoomKind::Duct | RoomKind::Parking | RoomKind::Staircase | RoomKind::Lift)).map(|r| r.area()).sum(),
        counted: 0.0,
    };
    a.counted = (a.covered - if free.0 { a.parking } else { 0.0 } - if free.1 { a.stairs + a.lift } else { 0.0 } - if free.2 { a.balconies } else { 0.0 }).max(0.0);
    // a basement for cars and services does not count
    if storeys[0].number < 0 {
        a.counted = 0.0;
    }
    let c2 = |v: f64| (v * 100.0).round() / 100.0;
    let areas = Areas { covered: c2(a.covered), parking: c2(a.parking), stairs: c2(a.stairs), lift: c2(a.lift), balconies: c2(a.balconies), open: c2(a.open), carpet: c2(a.carpet), counted: c2(a.counted) };

    let stairs = p.rooms.iter().filter(|r| r.kind == RoomKind::Staircase).filter_map(|r| stair(p, r, &openings, storeys[0].height, i.property.category == intake::PropertyCategory::Residential)).collect();

    let columns = p.columns.iter().map(|c| { let (w, d) = (c.width / 2.0, c.depth / 2.0); [[-w, -d], [w, -d], [w, d], [-w, d]].iter().map(|q| [round(c.center.x + q[0]), round(c.center.y + q[1])]).collect() }).collect();
    let fixtures = p
        .objects
        .iter()
        .filter(|o| FITTINGS.contains(&o.item.as_str()) || o.item.starts_with("counter"))
        .map(|o| Fixture { item: o.item.clone(), x: o.x, y: o.y, rotation: o.rotation, width: o.width, depth: o.depth, mirrored: o.mirrored })
        .collect();
    Floor {
        key,
        name: name_of(&storeys),
        storeys,
        walls: shapes::cut(&shapes::join(&full), &shapes::join(&holes)),
        low: p.walls.iter().filter(|w| low(w)).filter_map(|w| Some(LowWall { polygon: solid(w, &p.walls)?, height: w.height.unwrap_or(1.0) })).collect(),
        body,
        covered,
        roof: Vec::new(),
        columns,
        rooms,
        openings,
        stairs,
        fixtures,
        areas,
    }
}

/// "First to third floor" for a plan that is used several times.
fn name_of(s: &[Storey]) -> String {
    match s {
        [one] => one.name.clone(),
        [a, .., b] => format!("{} to {}", a.name.trim_end_matches(" floor"), b.name.to_lowercase()),
        [] => String::new(),
    }
}

/// A porch is open when a wide opening leads out of it.
fn opens(p: &FloorPlan, room: &[Point]) -> bool {
    p.openings.iter().filter(|o| o.kind == OpeningKind::Opening && o.width >= 1.5).filter_map(|o| Some((o, p.wall(&o.wall_id)?))).any(|(o, w)| {
        w.kind == WallKind::External && geometry::primitives::dist_to_polygon_boundary(w.at(o.position), room) < w.thickness / 2.0 + 0.1
    }) || !p.walls.iter().filter(|w| !low(w)).any(|w| w.kind == WallKind::External && geometry::primitives::dist_to_polygon_boundary(w.at(w.length() / 2.0), room) < 0.3)
}

fn stair(p: &FloorPlan, r: &geometry::Room, openings: &[OpeningOut], rise: f64, home: bool) -> Option<Stair> {
    let (x, y, w, h) = shapes::inside(&r.polygon);
    if w.min(h) < 1.3 || w.max(h) < 1.8 || poly_area(&r.polygon) < 2.5 {
        return None;
    }
    let d = structural::design::stair::design(1, (x, y, w, h), rise, 3.0, 1.0, 25.0, 500.0, 20.0, home);
    let along_x = w > h;
    // one walks in at the end nearer to the doors
    let me = p.rooms.iter().position(|q| q.id == r.id);
    let mid = if along_x { x + w / 2.0 } else { y + h / 2.0 };
    let side: f64 = openings
        .iter()
        .filter(|o| matches!(o.kind, OpeningKind::Door | OpeningKind::Opening | OpeningKind::SlidingDoor) && o.rooms.contains(&me))
        .map(|o| { let k = usize::from(!along_x); ((o.a[k] + o.b[k]) / 2.0 - mid) * o.width })
        .sum();
    Some(Stair { room: r.id.clone(), x: round(x), y: round(y), w: round(w), h: round(h), along_x, from_low: side <= 0.0, width: d.width, landing: round(w.max(h) - d.going - entry_space(w.max(h), d.going, d.width)), going: d.going, risers: d.risers, riser: d.riser, tread: d.tread, flights: d.flights, up: false, down: false })
}

/// Free space before the first step: what is left after flight and half landing.
fn entry_space(long: f64, going: f64, width: f64) -> f64 {
    let left = long - going;
    (left - width.min(left * 0.75)).max(0.0)
}

/// Rooms that get their light together, through wide openings.
pub fn groups(f: &Floor) -> Vec<Vec<usize>> {
    let n = f.rooms.len();
    let mut seen = vec![false; n];
    let mut out = Vec::new();
    for k in 0..n {
        if seen[k] {
            continue;
        }
        let (mut stack, mut g) = (vec![k], Vec::new());
        seen[k] = true;
        while let Some(x) = stack.pop() {
            g.push(x);
            for y in &f.rooms[x].joined {
                if !seen[*y] {
                    seen[*y] = true;
                    stack.push(*y);
                }
            }
        }
        g.sort_unstable();
        out.push(g);
    }
    out
}

/// Names of rooms that occur more than once on a floor get a number.
pub fn label(f: &Floor, k: usize) -> String {
    let r = &f.rooms[k];
    let name = if r.name.is_empty() { r.kind.label().split(" /").next().unwrap_or("Room").to_string() } else { r.name.clone() };
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    for q in &f.rooms {
        *count.entry(q.name.as_str()).or_default() += 1;
    }
    if count.get(r.name.as_str()).copied().unwrap_or(0) > 1 {
        let nth = f.rooms[..=k].iter().filter(|q| q.name == r.name).count();
        return format!("{name} {nth}");
    }
    name
}
