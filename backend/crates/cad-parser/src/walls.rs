//! Wall reconstruction from wall-face lines.

use geometry::Point;
use geometry::primitives::{line_intersection, project};
use shared::Issue;

use crate::{LayerRole, Seg};

const MIN_T: f64 = 0.07;
const MAX_T: f64 = 0.61;
const PARALLEL_SIN: f64 = 0.0175; // ~1°
/// Collinear pieces closer than this are joined silently (columns, junctions).
const SILENT_GAP: f64 = 0.6;
/// Collinear pieces up to this far apart are joined with an opening between them.
const MAX_OPENING: f64 = 2.6;

#[derive(Debug, Clone, Copy)]
pub(crate) struct CWall {
    pub a: Point,
    pub b: Point,
    pub t: f64,
    /// Drawn as one line only: a balcony edge (parapet / railing).
    pub rail: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Gap {
    pub wall: usize,
    /// Distance from the wall start to the gap centre.
    pub position: f64,
    pub width: f64,
}

pub(crate) struct Built {
    pub walls: Vec<CWall>,
    pub gaps: Vec<Gap>,
    /// Lines that are not a face of any wall: possible balcony edges.
    pub leftover: Vec<Seg>,
    pub issues: Vec<Issue>,
}

fn round_t(t: f64) -> f64 {
    (t * 200.0).round() / 200.0 // nearest 5 mm
}

/// Thickness given to a balcony edge drawn as a single line.
pub(crate) const RAIL_T: f64 = 0.1;

/// A wall face runs unbroken past this gap on exactly one side: a face line is
/// missing in the drawing, nobody can walk through.
fn one_face_solid(segs: &[Seg], centre: Point, u: Point, width: f64, t: f64) -> bool {
    let mut side = [false, false];
    for s in segs {
        if u.cross(s.b.sub(s.a).unit()).abs() > PARALLEL_SIN {
            continue;
        }
        let off = u.cross(s.a.sub(centre));
        if (off.abs() - t / 2.0).abs() > 0.03 {
            continue;
        }
        let (p, q) = (s.a.sub(centre).dot(u), s.b.sub(centre).dot(u));
        if p.max(q).min(width / 2.0) - p.min(q).max(-width / 2.0) >= 0.9 * width {
            side[usize::from(off > 0.0)] = true;
        }
    }
    side[0] != side[1]
}

/// The stretches of face lines (at least 0.8 m) that no wall used.
fn unused_lines(segs: &[Seg], used: &[Vec<(f64, f64)>]) -> Vec<Seg> {
    let mut out = Vec::new();
    for (s, u) in segs.iter().zip(used) {
        let len = s.a.dist(s.b);
        let dir = s.b.sub(s.a).unit();
        let mut cuts = u.clone();
        cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
        cuts.push((len, len));
        let mut from = 0.0f64;
        for (c0, c1) in cuts {
            if c0 - from >= 0.8 {
                // a column or wall end at the very end of the line belongs to it
                let (lo, hi) = (if from <= 0.6 { 0.0 } else { from }, if len - c0 <= 0.6 { len } else { c0 });
                out.push(Seg { a: s.a.add(dir.scale(lo)), b: s.a.add(dir.scale(hi)) });
            }
            from = from.max(c1);
        }
    }
    out
}

/// Pair parallel face lines into centre-line walls, bridge gaps, snap junctions.
/// `corner_doors`: the drawing marks no doors at all, so a door-wide gap beside
/// a wall corner is taken as a doorway. `rails`: single lines to use as balcony edges.
pub(crate) fn build_walls(segs: &[Seg], openings: &[(Point, LayerRole, f64)], corner_doors: bool, rails: &[Seg]) -> Built {
    let mut issues = Vec::new();

    // 1. candidate pairs sorted by separation
    struct Cand {
        i: usize,
        s0: f64,
        s1: f64,
        d: f64,
        side: f64,
        j: usize,
        js0: f64,
        js1: f64,
    }
    let mut cands: Vec<Cand> = Vec::new();
    for i in 0..segs.len() {
        let (a, b) = (segs[i].a, segs[i].b);
        let li = a.dist(b);
        let u = b.sub(a).unit();
        for j in 0..segs.len() {
            if i == j {
                continue;
            }
            let (c, d) = (segs[j].a, segs[j].b);
            let v = d.sub(c).unit();
            if u.cross(v).abs() > PARALLEL_SIN {
                continue;
            }
            let mid = c.add(d).scale(0.5);
            let side = u.cross(mid.sub(a));
            let dist = side.abs();
            if !(MIN_T..=MAX_T).contains(&dist) {
                continue;
            }
            let (tc, _) = project(c, a, b);
            let (td, _) = project(d, a, b);
            let s0 = tc.min(td).max(0.0);
            let s1 = tc.max(td).min(li);
            if s1 - s0 < 0.05 {
                continue;
            }
            // Only keep i<j orientation once, but remember the partner's interval.
            if i < j {
                let (ja, jb) = (c, d);
                let (p0, _) = project(a.add(u.scale(s0)), ja, jb);
                let (p1, _) = project(a.add(u.scale(s1)), ja, jb);
                cands.push(Cand { i, s0, s1, d: dist, side: side.signum(), j, js0: p0.min(p1), js1: p0.max(p1) });
            }
        }
    }
    cands.sort_by(|x, y| x.d.partial_cmp(&y.d).unwrap());

    // 2. greedy pairing, each part of a face used once
    let mut used: Vec<Vec<(f64, f64)>> = vec![Vec::new(); segs.len()];
    let covered = |list: &Vec<(f64, f64)>, s0: f64, s1: f64| -> bool {
        let ov: f64 = list.iter().map(|(a, b)| (b.min(s1) - a.max(s0)).max(0.0)).sum();
        ov > 0.5 * (s1 - s0)
    };
    let mut pieces: Vec<CWall> = Vec::new();
    for c in &cands {
        if covered(&used[c.i], c.s0, c.s1) || covered(&used[c.j], c.js0, c.js1) {
            continue;
        }
        used[c.i].push((c.s0, c.s1));
        used[c.j].push((c.js0, c.js1));
        let (a, b) = (segs[c.i].a, segs[c.i].b);
        let u = b.sub(a).unit();
        let off = u.perp().scale(c.side * c.d / 2.0);
        pieces.push(CWall { a: a.add(u.scale(c.s0)).add(off), b: a.add(u.scale(c.s1)).add(off), t: round_t(c.d), rail: false });
    }
    let leftover = unused_lines(segs, &used);

    if pieces.is_empty() && !segs.is_empty() {
        issues.push(Issue::warn(
            "import.single_line_walls",
            "Wall lines could not be paired into wall faces – walls seem to be drawn as single lines. They were imported as 230 mm walls; check thicknesses in the editor.",
        ));
        pieces = segs.iter().map(|s| CWall { a: s.a, b: s.b, t: 0.23, rail: false }).collect();
    }

    // 3. merge collinear pieces of equal thickness; record gaps as absolute centres
    let mut gap_pts: Vec<(Point, f64, Point)> = Vec::new(); // centre, width, direction
    loop {
        let mut merged = false;
        'outer: for i in 0..pieces.len() {
            for j in (i + 1)..pieces.len() {
                let (p, q) = (pieces[i], pieces[j]);
                if (p.t - q.t).abs() > 0.011 {
                    continue;
                }
                let u = p.b.sub(p.a).unit();
                let v = q.b.sub(q.a).unit();
                if u.cross(v).abs() > PARALLEL_SIN {
                    continue;
                }
                let (tqa, dqa) = project(q.a, p.a, p.b);
                let (tqb, dqb) = project(q.b, p.a, p.b);
                if dqa > 0.02 || dqb > 0.02 {
                    continue;
                }
                let lp = p.a.dist(p.b);
                let (q0, q1) = (tqa.min(tqb), tqa.max(tqb));
                let gap = if q0 > lp { q0 - lp } else if q1 < 0.0 { -q1 } else { 0.0 };
                if gap > MAX_OPENING {
                    continue;
                }
                let lo = q0.min(0.0);
                let hi = q1.max(lp);
                if gap > 0.05 {
                    let (g0, g1) = if q0 > lp { (lp, q0) } else { (q1, 0.0) };
                    let centre = p.a.add(u.scale((g0 + g1) / 2.0));
                    let has_insert = openings.iter().any(|(o, _, _)| o.dist(centre) <= gap / 2.0 + p.t + 0.3);
                    let window = openings.iter().any(|(o, r, _)| *r == LayerRole::Window && o.dist(centre) <= gap / 2.0 + p.t + 0.3);
                    let blind = gap > 1.3 && !window && one_face_solid(segs, centre, u, gap, p.t);
                    if (gap > SILENT_GAP || has_insert) && !blind {
                        gap_pts.push((centre, gap, u));
                    }
                }
                pieces[i] = CWall { a: p.a.add(u.scale(lo)), b: p.a.add(u.scale(hi)), t: p.t, rail: false };
                pieces.remove(j);
                merged = true;
                break 'outer;
            }
        }
        if !merged {
            break;
        }
    }

