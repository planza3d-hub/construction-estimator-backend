//! Tables and formulas of the Indian codes. Each function names its clause.
//! Units: N, mm and MPa unless the name says otherwise.

pub const ES: f64 = 200_000.0;
/// Reinforced concrete, kN/m³ (IS 875-1).
pub const RCC: f64 = 25.0;

/// IS 456 cl. 6.2.3.1 – short-term modulus of elasticity.
pub fn ec(fck: f64) -> f64 {
    5000.0 * fck.sqrt()
}

/// IS 456 cl. 38.1 – limiting neutral axis depth as a share of `d`.
pub fn xu_max(fy: f64) -> f64 {
    0.0035 / (0.0055 + 0.87 * fy / ES)
}

/// IS 456 Table 19, by the formula it was computed from (SP 16 cl. 4.1).
pub fn tau_c(fck: f64, pt: f64) -> f64 {
    let fck = fck.min(40.0);
    let pt = pt.clamp(0.15, 3.0);
    let beta = (0.8 * fck / (6.89 * pt)).max(1.0);
    0.85 * (0.8 * fck).sqrt() * ((1.0 + 5.0 * beta).sqrt() - 1.0) / (6.0 * beta)
}

/// IS 456 Table 20.
pub fn tau_c_max(fck: f64) -> f64 {
    step(fck, &[(15.0, 2.5), (20.0, 2.8), (25.0, 3.1), (30.0, 3.5), (35.0, 3.7), (40.0, 4.0)])
}

/// IS 456 cl. 40.2.1.1 – solid slabs carry more shear when thin.
pub fn slab_k(thickness: f64) -> f64 {
    lerp(thickness, &[(150.0, 1.30), (175.0, 1.25), (200.0, 1.20), (225.0, 1.15), (250.0, 1.10), (275.0, 1.05), (300.0, 1.00)])
}

/// IS 456 cl. 26.2.1 – development length of a deformed bar in tension, mm.
pub fn ld(fck: f64, fy: f64, dia: f64) -> f64 {
    let bond = 1.6 * step(fck, &[(20.0, 1.2), (25.0, 1.4), (30.0, 1.5), (35.0, 1.7), (40.0, 1.9)]);
    0.87 * fy * dia / (4.0 * bond)
}

/// In compression bond is 25 % higher (cl. 26.2.1.1).
pub fn ld_comp(fck: f64, fy: f64, dia: f64) -> f64 {
    ld(fck, fy, dia) / 1.25
}

/// IS 456 Fig. 4 – modification factor for tension steel (SP 24 formula).
pub fn kt(fy: f64, pt: f64, required_over_provided: f64) -> f64 {
    let fs = 0.58 * fy * required_over_provided.min(1.0);
    let v = 0.225 + 0.00322 * fs + 0.625 * pt.max(0.05).log10();
    if v <= 0.5 { 2.0 } else { (1.0 / v).min(2.0) }
}

/// IS 456 Fig. 5 – modification factor for compression steel.
pub fn kc(pc: f64) -> f64 {
    (1.0 + pc / (3.0 + pc)).min(1.5)
}

/// Bending moment coefficients of IS 456 Table 26 for one edge condition.
#[derive(Debug, Clone, Copy)]
pub struct SlabCase {
    pub no: u8,
    pub label: &'static str,
    neg: Option<[f64; 8]>,
    pos: [f64; 8],
    neg_long: Option<f64>,
    pos_long: f64,
}

