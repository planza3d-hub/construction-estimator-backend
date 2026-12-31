//! Linear analysis of a building frame by the stiffness method.
//!
//! Beams lie in the floors, columns are vertical. Every floor is a rigid plate
//! in its own plane: it has two sways and one twist, and each joint has its
//! own vertical movement and two rotations. Units: kN, m.

/// Slices of a beam at which its load and forces are kept.
pub const SLICES: usize = 12;

#[derive(Debug, Clone)]
pub struct Joint {
    pub x: f64,
    pub y: f64,
    /// Floor it belongs to; `None` is a support on the foundation.
    pub floor: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct BeamBar {
    pub i: usize,
    pub j: usize,
    /// kNm² for bending, kNm² for twist.
    pub ei: f64,
    pub gj: f64,
}

#[derive(Debug, Clone)]
pub struct ColumnBar {
    /// Lower and upper joint.
    pub i: usize,
    pub j: usize,
    pub height: f64,
    pub ea: f64,
    /// Bending that moves it along X, and along Y.
    pub ei_x: f64,
    pub ei_y: f64,
    pub gj: f64,
}

/// One set of loads.
#[derive(Debug, Clone, Default)]
pub struct Case {
    /// Per beam: load on each slice, kN/m downwards.
    pub beams: Vec<[f64; SLICES]>,
    /// Vertical force on joints, kN downwards.
    pub joints: Vec<(usize, f64)>,
    /// Per floor: force along X, along Y and twist about the origin.
    pub floors: Vec<[f64; 3]>,
}

/// Forces along a beam at the slice boundaries. Moment + is sagging.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeamForce {
    pub m: [f64; SLICES + 1],
    pub v: [f64; SLICES + 1],
    pub t: f64,
}

/// Forces in a column. `n` compression +. Moments at the bottom and the top.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ColumnForce {
    pub n: f64,
    pub vx: f64,
    pub vy: f64,
    pub mx: [f64; 2],
    pub my: [f64; 2],
}

#[derive(Debug, Clone)]
pub struct Answer {
    pub beams: Vec<BeamForce>,
    pub columns: Vec<ColumnForce>,
    /// Per floor: sway along X, along Y, twist about the origin.
    pub floors: Vec<[f64; 3]>,
    /// Vertical movement of each joint, m (+ up).
    pub joints: Vec<f64>,
}

#[derive(Debug, Clone, Default)]
pub struct Frame {
    pub joints: Vec<Joint>,
    pub beams: Vec<BeamBar>,
    pub columns: Vec<ColumnBar>,
    pub floors: usize,
    /// The foundation holds the columns without turning.
    pub fixed_base: bool,
}

/// Symmetric matrix kept as columns up to their first entry, solved by LDLᵀ.
struct Skyline {
    first: Vec<usize>,
    start: Vec<usize>,
    a: Vec<f64>,
}

impl Skyline {
    fn new(first: Vec<usize>) -> Self {
        let mut start = Vec::with_capacity(first.len() + 1);
        let mut n = 0;
        for (j, f) in first.iter().enumerate() {
            start.push(n);
            n += j - f + 1;
        }
        start.push(n);
        Skyline { first, start, a: vec![0.0; n] }
    }
    fn add(&mut self, i: usize, j: usize, v: f64) {
        let (i, j) = if i <= j { (i, j) } else { (j, i) };
        self.a[self.start[j] + i - self.first[j]] += v;
    }
    fn factor(&mut self) -> Result<(), usize> {
        let n = self.first.len();
        let biggest = (0..n).map(|j| self.a[self.start[j + 1] - 1].abs()).fold(0.0, f64::max);
        for j in 0..n {
            let fj = self.first[j];
            let (done, rest) = self.a.split_at_mut(self.start[j]);
            let col = &mut rest[..j - fj + 1];
            for i in fj..j {
                let fi = self.first[i];
                let from = fi.max(fj);
                let ci = &done[self.start[i]..];
                let s: f64 = (from..i).map(|k| ci[k - fi] * col[k - fj]).sum();
                col[i - fj] -= s;
            }
            let mut d = col[j - fj];
            for i in fj..j {
                let di = done[self.start[i + 1] - 1];
                let u = col[i - fj];
                let l = u / di;
                d -= l * u;
                col[i - fj] = l;
            }
            if d <= biggest * 1e-13 {
                return Err(j);
            }
            col[j - fj] = d;
        }
        Ok(())
    }
    fn solve(&self, b: &mut [f64]) {
        let n = self.first.len();
        for j in 0..n {
            let c = &self.a[self.start[j]..];
            let f = self.first[j];
            let s: f64 = (f..j).map(|k| c[k - f] * b[k]).sum();
            b[j] -= s;
        }
        for (j, v) in b.iter_mut().enumerate() {
            *v /= self.a[self.start[j + 1] - 1];
        }
        for j in (0..n).rev() {
            let c = &self.a[self.start[j]..];
            let f = self.first[j];
            let x = b[j];
            for k in f..j {
                b[k] -= c[k - f] * x;
            }
        }
    }
}

