//! Drawing-layout analysis that does not trust layer names:
//!
//! - [`wall_score`]: how wall-like a layer's geometry is – the length of
//!   segments that have a parallel partner 60–620 mm away (two faces of a
//!   wall). Hatching, hanger symbols, dimensions and furniture score low.
//! - [`parts`]: separate drawings in one file (several floors or options
//!   side by side, copies of the unit), plus stray far-away objects.

use geometry::Point;

use crate::Seg;

/// Minimum segment length considered as a wall face (m).
const MIN_FACE: f64 = 0.3;
const MIN_GAP: f64 = 0.06;
const MAX_GAP: f64 = 0.62;
/// sin(3°): segments within 3° are parallel.
const PARALLEL: f64 = 0.0523;
/// Above this many segments a layer is not scored pairwise (too slow); the caller falls back to names.
pub const MAX_SCORED: usize = 12_000;

#[derive(Debug, Clone, Copy, Default)]
pub struct WallScore {
    /// Total length of segments ≥ 0.3 m (m).
    pub total: f64,
    /// Length of those segments that have a wall-face partner (m).
    pub paired: f64,
}

impl WallScore {
    pub fn ratio(&self) -> f64 {
        if self.total > 0.0 { self.paired / self.total } else { 0.0 }
    }
    /// Looks like a wall layer.
    pub fn is_wall_like(&self) -> bool {
        self.paired >= 3.0 && self.ratio() >= 0.45
    }
}

fn len(s: &Seg) -> f64 {
    s.a.dist(s.b)
}

/// If `t` runs parallel to `s` and overlaps it along its length: the signed
/// perpendicular distance of `t` from `s`'s line.
fn parallel_offset(s: &Seg, t: &Seg) -> Option<f64> {
    let (ls, lt) = (len(s), len(t));
    let (ux, uy) = ((s.b.x - s.a.x) / ls, (s.b.y - s.a.y) / ls);
    let (vx, vy) = ((t.b.x - t.a.x) / lt, (t.b.y - t.a.y) / lt);
    if (ux * vy - uy * vx).abs() > PARALLEL {
        return None;
    }
    let mx = (t.a.x + t.b.x) / 2.0 - s.a.x;
    let my = (t.a.y + t.b.y) / 2.0 - s.a.y;
    let d = ux * my - uy * mx;
    if d.abs() > MAX_GAP {
        return None;
    }
    let p = |q: Point| (q.x - s.a.x) * ux + (q.y - s.a.y) * uy;
    let (p0, p1) = (p(t.a).min(p(t.b)), p(t.a).max(p(t.b)));
    let overlap = p1.min(ls) - p0.max(0.0);
    (overlap >= MIN_FACE.min(0.5 * ls.min(lt))).then_some(d)
}

/// Direction (degrees, 0–90) that most of the length runs along, modulo 90°:
/// a plan's walls run along two square directions.
pub fn main_axis(segs: &[Seg]) -> f64 {
    let mut bins = [0.0f64; 90];
    for s in segs {
        let l = len(s);
        if l < MIN_FACE {
            continue;
        }
        let a = (s.b.y - s.a.y).atan2(s.b.x - s.a.x).to_degrees().rem_euclid(90.0);
        bins[(a.round() as usize) % 90] += l;
    }
    (0..90).max_by(|&i, &j| bins[i].partial_cmp(&bins[j]).unwrap()).unwrap_or(0) as f64
}

/// Share of the length (segments ≥ 0.3 m) within 3° of `axis` or square to it.
pub fn axis_share(segs: &[Seg], axis: f64) -> f64 {
    let (mut on, mut total) = (0.0, 0.0);
    for s in segs {
        let l = len(s);
        if l < MIN_FACE {
            continue;
        }
        total += l;
        let a = (s.b.y - s.a.y).atan2(s.b.x - s.a.x).to_degrees().rem_euclid(90.0);
        let d = (a - axis).rem_euclid(90.0);
        if d.min(90.0 - d) <= 3.0 {
            on += l;
        }
    }
    if total > 0.0 { on / total } else { 0.0 }
}

