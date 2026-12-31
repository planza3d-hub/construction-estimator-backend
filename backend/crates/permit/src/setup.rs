//! What the app cannot read from the plans: the plot, the people, the papers
//! and the site. Everything has a default, so that a half-filled setup works.

use std::collections::BTreeMap;

use geometry::Point;
use serde::{Deserialize, Serialize};

/// Sides of a plot, seen from the road: 0 front, 1 right, 2 back, 3 left.
pub const SIDES: [&str; 4] = ["Front", "Right", "Back", "Left"];

/// The plot, metres. The front runs along x at the bottom; corners go
/// anticlockwise from the front-left one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plot {
    /// How it was entered: "rect", "four" or "points".
    pub shape: String,
    /// What was typed: width, depth; or front, right, back, left, diagonal.
    pub sizes: Vec<f64>,
    pub corners: Vec<Point>,
    /// Which side each edge (corner i to i + 1) belongs to.
    pub sides: Vec<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Road {
    pub side: u8,
    pub width: f64,
    /// Width in the master plan, when the road will be wider.
    pub planned: Option<f64>,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Person {
    pub name: String,
    pub address: String,
    pub phone: String,
    /// Registration or licence number.
    pub number: String,
    /// "architect", "engineer", "supervisor" …
    pub role: String,
    pub valid_until: String,
}

/// Limits of the local office that differ from what the app proposes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Own {
    pub setbacks: [Option<f64>; 4],
    pub far: Option<f64>,
    pub cover: Option<f64>,
    pub height: Option<f64>,
    pub cars: Option<u32>,
    /// Where the figures come from.
    pub source: String,
}

/// Which areas do not count towards the floor area ratio. None: as the place has it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Free {
    pub parking: Option<bool>,
    pub stairs: Option<bool>,
    pub balconies: Option<bool>,
}

/// Something that stands on the site plan. x, y: its middle, metres on the plot.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    pub id: String,
    /// See [`MARKS`].
    pub kind: String,
    pub x: f64,
    pub y: f64,
    /// Quarter turns.
    pub turn: u8,
    pub width: Option<f64>,
    pub depth: Option<f64>,
}

/// Kind, name on the drawing, usual width and depth in metres.
pub const MARKS: [(&str, &str, f64, f64); 15] = [
    ("borewell", "Borewell", 0.3, 0.3),
    ("sump", "Water sump", 2.0, 1.5),
    ("septic", "Septic tank", 2.2, 1.1),
    ("soak", "Soak pit", 1.2, 1.2),
    ("rwh", "Rainwater pit", 1.0, 1.0),
    ("car", "Car", 2.5, 5.0),
    ("two-wheeler", "Two-wheeler", 1.0, 2.0),
    ("gate", "Gate", 3.0, 0.15),
    ("wicket", "Small gate", 1.0, 0.15),
    ("tree", "Tree", 1.5, 1.5),
    ("chamber", "Inspection chamber", 0.6, 0.6),
    ("meter", "Electric meter", 0.6, 0.3),
    ("waste", "Waste bins", 0.9, 0.6),
    ("transformer", "Transformer", 1.5, 1.5),
    ("pole", "Electric pole", 0.3, 0.3),
];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Landmark {
    pub name: String,
    /// Metres from the plot, and direction in degrees clockwise from north.
    pub distance: f64,
    pub bearing: f64,
}

/// An electric line near the building.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    pub near: bool,
    pub kv: f64,
    /// Clear distance to the building, m.
    pub across: f64,
    pub above: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    pub plot: Option<Plot>,
    /// Area written in the deed, m².
    pub deed_area: Option<f64>,
    pub roads: Vec<Road>,
    /// What lies beyond each side: "Site no. 12".
    pub neighbours: [String; 4],
    /// Degrees clockwise from "up" on the site plan.
    pub north: Option<f64>,
    /// Quarter turns of the house, anticlockwise.
    pub turn: Option<u8>,
    /// Front-left corner of the house (outer faces) on the plot.
    pub at: Option<(f64, f64)>,
    pub own: Own,
    pub free: Free,
    /// "single", "flats", "mixed" or "commercial". None: from the requirements.
    pub usage: Option<String>,
    pub units: Option<u32>,
    /// Numbers of the property: plot_no, survey_no, khata_no, layout, block,
    /// ward, village, taluk, district, zone, address, lat, lon, deed_no …
    pub ids: BTreeMap<String, String>,
    pub owner: Person,
    pub architect: Person,
    pub engineer: Person,
    pub marks: Vec<Mark>,
    pub landmarks: Vec<Landmark>,
    pub line: Line,
    /// "mains", "borewell" or "both".
    pub water: String,
    /// "sewer" or "septic".
    pub drain: String,
    pub rwh_litres: Option<f64>,
    pub tank_litres: Option<f64>,
    pub solar: Option<bool>,
    /// A room over the stairs on the roof.
    pub mumty: Option<bool>,
    pub mumty_height: Option<f64>,
    /// "edcr", "predcr" or "pdf". None: as the place has it.
    pub format: Option<String>,
    /// Colour number of the use in an eDCR file.
    pub colour: Option<u8>,
    /// Sheet size "A0" to "A3", empty: the smallest that takes everything.
    pub paper: String,
    /// Scale of the floor plans, 1 to this. None: as the model bye-laws ask.
    pub scale: Option<u32>,
    /// Walls in red, as some offices want proposed work.
    pub red: bool,
    pub notes: Vec<String>,
    /// Checks that the architect settled: key and remark.
    pub settled: BTreeMap<String, String>,
}