type Row = Vec<(usize, f64)>;

pub struct Solved<'a> {
    frame: &'a Frame,
    k: Skyline,
    joint: Vec<Option<usize>>,
    turn: Vec<Option<usize>>,
    sway: usize,
}

const BEND: [[f64; 4]; 4] = [[12.0, 6.0, -12.0, 6.0], [6.0, 4.0, -6.0, 2.0], [-12.0, -6.0, 12.0, -6.0], [6.0, 2.0, -6.0, 4.0]];

fn bend(ei: f64, l: f64) -> [[f64; 4]; 4] {
    let mut k = BEND;
    for (r, row) in k.iter_mut().enumerate() {
        for (c, v) in row.iter_mut().enumerate() {
            let turns = r % 2 + c % 2;
            *v *= ei / l.powi(3 - turns as i32);
        }
    }
    k
}

impl Frame {
    pub fn solve(&self) -> Result<Solved<'_>, String> {
        // joints floor by floor, then the sways of the floors
        let mut order: Vec<usize> = (0..self.joints.len()).collect();
        order.sort_by(|a, b| {
            let k = |i: usize| (self.joints[i].floor.map_or(0, |f| f + 1), self.joints[i].x + self.joints[i].y * 1e-3);
            let (a, b) = (k(*a), k(*b));
            a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
        });
        let mut joint = vec![None; self.joints.len()];
        let mut turn = vec![None; self.joints.len()];
        let mut n = 0;
        for i in order {
            if self.joints[i].floor.is_some() {
                joint[i] = Some(n);
                turn[i] = Some(n + 1);
                n += 3;
            } else if !self.fixed_base {
                turn[i] = Some(n);
                n += 2;
            }
        }
        let sway = n;
        n += 3 * self.floors;

