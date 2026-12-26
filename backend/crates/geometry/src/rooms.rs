//! Automatic room detection: the wall centre-lines are turned into a planar
//! graph, every enclosed face is found by half-edge traversal, and each face
//! is offset inwards by half of each bounding wall's thickness to give the
//! finished (carpet) room polygon.

use std::collections::{HashMap, HashSet};

use crate::analysis::JOINT_TOL;
use crate::model::{FloorPlan, Room, RoomKind};
use crate::primitives::{Point, centroid, line_intersection, point_in_polygon, project, segment_intersection, signed_area};

/// Smallest enclosed face that is reported as a room (m², centre-line).
const MIN_FACE_AREA: f64 = 0.20;

#[derive(Clone, Copy)]
struct Edge {
    a: usize,
    b: usize,
    t: f64,
    /// Own height of a low wall (parapet), else `None`.
    low: Option<f64>,
}

/// Detect rooms from the walls of `plan`.
///
/// `labels` are text labels from the drawing (position + text, e.g. "BED ROOM
/// 3.0 x 3.6"); a label inside a detected face names the room and sets its
/// kind. Existing rooms whose centroid falls inside a face keep their name/kind.
pub fn detect_rooms(plan: &FloorPlan, labels: &[(Point, String)]) -> Vec<Room> {
    let (nodes, edges) = build_graph(plan);
    let edges = prune_dangling(&nodes, edges);
    let faces = find_faces(&nodes, &edges).0;

    let mut rooms: Vec<Room> = Vec::new();
    // a new room never takes the id or the number of one that is already there
    let mut ids: HashSet<String> = plan.rooms.iter().map(|r| r.id.clone()).collect();
    let mut names: HashSet<String> = plan.rooms.iter().map(|r| r.name.clone()).collect();
    let free = |used: &mut HashSet<String>, prefix: &str| {
        let v = (1..).map(|n| format!("{prefix}{n}")).find(|v| !used.contains(v)).unwrap();
        used.insert(v.clone());
        v
    };
    for (poly_nodes, thick) in faces {
        let centre: Vec<Point> = poly_nodes.iter().map(|&n| nodes[n]).collect();
        if signed_area(&centre) < MIN_FACE_AREA {
            continue;
        }
        let inner = inset(&centre, &thick);
        if inner.len() < 3 || signed_area(&inner) <= 0.0 {
            continue;
        }

        let existing = plan.rooms.iter().find(|r| point_in_polygon(centroid(&r.polygon), &centre) && !rooms.iter().any(|done| done.id == r.id));
        // An open-plan space can carry several labels ("LIVING", "DINING"): name it by all of them.
        let mut found: Vec<String> = Vec::new();
        for (_, s) in labels.iter().filter(|(p, _)| point_in_polygon(*p, &centre)) {
            let l = clean_label(s);
            if !l.is_empty() && !found.iter().any(|f| f.eq_ignore_ascii_case(&l)) {
                found.push(l);
            }
        }
        // the main use first: living over dining, any named room over an unnamed one
        found.sort_by_key(|l| match RoomKind::from_label(l) {
            RoomKind::Living => 0,
            RoomKind::Bedroom => 1,
            RoomKind::Kitchen => 2,
            // furniture or a corner of the room, not its main use
            RoomKind::Study | RoomKind::Store | RoomKind::Pooja | RoomKind::Utility => 4,
            RoomKind::Other => 5,
            _ => 3,
        });
        let label = (!found.is_empty()).then(|| found.join(" / "));
        let label_kind = found.first().map(|l| RoomKind::from_label(l)).unwrap_or(RoomKind::Other);
        let (name, kind) = match (existing, label) {
            // Keep a type the user chose; infer one from the name when it is still "other".
            (Some(r), _) if r.kind != RoomKind::Other => (r.name.clone(), r.kind),
            // the name we gave it says nothing about its use ("ROOM 1" written on a drawing does)
            (Some(r), _) if r.name.strip_prefix("Room ").is_some_and(|n| n.parse::<u32>().is_ok()) => (r.name.clone(), RoomKind::Other),
            (Some(r), l) => {
                let kind = match RoomKind::from_label(&r.name) {
                    RoomKind::Other if l.is_some() => label_kind,
                    RoomKind::Other => RoomKind::Other,
                    k => k,
                };
                (r.name.clone(), kind)
            }
            (None, Some(l)) => (l, label_kind),
            (None, None) => (free(&mut names, "Room "), RoomKind::Other),
        };
        let id = existing.map(|r| r.id.clone()).unwrap_or_else(|| free(&mut ids, "r"));
        rooms.push(Room { id, name, kind, polygon: inner });
    }
    rooms
}

