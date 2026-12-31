//! Foundations: IS 456 cl. 31.6, 34 and IS 1904. Isolated pads, pads shared by
//! several columns and rafts by the rigid method (IS 2950).

use serde::{Deserialize, Serialize};

use super::{Check, Mesh, r3, raft};
use crate::codes::{ld, ld_comp, tau_c};
use crate::sections::{flexure, mu_lim};

/// A column standing on the pad: place, size (m) and bar size (mm).
#[derive(Debug, Clone, Copy)]
pub struct Foot {
    pub x: f64,
    pub y: f64,
    pub bx: f64,
    pub by: f64,
    pub bar: f64,
}

/// Forces on the pad for one combination, per column: axial kN and moments kNm.
#[derive(Debug, Clone)]
pub struct Push {
    pub acts: Vec<[f64; 3]>,
    pub seismic: bool,
    pub sideways: bool,
}

pub struct FootIn<'a> {
    pub columns: &'a [Foot],
    pub service: &'a [Push],
    pub factored: &'a [Push],
    pub sbc: f64,
    /// Share by which the bearing capacity may be passed in an earthquake.
    pub more: f64,
    pub fck: f64,
    pub fck_column: f64,
    pub fy: f64,
    pub cover: f64,
    pub smallest: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FootingDesign {
    /// Lowest corner and size on plan, m.
    pub x: f64,
    pub y: f64,
    pub lx: f64,
    pub ly: f64,
    pub depth: f64,
    /// Bottom bars along X and along Y.
    pub bottom_x: Mesh,
    pub bottom_y: Mesh,
    pub top_x: Option<Mesh>,
    pub top_y: Option<Mesh>,
    /// Working load and largest pressure without sideways loads.
    pub load: f64,
    pub pressure: f64,
    pub checks: Vec<Check>,
}

fn round_up(v: f64, to: f64) -> f64 {
    (v / to - 1e-6).ceil() * to
}

/// Load, and its distances from the middle of the pad.
fn resultant(p: &Push, feet: &[Foot], centre: (f64, f64)) -> (f64, f64, f64) {
    let mut s = (0.0, 0.0, 0.0);
    for (a, f) in p.acts.iter().zip(feet) {
        s.0 += a[0];
        s.1 += a[0] * (f.x - centre.0) + a[1];
        s.2 += a[0] * (f.y - centre.1) + a[2];
    }
    if s.0 <= 0.0 { (s.0, f64::INFINITY, f64::INFINITY) } else { (s.0, (s.1 / s.0).abs(), (s.2 / s.0).abs()) }
}

/// Pressure on the part of the pad that stays pressed (IS 6403 cl. 5.1.2.2).
fn pressure(p: f64, ex: f64, ey: f64, lx: f64, ly: f64) -> f64 {
    let (a, b) = (lx - 2.0 * ex, ly - 2.0 * ey);
    if a <= 0.0 || b <= 0.0 { f64::INFINITY } else { p / (a * b) }
}

/// Pad over all given columns. The load is brought to the middle of the pad.
pub fn design(i: &FootIn) -> FootingDesign {
    let feet = i.columns;
    let one = feet.len() == 1;
    let still = &i.service[0];
    let sum: f64 = still.acts.iter().map(|a| a[0]).sum();
    let middle = if one { (feet[0].x, feet[0].y) } else { (still.acts.iter().zip(feet).map(|(a, f)| a[0] * f.x).sum::<f64>() / sum, still.acts.iter().zip(feet).map(|(a, f)| a[0] * f.y).sum::<f64>() / sum) };
    if one {
        return pad(i, middle);
    }
    // two ways to place a shared pad: under the middle of the load, so that it
    // presses evenly, or tight around the columns. The smaller one wins.
    let (lo, hi) = feet.iter().fold(((f64::INFINITY, f64::INFINITY), (f64::NEG_INFINITY, f64::NEG_INFINITY)), |(l, h), f| ((l.0.min(f.x - f.bx / 2.0), l.1.min(f.y - f.by / 2.0)), (h.0.max(f.x + f.bx / 2.0), h.1.max(f.y + f.by / 2.0))));
    let (a, b) = (pad(i, middle), pad(i, ((lo.0 + hi.0) / 2.0, (lo.1 + hi.1) / 2.0)));
    let good = |f: &FootingDesign| f.checks.iter().all(Check::ok);
    if (good(&b) && !good(&a)) || (good(&b) == good(&a) && b.lx * b.ly * b.depth < a.lx * a.ly * a.depth) { b } else { a }
}

