//! Dog-legged stairs on a waist slab: IS 456 cl. 33.

use serde::{Deserialize, Serialize};

use super::{Check, Mesh, r3};
use crate::codes::{kt, slab_k, tau_c};
use crate::sections::flexure;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StairDesign {
    /// Storey it climbs, 1 = the lowest.
    pub storey: usize,
    /// Well on plan: lowest corner and size, m.
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub rise: f64,
    pub risers: usize,
    /// Riser and tread, mm.
    pub riser: f64,
    pub tread: f64,
    pub flights: usize,
    pub width: f64,
    pub going: f64,
    pub landing: f64,
    pub span: f64,
    pub waist: f64,
    pub load: f64,
    pub moment: f64,
    pub main: Mesh,
    pub distribution: Mesh,
    pub checks: Vec<Check>,
}

#[allow(clippy::too_many_arguments)]
pub fn design(storey: usize, well: (f64, f64, f64, f64), rise: f64, live: f64, finish: f64, fck: f64, fy: f64, cover: f64, home: bool) -> StairDesign {
    let (x, y, w, h) = well;
    let (long, short) = (w.max(h), w.min(h));
    let most = if home { 190.0 } else { 150.0 };
    let width = ((short - 0.10) / 2.0).max(0.6);
    // enough risers for a comfortable step, as many as the well has room for
    let mut risers = (rise * 1000.0 / (most - 20.0)).ceil() as usize;
    if risers % 2 == 1 {
        risers += 1;
    }
    let per = risers / 2;
    let landing = width.min(long * 0.3).max(0.75);
    let tread = (((long - landing - 0.25).max(1.0) * 1000.0 / (per - 1).max(1) as f64) / 5.0).floor() * 5.0;
    let tread = tread.min(300.0);
    let riser = rise * 1000.0 / risers as f64;
    let going = (per - 1) as f64 * tread / 1000.0;
    // flight and landing span together between the beams at both ends (cl. 33.1)
    let span = long;
    let mut waist = 125.0;
    loop {
        let slope = (riser * riser + tread * tread).sqrt() / tread;
        let dead = waist / 1000.0 * 25.0 * slope + riser / 2000.0 * 25.0 + finish;
        let wu = 1.5 * (dead + live);
        let mu = wu * span * span / 8.0;
        let d = waist - cover - 6.0;
        let least = 0.0012 * waist * 1000.0;
        let need = flexure(fck, fy, 1000.0, d, 20.0, mu).ast.max(least);
        let main = Mesh::pick(need, &[10.0, 12.0, 16.0], (3.0 * d).min(200.0));
        let distribution = Mesh::pick(least, &[8.0], 250.0);
        let t = 0.87 * fy * main.area();
        let cap = t * (d - 0.42 * t / (360.0 * fck)) / 1e6;
        let pt = main.area() / (10.0 * d);
        let checks = vec![
            Check::most("Bending at midspan", "IS 456 cl. 33, Annex G", mu, cap, "kNm/m"),
            Check::most("Thickness for bending", "IS 456 G-1.1", mu, crate::sections::mu_lim(fck, fy, 1000.0, d), "kNm/m"),
            Check::most("Shear", "IS 456 cl. 40.2.1.1", wu * span / 2.0 / d, slab_k(waist) * tau_c(fck, pt), "N/mm²"),
            Check::most("Deflection: span to depth", "IS 456 cl. 23.2.1", span * 1000.0 / d, 20.0 * kt(fy, pt, need / main.area()), ""),
            Check::most("Riser", "National Building Code, part 4", riser, most, "mm").detail(),
            Check::least("Tread", "National Building Code, part 4", tread, if home { 250.0 } else { 300.0 }, "mm").detail(),
        ];
        if checks.iter().take(4).all(Check::ok) || waist >= 300.0 {
            return StairDesign { storey, x: r3(x), y: r3(y), w: r3(w), h: r3(h), rise: r3(rise), risers, riser: r3(riser), tread, flights: 2, width: r3(width), going: r3(going), landing: r3(long - going), span: r3(span), waist, load: r3(wu), moment: r3(mu), main, distribution, checks };
        }
        waist += 25.0;
    }
}