/// Share of the length that belongs to small separate objects (lines joined
/// end to end within 5 cm, whole group under 2.6 m across): beds, sofas, cars'
/// parts and fixtures rather than a wall network.
pub fn small_object_share(segs: &[Seg]) -> f64 {
    let n = segs.len();
    if n == 0 {
        return 0.0;
    }
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    let cell = 0.05;
    let mut grid: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
    for (i, s) in segs.iter().enumerate() {
        for p in [s.a, s.b] {
            let k = ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if let Some(v) = grid.get(&(k.0 + dx, k.1 + dy)) {
                        for &j in v {
                            let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                            if a != b {
                                parent[a] = b;
                            }
                        }
                    }
                }
            }
            grid.entry(k).or_default().push(i);
        }
    }
    let mut boxes: std::collections::HashMap<usize, (f64, f64, f64, f64, f64)> = std::collections::HashMap::new();
    for (i, s) in segs.iter().enumerate() {
        let r = find(&mut parent, i);
        let e = boxes.entry(r).or_insert((f64::MAX, f64::MAX, f64::MIN, f64::MIN, 0.0));
        for p in [s.a, s.b] {
            e.0 = e.0.min(p.x);
            e.1 = e.1.min(p.y);
            e.2 = e.2.max(p.x);
            e.3 = e.3.max(p.y);
        }
        e.4 += len(s);
    }
    let total: f64 = boxes.values().map(|b| b.4).sum();
    let small: f64 = boxes.values().filter(|b| (b.2 - b.0).max(b.3 - b.1) < 2.6).map(|b| b.4).sum();
    if total > 0.0 { small / total } else { 0.0 }
}

/// Neighbour flags for a face: (has a wall-face partner, close line on the left, close line on the right).
#[derive(Default, Clone, Copy)]
struct Near {
    partner: bool,
    left: bool,
    right: bool,
}

impl Near {
    fn add(&mut self, d: f64) {
        if (MIN_GAP..=MAX_GAP).contains(&d.abs()) {
            self.partner = true;
        } else if d.abs() < 0.045 && d.abs() > 0.004 {
            if d > 0.0 { self.left = true } else { self.right = true }
        }
    }
    /// A wall face has a partner, and is not one of a stack of closely spaced
    /// lines (hatching, hanger symbols, steps) – those have close lines on both sides.
    fn is_face(&self) -> bool {
        self.partner && !(self.left && self.right)
    }
}

/// Score a layer's segments (already in metres).
pub fn wall_score(segs: &[Seg]) -> WallScore {
    let faces: Vec<&Seg> = segs.iter().filter(|s| len(s) >= MIN_FACE).collect();
    let mut score = WallScore { total: faces.iter().map(|s| len(s)).sum(), paired: 0.0 };
    if faces.len() > MAX_SCORED {
        return score;
    }
    // Bucket by a coarse grid of the bounding box so only nearby segments are compared.
    let cell = 2.0;
    let key = |x: f64, y: f64| ((x / cell).floor() as i64, (y / cell).floor() as i64);
    let mut grid: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
    for (i, s) in faces.iter().enumerate() {
        let (x0, x1) = (s.a.x.min(s.b.x) - MAX_GAP, s.a.x.max(s.b.x) + MAX_GAP);
        let (y0, y1) = (s.a.y.min(s.b.y) - MAX_GAP, s.a.y.max(s.b.y) + MAX_GAP);
        let (k0, k1) = (key(x0, y0), key(x1, y1));
        // Very long segments span many cells; cap the cells registered.
        if (k1.0 - k0.0 + 1) * (k1.1 - k0.1 + 1) > 400 {
            grid.entry((i64::MIN, i64::MIN)).or_default().push(i);
            continue;
        }
        for gx in k0.0..=k1.0 {
            for gy in k0.1..=k1.1 {
                grid.entry((gx, gy)).or_default().push(i);
            }
        }
    }
    let long: Vec<usize> = grid.get(&(i64::MIN, i64::MIN)).cloned().unwrap_or_default();
    for (i, s) in faces.iter().enumerate() {
        let (cx, cy) = ((s.a.x + s.b.x) / 2.0, (s.a.y + s.b.y) / 2.0);
        let (gx, gy) = key(cx, cy);
        let mut near = Near::default();
        let mut seen = std::collections::HashSet::new();
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(list) = grid.get(&(gx + dx, gy + dy)) {
                    for &j in list {
                        if j != i && seen.insert(j) {
                            if let Some(d) = parallel_offset(s, faces[j]) {
                                near.add(d);
                            }
                        }
                    }
                }
            }
        }
        for &j in &long {
            if j != i && seen.insert(j) {
                if let Some(d) = parallel_offset(s, faces[j]) {
                    near.add(d);
                }
            }
        }
        if !near.partner && len(s) > 2.0 * cell {
            // a long face may have partners registered far from its midpoint
            for (j, t) in faces.iter().enumerate() {
                if j != i && !seen.contains(&j) {
                    if let Some(d) = parallel_offset(s, t) {
                        near.add(d);
                    }
                }
            }
        }
        if near.is_face() {
            score.paired += len(s);
        }
    }
    score
}