/// Find the rooms of plans that have walls but no rooms yet, so nobody has to
/// press "Detect rooms" before a calculation. Returns what was assumed.
pub fn complete_rooms(plans: &mut [FloorPlan]) -> Vec<shared::Issue> {
    let mut issues = Vec::new();
    for p in plans.iter_mut().filter(|p| p.rooms.is_empty() && !p.walls.is_empty()) {
        p.rooms = detect_rooms(p, &[]);
        if p.rooms.is_empty() {
            continue; // validate_plan reports it
        }
        let guessed = guess_room_kinds(p);
        issues.push(shared::Issue::warn(
            "plan.rooms_detected",
            format!(
                "Plan '{}': no rooms were marked, so {} found from the walls {} used.{} Name them in the plan editor so toilets, kitchens and balconies get the right finishes.",
                p.name,
                if p.rooms.len() == 1 { "the 1 room".into() } else { format!("the {} rooms", p.rooms.len()) },
                if p.rooms.len() == 1 { "was" } else { "were" },
                if guessed > 0 { " Room types were guessed from their size and doors." } else { "" },
            ),
        ));
    }
    issues
}

/// Propose room types when a plan names none of its rooms (only unnamed rooms
/// and balconies). Sizes are those usual in Indian homes. Returns how many
/// rooms were given a type; the caller must tell the user these are guesses.
pub fn guess_room_kinds(plan: &mut FloorPlan) -> usize {
    use crate::model::OpeningKind;
    let auto = |r: &Room| r.kind == RoomKind::Other && r.name.starts_with("Room ");
    if !plan.rooms.iter().all(|r| auto(r) || r.kind == RoomKind::Balcony) || plan.rooms.iter().filter(|r| auto(r)).count() < 4 {
        return 0;
    }
    let n = plan.rooms.len();
    // rooms joined by a doorway, and rooms with a door to the outside
    let (mut links, mut entrance) = (vec![Vec::new(); n], vec![false; n]);
    for o in plan.openings.iter().filter(|o| matches!(o.kind, OpeningKind::Door | OpeningKind::Opening | OpeningKind::SlidingDoor)) {
        let Some(w) = plan.wall(&o.wall_id) else { continue };
        let (c, d) = (w.at(o.position), w.dir().perp().scale(w.thickness / 2.0 + 0.15));
        let at = |p: Point| plan.rooms.iter().position(|r| point_in_polygon(p, &r.polygon));
        match (at(c.add(d)), at(c.sub(d))) {
            (Some(a), Some(b)) if a != b => {
                links[a].push((b, o.width));
                links[b].push((a, o.width));
            }
            (Some(a), None) | (None, Some(a)) if o.width <= 1.5 => entrance[a] = true,
            _ => {}
        }
    }
    let area: Vec<f64> = plan.rooms.iter().map(Room::area).collect();
    // A home: warehouses, offices and halls are left alone.
    if area.iter().sum::<f64>() > 400.0 || area.iter().any(|a| *a > 80.0) {
        return 0;
    }
    let mut kind: Vec<Option<RoomKind>> = plan.rooms.iter().map(|r| (!auto(r)).then_some(r.kind)).collect();
    let free = |kind: &[Option<RoomKind>], i: usize| kind[i].is_none();
    let largest = |ok: &dyn Fn(usize) -> bool| (0..n).filter(|&i| ok(i)).max_by(|&a, &b| area[a].total_cmp(&area[b]));
    let Some(living) = largest(&|i| free(&kind, i) && entrance[i] && area[i] >= 9.0).or_else(|| largest(&|i| free(&kind, i))) else { return 0 };
    kind[living] = Some(RoomKind::Living);
    // small spaces: a passage has doors to two or more rooms, a toilet has one
    for i in 0..n {
        if free(&kind, i) && area[i] < 5.5 {
            if links[i].len() >= 2 && area[i] >= 0.9 {
                kind[i] = Some(RoomKind::Passage);
            } else if (1.8..5.0).contains(&area[i]) && links[i].iter().all(|l| l.1 <= 1.0) {
                kind[i] = Some(RoomKind::Toilet);
            }
        }
    }
    // kitchen: the smallest room opening off the living room, a wide opening first
    let kitchen = (0..n)
        .filter(|&i| free(&kind, i) && (3.5..=14.0).contains(&area[i]) && links[i].iter().any(|l| l.0 == living))
        .min_by(|&a, &b| {
            let wide = |i: usize| links[i].iter().any(|l| l.0 == living && l.1 > 1.25);
            wide(b).cmp(&wide(a)).then(area[a].total_cmp(&area[b]))
        });
    if let Some(k) = kitchen {
        kind[k] = Some(RoomKind::Kitchen);
        // the balcony behind the kitchen is the wash area
        let poly = plan.rooms[k].polygon.clone();
        let touches = |r: &Room| (0..r.polygon.len()).any(|i| {
            let m = r.polygon[i].add(r.polygon[(i + 1) % r.polygon.len()]).scale(0.5);
            crate::primitives::dist_to_polygon_boundary(m, &poly) <= 0.3
        });
        if let Some(u) = (0..n).find(|&i| plan.rooms[i].kind == RoomKind::Balcony && area[i] <= 6.0 && !links[i].iter().any(|l| l.0 == living) && touches(&plan.rooms[i])) {
            kind[u] = Some(RoomKind::Utility);
        }
    }
    for i in 0..n {
        if free(&kind, i) && area[i] >= 7.0 {
            kind[i] = Some(RoomKind::Bedroom);
        }
    }
    let label = |k: RoomKind| match k {
        RoomKind::Living => "Living / Dining",
        RoomKind::Bedroom => "Bedroom",
        RoomKind::Toilet => "Toilet",
        RoomKind::Kitchen => "Kitchen",
        RoomKind::Utility => "Utility",
        _ => "Passage",
    };
    let mut done = 0;
    for i in 0..n {
        let Some(k) = kind[i].filter(|k| *k != plan.rooms[i].kind) else { continue };
        let (total, nth) = (kind.iter().filter(|x| **x == Some(k)).count(), kind[..=i].iter().filter(|x| **x == Some(k)).count());
        plan.rooms[i].kind = k;
        plan.rooms[i].name = if total > 1 { format!("{} {nth}", label(k)) } else { label(k).to_string() };
        done += 1;
    }
    done
}

