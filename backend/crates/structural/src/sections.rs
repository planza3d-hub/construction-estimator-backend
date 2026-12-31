//! Strength of reinforced concrete sections by the limit state method of
//! IS 456. Moments in kNm, forces in kN, sizes in mm, steel in mm².

use crate::codes::{ES, area, tau_c, tau_c_max, xu_max};

/// Stress in a cold-worked bar for a strain (IS 456 Fig. 23A), MPa.
pub fn steel_stress(fy: f64, strain: f64) -> f64 {
    let fd = 0.87 * fy;
    let e = strain.abs();
    let pts = [(0.80, 0.0), (0.85, 0.0001), (0.90, 0.0003), (0.95, 0.0007), (0.975, 0.0010), (1.0, 0.0020)];
    let at = |(k, i): (f64, f64)| (k * fd / ES + i, k * fd);
    let first = at(pts[0]);
    let s = if e <= first.0 {
        e * ES
    } else {
        let mut out = fd;
        for w in pts.windows(2) {
            let (a, b) = (at(w[0]), at(w[1]));
            if e <= b.0 {
                out = a.1 + (b.1 - a.1) * (e - a.0) / (b.0 - a.0);
                break;
            }
        }
        out
    };
    s * strain.signum()
}

/// Result of a bending design.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flexure {
    /// Tension steel, mm².
    pub ast: f64,
    /// Compression steel, mm² (0 when the concrete alone carries it).
    pub asc: f64,
}

/// Largest moment without compression steel, kNm (IS 456 G-1.1 c).
pub fn mu_lim(fck: f64, fy: f64, b: f64, d: f64) -> f64 {
    let k = xu_max(fy);
    0.36 * k * (1.0 - 0.42 * k) * b * d * d * fck / 1e6
}

/// Steel for a moment on a rectangular section (IS 456 Annex G).
/// `dc`: depth of the compression bars from the compressed face.
pub fn flexure(fck: f64, fy: f64, b: f64, d: f64, dc: f64, mu: f64) -> Flexure {
    let mu = mu.max(0.0);
    let lim = mu_lim(fck, fy, b, d);
    if mu <= lim {
        // xu from 0.36 fck b xu (d − 0.42 xu) = M
        let (a2, b2, c2) = (0.36 * 0.42 * fck * b, -0.36 * fck * b * d, mu * 1e6);
        let xu = (-b2 - (b2 * b2 - 4.0 * a2 * c2).max(0.0).sqrt()) / (2.0 * a2);
        return Flexure { ast: 0.36 * fck * b * xu / (0.87 * fy), asc: 0.0 };
    }
    let xm = xu_max(fy) * d;
    let ast1 = 0.36 * fck * b * xm / (0.87 * fy);
    let fsc = steel_stress(fy, 0.0035 * (1.0 - dc / xm)).max(1.0);
    let more = (mu - lim) * 1e6 / (d - dc);
    Flexure { ast: ast1 + more / (0.87 * fy), asc: more / (fsc - 0.446 * fck) }
}

/// Moment strength of a rectangular beam section with bars on both faces, kNm.
/// Strain compatibility, so it is right for under- and over-reinforced ones.
pub fn moment_capacity(fck: f64, fy: f64, b: f64, d: f64, dc: f64, ast: f64, asc: f64) -> f64 {
    if ast <= 0.0 {
        return 0.0;
    }
    let force = |xu: f64| {
        let c = 0.36 * fck * b * xu;
        let ec = 0.0035 * (xu - dc) / xu;
        let sc = steel_stress(fy, ec) - if ec > 0.0 { 0.446 * fck } else { 0.0 };
        let t = steel_stress(fy, 0.0035 * (d - xu) / xu);
        (c, sc * asc, t * ast)
    };
    let (mut lo, mut hi) = (0.01 * d, xu_max(fy) * d);
    let net = |x: f64| {
        let (c, s, t) = force(x);
        c + s - t
    };
    if net(hi) > 0.0 {
        for _ in 0..60 {
            let m = 0.5 * (lo + hi);
            if net(m) > 0.0 { hi = m } else { lo = m }
        }
    } else {
        // more steel than the concrete can balance: the code caps the moment here
        lo = hi;
    }
    let xu = 0.5 * (lo + hi);
    let (c, s, _) = force(xu);
    (c * (d - 0.42 * xu) + s * (d - dc)) / 1e6
}