        let mut s = Solved { frame: self, k: Skyline::new(vec![]), joint, turn, sway };
        let mut first: Vec<usize> = (0..n).collect();
        let mut parts: Vec<(Vec<Row>, Vec<Vec<f64>>)> = Vec::new();
        for b in &self.beams {
            let l = self.len(b);
            let k4 = bend(b.ei, l);
            parts.push((s.beam_rows(b).to_vec(), k4.iter().map(|r| r.to_vec()).collect()));
            parts.push((s.twist_rows(b).to_vec(), spring(b.gj / l)));
        }
        for c in &self.columns {
            for (rows, ei) in [(s.column_rows(c, true), c.ei_x), (s.column_rows(c, false), c.ei_y)] {
                parts.push((rows.to_vec(), bend(ei, c.height).iter().map(|r| r.to_vec()).collect()));
            }
            parts.push((vec![s.up(c.i), s.up(c.j)], spring(c.ea / c.height)));
            parts.push((vec![s.twist(c.i), s.twist(c.j)], spring(c.gj / c.height)));
        }
        for (rows, _) in &parts {
            let lo = rows.iter().flatten().map(|(d, _)| *d).min();
            if let Some(lo) = lo {
                for (d, _) in rows.iter().flatten() {
                    first[*d] = first[*d].min(lo);
                }
            }
        }
        s.k = Skyline::new(first);
        for (rows, k) in &parts {
            // full product Tᵀ k T, upper half only
            let mut dofs: Vec<usize> = rows.iter().flatten().map(|(d, _)| *d).collect();
            dofs.sort_unstable();
            dofs.dedup();
            let t: Vec<Vec<f64>> = rows.iter().map(|r| dofs.iter().map(|d| r.iter().filter(|(x, _)| x == d).map(|(_, v)| v).sum()).collect()).collect();
            for a in 0..dofs.len() {
                for b in a..dofs.len() {
                    let mut v = 0.0;
                    for (r, tr) in t.iter().enumerate() {
                        for (c, tc) in t.iter().enumerate() {
                            v += tr[a] * k[r][c] * tc[b];
                        }
                    }
                    if v != 0.0 {
                        s.k.add(dofs[a], dofs[b], v);
                    }
                }
            }
        }
        // a floor with no column has nothing against swaying
        for f in 0..3 * self.floors {
            let d = sway + f;
            let at = s.k.start[d + 1] - 1;
            if s.k.a[at] == 0.0 {
                s.k.a[at] = 1.0;
            }
        }
        s.k.factor().map_err(|d| {
            let j = s.turn.iter().position(|t| t.is_some_and(|t| (t.saturating_sub(1)..t + 2).contains(&d)));
            match j {
                Some(j) => format!("a joint at ({:.2}, {:.2}) is not held by any column", self.joints[j].x, self.joints[j].y),
                None => "a floor can move sideways freely".to_string(),
            }
        })?;
        Ok(s)
    }

    fn len(&self, b: &BeamBar) -> f64 {
        let (a, c) = (&self.joints[b.i], &self.joints[b.j]);
        (a.x - c.x).hypot(a.y - c.y)
    }
}

fn spring(k: f64) -> Vec<Vec<f64>> {
    vec![vec![k, -k], vec![-k, k]]
}

