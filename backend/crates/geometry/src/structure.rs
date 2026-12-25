//! Structural layout: where the columns of an RCC frame go, and how much floor
//! each column carries.
//!
//! The layout follows the usual Indian residential practice for framed
//! buildings drawn on a wall plan:
//! * a column at every corner and junction of load-carrying walls
//!   (external + internal; light partitions are not frame lines);
//! * intermediate columns along a wall when the clear span between columns
//!   would exceed the maximum beam span (≈ 4–4.5 m for 230 mm wide beams);
//! * never inside a door/window opening – an intermediate column is slid to
//!   the nearest pier instead;
//! * columns continue from the floor below where that floor's column lies on a
//!   load-carrying wall of this floor (vertical continuity).
//!
//! It is a *proposal* for the engineer: the editor shows it on the plan, where
//! it can be moved, resized or deleted, and the BOQ then uses the final set.

use serde::{Deserialize, Serialize};

use crate::model::{Column, FloorPlan, WallKind};
use crate::primitives::{dist_to_segment, point_in_polygon, project, segment_intersection, Point};

/// Options for [`propose_columns`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnLayoutOptions {
    /// Column size across the wall (usually = wall thickness), metres.
    pub width: f64,
    /// Column size along the wall, metres.
    pub depth: f64,
    /// Largest centre-to-centre distance between columns along a wall, metres.
    pub max_span: f64,
    /// Columns closer than this are merged into one, metres.
    pub min_gap: f64,
    /// Column centres of the floor below (kept where they meet a load-carrying wall).
    #[serde(default)]
    pub seeds: Vec<Point>,
}

impl Default for ColumnLayoutOptions {
    fn default() -> Self {
        Self { width: 0.23, depth: 0.45, max_span: 4.5, min_gap: 1.0, seeds: Vec::new() }
    }
}

/// How a proposed column came about (for the engineer's review).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColumnRole {
    /// Corner or junction of load-carrying walls.
    Junction,
    /// Wall end (free end of a wall).
    WallEnd,
    /// Inserted to keep the beam span within the limit.
    Intermediate,
    /// Continues a column of the floor below.
    FromBelow,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProposedColumn {
    pub column: Column,
    pub role: ColumnRole,
}

/// A beam line between two adjacent columns on a load-carrying wall.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BeamSpan {
    pub wall_id: String,
    pub a: Point,
    pub b: Point,
    pub length: f64,
}

const ON_WALL: f64 = 0.05;

fn load_walls(plan: &FloorPlan) -> Vec<&crate::model::Wall> {
    plan.walls.iter().filter(|w| w.kind != WallKind::Partition && w.length() > 0.3).collect()
}

/// A balcony or terrace edge carries no storey above, so it gets no column.
fn full_walls(plan: &FloorPlan) -> Vec<&crate::model::Wall> {
    load_walls(plan).into_iter().filter(|w| w.height.is_none_or(|h| h > 1.5)).collect()
}

/// Outside corners of the building with no column within 1 m.
pub fn corners_without_column(plan: &FloorPlan, columns: &[Point]) -> Vec<Point> {
    let ext: Vec<_> = full_walls(plan).into_iter().filter(|w| w.kind == WallKind::External).collect();
    let mut out: Vec<Point> = Vec::new();
    for w in &ext {
        for p in [w.start, w.end] {
            let turns = ext.iter().any(|o| o.id != w.id && (o.start.dist(p) < 0.15 || o.end.dist(p) < 0.15) && w.dir().cross(o.dir()).abs() > 0.3);
            if turns && out.iter().all(|q| q.dist(p) > 0.3) && columns.iter().all(|c| c.dist(p) > 1.0) {
                out.push(p);
            }
        }
    }
    out
}

