//! Beams: IS 456 cl. 22, 23, 26, 38, 40, 41 and IS 13920 cl. 6.

use serde::{Deserialize, Serialize};

use super::{Bars, Check, r3};
use crate::codes::{area, kc, kt, ld};
use crate::sections::{flexure, links, moment_capacity, mu_lim};

pub struct Material {
    pub fck: f64,
    pub fy: f64,
    pub cover: f64,
    pub ductile: bool,
}

/// One span between columns, or up to a free or beam-held end.
#[derive(Debug, Clone, Default)]
pub struct SpanIn {
    /// Length between the centres, m.
    pub length: f64,
    /// Half widths of the columns at the ends, m (0: no column there).
    pub half: [f64; 2],
    /// Free end on the left, on the right.
    pub free: [bool; 2],
    /// Distances of the stations, m.
    pub at: Vec<f64>,
    /// Largest sagging and hogging moments and shear there, kNm and kN.
    pub sag: Vec<f64>,
    pub hog: Vec<f64>,
    pub shear: Vec<f64>,
    pub twist: f64,
    /// Shear of 1.2 (DL + LL) on a simple span at both ends, kN.
    pub gravity: [f64; 2],
    /// Width of the slab that works with it, mm (the beam's own: no slab).
    pub flange: f64,
    pub flange_depth: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BeamLinks {
    pub dia: f64,
    pub legs: usize,
    /// Close to the supports, over `length` metres from the face.
    pub end: f64,
    pub length: f64,
    pub middle: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpanDesign {
    /// Top bars through the whole line, and more over the left and right support.
    pub top: Bars,
    pub left: Option<Bars>,
    pub right: Option<Bars>,
    pub bottom: Bars,
    /// More at the bottom of the middle.
    pub middle: Option<Bars>,
    pub links: BeamLinks,
    /// Bars on the side faces of deep beams.
    pub side: Option<Bars>,
    /// Moment strength at the left and right support: hogging, sagging, kNm.
    pub strength: [[f64; 2]; 2],
    pub checks: Vec<Check>,
}

const DIAS: [f64; 4] = [12.0, 16.0, 20.0, 25.0];

/// Bars that fit side by side.
fn fits(b: f64, cover: f64, link: f64, dia: f64) -> usize {
    let gap = dia.max(25.0);
    (((b - 2.0 * (cover + link) + gap) / (dia + gap)).floor() as usize).max(2)
}

/// Least number and size giving `need`, at most `most` bars.
fn pick(need: f64, from: usize, most: usize, smallest: f64) -> Option<Bars> {
    let mut best: Option<Bars> = None;
    for n in from..=most {
        for dia in DIAS.into_iter().filter(|d| *d >= smallest) {
            let b = Bars { n, dia };
            if b.area() + 1.0 >= need && best.is_none_or(|x| b.area() < x.area() - 1.0) {
                best = Some(b);
            }
        }
    }
    best
}

fn total(a: Bars, more: Option<Bars>) -> f64 {
    a.area() + more.map_or(0.0, |b| b.area())
}

/// Design all spans of one line of beams together, so that bars over a
/// support serve both sides. `None`: the size is too small.
pub fn design(m: &Material, b: f64, depth: f64, spans: &[SpanIn]) -> Option<Vec<SpanDesign>> {
    let link = 8.0;
    let edge = m.cover + link + 8.0;
    let (fck, fy) = (m.fck, m.fy);
    let least = if m.ductile { 0.24 * fck.sqrt() / fy } else { 0.85 / fy };
    let most = if m.ductile { 0.025 } else { 0.04 };
    // bars in a second layer lower the depth
    let eff = |layers: usize| depth - edge - if layers > 1 { 22.0 } else { 0.0 };
    let min_steel = least * b * eff(1);
    if m.ductile && b < 200.0 {
        return None;
    }

    // steel needed on each face at each station, outside the columns
    struct Need {
        top: [f64; 2],
        top_mid: f64,
        bot: [f64; 2],
        bot_mid: f64,
    }
    let mut needs = Vec::new();
    for s in spans {
        let clear = s.length - s.half[0] - s.half[1];
        let mut n = Need { top: [0.0; 2], top_mid: 0.0, bot: [0.0; 2], bot_mid: 0.0 };
        // IS 456 cl. 41.4.2: twist as extra bending
        let mt = s.twist * (1.0 + depth / b) / 1.7;
        for ((x, sag), hog) in s.at.iter().zip(&s.sag).zip(&s.hog) {
            let t = (x - s.half[0]) / clear;
            if !(-0.001..=1.001).contains(&t) {
                continue;
            }
            let mt = if s.twist > 1.0 { mt } else { 0.0 };
            // the slab helps in compression when the block stays inside it
            let by_flange = flexure(fck, fy, s.flange.max(b), eff(1), edge, sag + mt);
            let deep = by_flange.ast * 0.87 * fy / (0.36 * fck * s.flange.max(b)) > s.flange_depth;
            let f = if deep { flexure(fck, fy, b, eff(1), edge, sag + mt) } else { by_flange };
            let h = flexure(fck, fy, b, eff(2), edge, hog + mt);
            let (top, bot) = (if *hog > 0.0 { h.ast } else { 0.0 }.max(f.asc), if *sag > 0.0 { f.ast } else { 0.0 }.max(h.asc));
            if t <= 0.30 {
                n.top[0] = n.top[0].max(top);
            }
            if t >= 0.70 {
                n.top[1] = n.top[1].max(top);
            }
            if (0.30..=0.70).contains(&t) {
                n.top_mid = n.top_mid.max(top);
            }
            if t < 0.15 {
                n.bot[0] = n.bot[0].max(bot);
            } else if t > 0.85 {
                n.bot[1] = n.bot[1].max(bot);
            } else {
                n.bot_mid = n.bot_mid.max(bot);
            }
        }
        if m.ductile {
            // cl. 6.2.3 and 6.2.4
            let peak = n.top[0].max(n.top[1]);
            n.top_mid = n.top_mid.max(peak / 4.0);
            for e in 0..2 {
                n.bot[e] = n.bot[e].max(n.top[e] / 2.0);
            }
            n.bot_mid = n.bot_mid.max(peak / 4.0);
        }
        // cl. 26.2.3.3: a third of the midspan steel goes into the support
        for e in 0..2 {
            n.bot[e] = n.bot[e].max(n.bot_mid / 3.0);
        }
        needs.push(n);
    }
    // over a column both sides share the same bars
    for i in 1..needs.len() {
        let t = needs[i - 1].top[1].max(needs[i].top[0]);
        needs[i - 1].top[1] = t;
        needs[i].top[0] = t;
    }

    let through = if b >= 300.0 { 3 } else { 2 };
    let top_need = needs.iter().map(|n| n.top_mid).fold(min_steel, f64::max);
    // prefer a through bar that keeps the extra bars over supports few
    let peak = needs.iter().flat_map(|n| n.top).fold(0.0, f64::max);
    let top = [top_need, peak / 3.0].iter().map(|n| pick(n.max(top_need), through, through, 12.0)).next_back()??;
    let layer = |dia: f64| fits(b, m.cover, link, dia);
    let extra = |need: f64, base: Bars| -> Option<Option<Bars>> {
        let rest = need - base.area();
        if rest <= 1.0 {
            return Some(None);
        }
        // beside the through bars first, then one more layer
        let room = (2 * layer(25.0)).saturating_sub(base.n).max(1);
        pick(rest, 1, room.min(4), 12.0).map(Some)
    };

    let mut out = Vec::new();
    for (s, n) in spans.iter().zip(&needs) {
        let left = extra(n.top[0], top)?;
        let right = extra(n.top[1], top)?;
        let mut ends = n.bot[0].max(n.bot[1]).max(min_steel);
        if m.ductile {
            // cl. 6.2.3 counts the top steel that is there, not what was needed
            ends = ends.max(total(top, left).max(total(top, right)) / 2.0);
        }
        let all = n.bot_mid.max(ends);
        // straight bottom bars; the rest stops short of the supports
        let one = pick(all, through, layer(20.0).min(4), 12.0).filter(|p| p.area() < all * 1.25 || all <= min_steel * 1.05);
        let (bottom, middle) = match one {
            Some(b) => (b, None),
            None => {
                let base = pick(ends.max(all * 0.5), through, layer(25.0).min(4), 12.0)?;
                (base, extra(all, base)?)
            }
        };
        let layers = |a: Bars, more: Option<Bars>| if a.n + more.map_or(0, |b| b.n) > layer(a.dia.max(more.map_or(0.0, |b| b.dia))) { 2 } else { 1 };
        let clear = s.length - s.half[0] - s.half[1];
        let ast_top = [total(top, left), total(top, right)];
        let ast_bot = total(bottom, middle);
        if ast_top.iter().any(|a| *a > most * b * eff(1)) || ast_bot > most * b * eff(1) {
            return None;
        }
        let hogging = [0, 1].map(|e| moment_capacity(fck, fy, b, eff(layers(top, if e == 0 { left } else { right })), edge, ast_top[e], bottom.area()));
        // the slab on top is in compression there
        let sagging = [0, 1].map(|_| moment_capacity(fck, fy, s.flange.max(b), eff(1), edge, bottom.area(), top.area()));
        let mid_cap = moment_capacity(fck, fy, s.flange.max(b), eff(layers(bottom, middle)), edge, ast_bot, top.area());

        // --- checks
        let worst = |v: &[f64], from: f64, to: f64| s.at.iter().zip(v).filter(|(x, _)| { let t = (**x - s.half[0]) / clear; t >= from - 1e-3 && t <= to + 1e-3 }).map(|(_, v)| *v).fold(0.0, f64::max);
        let mut checks = vec![
            Check::most("Bending over the left support", "IS 456 cl. 38, Annex G", worst(&s.hog, 0.0, 0.30), hogging[0], "kNm"),
            Check::most("Bending in the middle", "IS 456 cl. 38, Annex G", worst(&s.sag, 0.15, 0.85), mid_cap, "kNm"),
            Check::most("Bending over the right support", "IS 456 cl. 38, Annex G", worst(&s.hog, 0.70, 1.0), hogging[1], "kNm"),
            Check::most("Bending at the bottom of the supports", "IS 456 cl. 38, Annex G", worst(&s.sag, 0.0, 0.15).max(worst(&s.sag, 0.85, 1.0)), sagging[0], "kNm"),
            Check::least("Least steel on a face", if m.ductile { "IS 13920 cl. 6.2.1" } else { "IS 456 cl. 26.5.1.1" }, top.area().min(bottom.area()), min_steel, "mm²").detail(),
            Check::most("Most steel on a face", if m.ductile { "IS 13920 cl. 6.2.2" } else { "IS 456 cl. 26.5.1.1" }, ast_top[0].max(ast_top[1]).max(ast_bot) / (b * eff(1)) * 100.0, most * 100.0, "%").detail(),
        ];

        // shear at d from the face, and from hinges at both ends for a ductile frame
        let d = eff(1);
        let v_end = s.at.iter().zip(&s.shear).filter(|(x, _)| **x >= s.half[0] + d.min(clear * 250.0) / 1000.0 - 0.01 && **x <= s.length - s.half[1] - d.min(clear * 250.0) / 1000.0 + 0.01).map(|(_, v)| *v).fold(0.0, f64::max);
        let v_mid = worst(&s.shear, 0.25, 0.75);
        let twist = if s.twist > 1.0 { 1.6 * s.twist / (b / 1000.0) } else { 0.0 };
        let mut v_design = v_end + twist;
        let mut v_middle = v_mid + twist;
        let framed = m.ductile && s.half[0] > 0.0 && s.half[1] > 0.0;
        let mut hinge = 0.0;
        if framed {
            let sway = 1.4 * (hogging[0] + sagging[1]).max(hogging[1] + sagging[0]) / clear;
            hinge = s.gravity[0].abs().max(s.gravity[1].abs()) + sway;
            v_design = v_design.max(hinge);
            v_middle = v_middle.max(sway + 0.5 * s.gravity[0].abs().max(s.gravity[1].abs()));
        }
        let concrete = !framed;
        let small = [Some(top), left, right, Some(bottom), middle].into_iter().flatten().map(|b| b.dia).fold(25.0, f64::min);
        let cap_end = if m.ductile { (d / 4.0).min(8.0 * small).min(100.0) } else { 300.0 };
        let cap_mid = if m.ductile { d / 2.0 } else { 300.0 };
        let mut found = None;
        for (dia, legs) in [(8.0, 2), (10.0, 2), (8.0, 4), (10.0, 4)] {
            if legs == 4 && b < 300.0 {
                continue;
            }
            let e = links(fck, fy, b, d, v_design, ast_top[0].min(ast_top[1]).min(ast_bot), dia, legs, concrete, 1.0);
            let c = links(fck, fy, b, d, v_middle, ast_bot, dia, legs, concrete, 1.0);
            if e.tau_v > e.tau_max {
                return None;
            }
            let round = |s: f64| (s / 25.0 + 1e-6).floor() * 25.0;
            let end = round(e.spacing.min(cap_end));
            if end >= 75.0 {
                found = Some((dia, legs, end, round(c.spacing.min(cap_mid)).max(end), e, c));
                break;
            }
        }
        let (dia, legs, end, middle_s, e, c) = found?;
        let strength = |s: f64, l: &crate::sections::Links| (l.tau_c * b * d + 0.87 * fy.min(415.0) * legs as f64 * area(dia) * d / s) / 1e3;
        checks.push(Check::most("Shear near the supports", if framed && hinge >= v_end + twist { "IS 13920 cl. 6.3.3 (hinges at both ends)" } else { "IS 456 cl. 40, Table 19" }, v_design, strength(end, &e), "kN"));
        checks.push(Check::most("Shear in the middle", "IS 456 cl. 40, Table 19", v_middle, strength(middle_s, &c), "kN"));
        checks.push(Check::most("Largest shear stress", "IS 456 Table 20", e.tau_v, e.tau_max, "N/mm²"));
        checks.push(Check::most("Spacing of links near the supports", if m.ductile { "IS 13920 cl. 6.3.5" } else { "IS 456 cl. 26.5.1.5" }, end, if m.ductile { cap_end.max(75.0) } else { (0.75 * d).min(300.0) }, "mm").detail());

        // stiffness
        let free = s.free[0] || s.free[1];
        let ends_held = s.half.iter().filter(|h| **h > 0.0).count();
        let basic = if free { 7.0 } else if ends_held == 2 { 26.0 } else { 20.0 };
        let (main, need) = if free { (ast_top[0].max(ast_top[1]), n.top[0].max(n.top[1])) } else { (ast_bot, n.bot_mid) };
        let factor = kt(fy, 100.0 * main / (b * d), need / main) * kc(100.0 * (if free { bottom.area() } else { top.area() }) / (b * d));
        checks.push(Check::most("Deflection: span to depth", "IS 456 cl. 23.2.1", clear * 1000.0 / d, basic * factor * if clear > 10.0 && !free { 10.0 / clear } else { 1.0 }, ""));
        checks.push(Check::most("Sideways stability", "IS 456 cl. 23.3", clear, (60.0 * b).min(250.0 * b * b / d) / 1000.0, "m").detail());
        if m.ductile && framed {
            checks.push(Check::most("Depth against clear span", "IS 13920 cl. 6.1.3", depth, clear * 250.0, "mm").detail());
            checks.push(Check::least("Bottom steel at the supports", "IS 13920 cl. 6.2.3", bottom.area(), (ast_top[0].max(ast_top[1])) / 2.0, "mm²").detail());
        }
        let side = (depth > 750.0).then(|| Bars { n: 2 * ((depth / 300.0).floor() as usize), dia: 10.0 });
        out.push(SpanDesign {
            top,
            left,
            right,
            bottom,
            middle,
            links: BeamLinks { dia, legs, end, length: r3((((2.0 * d / 1000.0).min(clear / 3.0).max(0.25)) * 20.0 - 1e-6).ceil() / 20.0), middle: middle_s },
            side,
            strength: [[r3(hogging[0]), r3(sagging[0])], [r3(hogging[1]), r3(sagging[1])]],
            checks,
        });
    }
    Some(out)
}

/// A size nothing fits into, given by the engineer: as many bars as go in,
/// and by how much that is not enough.
pub fn too_small(m: &Material, b: f64, depth: f64, spans: &[SpanIn]) -> Vec<SpanDesign> {
    let link = 8.0;
    let edge = m.cover + link + 8.0;
    let d = (depth - edge).max(30.0);
    let n = fits(b, m.cover, link, 20.0);
    let bars = Bars { n, dia: 20.0 };
    let cap = moment_capacity(m.fck, m.fy, b, d, edge.min(d * 0.8), bars.area(), bars.area());
    spans
        .iter()
        .map(|s| {
            let inside = |x: f64| x >= s.half[0] - 0.001 && x <= s.length - s.half[1] + 0.001;
            let worst = |v: &[f64]| s.at.iter().zip(v).filter(|(x, _)| inside(**x)).map(|(_, v)| *v).fold(0.0, f64::max);
            let clear = s.length - s.half[0] - s.half[1];
            let v = links(m.fck, m.fy, b, d, worst(&s.shear), bars.area(), 10.0, 2, true, 1.0);
            let mut checks = vec![
                Check::most("Bending over the supports", "IS 456 cl. 38, Annex G", worst(&s.hog), cap, "kNm"),
                Check::most("Bending in the middle", "IS 456 cl. 38, Annex G", worst(&s.sag), cap, "kNm"),
                Check::most("Largest shear stress", "IS 456 Table 20", v.tau_v, v.tau_max, "N/mm²"),
            ];
            if m.ductile && s.half[0] > 0.0 && s.half[1] > 0.0 {
                checks.push(Check::most("Depth against clear span", "IS 13920 cl. 6.1.3", depth, clear * 250.0, "mm"));
            }
            SpanDesign { top: bars, left: None, right: None, bottom: bars, middle: None, links: BeamLinks { dia: 10.0, legs: 2, end: 75.0, length: r3(clear / 2.0), middle: 75.0 }, side: None, strength: [[r3(cap); 2]; 2], checks }
        })
        .collect()
}

/// The least depth of this width that passes every check under the same forces, mm.
pub fn enough(m: &Material, b: f64, depth: f64, spans: &[SpanIn]) -> Option<f64> {
    (1..=40).map(|k| (depth / 25.0).floor() * 25.0 + 25.0 * k as f64).take_while(|d| *d <= 1200.0).find(|d| design(m, b, *d, spans).is_some_and(|v| v.iter().all(|s| s.checks.iter().all(Check::ok))))
}

/// Length of a lap in tension, mm (IS 456 cl. 26.2.5.1).
pub fn lap(fck: f64, fy: f64, dia: f64) -> f64 {
    ld(fck, fy, dia).max(30.0 * dia)
}

/// Whether a size can carry a moment at all, for the first guess.
pub fn starting_depth(fck: f64, fy: f64, b: f64, mu: f64) -> f64 {
    (mu / mu_lim(fck, fy, b, 1000.0)).sqrt() * 1000.0
}