const RATIO: [f64; 8] = [1.0, 1.1, 1.2, 1.3, 1.4, 1.5, 1.75, 2.0];
const CASES: [SlabCase; 9] = [
    SlabCase { no: 1, label: "Interior panel", neg: Some([0.032, 0.037, 0.043, 0.047, 0.051, 0.053, 0.060, 0.065]), pos: [0.024, 0.028, 0.032, 0.036, 0.039, 0.041, 0.045, 0.049], neg_long: Some(0.032), pos_long: 0.024 },
    SlabCase { no: 2, label: "One short edge discontinuous", neg: Some([0.037, 0.043, 0.048, 0.051, 0.055, 0.057, 0.064, 0.068]), pos: [0.028, 0.032, 0.036, 0.039, 0.041, 0.044, 0.048, 0.052], neg_long: Some(0.037), pos_long: 0.028 },
    SlabCase { no: 3, label: "One long edge discontinuous", neg: Some([0.037, 0.044, 0.052, 0.057, 0.063, 0.067, 0.077, 0.085]), pos: [0.028, 0.033, 0.039, 0.044, 0.047, 0.051, 0.059, 0.065], neg_long: Some(0.037), pos_long: 0.028 },
    SlabCase { no: 4, label: "Two adjacent edges discontinuous", neg: Some([0.047, 0.053, 0.060, 0.065, 0.071, 0.075, 0.084, 0.091]), pos: [0.035, 0.040, 0.045, 0.049, 0.053, 0.056, 0.063, 0.069], neg_long: Some(0.047), pos_long: 0.035 },
    SlabCase { no: 5, label: "Two short edges discontinuous", neg: Some([0.045, 0.049, 0.052, 0.056, 0.059, 0.060, 0.065, 0.069]), pos: [0.035, 0.037, 0.040, 0.043, 0.044, 0.045, 0.049, 0.052], neg_long: None, pos_long: 0.035 },
    SlabCase { no: 6, label: "Two long edges discontinuous", neg: None, pos: [0.035, 0.043, 0.051, 0.057, 0.063, 0.068, 0.080, 0.088], neg_long: Some(0.045), pos_long: 0.035 },
    SlabCase { no: 7, label: "Three edges discontinuous (one long edge continuous)", neg: Some([0.057, 0.064, 0.071, 0.076, 0.080, 0.084, 0.091, 0.097]), pos: [0.043, 0.048, 0.053, 0.057, 0.060, 0.064, 0.069, 0.073], neg_long: None, pos_long: 0.043 },
    SlabCase { no: 8, label: "Three edges discontinuous (one short edge continuous)", neg: None, pos: [0.043, 0.051, 0.059, 0.065, 0.071, 0.076, 0.087, 0.096], neg_long: Some(0.057), pos_long: 0.043 },
    SlabCase { no: 9, label: "Four edges discontinuous", neg: None, pos: [0.056, 0.064, 0.072, 0.079, 0.085, 0.089, 0.100, 0.107], neg_long: None, pos_long: 0.056 },
];

impl SlabCase {
    /// `long_edges` / `short_edges`: how many of each pair are continuous.
    pub fn of(long_edges: usize, short_edges: usize) -> SlabCase {
        CASES[match (long_edges, short_edges) {
            (2, 2) => 0,
            (2, 1) => 1,
            (1, 2) => 2,
            (1, 1) => 3,
            (2, 0) => 4,
            (0, 2) => 5,
            (1, 0) => 6,
            (0, 1) => 7,
            _ => 8,
        }]
    }
    fn at(row: &[f64; 8], r: f64) -> f64 {
        let t: Vec<(f64, f64)> = RATIO.iter().copied().zip(row.iter().copied()).collect();
        lerp(r, &t)
    }
    /// (short span −, short span +, long span −, long span +)
    pub fn coefficients(&self, ratio: f64) -> (f64, f64, f64, f64) {
        (self.neg.map_or(0.0, |r| Self::at(&r, ratio)), Self::at(&self.pos, ratio), self.neg_long.unwrap_or(0.0), self.pos_long)
    }
}

/// IS 1893-1:2016 Table 3.
pub fn zone_factor(zone: u8) -> f64 {
    match zone {
        0..=2 => 0.10,
        3 => 0.16,
        4 => 0.24,
        _ => 0.36,
    }
}

/// IS 1893-1:2016 cl. 6.4.2 – design acceleration coefficient, 5 % damping.
/// `soil`: 1 rock or hard, 2 medium, 3 soft. `dynamic` is the response
/// spectrum curve, which rises from 1.0 at zero period.
pub fn sa_g(t: f64, soil: u8, dynamic: bool) -> f64 {
    let (flat, k, tail) = match soil {
        1 => (0.40, 1.00, 0.25),
        2 => (0.55, 1.36, 0.34),
        _ => (0.67, 1.67, 0.42),
    };
    if dynamic && t < 0.10 {
        1.0 + 15.0 * t
    } else if t <= flat {
        2.5
    } else if t <= 4.0 {
        k / t
    } else {
        tail
    }
}

