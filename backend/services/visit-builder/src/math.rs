//! The little geometry this program needs.

pub type V3 = [f64; 3];
pub type M3 = [V3; 3];
/// x, y, z, w
pub type Q = [f64; 4];

pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn mul(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
pub fn len(a: V3) -> f64 {
    dot(a, a).sqrt()
}
pub fn unit(a: V3) -> V3 {
    let l = len(a);
    if l > 1e-12 { mul(a, 1.0 / l) } else { [0.0, 1.0, 0.0] }
}
pub fn apply(m: &M3, v: V3) -> V3 {
    [dot(m[0], v), dot(m[1], v), dot(m[2], v)]
}
/// Rows of the matrix of a unit quaternion given as w, x, y, z.
pub fn rows(w: f64, x: f64, y: f64, z: f64) -> M3 {
    let n = (w * w + x * x + y * y + z * z).sqrt().max(1e-12);
    let (w, x, y, z) = (w / n, x / n, y / n, z / n);
    [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - w * z), 2.0 * (x * z + w * y)],
        [2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - w * x)],
        [2.0 * (x * z - w * y), 2.0 * (y * z + w * x), 1.0 - 2.0 * (x * x + y * y)],
    ]
}
pub fn quat(m: &M3) -> Q {
    let t = m[0][0] + m[1][1] + m[2][2];
    let q = if t > 0.0 {
        let s = (t + 1.0).sqrt() * 2.0;
        [(m[2][1] - m[1][2]) / s, (m[0][2] - m[2][0]) / s, (m[1][0] - m[0][1]) / s, s / 4.0]
    } else if m[0][0] > m[1][1] && m[0][0] > m[2][2] {
        let s = (1.0 + m[0][0] - m[1][1] - m[2][2]).sqrt() * 2.0;
        [s / 4.0, (m[0][1] + m[1][0]) / s, (m[0][2] + m[2][0]) / s, (m[2][1] - m[1][2]) / s]
    } else if m[1][1] > m[2][2] {
        let s = (1.0 + m[1][1] - m[0][0] - m[2][2]).sqrt() * 2.0;
        [(m[0][1] + m[1][0]) / s, s / 4.0, (m[1][2] + m[2][1]) / s, (m[0][2] - m[2][0]) / s]
    } else {
        let s = (1.0 + m[2][2] - m[0][0] - m[1][1]).sqrt() * 2.0;
        [(m[0][2] + m[2][0]) / s, (m[1][2] + m[2][1]) / s, s / 4.0, (m[1][0] - m[0][1]) / s]
    };
    let n = q.iter().map(|x| x * x).sum::<f64>().sqrt();
    q.map(|x| x / n)
}

/// The direction that the given directions have the least of, and how clear
/// that is (0 to 1). A person films level: the right side of every picture is
/// horizontal, so what is left over is up.
pub fn least(dirs: &[V3]) -> (V3, f64) {
    let mut a = [[0.0; 3]; 3];
    for d in dirs {
        for i in 0..3 {
            for j in 0..3 {
                a[i][j] += d[i] * d[j] / dirs.len().max(1) as f64;
            }
        }
    }
    // Jacobi turns, until nothing is left beside the diagonal
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..40 {
        for (p, q) in [(0, 1), (0, 2), (1, 2)] {
            if a[p][q].abs() < 1e-15 {
                continue;
            }
            let t = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
            let t = t.signum() / (t.abs() + (t * t + 1.0).sqrt());
            let c = 1.0 / (t * t + 1.0f64).sqrt();
            let s = t * c;
            for k in 0..3 {
                let (x, y) = (a[k][p], a[k][q]);
                a[k][p] = c * x - s * y;
                a[k][q] = s * x + c * y;
            }
            for k in 0..3 {
                let (x, y) = (a[p][k], a[q][k]);
                a[p][k] = c * x - s * y;
                a[q][k] = s * x + c * y;
            }
            for r in &mut v {
                let (x, y) = (r[p], r[q]);
                r[p] = c * x - s * y;
                r[q] = s * x + c * y;
            }
        }
    }
    let mut order = [0, 1, 2];
    order.sort_by(|&i, &j| a[i][i].total_cmp(&a[j][j]));
    let [lo, mid, _] = order;
    let clear = if a[mid][mid] > 1e-12 { 1.0 - (a[lo][lo] / a[mid][mid]).clamp(0.0, 1.0) } else { 0.0 };
    ([v[0][lo], v[1][lo], v[2][lo]], clear * (a[mid][mid] * 8.0).min(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn up_is_what_no_picture_leans_to() {
        let up = unit([0.2, 0.9, -0.3]);
        let (a, b) = (unit(cross(up, [1.0, 0.0, 0.0])), unit(cross(up, unit(cross(up, [1.0, 0.0, 0.0])))));
        let dirs: Vec<V3> = (0..40).map(|i| { let t = i as f64 * 0.1; add(mul(a, t.cos()), mul(b, t.sin())) }).collect();
        let (d, clear) = least(&dirs);
        assert!(dot(d, up).abs() > 0.9999 && clear > 0.9, "{d:?} {clear}");
    }
    #[test]
    fn quaternion_there_and_back() {
        for q in [[0.1, 0.2, 0.3, 0.9], [0.9, 0.1, 0.0, 0.1], [0.0, 0.9, 0.2, -0.1], [0.1, 0.1, -0.9, 0.0]] {
            let n = q.iter().map(|x: &f64| x * x).sum::<f64>().sqrt();
            let q = q.map(|x| x / n);
            let b = quat(&rows(q[3], q[0], q[1], q[2]));
            let same = (0..4).map(|i| q[i] * b[i]).sum::<f64>().abs();
            assert!(same > 0.99999, "{q:?} {b:?}");
        }
    }
}