/// Drop lines that belong to a stack of closely spaced parallel lines
/// (hatching, hanger symbols, stair treads): they have another line under
/// 45 mm away on *both* sides. Wall faces never do.
pub fn drop_stacks(segs: Vec<Seg>) -> Vec<Seg> {
    let cell = 1.0;
    let key = |x: f64, y: f64| ((x / cell).floor() as i64, (y / cell).floor() as i64);
    let mut grid: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
    for (i, s) in segs.iter().enumerate() {
        let m = (s.a.x + s.b.x) / 2.0;
        let n = (s.a.y + s.b.y) / 2.0;
        grid.entry(key(m, n)).or_default().push(i);
    }
    let keep: Vec<bool> = segs
        .iter()
        .enumerate()
        .map(|(i, s)| {
            if len(s) > 3.0 {
                return true; // long lines are not symbols
            }
            let (gx, gy) = key((s.a.x + s.b.x) / 2.0, (s.a.y + s.b.y) / 2.0);
            let mut near = Near::default();
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for &j in grid.get(&(gx + dx, gy + dy)).into_iter().flatten() {
                        if j != i && len(&segs[j]) > 0.02 {
                            if let Some(d) = parallel_offset(s, &segs[j]) {
                                near.add(d);
                            }
                        }
                    }
                }
            }
            !(near.left && near.right)
        })
        .collect();
    segs.into_iter().zip(keep).filter(|(_, k)| *k).map(|(s, _)| s).collect()
}

/// One separate drawing found in the file.
#[derive(Debug, Clone)]
pub struct Part {
    pub lo: Point,
    pub hi: Point,
    /// Total wall-face length in this part (m).
    pub length: f64,
    pub members: Vec<usize>,
}

impl Part {
    pub fn contains(&self, p: Point, margin: f64) -> bool {
        p.x >= self.lo.x - margin && p.x <= self.hi.x + margin && p.y >= self.lo.y - margin && p.y <= self.hi.y + margin
    }
}

/// Group segments into separate drawings: segments whose bounding boxes come
/// within `join` metres belong together. Returned in reading order
/// (top-to-bottom, then left-to-right); parts with little geometry dropped.
#[cfg(test)]
pub fn parts(segs: &[Seg], join: f64) -> Vec<Part> {
    parts_linked(segs, &[], join)
}

/// Like [`parts`], but `links` (window and door lines spanning wall gaps)
/// also hold walls together; parts list wall segments only.
pub fn parts_linked(walls: &[Seg], links: &[Seg], join: f64) -> Vec<Part> {
    let nw = walls.len();
    let segs: Vec<Seg> = walls.iter().chain(links.iter()).copied().collect();
    let segs = &segs[..];
    let n = segs.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut Vec<usize>, mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    let bb: Vec<(f64, f64, f64, f64)> = segs.iter().map(|s| (s.a.x.min(s.b.x), s.a.y.min(s.b.y), s.a.x.max(s.b.x), s.a.y.max(s.b.y))).collect();
    // sweep on x to avoid n² comparisons
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| bb[a].0.partial_cmp(&bb[b].0).unwrap());
    for (k, &i) in order.iter().enumerate() {
        for &j in &order[k + 1..] {
            if bb[j].0 > bb[i].2 + join {
                break;
            }
            let near = bb[j].1 <= bb[i].3 + join && bb[i].1 <= bb[j].3 + join;
            if near {
                let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
                if ri != rj {
                    parent[ri] = rj;
                }
            }
        }
    }
    let mut groups: std::collections::BTreeMap<usize, Vec<usize>> = std::collections::BTreeMap::new();
    for i in 0..nw {
        let r = find(&mut parent, i);
        groups.entry(r).or_default().push(i);
    }
    let mut out: Vec<Part> = groups
        .into_values()
        .map(|members| {
            let mut lo = Point::new(f64::MAX, f64::MAX);
            let mut hi = Point::new(f64::MIN, f64::MIN);
            let mut length = 0.0;
            for &i in &members {
                lo = Point::new(lo.x.min(bb[i].0), lo.y.min(bb[i].1));
                hi = Point::new(hi.x.max(bb[i].2), hi.y.max(bb[i].3));
                length += len(&segs[i]);
            }
            Part { lo, hi, length, members }
        })
        .collect();
    let biggest = out.iter().map(|p| p.length).fold(0.0, f64::max);
    // Stray bits (a lone line far away, a north arrow) are not drawings.
    // A parking or stilt floor has few walls but spans the whole plot: keep it.
    let diag = |p: &Part| (p.hi.x - p.lo.x).hypot(p.hi.y - p.lo.y);
    let widest = out.iter().map(diag).fold(0.0, f64::max);
    out.retain(|p| p.length >= 4.0 && (p.length >= 0.15 * biggest || diag(p) >= 0.5 * widest));
    // Reading order: rows top-to-bottom, then left-to-right. A part joins the
    // current row when it overlaps the row's vertical band.
    out.sort_by(|a, b| b.hi.y.partial_cmp(&a.hi.y).unwrap());
    let mut rows: Vec<(f64, f64, Vec<Part>)> = Vec::new();
    for p in out {
        match rows.last_mut() {
            Some((lo, hi, list)) if p.hi.y > *lo && p.lo.y < *hi => {
                *lo = lo.min(p.lo.y);
                *hi = hi.max(p.hi.y);
                list.push(p);
            }
            _ => rows.push((p.lo.y, p.hi.y, vec![p])),
        }
    }
    rows.into_iter()
        .flat_map(|(_, _, mut list)| {
            list.sort_by(|a, b| a.lo.x.partial_cmp(&b.lo.x).unwrap());
            list
        })
        .collect()
}

