//! Rafts: a plate on springs, cut into a grid of beams (IS 2950-1 cl. 5, Annex
//! E allows this where the rigid method does not hold). Gives the moments and
//! shears per metre for each combination of loads.

use super::footing::{Foot, Push};
use crate::codes::ec;

/// Largest values per metre: bottom and top moment along X and Y (kNm/m), and
/// one-way shear at `d` from the columns along X and Y (kN/m).
#[derive(Debug, Clone, Copy, Default)]
pub struct Slab {
    pub bottom: [f64; 2],
    pub top: [f64; 2],
    pub shear: [f64; 2],
    /// Upward soil force of the last combination, kN: equals the load.
    pub soil: f64,
}

pub struct Plate<'a> {
    pub feet: &'a [Foot],
    /// Lowest corner and size, m.
    pub at: (f64, f64),
    pub size: (f64, f64),
    pub depth: f64,
    pub fck: f64,
    /// Soil spring, kN/m³.
    pub spring: f64,
}

/// Rows of a symmetric matrix with a narrow band, factored as L Lᵀ.
struct Band {
    n: usize,
    w: usize,
    a: Vec<f64>,
}

impl Band {
    fn new(n: usize, w: usize) -> Band {
        Band { n, w, a: vec![0.0; n * (w + 1)] }
    }
    fn at(&self, i: usize, j: usize) -> usize {
        i * (self.w + 1) + j + self.w - i
    }
    fn add(&mut self, i: usize, j: usize, v: f64) {
        if i >= j {
            let k = self.at(i, j);
            self.a[k] += v;
        }
    }
    fn factor(&mut self) {
        for i in 0..self.n {
            let from = i.saturating_sub(self.w);
            for j in from..=i {
                let lo = from.max(j.saturating_sub(self.w));
                let (ri, rj) = (self.at(i, lo), self.at(j, lo));
                let dot: f64 = (0..j - lo).map(|k| self.a[ri + k] * self.a[rj + k]).sum();
                let k = self.at(i, j);
                let v = self.a[k] - dot;
                self.a[k] = if i == j { v.max(1e-9).sqrt() } else { v / self.a[self.at(j, j)] };
            }
        }
    }
    fn solve(&self, b: &mut [f64]) {
        for i in 0..self.n {
            let from = i.saturating_sub(self.w);
            let s: f64 = (from..i).map(|j| self.a[self.at(i, j)] * b[j]).sum();
            b[i] = (b[i] - s) / self.a[self.at(i, i)];
        }
        for i in (0..self.n).rev() {
            b[i] /= self.a[self.at(i, i)];
            let v = b[i];
            for j in i.saturating_sub(self.w)..i {
                b[j] -= self.a[self.at(i, j)] * v;
            }
        }
    }
}

/// Average over windows of `n` neighbours, largest and smallest.
fn windows(v: &[f64], n: usize) -> (f64, f64) {
    let n = n.clamp(1, v.len());
    v.windows(n).map(|w| w.iter().sum::<f64>() / n as f64).fold((0.0, 0.0), |(a, b): (f64, f64), x| (a.max(x), b.min(x)))
}