/// Bars of a column: distance from the centre along each side and area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    pub x: f64,
    pub y: f64,
    pub area: f64,
}

/// Column section: `bx` along X, `by` along Y.
#[derive(Debug, Clone)]
pub struct Section {
    pub bx: f64,
    pub by: f64,
    pub fck: f64,
    pub fy: f64,
    pub bars: Vec<Bar>,
}

/// Bars around the edge: `nx` along each X-face and `ny` along each Y-face,
/// corners counted in both. `edge`: from the face to the bar centre.
pub fn ring(bx: f64, by: f64, edge: f64, nx: usize, ny: usize, corner: f64, side: f64) -> Vec<Bar> {
    let (hx, hy) = (bx / 2.0 - edge, by / 2.0 - edge);
    let mut out = Vec::new();
    for i in 0..nx {
        let x = -hx + 2.0 * hx * i as f64 / (nx - 1) as f64;
        let a = area(if i == 0 || i == nx - 1 { corner } else { side });
        out.push(Bar { x, y: -hy, area: a });
        out.push(Bar { x, y: hy, area: a });
    }
    for j in 1..ny.saturating_sub(1) {
        let y = -hy + 2.0 * hy * j as f64 / (ny - 1) as f64;
        out.push(Bar { x: -hx, y, area: area(side) });
        out.push(Bar { x: hx, y, area: area(side) });
    }
    out
}

impl Section {
    pub fn steel(&self) -> f64 {
        self.bars.iter().map(|b| b.area).sum()
    }

    /// IS 456 cl. 39.6 – strength in pure compression, kN.
    pub fn puz(&self) -> f64 {
        let asc = self.steel();
        (0.45 * self.fck * (self.bx * self.by - asc) + 0.75 * self.fy * asc) / 1e3
    }

    /// Axial force (kN, compression +) and moment (kNm) for a neutral axis
    /// `xu` from the compressed face. `along_x`: bending that compresses an X face.
    fn at(&self, along_x: bool, xu: f64) -> (f64, f64) {
        let (h, b) = if along_x { (self.bx, self.by) } else { (self.by, self.bx) };
        let (c, arm) = if xu <= h {
            (0.36 * self.fck * b * xu, h / 2.0 - 0.42 * xu)
        } else {
            // SP 16 cl. 3.2.2: part of the stress block lies outside the section
            let g = 4.0 / (7.0 * xu / h - 3.0);
            let k = 1.0 - 4.0 / 21.0 * g * g;
            let centroid = (0.5 - 8.0 / 49.0 * g * g) / k;
            (0.446 * self.fck * k * b * h, h / 2.0 - centroid * h)
        };
        let (mut p, mut m) = (c, c * arm);
        for bar in &self.bars {
            let from_centre = if along_x { bar.x } else { bar.y };
            let depth = h / 2.0 - from_centre;
            let e = if xu <= h { 0.0035 * (xu - depth) / xu } else { 0.002 * (xu - depth) / (xu - 3.0 * h / 7.0) };
            let mut f = steel_stress(self.fy, e);
            if e > 0.0 {
                // the concrete this bar replaces is already in the block
                f -= if e >= 0.002 { 0.446 * self.fck } else { 0.446 * self.fck * (2.0 * e / 0.002 - (e / 0.002).powi(2)) };
            }
            p += f * bar.area;
            m += f * bar.area * from_centre;
        }
        (p / 1e3, m / 1e6)
    }

    /// Moment strength at a given axial force (compression +), kNm.
    pub fn mu(&self, along_x: bool, pu: f64) -> f64 {
        let h = if along_x { self.bx } else { self.by };
        let (mut lo, mut hi) = (h * 0.005, h * 60.0);
        if self.at(along_x, hi).0 < pu || self.at(along_x, lo).0 > pu {
            return 0.0;
        }
        for _ in 0..70 {
            // geometric steps: the range spans four decades
            let mid = (lo * hi).sqrt();
            if self.at(along_x, mid).0 > pu { hi = mid } else { lo = mid }
        }
        self.at(along_x, (lo * hi).sqrt()).1.max(0.0)
    }