fn pad(i: &FootIn, centre: (f64, f64)) -> FootingDesign {
    let feet = i.columns;
    let one = feet.len() == 1;
    let still = &i.service[0];
    // 10 % for the pad and the soil on it
    let own = 1.10;
    // the columns must stand on it with a margin all round
    let reach = |along_x: bool| feet.iter().map(|f| if along_x { (f.x - centre.0).abs() + f.bx / 2.0 } else { (f.y - centre.1).abs() + f.by / 2.0 }).fold(0.0, f64::max);
    let margin = if one { 0.15 } else { 0.30 };
    let (rx, ry) = (reach(true) + margin, reach(false) + margin);

    let mut over = if one { (i.smallest / 2.0 - rx).max(0.0).max(0.0) } else { 0.0 };
    let fits = |lx: f64, ly: f64| {
        i.service.iter().all(|s| {
            let (p, ex, ey) = resultant(s, feet, centre);
            let allow = i.sbc * if s.seismic { 1.0 + i.more } else if s.sideways { 1.25 } else { 1.0 };
            // with sideways loads a third of the pad may lift
            let most = if s.sideways { 1.0 / 3.0 } else { 1.0 / 6.0 };
            p > 0.0 && ex <= lx * most && ey <= ly * most && pressure(p * own, ex, ey, lx, ly) <= allow
        })
    };
    let size = |o: f64| (round_up(2.0 * (rx + o), 0.1).max(i.smallest), round_up(2.0 * (ry + o), 0.1).max(i.smallest));
    while !{ let (a, b) = size(over); fits(a, b) } && over < 8.0 {
        over += 0.05;
    }
    let (lx, ly) = size(over);
    let corner = (centre.0 - lx / 2.0, centre.1 - ly / 2.0);

    // factored pressure as an even load over the pressed part
    let qu = i
        .factored
        .iter()
        .map(|s| {
            let (p, ex, ey) = resultant(s, feet, centre);
            if p <= 0.0 { 0.0 } else { pressure(p, ex.min(lx / 3.0), ey.min(ly / 3.0), lx, ly) }
        })
        .fold(0.0, f64::max);
    let greatest: Vec<f64> = (0..feet.len()).map(|c| i.factored.iter().map(|s| s.acts[c][0]).fold(0.0, f64::max)).collect();

    // strips: rows of columns in each direction with their share of the width
    let strips = |along_x: bool| -> Vec<(f64, Vec<usize>)> {
        let key = |f: &Foot| if along_x { f.y } else { f.x };
        let (from, wide) = if along_x { (corner.1, ly) } else { (corner.0, lx) };
        let mut order: Vec<usize> = (0..feet.len()).collect();
        order.sort_by(|a, b| key(&feet[*a]).total_cmp(&key(&feet[*b])));
        let mut rows: Vec<Vec<usize>> = Vec::new();
        for c in order {
            match rows.last_mut() {
                Some(r) if key(&feet[c]) - key(&feet[r[0]]) < 1.0 => r.push(c),
                _ => rows.push(vec![c]),
            }
        }
        let mid: Vec<f64> = rows.iter().map(|r| r.iter().map(|c| key(&feet[*c])).sum::<f64>() / r.len() as f64).collect();
        (0..rows.len())
            .map(|k| {
                let lo = if k == 0 { from } else { (mid[k - 1] + mid[k]) / 2.0 };
                let hi = if k + 1 == rows.len() { from + wide } else { (mid[k] + mid[k + 1]) / 2.0 };
                (hi - lo, rows[k].clone())
            })
            .collect()
    };
    /// Largest sagging (bottom), hogging (top) and shear at `d` per metre width.
    fn along(w: f64, from: f64, len: f64, columns: &[(f64, f64, f64)], d: f64) -> (f64, f64, f64) {
        // columns: place, width, load. Upward load made to balance them.
        let total: f64 = columns.iter().map(|c| c.2).sum();
        let mean = columns.iter().map(|c| c.2 * c.0).sum::<f64>() / total - (from + len / 2.0);
        let q0 = total / len;
        let slope = 12.0 * total * mean / len.powi(3);
        let n = 400;
        let (mut bottom, mut top, mut shear) = (0.0f64, 0.0f64, 0.0f64);
        let (mut v, mut m) = (0.0, 0.0);
        let ds = len / n as f64;
        for k in 0..n {
            let x = from + (k as f64 + 0.5) * ds;
            let mut q = q0 + slope * (x - from - len / 2.0);
            for c in columns {
                if (x - c.0).abs() < c.1 / 2.0 {
                    q -= c.2 / c.1;
                }
            }
            m += v * ds + q * ds * ds / 2.0;
            v += q * ds;
            let end = from + (k + 1) as f64 * ds;
            let near = columns.iter().map(|c| (end - c.0).abs() - c.1 / 2.0).fold(f64::INFINITY, f64::min);
            if near >= -ds {
                bottom = bottom.max(m);
                top = top.max(-m);
            }
            if near >= d {
                shear = shear.max(v.abs());
            }
        }
        (bottom / w, top / w, shear / w)
    }

    let mut depth: f64 = if one { 300.0 } else { 400.0 };
    loop {
        let bar = 12.0;
        let dx = depth - i.cover - bar / 2.0;
        let dy = dx - bar;
        // per direction: bottom moment, top moment, shear per metre
        let demand = |along_x: bool, d: f64| -> (f64, f64, f64) {
            if one {
                let f = &feet[0];
                let a = if along_x { (lx - f.bx) / 2.0 } else { (ly - f.by) / 2.0 };
                return (qu * a * a / 2.0, 0.0, qu * (a - d / 1000.0).max(0.0));
            }
            let mut w = (0.0f64, 0.0f64, 0.0f64);
            for (wide, row) in strips(along_x) {
                let load: f64 = row.iter().map(|c| greatest[*c]).sum();
                let (from, len) = if along_x { (corner.0, lx) } else { (corner.1, ly) };
                let cols: Vec<(f64, f64, f64)> = row
                    .iter()
                    .map(|c| {
                        let f = &feet[*c];
                        if along_x { (f.x, f.bx, greatest[*c]) } else { (f.y, f.by, greatest[*c]) }
                    })
                    .collect();
                // where a single column sits across the pad, only a band works with it
                let band = if row.len() == 1 { wide.min(if along_x { feet[row[0]].by } else { feet[row[0]].bx } + 2.0 * d / 1000.0 + 0.6) } else { wide };
                let r = along(band, from, len, &cols, d / 1000.0);
                debug_assert!(load > 0.0);
                w = (w.0.max(r.0), w.1.max(r.1), w.2.max(r.2));
            }
            w
        };
        let (mx, my) = if feet.len() > 4 {
            let r = raft::plate(&raft::Plate { feet, at: corner, size: (lx, ly), depth, fck: i.fck, spring: 120.0 * i.sbc }, i.factored);
            ((r.bottom[0], r.top[0], r.shear[0]), (r.bottom[1], r.top[1], r.shear[1]))
        } else {
            (demand(true, dx), demand(false, dy))
        };
        let least = 0.0012 * depth * 1000.0;
        let widest = if one { (3.0 * dy).min(200.0) } else { 200.0 };
        let mesh = |m: f64, d: f64, dias: &[f64]| Mesh::pick(flexure(i.fck, i.fy, 1000.0, d, 60.0, m).ast.max(least), dias, widest);
        // bars must also find their anchorage inside the pad
        let room = |along_x: bool| feet.iter().map(|f| if along_x { (f.x - f.bx / 2.0 - corner.0).min(corner.0 + lx - f.x - f.bx / 2.0) } else { (f.y - f.by / 2.0 - corner.1).min(corner.1 + ly - f.y - f.by / 2.0) }).fold(f64::INFINITY, f64::min) * 1000.0 - i.cover;
        let dias = |along_x: bool| -> Vec<f64> {
            if !one {
                // bars run on under all columns; their ends carry only the edge strip
                return vec![10.0, 12.0, 16.0, 20.0, 25.0];
            }
            let ok: Vec<f64> = [10.0, 12.0, 16.0, 20.0].into_iter().filter(|d| ld(i.fck, i.fy, *d) <= room(along_x).max(ld(i.fck, i.fy, 10.0)) + 8.0 * d).collect();
            if ok.is_empty() { vec![10.0] } else { ok }
        };
        let bottom_x = mesh(mx.0, dx, &dias(true));
        let bottom_y = mesh(my.0, dy, &dias(false));
        let top = |m: f64, d: f64| (!one && (m > 1.0 || depth >= 500.0)).then(|| mesh(m, d, &[10.0, 12.0, 16.0, 20.0, 25.0]));
        let (top_x, top_y) = (top(mx.1, dx), top(my.1, dy));
        let cap = |m: Mesh, d: f64| {
            let t = 0.87 * i.fy * m.area();
            t * (d - 0.42 * t / (360.0 * i.fck)) / 1e6
        };
        let mut checks = Vec::new();
        for s in i.service.iter().take(1) {
            let (p, ex, ey) = resultant(s, feet, centre);
            checks.push(Check::most("Pressure on the soil, dead and live load", "IS 1904, IS 6403", pressure(p * own, ex, ey, lx, ly), i.sbc, "kN/m²"));
        }
        let worst = |seismic: bool| {
            i.service
                .iter()
                .filter(|s| s.sideways && s.seismic == seismic)
                .map(|s| {
                    let (p, ex, ey) = resultant(s, feet, centre);
                    pressure(p.max(0.1) * own, ex, ey, lx, ly)
                })
                .fold(0.0, f64::max)
        };
        checks.push(Check::most("Pressure on the soil with earthquake", "IS 1893-1:2016 cl. 6.3.5, Table 1", worst(true), i.sbc * (1.0 + i.more), "kN/m²"));
        checks.push(Check::most("Pressure on the soil with wind", "IS 1904 cl. 16.3", worst(false), i.sbc * 1.25, "kN/m²"));
        let lift = i.service.iter().map(|s| { let (p, ex, ey) = resultant(s, feet, centre); if p > 0.0 { (ex / lx).max(ey / ly) } else { 1.0 } }).fold(0.0, f64::max);
        checks.push(Check::most("Tipping: distance of the load from the middle", "IS 1904, IS 456 cl. 20.1", lift, 1.0 / 3.0, "of the side"));
        checks.push(Check::most("Bending along X", "IS 456 cl. 34.2.3", mx.0, cap(bottom_x, dx), "kNm/m"));
        checks.push(Check::most("Bending along Y", "IS 456 cl. 34.2.3", my.0, cap(bottom_y, dy), "kNm/m"));
        if let (Some(a), Some(b)) = (top_x, top_y) {
            checks.push(Check::most("Bending at the top", "IS 456 cl. 34.2.3", mx.1.max(my.1), if mx.1 >= my.1 { cap(a, dx) } else { cap(b, dy) }, "kNm/m"));
        }
        checks.push(Check::most("Thickness for bending", "IS 456 G-1.1", mx.0.max(my.0).max(mx.1).max(my.1), mu_lim(i.fck, i.fy, 1000.0, dy), "kNm/m"));
        let one_way = (mx.2 / dx / tau_c(i.fck, bottom_x.area() / (10.0 * dx))).max(my.2 / dy / tau_c(i.fck, bottom_y.area() / (10.0 * dy)));
        checks.push(Check { name: "Shear across the pad".into(), clause: "IS 456 cl. 34.2.4.1 a, Table 19".into(), demand: r3((mx.2 / dx).max(my.2 / dy)), limit: r3((mx.2 / dx).max(my.2 / dy) / one_way.max(1e-6)), unit: "N/mm²".into(), ratio: r3(one_way), detail: false });
        // punching at half the depth from each column
        let d = (dx + dy) / 2.0;
        let mut punch: (f64, f64, f64) = (0.0, 0.0, 1.0);
        for (c, f) in feet.iter().enumerate() {
            let (a, b) = (f.bx * 1000.0 + d, f.by * 1000.0 + d);
            // sides that would pass the edge of the pad do not work
            let (l, r) = ((f.x - corner.0) * 1000.0, (corner.0 + lx - f.x) * 1000.0);
            let (dn, up) = ((f.y - corner.1) * 1000.0, (corner.1 + ly - f.y) * 1000.0);
            let ax = (a / 2.0).min(l) + (a / 2.0).min(r);
            let ay = (b / 2.0).min(dn) + (b / 2.0).min(up);
            let mut round = 0.0;
            round += if l > a / 2.0 { ay } else { 0.0 };
            round += if r > a / 2.0 { ay } else { 0.0 };
            round += if dn > b / 2.0 { ax } else { 0.0 };
            round += if up > b / 2.0 { ax } else { 0.0 };
            let load = greatest[c] - (qu.min(greatest[c] / (lx * ly).max(0.01)) * ax * ay / 1e6);
            // a quarter more for the moment that goes over in shear (cl. 31.6.2.2)
            let v = 1.15 * load * 1e3 / (round * d).max(1.0);
            let ks = (0.5 + f.bx.min(f.by) / f.bx.max(f.by)).min(1.0);
            let allow = ks * 0.25 * i.fck.sqrt();
            if v / allow > punch.0 {
                punch = (v / allow, v, allow);
            }
        }
        checks.push(Check::most("Punching round the column", "IS 456 cl. 31.6.3", punch.1, punch.2, "N/mm²"));
        // bearing of the column on the pad
        let bearing = feet
            .iter()
            .zip(&greatest)
            .map(|(f, p)| {
                let a2 = (f.bx * 1000.0, f.by * 1000.0);
                let grow = 4.0 * depth;
                let a1 = (a2.0 + grow).min(lx * 1000.0) * (a2.1 + grow).min(ly * 1000.0);
                let k = (a1 / (a2.0 * a2.1)).sqrt().min(2.0);
                p * 1e3 / (a2.0 * a2.1) / (0.45 * (i.fck * k).min(i.fck_column))
            })
            .fold(0.0, f64::max);
        // stress above the bearing strength goes through the starter bars
        let bar_c = feet.iter().map(|f| f.bar).fold(0.0, f64::max);
        let have = depth - i.cover - 2.0 * bottom_x.dia;
        let by_bars = (1.0 - 1.0 / bearing.max(1e-3)).clamp(0.0, 1.0);
        let anchor = ld_comp(i.fck, i.fy, bar_c) * by_bars.max(0.35);
        checks.push(Check::most("Anchorage of the starter bars", "IS 456 cl. 34.4.3, 26.2.1", anchor, have, "mm"));
        for (name, m, along_x) in [("Anchorage of the bars along X", bottom_x, true), ("Anchorage of the bars along Y", bottom_y, false)] {
            let edge = (room(along_x) + i.cover) / 1000.0;
            let there = |all: f64| if one { all } else { all.min(qu * edge * edge / 2.0) };
            let used = if along_x { there(mx.0) / cap(bottom_x, dx) } else { there(my.0) / cap(bottom_y, dy) };
            // the end is bent up: a right-angle bend counts for 8 bar sizes
            let free = room(along_x) + 8.0 * m.dia + (depth - 2.0 * i.cover).min(200.0);
            checks.push(Check::most(name, "IS 456 cl. 34.2.4.3, 26.2.2.1", ld(i.fck, i.fy, m.dia) * used.min(1.0), free, "mm"));
        }
        checks.push(Check::least("Thickness at the edge", "IS 456 cl. 34.1.2", depth, 150.0, "mm").detail());
        checks.push(Check::least("Least steel", "IS 456 cl. 34.5.1", bottom_x.area().min(bottom_y.area()), least, "mm²/m").detail());

        let strong = checks.iter().skip(4).all(Check::ok);
        if strong || depth >= 1500.0 {
            let load: f64 = still.acts.iter().map(|a| a[0]).sum();
            let (p, ex, ey) = resultant(still, feet, centre);
            return FootingDesign { x: r3(corner.0), y: r3(corner.1), lx: r3(lx), ly: r3(ly), depth, bottom_x, bottom_y, top_x, top_y, load: r3(load), pressure: r3(pressure(p * own, ex, ey, lx, ly)), checks };
        }
        depth += 50.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push(p: f64, mx: f64, my: f64, sideways: bool) -> Push {
        Push { acts: vec![[p, mx, my]], seismic: sideways, sideways }
    }

    #[test]
    fn iitk_eq26_footing() {
        // column C2 with an 800 pedestal: the example takes 4.2 × 4.2 m, 900 deep,
        // checks 192.7 kN/m² of 200, one-way 0.255 and punching 0.648 N/mm²
        let foot = [Foot { x: 0.0, y: 0.0, bx: 0.8, by: 0.8, bar: 25.0 }];
        let f = design(&FootIn {
            columns: &foot,
            service: &[push(2899.0, 26.4, 18.8, false), push(2247.0, 14.7, 298.8, true)],
            factored: &[push(4348.5, 39.6, 28.2, false)],
            sbc: 200.0,
            more: 0.25,
            fck: 20.0,
            fck_column: 25.0,
            fy: 415.0,
            cover: 50.0,
            smallest: 1.0,
        });
        // it carries 15 % for its own weight, we carry 10 %
        assert!((4.0..=4.3).contains(&f.lx), "{}", f.lx);
        assert!((500.0..=950.0).contains(&f.depth), "{}", f.depth);
        assert!(f.checks.iter().all(Check::ok), "{:#?}", f.checks);
    }

    #[test]
    fn two_columns_share_a_pad() {
        let feet = [Foot { x: 0.0, y: 0.0, bx: 0.3, by: 0.45, bar: 16.0 }, Foot { x: 2.0, y: 0.0, bx: 0.3, by: 0.45, bar: 16.0 }];
        let two = |a: f64, b: f64| Push { acts: vec![[a, 0.0, 0.0], [b, 0.0, 0.0]], seismic: false, sideways: false };
        let f = design(&FootIn { columns: &feet, service: &[two(500.0, 700.0)], factored: &[two(750.0, 1050.0)], sbc: 150.0, more: 0.0, fck: 25.0, fck_column: 25.0, fy: 500.0, cover: 50.0, smallest: 1.0 });
        // the middle of the pad sits under the middle of the load
        let c = f.x + f.lx / 2.0;
        assert!((c - 700.0 * 2.0 / 1200.0).abs() < 0.01, "{c}");
        assert!(f.lx * f.ly * 150.0 >= 1200.0 * 1.1);
        assert!(f.checks.iter().all(Check::ok), "{:#?}", f.checks);
    }

    #[test]
    fn a_light_column_with_a_large_moment_gets_a_wider_pad() {
        let foot = [Foot { x: 0.0, y: 0.0, bx: 0.23, by: 0.45, bar: 16.0 }];
        let run = |m: f64| design(&FootIn { columns: &foot, service: &[push(200.0, 5.0, 5.0, false), push(180.0, 5.0, m, true)], factored: &[push(300.0, 8.0, 1.5 * m, true)], sbc: 200.0, more: 0.25, fck: 25.0, fck_column: 25.0, fy: 500.0, cover: 50.0, smallest: 1.0 });
        assert!(run(70.0).ly > run(10.0).ly);
    }
}
