//! Columns: IS 456 cl. 25, 26.5.3, 39, 40.2.2 and IS 13920 cl. 7, 8.

use serde::{Deserialize, Serialize};

use super::{Check, r3};
use crate::codes::{area, tau_c};
use crate::sections::{Bar, Section, ring};

/// Bars around the edge of a column.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Cage {
    /// Bars along each X face and each Y face, corners counted in both.
    pub nx: usize,
    pub ny: usize,
    pub corner: f64,
    pub side: f64,
}

impl Cage {
    pub fn count(&self) -> usize {
        2 * self.nx + 2 * (self.ny - 2)
    }
    pub fn steel(&self) -> f64 {
        4.0 * area(self.corner) + (self.count() - 4) as f64 * area(self.side)
    }
    pub fn bars(&self, bx: f64, by: f64, cover: f64) -> Vec<Bar> {
        ring(bx, by, cover + 8.0 + self.corner / 2.0, self.nx, self.ny, self.corner, self.side)
    }
}

/// All cages worth trying for a size, lightest first.
pub fn cages(bx: f64, by: f64, cover: f64, ductile: bool) -> Vec<Cage> {
    let edge = cover + 8.0 + 8.0;
    let range = |l: f64| {
        let c = l - 2.0 * edge;
        let lo = ((c / if ductile { 200.0 } else { 300.0 }).ceil() as usize + 1).max(2);
        let hi = ((c / 85.0).floor() as usize + 1).max(lo);
        lo..=hi.min(8)
    };
    let mut out = Vec::new();
    for nx in range(bx) {
        for ny in range(by) {
            for (corner, side) in [(12.0, 12.0), (16.0, 12.0), (16.0, 16.0), (20.0, 16.0), (20.0, 20.0), (25.0, 20.0), (25.0, 25.0)] {
                let c = Cage { nx, ny, corner, side };
                if c.count() == 4 && corner != side {
                    continue;
                }
                let p = c.steel() / (bx * by);
                // cl. 26.5.3.1: 0.8 to 6 %, 4 % where bars lap
                if (0.008..=0.04).contains(&p) {
                    out.push(c);
                }
            }
        }
    }
    out.sort_by(|a, b| a.steel().total_cmp(&b.steel()).then(a.count().cmp(&b.count())));
    out
}

/// Strength of a section, worked out once and read many times.
pub struct Curve {
    from: f64,
    step: f64,
    mx: Vec<f64>,
    my: Vec<f64>,
    pub puz: f64,
    pub tension: f64,
    squash: f64,
}

impl Curve {
    pub fn new(s: &Section) -> Curve {
        let n = 48;
        let a = s.curve(true, n);
        let b = s.curve(false, n);
        Curve { from: a[0].0, step: (a[n].0 - a[0].0) / n as f64, squash: a[n].0, mx: a.iter().map(|p| p.1).collect(), my: b.iter().map(|p| p.1).collect(), puz: s.puz(), tension: s.tension() }
    }
    pub fn at(&self, along_x: bool, p: f64) -> f64 {
        let v = if along_x { &self.mx } else { &self.my };
        let t = (p - self.from) / self.step;
        if t < 0.0 || t >= (v.len() - 1) as f64 {
            return 0.0;
        }
        let i = t as usize;
        v[i] + (v[i + 1] - v[i]) * (t - i as f64)
    }
    /// See [`Section::biaxial`].
    pub fn biaxial(&self, p: f64, mx: f64, my: f64) -> f64 {
        let axial = if p >= 0.0 { p / self.squash } else { -p / self.tension };
        if axial >= 0.999 {
            return axial.max(1.01);
        }
        let r = p / self.puz;
        let a = if r <= 0.2 { 1.0 } else if r >= 0.8 { 2.0 } else { 1.0 + (r - 0.2) / 0.6 };
        let s = (mx.abs() / self.at(true, p).max(1e-3)).powf(a) + (my.abs() / self.at(false, p).max(1e-3)).powf(a);
        s.powf(1.0 / a).max(axial)
    }
}

