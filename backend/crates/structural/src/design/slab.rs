//! Slab panels: IS 456 cl. 22, 23, 24, 26 and Annex D.

use serde::{Deserialize, Serialize};

use super::{Check, Mesh, r3};
use crate::codes::{SlabCase, kt, ld, slab_k, tau_c};
use crate::sections::flexure;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlabDesign {
    pub thickness: f64,
    /// Effective spans along X and Y, m.
    pub lx: f64,
    pub ly: f64,
    /// The short span runs along X.
    pub short_x: bool,
    pub two_way: bool,
    pub case: u8,
    pub case_label: String,
    /// Working loads, kN/m².
    pub dead: f64,
    pub live: f64,
    pub factored: f64,
    /// Moments kNm/m: short −, short +, long −, long +.
    pub moments: [f64; 4],
    pub short_bottom: Mesh,
    pub short_top: Option<Mesh>,
    pub long_bottom: Mesh,
    pub long_top: Option<Mesh>,
    /// Holds the top bars; also the shrinkage steel.
    pub distribution: Mesh,
    /// Extra mesh at outer corners (cl. D-1.8).
    pub corner: bool,
    pub checks: Vec<Check>,
}

pub struct SlabIn {
    pub thickness: f64,
    pub w: f64,
    pub h: f64,
    /// Continuous edges: along the bottom, right, top, left.
    pub continuous: [bool; 4],
    pub dead: f64,
    pub walls: f64,
    pub live: f64,
    pub fck: f64,
    pub fy: f64,
    pub cover: f64,
}

const DIAS: [f64; 3] = [8.0, 10.0, 12.0];

pub fn design(i: &SlabIn) -> SlabDesign {
    let short_x = i.w <= i.h;
    let (ls, ll) = if short_x { (i.w, i.h) } else { (i.h, i.w) };
    // edges at the ends of the short span are the long edges
    let [bottom, right, top, left] = i.continuous;
    let (long_edges, short_edges) = if short_x { ([left, right], [bottom, top]) } else { ([bottom, top], [left, right]) };
    let count = |e: [bool; 2]| e.iter().filter(|c| **c).count();
    let (nl, ns) = (count(long_edges), count(short_edges));
    let ratio = ll / ls;
    let two_way = ratio <= 2.0;
    // a wall on the slab is a line load: it bends the slab up to half as much again as when spread
    let dead = i.dead + 0.5 * i.walls;
    let wu = 1.5 * (dead + i.live);
    let d1 = i.thickness - i.cover - 5.0;
    let d2 = d1 - 10.0;

    let (moments, case, label) = if two_way {
        let c = SlabCase::of(nl, ns);
        let k = c.coefficients(ratio);
        let m = wu * ls * ls;
        ([k.0 * m, k.1 * m, k.2 * m, k.3 * m], c.no, c.label.to_string())
    } else {
        // IS 456 Table 12, dead and live separately
        let (g, q) = (1.5 * dead * ls * ls, 1.5 * i.live * ls * ls);
        let (neg, pos, label) = match nl {
            2 => (g / 12.0 + q / 9.0, g / 16.0 + q / 12.0, "One-way, continuous both sides"),
            1 => (g / 10.0 + q / 9.0, g / 12.0 + q / 10.0, "One-way, continuous on one side"),
            _ => (0.0, (g + q) / 8.0, "One-way, simply supported"),
        };
        ([neg, pos, 0.0, 0.0], 0, label.to_string())
    };

    let least = 0.0012 * i.thickness * 1000.0;
    let widest = |d: f64| (3.0 * d).min(300.0);
    let need = |m: f64, d: f64| flexure(i.fck, i.fy, 1000.0, d, 20.0, m).ast.max(least);
    let mesh = |m: f64, d: f64| Mesh::pick(need(m, d), &DIAS, widest(d));
    let short_bottom = mesh(moments[1], d1);
    let short_top = (moments[0] > 0.0).then(|| mesh(moments[0], d1));
    let long_bottom = if two_way { mesh(moments[3], d2) } else { Mesh::pick(least, &DIAS, (5.0 * d2).min(300.0)) };
    let long_top = (moments[2] > 0.0).then(|| mesh(moments[2], d2));
    let distribution = Mesh::pick(least, &[8.0], 300.0);

    let cap = |m: Mesh, d: f64| {
        let t = 0.87 * i.fy * m.area();
        let x = t / (0.36 * i.fck * 1000.0);
        t * (d - 0.42 * x) / 1e6
    };
    let mut checks = vec![Check::most("Bending at midspan, short way", if two_way { "IS 456 D-1.1, Table 26" } else { "IS 456 cl. 22.5, Table 12" }, moments[1], cap(short_bottom, d1), "kNm/m")];
    if let Some(m) = short_top {
        checks.push(Check::most("Bending over supports, short way", if two_way { "IS 456 D-1.1, Table 26" } else { "IS 456 cl. 22.5, Table 12" }, moments[0], cap(m, d1), "kNm/m"));
    }
    if two_way {
        checks.push(Check::most("Bending at midspan, long way", "IS 456 D-1.1, Table 26", moments[3], cap(long_bottom, d2), "kNm/m"));
        if let Some(m) = long_top {
            checks.push(Check::most("Bending over supports, long way", "IS 456 D-1.1, Table 26", moments[2], cap(m, d2), "kNm/m"));
        }
    }
    // the most steel a singly reinforced slab may use
    checks.push(Check::most("Thickness for bending", "IS 456 G-1.1", moments[0].max(moments[1]), crate::sections::mu_lim(i.fck, i.fy, 1000.0, d1), "kNm/m"));
    let vu = wu * ls * if nl == 1 { 0.6 } else { 0.5 } - wu * d1 / 1000.0;
    let at_support = short_top.map_or(short_bottom.area() / 2.0, |m| m.area());
    checks.push(Check::most("Shear", "IS 456 cl. 40.2.1.1, Table 19", vu / d1, slab_k(i.thickness) * tau_c(i.fck, at_support / (10.0 * d1)), "N/mm²"));
    // stiffness: the short span, with the steel at midspan
    let basic = match nl {
        2 => 26.0,
        1 => 23.0,
        _ => 20.0,
    };
    let pt = short_bottom.area() / (10.0 * d1);
    let k = kt(i.fy, pt, need(moments[1], d1) / short_bottom.area());
    let allow = basic * k;
    let small = two_way && ls <= 3.5 && i.live <= 3.0;
    let simple = if nl + ns >= 2 { 32.0 } else { 28.0 };
    if small && simple * i.thickness / d1 > allow {
        checks.push(Check::most("Deflection: span to thickness", "IS 456 cl. 24.1 note 2", ls * 1000.0 / i.thickness, simple, ""));
    } else {
        checks.push(Check::most("Deflection: span to depth", "IS 456 cl. 23.2.1, Fig. 4", ls * 1000.0 / d1, allow, ""));
    }
    checks.push(Check::most("Bar spacing", "IS 456 cl. 26.3.3 b", short_bottom.spacing, widest(d1), "mm").detail());
    checks.push(Check::least("Least steel", "IS 456 cl. 26.5.2.1", short_bottom.area().min(long_bottom.area()), least, "mm²/m").detail());

    SlabDesign {
        thickness: i.thickness,
        lx: r3(i.w),
        ly: r3(i.h),
        short_x,
        two_way,
        case,
        case_label: label,
        dead: r3(i.dead),
        live: r3(i.live),
        factored: r3(wu),
        moments: moments.map(r3),
        short_bottom,
        short_top,
        long_bottom,
        long_top,
        distribution,
        corner: two_way && nl < 2 && ns < 2,
        checks,
    }
}