pub(crate) fn clean_label(s: &str) -> String {
    // Keep names such as "BEDROOM 2" but drop dimension text such as
    // "3000 X 3600" or "10'0\" x 12'0\"".
    let first_line = s.lines().next().unwrap_or(s).trim();
    let mut keep: Vec<&str> = Vec::new();
    let tokens: Vec<&str> = first_line.split_whitespace().collect();
    for (i, tok) in tokens.iter().enumerate() {
        let starts_numeric = tok.chars().next().is_some_and(|c| c.is_ascii_digit());
        let rest = tokens[i..].join(" ");
        let is_dimension = starts_numeric && (rest.contains(['x', 'X', '×', '\'', '"']) || tok.len() >= 3);
        if is_dimension {
            break;
        }
        keep.push(tok);
    }
    let t = keep.join(" ");
    let t = t.trim().trim_end_matches(['-', ':', '(']).trim();
    if t.is_empty() { first_line.to_string() } else { t.to_string() }
}

#[cfg(test)]
#[test]
fn indian_room_names() {
    for (l, k) in [
        ("WASHROOM", RoomKind::Toilet), ("WASH AREA", RoomKind::Utility), ("MASTER BED BALCONY", RoomKind::Balcony), ("GUEST PARKING", RoomKind::Parking),
        ("SITTING", RoomKind::Living), ("SIT OUT", RoomKind::Verandah), ("VISITORS", RoomKind::Other), ("M.BED", RoomKind::Bedroom), ("GUEST TOILET", RoomKind::Toilet),
    ] {
        assert_eq!(RoomKind::from_label(l), k, "{l}");
    }
}