/// Propose a column layout for one floor plan.
pub fn propose_columns(plan: &FloorPlan, o: &ColumnLayoutOptions) -> Vec<ProposedColumn> {
    let walls = full_walls(plan);
    if walls.is_empty() {
        return Vec::new();
    }
    let mut nodes: Vec<(Point, ColumnRole)> = Vec::new();
    let add = |nodes: &mut Vec<(Point, ColumnRole)>, p: Point, role: ColumnRole| {
        if let Some(n) = nodes.iter_mut().find(|(q, _)| q.dist(p) < o.min_gap.min(0.6)) {
            // a junction beats a plain wall end at the same spot
            if role == ColumnRole::Junction && n.1 == ColumnRole::WallEnd {
                n.1 = role;
            }
            return;
        }
        nodes.push((p, role));
    };

    // 1. Columns of the floor below that land on a load-carrying wall here.
    for &s in &o.seeds {
        let near = walls.iter().map(|w| dist_to_segment(s, w.start, w.end)).fold(f64::INFINITY, f64::min);
        if near <= walls.iter().map(|w| w.thickness / 2.0).fold(0.0, f64::max) + ON_WALL {
            add(&mut nodes, s, ColumnRole::FromBelow);
        }
    }

    // 2. Wall ends: a junction when another load wall meets there, else a free end.
    for w in &walls {
        for p in [w.start, w.end] {
            let meets = walls.iter().any(|x| !std::ptr::eq(*x, *w) && dist_to_segment(p, x.start, x.end) <= x.thickness / 2.0 + ON_WALL);
            add(&mut nodes, p, if meets { ColumnRole::Junction } else { ColumnRole::WallEnd });
        }
    }
    // 3. Crossings of two load walls (X junctions).
    for (i, a) in walls.iter().enumerate() {
        for b in walls.iter().skip(i + 1) {
            if let Some((_, _, p)) = segment_intersection(a.start, a.end, b.start, b.end) {
                add(&mut nodes, p, ColumnRole::Junction);
            }
        }
    }

    // 4. Intermediate columns so no beam span exceeds the limit, kept out of openings.
    let mut extra: Vec<(Point, ColumnRole)> = Vec::new();
    for w in &walls {
        let len = w.length();
        let tol = w.thickness / 2.0 + ON_WALL;
        let mut ts: Vec<f64> = nodes
            .iter()
            .chain(extra.iter())
            .filter(|(p, _)| dist_to_segment(*p, w.start, w.end) <= tol)
            .map(|(p, _)| project(*p, w.start, w.end).0.clamp(0.0, len))
            .collect();
        ts.sort_by(|a, b| a.total_cmp(b));
        ts.dedup_by(|a, b| (*a - *b).abs() < 0.05);
        // openings on this wall as blocked intervals for the column centre: the
        // column's half-size along the wall plus a 75 mm masonry pier must clear the opening
        let clear = o.depth.max(o.width) / 2.0 + 0.075;
        let blocked: Vec<(f64, f64)> = plan
            .openings
            .iter()
            .filter(|op| op.wall_id == w.id)
            .map(|op| (op.position - op.width / 2.0 - clear, op.position + op.width / 2.0 + clear))
            .collect();
        let free = |t: f64| blocked.iter().all(|(a, b)| t < *a || t > *b);
        for pair in ts.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let gap = b - a;
            if gap <= o.max_span + 1e-6 {
                continue;
            }
            let k = (gap / o.max_span).ceil() as usize; // number of spans
            for j in 1..k {
                let ideal = a + gap * j as f64 / k as f64;
                // nearest free position within the span, keeping min_gap from both ends
                let lo = a + o.min_gap;
                let hi = b - o.min_gap;
                if lo > hi {
                    continue;
                }
                let mut best: Option<f64> = None;
                let step = 0.05;
                let mut d = 0.0;
                while d <= gap {
                    for t in [ideal - d, ideal + d] {
                        if (lo..=hi).contains(&t) && free(t) {
                            best = Some(t);
                            break;
                        }
                    }
                    if best.is_some() {
                        break;
                    }
                    d += step;
                }
                if let Some(t) = best {
                    extra.push((w.at(t), ColumnRole::Intermediate));
                }
            }
        }
    }
    nodes.extend(extra);

    // Orientation: the long side of the column runs along its longest load wall.
    let mut out = Vec::with_capacity(nodes.len());
    for (k, (p, role)) in nodes.into_iter().enumerate() {
        let along = walls
            .iter()
            .filter(|w| dist_to_segment(p, w.start, w.end) <= w.thickness / 2.0 + ON_WALL)
            .max_by(|a, b| a.length().total_cmp(&b.length()));
        let horizontal = along.map(|w| w.is_horizontal()).unwrap_or(true);
        let (width, depth) = if horizontal { (o.depth, o.width) } else { (o.width, o.depth) };
        out.push(ProposedColumn {
            column: Column { id: format!("c-auto-{}", k + 1), center: Point::new(round_mm(p.x), round_mm(p.y)), width, depth },
            role,
        });
    }
    out
}