pub fn plate(p: &Plate, loads: &[Push]) -> Slab {
    let cells = |l: f64| ((l / 0.5).ceil() as usize).clamp(4, 44);
    // number across the shorter side first: a narrower band
    let turn = p.size.1 > p.size.0;
    let (lu, lv) = if turn { (p.size.1, p.size.0) } else { p.size };
    let (nu, nv) = (cells(lu), cells(lv));
    let (su, sv) = (lu / nu as f64, lv / nv as f64);
    let node = |i: usize, j: usize| 3 * (i * (nv + 1) + j);
    let share = |i: usize, n: usize| if i == 0 || i == n { 0.5 } else { 1.0 };
    let t = p.depth / 1000.0;
    let e = ec(p.fck) * 1e3;
    let mut k = Band::new(3 * (nu + 1) * (nv + 1), 3 * (nv + 1) + 2);
    // one strip between two nodes: `s` long, `w` wide, `r` its bending rotation
    let stiff = |s: f64, w: f64| {
        let ei = e * t.powi(3) / 12.0 * w;
        let gj = e * t.powi(3) / 14.4 * w;
        (ei, gj, [[12.0 * ei / s.powi(3), 6.0 * ei / s.powi(2)], [4.0 * ei / s, 2.0 * ei / s]], gj / s)
    };
    let mut strip = |a: usize, b: usize, s: f64, w: f64, bend: usize, twist: usize| {
        let (_, _, [[f, m], [near, far]], tw) = stiff(s, w);
        let d = [a, a + bend, b, b + bend];
        // deflection down, rotation dw/ds
        let q = [[f, m, -f, m], [m, near, -m, far], [-f, -m, f, -m], [m, far, -m, near]];
        for x in 0..4 {
            for y in 0..4 {
                k.add(d[x], d[y], q[x][y]);
            }
        }
        k.add(a + twist, a + twist, tw);
        k.add(b + twist, b + twist, tw);
        k.add(b + twist, a + twist, -tw);
        k.add(a + twist, b + twist, -tw);
    };
    for i in 0..=nu {
        for j in 0..=nv {
            if i < nu {
                strip(node(i, j), node(i + 1, j), su, sv * share(j, nv), 1, 2);
            }
            if j < nv {
                strip(node(i, j), node(i, j + 1), sv, su * share(i, nu), 2, 1);
            }
        }
    }
    for i in 0..=nu {
        for j in 0..=nv {
            k.add(node(i, j), node(i, j), p.spring * su * sv * share(i, nu) * share(j, nv));
        }
    }
    k.factor();

    // columns, seen in the plate's own directions
    let feet: Vec<(f64, f64, f64, f64)> = p.feet.iter().map(|f| if turn { (f.y - p.at.1, f.x - p.at.0, f.by, f.bx) } else { (f.x - p.at.0, f.y - p.at.1, f.bx, f.by) }).collect();
    let d = t - 0.07;
    let mut out = [[0.0f64; 3]; 2];
    let mut soil = 0.0;
    let across = |w: f64, s: f64| ((w / s).round() as usize).max(1);
    for l in loads {
        let mut x = vec![0.0; k.n];
        for (f, a) in feet.iter().zip(&l.acts) {
            // the column spreads through half the thickness on every side
            let (wu, wv) = (f.2 + t, f.3 + t);
            let (mu, mv) = if turn { (a[2], a[1]) } else { (a[1], a[2]) };
            for q in 0..16 {
                let (pu, pv) = (f.0 + wu * ((q % 4) as f64 - 1.5) / 4.0, f.1 + wv * ((q / 4) as f64 - 1.5) / 4.0);
                let (gu, gv) = ((pu / su).clamp(0.0, nu as f64 - 1e-9), (pv / sv).clamp(0.0, nv as f64 - 1e-9));
                let (i, j) = (gu as usize, gv as usize);
                for (di, fu) in [(0, 1.0 - gu.fract()), (1, gu.fract())] {
                    for (dj, fv) in [(0, 1.0 - gv.fract()), (1, gv.fract())] {
                        let n = node(i + di, j + dj);
                        let w = fu * fv / 16.0;
                        x[n] += a[0] * w;
                        x[n + 1] += mu * w;
                        x[n + 2] += mv * w;
                    }
                }
            }
        }
        k.solve(&mut x);
        soil = (0..=nu).flat_map(|i| (0..=nv).map(move |j| (i, j))).map(|(i, j)| x[node(i, j)] * p.spring * su * sv * share(i, nu) * share(j, nv)).sum();

        // moments (sagging positive: tension below) with the twist added, per metre
        for (dir, n_along, n_across, s, w) in [(0usize, nu, nv, su, sv), (1, nv, nu, sv, su)] {
            let at = |i: usize, j: usize| if dir == 0 { node(i, j) } else { node(j, i) };
            let (bend, twist) = if dir == 0 { (1, 2) } else { (2, 1) };
            let half = |f: &(f64, f64, f64, f64)| if dir == 0 { (f.0, f.1, f.2 / 2.0, f.3 / 2.0) } else { (f.1, f.0, f.3 / 2.0, f.2 / 2.0) };
            for i in 0..n_along {
                let (mut lo, mut hi, mut v) = (vec![], vec![], vec![]);
                for j in 0..=n_across {
                    let (a, b) = (at(i, j), at(i + 1, j));
                    let (ei, gj, _, _) = stiff(s, 1.0);
                    let (dw, ra, rb) = (x[b] - x[a], x[a + bend], x[b + bend]);
                    let ma = -ei * (6.0 * dw / s / s - (4.0 * ra + 2.0 * rb) / s);
                    let mb = -ei * (-6.0 * dw / s / s + (2.0 * ra + 4.0 * rb) / s);
                    let (ma, mb) = (-ma, -mb);
                    let tw = (gj * (x[b + twist] - x[a + twist]) / s).abs();
                    // downward load on springs below: the plate dishes under a column
                    lo.push(-ma.min(mb) + tw);
                    hi.push(ma.max(mb) + tw);
                    let q = ei * (12.0 * -dw / s.powi(3) + 6.0 * (ra + rb) / s.powi(2));
                    // only cuts at least d away from a column beside them count
                    let (cu, cv) = ((i as f64 + 0.5) * s, j as f64 * w);
                    let near = feet.iter().map(half).any(|f| (cu - f.0).abs() < f.2 + d && (cv - f.1).abs() < f.3 + 1.5);
                    v.push(if near { 0.0 } else { q });
                }
                let wide = across((2.0 * d + 0.4).max(1.0), w);
                let o = &mut out[dir];
                o[0] = o[0].max(windows(&lo, wide).0);
                o[1] = o[1].max(windows(&hi, wide).0);
                let (a, b) = windows(&v, across(2.5, w));
                o[2] = o[2].max(a).max(-b);
            }
        }
    }
    let pick = |c: usize| if turn { [out[1][c], out[0][c]] } else { [out[0][c], out[1][c]] };
    Slab { bottom: pick(0), top: pick(1), shear: pick(2), soil }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push(p: Vec<f64>) -> Push {
        Push { acts: p.into_iter().map(|p| [p, 0.0, 0.0]).collect(), seismic: false, sideways: false }
    }
    fn foot(x: f64, y: f64) -> Foot {
        Foot { x, y, bx: 0.3, by: 0.3, bar: 16.0 }
    }

    #[test]
    fn a_strip_on_springs_matches_hetenyi() {
        // long strip 1 m wide with a load in the middle: M0 = P / 4λ
        let (t, spring) = (0.3f64, 20_000.0);
        let lambda = (spring / (4.0 * ec(25.0) * 1e3 * t.powi(3) / 12.0)).powf(0.25);
        let feet = [Foot { x: 10.0, y: 0.5, bx: 0.0, by: 0.4, bar: 16.0 }];
        let r = plate(&Plate { feet: &feet, at: (0.0, 0.0), size: (20.0, 1.0), depth: 300.0, fck: 25.0, spring }, &[push(vec![500.0])]);
        // the load is spread over the thickness, which takes w/8 off the peak
        let want = 500.0 / (4.0 * lambda) - 500.0 * t / 8.0;
        assert!((r.bottom[0] / want - 1.0).abs() < 0.08, "{} {want}", r.bottom[0]);
        assert!((r.soil - 500.0).abs() < 0.01, "{}", r.soil);
    }

    #[test]
    fn four_equal_columns() {
        let feet = [foot(0.5, 0.5), foot(4.5, 0.5), foot(0.5, 4.5), foot(4.5, 4.5)];
        let r = plate(&Plate { feet: &feet, at: (0.0, 0.0), size: (5.0, 5.0), depth: 500.0, fck: 25.0, spring: 18_000.0 }, &[push(vec![1000.0; 4])]);
        // the same both ways, bends up between the columns
        assert!((r.top[0] / r.top[1] - 1.0).abs() < 0.02, "{r:?}");
        // statics: (2000·2 − 2000·1.25)/5 = 300 kNm/m on average over the width,
        // a little more in the strips that join the columns
        assert!((280.0..=390.0).contains(&r.top[0]), "{r:?}");
        assert!((r.soil - 4000.0).abs() < 0.1);
    }
}