#[cfg(test)]
#[test]
fn label_cleaning() {
    assert_eq!(clean_label("BED ROOM\n3000 X 3600"), "BED ROOM");
    assert_eq!(clean_label("BEDROOM 2"), "BEDROOM 2");
    assert_eq!(clean_label("KITCHEN 10'0\" x 8'0\""), "KITCHEN");
    assert_eq!(clean_label("M.BED 3.6X4.2"), "M.BED");
}

fn node_id(nodes: &mut Vec<Point>, p: Point) -> usize {
    if let Some(i) = nodes.iter().position(|n| n.dist(p) <= JOINT_TOL) {
        return i;
    }
    nodes.push(p);
    nodes.len() - 1
}

fn build_graph(plan: &FloorPlan) -> (Vec<Point>, Vec<Edge>) {
    let mut nodes: Vec<Point> = Vec::new();
    let mut edges: Vec<Edge> = Vec::new();
    let mut seen: HashSet<(usize, usize)> = HashSet::new();

    for w in &plan.walls {
        let len = w.length();
        if len <= JOINT_TOL {
            continue;
        }
        let mut cuts: Vec<f64> = vec![0.0, len];
        for o in plan.walls.iter().filter(|o| o.id != w.id) {
            // Other wall's ends touching this wall's interior (T-junctions).
            for p in [o.start, o.end] {
                let (t, d) = project(p, w.start, w.end);
                if d <= JOINT_TOL.max(w.thickness * 0.25) && t > JOINT_TOL && t < len - JOINT_TOL {
                    cuts.push(t);
                }
            }
            if let Some((t, _, _)) = segment_intersection(w.start, w.end, o.start, o.end) {
                if t > JOINT_TOL && t < len - JOINT_TOL {
                    cuts.push(t);
                }
            }
        }
        cuts.sort_by(|a, b| a.partial_cmp(b).unwrap());
        cuts.dedup_by(|a, b| (*a - *b).abs() <= JOINT_TOL);
        for pair in cuts.windows(2) {
            let a = node_id(&mut nodes, w.at(pair[0]));
            let b = node_id(&mut nodes, w.at(pair[1]));
            if a == b {
                continue;
            }
            let key = (a.min(b), a.max(b));
            if seen.insert(key) {
                edges.push(Edge { a, b, t: w.thickness, low: w.height });
            }
        }
    }
    (nodes, edges)
}

fn prune_dangling(nodes: &[Point], mut edges: Vec<Edge>) -> Vec<Edge> {
    loop {
        let mut deg = vec![0usize; nodes.len()];
        for e in &edges {
            deg[e.a] += 1;
            deg[e.b] += 1;
        }
        let before = edges.len();
        edges.retain(|e| deg[e.a] > 1 && deg[e.b] > 1);
        if edges.len() == before {
            return edges;
        }
    }
}

/// The outer outline of the building.
#[derive(Debug, Clone, Default)]
pub(crate) struct Outline {
    /// Length along the outer wall faces, m.
    pub face_length: f64,
    /// Area inside the outer wall faces, m².
    pub area: f64,
    /// Stretches with their own height (parapets): (length, height).
    pub low: Vec<(f64, f64)>,
}

