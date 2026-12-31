//! Earthquake (IS 1893-1:2016) and wind (IS 875-3:2015) on the frame.

use crate::basis::Basis;
use crate::codes::{min_base_shear, sa_g, wind_k2, zone_factor};
use crate::frame::{Answer, BeamForce, Case, ColumnForce, SLICES, Solved};
use crate::loads::Mass;
use serde::{Deserialize, Serialize};

/// Two bars this many boundaries: moments, shears and one twist.
pub const BEAM_N: usize = 2 * (SLICES + 1) + 1;

/// Forces kept as plain numbers so that cases can be combined.
pub fn flat_beam(f: &BeamForce) -> [f64; BEAM_N] {
    let mut o = [0.0; BEAM_N];
    o[..=SLICES].copy_from_slice(&f.m);
    o[SLICES + 1..2 * (SLICES + 1)].copy_from_slice(&f.v);
    o[BEAM_N - 1] = f.t;
    o
}
pub fn flat_column(f: &ColumnForce) -> [f64; 7] {
    [f.n, f.vx, f.vy, f.mx[0], f.mx[1], f.my[0], f.my[1]]
}

#[derive(Debug, Clone)]
pub struct Flat {
    pub beams: Vec<[f64; BEAM_N]>,
    pub columns: Vec<[f64; 7]>,
    pub floors: Vec<[f64; 3]>,
}