    // 3b. a piece lying inside the band of a longer parallel wall is a false
    //     pairing (faces of two different walls) – drop it.
    let mut k = 0;
    while k < pieces.len() {
        let q = pieces[k];
        let lq = q.a.dist(q.b);
        let vq = q.b.sub(q.a).unit();
        let redundant = pieces.iter().enumerate().any(|(j, p)| {
            if j == k {
                return false;
            }
            let lp = p.a.dist(p.b);
            if lp < lq || p.b.sub(p.a).unit().cross(vq).abs() > PARALLEL_SIN * 3.0 {
                return false;
            }
            let (ta, da) = project(q.a, p.a, p.b);
            let (tb, db) = project(q.b, p.a, p.b);
            let band = p.t.max(q.t) / 2.0;
            let ov = ta.max(tb).min(lp) - ta.min(tb).max(0.0);
            da < band && db < band && ov >= 0.8 * lq
        });
        if redundant {
            pieces.remove(k);
        } else {
            k += 1;
        }
    }

    pieces.extend(rails.iter().map(|s| CWall { a: s.a, b: s.b, t: RAIL_T, rail: true }));

    // 4. snap ends onto the centre-line of the wall they butt against
    let n = pieces.len();
    for i in 0..n {
        for end in 0..2 {
            let w = pieces[i];
            let (p, other_end) = if end == 0 { (w.a, w.b) } else { (w.b, w.a) };
            let out = p.sub(other_end).unit();
            let mut best: Option<(f64, Point)> = None;
            for (k, o) in pieces.iter().enumerate() {
                if k == i {
                    continue;
                }
                let ov = o.b.sub(o.a).unit();
                if out.cross(ov).abs() < 0.2 {
                    continue; // parallel – not a junction
                }
                let Some(x) = line_intersection(p, out, o.a, ov) else { continue };
                let ahead = x.sub(p).dot(out);
                if ahead < -o.t / 2.0 - 0.02 || ahead > o.t / 2.0 + w.t / 2.0 + 0.05 {
                    continue;
                }
                let (to, _) = project(x, o.a, o.b);
                let lo_len = o.a.dist(o.b);
                if to < -w.t / 2.0 - 0.1 || to > lo_len + w.t / 2.0 + 0.1 {
                    continue;
                }
                if best.is_none_or(|(d, _)| ahead.abs() < d) {
                    best = Some((ahead.abs(), x));
                }
            }
            if let Some((_, x)) = best {
                if end == 0 {
                    pieces[i].a = x;
                } else {
                    pieces[i].b = x;
                }
            }
        }
    }
    pieces.retain(|w| w.a.dist(w.b) > 0.05);