/// Forces of one combination at one end: axial, moment along X, along Y.
pub type Act = [f64; 3];

/// One storey of a column.
#[derive(Debug, Clone, Default)]
pub struct ColumnIn {
    pub bx: f64,
    pub by: f64,
    /// Clear height and effective lengths for bending along X and Y, m.
    pub clear: f64,
    pub le: [f64; 2],
    pub acts: Vec<Act>,
    /// Largest shear from the frame along X and Y, kN.
    pub shear: [f64; 2],
    /// Shear when hinges form in the beams (IS 13920 cl. 7.5), kN.
    pub hinge: [f64; 2],
    /// Moment the column must at least carry at the least axial force, so that
    /// beams give way first (IS 13920 cl. 7.2.1), kNm.
    pub strong: [f64; 2],
    /// Least axial force in an earthquake combination, kN.
    pub least: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColumnTies {
    pub dia: f64,
    /// Legs across X and across Y.
    pub legs_x: usize,
    pub legs_y: usize,
    /// Close to the floors, over `length` metres.
    pub end: f64,
    pub length: f64,
    pub middle: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColumnDesign {
    pub cage: Cage,
    pub percent: f64,
    pub ties: ColumnTies,
    /// Worst combination: axial force and both moments with all additions.
    pub act: Act,
    /// Strength curves for that direction: axial force, moment.
    pub curve_x: Vec<[f64; 2]>,
    pub curve_y: Vec<[f64; 2]>,
    pub checks: Vec<Check>,
}

/// Moments with least eccentricity and slenderness added (cl. 25.4, 39.7).
fn full(i: &ColumnIn, a: &Act) -> [Act; 2] {
    let p = a[0];
    let add = |h: f64, le: f64| {
        let r = le * 1000.0 / h;
        if r > 12.0 && p > 0.0 { p * h / 2000.0 * r * r / 1000.0 } else { 0.0 }
    };
    let least = |h: f64| if p > 0.0 { p * (i.clear * 1000.0 / 500.0 + h / 30.0).max(20.0) / 1000.0 } else { 0.0 };
    let (mx, my) = (a[1].abs() + add(i.bx, i.le[0]), a[2].abs() + add(i.by, i.le[1]));
    [[p, mx.max(least(i.bx)), my], [p, mx, my.max(least(i.by))]]
}

pub fn section(i: &ColumnIn, c: &Cage, fck: f64, fy: f64, cover: f64) -> Section {
    Section { bx: i.bx, by: i.by, fck, fy, bars: c.bars(i.bx, i.by, cover) }
}

/// Highest use of a cage over all combinations.
pub fn use_of(i: &ColumnIn, k: &Curve) -> (f64, Act) {
    let mut worst = (0.0, [0.0; 3]);
    for a in &i.acts {
        for f in full(i, a) {
            let u = k.biaxial(f[0], f[1], f[2]);
            if u > worst.0 {
                worst = (u, f);
            }
        }
    }
    for (d, m) in i.strong.iter().enumerate() {
        let have = k.at(d == 0, i.least);
        if *m > 0.0 && m / have.max(1e-3) > worst.0.max(1.0) {
            worst.0 = m / have.max(1e-3);
        }
    }
    worst
}

/// Details and checks of one storey with a chosen cage. `None`: too much shear.
pub fn finish(i: &ColumnIn, cage: Cage, k: &Curve, fck: f64, fy: f64, cover: f64, ductile: bool) -> Option<ColumnDesign> {
    let (mut worst, mut act) = (0.0, [0.0; 3]);
    for a in &i.acts {
        for f in full(i, a) {
            let u = k.biaxial(f[0], f[1], f[2]);
            if u > worst {
                (worst, act) = (u, f);
            }
        }
    }
    let ag = i.bx * i.by;
    let steel = cage.steel();
    let percent = steel / ag * 100.0;
    let small = i.bx.min(i.by);
    let thin_bar = cage.corner.min(cage.side);
    let mut checks = vec![
        Check::most("Axial force with bending both ways", "IS 456 cl. 39.6", worst, 1.0, ""),
        Check::most("Slenderness", "IS 456 cl. 25.3.1", i.clear * 1000.0 / small, 60.0, "").detail(),
        Check::least("Least steel", "IS 456 cl. 26.5.3.1", percent, 0.8, "%").detail(),
        Check::most("Most steel, 4 % where bars lap", "IS 456 cl. 26.5.3.1", percent, 4.0, "%").detail(),
    ];
    for (d, name) in ["Stronger than the beams along X", "Stronger than the beams along Y"].iter().enumerate() {
        if i.strong[d] > 0.0 {
            checks.push(Check::least(name, "IS 13920 cl. 7.2.1", k.at(d == 0, i.least), i.strong[d], "kNm"));
        }
    }

    // ties
    let edge = cover + 8.0 + cage.corner / 2.0;
    let dia = if cage.corner > 32.0 { 10.0f64 } else { 8.0 }.max((cage.corner / 4.0).ceil());
    let plain = small.min(16.0 * thin_bar).min(300.0);
    let round = |s: f64| (s / 25.0 + 1e-6).floor() * 25.0;
    let mut out = None;
    for dia in [dia, 10.0, 12.0] {
        let (legs_x, legs_y) = (cage.nx, cage.ny);
        // confinement of the core, both ways (IS 13920 cl. 8.1)
        let core = |l: f64| l - 2.0 * cover;
        let ak = core(i.bx) * core(i.by);
        let pitch = |l: f64, n: usize| (l - 2.0 * edge) / (n - 1) as f64;
        let ash = |h: f64| (0.18 * h * fck / fy.min(500.0) * (ag / ak - 1.0)).max(0.05 * h * fck / fy.min(500.0));
        let h = pitch(i.bx, cage.nx).max(pitch(i.by, cage.ny)).min(300.0);
        let end = if ductile { (area(dia) / ash(h)).min(small / 4.0).min(6.0 * thin_bar).min(100.0) } else { plain };
        let mid = if ductile { (small / 2.0).min(150.0).min(plain) } else { plain };
        // shear, with the axial force helping (cl. 40.2.2)
        let shear = |along_x: bool, s: f64| {
            let (w, l, legs) = if along_x { (i.by, i.bx, legs_y) } else { (i.bx, i.by, legs_x) };
            let d = l - edge;
            let help = (1.0 + 3.0 * i.least.max(0.0) * 1000.0 / (ag * fck)).min(1.5);
            (tau_c(fck, 50.0 * steel / (w * d)) * help * w * d + 0.87 * fy.min(415.0) * legs.max(2) as f64 * area(dia) * d / s) / 1e3
        };
        let need = [i.shear[0].max(i.hinge[0]), i.shear[1].max(i.hinge[1])];
        let mut end = if ductile { (end / 5.0).floor() * 5.0 } else { round(end) };
        let mut mid = round(mid).max(if ductile { end } else { 0.0 });
        while mid > 75.0 && (shear(true, mid) < need[0] || shear(false, mid) < need[1]) {
            mid -= 25.0;
        }
        end = end.min(mid);
        if (ductile && end < 70.0) || shear(true, mid) < need[0] || shear(false, mid) < need[1] {
            continue;
        }
        let lo = if ductile { i.bx.max(i.by).max(i.clear * 1000.0 / 6.0).max(450.0) / 1000.0 } else { 0.0 };
        checks.push(Check::most("Shear along X", if i.hinge[0] > i.shear[0] { "IS 13920 cl. 7.5" } else { "IS 456 cl. 40.2.2" }, need[0], shear(true, mid), "kN"));
        checks.push(Check::most("Shear along Y", if i.hinge[1] > i.shear[1] { "IS 13920 cl. 7.5" } else { "IS 456 cl. 40.2.2" }, need[1], shear(false, mid), "kN"));
        checks.push(Check::most("Spacing of ties", "IS 456 cl. 26.5.3.2 c", mid, plain, "mm").detail());
        if ductile {
            checks.push(Check::least("Links that hold the core", "IS 13920 cl. 8.1", area(dia), ash(h) * end, "mm²").detail());
            checks.push(Check::least("Narrow side", "IS 13920 cl. 7.1.1", small, 300.0, "mm").detail());
            checks.push(Check::least("Narrow side to long side", "IS 13920 cl. 7.1.2", small / i.bx.max(i.by), 0.40, "").detail());
        }
        out = Some(ColumnTies { dia, legs_x, legs_y, end, length: r3((lo * 20.0 - 1e-6).ceil() / 20.0), middle: mid });
        break;
    }
    let s = section(i, &cage, fck, fy, cover);
    let line = |x: bool| s.curve(x, 28).into_iter().map(|(p, m)| [r3(p), r3(m)]).collect();
    Some(ColumnDesign { cage, percent: r3(percent), ties: out?, act: act.map(r3), curve_x: line(true), curve_y: line(false), checks })
}

/// IS 456 Annex E – effective length factor from the stiffness of the joints
/// (Wood's formulas, from which Fig. 26 and 27 were drawn).
pub fn length_factor(b1: f64, b2: f64, sway: bool) -> f64 {
    let (s, p) = (b1 + b2, b1 * b2);
    if sway {
        ((1.0 - 0.2 * s - 0.12 * p) / (1.0 - 0.8 * s + 0.60 * p).max(0.02)).sqrt().max(1.2)
    } else {
        ((1.0 + 0.145 * s - 0.265 * p) / (2.0 - 0.364 * s - 0.247 * p)).clamp(0.5, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effective_lengths_match_eq26_tables_22_and_23() {
        for (a, b, sway, want) in [(0.832, 0.0, false, 0.67), (0.784, 0.0, false, 0.65), (0.418, 0.107, true, 1.22), (0.371, 0.341, true, 1.28)] {
            let k = length_factor(a, b, sway);
            assert!((k - want).abs() < 0.015, "{k} should be {want}");
        }
    }

    #[test]
    fn iitk_eq26_column_202_on_sp16_chart_32() {
        // 500 × 500, M25, Fe 415, d′ 50, 6968 mm² taken on two opposite faces
        // as in its Table 25. Its Puz is 4902 kN. The moments are read off SP 16
        // chart 32 itself: the values printed in Table 25 are misread (0.09
        // instead of 0.073 at Pu 4002).
        let bars = [-200.0, 200.0].iter().map(|x| Bar { x: *x, y: *x, area: 3484.0 }).collect();
        let s = Section { bx: 500.0, by: 500.0, fck: 25.0, fy: 415.0, bars };
        assert!((s.puz() - 4902.0).abs() < 5.0);
        let c = Curve::new(&s);
        for (p, m) in [(0.64, 0.073), (0.217, 0.206)] {
            let got = c.at(true, p * 6250.0) / 3125.0;
            assert!((got - m).abs() < 0.006, "at {p}: {got} should be {m}");
        }
    }

    #[test]
    fn curve_reads_like_the_section() {
        let i = ColumnIn { bx: 300.0, by: 450.0, clear: 2.6, le: [2.6, 2.6], ..Default::default() };
        let c = cages(300.0, 450.0, 40.0, true)[3];
        let s = section(&i, &c, 25.0, 500.0, 40.0);
        let k = Curve::new(&s);
        for p in [-100.0, 0.0, 300.0, 900.0, 1500.0] {
            assert!((k.at(true, p) - s.mu(true, p)).abs() < 2.0 + 0.02 * s.mu(true, p));
        }
    }
}