/// Slab reaching out past its support.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgeDesign {
    pub thickness: f64,
    pub reach: f64,
    pub length: f64,
    pub moment: f64,
    pub top: Mesh,
    pub distribution: Mesh,
    /// Length of the top bars back into the room, m.
    pub back: f64,
    pub checks: Vec<Check>,
}

#[allow(clippy::too_many_arguments)]
pub fn ledge(thickness: f64, reach: f64, length: f64, dead: f64, live: f64, edge: f64, zone_v: f64, fck: f64, fy: f64, cover: f64) -> LedgeDesign {
    let d = thickness - cover - 5.0;
    // cl. 6.3.3 of IS 1893-1: up and down shaking counts for cantilevers in zones IV and V
    let shake = 1.0 + zone_v;
    let l = reach;
    let mu = 1.5 * shake * ((dead + live) * l * l / 2.0 + edge * l);
    let vu = 1.5 * shake * ((dead + live) * l + edge);
    let least = 0.0012 * thickness * 1000.0;
    let need = flexure(fck, fy, 1000.0, d, 20.0, mu).ast.max(least);
    let top = Mesh::pick(need, &DIAS, (3.0 * d).min(300.0));
    let t = 0.87 * fy * top.area();
    let cap = t * (d - 0.42 * t / (360.0 * fck)) / 1e6;
    let pt = top.area() / (10.0 * d);
    let checks = vec![
        Check::most("Bending at the root", "IS 456 cl. 38, Annex G", mu, cap, "kNm/m"),
        Check::most("Thickness for bending", "IS 456 G-1.1", mu, crate::sections::mu_lim(fck, fy, 1000.0, d), "kNm/m"),
        Check::most("Shear", "IS 456 cl. 40.2.1.1, Table 19", vu / d, slab_k(thickness) * tau_c(fck, pt), "N/mm²"),
        Check::most("Deflection: span to depth", "IS 456 cl. 23.2.1 a", l * 1000.0 / d, 7.0 * kt(fy, pt, need / top.area()), ""),
    ];
    LedgeDesign { thickness, reach: r3(reach), length: r3(length), moment: r3(mu), top, distribution: Mesh::pick(least, &[8.0], 300.0), back: r3((1.5 * l).max(ld(fck, fy, top.dia) / 1000.0)), checks }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_room_slab() {
        // 4 × 5 m, two adjacent edges free, 6 kN/m² in all: coefficients of case 4 at 1.25
        let s = design(&SlabIn { thickness: 150.0, w: 4.0, h: 5.0, continuous: [true, true, false, false], dead: 5.0, walls: 0.0, live: 2.0, fck: 25.0, fy: 500.0, cover: 20.0 });
        assert_eq!(s.case, 4);
        assert!(s.short_x && s.two_way);
        assert!((s.moments[0] - 0.0625 * 10.5 * 16.0).abs() < 0.01);
        assert!((s.moments[1] - 0.047 * 10.5 * 16.0).abs() < 0.01);
        assert!((s.moments[3] - 0.035 * 10.5 * 16.0).abs() < 0.01);
        assert!(s.checks.iter().all(Check::ok), "{:#?}", s.checks);
        assert!(s.short_top.unwrap().area() >= s.short_bottom.area());
    }

    #[test]
    fn a_long_panel_spans_one_way() {
        let s = design(&SlabIn { thickness: 125.0, w: 7.0, h: 3.0, continuous: [true, false, true, false], dead: 4.6, walls: 0.0, live: 2.0, fck: 25.0, fy: 500.0, cover: 20.0 });
        assert!(!s.two_way && !s.short_x);
        // continuous on both long sides: w l²/12 (dead) + w l²/9 (live)
        assert!((s.moments[0] - 1.5 * 9.0 * (4.6 / 12.0 + 2.0 / 9.0)).abs() < 0.01);
    }
}