/// IS 1893-1:2016 Table 7 – least design base shear, share of the weight.
pub fn min_base_shear(zone: u8) -> f64 {
    match zone {
        0..=2 => 0.007,
        3 => 0.011,
        4 => 0.016,
        _ => 0.024,
    }
}

/// IS 1893-1:2016 Table 1 – increase of allowable bearing pressure with seismic forces.
pub fn bearing_increase(soil: u8) -> f64 {
    match soil {
        1 => 0.50,
        2 => 0.25,
        _ => 0.0,
    }
}

/// IS 875-3:2015 Table 2 – terrain and height factor k2.
pub fn wind_k2(category: u8, height: f64) -> f64 {
    let row: [f64; 5] = match category {
        1 => [1.05, 1.09, 1.12, 1.15, 1.20],
        2 => [1.00, 1.05, 1.07, 1.12, 1.17],
        3 => [0.91, 0.97, 1.01, 1.06, 1.12],
        _ => [0.80, 0.80, 0.80, 0.97, 1.10],
    };
    let h = [10.0, 15.0, 20.0, 30.0, 50.0];
    lerp(height, &h.iter().copied().zip(row).collect::<Vec<_>>())
}

/// Weight of a bar, kg/m (IS 1786: 0.00785 kg/mm² per metre).
pub fn bar_kg(dia: f64) -> f64 {
    0.00785 * area(dia)
}

pub fn area(dia: f64) -> f64 {
    std::f64::consts::PI * dia * dia / 4.0
}

/// Straight line between the points of a table, flat outside it.
pub fn lerp(x: f64, t: &[(f64, f64)]) -> f64 {
    if x <= t[0].0 {
        return t[0].1;
    }
    for w in t.windows(2) {
        if x <= w[1].0 {
            return w[0].1 + (w[1].1 - w[0].1) * (x - w[0].0) / (w[1].0 - w[0].0);
        }
    }
    t[t.len() - 1].1
}

/// The value of the highest row not above `x`.
fn step(x: f64, t: &[(f64, f64)]) -> f64 {
    t.iter().rev().find(|(k, _)| *k <= x + 1e-9).unwrap_or(&t[0]).1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64, tol: f64) {
        assert!((a - b).abs() <= tol, "{a} should be {b} ± {tol}");
    }

    #[test]
    fn shear_strength_matches_the_printed_table_19() {
        for (fck, pt, want) in [(20.0, 0.25, 0.36), (20.0, 0.50, 0.48), (20.0, 1.0, 0.62), (20.0, 2.0, 0.79), (25.0, 0.50, 0.49), (25.0, 1.5, 0.74), (30.0, 0.75, 0.59), (30.0, 3.0, 0.96), (40.0, 1.0, 0.68), (40.0, 3.0, 1.01), (25.0, 1.58, 0.753)] {
            near(tau_c(fck, pt), want, 0.011);
        }
    }

    #[test]
    fn neutral_axis_and_bond() {
        near(xu_max(250.0), 0.53, 0.005);
        near(xu_max(415.0), 0.48, 0.005);
        near(xu_max(500.0), 0.46, 0.005);
        // SP 16 Table 65: Fe 415, M20 → 47 φ; M25 → 40.3 φ (IITK-GSDMA EQ26)
        near(ld(20.0, 415.0, 1.0), 47.0, 0.1);
        near(ld(25.0, 415.0, 1.0), 40.3, 0.1);
    }

    #[test]
    fn slab_coefficients() {
        assert_eq!(SlabCase::of(2, 2).coefficients(1.0), (0.032, 0.024, 0.032, 0.024));
        near(SlabCase::of(1, 1).coefficients(1.25).0, 0.0625, 1e-9);
        near(SlabCase::of(0, 0).coefficients(2.0).1, 0.107, 1e-9);
        assert_eq!(SlabCase::of(1, 0).no, 7);
        assert_eq!(SlabCase::of(0, 1).no, 8);
    }
}
