use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
    pub fn dist(self, o: Point) -> f64 {
        ((self.x - o.x).powi(2) + (self.y - o.y).powi(2)).sqrt()
    }
    pub fn sub(self, o: Point) -> Point {
        Point::new(self.x - o.x, self.y - o.y)
    }
    pub fn add(self, o: Point) -> Point {
        Point::new(self.x + o.x, self.y + o.y)
    }
    pub fn scale(self, k: f64) -> Point {
        Point::new(self.x * k, self.y * k)
    }
    pub fn dot(self, o: Point) -> f64 {
        self.x * o.x + self.y * o.y
    }
    pub fn cross(self, o: Point) -> f64 {
        self.x * o.y - self.y * o.x
    }
    pub fn len(self) -> f64 {
        self.dot(self).sqrt()
    }
    pub fn unit(self) -> Point {
        let l = self.len();
        if l == 0.0 { self } else { self.scale(1.0 / l) }
    }
    /// Left-hand normal (rotate +90°).
    pub fn perp(self) -> Point {
        Point::new(-self.y, self.x)
    }
}

/// Projection of `p` onto segment `a`→`b`.
/// Returns `(t, distance)` where `t` is the parameter along the segment in
/// metres from `a` (may be outside `[0, len]`).
pub fn project(p: Point, a: Point, b: Point) -> (f64, f64) {
    let d = b.sub(a);
    let len = d.len();
    if len == 0.0 {
        return (0.0, p.dist(a));
    }
    let u = d.scale(1.0 / len);
    let t = p.sub(a).dot(u);
    let foot = a.add(u.scale(t));
    (t, p.dist(foot))
}

/// Distance from `p` to the closed segment `a`→`b`.
pub fn dist_to_segment(p: Point, a: Point, b: Point) -> f64 {
    let (t, d) = project(p, a, b);
    let len = a.dist(b);
    if t < 0.0 {
        p.dist(a)
    } else if t > len {
        p.dist(b)
    } else {
        d
    }
}

/// Proper intersection of two segments (excluding touching at endpoints).
/// Returns the parameters (metres along each segment) and the point.
pub fn segment_intersection(a1: Point, a2: Point, b1: Point, b2: Point) -> Option<(f64, f64, Point)> {
    let r = a2.sub(a1);
    let s = b2.sub(b1);
    let denom = r.cross(s);
    if denom.abs() < 1e-12 {
        return None; // parallel / collinear
    }
    let qp = b1.sub(a1);
    let t = qp.cross(s) / denom;
    let u = qp.cross(r) / denom;
    if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
        let p = a1.add(r.scale(t));
        Some((t * r.len(), u * s.len(), p))
    } else {
        None
    }
}

/// Intersection of two infinite lines given by point + direction.
pub fn line_intersection(p: Point, d: Point, q: Point, e: Point) -> Option<Point> {
    let denom = d.cross(e);
    if denom.abs() < 1e-12 {
        return None;
    }
    let t = q.sub(p).cross(e) / denom;
    Some(p.add(d.scale(t)))
}

/// Signed area (positive when counter-clockwise).
pub fn signed_area(poly: &[Point]) -> f64 {
    if poly.len() < 3 {
        return 0.0;
    }
    let mut s = 0.0;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        s += a.x * b.y - b.x * a.y;
    }
    s / 2.0
}

pub fn area(poly: &[Point]) -> f64 {
    signed_area(poly).abs()
}

pub fn perimeter(poly: &[Point]) -> f64 {
    if poly.len() < 2 {
        return 0.0;
    }
    (0..poly.len()).map(|i| poly[i].dist(poly[(i + 1) % poly.len()])).sum()
}

pub fn centroid(poly: &[Point]) -> Point {
    let a = signed_area(poly);
    if a.abs() < 1e-12 {
        let n = poly.len().max(1) as f64;
        let sx: f64 = poly.iter().map(|p| p.x).sum();
        let sy: f64 = poly.iter().map(|p| p.y).sum();
        return Point::new(sx / n, sy / n);
    }
    let (mut cx, mut cy) = (0.0, 0.0);
    for i in 0..poly.len() {
        let p = poly[i];
        let q = poly[(i + 1) % poly.len()];
        let f = p.x * q.y - q.x * p.y;
        cx += (p.x + q.x) * f;
        cy += (p.y + q.y) * f;
    }
    Point::new(cx / (6.0 * a), cy / (6.0 * a))
}

/// Ray-casting point-in-polygon test.
pub fn point_in_polygon(p: Point, poly: &[Point]) -> bool {
    let mut inside = false;
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let (pi, pj) = (poly[i], poly[j]);
        if ((pi.y > p.y) != (pj.y > p.y)) && (p.x < (pj.x - pi.x) * (p.y - pi.y) / (pj.y - pi.y) + pi.x) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Distance from a point to the boundary of a polygon.
pub fn dist_to_polygon_boundary(p: Point, poly: &[Point]) -> f64 {
    (0..poly.len())
        .map(|i| dist_to_segment(p, poly[i], poly[(i + 1) % poly.len()]))
        .fold(f64::INFINITY, f64::min)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_area_perimeter() {
        let r = [Point::new(0., 0.), Point::new(4., 0.), Point::new(4., 3.), Point::new(0., 3.)];
        assert!((area(&r) - 12.0).abs() < 1e-9);
        assert!((perimeter(&r) - 14.0).abs() < 1e-9);
        assert!(signed_area(&r) > 0.0);
        assert!(point_in_polygon(Point::new(1., 1.), &r));
        assert!(!point_in_polygon(Point::new(5., 1.), &r));
    }

    #[test]
    fn crossing_segments() {
        let (t, u, p) =
            segment_intersection(Point::new(0., 0.), Point::new(4., 0.), Point::new(2., -1.), Point::new(2., 1.)).unwrap();
        assert!((t - 2.0).abs() < 1e-9 && (u - 1.0).abs() < 1e-9);
        assert!((p.x - 2.0).abs() < 1e-9);
    }
}