/// Trace the outside of the wall network. `None` when no walls close a space.
pub(crate) fn outline(plan: &FloorPlan) -> Option<Outline> {
    let (nodes, edges) = build_graph(plan);
    let edges = prune_dangling(&nodes, edges);
    let mut loops: Vec<(Vec<Point>, Vec<f64>, Vec<Option<f64>>)> = find_faces(&nodes, &edges)
        .1
        .into_iter()
        .map(|(n, t)| {
            let low = (0..n.len())
                .map(|i| {
                    let (a, b) = (n[i], n[(i + 1) % n.len()]);
                    edges.iter().find(|e| (e.a, e.b) == (a, b) || (e.a, e.b) == (b, a)).and_then(|e| e.low)
                })
                .collect();
            (n.iter().map(|&k| nodes[k]).collect::<Vec<_>>(), t, low)
        })
        .collect();
    loops.sort_by(|a, b| signed_area(&a.0).total_cmp(&signed_area(&b.0))); // clockwise: the biggest first
    let mut out = Outline::default();
    let mut taken: Vec<Vec<Point>> = Vec::new();
    for (poly, t, low) in loops {
        // a loop standing inside another one is not outside
        if taken.iter().any(|o| point_in_polygon(poly[0], o)) {
            continue;
        }
        let n = poly.len();
        // clockwise, so the "inward" side of `inset` is the outside of the building
        let side = |i: usize| {
            let d = poly[(i + 1) % n].sub(poly[i]).unit();
            (poly[i].add(d.perp().scale(t[i] / 2.0)), d)
        };
        let corners: Vec<Point> = (0..n)
            .map(|i| {
                let ((p, d), (q, e)) = (side((i + n - 1) % n), side(i));
                match line_intersection(p, d, q, e) {
                    Some(x) if d.cross(e).abs() > 1e-3 => x,
                    _ => q,
                }
            })
            .collect();
        for i in 0..n {
            let l = corners[i].dist(corners[(i + 1) % n]);
            out.face_length += l;
            if let Some(h) = low[i] {
                out.low.push((l, h));
            }
        }
        out.area += signed_area(&corners).abs();
        taken.push(poly);
    }
    (!taken.is_empty()).then_some(out)
}

type Faces = Vec<(Vec<usize>, Vec<f64>)>;

/// Every face as (node loop, thickness of edge i→i+1): the enclosed spaces,
/// and the outer sides of the wall network (clockwise).
fn find_faces(nodes: &[Point], edges: &[Edge]) -> (Faces, Faces) {
    let mut adj: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut thick: HashMap<(usize, usize), f64> = HashMap::new();
    for e in edges {
        adj.entry(e.a).or_default().push(e.b);
        adj.entry(e.b).or_default().push(e.a);
        thick.insert((e.a, e.b), e.t);
        thick.insert((e.b, e.a), e.t);
    }
    let angle = |from: usize, to: usize| {
        let d = nodes[to].sub(nodes[from]);
        d.y.atan2(d.x)
    };
    for (n, list) in adj.iter_mut() {
        list.sort_by(|&a, &b| angle(*n, a).partial_cmp(&angle(*n, b)).unwrap());
    }

    let mut visited: HashSet<(usize, usize)> = HashSet::new();
    let mut faces = Vec::new();
    let mut outer = Vec::new();
    for e in edges {
        for (u0, v0) in [(e.a, e.b), (e.b, e.a)] {
            if visited.contains(&(u0, v0)) {
                continue;
            }
            let (mut u, mut v) = (u0, v0);
            let mut loop_nodes = Vec::new();
            let mut loop_t = Vec::new();
            let mut guard = 0;
            loop {
                visited.insert((u, v));
                loop_nodes.push(u);
                loop_t.push(thick[&(u, v)]);
                // Next half-edge: turn to the neighbour clockwise-next from u around v.
                let list = &adj[&v];
                let k = list.iter().position(|&x| x == u).unwrap();
                let w = list[(k + list.len() - 1) % list.len()];
                u = v;
                v = w;
                guard += 1;
                if (u, v) == (u0, v0) || guard > edges.len() * 2 + 2 {
                    break;
                }
            }
            let poly: Vec<Point> = loop_nodes.iter().map(|&n| nodes[n]).collect();
            if signed_area(&poly) > 0.0 {
                faces.push((loop_nodes, loop_t));
            } else {
                outer.push((loop_nodes, loop_t));
            }
        }
    }
    (faces, outer)
}