    /// Largest tension it can carry, kN.
    pub fn tension(&self) -> f64 {
        0.87 * self.fy * self.steel() / 1e3
    }

    /// Curve of axial force against moment, from tension to compression.
    pub fn curve(&self, along_x: bool, n: usize) -> Vec<(f64, f64)> {
        let (lo, hi) = (-self.tension(), self.at(along_x, 1e6).0);
        (0..=n).map(|i| lo + (hi - lo) * i as f64 / n as f64).map(|p| (p, self.mu(along_x, p))).collect()
    }

    /// IS 456 cl. 39.6 – use of the section under axial force and two moments:
    /// ≤ 1 is safe. `mx`: moment compressing an X face; `my`: a Y face.
    pub fn biaxial(&self, pu: f64, mx: f64, my: f64) -> f64 {
        let puz = self.puz();
        // direct compression alone
        let axial = pu / self.at(true, 1e6).0;
        if axial >= 1.0 {
            return axial;
        }
        if pu < 0.0 && -pu >= self.tension() {
            return -pu / self.tension();
        }
        let (cx, cy) = (self.mu(true, pu).max(1e-3), self.mu(false, pu).max(1e-3));
        let r = pu / puz;
        let a = if r <= 0.2 { 1.0 } else if r >= 0.8 { 2.0 } else { 1.0 + (r - 0.2) / 0.6 };
        let sum = (mx.abs() / cx).powf(a) + (my.abs() / cy).powf(a);
        // as a share of the strength along the same direction of loading
        sum.powf(1.0 / a).max(axial)
    }
}

/// Vertical links for a shear force (IS 456 cl. 40).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Links {
    /// Spacing that carries the shear, mm.
    pub spacing: f64,
    pub tau_v: f64,
    pub tau_c: f64,
    pub tau_max: f64,
}