impl Setup {
    pub fn id(&self, k: &str) -> &str {
        self.ids.get(k).map(|s| s.trim()).unwrap_or_default()
    }
}

/// Corners of a four-sided plot from its sides and the diagonal from the
/// front-left to the back-right corner. None: these lengths do not close.
pub fn four(front: f64, right: f64, back: f64, left: f64, diagonal: f64) -> Option<Vec<Point>> {
    let third = |a: f64, b: f64, c: f64| -> Option<(f64, f64)> {
        // where two circles around the ends of c meet
        let x = (a * a - b * b + c * c) / (2.0 * c);
        let h = a * a - x * x;
        (a > 0.0 && b > 0.0 && c > 0.0 && h > 1e-6).then(|| (x, h.sqrt()))
    };
    let (x, y) = third(diagonal, right, front)?;
    let c = Point::new(x, y);
    // the back-left corner lies left of the diagonal
    let (u, v) = third(left, back, diagonal)?;
    let d = c.unit();
    let n = Point::new(-d.y, d.x);
    let e = Point::new(d.x * u + n.x * v, d.y * u + n.y * v);
    Some(vec![Point::new(0.0, 0.0), Point::new(front, 0.0), c, e])
}

/// Typing mistakes, in words for the user.
pub fn wrong(s: &Setup) -> Option<String> {
    let fine = |v: f64, lo: f64, hi: f64| v.is_finite() && (lo..=hi).contains(&v);
    let long = |t: &str, n: usize| t.chars().count() > n;
    if let Some(p) = &s.plot {
        if !(3..=24).contains(&p.corners.len()) || p.sides.len() != p.corners.len() || p.sides.iter().any(|s| *s > 3) || p.sizes.len() > 8 || long(&p.shape, 10) {
            return Some("The plot needs 3 to 24 corners".into());
        }
        if p.corners.iter().any(|c| !fine(c.x, -2000.0, 2000.0) || !fine(c.y, -2000.0, 2000.0)) {
            return Some("The corners of the plot must lie within 2 km".into());
        }
        if geometry::primitives::signed_area(&p.corners) < 10.0 {
            return Some("The plot must be larger than 10 m². Enter the corners anticlockwise from the front left".into());
        }
        if crosses(&p.corners) {
            return Some("The sides of the plot cross each other. Check the lengths".into());
        }
        if !p.sides.contains(&0) {
            return Some("Say which side of the plot lies at the road".into());
        }
    }
    let nums: [(&str, Option<f64>, f64, f64, &str); 13] = [
        ("The area in the deed", s.deed_area, 10.0, 1e6, "m²"),
        ("North", s.north, -360.0, 360.0, "degrees"),
        ("The front setback", s.own.setbacks[0], 0.0, 60.0, "m"),
        ("The right setback", s.own.setbacks[1], 0.0, 60.0, "m"),
        ("The back setback", s.own.setbacks[2], 0.0, 60.0, "m"),
        ("The left setback", s.own.setbacks[3], 0.0, 60.0, "m"),
        ("The floor area ratio", s.own.far, 0.1, 20.0, ""),
        ("The ground coverage", s.own.cover, 1.0, 100.0, "%"),
        ("The largest height", s.own.height, 2.0, 300.0, "m"),
        ("The rainwater pit", s.rwh_litres, 0.0, 1e6, "litres"),
        ("The water tank", s.tank_litres, 0.0, 1e6, "litres"),
        ("The height of the stair room", s.mumty_height, 2.0, 6.0, "m"),
        ("The voltage", s.line.near.then_some(s.line.kv), 0.1, 800.0, "kV"),
    ];
    for (name, v, lo, hi, unit) in nums {
        if v.is_some_and(|v| !fine(v, lo, hi)) {
            return Some(format!("{name} must be between {lo} and {hi} {unit}").trim_end().into());
        }
    }
    if s.roads.len() > 4 || s.roads.iter().any(|r| r.side > 3 || !fine(r.width, 0.0, 150.0) || r.planned.is_some_and(|p| !fine(p, 0.0, 150.0)) || long(&r.name, 120)) {
        return Some("Roads need a width of up to 150 m".into());
    }
    if s.turn.is_some_and(|t| t > 3) || s.at.is_some_and(|(x, y)| !fine(x, -2000.0, 2000.0) || !fine(y, -2000.0, 2000.0)) {
        return Some("The house must stand near the plot".into());
    }
    if s.marks.len() > 80 || s.marks.iter().any(|m| !MARKS.iter().any(|k| k.0 == m.kind) || long(&m.id, 40) || m.turn > 3 || !fine(m.x, -2000.0, 2000.0) || !fine(m.y, -2000.0, 2000.0) || [m.width, m.depth].iter().flatten().any(|v| !fine(*v, 0.05, 100.0))) {
        return Some("Something on the site plan has no valid place or size".into());
    }
    if s.landmarks.len() > 12 || s.landmarks.iter().any(|l| long(&l.name, 80) || !fine(l.distance, 0.0, 20_000.0) || !fine(l.bearing, -360.0, 360.0)) {
        return Some("Landmarks need a name, a distance up to 20 km and a direction".into());
    }
    if !fine(s.line.across, 0.0, 1000.0) || !fine(s.line.above, 0.0, 1000.0) || !fine(s.line.kv, 0.0, 800.0) {
        return Some("Check the distances to the electric line".into());
    }
    if s.units.is_some_and(|u| u == 0 || u > 2000) || s.own.cars.is_some_and(|c| c > 5000) || s.colour == Some(0) {
        return Some("Check the number of homes and cars".into());
    }
    let people = [&s.owner, &s.architect, &s.engineer];
    let words = s.neighbours.iter().any(|t| long(t, 120))
        || s.ids.len() > 60
        || s.ids.iter().any(|(k, v)| long(k, 40) || long(v, 400))
        || people.iter().any(|p| long(&p.name, 200) || long(&p.address, 400) || long(&p.phone, 40) || long(&p.number, 80) || long(&p.role, 40) || long(&p.valid_until, 20))
        || s.notes.len() > 30
        || s.notes.iter().any(|n| long(n, 400))
        || s.settled.len() > 200
        || s.settled.iter().any(|(k, v)| long(k, 160) || long(v, 400))
        || long(&s.own.source, 300)
        || [&s.water, &s.drain].iter().any(|t| long(t, 20))
        || s.usage.as_ref().is_some_and(|u| !["single", "flats", "mixed", "commercial"].contains(&u.as_str()))
        || s.format.as_ref().is_some_and(|u| !["edcr", "predcr", "pdf"].contains(&u.as_str()));
    if !["", "A0", "A1", "A2", "A3"].contains(&s.paper.as_str()) || s.scale.is_some_and(|v| ![50, 100, 200].contains(&v)) {
        return Some("Choose a paper size from A3 to A0 and a scale of 1:50, 1:100 or 1:200".into());
    }
    words.then(|| "One of the texts is too long".into())
}