/// Are two drawings the same layout (a copy, possibly mirrored)? Compares
/// wall faces relative to each drawing's bounding box.
pub fn same_layout(a: &[Seg], b: &[Seg]) -> bool {
    let bbox = |s: &[Seg]| {
        let mut lo = Point::new(f64::MAX, f64::MAX);
        let mut hi = Point::new(f64::MIN, f64::MIN);
        for g in s {
            for p in [g.a, g.b] {
                lo = Point::new(lo.x.min(p.x), lo.y.min(p.y));
                hi = Point::new(hi.x.max(p.x), hi.y.max(p.y));
            }
        }
        (lo, hi)
    };
    let (la, ha) = bbox(a);
    let (lb, hb) = bbox(b);
    let (wa, da, wb, db) = (ha.x - la.x, ha.y - la.y, hb.x - lb.x, hb.y - lb.y);
    if (wa - wb).abs() > 0.3 || (da - db).abs() > 0.3 {
        return false;
    }
    let norm = |s: &[Seg], lo: Point, hi: Point, fx: bool, fy: bool| -> Vec<(Point, Point)> {
        let f = |p: Point| Point::new(if fx { hi.x - p.x } else { p.x - lo.x }, if fy { hi.y - p.y } else { p.y - lo.y });
        s.iter().filter(|g| len(g) >= 0.3).map(|g| (f(g.a), f(g.b))).collect()
    };
    let na = norm(a, la, ha, false, false);
    [(false, false), (true, false), (false, true), (true, true)].iter().any(|&(fx, fy)| {
        let nb = norm(b, lb, hb, fx, fy);
        matched(&na, &nb) >= 0.85 && matched(&nb, &na) >= 0.85
    })
}

/// Share of `a`'s length that has a segment in `b` with the same endpoints (±50 mm).
fn matched(a: &[(Point, Point)], b: &[(Point, Point)]) -> f64 {
    let key = |p: Point| ((p.x / 0.1).round() as i64, (p.y / 0.1).round() as i64);
    let mut grid: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
    for (i, s) in b.iter().enumerate() {
        grid.entry(key(s.0)).or_default().push(i);
    }
    let (mut total, mut hit) = (0.0, 0.0);
    for s in a {
        let l = s.0.dist(s.1);
        total += l;
        let found = [(s.0, s.1), (s.1, s.0)].iter().any(|(p, q)| {
            let (kx, ky) = key(*p);
            (-1..=1).any(|dx| {
                (-1..=1).any(|dy| {
                    grid.get(&(kx + dx, ky + dy)).is_some_and(|list| {
                        list.iter().any(|&j| {
                            let t = b[j];
                            (t.0.dist(*p) < 0.05 && t.1.dist(*q) < 0.05) || (t.1.dist(*p) < 0.05 && t.0.dist(*q) < 0.05)
                        })
                    })
                })
            })
        });
        if found {
            hit += l;
        }
    }
    if total > 0.0 { hit / total } else { 0.0 }
}