    let bare_walls = pieces.clone();
    // 4b. door beside a corner: a wall end that stops short of the wall ahead
    //     (one door width) is that wall continued with a doorway in it.
    let n = pieces.len();
    for i in 0..n {
        for end in 0..2 {
            let w = pieces[i];
            if w.rail {
                continue;
            }
            let (p, other_end) = if end == 0 { (w.a, w.b) } else { (w.b, w.a) };
            let out = p.sub(other_end).unit();
            let free = pieces.iter().enumerate().all(|(k, o)| {
                if k == i {
                    return true;
                }
                let (t, d) = project(p, o.a, o.b);
                let reach = (o.t + w.t) / 2.0 + 0.05;
                !(d <= reach && t >= -reach && t <= o.a.dist(o.b) + reach)
            });
            // A wall end resting on a wall it runs into is a T junction – never extend.
            let butts = pieces.iter().enumerate().any(|(k, o)| {
                if k == i || out.cross(o.b.sub(o.a).unit()).abs() < 0.5 {
                    return false;
                }
                let (t, d) = project(p, o.a, o.b);
                let lo = o.a.dist(o.b);
                d <= (o.t + w.t) / 2.0 + 0.05 && t > o.t && t < lo - o.t
            });
            if butts {
                continue;
            }
            let mut best: Option<(f64, Point, f64)> = None; // gap width, hit point, hit wall thickness
            for (k, o) in pieces.iter().enumerate() {
                if k == i {
                    continue;
                }
                let ov = o.b.sub(o.a).unit();
                if out.cross(ov).abs() < 0.5 {
                    continue; // only walls met roughly square-on
                }
                let Some(x) = line_intersection(p, out, o.a, ov) else { continue };
                let (to, _) = project(x, o.a, o.b);
                if to < -0.05 || to > o.a.dist(o.b) + 0.05 {
                    continue;
                }
                let ahead = x.sub(p).dot(out);
                let width = ahead - o.t / 2.0;
                if width <= 0.0 {
                    continue;
                }
                if best.is_none_or(|(bw, _, _)| width < bw) {
                    best = Some((width, x, o.t));
                }
            }
            let Some((width, x, _)) = best else { continue };
            let centre = p.add(out.scale(width / 2.0));
            let has_door = openings.iter().any(|(o, r, _)| *r == LayerRole::Door && o.dist(centre) <= width / 2.0 + w.t + 0.4);
            // A free end: any door-sized gap. An L corner: only where a door is drawn.
            let ok = if free { (0.6..=1.25).contains(&width) || has_door && width <= 2.6 } else { {
                // Without door marks the gap must really be open: no wall runs across or along it.
                let open = || bare_walls.iter().enumerate().all(|(k, o)| k == i || project(centre, o.a, o.b).1 > 0.3 || {
                    let (t, _) = project(centre, o.a, o.b);
                    t < -0.1 || t > o.a.dist(o.b) + 0.1
                });
                has_door && (0.6..=1.25).contains(&width) || corner_doors && (0.7..=1.1).contains(&width) && open()
            } };
            if !ok {
                continue;
            }
            gap_pts.push((centre, width, out));
            if end == 0 {
                pieces[i].a = x;
            } else {
                pieces[i].b = x;
            }
        }
    }