fn crosses(p: &[Point]) -> bool {
    let n = p.len();
    (0..n).any(|i| (i + 1..n).any(|j| j != i && (j + 1) % n != i && i + 1 != j && geometry::primitives::segment_intersection(p[i], p[(i + 1) % n], p[j], p[(j + 1) % n]).is_some()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_sides_close_or_say_so() {
        let p = four(9.0, 12.0, 9.0, 12.0, 15.0).unwrap();
        assert!((p[2].x - 9.0).abs() < 1e-9 && (p[2].y - 12.0).abs() < 1e-9 && p[3].x.abs() < 1e-9 && (p[3].y - 12.0).abs() < 1e-9);
        // sides of a skew plot come out as typed
        let q = four(10.0, 14.0, 11.5, 15.0, 17.6).unwrap();
        let d = |a: usize, b: usize| q[a].dist(q[b]);
        for (got, want) in [(d(0, 1), 10.0), (d(1, 2), 14.0), (d(2, 3), 11.5), (d(3, 0), 15.0), (d(0, 2), 17.6)] {
            assert!((got - want).abs() < 1e-9);
        }
        assert!(four(9.0, 12.0, 9.0, 12.0, 25.0).is_none());
    }

    #[test]
    fn refuses_impossible_plots() {
        let plot = |c: &[(f64, f64)]| Setup { plot: Some(Plot { corners: c.iter().map(|p| Point::new(p.0, p.1)).collect(), sides: (0..c.len()).map(|i| i.min(3) as u8).collect(), ..Default::default() }), ..Default::default() };
        assert!(wrong(&Setup::default()).is_none());
        assert!(wrong(&plot(&[(0.0, 0.0), (9.0, 0.0), (9.0, 12.0), (0.0, 12.0)])).is_none());
        assert!(wrong(&plot(&[(0.0, 0.0), (0.0, 12.0), (9.0, 12.0), (9.0, 0.0)])).is_some(), "clockwise");
        assert!(wrong(&plot(&[(0.0, 0.0), (9.0, 0.0), (9.0, 12.0), (4.0, -2.0)])).unwrap().contains("cross"));
        assert!(wrong(&Setup { deed_area: Some(f64::NAN), ..Default::default() }).is_some());
    }
}
