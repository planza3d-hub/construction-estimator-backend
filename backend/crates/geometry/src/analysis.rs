//! Measurement of a floor plan using the **centre-line method** (standard
//! Indian QS practice), with explicit deductions for T-junctions, crossings
//! and RCC columns so that no masonry is counted twice.

use serde::{Deserialize, Serialize};

use crate::model::{FloorPlan, OpeningKind, RoomKind, WallKind};
use crate::primitives::{self, Point, dist_to_polygon_boundary, project, segment_intersection};

/// Snap tolerance for joints, metres.
pub const JOINT_TOL: f64 = 0.03;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WallMetrics {
    pub id: String,
    pub kind: WallKind,
    pub thickness: f64,
    /// Centre-line length end to end.
    pub gross_length: f64,
    /// Length after junction and column deductions – the masonry length.
    pub net_length: f64,
    pub deductions: Vec<LengthDeduction>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LengthDeduction {
    pub reason: String,
    pub length: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoomMetrics {
    pub id: String,
    pub name: String,
    pub kind: RoomKind,
    pub area: f64,
    pub perimeter: f64,
    /// Openings (ids) on this room's boundary – used for skirting and plaster deductions.
    pub opening_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpeningMetrics {
    pub id: String,
    pub wall_id: String,
    pub kind: OpeningKind,
    pub width: f64,
    pub on_external_wall: bool,
    pub wall_thickness: f64,
    /// Number of room faces touching this opening (0, 1 or 2).
    pub room_faces: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FloorMetrics {
    pub walls: Vec<WallMetrics>,
    pub rooms: Vec<RoomMetrics>,
    pub openings: Vec<OpeningMetrics>,
    /// Σ room areas (carpet area), m².
    pub carpet_area: f64,
    /// Σ wall net length × thickness, m².
    pub wall_footprint_area: f64,
    /// Carpet + wall footprint – the plinth / built-up area of this floor, m².
    pub built_up_area: f64,
    /// Centre-line length of external walls (gross), m.
    pub external_centerline: f64,
    /// Outer face length of the external envelope, m.
    pub external_face_length: f64,
    /// Parts of the outer face with their own height (parapets): (length, height), m.
    #[serde(default)]
    pub low_external: Vec<(f64, f64)>,
    /// Area inside the outer wall faces, m² (0 when the walls close nothing).
    #[serde(default)]
    pub outline_area: f64,
    /// True when the external walls form a closed loop.
    pub envelope_closed: bool,
    /// Average external wall thickness, m.
    pub external_thickness: f64,
}

/// Measure every wall, room and opening of a plan.
pub fn analyze(plan: &FloorPlan) -> FloorMetrics {
    let walls = measure_walls(plan);

    let rooms: Vec<RoomMetrics> = plan
        .rooms
        .iter()
        .map(|r| {
            let opening_ids = plan
                .openings
                .iter()
                .filter(|o| {
                    let Some(w) = plan.wall(&o.wall_id) else { return false };
                    let c = w.at(o.position);
                    dist_to_polygon_boundary(c, &r.polygon) <= w.thickness / 2.0 + 0.10
                })
                .map(|o| o.id.clone())
                .collect();
            RoomMetrics {
                id: r.id.clone(),
                name: r.name.clone(),
                kind: r.kind,
                area: r.area(),
                perimeter: r.perimeter(),
                opening_ids,
            }
        })
        .collect();

    let openings = plan
        .openings
        .iter()
        .filter_map(|o| {
            let w = plan.wall(&o.wall_id)?;
            let room_faces = rooms.iter().filter(|r| r.opening_ids.contains(&o.id)).count() as u32;
            Some(OpeningMetrics {
                id: o.id.clone(),
                wall_id: o.wall_id.clone(),
                kind: o.kind,
                width: o.width,
                on_external_wall: w.kind == WallKind::External,
                wall_thickness: w.thickness,
                room_faces,
            })
        })
        .collect();

    let carpet_area: f64 = rooms.iter().map(|r| r.area).sum();
    // The plinth area covered by walls includes the columns standing in them, so
    // it is measured without the column deductions made for masonry.
    let bare = measure_walls(&FloorPlan { columns: Vec::new(), ..plan.clone() });
    let wall_footprint_area: f64 = bare.iter().map(|w| w.net_length * w.thickness).sum();

    let ext: Vec<_> = plan.walls.iter().filter(|w| w.kind == WallKind::External).collect();
    let external_centerline: f64 = ext.iter().map(|w| w.length()).sum();
    // full-height walls only: a balcony parapet does not set the beam width
    let full: Vec<_> = ext.iter().filter(|w| w.height.is_none_or(|h| h > 1.5)).collect();
    let external_thickness = if full.is_empty() { 0.0 } else { full.iter().map(|w| w.thickness).sum::<f64>() / full.len() as f64 };
    let envelope_closed = !ext.is_empty()
        && ext.iter().all(|w| {
            [w.start, w.end].iter().all(|p| {
                ext.iter().any(|o| o.id != w.id && (o.start.dist(*p) < JOINT_TOL || o.end.dist(*p) < JOINT_TOL))
            })
        });
    // For a closed orthogonal envelope the outer face is longer than the
    // centre-line by 4 × t/2 × 2 = 4t (convex corners minus reflex corners = 4).
    let outline = if ext.is_empty() { None } else { crate::rooms::outline(plan) };
    let by_centreline =
        if envelope_closed { external_centerline + 4.0 * external_thickness } else { external_centerline };

    // The traced outline is exact, also where inner walls and balconies join the outside.
    let external_face_length = outline.as_ref().map_or(by_centreline, |o| o.face_length);

    // Without rooms, fall back to the area enclosed by the external envelope.
    let (carpet_area, built_up_area) = if rooms.is_empty() {
        match (outline.as_ref().filter(|o| o.area > 0.0), envelope_polygon(plan)) {
            (Some(o), _) => ((o.area - wall_footprint_area).max(0.0), o.area),
            (None, Some(poly)) => {
                let outer = primitives::area(&poly) + external_centerline * external_thickness / 2.0
                    + external_thickness * external_thickness;
                ((outer - wall_footprint_area).max(0.0), outer)
            }
            (None, None) => (0.0, wall_footprint_area),
        }
    } else {
        (carpet_area, carpet_area + wall_footprint_area)
    };

    FloorMetrics {
        walls,
        rooms,
        openings,
        carpet_area,
        wall_footprint_area,
        built_up_area,
        external_centerline,
        external_face_length,
        low_external: outline.as_ref().map(|o| o.low.clone()).unwrap_or_default(),
        outline_area: outline.as_ref().map_or(0.0, |o| o.area),
        envelope_closed,
        external_thickness,
    }
}

fn measure_walls(plan: &FloorPlan) -> Vec<WallMetrics> {
    plan.walls
        .iter()
        .map(|w| {
            let len = w.length();
            // Deduction at each end (only the largest applies at one end) …
            let mut end_ded = [(0.0_f64, String::new()), (0.0_f64, String::new())];
            // … and deductions along the interior (summed).
            let mut interior: Vec<LengthDeduction> = Vec::new();

            for (end_idx, p) in [w.start, w.end].into_iter().enumerate() {
                // T-junction: this wall's end butts into the side of another wall.
                for o in plan.walls.iter().filter(|o| o.id != w.id) {
                    let (t, d) = project(p, o.start, o.end);
                    let olen = o.length();
                    if d <= JOINT_TOL.max(o.thickness * 0.25) && t > JOINT_TOL && t < olen - JOINT_TOL {
                        let ded = o.thickness / 2.0;
                        if ded > end_ded[end_idx].0 {
                            end_ded[end_idx] = (ded, format!("T-junction with wall {}", o.id));
                        }
                    }
                }
                // Column at the wall end.
                for c in &plan.columns {
                    let along = if w.is_horizontal() { c.width } else { c.depth };
                    let (t, d) = project(c.center, w.start, w.end);
                    let tp = if end_idx == 0 { t } else { len - t };
                    if d <= w.thickness / 2.0 + JOINT_TOL && tp.abs() <= along / 2.0 + JOINT_TOL {
                        let ded = (along / 2.0 + tp).clamp(0.0, len);
                        if ded > end_ded[end_idx].0 {
                            end_ded[end_idx] = (ded, format!("column {} at wall end", c.id));
                        }
                    }
                }
            }

            // Columns along the interior of the wall.
            for c in &plan.columns {
                let along = if w.is_horizontal() { c.width } else { c.depth };
                let (t, d) = project(c.center, w.start, w.end);
                if d <= w.thickness / 2.0 + JOINT_TOL && t - along / 2.0 > JOINT_TOL && t + along / 2.0 < len - JOINT_TOL
                {
                    interior.push(LengthDeduction { reason: format!("column {} within wall", c.id), length: along });
                }
            }

            // Crossing walls: count the shared block once (deduct from the thinner wall).
            for o in plan.walls.iter().filter(|o| o.id != w.id) {
                if let Some((t, u, _)) = segment_intersection(w.start, w.end, o.start, o.end) {
                    let interior_w = t > JOINT_TOL && t < len - JOINT_TOL;
                    let interior_o = u > JOINT_TOL && u < o.length() - JOINT_TOL;
                    let this_one_deducts = w.thickness < o.thickness || (w.thickness == o.thickness && w.id > o.id);
                    if interior_w && interior_o && this_one_deducts {
                        interior.push(LengthDeduction {
                            reason: format!("crossing with wall {}", o.id),
                            length: o.thickness,
                        });
                    }
                }
            }

            let mut deductions: Vec<LengthDeduction> = end_ded
                .into_iter()
                .filter(|(l, _)| *l > 0.0)
                .map(|(length, reason)| LengthDeduction { reason, length })
                .collect();
            deductions.extend(interior);
            let total: f64 = deductions.iter().map(|d| d.length).sum();
            WallMetrics {
                id: w.id.clone(),
                kind: w.kind,
                thickness: w.thickness,
                gross_length: len,
                net_length: (len - total).max(0.0),
                deductions,
            }
        })
        .collect()
}

/// Chain the external walls into a closed centre-line polygon, if they form one.
pub fn envelope_polygon(plan: &FloorPlan) -> Option<Vec<Point>> {
    let ext: Vec<_> = plan.walls.iter().filter(|w| w.kind == WallKind::External).collect();
    if ext.len() < 3 {
        return None;
    }
    let mut used = vec![false; ext.len()];
    used[0] = true;
    let start = ext[0].start;
    let mut poly = vec![start];
    let mut cur = ext[0].end;
    for _ in 1..ext.len() {
        let next = (0..ext.len()).find(|&k| !used[k] && (ext[k].start.dist(cur) < JOINT_TOL || ext[k].end.dist(cur) < JOINT_TOL))?;
        used[next] = true;
        poly.push(cur);
        cur = if ext[next].start.dist(cur) < JOINT_TOL { ext[next].end } else { ext[next].start };
    }
    (cur.dist(start) < JOINT_TOL).then_some(poly)
}

/// Centre point of an opening in plan.
pub fn opening_center(plan: &FloorPlan, opening_id: &str) -> Option<Point> {
    let o = plan.openings.iter().find(|o| o.id == opening_id)?;
    Some(plan.wall(&o.wall_id)?.at(o.position))
}

/// Total area of a closed polygon list helper (re-export for convenience).
pub fn polygon_area(poly: &[Point]) -> f64 {
    primitives::area(poly)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;

    fn wall(id: &str, a: (f64, f64), b: (f64, f64), t: f64, kind: WallKind) -> Wall {
        Wall { id: id.into(), start: Point::new(a.0, a.1), end: Point::new(b.0, b.1), thickness: t, kind, height: None }
    }

    /// 5 m × 4 m box (centre-lines) with one internal wall at x = 2.5.
    fn sample() -> FloorPlan {
        FloorPlan {
            id: "gf".into(),
            name: "Ground".into(),
            levels: 1,
            walls: vec![
                wall("w1", (0., 0.), (5., 0.), 0.23, WallKind::External),
                wall("w2", (5., 0.), (5., 4.), 0.23, WallKind::External),
                wall("w3", (5., 4.), (0., 4.), 0.23, WallKind::External),
                wall("w4", (0., 4.), (0., 0.), 0.23, WallKind::External),
                wall("w5", (2.5, 0.), (2.5, 4.), 0.115, WallKind::Partition),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn centre_line_with_t_junctions() {
        let m = analyze(&sample());
        let w5 = m.walls.iter().find(|w| w.id == "w5").unwrap();
        // 4.0 − 2 × 0.115 (half of 0.23 at each end)
        assert!((w5.net_length - 3.77).abs() < 1e-9, "{w5:?}");
        let ext: f64 = m.walls.iter().filter(|w| w.kind == WallKind::External).map(|w| w.net_length).sum();
        assert!((ext - 18.0).abs() < 1e-9);
        assert!(m.envelope_closed);
        assert!((m.external_face_length - (18.0 + 0.92)).abs() < 1e-9);
        // No rooms → built-up area = outer envelope 5.23 × 4.23.
        assert!((m.built_up_area - 5.23 * 4.23).abs() < 1e-9, "{}", m.built_up_area);
    }

    /// Columns shorten the masonry but not the built-up area.
    #[test]
    fn columns_do_not_change_built_up_area() {
        let mut p = sample();
        p.rooms = crate::detect_rooms(&p, &[]);
        let before = analyze(&p).built_up_area;
        assert!((before - 5.23 * 4.23).abs() < 1e-6, "{before}");
        p.columns.push(Column { id: "c".into(), center: Point::new(2.5, 0.0), width: 0.45, depth: 0.23 });
        assert!((analyze(&p).built_up_area - before).abs() < 1e-9);
    }

    /// A balcony with a 1 m parapet joined to the side of the house: the outer
    /// face is one outline, with the parapet stretches listed separately.
    #[test]
    fn outline_follows_a_balcony() {
        let mut p = sample();
        for (id, a, b) in [("b1", (5.0, 1.0), (6.5, 1.0)), ("b2", (6.5, 1.0), (6.5, 3.0)), ("b3", (6.5, 3.0), (5.0, 3.0))] {
            let mut w = wall(id, a, b, 0.1, WallKind::External);
            w.height = Some(1.0);
            p.walls.push(w);
        }
        let m = analyze(&p);
        // house 5.23 x 4.23, balcony projecting 1.435 m beyond the house face
        assert!((m.external_face_length - (2.0 * (5.23 + 4.23) + 2.0 * 1.435)).abs() < 1e-6, "{}", m.external_face_length);
        let low: f64 = m.low_external.iter().map(|x| x.0).sum();
        assert!((low - (2.0 * 1.435 + 2.1)).abs() < 1e-6, "{low}");
        assert!((m.outline_area - (5.23 * 4.23 + 1.435 * 2.1)).abs() < 1e-6, "{}", m.outline_area);
        assert!((m.external_thickness - 0.23).abs() < 1e-9);
    }

    #[test]
    fn columns_reduce_masonry_length() {
        let mut p = sample();
        p.columns.push(Column { id: "c1".into(), center: Point::new(0., 0.), width: 0.23, depth: 0.45 });
        p.columns.push(Column { id: "c2".into(), center: Point::new(2.5, 4.0), width: 0.3, depth: 0.3 });
        let m = analyze(&p);
        let w1 = m.walls.iter().find(|w| w.id == "w1").unwrap();
        assert!((w1.net_length - (5.0 - 0.115)).abs() < 1e-9, "{w1:?}");
        let w4 = m.walls.iter().find(|w| w.id == "w4").unwrap();
        assert!((w4.net_length - (4.0 - 0.225)).abs() < 1e-9, "{w4:?}");
        let w3 = m.walls.iter().find(|w| w.id == "w3").unwrap();
        assert!((w3.net_length - (5.0 - 0.3)).abs() < 1e-9, "{w3:?}");
        // w5 top end: column half-depth 0.15 beats T-junction 0.115.
        let w5 = m.walls.iter().find(|w| w.id == "w5").unwrap();
        assert!((w5.net_length - (4.0 - 0.115 - 0.15)).abs() < 1e-9, "{w5:?}");
    }
}