/// `use_concrete`: false where IS 13920 cl. 6.3.4 says to neglect the concrete.
#[allow(clippy::too_many_arguments)]
pub fn links(fck: f64, fy: f64, b: f64, d: f64, vu: f64, ast: f64, dia: f64, legs: usize, use_concrete: bool, axial_factor: f64) -> Links {
    let tau_v = vu.abs() * 1e3 / (b * d);
    let tc = if use_concrete { tau_c(fck, 100.0 * ast / (b * d)) * axial_factor } else { 0.0 };
    let fyv = fy.min(415.0);
    let asv = legs as f64 * area(dia);
    let shear = (tau_v - tc) * b * d;
    let by_strength = if shear > 0.0 { 0.87 * fyv * asv * d / shear } else { f64::INFINITY };
    let by_minimum = 0.87 * fyv * asv / (0.4 * b);
    Links { spacing: by_strength.min(by_minimum).min(0.75 * d).min(300.0), tau_v, tau_c: tc, tau_max: tau_c_max(fck) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64, pct: f64) {
        assert!((a - b).abs() <= b.abs() * pct / 100.0, "{a} should be {b} ± {pct} %");
    }

    #[test]
    fn single_reinforcement_matches_sp16() {
        // SP 16 Table 2 for M20: Mu/bd² → pt, Fe 415 and Fe 500
        for (m, fe415, fe500) in [(0.5, 0.143, 0.119), (1.0, 0.295, 0.245), (1.5, 0.460, 0.382), (2.0, 0.640, 0.531), (2.6, 0.883, 0.733)] {
            let pt = |fy: f64| flexure(20.0, fy, 1000.0, 100.0, 20.0, m * 1000.0 * 1e4 / 1e6).ast / 1000.0;
            near(pt(415.0), fe415, 0.8);
            near(pt(500.0), fe500, 0.8);
        }
        // EQ26 footing: 1449 kNm on 4200 × 826 → pt 0.145
        near(flexure(20.0, 415.0, 4200.0, 826.0, 50.0, 1449.0).ast * 100.0 / (4200.0 * 826.0), 0.145, 1.5);
        // limiting moment: 2.76 bd² (M20 / Fe 415), 3.33 (M25 / Fe 500)
        near(mu_lim(20.0, 415.0, 1000.0, 1000.0), 2760.0, 0.5);
        near(mu_lim(25.0, 500.0, 1000.0, 1000.0), 3330.0, 1.0);
    }

    #[test]
    fn beam_capacity_matches_iitk_eq26_table_18() {
        // 300 × 600, M25, Fe 415, d 532, d′ 60: 7-25 top with 6-20 bottom
        near(moment_capacity(25.0, 415.0, 300.0, 532.0, 60.0, 3437.0, 1884.0), 568.0, 2.0);
        near(moment_capacity(25.0, 415.0, 300.0, 532.0, 60.0, 1884.0, 3437.0), 321.0, 2.0);
    }

    #[test]
    fn doubly_reinforced_design_gives_back_its_moment() {
        let f = flexure(25.0, 500.0, 230.0, 410.0, 40.0, 190.0);
        assert!(f.asc > 0.0);
        near(moment_capacity(25.0, 500.0, 230.0, 410.0, 40.0, f.ast, f.asc), 190.0, 1.5);
    }

    #[test]
    fn column_curve_matches_sp16_charts() {
        // Equal steel on four sides, twenty bars, d′/D 0.10. Read off chart 44
        // (Fe 415) and chart 48 (Fe 500): p/fck, Pu/fck b D → Mu/fck b D².
        let m = |fy: f64, p: f64, pu: f64| {
            let s = Section { bx: 500.0, by: 500.0, fck: 20.0, fy, bars: scale(ring(500.0, 500.0, 50.0, 6, 6, 20.0, 20.0), p * 20.0 / 100.0 * 250_000.0) };
            s.mu(true, pu * 20.0 * 250.0) / (20.0 * 500.0 * 500.0 * 500.0 / 1e6)
        };
        for (fy, p, pu, want) in [(415.0, 0.26, 0.0, 0.312), (415.0, 0.26, 0.4, 0.285), (415.0, 0.10, 0.0, 0.133), (415.0, 0.10, 0.2, 0.152), (415.0, 0.10, 0.4, 0.122), (500.0, 0.26, 0.0, 0.355), (415.0, 0.10, 0.64, 0.052), (415.0, 0.12, 0.64, 0.076), (500.0, 0.26, 0.4, 0.319), (500.0, 0.10, 0.0, 0.158)] {
            let got = m(fy, p, pu);
            assert!((got - want).abs() < 0.007, "fy {fy} p/fck {p} at {pu}: {got} should be {want}");
        }
        // pure compression: 1.38 for Fe 500 with p/fck 0.26
        let s = Section { bx: 500.0, by: 500.0, fck: 20.0, fy: 500.0, bars: scale(ring(500.0, 500.0, 50.0, 6, 6, 20.0, 20.0), 0.052 * 250_000.0) };
        near(s.curve(true, 4).last().unwrap().0 / 5000.0, 1.38, 3.0);
    }

    fn scale(mut bars: Vec<Bar>, total: f64) -> Vec<Bar> {
        let k = total / bars.iter().map(|b| b.area).sum::<f64>();
        bars.iter_mut().for_each(|b| b.area *= k);
        bars
    }

    #[test]
    fn two_way_bending_adds_up() {
        let s = Section { bx: 300.0, by: 450.0, fck: 25.0, fy: 500.0, bars: ring(300.0, 450.0, 50.0, 3, 3, 16.0, 16.0) };
        let (cx, cy) = (s.mu(true, 400.0), s.mu(false, 400.0));
        assert!(cy > cx);
        near(s.biaxial(400.0, cx, 0.0), 1.0, 0.5);
        assert!(s.biaxial(400.0, cx * 0.7, cy * 0.7) > 1.0);
        assert!(s.biaxial(400.0, cx * 0.4, cy * 0.4) < 1.0);
    }
}