impl Flat {
    pub fn of(a: &Answer) -> Flat {
        Flat { beams: a.beams.iter().map(flat_beam).collect(), columns: a.columns.iter().map(flat_column).collect(), floors: a.floors.clone() }
    }
    fn zip(&mut self, o: &[&Flat], f: &dyn Fn(f64, &[f64]) -> f64) {
        let mut buf = vec![0.0; o.len()];
        macro_rules! each {
            ($part:ident) => {
                for i in 0..self.$part.len() {
                    for j in 0..self.$part[i].len() {
                        for (k, x) in o.iter().enumerate() {
                            buf[k] = x.$part[i][j];
                        }
                        self.$part[i][j] = f(self.$part[i][j], &buf);
                    }
                }
            };
        }
        each!(beams);
        each!(columns);
        each!(floors);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FloorForce {
    pub level: usize,
    /// Above the ground, m.
    pub height: f64,
    /// Seismic weight, kN.
    pub weight: f64,
    pub x: f64,
    pub y: f64,
    pub shear_x: f64,
    pub shear_y: f64,
    pub wind_x: f64,
    pub wind_y: f64,
    /// Drift as a share of the storey height, per direction.
    pub drift_x: f64,
    pub drift_y: f64,
    /// Centre of mass and of stiffness.
    pub mass: [f64; 2],
    pub rigid: [f64; 2],
    /// Sideways stiffness of the storey below this floor, kN/m.
    pub stiff_x: f64,
    pub stiff_y: f64,
    /// Stability index (IS 456 Annex E).
    pub q_x: f64,
    pub q_y: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mode {
    pub period: f64,
    pub mass_x: f64,
    pub mass_y: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Lateral {
    pub weight: f64,
    pub height: f64,
    pub length_x: f64,
    pub length_y: f64,
    /// Natural period of the code formula and the design coefficient, per direction.
    pub period: [f64; 2],
    pub ah: [f64; 2],
    pub base: [f64; 2],
    pub least: f64,
    pub dynamic: bool,
    /// Why the response spectrum was used, or not.
    pub method: String,
    pub modes: Vec<Mode>,
    pub base_dynamic: [f64; 2],
    pub scale: [f64; 2],
    pub wind_pressure: f64,
    pub wind_base: [f64; 2],
    pub floors: Vec<FloorForce>,
    pub irregular: Vec<String>,
}

pub struct Building<'a> {
    pub masses: &'a [Mass],
    /// Height of each level above the ground, m.
    pub heights: &'a [f64],
    pub storeys: &'a [f64],
    /// Outline of each level: lowest and highest corner.
    pub outline: &'a [([f64; 2], [f64; 2])],
}

/// Cases of the sideways loads: wind X, wind Y, earthquake X with the twist
/// one way and the other, earthquake Y likewise.
pub struct Effects {
    pub cases: [Flat; 6],
    pub report: Lateral,
}

/// Forces at the floors through a point, about the origin.
fn through(f: [f64; 2], at: [f64; 2], twist: f64) -> [f64; 3] {
    [f[0], f[1], f[1] * at[0] - f[0] * at[1] + twist]
}

/// Eigenvalues and vectors of a symmetric matrix by Jacobi rotations.
fn jacobi(mut a: Vec<Vec<f64>>) -> (Vec<f64>, Vec<Vec<f64>>) {
    let n = a.len();
    let mut v: Vec<Vec<f64>> = (0..n).map(|i| (0..n).map(|j| f64::from(i == j)).collect()).collect();
    for _ in 0..60 {
        let off: f64 = (0..n).flat_map(|i| (0..i).map(move |j| (i, j))).map(|(i, j)| a[i][j] * a[i][j]).sum();
        let all: f64 = (0..n).map(|i| a[i][i] * a[i][i]).sum();
        if off <= all * 1e-22 {
            break;
        }
        for p in 0..n {
            for q in p + 1..n {
                if a[p][q].abs() < 1e-300 {
                    continue;
                }
                let t = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
                let t = t.signum() / (t.abs() + (t * t + 1.0).sqrt());
                let t = if t == 0.0 { 1.0 } else { t };
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for k in 0..n {
                    let (x, y) = (a[k][p], a[k][q]);
                    a[k][p] = c * x - s * y;
                    a[k][q] = s * x + c * y;
                }
                for k in 0..n {
                    let (x, y) = (a[p][k], a[q][k]);
                    a[p][k] = c * x - s * y;
                    a[q][k] = s * x + c * y;
                }
                for row in v.iter_mut() {
                    let (x, y) = (row[p], row[q]);
                    row[p] = c * x - s * y;
                    row[q] = s * x + c * y;
                }
            }
        }
    }
    ((0..n).map(|i| a[i][i]).collect(), v)
}

/// IS 1893-1:2016 cl. 7.7.5.3 – coefficient between two modes, 5 % damping.
fn cqc(ti: f64, tj: f64) -> f64 {
    let b = if ti > tj { tj / ti } else { ti / tj };
    let z = 0.05f64;
    8.0 * z * z * (1.0 + b) * b.powf(1.5) / ((1.0 - b * b).powi(2) + 4.0 * z * z * b * (1.0 + b).powi(2))
}

pub fn run(b: &Basis, s: &Solved, bl: &Building) -> Effects {
    let n = bl.masses.len();
    let empty = || vec![[0.0; 3]; n];
    let solve = |f: Vec<[f64; 3]>| Flat::of(&s.run(&Case { floors: f, ..Default::default() }));
    let cm: Vec<[f64; 2]> = bl.masses.iter().map(|m| { let c = m.centre(); [c.x, c.y] }).collect();
    let w: Vec<f64> = bl.masses.iter().map(|m| m.w).collect();
    let total: f64 = w.iter().sum();
    let height = *bl.heights.last().unwrap_or(&0.0);
    let size = |d: usize| bl.outline.iter().map(|(lo, hi)| hi[d] - lo[d]).fold(1.0, f64::max);

    // flexibility: movement of every floor for a unit force at each centre of mass
    let mut flex = vec![vec![0.0; 3 * n]; 3 * n];
    for f in 0..n {
        for k in 0..3 {
            let mut load = empty();
            load[f] = match k {
                0 => through([1.0, 0.0], cm[f], 0.0),
                1 => through([0.0, 1.0], cm[f], 0.0),
                _ => [0.0, 0.0, 1.0],
            };
            let a = s.run(&Case { floors: load, ..Default::default() });
            for (g, u) in a.floors.iter().enumerate() {
                flex[3 * g][3 * f + k] = u[0] - u[2] * cm[g][1];
                flex[3 * g + 1][3 * f + k] = u[1] + u[2] * cm[g][0];
                flex[3 * g + 2][3 * f + k] = u[2];
            }
        }
    }
    // centre of stiffness: a push through it does not twist the floor
    let rigid: Vec<[f64; 2]> = (0..n)
        .map(|f| {
            let (x, y, t) = (flex[3 * f + 2][3 * f], flex[3 * f + 2][3 * f + 1], flex[3 * f + 2][3 * f + 2]);
            [cm[f][0] - y / t, cm[f][1] + x / t]
        })
        .collect();

    // static method
    let z = zone_factor(b.zone);
    let period = [0.09 * height / size(0).sqrt(), 0.09 * height / size(1).sqrt()];
    let coefficient = |t: f64, dynamic: bool| z / 2.0 * b.importance / b.response * sa_g(t, b.soil, dynamic);
    let least = min_base_shear(b.zone);
    let ah = period.map(|t| coefficient(t, false).max(least));
    let base = ah.map(|a| a * total);
    let wh: f64 = w.iter().zip(bl.heights).map(|(w, h)| w * h * h).sum();
    let share: Vec<f64> = w.iter().zip(bl.heights).map(|(w, h)| if wh > 0.0 { w * h * h / wh } else { 0.0 }).collect();
    let mut q: Vec<[f64; 2]> = share.iter().map(|s| [s * base[0], s * base[1]]).collect();
    let straight = |d: usize, q: &[[f64; 2]]| -> Vec<[f64; 3]> { (0..n).map(|f| through(if d == 0 { [q[f][0], 0.0] } else { [0.0, q[f][1]] }, cm[f], 0.0)).collect() };
    let stat = [solve(straight(0, &q)), solve(straight(1, &q))];

    // vibration
    let mass: Vec<f64> = (0..n).flat_map(|f| [w[f], w[f], bl.masses[f].polar()]).map(|w| (w / 9.81).sqrt()).collect();
    let a: Vec<Vec<f64>> = (0..3 * n).map(|i| (0..3 * n).map(|j| mass[i] * (flex[i][j] + flex[j][i]) / 2.0 * mass[j]).collect()).collect();
    let (l, v) = jacobi(a);
    let mut order: Vec<usize> = (0..3 * n).filter(|i| l[*i] > 1e-12).collect();
    order.sort_by(|a, b| l[*b].total_cmp(&l[*a]));
    let all_mass = total / 9.81;
    let mut modes = Vec::new();
    let mut kept: Vec<(usize, f64, [f64; 2])> = Vec::new();
    let mut reached = [0.0; 2];
    for i in order {
        if reached.iter().all(|r| *r > 0.95) || kept.len() >= 24 {
            break;
        }
        let t = 2.0 * std::f64::consts::PI * l[i].sqrt();
        // the vectors are mass-normalised already
        let g = [0, 1].map(|d| (0..n).map(|f| v[3 * f + d][i] * mass[3 * f + d]).sum::<f64>());
        let m = g.map(|g| g * g / all_mass);
        (0..2).for_each(|d| reached[d] += m[d]);
        modes.push(Mode { period: t, mass_x: m[0], mass_y: m[1] });
        kept.push((i, t, g));
    }

    // what the shape of the building says about the method
    let mut irregular = Vec::new();
    let stiffness = |d: usize, u: &[[f64; 3]], q: &[[f64; 2]]| -> Vec<(f64, f64)> {
        let at = |f: usize| if d == 0 { u[f][0] - u[f][2] * cm[f][1] } else { u[f][1] + u[f][2] * cm[f][0] };
        (0..n)
            .map(|f| {
                let shear: f64 = q[f..].iter().map(|q| q[d]).sum();
                let move_ = at(f) - if f > 0 { at(f - 1) } else { 0.0 };
                (shear / move_.abs().max(1e-9), move_)
            })
            .collect()
    };
    let st = [stiffness(0, &stat[0].floors, &q), stiffness(1, &stat[1].floors, &q)];
    for d in 0..2 {
        let name = ["X", "Y"][d];
        for f in 1..n.saturating_sub(1) {
            if st[d][f].0 < 0.999 * st[d][f + 1].0 && share[f] > 0.0 && st[d][f].0 < 0.7 * st[d][f + 1].0 {
                irregular.push(format!("Storey {f} is much softer than the one above it along {name}"));
            }
        }
        let e = (1..n).map(|f| (cm[f][1 - d] - rigid[f][1 - d]).abs() / size(1 - d)).fold(0.0, f64::max);
        if e > 0.20 {
            irregular.push(format!("The weight and the stiffness are {:.0} % of the width apart for forces along {name}: the building twists", e * 100.0));
        }
    }
    for f in 2..n {
        if w[f] > 1.5 * w[f - 1] && w[f - 1] > 0.0 {
            irregular.push(format!("Floor {f} is more than half again as heavy as the one below it"));
        }
        let area = |i: usize| (bl.outline[i].1[0] - bl.outline[i].0[0]) * (bl.outline[i].1[1] - bl.outline[i].0[1]);
        if area(f) < 0.75 * area(f - 1) && f < n - 1 {
            irregular.push(format!("Floor {f} steps back from the one below it"));
        }
    }
    if let (Some(a), Some(_)) = (modes.first(), modes.get(1))
        && a.mass_x < 0.4
        && a.mass_y < 0.4
        && n > 2
    {
        irregular.push("The slowest swing of the building is a twist".into());
    }
    let dynamic = !(b.zone <= 2 && height < 15.0 && irregular.is_empty());
    let method = if dynamic {
        if b.zone > 2 {
            "Response spectrum: the static method is allowed only for regular buildings below 15 m in zone II (cl. 7.7.1).".to_string()
        } else if height >= 15.0 {
            "Response spectrum: the building is 15 m or higher (cl. 7.7.1).".to_string()
        } else {
            "Response spectrum: the building is irregular (cl. 7.7.1).".to_string()
        }
    } else {
        "Equivalent static method: regular building below 15 m in zone II (cl. 7.7.1).".to_string()
    };

    let mut base_dynamic = [0.0; 2];
    let mut scale = [1.0; 2];
    let mut quake = stat.clone();
    if dynamic && !kept.is_empty() {
        for d in 0..2 {
            // floor forces of each mode, and the member forces they cause
            let forces: Vec<Vec<[f64; 3]>> = kept
                .iter()
                .map(|(i, t, g)| {
                    let acc = coefficient(*t, true) * 9.81 * g[d];
                    (0..n)
                        .map(|f| {
                            let p = [0, 1, 2].map(|k| v[3 * f + k][*i] * mass[3 * f + k] * acc);
                            through([p[0], p[1]], cm[f], p[2])
                        })
                        .collect()
                })
                .collect();
            let shear: Vec<f64> = forces.iter().map(|f| f.iter().map(|q| q[d]).sum()).collect();
            let rho: Vec<Vec<f64>> = kept.iter().map(|a| kept.iter().map(|b| cqc(a.1, b.1)).collect()).collect();
            let combine = |r: &[f64]| {
                let mut s = 0.0;
                for i in 0..r.len() {
                    for j in 0..r.len() {
                        s += r[i] * rho[i][j] * r[j];
                    }
                }
                s.max(0.0).sqrt()
            };
            base_dynamic[d] = combine(&shear);
            scale[d] = (base[d] / base_dynamic[d].max(1e-9)).max(1.0);
            let answers: Vec<Flat> = forces.into_iter().map(&solve).collect();
            // the spectrum gives sizes only: the static case gives the signs
            quake[d].zip(&answers.iter().collect::<Vec<_>>(), &|st, r| {
                let v = combine(r) * scale[d];
                if st < 0.0 { -v } else { v }
            });
            for (f, q) in q.iter_mut().enumerate() {
                let above = |g: usize| combine(&answers.iter().map(|a| shear_of(a, s, g, d)).collect::<Vec<_>>()) * scale[d];
                q[d] = above(f) - if f + 1 < n { above(f + 1) } else { 0.0 };
            }
        }
    }
    // twist from the offset of the mass and the 5 % the code adds (cl. 7.8.2)
    let twist = |d: usize, k: usize| -> Vec<[f64; 3]> {
        (0..n)
            .map(|f| {
                let o = 1 - d;
                let es = cm[f][o] - rigid[f][o];
                let extra = 0.05 * size(o) * if es < 0.0 { -1.0 } else { 1.0 };
                let e = if k == 0 { 0.5 * es + extra } else { -extra };
                [0.0, 0.0, q[f][d] * e * if d == 0 { -1.0 } else { 1.0 }]
            })
            .collect()
    };
    let with_twist = |d: usize, k: usize| {
        let mut e = quake[d].clone();
        e.zip(&[&solve(twist(d, k))], &|a, t| a + t[0]);
        e
    };
    // wind on the faces
    let k2 = wind_k2(b.terrain, height);
    let vz = b.wind_speed * k2;
    let pz = 0.6 * vz * vz / 1000.0;
    // cl. 7.2: Kd 0.9, Ka 0.9 for a face of 25 m² or so, Kc 0.9, but never under 0.7 pz
    let pd = (pz * 0.9 * 0.9 * 0.9).max(0.7 * pz);
    let wind: Vec<[f64; 2]> = (0..n)
        .map(|f| {
            if f == 0 {
                return [0.0; 2];
            }
            let up = bl.storeys.get(f).map_or(b.parapet, |h| h / 2.0);
            let face = bl.storeys[f - 1] / 2.0 + up;
            // pushes on the windward and pulls on the leeward side: 0.8 + 0.5
            let (lo, hi) = bl.outline[f];
            [1.3 * pd * face * (hi[1] - lo[1]), 1.3 * pd * face * (hi[0] - lo[0])]
        })
        .collect();
    let blow = |d: usize| -> Flat {
        solve(
            (0..n)
                .map(|f| {
                    let (lo, hi) = bl.outline[f];
                    through(if d == 0 { [wind[f][0], 0.0] } else { [0.0, wind[f][1]] }, [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0], 0.0)
                })
                .collect(),
        )
    };
    let gusts = [blow(0), blow(1)];

    // drift at the corners of each floor, with the twist
    let quakes = [with_twist(0, 0), with_twist(0, 1), with_twist(1, 0), with_twist(1, 1)];
    let mut floors = Vec::new();
    for f in 0..n {
        let below = if f == 0 { b.foundation_depth.max(0.5) } else { bl.storeys[f - 1] };
        let drift = |d: usize| {
            let (lo, hi) = bl.outline[f];
            let mut worst: f64 = 0.0;
            for e in &quakes[2 * d..2 * d + 2] {
                for c in [lo[1 - d], hi[1 - d]] {
                    let at = |g: usize| if d == 0 { e.floors[g][0] - e.floors[g][2] * c } else { e.floors[g][1] + e.floors[g][2] * c };
                    worst = worst.max((at(f) - if f > 0 { at(f - 1) } else { 0.0 }).abs() / below);
                }
            }
            worst
        };
        let above: f64 = w[f..].iter().sum();
        let sum = |d: usize| q[f..].iter().map(|q| q[d]).sum::<f64>();
let index = |d: usize| above / (st[d][f].0 * below).max(1e-9);
        floors.push(FloorForce {
            level: f,
            height: bl.heights[f],
            weight: w[f],
            x: q[f][0],
            y: q[f][1],
            shear_x: sum(0),
            shear_y: sum(1),
            wind_x: wind[f][0],
            wind_y: wind[f][1],
            drift_x: drift(0),
            drift_y: drift(1),
            mass: cm[f],
            rigid: rigid[f],
            stiff_x: st[0][f].0,
            stiff_y: st[1][f].0,
            q_x: index(0),
            q_y: index(1),
        });
    }
    let [ea, eb, ec, ed] = quakes;
    let [wx, wy] = gusts;
    Effects {
        cases: [wx, wy, ea, eb, ec, ed],
        report: Lateral {
            weight: total,
            height,
            length_x: size(0),
            length_y: size(1),
            period,
            ah,
            base,
            least,
            dynamic,
            method,
            modes,
            base_dynamic,
            scale,
            wind_pressure: pd,
            wind_base: [0, 1].map(|d| wind.iter().map(|w| w[d]).sum()),
            floors,
            irregular,
        },
    }
}

/// Shear in the columns under floor `g`.
fn shear_of(a: &Flat, s: &Solved, g: usize, d: usize) -> f64 {
    s.columns_under(g).map(|c| a.columns[c][1 + d]).sum()
}

/// One factored combination: dead, live, then the six sideways cases.
#[derive(Debug, Clone, Copy)]
pub struct Combo {
    pub k: [f64; 8],
    pub seismic: bool,
    pub name: &'static str,
}

impl Combo {
    pub fn beam(&self, c: &[&[f64; BEAM_N]; 8], i: usize) -> f64 {
        self.k.iter().zip(c).map(|(k, v)| k * v[i]).sum()
    }
    pub fn column(&self, c: &[&[f64; 7]; 8]) -> [f64; 7] {
        std::array::from_fn(|i| self.k.iter().zip(c).map(|(k, v)| k * v[i]).sum())
    }
}

/// Limit state combinations: IS 456 Table 18 and IS 1893-1:2016 cl. 6.3, with
/// the full force one way and 30 % the other.
pub fn combos() -> Vec<Combo> {
    let mut out = vec![Combo { k: [1.5, 1.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], seismic: false, name: "1.5 (DL + LL)" }];
    let forms = |wind: bool| [(1.2, 1.2, 1.2, if wind { "1.2 (DL + LL ± WL)" } else { "1.2 (DL + LL ± EL)" }), (1.5, 0.0, 1.5, if wind { "1.5 (DL ± WL)" } else { "1.5 (DL ± EL)" }), (0.9, 0.0, 1.5, if wind { "0.9 DL ± 1.5 WL" } else { "0.9 DL ± 1.5 EL" })];
    for (d, l, w, name) in forms(true) {
        for side in 0..2 {
            for sign in [1.0, -1.0] {
                let mut k = [d, l, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
                k[2 + side] = w * sign;
                out.push(Combo { k, seismic: false, name });
            }
        }
    }
    for (d, l, e, name) in forms(false) {
        for main in 0..4 {
            for sign in [1.0, -1.0] {
                for other in [0.3, -0.3] {
                    let mut k = [d, l, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
                    k[4 + main] = e * sign;
                    k[if main < 2 { 6 } else { 4 }] = e * other;
                    out.push(Combo { k, seismic: true, name });
                }
            }
        }
    }
    out
}

/// Working load combinations for the soil: dead, live, sideways.
pub fn service() -> Vec<Combo> {
    let mut out = vec![Combo { k: [1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], seismic: false, name: "DL + LL" }];
    for c in combos().into_iter().skip(1) {
        let f = c.k[2..].iter().fold(0.0f64, |a, b| a.max(b.abs()));
        let live = c.k[1] > 0.0;
        // IS 456 Table 18: live and sideways loads together at 80 %
        let v = if live { 0.8 } else { 1.0 };
        let k = std::array::from_fn(|i| match i {
            0 => if c.k[0] < 1.0 { 0.9 } else { 1.0 },
            1 => if live { v } else { 0.0 },
            _ => c.k[i] / f * v,
        });
        out.push(Combo { k, seismic: c.seismic, name: if live { "DL + 0.8 (LL ± EL or WL)" } else { "DL ± EL or WL" } });
    }
    out
}