impl Solved<'_> {
    /// Columns that carry floor `f`.
    pub fn columns_under(&self, f: usize) -> impl Iterator<Item = usize> + '_ {
        self.frame.columns.iter().enumerate().filter(move |(_, c)| self.frame.joints[c.j].floor == Some(f)).map(|(i, _)| i)
    }
    fn up(&self, j: usize) -> Row {
        self.joint[j].map(|d| vec![(d, 1.0)]).unwrap_or_default()
    }
    fn twist(&self, j: usize) -> Row {
        self.frame.joints[j].floor.map(|f| vec![(self.sway + 3 * f + 2, 1.0)]).unwrap_or_default()
    }
    /// Rotation about X (0) or Y (1), times `k`.
    fn rot(&self, j: usize, axis: usize, k: f64) -> Row {
        self.turn[j].map(|d| vec![(d + axis, k)]).unwrap_or_default()
    }
    fn dir(&self, b: &BeamBar) -> (f64, f64) {
        let (a, c) = (&self.frame.joints[b.i], &self.frame.joints[b.j]);
        let l = self.frame.len(b);
        ((c.x - a.x) / l, (c.y - a.y) / l)
    }
    fn beam_rows(&self, b: &BeamBar) -> [Row; 4] {
        let (c, s) = self.dir(b);
        let slope = |j| [self.rot(j, 0, s), self.rot(j, 1, -c)].concat();
        [self.up(b.i), slope(b.i), self.up(b.j), slope(b.j)]
    }
    fn twist_rows(&self, b: &BeamBar) -> [Row; 2] {
        let (c, s) = self.dir(b);
        let tw = |j| [self.rot(j, 0, c), self.rot(j, 1, s)].concat();
        [tw(b.i), tw(b.j)]
    }
    fn column_rows(&self, c: &ColumnBar, x: bool) -> [Row; 4] {
        let move_ = |j: usize| -> Row {
            let p = &self.frame.joints[j];
            p.floor
                .map(|f| {
                    let d = self.sway + 3 * f;
                    if x { vec![(d, 1.0), (d + 2, -p.y)] } else { vec![(d + 1, 1.0), (d + 2, p.x)] }
                })
                .unwrap_or_default()
        };
        let lean = |j: usize| if x { self.rot(j, 1, 1.0) } else { self.rot(j, 0, -1.0) };
        [move_(c.i), lean(c.i), move_(c.j), lean(c.j)]
    }

    pub fn run(&self, case: &Case) -> Answer {
        let f = self.frame;
        let n = self.k.first.len();
        let mut p = vec![0.0; n];
        let put = |p: &mut Vec<f64>, row: &Row, v: f64| {
            for (d, k) in row {
                p[*d] += k * v;
            }
        };
        let mut held = vec![[0.0; 4]; f.beams.len()];
        for (bi, b) in f.beams.iter().enumerate() {
            let Some(q) = case.beams.get(bi) else { continue };
            let l = f.len(b);
            let ds = l / SLICES as f64;
            let mut e = [0.0; 4];
            for (k, q) in q.iter().enumerate() {
                if *q == 0.0 {
                    continue;
                }
                // two Gauss points per slice: exact for these cubic shapes
                for g in [0.5 - 0.288_675_134_594_813, 0.5 + 0.288_675_134_594_813] {
                    let s = (k as f64 + g) / SLICES as f64;
                    let w = -q * ds * 0.5;
                    e[0] += w * (1.0 - 3.0 * s * s + 2.0 * s * s * s);
                    e[1] += w * l * (s - 2.0 * s * s + s * s * s);
                    e[2] += w * (3.0 * s * s - 2.0 * s * s * s);
                    e[3] += w * l * (s * s * s - s * s);
                }
            }
            for (row, v) in self.beam_rows(b).iter().zip(e) {
                put(&mut p, row, v);
            }
            held[bi] = e;
        }
        for (j, v) in &case.joints {
            put(&mut p, &self.up(*j), -v);
        }
        for (fl, v) in case.floors.iter().enumerate() {
            for (k, v) in v.iter().enumerate() {
                p[self.sway + 3 * fl + k] += v;
            }
        }
        self.k.solve(&mut p);
        let val = |row: &Row| row.iter().map(|(d, k)| p[*d] * k).sum::<f64>();

        let beams = f
            .beams
            .iter()
            .enumerate()
            .map(|(bi, b)| {
                let l = f.len(b);
                let d: Vec<f64> = self.beam_rows(b).iter().map(val).collect();
                let k = bend(b.ei, l);
                let end = |r: usize| (0..4).map(|c| k[r][c] * d[c]).sum::<f64>() - held[bi][r];
                let (r1, m1) = (end(0), end(1));
                let zero = [0.0; SLICES];
                let q = case.beams.get(bi).unwrap_or(&zero);
                let ds = l / SLICES as f64;
                let (mut v, mut m) = ([0.0; SLICES + 1], [0.0; SLICES + 1]);
                (v[0], m[0]) = (r1, -m1);
                for s in 0..SLICES {
                    v[s + 1] = v[s] - q[s] * ds;
                    m[s + 1] = m[s] + (v[s] + v[s + 1]) / 2.0 * ds;
                }
                let tw = self.twist_rows(b);
                BeamForce { m, v, t: b.gj / l * (val(&tw[1]) - val(&tw[0])) }
            })
            .collect();
        let columns = f
            .columns
            .iter()
            .map(|c| {
                let part = |x: bool, ei: f64| {
                    let d: Vec<f64> = self.column_rows(c, x).iter().map(val).collect();
                    let k = bend(ei, c.height);
                    let end = |r: usize| (0..4).map(|q| k[r][q] * d[q]).sum::<f64>();
                    (end(2), [-end(1), end(3)])
                };
                let (vx, mx) = part(true, c.ei_x);
                let (vy, my) = part(false, c.ei_y);
                ColumnForce { n: c.ea / c.height * (val(&self.up(c.i)) - val(&self.up(c.j))), vx, vy, mx, my }
            })
            .collect();
        Answer {
            beams,
            columns,
            floors: (0..f.floors).map(|fl| [p[self.sway + 3 * fl], p[self.sway + 3 * fl + 1], p[self.sway + 3 * fl + 2]]).collect(),
            joints: (0..f.joints.len()).map(|j| val(&self.up(j))).collect(),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn near(a: f64, b: f64, pct: f64) {
        assert!((a - b).abs() <= b.abs() * pct / 100.0, "{a} should be {b} ± {pct} %");
    }

    /// The six-storey building of IITK-GSDMA EQ26, as drawn there.
    pub fn eq26() -> (Frame, Vec<Vec<usize>>) {
        let e = 5000.0 * 25f64.sqrt() * 1e3;
        let heights = [1.1, 4.1, 5.0, 5.0, 5.0, 5.0, 5.0];
        let mut f = Frame { floors: 7, fixed_base: true, ..Default::default() };
        let ig = |b: f64, d: f64| b * d.powi(3) / 12.0;
        let twist = |b: f64, d: f64| 0.229 * b.powi(3) * d;
        for lv in 0..=7 {
            for j in 0..4 {
                for i in 0..4 {
                    f.joints.push(Joint { x: 7.5 * i as f64, y: 7.5 * j as f64, floor: (lv > 0).then(|| lv - 1) });
                }
            }
        }
        let at = |lv: usize, i: usize, j: usize| lv * 16 + j * 4 + i;
        let mut rows = Vec::new();
        for lv in 1..=7 {
            // main beams along X; those along Y carry two secondary beams per bay
            for j in 0..4 {
                let mut row = Vec::new();
                for i in 0..3 {
                    row.push(f.beams.len());
                    f.beams.push(BeamBar { i: at(lv, i, j), j: at(lv, i + 1, j), ei: e * ig(0.3, 0.6), gj: e / 2.4 * twist(0.3, 0.6) });
                }
                rows.push(row);
            }
            for bay in 0..3 {
                let mut third = Vec::new();
                for i in 0..4 {
                    let mut last = at(lv, i, bay);
                    for k in 1..=3 {
                        let next = if k == 3 {
                            at(lv, i, bay + 1)
                        } else {
                            f.joints.push(Joint { x: 7.5 * i as f64, y: 7.5 * bay as f64 + 2.5 * k as f64, floor: Some(lv - 1) });
                            third.push(f.joints.len() - 1);
                            f.joints.len() - 1
                        };
                        f.beams.push(BeamBar { i: last, j: next, ei: e * ig(0.3, 0.6), gj: e / 2.4 * twist(0.3, 0.6) });
                        last = next;
                    }
                }
                if lv > 1 {
                    for i in 0..3 {
                        for k in 0..2 {
                            f.beams.push(BeamBar { i: third[2 * i + k], j: third[2 * i + 2 + k], ei: e * ig(0.2, 0.4), gj: e / 2.4 * twist(0.2, 0.4) });
                        }
                    }
                }
            }
        }
        for (lv, h) in heights.iter().enumerate() {
            let s: f64 = if lv == 0 { 0.6 } else { 0.5 };
            for j in 0..4 {
                for i in 0..4 {
                    f.columns.push(ColumnBar { i: at(lv, i, j), j: at(lv + 1, i, j), height: *h, ea: e * s * s, ei_x: e * ig(s, s), ei_y: e * ig(s, s), gj: e / 2.4 * 0.141 * s.powi(4) });
                }
            }
        }
        (f, rows)
    }

    #[test]
    fn textbook_beams() {
        // one bay portal with columns so stiff that the beam is fixed at both ends
        let f = Frame {
            joints: vec![Joint { x: 0.0, y: 0.0, floor: None }, Joint { x: 6.0, y: 0.0, floor: None }, Joint { x: 0.0, y: 0.0, floor: Some(0) }, Joint { x: 6.0, y: 0.0, floor: Some(0) }],
            beams: vec![BeamBar { i: 2, j: 3, ei: 1e4, gj: 1.0 }],
            columns: (0..2).map(|k| ColumnBar { i: k, j: k + 2, height: 3.0, ea: 1e9, ei_x: 1e9, ei_y: 1e9, gj: 1e3 }).collect(),
            floors: 1,
            fixed_base: true,
        };
        let a = f.solve().unwrap().run(&Case { beams: vec![[10.0; SLICES]], ..Default::default() });
        near(a.beams[0].m[0], -30.0, 0.1); // wl²/12
        near(a.beams[0].m[SLICES / 2], 15.0, 0.1); // wl²/24
        near(a.beams[0].v[0], 30.0, 0.1);
        near(a.columns[0].n, 30.0, 0.1);
        // and a fixed-fixed column sways by Hh³/12EI
        let a = f.solve().unwrap().run(&Case { floors: vec![[100.0, 0.0, 0.0]], ..Default::default() });
        near(a.floors[0][0], 100.0 * 27.0 / (2.0 * 3.0 * 1e9), 1.0);
    }

    /// A house solved by a separate program (PyNiteFEA) with the same members and loads.
    #[test]
    fn agrees_with_another_program() {
        #[derive(serde::Deserialize)]
        struct Reference {
            joints: Vec<(f64, f64, Option<usize>)>,
            beams: Vec<(usize, usize, f64, f64)>,
            columns: Vec<(usize, usize, f64, f64, f64, f64, f64)>,
            cases: Vec<Solution>,
        }
        #[derive(serde::Deserialize)]
        struct Solution {
            q: Vec<[f64; SLICES]>,
            p: Vec<(usize, f64)>,
            f: Vec<[f64; 3]>,
            moment: Vec<[f64; 3]>,
            load: Vec<f64>,
            bend: Vec<[f64; 2]>,
        }
        let r: Reference = serde_json::from_str(include_str!("../tests/reference/frame.json")).unwrap();
        let f = Frame {
            floors: r.joints.iter().filter_map(|j| j.2).max().unwrap() + 1,
            joints: r.joints.iter().map(|j| Joint { x: j.0, y: j.1, floor: j.2 }).collect(),
            beams: r.beams.iter().map(|b| BeamBar { i: b.0, j: b.1, ei: b.2, gj: b.3 }).collect(),
            columns: r.columns.iter().map(|c| ColumnBar { i: c.0, j: c.1, height: c.2, ea: c.3, ei_x: c.4, ei_y: c.5, gj: c.6 }).collect(),
            fixed_base: true,
        };
        let s = f.solve().unwrap();
        let same = |a: f64, b: f64, what: &str| assert!((a - b).abs() < 0.01, "{what}: {a} here, {b} there");
        assert_eq!(r.cases.len(), 3);
        for c in &r.cases {
            let a = s.run(&Case { beams: c.q.clone(), joints: c.p.clone(), floors: c.f.clone() });
            for (b, m) in a.beams.iter().zip(&c.moment) {
                for (k, m) in m.iter().enumerate() {
                    same(b.m[k * SLICES / 2], *m, "beam moment");
                }
            }
            for ((b, n), m) in a.columns.iter().zip(&c.load).zip(&c.bend) {
                same(b.n, *n, "column load");
                same(b.mx[0].abs(), m[0], "column moment along X");
                same(b.my[0].abs(), m[1], "column moment along Y");
            }
        }
    }

    #[test]
    fn sway_of_the_iitk_eq26_building() {
        let (f, _) = eq26();
        let s = f.solve().unwrap();
        // forces of its Table 1 at the centre of mass (11.25, 11.25)
        let q = [0.0, 16.0, 62.0, 138.0, 244.0, 380.0, 480.0];
        let a = s.run(&Case { floors: q.iter().map(|q| [*q, 0.0, -q * 11.25]).collect(), ..Default::default() });
        // displacements of its Table 4, mm
        for (fl, want) in [(6, 79.43), (5, 72.20), (4, 60.01), (3, 44.33), (2, 26.75), (1, 9.49)] {
            let u = (a.floors[fl][0] - 11.25 * a.floors[fl][2]) * 1e3;
            near(u, want, 4.0);
        }
        // the columns of the lowest storey carry the whole base shear
        near(a.columns[..16].iter().map(|c| c.vx).sum::<f64>(), 1320.0, 0.01);
        // table 5 / 6: end moment of the outer beam at level 2 for the same forces (about 220 kNm)
        let outer = f.beams.iter().position(|b| f.joints[b.i].floor == Some(1) && f.joints[b.i].x == 0.0 && f.joints[b.i].y == 0.0 && f.joints[b.j].x > 0.0).unwrap();
        near(a.beams[outer].m[0].abs(), 0.5 * (239.75 + 200.03), 5.0);
    }
}