/// Offset a CCW polygon inwards; edge `i` (p[i]→p[i+1]) moves by `t[i] / 2`.
fn inset(poly: &[Point], t: &[f64]) -> Vec<Point> {
    let n = poly.len();
    let line = |i: usize| {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let d = b.sub(a).unit();
        (a.add(d.perp().scale(t[i] / 2.0)), d)
    };
    let mut out: Vec<Point> = Vec::with_capacity(n);
    for i in 0..n {
        let (p_prev, d_prev) = line((i + n - 1) % n);
        let (p_cur, d_cur) = line(i);
        match line_intersection(p_prev, d_prev, p_cur, d_cur) {
            Some(x) if d_prev.cross(d_cur).abs() > 1e-6 => out.push(x),
            _ => out.push(p_cur), // collinear: the vertex just shifts
        }
    }
    // Remove consecutive duplicates created by collinear vertices.
    out.dedup_by(|a, b| a.dist(*b) < 1e-6);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;
    use crate::primitives::area;

    fn wall(id: &str, a: (f64, f64), b: (f64, f64), t: f64) -> Wall {
        Wall { id: id.into(), start: Point::new(a.0, a.1), end: Point::new(b.0, b.1), thickness: t, kind: WallKind::External, height: None }
    }

    /// A drawn plan nobody ran "Detect rooms" on still gets its rooms, once.
    #[test]
    fn rooms_are_completed_when_missing() {
        let w = |id: &str, a: (f64, f64), b: (f64, f64), kind| crate::Wall { id: id.into(), start: Point::new(a.0, a.1), end: Point::new(b.0, b.1), thickness: 0.2, kind, height: None };
        use crate::WallKind::*;
        let mut plans = vec![FloorPlan {
            id: "p".into(),
            name: "GF".into(),
            levels: 1,
            walls: vec![
                w("a", (0., 0.), (6., 0.), External),
                w("b", (6., 0.), (6., 4.), External),
                w("c", (6., 4.), (0., 4.), External),
                w("d", (0., 4.), (0., 0.), External),
                w("e", (3., 0.), (3., 4.), Internal),
            ],
            ..Default::default()
        }];
        // without rooms the built-up area is still the outline, 6.2 × 4.2 m
        assert!((crate::analyze(&plans[0]).built_up_area - 26.04).abs() < 0.01);
        assert_eq!(complete_rooms(&mut plans).len(), 1);
        assert_eq!(plans[0].rooms.len(), 2);
        assert!((crate::analyze(&plans[0]).built_up_area - 26.04).abs() < 0.01);
        assert!(complete_rooms(&mut plans).is_empty());
        // walls moved in after the rooms were made: say so
        plans[0].walls[1].start.x = 4.0;
        plans[0].walls[1].end.x = 4.0;
        plans[0].walls[0].end.x = 4.0;
        plans[0].walls[2].start.x = 4.0;
        assert!(crate::validate_plan(&plans[0]).iter().any(|i| i.code == "plan.rooms_beyond_walls"));
    }

    #[test]
    fn two_rooms_from_box_and_partition() {
        let plan = FloorPlan {
            id: "f".into(),
            name: "f".into(),
            levels: 1,
            walls: vec![
                wall("w1", (0., 0.), (5., 0.), 0.2),
                wall("w2", (5., 0.), (5., 4.), 0.2),
                wall("w3", (5., 4.), (0., 4.), 0.2),
                wall("w4", (0., 4.), (0., 0.), 0.2),
                wall("w5", (2.5, 0.), (2.5, 4.), 0.1),
                // a dangling stub wall must not create a room
                wall("w6", (4.0, 4.0), (4.0, 3.0), 0.1),
            ],
            ..Default::default()
        };
        let labels = vec![(Point::new(1.0, 2.0), "BED ROOM\n3000 X 3600".to_string())];
        let mut rooms = detect_rooms(&plan, &labels);
        rooms.sort_by(|a, b| a.polygon[0].x.partial_cmp(&b.polygon[0].x).unwrap());
        assert_eq!(rooms.len(), 2, "{rooms:#?}");
        // left room: x 0.1..2.45, y 0.1..3.9  → 2.35 × 3.8
        let a = area(&rooms.iter().find(|r| r.kind == RoomKind::Bedroom).unwrap().polygon);
        assert!((a - 2.35 * 3.8).abs() < 1e-6, "{a}");
        assert_eq!(rooms.iter().find(|r| r.kind == RoomKind::Bedroom).unwrap().name, "BED ROOM");
    }

    /// A wall drawn through a room, or a room added beside it, never gives two
    /// rooms the same id or name.
    #[test]
    fn new_rooms_get_ids_and_names_of_their_own() {
        let mut plan = FloorPlan {
            walls: vec![
                wall("w1", (0., 0.), (5., 0.), 0.2),
                wall("w2", (5., 0.), (5., 4.), 0.2),
                wall("w3", (5., 4.), (0., 4.), 0.2),
                wall("w4", (0., 4.), (0., 0.), 0.2),
            ],
            ..Default::default()
        };
        plan.rooms = detect_rooms(&plan, &[]);
        assert_eq!(plan.rooms.len(), 1);
        for (id, x) in [("w5", 2.0), ("w6", 3.0), ("w7", 1.0)] {
            plan.walls.push(wall(id, (x, 0.), (x, 4.), 0.1));
            let before: Vec<String> = plan.rooms.iter().map(|r| r.id.clone()).collect();
            plan.rooms = detect_rooms(&plan, &[]);
            assert_eq!(plan.rooms.len(), before.len() + 1);
            assert!(plan.rooms.iter().all(|r| r.kind == RoomKind::Other), "{:?}", plan.rooms);
            let ids: HashSet<&str> = plan.rooms.iter().map(|r| r.id.as_str()).collect();
            let names: HashSet<&str> = plan.rooms.iter().map(|r| r.name.as_str()).collect();
            assert_eq!((ids.len(), names.len()), (plan.rooms.len(), plan.rooms.len()), "{:?}", plan.rooms);
        }
    }

    /// Re-detecting rooms keeps names; a room still typed "other" gets its type
    /// from its name, while a type the user chose is never overridden.
    #[test]
    fn redetect_infers_kind_from_name_but_keeps_explicit_kind() {
        let sq = |x: f64, y: f64| vec![Point::new(x - 0.1, y - 0.1), Point::new(x + 0.1, y - 0.1), Point::new(x + 0.1, y + 0.1), Point::new(x - 0.1, y + 0.1)];
        let plan = FloorPlan {
            walls: vec![
                wall("w1", (0., 0.), (5., 0.), 0.2),
                wall("w2", (5., 0.), (5., 4.), 0.2),
                wall("w3", (5., 4.), (0., 4.), 0.2),
                wall("w4", (0., 4.), (0., 0.), 0.2),
                wall("w5", (2.5, 0.), (2.5, 4.), 0.1),
            ],
            rooms: vec![
                Room { id: "a".into(), name: "Kitchen".into(), kind: RoomKind::Other, polygon: sq(1.0, 2.0) },
                Room { id: "b".into(), name: "Kids room".into(), kind: RoomKind::Study, polygon: sq(4.0, 2.0) },
            ],
            ..Default::default()
        };
        let rooms = detect_rooms(&plan, &[]);
        let by = |id: &str| rooms.iter().find(|r| r.id == id).unwrap();
        assert_eq!((by("a").name.as_str(), by("a").kind), ("Kitchen", RoomKind::Kitchen));
        assert_eq!((by("b").name.as_str(), by("b").kind), ("Kids room", RoomKind::Study));
    }
}