fn round_mm(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// Floor area carried by each column (m²), by nearest-column assignment over
/// the building footprint (a Voronoi split, sampled on a 0.2 m grid).
/// The footprint is the union of the room polygons, or the external-wall
/// envelope when rooms are missing.
pub fn tributary_areas(plan: &FloorPlan, columns: &[Point]) -> Vec<f64> {
    let mut out = vec![0.0; columns.len()];
    if columns.is_empty() {
        return out;
    }
    let polys: Vec<Vec<Point>> = {
        let rooms: Vec<Vec<Point>> = plan.rooms.iter().filter(|r| r.polygon.len() >= 3).map(|r| r.polygon.clone()).collect();
        if rooms.is_empty() { crate::analysis::envelope_polygon(plan).into_iter().collect() } else { rooms }
    };
    let Some((lo, hi)) = plan.bounds() else { return out };
    let step = 0.2;
    let cell = step * step;
    let mut y = lo.y + step / 2.0;
    while y < hi.y {
        let mut x = lo.x + step / 2.0;
        while x < hi.x {
            let p = Point::new(x, y);
            if polys.iter().any(|poly| point_in_polygon(p, poly)) {
                let mut best = 0;
                let mut bd = f64::INFINITY;
                for (i, c) in columns.iter().enumerate() {
                    let d = (c.x - x).powi(2) + (c.y - y).powi(2);
                    if d < bd {
                        bd = d;
                        best = i;
                    }
                }
                out[best] += cell;
            }
            x += step;
        }
        y += step;
    }
    out
}

/// Beam spans: each load-carrying wall cut at the columns standing on it.
pub fn beam_spans(plan: &FloorPlan, columns: &[Point]) -> Vec<BeamSpan> {
    let mut out = Vec::new();
    for w in load_walls(plan) {
        let len = w.length();
        let tol = w.thickness / 2.0 + ON_WALL;
        let mut ts: Vec<f64> = vec![0.0, len];
        ts.extend(columns.iter().filter(|c| dist_to_segment(**c, w.start, w.end) <= tol).map(|c| project(*c, w.start, w.end).0.clamp(0.0, len)));
        ts.sort_by(|a, b| a.total_cmp(b));
        ts.dedup_by(|a, b| (*a - *b).abs() < 0.05);
        for pair in ts.windows(2) {
            let (a, b) = (w.at(pair[0]), w.at(pair[1]));
            out.push(BeamSpan { wall_id: w.id.clone(), a, b, length: pair[1] - pair[0] });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Opening, OpeningKind, Wall};

    fn wall(id: &str, a: (f64, f64), b: (f64, f64), kind: WallKind) -> Wall {
        Wall { id: id.into(), start: Point::new(a.0, a.1), end: Point::new(b.0, b.1), thickness: 0.23, kind, height: None }
    }

    fn plan(walls: Vec<Wall>, openings: Vec<Opening>) -> FloorPlan {
        let mut p: FloorPlan = serde_json::from_value(serde_json::json!({"id":"p","name":"G","walls":[],"openings":[],"rooms":[],"columns":[]})).unwrap();
        p.walls = walls;
        p.openings = openings;
        p
    }

    #[test]
    fn corners_need_columns_but_balcony_edges_do_not() {
        let mut p = plan(
            vec![
                wall("e1", (0.0, 0.0), (4.0, 0.0), WallKind::External),
                wall("e2", (4.0, 0.0), (4.0, 4.0), WallKind::External),
                wall("e3", (4.0, 4.0), (0.0, 4.0), WallKind::External),
                wall("e4", (0.0, 4.0), (0.0, 0.0), WallKind::External),
                wall("b1", (4.0, 0.0), (5.2, 0.0), WallKind::External),
                wall("b2", (5.2, 0.0), (5.2, 4.0), WallKind::External),
                wall("b3", (5.2, 4.0), (4.0, 4.0), WallKind::External),
            ],
            vec![],
        );
        for w in p.walls.iter_mut().skip(4) {
            w.height = Some(1.0);
        }
        let got: Vec<Point> = propose_columns(&p, &ColumnLayoutOptions::default()).iter().map(|c| c.column.center).collect();
        assert_eq!(got.len(), 4);
        assert!(got.iter().all(|c| c.x < 4.2));
        assert!(corners_without_column(&p, &got).is_empty());
        assert_eq!(corners_without_column(&p, &got[..2]).len(), 2);
    }

    #[test]
    fn box_with_long_walls_gets_corners_and_intermediates() {
        // 9 × 12 m box with a cross wall at y = 6
        let p = plan(
            vec![
                wall("e1", (0.0, 0.0), (9.0, 0.0), WallKind::External),
                wall("e2", (9.0, 0.0), (9.0, 12.0), WallKind::External),
                wall("e3", (9.0, 12.0), (0.0, 12.0), WallKind::External),
                wall("e4", (0.0, 12.0), (0.0, 0.0), WallKind::External),
                wall("i1", (0.0, 6.0), (9.0, 6.0), WallKind::Internal),
            ],
            vec![],
        );
        let cols = propose_columns(&p, &ColumnLayoutOptions::default());
        // 4 corners + 2 T-junctions + intermediates: 9 m walls need 1 each (3 walls), 6 m legs need 1 each (4 legs)
        assert_eq!(cols.iter().filter(|c| c.role == ColumnRole::Junction).count(), 6);
        assert_eq!(cols.iter().filter(|c| c.role == ColumnRole::Intermediate).count(), 7);
        // no beam span longer than the limit
        let pts: Vec<Point> = cols.iter().map(|c| c.column.center).collect();
        assert!(beam_spans(&p, &pts).iter().all(|s| s.length <= 4.5 + 1e-6));
    }

    #[test]
    fn intermediate_column_avoids_a_window() {
        let p = plan(
            vec![wall("e1", (0.0, 0.0), (8.0, 0.0), WallKind::External)],
            vec![Opening { id: "w".into(), wall_id: "e1".into(), kind: OpeningKind::Window, tag: None, position: 4.0, width: 1.5, height: None, sill: None }],
        );
        let cols = propose_columns(&p, &ColumnLayoutOptions::default());
        let mid: Vec<_> = cols.iter().filter(|c| c.role == ColumnRole::Intermediate).collect();
        assert_eq!(mid.len(), 1);
        let x = mid[0].column.center.x;
        // column face (half of 0.45) must clear the 1.5 m window centred at 4.0
        assert!((x - 4.0).abs() >= 0.75 + 0.225, "column at {x} cuts into the window");
    }

    #[test]
    fn tributary_areas_add_up_to_the_footprint() {
        let mut p = plan(vec![], vec![]);
        p.walls = vec![
            wall("e1", (0.0, 0.0), (6.0, 0.0), WallKind::External),
            wall("e2", (6.0, 0.0), (6.0, 4.0), WallKind::External),
            wall("e3", (6.0, 4.0), (0.0, 4.0), WallKind::External),
            wall("e4", (0.0, 4.0), (0.0, 0.0), WallKind::External),
        ];
        let cols = [Point::new(0.0, 0.0), Point::new(6.0, 0.0), Point::new(6.0, 4.0), Point::new(0.0, 4.0)];
        let a = tributary_areas(&p, &cols);
        let total: f64 = a.iter().sum();
        assert!((total - 24.0).abs() < 0.5, "total {total}");
        assert!(a.iter().all(|v| (v - 6.0).abs() < 0.3));
    }
}