    // 4c. a free end that stops just short of a wall it faces (a column or a
    //     plaster line in between, too narrow for a door) runs on into it.
    let n = pieces.len();
    for i in 0..n {
        for end in 0..2 {
            let w = pieces[i];
            let (p, other_end) = if end == 0 { (w.a, w.b) } else { (w.b, w.a) };
            let out = p.sub(other_end).unit();
            // already on another wall's centre-line (a joined junction)
            let joined = pieces.iter().enumerate().any(|(k, o)| {
                if k == i {
                    return false;
                }
                let (t, d) = project(p, o.a, o.b);
                d <= 0.02 && t >= -0.02 && t <= o.a.dist(o.b) + 0.02
            });
            if joined {
                continue;
            }
            let mut best: Option<(f64, Point, usize)> = None;
            for (k, o) in pieces.iter().enumerate() {
                if k == i {
                    continue;
                }
                let ov = o.b.sub(o.a).unit();
                if out.cross(ov).abs() < 0.5 {
                    continue;
                }
                let Some(x) = line_intersection(p, out, o.a, ov) else { continue };
                let (to, _) = project(x, o.a, o.b);
                if to < -o.t || to > o.a.dist(o.b) + o.t {
                    continue;
                }
                let ahead = x.sub(p).dot(out);
                if ahead < -o.t / 2.0 - 0.02 || ahead - o.t / 2.0 > 0.35 {
                    continue;
                }
                if best.is_none_or(|(a, _, _)| ahead.abs() < a) {
                    best = Some((ahead.abs(), x, k));
                }
            }
            if let Some((_, x, k)) = best {
                if end == 0 {
                    pieces[i].a = x;
                } else {
                    pieces[i].b = x;
                }
                // an L corner where both walls stop short: the other one runs on too
                let o = pieces[k];
                let (to, _) = project(x, o.a, o.b);
                if to < 0.0 {
                    pieces[k].a = x;
                } else if to > o.a.dist(o.b) {
                    pieces[k].b = x;
                }
            }
        }
    }

    // 5. gaps → wall + position
    let gaps = gap_pts
        .iter()
        .filter_map(|(c, width, _)| {
            pieces
                .iter()
                .enumerate()
                .map(|(k, w)| {
                    let (t, d) = project(*c, w.a, w.b);
                    (k, t, d)
                })
                .filter(|(k, t, d)| *d < 0.03 && *t > 0.0 && *t < pieces[*k].a.dist(pieces[*k].b))
                .min_by(|a, b| a.2.partial_cmp(&b.2).unwrap())
                .map(|(k, t, _)| Gap { wall: k, position: t, width: (*width * 1000.0).round() / 1000.0 })
        })
        .collect();

    Built { walls: pieces, gaps, leftover, issues }
}