/// Remove duplicate faces: a segment lying on (within 15 mm of) a longer one
/// and mostly covered by it. Drawings often repeat the outer face on a
/// structural layer, and PDFs stroke the outline of filled walls.
pub fn dedupe(mut segs: Vec<Seg>) -> Vec<Seg> {
    segs.sort_by(|a, b| len(b).partial_cmp(&len(a)).unwrap());
    let mut kept: Vec<Seg> = Vec::with_capacity(segs.len());
    let cell = 1.0;
    let key = |p: Point| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut grid: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
    for s in segs {
        let l = len(&s);
        if l < 0.005 {
            continue;
        }
        let mid = Point::new((s.a.x + s.b.x) / 2.0, (s.a.y + s.b.y) / 2.0);
        let (kx, ky) = key(mid);
        let mut dup = false;
        'search: for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(list) = grid.get(&(kx + dx, ky + dy)) {
                    for &k in list {
                        let t = kept[k];
                        let (ta, da) = geometry::primitives::project(s.a, t.a, t.b);
                        let (tb, db) = geometry::primitives::project(s.b, t.a, t.b);
                        let lt = len(&t);
                        if da < 0.015 && db < 0.015 {
                            let ov = ta.max(tb).min(lt) - ta.min(tb).max(0.0);
                            if ov >= 0.9 * l {
                                dup = true;
                                break 'search;
                            }
                        }
                    }
                }
            }
        }
        if dup {
            continue;
        }
        let idx = kept.len();
        kept.push(s);
        // register in every cell the segment passes through (sampled every half cell)
        let steps = (l / (cell / 2.0)).ceil().max(1.0) as usize;
        let mut seen = std::collections::HashSet::new();
        for k in 0..=steps {
            let t = k as f64 / steps as f64;
            let c = key(Point::new(s.a.x + (s.b.x - s.a.x) * t, s.a.y + (s.b.y - s.a.y) * t));
            if seen.insert(c) {
                grid.entry(c).or_default().push(idx);
            }
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(a: (f64, f64), b: (f64, f64)) -> Seg {
        Seg { a: Point::new(a.0, a.1), b: Point::new(b.0, b.1) }
    }

    /// A 230 mm wall box scores as wall-like; hanger-style short hatching does not.
    #[test]
    fn scores_walls_but_not_hatching() {
        let mut wall = Vec::new();
        for (o, i) in [(0.0, 0.23)] {
            wall.push(seg((o, o), (5.0 - o, o)));
            wall.push(seg((i, i), (5.0 - i, i)));
            wall.push(seg((o, o), (o, 4.0 - o)));
            wall.push(seg((i, i), (i, 4.0 - i)));
        }
        let s = wall_score(&wall);
        assert!(s.is_wall_like(), "{s:?}");
        let hatch: Vec<Seg> = (0..200).map(|k| seg((0.0, k as f64 * 0.025), (0.25, k as f64 * 0.025))).collect();
        let h = wall_score(&hatch);
        assert!(!h.is_wall_like(), "{h:?}");
    }

    /// Three copies side by side plus a stray far-away line → three parts, stray dropped.
    #[test]
    fn finds_copies_and_drops_strays() {
        let mut segs = Vec::new();
        for (dx, dy) in [(0.0, 0.0), (20.0, 0.0), (0.0, -20.0)] {
            for (a, b) in [((0.0, 0.0), (8.0, 0.0)), ((8.0, 0.0), (8.0, 10.0)), ((8.0, 10.0), (0.0, 10.0)), ((0.0, 10.0), (0.0, 0.0))] {
                segs.push(seg((a.0 + dx, a.1 + dy), (b.0 + dx, b.1 + dy)));
            }
        }
        segs.push(seg((1e6, 1e6), (1e6 + 1.0, 1e6)));
        let p = parts(&segs, 1.5);
        assert_eq!(p.len(), 3, "{p:#?}");
        // reading order: top-left, top-right, bottom-left
        assert!(p[0].lo.x < 1.0 && p[0].lo.y > -1.0);
        assert!(p[1].lo.x > 19.0);
        assert!(p[2].lo.y < -19.0);
        // copies are recognised as the same layout, also mirrored
        let part = |k: usize| p[k].members.iter().map(|&i| segs[i]).collect::<Vec<_>>();
        assert!(same_layout(&part(0), &part(1)));
        let mirrored: Vec<Seg> = part(0).iter().map(|s| seg((-s.a.x, s.a.y), (-s.b.x, s.b.y))).collect();
        assert!(same_layout(&part(0), &mirrored));
        let mut other = part(0);
        other.push(seg((4.0, 0.0), (4.0, 10.0)));
        other.push(seg((0.0, 5.0), (8.0, 5.0)));
        assert!(!same_layout(&part(0), &other));
    }

    #[test]
    fn dedupe_drops_repeated_faces() {
        let s = vec![seg((0.0, 0.0), (5.0, 0.0)), seg((1.0, 0.005), (4.0, 0.005)), seg((0.0, 0.23), (5.0, 0.23))];
        assert_eq!(dedupe(s).len(), 2);
    }
}
