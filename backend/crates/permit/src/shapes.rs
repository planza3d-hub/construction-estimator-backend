//! Areas with holes: join, cut and measure. Coordinates in metres.

use geometry::Point;
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::single::SingleFloatOverlay;

/// Closed line without the repeated first point.
pub type Ring = Vec<[f64; 2]>;
/// The outside first (anticlockwise), then holes (clockwise).
pub type Shape = Vec<Ring>;

pub fn ring(p: &[Point]) -> Ring {
    p.iter().map(|p| [p.x, p.y]).collect()
}

pub fn points(r: &Ring) -> Vec<Point> {
    r.iter().map(|p| Point::new(p[0], p[1])).collect()
}

fn signed(r: &Ring) -> f64 {
    (0..r.len()).map(|i| { let (a, b) = (r[i], r[(i + 1) % r.len()]); a[0] * b[1] - b[0] * a[1] }).sum::<f64>() / 2.0
}

pub fn ring_area(r: &Ring) -> f64 {
    signed(r).abs()
}

pub fn area(s: &[Shape]) -> f64 {
    s.iter().map(|q| ring_area(&q[0]) - q[1..].iter().map(ring_area).sum::<f64>()).sum()
}

/// Whole millimetres, no needless points, no slivers.
/// A gap of a few centimetres between a wall and a room is no hole.
fn hair(r: &Ring) -> bool {
    let round: f64 = (0..r.len()).map(|i| { let (a, b) = (r[i], r[(i + 1) % r.len()]); (b[0] - a[0]).hypot(b[1] - a[1]) }).sum();
    ring_area(r) < 1e-4 || 2.0 * ring_area(r) / round < 0.06
}

fn clean(s: Vec<Shape>) -> Vec<Shape> {
    let tidy = |r: Ring| -> Option<Ring> {
        let mut r: Ring = r.into_iter().map(|p| [(p[0] * 1000.0).round() / 1000.0, (p[1] * 1000.0).round() / 1000.0]).collect();
        loop {
            let n = r.len();
            if n < 3 {
                return None;
            }
            // a point on the line between its neighbours, or a repeated one
            let drop = (0..n).find(|&i| {
                let (a, b, c) = (r[(i + n - 1) % n], r[i], r[(i + 1) % n]);
                let l = (c[0] - a[0]).hypot(c[1] - a[1]);
                (b[0] - a[0]).hypot(b[1] - a[1]) < 0.0015 || ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() < 0.0015 * l.max(0.001)
            });
            match drop {
                Some(i) => r.remove(i),
                None => return Some(r),
            };
        }
    };
    s.into_iter()
        .filter_map(|q| {
            let mut rings = q.into_iter();
            let mut out = tidy(rings.next()?)?;
            if ring_area(&out) < 1e-4 {
                return None;
            }
            if signed(&out) < 0.0 {
                out.reverse();
            }
            let mut all = vec![out];
            for mut h in rings.filter_map(tidy).filter(|h| !hair(h)) {
                if signed(&h) > 0.0 {
                    h.reverse();
                }
                all.push(h);
            }
            Some(all)
        })
        .collect()
}

pub fn join(rings: &[Ring]) -> Vec<Shape> {
    // the fill rule needs one direction for all
    let v: Vec<Ring> = rings.iter().filter(|r| r.len() > 2).map(|r| if signed(r) < 0.0 { r.iter().rev().copied().collect() } else { r.clone() }).collect();
    let none: Vec<Ring> = Vec::new();
    clean(v.overlay(&none, OverlayRule::Subject, FillRule::NonZero))
}

fn both(a: &[Shape], b: &[Shape], rule: OverlayRule) -> Vec<Shape> {
    if a.is_empty() || b.is_empty() {
        return match rule {
            OverlayRule::Difference => a.to_vec(),
            OverlayRule::Union => a.iter().chain(b).cloned().collect(),
            _ => Vec::new(),
        };
    }
    clean(a.to_vec().overlay(&b.to_vec(), rule, FillRule::NonZero))
}

pub fn union(a: &[Shape], b: &[Shape]) -> Vec<Shape> {
    both(a, b, OverlayRule::Union)
}
pub fn cut(a: &[Shape], b: &[Shape]) -> Vec<Shape> {
    both(a, b, OverlayRule::Difference)
}
pub fn common(a: &[Shape], b: &[Shape]) -> Vec<Shape> {
    both(a, b, OverlayRule::Intersect)
}

