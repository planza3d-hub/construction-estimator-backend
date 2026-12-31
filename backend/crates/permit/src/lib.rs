//! Drawings and figures for the building permission.
//!
//! * [`setup`]: the plot, the people and the site, entered by the user.
//! * [`measure`]: the building on its plot, exact to the millimetre.
//! * [`rules`]: the limits of the place, each with its source.
//! * [`check`]: every rule against the design, with a way to put it right.
//!
//! The drawings themselves are made in the web app from [`Facts`].

pub mod check;
pub mod measure;
pub mod rules;
pub mod setup;
pub mod shapes;

use geometry::{FloorPlan, Point};
use intake::{ProjectIntake, PropertyCategory, PropertySubtype};
use planner::vastu::Dir;
use serde::Serialize;

pub use check::{Check, Status};
pub use measure::{Floor, Heights, Joinery};
pub use rules::{Limits, Place};
pub use setup::{Mark, Plot, Setup, four, wrong};
use shapes::{Ring, Shape};

#[derive(Debug, Clone, Serialize)]
pub struct Edge {
    pub a: [f64; 2],
    pub b: [f64; 2],
    pub length: f64,
    pub side: u8,
}

/// Open space on one side.
#[derive(Debug, Clone, Serialize)]
pub struct Space {
    pub side: u8,
    /// None: the building stands over the edge of the plot.
    pub have: Option<f64>,
    /// Where it is narrowest: on the building and on the edge.
    pub at: Option<([f64; 2], [f64; 2])>,
    /// The open space as an area, for the scrutiny file.
    pub strip: Option<Ring>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlotOut {
    /// False: a proposal of the app, nobody confirmed it.
    pub given: bool,
    /// Taken from the compound wall in the plan.
    pub drawn: bool,
    pub corners: Ring,
    pub edges: Vec<Edge>,
    /// Measured from the corners, m².
    pub measured: f64,
    /// The smaller of measured and deed: what the limits are worked out from.
    pub area: f64,
    pub width: f64,
    pub depth: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Totals {
    pub covered: f64,
    pub counted: f64,
    pub carpet: f64,
    pub parking: f64,
    pub balconies: f64,
    /// Ground covered by the building, m² and % of the plot.
    pub ground: f64,
    pub cover: f64,
    pub far: f64,
    pub units: u32,
    pub cars: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct Facts {
    pub plot: PlotOut,
    pub at: (f64, f64),
    pub turn: u8,
    pub size: [f64; 2],
    pub north: Option<f64>,
    pub floors: Vec<Floor>,
    pub joinery: Vec<Joinery>,
    pub heights: Heights,
    pub mumty: Option<Ring>,
    /// Outline of all floors above the ground, without balconies.
    pub outline: Vec<Shape>,
    pub ground: Vec<Shape>,
    /// Where building is allowed.
    pub allowed: Vec<Shape>,
    pub spaces: Vec<Space>,
    /// The nearest balcony on each side.
    pub balconies: Vec<Space>,
    pub limits: Limits,
    pub place: Place,
    pub usage: String,
    pub marks: Vec<Mark>,
    /// The marks come from the plan, not from the setup.
    pub marks_drawn: bool,
    pub totals: Totals,
    pub checks: Vec<Check>,
    pub engine: u32,
}

/// Goes up when the same input gives other figures.
pub const VERSION: u32 = 2;

fn r2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Which way the front looks when north lies `n` degrees clockwise from "up".
fn facing(n: f64) -> Dir {
    let down = (180.0 - n).rem_euclid(360.0);
    Dir::ALL[(down / 90.0).round() as usize % 4]
}

fn default_usage(i: &ProjectIntake) -> &'static str {
    match (i.property.category, i.property.subtype) {
        (_, PropertySubtype::IndependentHouse | PropertySubtype::RowHouse) => "single",
        (PropertyCategory::Residential, _) => "flats",
        _ => "commercial",
    }
}

pub fn facts(i: &ProjectIntake, plans: &[FloorPlan], s: &Setup) -> Result<Facts, String> {
    if plans.is_empty() || plans.iter().all(|p| p.walls.iter().filter(|w| w.length() > 0.3).count() < 3) {
        return Err("Every floor needs a plan with walls. Draw or import the plans first.".into());
    }
    let (state, city) = (i.location.state_code.as_str(), i.location.city.as_str());
    let units = s.units.or(i.property.units).unwrap_or(1).max(1);
    // one home alone on its plot is a house, whatever the requirements call it
    let usage = s.usage.clone().unwrap_or_else(|| match default_usage(i) {
        "flats" if units == 1 => "single".into(),
        u => u.into(),
    });
    let single = usage == "single";
    let stilt = i.building.stilt_parking;
    let place = rules::place(state, city).clone();

    // the house alone first: its size is needed to propose a plot
    let look = measure::building(i, plans, &Setup { at: Some((0.0, 0.0)), ..s.clone() }, (true, false, false));
    let [w, d] = look.size;
    if w < 1.0 || d < 1.0 {
        return Err("The walls of the ground floor do not close a building. Check the plan first.".into());
    }
    let north = look.north;
    let face = facing(north.unwrap_or(0.0));
    let floors_up: u32 = look.floors.iter().flat_map(|f| &f.storeys).filter(|t| t.number >= 0).count() as u32;
    let road = s.roads.iter().map(|r| r.width).filter(|w| *w > 0.0).fold(None, |a: Option<f64>, w| Some(a.map_or(w, |a| a.max(w))));
    let front_road = s.roads.iter().find(|r| r.side == 0 && r.width > 0.0).map(|r| r.width).or(road);

    let mut drawn = false;
    let mut from_drawing = None;
    let plot = s.plot.clone().filter(|p| p.corners.len() >= 3 && p.sides.len() == p.corners.len());
    let given = plot.is_some();
    let plot = plot.unwrap_or_else(|| {
        let (width, depth) = if let Some(f) = look.drawn_plot {
            drawn = true;
            from_drawing = Some((-f[0], -f[1]));
            (r2(f[2] - f[0]), r2(f[3] - f[1]))
        } else {
            // the house and the usual open space around it
            let q = planner::rules::usual(state, city, w + 2.0, d + 3.0, floors_up, face, front_road).setbacks;
            ((w + q.left + q.right + 0.4).ceil(), (d + q.front + q.back + 0.4).ceil())
        };
        Plot { shape: "rect".into(), sizes: vec![width, depth], corners: vec![Point::new(0.0, 0.0), Point::new(width, 0.0), Point::new(width, depth), Point::new(0.0, depth)], sides: vec![0, 1, 2, 3] }
    });
    let n = plot.corners.len();
    let edges: Vec<(Point, Point, u8)> = (0..n).map(|k| (plot.corners[k], plot.corners[(k + 1) % n], plot.sides[k])).collect();
    let measured = geometry::primitives::area(&plot.corners);
    let area = s.deed_area.map_or(measured, |a| a.min(measured));
    let front_len: f64 = edges.iter().filter(|e| e.2 == 0).map(|e| e.0.dist(e.1)).sum();
    let depth = measured / front_len.max(1.0);

    // limits first with the front setback of the place, then with the real one
    let mut site = rules::Site { plot: area, width: front_len, depth, floors: floors_up, stilt, road: front_road, facing: face, front: 0.0, built: 0.0, home: 0.0, single };
    let first = rules::limits(state, city, s, &site);
    let need = |k: usize| first.setbacks[k].value.unwrap_or(0.0);

    let ring = shapes::ring(&plot.corners);
    let whole = shapes::join(std::slice::from_ref(&ring));
    let bands: Vec<Ring> = edges.iter().filter(|e| need(usize::from(e.2)) > 0.0).map(|e| shapes::band(e.0, e.1, need(usize::from(e.2)))).collect();
    let allowed = shapes::cut(&whole, &shapes::join(&bands));

    let at = s.at.or(from_drawing).unwrap_or_else(|| {
        // in the middle between the sides, right behind the front setback
        let (lo, hi) = shapes::bounds(&allowed).or_else(|| shapes::bounds(&whole)).unwrap_or(([0.0, 0.0], [w, d]));
        (r2((lo[0] + (hi[0] - lo[0] - w) / 2.0).max(lo[0].min(hi[0] - w).max(0.0))), r2(lo[1].min(hi[1] - d).max(0.0)))
    });

    let free = &first.free;
    let b = measure::building(i, plans, &Setup { at: Some(at), ..s.clone() }, (free.parking == Some(true), free.stairs == Some(true), free.balconies == Some(true)));
    let up: Vec<&Floor> = b.floors.iter().filter(|f| f.storeys.iter().any(|t| t.number >= 0)).collect();
    let outline = up.iter().fold(Vec::new(), |a, f| shapes::union(&a, &f.body));
    let all = up.iter().fold(Vec::new(), |a, f| shapes::union(&a, &f.covered));
    let over = shapes::cut(&all, &outline);
    let ground = shapes::union(&up.first().map(|f| f.covered.clone()).unwrap_or_default(), &outline);

    let spaces = spaces(&whole, &edges, &outline, true);
    let balconies = spaces_of(&whole, &edges, &over);

    let covered_ground = r2(shapes::area(&ground));
    let sum = |g: fn(&measure::Areas) -> f64| r2(b.floors.iter().map(|f| g(&f.areas) * f.storeys.len() as f64).sum());
    let mut marks = s.marks.clone();
    if marks.is_empty() {
        marks = b.drawn_marks.iter().map(|m| Mark { x: r2(m.x + at.0), y: r2(m.y + at.1), ..m.clone() }).collect();
        if !marks.iter().any(|m| m.kind == "car") {
            marks.extend(garage(up.first().copied()));
        }
    }
    let marks_drawn = s.marks.is_empty() && !marks.is_empty();
    let totals = Totals {
        covered: sum(|a| a.covered),
        counted: sum(|a| a.counted),
        carpet: sum(|a| a.carpet),
        parking: sum(|a| a.parking),
        balconies: sum(|a| a.balconies),
        ground: covered_ground,
        cover: r2(covered_ground / area * 100.0),
        far: (sum(|a| a.counted) / area * 1000.0).round() / 1000.0,
        units,
        cars: marks.iter().filter(|m| m.kind == "car").count() as u32,
    };
    site.front = spaces.iter().find(|q| q.side == 0).and_then(|q| q.have).unwrap_or(0.0);
    site.built = totals.covered;
    site.home = totals.carpet / f64::from(units);
    let limits = rules::limits(state, city, s, &site);

    let mut f = Facts {
        plot: PlotOut {
            given,
            drawn,
            corners: ring,
            edges: edges.iter().map(|e| Edge { a: [e.0.x, e.0.y], b: [e.1.x, e.1.y], length: (e.0.dist(e.1) * 1000.0).round() / 1000.0, side: e.2 }).collect(),
            measured: r2(measured),
            area: r2(area),
            width: r2(front_len),
            depth: r2(depth),
        },
        at,
        turn: b.turn,
        size: b.size,
        north,
        floors: b.floors,
        joinery: b.joinery,
        heights: b.heights,
        mumty: b.mumty,
        outline,
        ground,
        allowed,
        spaces,
        balconies,
        limits,
        place,
        usage,
        marks,
        marks_drawn,
        totals,
        checks: Vec::new(),
        engine: VERSION,
    };
    f.checks = check::all(&f, s, &b.moved);
    Ok(f)
}

/// The cars that fit into the garage or under the stilts.
fn garage(f: Option<&Floor>) -> Vec<Mark> {
    let mut out = Vec::new();
    for r in f.iter().flat_map(|f| &f.rooms).filter(|r| r.kind == geometry::RoomKind::Parking) {
        let [x, y, w, d] = r.clear;
        let lying = w > d;
        let (across, along) = if lying { (d, w) } else { (w, d) };
        if across < 2.2 || along < 4.4 {
            continue;
        }
        let n = (across / 2.5).floor().max(1.0);
        for k in 0..n as usize {
            let c = across / n * (k as f64 + 0.5);
            let (mx, my) = if lying { (x + w / 2.0, y + c) } else { (x + c, y + d / 2.0) };
            out.push(Mark { id: format!("g{}", out.len() + 1), kind: "car".into(), x: r2(mx), y: r2(my), turn: u8::from(lying), width: Some(r2((across / n).min(2.5))), depth: Some(r2(along.min(5.0))) });
        }
    }
    out
}

/// Open space on each side the plot has.
fn spaces_of(plot: &[Shape], edges: &[(Point, Point, u8)], body: &[Shape]) -> Vec<Space> {
    spaces(plot, edges, body, false)
}

fn spaces(plot: &[Shape], edges: &[(Point, Point, u8)], body: &[Shape], strips: bool) -> Vec<Space> {
    if body.is_empty() {
        return Vec::new();
    }
    let out = shapes::cut(body, plot);
    let rest = if strips { shapes::cut(plot, body) } else { Vec::new() };
    let (lo, hi) = shapes::bounds(body).expect("not empty");
    let mid = Point::new((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0);
    // corners of the box around the building, where each side begins
    let corner = |side: u8| match side { 0 => [lo[0], lo[1]], 1 => [hi[0], lo[1]], 2 => [hi[0], hi[1]], _ => [lo[0], hi[1]] };
    (0..4u8)
        .filter(|k| edges.iter().any(|e| e.2 == *k))
        .map(|k| {
            let mine: Vec<_> = edges.iter().filter(|e| e.2 == k).collect();
            let mut best: Option<(f64, Point, Point)> = None;
            for r in body.iter().map(|q| &q[0]) {
                for j in 0..r.len() {
                    let (a, b) = (Point::new(r[j][0], r[j][1]), Point::new(r[(j + 1) % r.len()][0], r[(j + 1) % r.len()][1]));
                    for e in &mine {
                        let g = shapes::gap((a, b), (e.0, e.1));
                        // of equal ones, the middle of parallel faces looks best on the drawing
                        if best.is_none_or(|x| g.0 < x.0 - 1e-6) {
                            best = Some(centred(g, (a, b), (e.0, e.1)));
                        }
                    }
                }
            }
            let beyond = out.iter().flat_map(|q| &q[0]).any(|p| {
                let p = Point::new(p[0], p[1]);
                mine.iter().any(|e| e.1.sub(e.0).unit().cross(p.sub(e.0)) < -0.005)
            });
            let strip = strips.then(|| strip(edges, k, &rest, corner(k), corner((k + 1) % 4), mid)).flatten();
            Space {
                side: k,
                have: best.filter(|_| !beyond).map(|b| (b.0 * 1000.0).round() / 1000.0),
                at: best.map(|b| ([r2(b.1.x), r2(b.1.y)], [r2(b.2.x), r2(b.2.y)])),
                strip,
            }
        })
        .collect()
}

/// Moves the measured line to the middle of two parallel faces.
fn centred(g: (f64, Point, Point), a: (Point, Point), b: (Point, Point)) -> (f64, Point, Point) {
    let (d, e) = (a.1.sub(a.0).unit(), b.1.sub(b.0).unit());
    if d.cross(e).abs() > 1e-3 || g.0 < 1e-6 {
        return g;
    }
    let t = |p: Point| p.sub(a.0).dot(d);
    let (lo, hi) = (t(b.0).min(t(b.1)).max(0.0), t(b.0).max(t(b.1)).min(a.0.dist(a.1)));
    if hi <= lo {
        return g;
    }
    let p = a.0.add(d.scale((lo + hi) / 2.0));
    let q = b.0.add(e.scale(p.sub(b.0).dot(e)));
    (g.0, p, q)
}

/// The open space between one side of the plot and the building.
fn strip(edges: &[(Point, Point, u8)], side: u8, rest: &[Shape], a: [f64; 2], b: [f64; 2], mid: Point) -> Option<Ring> {
    // the run of edges of this side
    let n = edges.len();
    let start = (0..n).find(|k| edges[*k].2 == side && edges[(k + n - 1) % n].2 != side)?;
    let mut line = vec![[edges[start].0.x, edges[start].0.y]];
    let mut k = start;
    while edges[k].2 == side {
        line.push([edges[k].1.x, edges[k].1.y]);
        k = (k + 1) % n;
        if k == start {
            break;
        }
    }
    line.extend([b, [mid.x, mid.y], a]);
    let part = shapes::common(rest, &shapes::join(&[line]));
    let best = part.into_iter().max_by(|x, y| shapes::ring_area(&x[0]).total_cmp(&shapes::ring_area(&y[0])))?;
    // narrower than a hand: there is no open space
    let r = best.into_iter().next()?;
    (shapes::ring_area(&r) > 0.05 * edges.iter().filter(|e| e.2 == side).map(|e| e.0.dist(e.1)).sum::<f64>()).then_some(r)
}

#[cfg(test)]
mod tests;
