//! Bar bending schedule: cutting lengths of IS 2502, laps of IS 456 cl. 26.2.5.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::basis::Basis;
use crate::codes::{bar_kg, ld};
use crate::design::{Bars, r3};
use crate::model::*;

/// Longest bar a mill sends, m.
const STOCK: f64 = 12.0;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BarLine {
    /// Kind of member: footing, column, beam, slab, stair.
    pub part: String,
    pub member: String,
    pub mark: String,
    pub what: String,
    /// Shape: "straight", "l", "u", "link", "tie", "crank".
    pub shape: String,
    pub dia: f64,
    /// Sides of the shape in the order they are bent, mm.
    pub sides: Vec<f64>,
    /// Cutting length, m.
    pub length: f64,
    pub each: usize,
    pub members: usize,
    pub total: usize,
    pub weight: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SteelTotal {
    pub dia: f64,
    pub length: f64,
    pub weight: f64,
}

struct Book {
    lines: Vec<BarLine>,
}

impl Book {
    #[allow(clippy::too_many_arguments)]
    fn add(&mut self, part: &str, member: &str, what: &str, shape: &str, dia: f64, sides: Vec<f64>, length: f64, each: usize, members: usize) {
        if each == 0 || members == 0 || length <= 0.0 {
            return;
        }
        let length = (length * 200.0).ceil() / 200.0;
        let total = each * members;
        let n = self.lines.iter().filter(|l| l.member == member && l.part == part).count();
        let mark = format!("{member}-{}", char::from(b'a' + (n % 26) as u8));
        self.lines.push(BarLine { part: part.into(), member: member.into(), mark, what: what.into(), shape: shape.into(), dia, sides: sides.iter().map(|s| (s / 5.0).round() * 5.0).collect(), length: r3(length), each, members, total, weight: r3(total as f64 * length * bar_kg(dia)) });
    }
}

/// Length with laps, for bars longer than the mill makes them.
fn lapped(length: f64, lap: f64) -> f64 {
    let n = (length / STOCK).ceil() - 1.0;
    length + n.max(0.0) * lap
}

/// Closed link: outer sides a × b, hooks of 135° (IS 2502, IS 13920 cl. 7.4).
fn link(a: f64, b: f64, dia: f64) -> f64 {
    // two 135° hooks of 10 d (75 mm at least) less three right-angle bends of 2 d
    (2.0 * (a + b) + 2.0 * (10.0 * dia).max(75.0) + 2.0 * 3.0 * dia - 3.0 * 2.0 * dia) / 1000.0
}

fn count(length: f64, spacing: f64) -> usize {
    (length * 1000.0 / spacing).ceil().max(0.0) as usize + 1
}

/// Items with the same key are one mark.
fn group<T>(items: &[T], key: impl Fn(&T) -> String) -> Vec<(&T, usize)> {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut out: Vec<(&T, usize)> = Vec::new();
    for i in items {
        let k = key(i);
        match seen.get(&k) {
            Some(n) => out[*n].1 += 1,
            None => {
                seen.insert(k, out.len());
                out.push((i, 1));
            }
        }
    }
    out
}

pub fn schedule(d: &Design) -> (Vec<BarLine>, Vec<SteelTotal>, Vec<Volume>) {
    let b: &Basis = &d.basis;
    let mut book = Book { lines: vec![] };

    for (f, n) in group(&d.footings, |f| f.mark.clone()) {
        let z = &f.design;
        let cover = b.footing_cover();
        let up = (z.depth - 2.0 * cover).min(200.0);
        let long = |l: f64| (l * 1000.0 - 2.0 * cover, (l * 1000.0 - 2.0 * cover + 2.0 * up - 4.0 * 12.0) / 1000.0);
        let mut mesh = |what: &str, m: &crate::design::Mesh, run: f64, across: f64| {
            let (a, l) = long(run);
            book.add("footing", &f.mark, what, "u", m.dia, vec![up, a, up], lapped(l, ld(b.fck_footing, b.fy, m.dia) / 1000.0), count(across - 2.0 * cover / 1000.0, m.spacing), n);
        };
        mesh("Bottom bars along X", &z.bottom_x, z.lx, z.ly);
        mesh("Bottom bars along Y", &z.bottom_y, z.ly, z.lx);
        if let Some(m) = &z.top_x {
            mesh("Top bars along X", m, z.lx, z.ly);
        }
        if let Some(m) = &z.top_y {
            mesh("Top bars along Y", m, z.ly, z.lx);
        }
    }

    let foot = |c: &ColumnOut| d.footings.get(c.footing).map_or(400.0, |f| f.design.depth);
    for (c, n) in group(&d.columns, |c| format!("{}|{}", c.mark, d.footings.get(c.footing).map_or("", |f| f.mark.as_str()))) {
        for (k, s) in c.storeys.iter().enumerate() {
            let z = &s.design;
            let cage = z.cage;
            let last = k + 1 == c.storeys.len();
            for (dia, bars) in [(cage.corner, 4), (cage.side, cage.count() - 4)] {
                if bars == 0 {
                    continue;
                }
                let lap = ld(b.fck_column, b.fy, dia);
                let mut length = (s.to - s.from) * 1000.0;
                let mut sides = Vec::new();
                if k == 0 {
                    // foot of 300 mm on the footing mesh, and the depth of the footing
                    length += foot(c) - b.footing_cover() + 300.0;
                    sides.push(300.0);
                }
                if last {
                    // bent into the slab or beam
                    let into = (lap - 400.0).max(300.0);
                    length += into;
                    sides.push(length - into - if k == 0 { 300.0 } else { 0.0 });
                    sides.push(into);
                } else {
                    length += lap;
                    sides.push(length - if k == 0 { 300.0 } else { 0.0 });
                }
                let shape = match sides.len() {
                    1 => "straight",
                    2 => "l",
                    _ => "u",
                };
                let what = format!("Main bars, {}", storey_name(d, s.floor));
                book.add("column", &c.mark, &what, shape, dia, sides, length / 1000.0, bars, n);
            }
            let (a, w) = (c.bx - 2.0 * b.column_cover(), c.by - 2.0 * b.column_cover());
            let clear = s.to - s.from;
            let ends = 2.0 * z.ties.length;
            let mut ties = if z.ties.length > 0.0 { 2 * count(z.ties.length.min(clear / 2.0), z.ties.end) + (((clear - ends).max(0.0)) * 1000.0 / z.ties.middle) as usize } else { count(clear, z.ties.middle) };
            // closer ties where the bars lap (IS 456 cl. 26.2.5.1, IS 13920 cl. 7.3.2.1)
            if k > 0 {
                ties += (ld(b.fck_column, b.fy, cage.corner) / 150.0) as usize / 2;
            }
            if k == 0 {
                ties += 3;
            }
            let what = format!("Ties, {}", storey_name(d, s.floor));
            book.add("column", &c.mark, &what, "link", z.ties.dia, vec![a, w, a, w], link(a, w, z.ties.dia), ties, n);
            let hooks = 2.0 * (10.0 * z.ties.dia).max(75.0);
            for (legs, l, name) in [(cage.nx, w, "Y"), (cage.ny, a, "X")] {
                if legs > 2 {
                    book.add("column", &c.mark, &format!("Cross ties along {name}, {}", storey_name(d, s.floor)), "tie", z.ties.dia, vec![l], (l + hooks) / 1000.0, ties * (legs - 2), n);
                }
            }
        }
    }

    // beams line by line: through bars run over all spans
    let mut lines: BTreeMap<(usize, usize), Vec<&BeamOut>> = BTreeMap::new();
    for m in &d.beams {
        lines.entry((m.floor, m.line)).or_default().push(m);
    }
    let cover = b.beam_cover();
    let mut runs: Vec<(String, Vec<&BeamOut>)> = lines.into_values().map(|v| (v.iter().map(|m| m.mark.as_str()).collect::<Vec<_>>().join("+"), v)).collect();
    runs.sort_by(|a, b| a.0.cmp(&b.0));
    for (run, n) in group(&runs, |r| format!("{}|{:.2}", r.0, r.1.iter().map(|m| m.length).sum::<f64>())) {
        let (first, last) = (run.1[0], run.1[run.1.len() - 1]);
        let whole: f64 = run.1.iter().map(|m| m.length).sum::<f64>() * 1000.0;
        let name = if run.1.len() == 1 { first.mark.clone() } else { format!("{} to {}", first.mark, last.mark) };
        let hook = |dia: f64| (ld(b.fck_beam, b.fy, dia) - 200.0).max(12.0 * dia);
        let top = first.design.top;
        let end = hook(top.dia);
        book.add("beam", &name, "Top bars, through", "u", top.dia, vec![end, whole, end], lapped((whole + 2.0 * end - 4.0 * top.dia) / 1000.0, ld(b.fck_beam, b.fy, top.dia) / 1000.0), top.n, n);
        for (i, m) in run.1.iter().enumerate() {
            let z = &m.design;
            let clear = m.clear * 1000.0;
            let cut = |clear: f64| (0.3 * clear / 50.0 - 1e-6).ceil() * 50.0; // whole 50 mm, as on the drawings
            let more = |x: &Option<Bars>| x.filter(|x| x.n > 0);
            if i == 0
                && let Some(x) = more(&z.left)
            {
                let l = cut(clear) + 200.0 + hook(x.dia);
                book.add("beam", &m.mark, "Top bars, left support", "l", x.dia, vec![hook(x.dia), cut(clear) + 200.0], l / 1000.0, x.n, n);
            }
            if let Some(x) = more(&z.right) {
                let next = run.1.get(i + 1);
                let l = match next {
                    Some(q) => cut(clear) + cut(q.clear * 1000.0) + 300.0,
                    None => cut(clear) + 200.0 + hook(x.dia),
                };
                let (shape, sides) = if next.is_some() { ("straight", vec![l]) } else { ("l", vec![l - hook(x.dia), hook(x.dia)]) };
                book.add("beam", &m.mark, "Top bars, right support", shape, x.dia, sides, l / 1000.0, x.n, n);
            }
            // bottom bars of each span go a development length into the supports
            let e = hook(z.bottom.dia).min(400.0);
            book.add("beam", &m.mark, "Bottom bars", "u", z.bottom.dia, vec![e, m.length * 1000.0, e], (m.length * 1000.0 + 2.0 * e - 4.0 * z.bottom.dia) / 1000.0, z.bottom.n, n);
            if let Some(x) = more(&z.middle) {
                book.add("beam", &m.mark, "Bottom bars, middle", "straight", x.dia, vec![0.8 * clear], 0.8 * m.clear, x.n, n);
            }
            if let Some(x) = more(&z.side) {
                book.add("beam", &m.mark, "Side bars", "straight", x.dia, vec![m.length * 1000.0], m.length, x.n, n);
            }
            let l = &z.links;
            let (a, w) = (m.width - 2.0 * cover, m.depth - 2.0 * cover);
            let links = 2 * count(l.length, l.end) + (((m.clear - 2.0 * l.length).max(0.0)) * 1000.0 / l.middle) as usize;
            book.add("beam", &m.mark, "Links", "link", l.dia, vec![a, w, a, w], link(a, w, l.dia), links * (l.legs / 2), n);
        }
    }

    // slabs: bars over a support belong half to each side
    let cover = b.slab_cover();
    let slabs: Vec<&SlabOut> = d.slabs.iter().filter(|s| s.design.is_some()).collect();
    for (s, n) in group(&slabs, |s| s.mark.clone() + &format!("{:.2}x{:.2}", s.design.as_ref().unwrap().lx, s.design.as_ref().unwrap().ly)) {
        let z = s.design.as_ref().unwrap();
        let (ls, ll) = if z.short_x { (z.lx, z.ly) } else { (z.ly, z.lx) };
        let lap = |dia: f64| ld(b.fck_beam, b.fy, dia) / 1000.0;
        let mut bars = |what: &str, m: &crate::design::Mesh, l: f64, across: f64, times: usize| {
            book.add("slab", &s.mark, what, "straight", m.dia, vec![l * 1000.0], lapped(l, lap(m.dia)), count((across - 0.23).max(0.2), m.spacing) * times, n);
        };
        bars("Bottom bars, short way", &z.short_bottom, ls + 0.05, ll, 1);
        bars("Bottom bars, long way", &z.long_bottom, ll + 0.05, ls, 1);
        if let Some(m) = &z.short_top {
            bars("Top bars over the long edges", m, 0.3 * ls + 0.12, ll, 2);
            bars("Holders of the top bars", &z.distribution, ll, 0.3 * ls, 2);
        }
        if let Some(m) = &z.long_top {
            bars("Top bars over the short edges", m, 0.3 * ls + 0.12, ls, 2);
            bars("Holders of the top bars, short edges", &z.distribution, ls, 0.3 * ls, 2);
        }
        if z.corner {
            // three quarters of the midspan steel, both ways, top and bottom (cl. D-1.8)
            bars("Corner bars", &crate::design::Mesh { dia: 8.0, spacing: z.short_bottom.spacing.min(200.0) }, ls / 5.0 + 0.1, ls / 5.0 + 0.23, 4);
        }
    }
    for (g, n) in group(&d.ledges, |l| l.mark.clone()) {
        let z = &g.design;
        let l = (z.reach + z.back) * 1000.0 - cover;
        book.add("slab", &g.mark, "Top bars", "l", z.top.dia, vec![l, z.thickness - 2.0 * cover], (l + z.thickness - 2.0 * cover) / 1000.0, count(z.length - 0.05, z.top.spacing), n);
        book.add("slab", &g.mark, "Bars along the edge", "straight", z.distribution.dia, vec![z.length * 1000.0], z.length, count(z.reach, z.distribution.spacing) * 2, n);
    }
    for s in &d.stairs {
        let name = format!("ST{}", s.storey);
        let slope = (s.riser.powi(2) + s.tread.powi(2)).sqrt() / s.tread;
        // where the soffit turns under the landing the bars of both sides cross:
        // one bar round that corner would push the cover off
        let hold = ld(b.fck_beam, b.fy, s.main.dia) / 1000.0;
        let n = count(s.width - 0.04, s.main.spacing) * s.flights;
        book.add("stair", &name, "Main bars of the flights", "crank", s.main.dia, vec![(s.going * slope + 0.6 * hold) * 1000.0, hold * 1000.0], s.going * slope + 1.6 * hold, n, 1);
        book.add("stair", &name, "Main bars of the landing", "crank", s.main.dia, vec![hold * 1000.0, (s.landing + 0.6 * hold) * 1000.0], s.landing + 1.6 * hold, n, 1);
        book.add("stair", &name, "Cross bars", "straight", s.distribution.dia, vec![s.width * 1000.0 - 40.0], s.width - 0.04, count(s.going * slope + s.landing, s.distribution.spacing) * s.flights, 1);
        book.add("stair", &name, "Top bars at the landings", "crank", s.main.dia, vec![0.25 * s.span * 1000.0, 400.0], 0.25 * s.span + 0.4, count(s.width - 0.04, s.main.spacing * 2.0) * s.flights * 2, 1);
    }

    let mut totals: BTreeMap<u32, SteelTotal> = BTreeMap::new();
    for l in &book.lines {
        let t = totals.entry(l.dia as u32).or_insert(SteelTotal { dia: l.dia, ..Default::default() });
        t.length += l.total as f64 * l.length;
        t.weight += l.weight;
    }
    let steel = |p: &str| book.lines.iter().filter(|l| l.part == p).map(|l| l.weight).sum::<f64>();
    let vol = |part: &str, concrete: f64, formwork: f64, p: &str| Volume { part: part.into(), concrete: r3(concrete), formwork: r3(formwork), steel: r3(steel(p)) };
    let c = &d.columns;
    let beams = d.beams.iter().map(|m| (m.width * m.clear * under(d, m) / 1e6, (2.0 * under(d, m) + m.width) / 1000.0 * m.clear));
    let plates = d.slabs.iter().filter_map(|s| s.design.as_ref().map(|z| (s.area * z.thickness / 1000.0, s.area)));
    let ledges = d.ledges.iter().map(|g| (g.design.reach * g.design.length * g.design.thickness / 1000.0, g.design.reach * g.design.length));
    let sum = |v: Vec<(f64, f64)>| v.iter().fold((0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
    let (bv, bf) = sum(beams.collect());
    let (sv, sf) = sum(plates.chain(ledges).collect());
    let volumes = vec![
        vol("Footings", d.footings.iter().map(|f| f.design.lx * f.design.ly * f.design.depth / 1000.0).sum(), d.footings.iter().map(|f| 2.0 * (f.design.lx + f.design.ly) * f.design.depth / 1000.0).sum(), "footing"),
        vol("Columns", c.iter().flat_map(|c| c.storeys.iter().map(move |s| c.bx * c.by / 1e6 * (s.to - s.from))).sum(), c.iter().flat_map(|c| c.storeys.iter().map(move |s| 2.0 * (c.bx + c.by) / 1000.0 * (s.to - s.from))).sum(), "column"),
        vol("Beams", bv, bf, "beam"),
        vol("Slabs", sv, sf, "slab"),
        vol("Stairs", d.stairs.iter().map(|s| 2.0 * s.width * (s.going * (s.riser.powi(2) + s.tread.powi(2)).sqrt() / s.tread + s.landing) * s.waist / 1000.0 + s.width * s.going * s.riser / 1000.0).sum(), d.stairs.iter().map(|s| 2.2 * s.width * s.span).sum(), "stair"),
    ];
    let mut totals: Vec<SteelTotal> = totals.into_values().collect();
    totals.iter_mut().for_each(|t| {
        t.length = r3(t.length);
        t.weight = r3(t.weight);
    });
    (book.lines, totals, volumes)
}

/// Depth of a beam below the slab, mm.
fn under(d: &Design, m: &BeamOut) -> f64 {
    let mid = geometry::Point::new((m.a[0] + m.b[0]) / 2.0, (m.a[1] + m.b[1]) / 2.0);
    let t = d
        .slabs
        .iter()
        .filter(|s| s.floor == m.floor)
        .filter_map(|s| s.design.as_ref().map(|z| (s, z.thickness)))
        .filter(|(s, _)| {
            let poly: Vec<geometry::Point> = s.polygon.iter().map(|p| geometry::Point::new(p[0], p[1])).collect();
            geometry::primitives::dist_to_polygon_boundary(mid, &poly) < 0.05 || geometry::primitives::point_in_polygon(mid, &poly)
        })
        .map(|x| x.1)
        .fold(f64::INFINITY, f64::min);
    if t.is_finite() { m.depth - t } else { m.depth }
}

pub fn storey_name(d: &Design, floor: usize) -> String {
    match floor {
        0 => "below plinth".into(),
        f => format!("{} to {}", d.floors[f - 1].name.to_lowercase(), d.floors[f].name.to_lowercase()),
    }
}