/// Lowest and highest corner.
pub fn bounds(s: &[Shape]) -> Option<([f64; 2], [f64; 2])> {
    let mut b: Option<([f64; 2], [f64; 2])> = None;
    for p in s.iter().flat_map(|q| &q[0]) {
        let (lo, hi) = b.get_or_insert((*p, *p));
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    b
}

/// A band of the given width along the inside of an edge (area on its left),
/// a little longer at both ends.
pub fn band(a: Point, b: Point, width: f64) -> Ring {
    let d = b.sub(a).unit();
    let n = Point::new(-d.y, d.x);
    let (a, b) = (a.sub(d.scale(width + 0.5)), b.add(d.scale(width + 0.5)));
    // reaches outside as well, so that nothing is left at the edge
    let (o, i) = (n.scale(-1.0), n.scale(width));
    ring(&[a.add(o), b.add(o), b.add(i), a.add(i)])
}

/// Nearest points of two lines, and how far they are apart.
pub fn gap(a: (Point, Point), b: (Point, Point)) -> (f64, Point, Point) {
    if let Some((_, _, p)) = geometry::primitives::segment_intersection(a.0, a.1, b.0, b.1) {
        return (0.0, p, p);
    }
    let on = |p: Point, s: (Point, Point)| {
        let d = s.1.sub(s.0);
        let t = (p.sub(s.0).dot(d) / d.dot(d).max(1e-12)).clamp(0.0, 1.0);
        s.0.add(d.scale(t))
    };
    let tries = [(a.0, on(a.0, b)), (a.1, on(a.1, b)), (on(b.0, a), b.0), (on(b.1, a), b.1)];
    tries.into_iter().map(|(p, q)| (p.dist(q), p, q)).min_by(|x, y| x.0.total_cmp(&y.0)).expect("four tries")
}

/// The largest upright rectangle inside a polygon: x, y, width, depth.
pub fn inside(poly: &[Point]) -> (f64, f64, f64, f64) {
    let coords = |f: fn(&Point) -> f64| {
        let mut v: Vec<f64> = poly.iter().map(f).collect();
        v.sort_by(f64::total_cmp);
        v.dedup_by(|a, b| (*a - *b).abs() < 0.005);
        // slanting sides: look in between too
        let skew = (0..poly.len()).any(|i| { let d = poly[(i + 1) % poly.len()].sub(poly[i]); d.x.abs() > 0.01 && d.y.abs() > 0.01 });
        if skew && v.len() > 1 {
            let (lo, hi) = (v[0], v[v.len() - 1]);
            v.extend((1..16).map(|k| lo + (hi - lo) * k as f64 / 16.0));
            v.sort_by(f64::total_cmp);
        }
        v
    };
    let (xs, ys) = (coords(|p| p.x), coords(|p| p.y));
    // every cell of the grid: in or out
    let cell = |i: usize, j: usize| {
        let (a, b) = (Point::new(xs[i], ys[j]), Point::new(xs[i + 1], ys[j + 1]));
        let e = 1e-4;
        [(a.x + e, a.y + e), (b.x - e, a.y + e), (b.x - e, b.y - e), (a.x + e, b.y - e)].iter().all(|p| geometry::primitives::point_in_polygon(Point::new(p.0, p.1), poly))
    };
    let (n, m) = (xs.len().saturating_sub(1), ys.len().saturating_sub(1));
    let full: Vec<Vec<bool>> = (0..n).map(|i| (0..m).map(|j| cell(i, j)).collect()).collect();
    let mut best = (0.0, 0.0, 0.0, 0.0);
    for i in 0..n {
        for j in 0..m {
            let mut top = m;
            for k in i..n {
                top = (j..top).find(|q| !full[k][*q]).unwrap_or(top);
                if top == j {
                    break;
                }
                let (w, h) = (xs[k + 1] - xs[i], ys[top] - ys[j]);
                if w * h > best.2 * best.3 + 1e-9 {
                    best = (xs[i], ys[j], w, h);
                }
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sq(x: f64, y: f64, w: f64, h: f64) -> Ring {
        vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]]
    }

    #[test]
    fn joins_cuts_and_measures() {
        let a = join(&[sq(0.0, 0.0, 4.0, 4.0), sq(4.0, 1.0, 2.0, 2.0)]);
        assert_eq!(a.len(), 1);
        assert!((area(&a) - 20.0).abs() < 1e-3, "{a:?}");
        assert_eq!(a[0][0].len(), 8);
        let b = cut(&a, &join(&[sq(1.0, 1.0, 1.0, 1.0)]));
        assert_eq!(b[0].len(), 2, "a hole");
        assert!((area(&b) - 19.0).abs() < 1e-3);
        assert!((area(&common(&a, &b)) - 19.0).abs() < 1e-3);
        assert_eq!(common(&a, &[]).len(), 0);
    }

    #[test]
    fn finds_the_clear_size_of_an_l_shaped_room() {
        let p = |v: &[(f64, f64)]| v.iter().map(|p| Point::new(p.0, p.1)).collect::<Vec<_>>();
        let (_, _, w, h) = inside(&p(&[(0.0, 0.0), (4.0, 0.0), (4.0, 3.0), (1.5, 3.0), (1.5, 5.0), (0.0, 5.0)]));
        assert_eq!((w, h), (4.0, 3.0));
        let (_, _, w, h) = inside(&p(&[(0.0, 0.0), (4.0, 0.0), (3.0, 3.0), (0.0, 3.0)]));
        assert!(w * h > 8.99 && w * h < 9.3, "{w} {h}");
    }

    #[test]
    fn measures_the_gap_between_lines() {
        let p = Point::new;
        assert!((gap((p(0.0, 0.0), p(5.0, 0.0)), (p(1.0, 2.0), p(3.0, 1.0))).0 - 1.0).abs() < 1e-9);
        assert_eq!(gap((p(0.0, 0.0), p(5.0, 0.0)), (p(1.0, -2.0), p(3.0, 1.0))).0, 0.0);
    }
}
