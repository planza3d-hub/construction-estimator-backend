//! From plans to a finished design: layout, loads, analysis and design,
//! repeated with stronger members until every check passes.

use std::collections::HashMap;

use geometry::model::{FloorPlan, RoomKind};
use geometry::primitives::{area, dist_to_segment};
use geometry::Point;
use intake::ProjectIntake;
use norms::NormsBook;
use rules::{Resolved, StoreyKind};

use crate::basis::{Basis, Settings};
use crate::codes::{RCC, bearing_increase, ec, zone_factor};
use crate::design::beam::{self, Material, SpanDesign, SpanIn};
use crate::design::column::{self, Cage, ColumnIn, Curve};
use crate::design::footing::{self, Foot, FootIn, Push};
use crate::design::slab::{self, SlabIn};
use crate::design::{Check, r3, stair, used};
use crate::frame::{BeamBar, Case, ColumnBar, Frame, Joint as FrameJoint, SLICES};
use crate::lateral::{self, BEAM_N, Building, Combo, Flat};
use crate::layout::{self, Layout, Options, PanelUse, Stack, bounds, floor_name};
use crate::loads::{self, Mass, Sizes};
use crate::model::*;

pub const VERSION: u32 = 1;

/// Pieces of one line between two columns (or its ends).
struct Span {
    pieces: Vec<usize>,
    a: Point,
    b: Point,
    /// Stack at each end.
    ends: [Option<usize>; 2],
    free: [bool; 2],
    length: f64,
}

struct Shape<'a> {
    b: &'a Basis,
    lay: &'a Layout,
    storeys: Vec<f64>,
    /// Above the ground, per level.
    heights: Vec<f64>,
    /// Level → line → spans.
    spans: Vec<Vec<Vec<Span>>>,
}

fn spans(lay: &Layout) -> Vec<Vec<Vec<Span>>> {
    lay.levels
        .iter()
        .map(|l| {
            (0..l.lines.len())
                .map(|li| {
                    let line = &l.lines[li];
                    let d = line.b.sub(line.a).unit();
                    let mut mine: Vec<usize> = (0..l.pieces.len()).filter(|p| l.pieces[*p].line == li).collect();
                    mine.sort_by(|p, q| l.joints[l.pieces[*p].i].sub(line.a).dot(d).total_cmp(&l.joints[l.pieces[*q].i].sub(line.a).dot(d)));
                    let mut out: Vec<Span> = Vec::new();
                    let mut open: Vec<usize> = Vec::new();
                    for (k, p) in mine.iter().enumerate() {
                        open.push(*p);
                        let end = l.pieces[*p].j;
                        if l.column[end].is_some() || k + 1 == mine.len() {
                            let (i, j) = (l.pieces[open[0]].i, end);
                            let (a, b) = (l.joints[i], l.joints[j]);
                            // held by a column, or by a beam that passes through
                            let free = |n: usize| {
                                let passes = |li: usize| l.pieces.iter().filter(|q| q.line == li && (q.i == n || q.j == n)).count() == 2;
                                l.column[n].is_none() && !(0..l.lines.len()).any(passes)
                            };
                            out.push(Span { pieces: std::mem::take(&mut open), a, b, ends: [l.column[i], l.column[j]], free: [free(i), free(j)], length: a.dist(b) });
                        }
                    }
                    out
                })
                .collect()
        })
        .collect()
}

fn slab_of(u: PanelUse) -> bool {
    matches!(u, PanelUse::Floor | PanelUse::Roof)
}

struct State {
    beams: Vec<Vec<(f64, f64)>>,
    slabs: Vec<Vec<f64>>,
    ledges: Vec<Vec<f64>>,
    columns: Vec<(f64, f64)>,
}

impl Shape<'_> {
    fn n(&self) -> usize {
        self.lay.levels.len()
    }
    /// Length of the column that carries level `k`, m.
    fn below(&self, k: usize) -> f64 {
        // the footing is about half a metre thick
        if k == 0 { (self.b.foundation_depth + self.b.plinth - 0.45).max(0.6) } else { self.storeys[k - 1] }
    }
}

struct Solution {
    /// Dead, live and the six sideways cases.
    cases: [Flat; 8],
    report: lateral::Lateral,
    /// Frame index of the beam pieces per level, and of the column storeys per stack.
    beam_at: Vec<usize>,
    column_at: Vec<Vec<usize>>,
    balance: Balance,
}

fn analyse(s: &Shape, z: &State, plans: &[&FloorPlan], notes: &mut Vec<(bool, String)>) -> Result<Solution, String> {
    let (b, lay, n) = (s.b, s.lay, s.n());
    let mut f = Frame { floors: n, fixed_base: true, ..Default::default() };
    let mut joint_at = Vec::new();
    for l in &lay.levels {
        joint_at.push(f.joints.len());
        let k = joint_at.len() - 1;
        f.joints.extend(l.joints.iter().map(|p| FrameJoint { x: p.x, y: p.y, floor: Some(k) }));
    }
    let foot_at = f.joints.len();
    f.joints.extend(lay.stacks.iter().map(|t| FrameJoint { x: t.at.x, y: t.at.y, floor: None }));

    // cracked stiffness of IS 1893-1:2016 cl. 6.4.3.1; twist mostly lost to cracks
    let e = ec(b.fck_beam) * 1e3;
    let mut beam_at = Vec::new();
    for (k, l) in lay.levels.iter().enumerate() {
        beam_at.push(f.beams.len());
        for p in &l.pieces {
            let (w, d) = z.beams[k][p.line];
            let (w, d) = (w / 1000.0, d / 1000.0);
            let j = w.min(d).powi(3) * w.max(d) * (1.0 / 3.0 - 0.21 * w.min(d) / w.max(d));
            f.beams.push(BeamBar { i: joint_at[k] + p.i, j: joint_at[k] + p.j, ei: 0.35 * e * w * d.powi(3) / 12.0, gj: 0.05 * e / 2.4 * j });
        }
    }
    let e = ec(b.fck_column) * 1e3;
    let mut column_at = Vec::new();
    for (si, t) in lay.stacks.iter().enumerate() {
        let (x, y) = (z.columns[si].0 / 1000.0, z.columns[si].1 / 1000.0);
        let mut at = Vec::new();
        let mut low = foot_at + si;
        for k in 0..=t.top {
            let Some(j) = lay.levels[k].column.iter().position(|c| *c == Some(si)) else { return Err(format!("column {} has no joint on {}", si + 1, floor_name(k))) };
            at.push(f.columns.len());
            f.columns.push(ColumnBar { i: low, j: joint_at[k] + j, height: s.below(k), ea: e * x * y, ei_x: 0.70 * e * y * x.powi(3) / 12.0, ei_y: 0.70 * e * x * y.powi(3) / 12.0, gj: 0.1 * e / 2.4 * x.min(y).powi(3) * x.max(y) * 0.2 });
            low = joint_at[k] + j;
        }
        column_at.push(at);
    }

    let sizes = Sizes { beams: &z.beams, slabs: &z.slabs, ledges: &z.ledges };
    let levels: Vec<loads::LevelLoad> = (0..n)
        .map(|k| loads::level(b, lay, k, plans.get(k).map(|p| (*p, s.storeys[k])), k.checked_sub(1).map(|j| plans[j]), &sizes, k + 1 == n, notes))
        .collect();
    let mut dead = Case { beams: levels.iter().flat_map(|l| l.dead.clone()).collect(), ..Default::default() };
    let live = Case { beams: levels.iter().flat_map(|l| l.live.clone()).collect(), ..Default::default() };
    let mut masses = vec![Mass::default(); n];
    for (k, l) in levels.iter().enumerate() {
        masses[k].join(&l.slab, 1.0);
        // walls and columns: half to the floor they stand on, half to the one above
        masses[k].join(&l.walls, if k + 1 < n { 0.5 } else { 1.0 });
        if k + 1 < n {
            masses[k + 1].join(&l.walls, 0.5);
        }
        // cl. 7.3.1: a quarter of the live load up to 3 kN/m², half above it
        let share = if l.imposed.w > 0.0 && l.live_total / l.panels.iter().zip(&lay.levels[k].panels).filter(|(_, p)| slab_of(p.usage)).map(|(_, p)| area(&p.polygon)).sum::<f64>().max(1.0) > 3.0 { 0.5 } else { 0.25 };
        masses[k].join(&l.imposed, share);
    }
    let mut own = 0.0;
    for (si, t) in lay.stacks.iter().enumerate() {
        for k in 0..=t.top {
            let w = z.columns[si].0 * z.columns[si].1 / 1e6 * RCC * s.below(k);
            own += w;
            let c = &f.columns[column_at[si][k]];
            dead.joints.push((c.j, w));
            masses[k].add(t.at, w / 2.0);
            if k > 0 {
                masses[k - 1].add(t.at, w / 2.0);
            }
        }
    }
    let solved = f.solve()?;
    let (ad, al) = (solved.run(&dead), solved.run(&live));
    let outline: Vec<([f64; 2], [f64; 2])> = lay
        .levels
        .iter()
        .map(|l| {
            let pts: Vec<Point> = if l.panels.is_empty() { l.joints.clone() } else { l.panels.iter().filter(|p| p.usage != PanelUse::Open).flat_map(|p| p.polygon.clone()).chain(l.ledges.iter().flat_map(|g| g.polygon.clone())).collect() };
            let pts = if pts.is_empty() { l.joints.clone() } else { pts };
            let (lo, hi) = bounds(&pts);
            ([lo.x, lo.y], [hi.x, hi.y])
        })
        .collect();
    let fx = lateral::run(b, &solved, &Building { masses: &masses, heights: &s.heights, storeys: &s.storeys, outline: &outline });

    let base: Vec<usize> = column_at.iter().map(|c| c[0]).collect();
    let applied = levels.iter().map(|l| l.dead_total + l.live_total).sum::<f64>() + own;
    let reactions: f64 = base.iter().map(|c| ad.columns[*c].n + al.columns[*c].n).sum();
    let [wx, wy, ea, eb, ec_, ed] = fx.cases;
    let push = fx.report.wind_base[0] + fx.report.wind_base[1];
    let back = base.iter().map(|c| wx.columns[*c][1] + wy.columns[*c][2]).sum::<f64>();
    let balance = Balance { applied: r3(applied), reactions: r3(reactions), sideways: r3(push), sideways_reactions: r3(back), ..Default::default() };
    Ok(Solution { cases: [Flat::of(&ad), Flat::of(&al), wx, wy, ea, eb, ec_, ed], report: fx.report, beam_at, column_at, balance })
}

impl Solution {
    fn beam(&self, i: usize) -> [&[f64; BEAM_N]; 8] {
        std::array::from_fn(|c| &self.cases[c].beams[i])
    }
    fn column(&self, i: usize) -> [&[f64; 7]; 8] {
        std::array::from_fn(|c| &self.cases[c].columns[i])
    }
}

/// Envelope of one span over all combinations.
fn envelope(s: &Shape, z: &State, sol: &Solution, k: usize, li: usize, sp: &Span, combos: &[Combo]) -> SpanIn {
    let l = &s.lay.levels[k];
    let (w, _) = z.beams[k][li];
    let d = sp.b.sub(sp.a).unit();
    let half = |e: usize| {
        sp.ends[e].map_or(0.0, |c| {
            let (x, y) = z.columns[c];
            if d.x.abs() > 0.5 { x / 2000.0 } else { y / 2000.0 }
        })
    };
    // slab beside it: its thickness and the width that works with the beam
    let beside: Vec<f64> = l.panels.iter().enumerate().filter(|(_, p)| slab_of(p.usage) && sp.pieces.iter().any(|q| p.pieces.contains(q))).map(|(j, _)| z.slabs[k][j]).collect();
    let lo = sp.length * 1000.0 * if sp.ends.iter().all(|e| e.is_some()) { 0.7 } else { 1.0 };
    let t = beside.iter().copied().fold(f64::INFINITY, f64::min);
    let (flange, flange_depth) = match beside.len() {
        0 => (w, 0.0),
        1 => (lo / 12.0 + w + 3.0 * t, t),
        _ => (lo / 6.0 + w + 6.0 * t, t),
    };
    let mut out = SpanIn { length: sp.length, half: [half(0), half(1)], free: sp.free, flange, flange_depth, ..Default::default() };
    let mut from = 0.0;
    for p in &sp.pieces {
        let c = sol.beam(sol.beam_at[k] + p);
        let piece = &l.pieces[*p];
        let len = l.joints[piece.i].dist(l.joints[piece.j]);
        for q in 0..=SLICES {
            let (mut sag, mut hog, mut v) = (0.0f64, 0.0f64, 0.0f64);
            for co in combos {
                let m = co.beam(&c, q);
                sag = sag.max(m);
                hog = hog.max(-m);
                v = v.max(co.beam(&c, SLICES + 1 + q).abs());
            }
            out.at.push(from + len * q as f64 / SLICES as f64);
            out.sag.push(sag);
            out.hog.push(hog);
            out.shear.push(v);
        }
        out.twist = combos.iter().map(|co| co.beam(&c, BEAM_N - 1).abs()).fold(out.twist, f64::max);
        from += len;
    }
    // simple-beam shear of 1.2 (DL + LL): take the end moments out again
    let at = |p: usize, q: usize| {
        let c = sol.beam(sol.beam_at[k] + p);
        1.2 * (c[0][q] + c[1][q])
    };
    let (p, q) = (sp.pieces[0], sp.pieces[sp.pieces.len() - 1]);
    let lean = (at(q, SLICES) - at(p, 0)) / sp.length;
    out.gravity = [at(p, SLICES + 1) - lean, at(q, 2 * SLICES + 1) - lean];
    out
}

const DEPTHS: [f64; 13] = [300.0, 350.0, 375.0, 400.0, 450.0, 500.0, 550.0, 600.0, 650.0, 700.0, 750.0, 900.0, 1050.0];

fn deeper(d: f64) -> f64 {
    DEPTHS.into_iter().find(|x| *x > d + 1.0).unwrap_or(d + 150.0)
}

/// Storey heights and names of the floors.
fn floors(i: &ProjectIntake, r: &Resolved) -> (Vec<f64>, Vec<f64>, Vec<String>) {
    let storeys: Vec<f64> = r.storeys.iter().map(|s| s.height).collect();
    let down: f64 = r.storeys.iter().filter(|s| s.kind == StoreyKind::Basement).map(|s| s.height).sum();
    let mut h = vec![i.building.plinth_height - down];
    for s in &storeys {
        h.push(h[h.len() - 1] + s);
    }
    let mut names = vec!["Plinth".to_string()];
    let mut up = 0;
    for (k, s) in r.storeys.iter().enumerate() {
        let last = k + 1 == r.storeys.len();
        names.push(if last {
            "Roof".into()
        } else if s.kind == StoreyKind::Basement {
            if r.storeys[k + 1].kind == StoreyKind::Ground { "Ground floor".into() } else { format!("Basement {}", k + 1) }
        } else {
            up += 1;
            format!("{} floor", ordinal(up))
        });
    }
    (storeys, h, names)
}

fn plans_name(plans: &[&FloorPlan], k: usize) -> String {
    plans.get(k).map(|p| p.name.clone()).unwrap_or_default()
}

fn ordinal(n: usize) -> String {
    match n {
        1 => "First".into(),
        2 => "Second".into(),
        3 => "Third".into(),
        4 => "Fourth".into(),
        5 => "Fifth".into(),
        6 => "Sixth".into(),
        7 => "Seventh".into(),
        8 => "Eighth".into(),
        9 => "Ninth".into(),
        10 => "Tenth".into(),
        n => format!("{n}{}", match (n % 10, n % 100) { (1, x) if x != 11 => "st", (2, x) if x != 12 => "nd", (3, x) if x != 13 => "rd", _ => "th" }),
    }
}

/// Marks: members that are the same share one, numbered in order of appearance.
fn marks(prefix: &str, keys: &[String]) -> Vec<String> {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    keys.iter()
        .map(|k| {
            let n = seen.len() + 1;
            format!("{prefix}{}", *seen.entry(k).or_insert(n))
        })
        .collect()
}

/// Design the structure of a project. `Err` says in plain words why it cannot be done.
pub fn run(intake: &ProjectIntake, plans: &[FloorPlan], settings: &Settings, norms: &NormsBook) -> Result<Design, String> {
    let (r, _) = rules::resolve(intake, plans, norms);
    let r = r.ok_or("Choose the state and city of the project first: the earthquake zone and the wind come from it.")?;
    let expanded: Vec<&FloorPlan> = r.storeys.iter().map(|s| &plans[s.plan_index]).collect();
    if expanded.is_empty() || expanded.iter().any(|p| p.walls.iter().filter(|w| w.length() > 0.3).count() < 3) {
        return Err("Every floor needs a plan with walls. Draw or import the plans first.".into());
    }
    if !r.has_frame && !r.walls_are_rcc {
        return Err(format!("This project uses {}. The structural design covers concrete frames only.", intake::StructuralSystem::label(r.system).to_lowercase()));
    }
    if expanded.len() > 25 {
        return Err("Buildings above 25 storeys need shear walls and a wind tunnel study. This is outside what the app can design.".into());
    }
    let (storeys, heights, names) = floors(intake, &r);
    let height = *heights.last().unwrap_or(&0.0);
    let b = Basis::new(intake, &r, settings, height);

    let given = if settings.columns.is_empty() {
        let mut v: Vec<layout::GivenColumn> = Vec::new();
        for c in plans.iter().flat_map(|p| &p.columns) {
            if v.iter().all(|g| (g.x - c.center.x).hypot(g.y - c.center.y) > 0.35) {
                v.push(layout::GivenColumn { x: c.center.x, y: c.center.y, bx: None, by: None });
            }
        }
        v
    } else {
        settings.columns.clone()
    };
    let stilt = intake.building.stilt_parking;
    let lay = layout::layout(expanded.clone(), Options { max_span: b.max_span, max_slab: 4.6, given: given.clone(), stilt });
    if lay.stacks.len() < 3 {
        return Err("No place for columns was found: no wall runs through all floors. Place the columns by hand.".into());
    }
    let shape = Shape { b: &b, lay: &lay, storeys, heights, spans: spans(&lay) };
    let n = shape.n();
    let who = grid_names(&lay.stacks.iter().map(|t| t.at).collect::<Vec<_>>());
    let mut remarks: Vec<Remark> = lay.clashes.iter().map(|c| Remark { weight: Weight::Look, text: format!("The column at {} needs the place of {} on {}. Move the {} by {:.2} m, or take this column away.", who[c.stack], c.what, plans_name(&expanded, c.storey), c.kind, c.by), about: Some(format!("c{}", c.stack + 1)) }).collect();
    remarks.extend(lay.notes.iter().map(|(look, t)| Remark { weight: if *look { Weight::Look } else { Weight::Note }, text: t.clone(), about: None }));

    for (si, t) in lay.stacks.iter().enumerate() {
        let l = &lay.levels[t.top];
        let joint = l.column.iter().position(|c| *c == Some(si));
        if joint.is_none_or(|j| !l.pieces.iter().any(|p| p.i == j || p.j == j)) {
            remarks.insert(0, Remark { weight: Weight::Stop, text: format!("The column at {} carries nothing: no beam reaches it on {}. Move it onto a wall or in line with other columns, or take it away.", who[si], names[t.top].to_lowercase()), about: Some(format!("c{}", si + 1)) });
        }
    }

    // first sizes
    let mut z = State {
        beams: lay
            .levels
            .iter()
            .enumerate()
            .map(|(k, l)| {
                (0..l.lines.len())
                    .map(|li| {
                        let longest = shape.spans[k][li].iter().map(|s| s.length).fold(0.0, f64::max);
                        let d = longest * 1000.0 / if k == 0 { 15.0 } else { 13.0 };
                        (b.beam_width, DEPTHS.into_iter().find(|x| *x >= d).unwrap_or(750.0))
                    })
                    .collect()
            })
            .collect(),
        slabs: lay.levels.iter().map(|l| vec![b.slab; l.panels.len()]).collect(),
        ledges: lay.levels.iter().map(|l| l.ledges.iter().map(|g| (g.reach * 1000.0 / 9.0 + 25.0).max(b.slab)).map(|t| (t / 25.0).ceil() * 25.0).collect()).collect(),
        columns: lay
            .stacks
            .iter()
            .map(|t| {
                if let Some((x, y)) = t.size {
                    return ((x * 1000.0).round(), (y * 1000.0).round());
                }
                let (s, l) = (b.column_width, if b.ductile { (b.column_width / 0.75 / 25.0).ceil() * 25.0 } else { 300.0f64.max(b.column_width) });
                if t.along_x { (l, s) } else { (s, l) }
            })
            .collect(),
    };

    // sizes the engineer fixed: used as they are, and checked like all others
    let mut own_beams: Vec<Vec<bool>> = lay.levels.iter().map(|l| vec![false; l.lines.len()]).collect();
    let mut own_slabs: Vec<Vec<bool>> = lay.levels.iter().map(|l| vec![false; l.panels.len()]).collect();
    let mut lost = 0;
    for g in &settings.sizes {
        let at = Point::new(g.x, g.y);
        let Some(l) = lay.levels.get(g.floor) else {
            lost += 1;
            continue;
        };
        if let Some(along) = g.along_x {
            let off = |li: usize| {
                let (a, b) = (l.lines[li].a, l.lines[li].b);
                let d = b.sub(a).unit();
                a.add(d.scale(at.sub(a).dot(d).clamp(0.0, a.dist(b)))).dist(at)
            };
            let same = |li: &usize| ((l.lines[*li].b.x - l.lines[*li].a.x).abs() > (l.lines[*li].b.y - l.lines[*li].a.y).abs()) == along;
            match (0..l.lines.len()).filter(same).min_by(|a, b| off(*a).total_cmp(&off(*b))).filter(|li| off(*li) < 0.3) {
                Some(li) => {
                    z.beams[g.floor][li] = (g.width.unwrap_or(b.beam_width), g.depth);
                    own_beams[g.floor][li] = true;
                }
                None => lost += 1,
            }
        } else {
            match l.panels.iter().position(|p| slab_of(p.usage) && geometry::primitives::point_in_polygon(at, &p.polygon)) {
                Some(pi) => {
                    z.slabs[g.floor][pi] = g.depth;
                    own_slabs[g.floor][pi] = true;
                }
                None => lost += 1,
            }
        }
    }
    if lost > 0 {
        remarks.push(Remark { weight: Weight::Look, text: format!("{lost} of the sizes you set belong to beams or slabs that are no longer there. They are left out."), about: None });
    }

    // slabs do not depend on the frame: settle them first
    let mut notes = Vec::new();
    let mut slab_designs: Vec<Vec<Option<slab::SlabDesign>>> = Vec::new();
    let mut ledge_designs: Vec<Vec<slab::LedgeDesign>> = Vec::new();
    for k in 0..n {
        let l = &lay.levels[k];
        let mut designs = vec![None; l.panels.len()];
        let mut ledges = Vec::new();
        for _ in 0..12 {
            let q = loads::level(&b, &lay, k, expanded.get(k).map(|p| (*p, shape.storeys[k])), k.checked_sub(1).map(|j| expanded[j]), &Sizes { beams: &z.beams, slabs: &z.slabs, ledges: &z.ledges }, k + 1 == n, &mut notes);
            let mut again = false;
            for (pi, p) in l.panels.iter().enumerate() {
                if !slab_of(p.usage) {
                    continue;
                }
                let (lo, hi) = bounds(&p.polygon);
                let d = slab::design(&SlabIn { thickness: z.slabs[k][pi], w: hi.x - lo.x, h: hi.y - lo.y, continuous: continuous(l, pi), dead: q.panels[pi].dead, walls: q.panels[pi].walls, live: q.panels[pi].live, fck: b.fck_beam, fy: b.fy, cover: b.slab_cover() });
                if !d.checks.iter().all(Check::ok) && z.slabs[k][pi] < 300.0 && !own_slabs[k][pi] {
                    z.slabs[k][pi] += 25.0;
                    again = true;
                }
                designs[pi] = Some(d);
            }
            ledges.clear();
            for (gi, g) in l.ledges.iter().enumerate() {
                let (dead, live, edge) = q.ledges[gi];
                let shake = if b.zone >= 4 { 2.0 / 3.0 * zone_factor(b.zone) / 2.0 * 2.5 } else { 0.0 };
                let d = slab::ledge(z.ledges[k][gi], g.reach, g.length, dead, live, edge, shake, b.fck_beam, b.fy, b.slab_cover());
                if !d.checks.iter().all(Check::ok) && z.ledges[k][gi] < 400.0 {
                    z.ledges[k][gi] += 25.0;
                    again = true;
                }
                ledges.push(d);
            }
            if !again {
                break;
            }
        }
        slab_designs.push(designs);
        ledge_designs.push(ledges);
    }

    let combos = lateral::combos();
    let service = lateral::service();
    let steel = Material { fck: b.fck_beam, fy: b.fy, cover: b.beam_cover(), ductile: b.ductile };
    let mut curves: HashMap<String, Curve> = HashMap::new();
    let mut rounds = 0;
    let mut result: Option<(Solution, BeamSet, Vec<Vec<column::ColumnDesign>>, Vec<Joint>)> = None;
    let mut stuck: Vec<String> = Vec::new();
    let mut turned = vec![false; lay.stacks.len()];
    while rounds < 48 {
        rounds += 1;
        stuck.clear();
        notes.clear();
        let sol = analyse(&shape, &z, &expanded, &mut notes)?;
        let mut again = false;

        // beams
        let mut beams: BeamSet = Vec::new();
        for k in 0..n {
            let mut level = Vec::new();
            for li in 0..lay.levels[k].lines.len() {
                // columns that grew shorten the beam: 13920 cl. 6.1.3 limits its depth
                let along_x = { let l = &lay.levels[k].lines[li]; (l.b.x - l.a.x).abs() > (l.b.y - l.a.y).abs() };
                let shortest = shape.spans[k][li]
                    .iter()
                    .filter(|s| s.ends.iter().all(|e| e.is_some()))
                    .map(|s| s.length - s.ends.iter().flatten().map(|c| if along_x { z.columns[*c].0 } else { z.columns[*c].1 } / 2000.0).sum::<f64>())
                    .fold(f64::INFINITY, f64::min);
                let cap = if b.ductile { (shortest * 10.0).floor() * 25.0 } else { 750.0 }.clamp(250.0, 750.0);
                let own = own_beams[k][li];
                if z.beams[k][li].1 > cap && !own {
                    let (w, d) = z.beams[k][li];
                    let less = DEPTHS.into_iter().rev().find(|x| *x <= cap).unwrap_or(cap);
                    // keep about the same strength
                    z.beams[k][li] = (((w * (d / less).powi(2) / 50.0).ceil() * 50.0).clamp(w, 450.0), less);
                    again = true;
                }
                let ins: Vec<SpanIn> = shape.spans[k][li].iter().map(|s| envelope(&shape, &z, &sol, k, li, s, &combos)).collect();
                let (w, d) = z.beams[k][li];
                let found = beam::design(&steel, w, d, &ins).filter(|v| v.iter().all(|x| x.checks.iter().all(Check::ok)));
                match found {
                    Some(v) => level.push(Some((ins, v))),
                    None => {
                        let near = |p: Point| lay.stacks.iter().enumerate().min_by(|a, b| a.1.at.dist(p).total_cmp(&b.1.at.dist(p))).map_or("", |(i, _)| who[i].as_str());
                        // deeper first; wider when the depth is spent
                        let next = deeper(d);
                        if own {
                            let line = &lay.levels[k].lines[li];
                            stuck.push(format!("The beam near the columns at {} and {} fails with the size given to it ({w:.0} × {d:.0} mm) on {}. {}", near(line.a), near(line.b), names[k].to_lowercase(), match beam::enough(&steel, w, d, &ins) { Some(e) => format!("About {e:.0} mm deep would do."), None => "Make it wider and deeper, or let the app size it.".into() }));
                        } else if next <= cap {
                            z.beams[k][li].1 = next;
                            again = true;
                        } else if w < 450.0 {
                            z.beams[k][li] = (if w < 300.0 { 300.0 } else { w + 50.0 }, if cap > 600.0 { (d - 100.0).max(300.0) } else { d });
                            again = true;
                        } else {
                            let line = &lay.levels[k].lines[li];
                            stuck.push(format!("The beam between the columns at {} and {} is too heavily loaded for a normal size on {}. {}", near(line.a), near(line.b), names[k].to_lowercase(), if shortest < 2.4 { "Two of its columns stand very close together: take one of them away." } else { "Add a column under it or shorten its span." }));
                        }
                        let mut v = beam::design(&steel, w, d, &ins).or_else(|| own.then(|| beam::too_small(&steel, w, d, &ins)));
                        if own {
                            // and by how much it is too small
                            let need = beam::enough(&steel, w, d, &ins).unwrap_or(1200.0);
                            v.iter_mut().flatten().for_each(|s| s.checks.push(Check::least("Depth that passes every check", "IS 456, IS 13920", d, need, "mm")));
                        }
                        level.push(v.map(|v| (ins, v)));
                    }
                }
            }
            beams.push(level);
        }

        // columns
        let lines = |k: usize, si: usize, x: bool| -> [f64; 2] {
            // sum of beam strengths at the joint for both ways of swaying
            let mut sum = [0.0; 2];
            for (li, line) in shape.spans[k].iter().enumerate() {
                for (sp, span) in line.iter().enumerate() {
                    if (span.b.sub(span.a).unit().x.abs() > 0.5) != x {
                        continue;
                    }
                    let Some(Some((_, v))) = beams[k].get(li) else { continue };
                    for e in 0..2 {
                        if span.ends[e] == Some(si) {
                            let [hog, sag] = v[sp].strength[e];
                            sum[e] += hog;
                            sum[1 - e] += sag;
                        }
                    }
                }
            }
            sum
        };
        let mut columns = Vec::new();
        let mut joints = Vec::new();
        for (si, t) in lay.stacks.iter().enumerate() {
            let (bx, by) = z.columns[si];
            let mut parts = Vec::new();
            for k in 0..=t.top {
                parts.push(column_in(&shape, &z, &sol, &combos, si, t, k, &lines));
            }
            let mut ok = true;
            let mut designs: Vec<column::ColumnDesign> = Vec::new();
            // the same bars run through three storeys at a time
            for group in parts.chunks(3) {
                let mut chosen: Option<(Cage, String)> = None;
                // more than about 2.5 % is hard to place: grow the column first
                let mut all = column::cages(bx, by, b.column_cover(), b.ductile);
                if t.size.is_none() && bx.max(by) < 900.0 {
                    all.retain(|c| c.steel() <= 0.026 * bx * by);
                }
                let name = |c: &Cage| format!("{bx}x{by}:{}x{}:{}:{}", c.nx, c.ny, c.corner, c.side);
                let mut passes = |c: &Cage| {
                    let k = curves.entry(name(c)).or_insert_with(|| Curve::new(&column::section(&group[0], c, b.fck_column, b.fy, b.column_cover())));
                    group.iter().all(|p| column::use_of(p, k).0 <= 1.0)
                };
                // the heaviest cages first: when they fail the size is too small.
                // Then halve the list down to the lightest that passes.
                if let Some(mut hi) = (0..all.len()).rev().take(3).find(|i| passes(&all[*i])) {
                    let mut lo = 0;
                    while lo < hi {
                        let m = (lo + hi) / 2;
                        if passes(&all[m]) { hi = m } else { lo = m + 1 }
                    }
                    // strength does not follow the steel exactly: look a little lower too
                    let best = (hi.saturating_sub(3)..hi).find(|i| passes(&all[*i])).unwrap_or(hi);
                    chosen = Some((all[best], name(&all[best])));
                }
                let fallback = all.last().copied();
                if chosen.is_none() {
                    ok = false;
                    if let Some(c) = fallback {
                        let key = format!("{bx}x{by}:{}x{}:{}:{}", c.nx, c.ny, c.corner, c.side);
                        curves.entry(key.clone()).or_insert_with(|| Curve::new(&column::section(&group[0], &c, b.fck_column, b.fy, b.column_cover())));
                        chosen = Some((c, key));
                    }
                }
                let Some((c, key)) = chosen else { continue };
                for p in group {
                    match column::finish(p, c, &curves[&key], b.fck_column, b.fy, b.column_cover(), b.ductile) {
                        Some(d) => {
                            ok &= d.checks.iter().all(Check::ok);
                            designs.push(d);
                        }
                        None => ok = false,
                    }
                }
            }
            // joints of a ductile frame
            if b.ductile {
                for k in 1..=t.top {
                    let j = joint(&shape, &z, &beams, si, k, &lines);
                    ok &= j.checks.iter().all(Check::ok);
                    joints.push(j);
                }
            }
            if !ok {
                // economical columns stay below about 2.5 % steel: grow the size
                // in the direction that is short of strength
                let need = |x: bool| {
                    let (h, w, d) = if x { (bx, by, 0) } else { (by, bx, 1) };
                    parts.iter().map(|p| p.acts.iter().map(|a| a[1 + d].abs()).fold(p.strong[d], f64::max)).fold(0.0, f64::max) / (w * h * h)
                };
                let axial = parts.iter().flat_map(|p| p.acts.iter().map(|a| a[0])).fold(0.0, f64::max);
                let step = if designs.iter().flat_map(|d| &d.checks).any(|c| !c.detail && c.ratio > 1.5) || axial * 1e3 > 0.45 * b.fck_column * bx * by { 150.0 } else { 75.0 };
                let (long, short) = (bx.max(by), bx.min(by));
                let most = if b.ductile { short / 0.45 } else { 3.0 * short };
                let weak_x = need(true) > need(false);
                let long_x = bx > by;
                // walls both ways: the long side can follow either of them
                let both = [true, false].iter().all(|x| shape.spans.get(1).is_some_and(|l| l.iter().flatten().any(|s| s.ends.contains(&Some(si)) && (s.b.sub(s.a).unit().x.abs() > 0.5) == *x)));
                let (nx, ny) = if weak_x == long_x || long - short < 1.0 {
                    if long + step <= most { if weak_x { (bx + step, by) } else { (bx, by + step) } } else if weak_x { (bx, by + step) } else { (bx + step, by) }
                } else if both && !turned[si] {
                    turned[si] = true;
                    (by, bx)
                } else if weak_x {
                    (bx + step, by)
                } else {
                    (bx, by + step)
                };
                let l = nx.max(ny);
                if t.size.is_some() {
                    stuck.push(format!("The column at {} fails with the size given to it ({bx:.0} × {by:.0} mm). Make it larger, or let the app size it.", who[si]));
                } else if l <= 1200.0 {
                    z.columns[si] = (nx, ny);
                    again = true;
                } else {
                    stuck.push(format!("The column at {} needs more than 1200 mm. The building needs shear walls or more columns.", who[si]));
                }
            }
            columns.push(designs);
        }
        // the whole frame too soft: larger columns
        if !again && sol.report.floors.iter().any(|f| f.drift_x > 0.004 || f.drift_y > 0.004) {
            let x = sol.report.floors.iter().any(|f| f.drift_x > 0.004);
            let mut grown = false;
            // beams along the sway first: they give the most for their concrete
            for k in 1..n {
                for li in 0..lay.levels[k].lines.len() {
                    let line = &lay.levels[k].lines[li];
                    if ((line.b.x - line.a.x).abs() > (line.b.y - line.a.y).abs()) != x || shape.spans[k][li].iter().all(|s| s.ends.iter().any(|e| e.is_none())) {
                        continue;
                    }
                    let clear = shape.spans[k][li]
                        .iter()
                        .filter(|s| s.ends.iter().all(|e| e.is_some()))
                        .map(|s| s.length - s.ends.iter().flatten().map(|c| if x { z.columns[*c].0 } else { z.columns[*c].1 } / 2000.0).sum::<f64>())
                        .fold(f64::INFINITY, f64::min);
                    let next = deeper(z.beams[k][li].1);
                    if !own_beams[k][li] && next <= 600.0 && (!b.ductile || next <= clear * 250.0) {
                        z.beams[k][li].1 = next;
                        grown = true;
                    }
                }
            }
            let grown_beams = grown;
            for (si, t) in lay.stacks.iter().enumerate() {
                let (bx, by) = z.columns[si];
                if !grown_beams && t.size.is_none() && bx.max(by) < 900.0 {
                    z.columns[si] = if x { (bx + 75.0, by) } else { (bx, by + 75.0) };
                    grown = true;
                }
            }
            if grown {
                again = true;
            } else {
                stuck.push("The building sways more than IS 1893 allows. Add shear walls or more columns.".into());
            }
        }
        result = Some((sol, beams, columns, joints));
        if !again {
            break;
        }
    }
    let (sol, beams, columns, joints) = result.ok_or("The design did not start.")?;
    notes.dedup();
    remarks.extend(notes.iter().map(|(look, t)| Remark { weight: if *look { Weight::Look } else { Weight::Note }, text: t.clone(), about: None }));
    let mut seen: Vec<(String, String, usize)> = Vec::new();
    for t in stuck {
        // the same beam on many floors is one message
        let key = t.split(" on ").next().unwrap_or("").to_string();
        match seen.iter_mut().find(|s| s.0 == key) {
            Some(s) => s.2 += usize::from(s.1 != t),
            None => seen.push((key, t, 0)),
        }
    }
    remarks.extend(seen.into_iter().map(|(_, t, more)| Remark { weight: Weight::Stop, text: if more > 0 { t.replacen(". ", &format!(" and {more} more floors. "), 1) } else { t }, about: None }));

    let stopped = remarks.iter().any(|r| r.weight == Weight::Stop);
    let mut out = assemble(&shape, &z, sol, beams, columns, joints, slab_designs, ledge_designs, &service, &combos, &names, rounds);
    if stopped {
        out.ok = false;
        out.remarks.retain(|r| r.weight != Weight::Stop);
    }
    out.remarks.splice(0..0, remarks);
    if !stopped {
        explain(&mut out);
    }
    advise(&mut out, intake, &r, &expanded, stilt, !given.is_empty());
    Ok(out)
}

type BeamSet = Vec<Vec<Option<(Vec<SpanIn>, Vec<SpanDesign>)>>>;

/// Edges of a panel over which the slab goes on: bottom, right, top, left.
fn continuous(l: &layout::Level, pi: usize) -> [bool; 4] {
    let p = &l.panels[pi];
    let (lo, hi) = bounds(&p.polygon);
    let mut got = [0.0; 4];
    for e in &p.pieces {
        let q = &l.pieces[*e];
        let (a, b) = (l.joints[q.i], l.joints[q.j]);
        let m = a.add(b).scale(0.5);
        let next = l.panels.iter().enumerate().any(|(j, o)| j != pi && slab_of(o.usage) && o.pieces.contains(e)) || l.ledges.iter().any(|g| g.pieces.contains(e));
        if !next {
            continue;
        }
        let d = [m.y - lo.y, hi.x - m.x, hi.y - m.y, m.x - lo.x];
        let side = (0..4).min_by(|a, b| d[*a].total_cmp(&d[*b])).unwrap_or(0);
        got[side] += a.dist(b);
    }
    let len = [hi.x - lo.x, hi.y - lo.y, hi.x - lo.x, hi.y - lo.y];
    std::array::from_fn(|i| got[i] >= 0.6 * len[i])
}

#[allow(clippy::too_many_arguments)]
fn column_in(s: &Shape, z: &State, sol: &Solution, combos: &[Combo], si: usize, t: &Stack, k: usize, lines: &dyn Fn(usize, usize, bool) -> [f64; 2]) -> ColumnIn {
    let b = s.b;
    let (bx, by) = z.columns[si];
    let l = &s.lay.levels[k];
    let h = s.below(k);
    // deepest beam at the top
    let joint = l.column.iter().position(|c| *c == Some(si));
    let depth = l.pieces.iter().filter(|p| Some(p.i) == joint || Some(p.j) == joint).map(|p| z.beams[k][p.line].1).fold(0.0, f64::max) / 1000.0;
    let clear = (h - depth).max(0.3);
    let c = sol.column(sol.column_at[si][k]);
    let face = (h - depth) / h;
    let mut out = ColumnIn { bx, by, clear, least: f64::INFINITY, ..Default::default() };
    for co in combos {
        let f = co.column(&c);
        out.acts.push([f[0], f[3], f[5]]);
        // the top moment counts at the underside of the beam
        let top = |i: usize| f[i] + (f[i + 1] - f[i]) * face;
        out.acts.push([f[0], top(3), top(5)]);
        out.shear = [out.shear[0].max(f[1].abs()), out.shear[1].max(f[2].abs())];
        if co.seismic {
            out.least = out.least.min(f[0]);
        }
    }
    // effective length from the stiffness that meets at both joints
    let ratio = |lv: Option<usize>, x: bool| -> f64 {
        let Some(lv) = lv else { return 0.0 };
        let i = |w: f64, d: f64| w * d.powi(3) / 12e12;
        let own = |kk: usize| if kk <= t.top { (if x { i(by, bx) } else { i(bx, by) }) / s.below(kk) } else { 0.0 };
        let kc = own(lv) + own(lv + 1);
        let mut kb = 0.0;
        for (li, line) in s.spans[lv].iter().enumerate() {
            for sp in line {
                if (sp.b.sub(sp.a).unit().x.abs() > 0.5) == x && sp.ends.contains(&Some(si)) {
                    let (w, d) = z.beams[lv][li];
                    kb += i(w, d) / sp.length;
                }
            }
        }
        if kc + kb > 0.0 { kc / (kc + kb) } else { 1.0 }
    };
    let f = &sol.report.floors[k];
    for (d, q) in [f.q_x, f.q_y].into_iter().enumerate() {
        let factor = column::length_factor(ratio(Some(k), d == 0), ratio(k.checked_sub(1), d == 0), q > 0.04);
        out.le[d] = factor.min(2.5) * clear;
    }
    if b.ductile && k > 0 {
        for (d, x) in [true, false].into_iter().enumerate() {
            let m = lines(k, si, x);
            let top = m[0].max(m[1]);
            // cl. 7.5: hinges in the beams at the top
            out.hinge[d] = 1.4 * top / h;
            // cl. 7.2.1: shared by the column above and below; not at the roof of
            // buildings above four storeys
            let roof = k == t.top;
            if !(roof && s.storeys.len() > 4) {
                out.strong[d] = 1.4 * top * if roof { 1.0 } else { 0.5 };
            }
            if k > 1 {
                let low = lines(k - 1, si, x);
                out.strong[d] = out.strong[d].max(1.4 * low[0].max(low[1]) * 0.5);
            }
        }
    }
    if !out.least.is_finite() {
        out.least = 0.0;
    }
    out
}

/// IS 13920:2016 cl. 9 – shear in the joint between beams and column.
fn joint(s: &Shape, z: &State, beams: &BeamSet, si: usize, k: usize, lines: &dyn Fn(usize, usize, bool) -> [f64; 2]) -> Joint {
    let b = s.b;
    let (bx, by) = z.columns[si];
    let mut checks = Vec::new();
    // faces with a beam at least three quarters as wide as the column
    let mut faces = 0;
    let mut wide = [0.0f64; 2];
    let mut steel = [[0.0f64; 2]; 2];
    let mut bar = [0.0f64; 2];
    for (li, line) in s.spans[k].iter().enumerate() {
        for (sp, span) in line.iter().enumerate() {
            let x = span.b.sub(span.a).unit().x.abs() > 0.5;
            let Some(Some((_, v))) = beams[k].get(li) else { continue };
            for e in 0..2 {
                if span.ends[e] != Some(si) {
                    continue;
                }
                let w = z.beams[k][li].0;
                let d = usize::from(!x);
                wide[d] = wide[d].max(w);
                if w >= 0.75 * if x { by } else { bx } {
                    faces += 1;
                }
                let q = &v[sp];
                let top = q.top.area() + if e == 0 { q.left } else { q.right }.map_or(0.0, |b| b.area());
                steel[d][e] += top;
                steel[d][1 - e] += q.bottom.area();
                bar[d] = bar[d].max(q.top.dia).max(q.bottom.dia);
            }
        }
    }
    let factor = match faces {
        4.. => 1.5,
        3 => 1.2,
        _ => 1.0,
    };
    let above = k < s.lay.stacks[si].top;
    let hst = if above { (s.below(k) + s.below(k + 1)) / 2.0 } else { s.below(k) };
    for (d, name) in ["X", "Y"].into_iter().enumerate() {
        if wide[d] == 0.0 {
            continue;
        }
        let (h, w) = if d == 0 { (bx, by) } else { (by, bx) };
        let m = lines(k, si, d == 0);
        let vcol = 1.4 * m[0].max(m[1]) / hst;
        let v = 1.25 * b.fy * steel[d][0].max(steel[d][1]) / 1e3 - vcol;
        let bj = w.min(wide[d] + 0.5 * h);
        checks.push(Check::most(&format!("Shear in the joint along {name}"), "IS 13920 cl. 9.1", v.max(0.0) * 1e3 / (bj * h), factor * b.fck_column.sqrt(), "N/mm²"));
        checks.push(Check::least(&format!("Column depth for the beam bars along {name}"), "IS 13920 cl. 7.1.1 a", h, 15.0 * bar[d], "mm"));
    }
    let u = used(&checks);
    Joint { column: String::new(), floor: k, checks, used: u }.tag(si)
}

impl Joint {
    fn tag(mut self, si: usize) -> Joint {
        self.column = format!("c{}", si + 1);
        self
    }
}

fn pt(p: Point) -> P {
    [r3(p.x), r3(p.y)]
}

#[allow(clippy::too_many_arguments)]
fn assemble(s: &Shape, z: &State, sol: Solution, beams: BeamSet, columns: Vec<Vec<column::ColumnDesign>>, joints: Vec<Joint>, slabs: Vec<Vec<Option<slab::SlabDesign>>>, ledges: Vec<Vec<slab::LedgeDesign>>, service: &[Combo], combos: &[Combo], names: &[String], rounds: usize) -> Design {
    let (b, lay, n) = (s.b, s.lay, s.n());
    let fine = |c: &[Check]| c.iter().all(Check::ok);

    // --- foundations
    let base: Vec<usize> = sol.column_at.iter().map(|c| c[0]).collect();
    let feet: Vec<Foot> = lay.stacks.iter().enumerate().map(|(i, t)| Foot { x: t.at.x, y: t.at.y, bx: z.columns[i].0 / 1000.0, by: z.columns[i].1 / 1000.0, bar: columns[i].first().map_or(16.0, |c| c.cage.corner) }).collect();
    let push = |c: &Combo, who: &[usize]| Push {
        acts: who
            .iter()
            .map(|i| {
                let f = c.column(&sol.column(base[*i]));
                // the shear at the top of the pad turns it too
                [f[0], f[3].abs().max(0.0) * f[3].signum() - f[1] * 0.45, f[5] - f[2] * 0.45]
            })
            .collect(),
        seismic: c.seismic,
        sideways: c.k[2..].iter().any(|v| *v != 0.0),
    };
    let pad = |who: &[usize]| {
        let on: Vec<Foot> = who.iter().map(|i| feet[*i]).collect();
        let sv: Vec<Push> = service.iter().map(|c| push(c, who)).collect();
        let fa: Vec<Push> = combos.iter().map(|c| push(c, who)).collect();
        footing::design(&FootIn { columns: &on, service: &sv, factored: &fa, sbc: b.sbc, more: bearing_increase(b.soil), fck: b.fck_footing, fck_column: b.fck_column, fy: b.fy, cover: b.footing_cover(), smallest: 1.0 })
    };
    let mut groups: Vec<Vec<usize>> = if b.raft { vec![(0..feet.len()).collect()] } else { (0..feet.len()).map(|i| vec![i]).collect() };
    let mut pads: Vec<footing::FootingDesign> = groups.iter().map(|g| pad(g)).collect();
    let every = feet.len();
    let mut raft = b.raft;
    // pads that touch become one
    loop {
        let mut joined = false;
        let mut i = 0;
        while i < pads.len() {
            let mut j = i + 1;
            while j < pads.len() {
                let (p, q) = (&pads[i], &pads[j]);
                let gap = 0.10;
                if p.x < q.x + q.lx + gap && q.x < p.x + p.lx + gap && p.y < q.y + q.ly + gap && q.y < p.y + p.ly + gap {
                    let more = groups.remove(j);
                    let gone = pads.remove(j);
                    groups[i].extend(more);
                    // the space around both for now; designed when all have met
                    let p = &mut pads[i];
                    let (x, y) = ((p.x + p.lx).max(gone.x + gone.lx), (p.y + p.ly).max(gone.y + gone.ly));
                    (p.x, p.y) = (p.x.min(gone.x), p.y.min(gone.y));
                    (p.lx, p.ly) = (x - p.x, y - p.y);
                    p.depth = 0.0;
                    joined = true;
                    j = i + 1;
                } else {
                    j += 1;
                }
            }
            i += 1;
        }
        if !joined {
            break;
        }
        if b.raft_may && every > 4 && groups.iter().any(|g| g.len() > 4) {
            raft = true;
            break;
        }
        for (g, p) in groups.iter_mut().zip(&mut pads) {
            if p.depth == 0.0 {
                g.sort_unstable();
                *p = pad(g);
            }
        }
    }
    let mut covered: f64 = pads.iter().map(|p| p.lx * p.ly).sum();
    let site = {
        let (lo, hi) = lay.levels[0].joints.iter().fold((lay.levels[0].joints[0], lay.levels[0].joints[0]), |(l, h), c| (Point::new(l.x.min(c.x), l.y.min(c.y)), Point::new(h.x.max(c.x), h.y.max(c.y))));
        ((hi.x - lo.x) * (hi.y - lo.y)).max(1.0)
    };
    if !b.raft && (raft || (b.raft_may && every > 4 && covered / site > 0.6)) {
        // pads would touch nearly everywhere: one raft is cheaper and settles evenly
        raft = true;
        groups = vec![(0..feet.len()).collect()];
        pads = vec![pad(&groups[0])];
        covered = 0.0;
    }
    let keys: Vec<String> = pads.iter().map(|p| format!("{}{}{}{:?}{:?}{:?}{:?}", p.lx, p.ly, p.depth, p.bottom_x, p.bottom_y, p.top_x, p.top_y)).collect();
    let marks_f = marks("F", &keys);
    let footings: Vec<FootingOut> = pads
        .into_iter()
        .zip(&groups)
        .enumerate()
        .map(|(i, (design, g))| FootingOut { id: format!("f{}", i + 1), mark: marks_f[i].clone(), kind: if raft || g.len() > 4 { "raft" } else if g.len() > 1 { "combined" } else { "isolated" }.into(), columns: g.iter().map(|c| format!("c{}", c + 1)).collect(), used: used(&design.checks), ok: fine(&design.checks), design })
        .collect();

    // --- columns
    let keys: Vec<String> = lay.stacks.iter().enumerate().map(|(i, t)| format!("{:?}{}{:?}", z.columns[i], t.top, columns[i].iter().map(|c| (c.cage, c.ties.end, c.ties.middle)).collect::<Vec<_>>())).collect();
    let marks_c = marks("C", &keys);
    let who = grid_names(&lay.stacks.iter().map(|t| t.at).collect::<Vec<_>>());
    let columns: Vec<ColumnOut> = lay
        .stacks
        .iter()
        .zip(columns)
        .enumerate()
        .map(|(i, (t, designs))| {
            let whole = designs.len() == t.top + 1;
            let storeys: Vec<ColumnStorey> = designs
                .into_iter()
                .enumerate()
                .map(|(k, design)| ColumnStorey { floor: k, from: r3(s.heights[k] - s.below(k)), to: r3(s.heights[k]), used: used(&design.checks), design })
                .collect();
            ColumnOut {
                id: format!("c{}", i + 1),
                name: who[i].clone(),
                mark: marks_c[i].clone(),
                at: pt(t.at),
                bx: z.columns[i].0,
                by: z.columns[i].1,
                top: t.top,
                footing: groups.iter().position(|g| g.contains(&i)).unwrap_or(0),
                used: storeys.iter().map(|s| s.used).fold(0.0, f64::max),
                ok: whole && storeys.iter().all(|s| fine(&s.design.checks)),
                storeys,
            }
        })
        .collect();

    // --- beams
    let mut outs: Vec<BeamOut> = Vec::new();
    let mut keys: Vec<Vec<String>> = vec![vec![]; n];
    let mut at: Vec<(usize, usize)> = Vec::new();
    let mut missing = Vec::new();
    for (k, level) in beams.into_iter().enumerate() {
        for (li, found) in level.into_iter().enumerate() {
            let (w, d) = z.beams[k][li];
            let Some((ins, designs)) = found else {
                missing.push(format!("A beam on {} could not be designed.", names[k]));
                continue;
            };
            for (si, ((span, i), design)) in s.spans[k][li].iter().zip(ins).zip(designs).enumerate() {
                let end = |e: usize| match (span.ends[e], span.free[e]) {
                    (Some(c), _) => format!("c{}", c + 1),
                    (None, true) => "free".into(),
                    _ => "beam".into(),
                };
                let clear = span.length - i.half[0] - i.half[1];
                at.push((k, keys[k].len()));
                keys[k].push(format!("{w}{d}{:.1}{design:?}", span.length).split("strength").next().unwrap_or("").to_string());
                outs.push(BeamOut {
                    id: format!("b{k}-{li}-{si}"),
                    mark: String::new(),
                    floor: k,
                    line: li,
                    span: si,
                    a: pt(span.a),
                    b: pt(span.b),
                    width: w,
                    depth: d,
                    length: r3(span.length),
                    clear: r3(clear),
                    ends: [end(0), end(1)],
                    curve: (0..i.at.len()).map(|q| [r3(i.at[q]), r3(i.sag[q]), r3(i.hog[q]), r3(i.shear[q])]).collect(),
                    used: used(&design.checks),
                    ok: fine(&design.checks),
                    design,
                });
            }
        }
    }
    for k in 0..n {
        // numbered from the top left of the drawing
        let mut order: Vec<usize> = (0..outs.len()).filter(|i| at[*i].0 == k).collect();
        order.sort_by(|p, q| {
            let c = |i: usize| (outs[i].a[1] + outs[i].b[1], outs[i].a[0] + outs[i].b[0]);
            c(*q).0.total_cmp(&c(*p).0).then(c(*p).1.total_cmp(&c(*q).1))
        });
        let prefix = match k {
            0 => "PB".to_string(),
            k if k + 1 == n => "RB".to_string(),
            k => format!("{k}B"),
        };
        let m = marks(&prefix, &order.iter().map(|i| keys[k][at[*i].1].clone()).collect::<Vec<_>>());
        for (i, m) in order.into_iter().zip(m) {
            outs[i].mark = m;
        }
    }

    // --- slabs
    let mut slab_outs = Vec::new();
    let mut ledge_outs = Vec::new();
    for (k, (designs, hang)) in slabs.into_iter().zip(ledges).enumerate() {
        for (pi, design) in designs.into_iter().enumerate() {
            let p = &lay.levels[k].panels[pi];
            let (lo, hi) = bounds(&p.polygon);
            let a = area(&p.polygon);
            let checks = design.as_ref().map(|d| d.checks.clone()).unwrap_or_default();
            slab_outs.push(SlabOut {
                id: format!("s{k}-{pi}"),
                mark: String::new(),
                floor: k,
                polygon: p.polygon.iter().map(|q| pt(*q)).collect(),
                usage: p.usage,
                area: r3(a),
                rooms: p.rooms.iter().filter(|r| r.1 > 0.08).map(|r| r.0.label().to_string()).collect(),
                irregular: design.is_some() && a < 0.93 * (hi.x - lo.x) * (hi.y - lo.y),
                used: used(&checks),
                ok: fine(&checks),
                design,
            });
        }
        for (gi, design) in hang.into_iter().enumerate() {
            let g = &lay.levels[k].ledges[gi];
            let (lo, hi) = bounds(&g.polygon);
            let mid = Point::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0);
            let root = g.pieces.first().map(|p| &lay.levels[k].pieces[*p]).map_or(mid, |p| {
                let (a, b) = (lay.levels[k].joints[p.i], lay.levels[k].joints[p.j]);
                let (t, _) = geometry::primitives::project(mid, a, b);
                a.add(b.sub(a).unit().scale(t))
            });
            ledge_outs.push(LedgeOut { id: format!("l{k}-{gi}"), mark: String::new(), floor: k, polygon: g.polygon.iter().map(|q| pt(*q)).collect(), out: pt(mid.sub(root).unit()), used: used(&design.checks), ok: fine(&design.checks), design });
        }
    }
    let slab_key = |d: &slab::SlabDesign| format!("{}{:?}{:?}{:?}{:?}{}", d.thickness, d.short_bottom, d.short_top, d.long_bottom, d.long_top, d.two_way);
    let who: Vec<usize> = (0..slab_outs.len()).filter(|i| slab_outs[*i].design.is_some()).collect();
    let m = marks("S", &who.iter().map(|i| slab_key(slab_outs[*i].design.as_ref().unwrap())).collect::<Vec<_>>());
    for (i, m) in who.into_iter().zip(m) {
        slab_outs[i].mark = m;
    }
    let m = marks("CS", &ledge_outs.iter().map(|l| format!("{}{:.1}{:?}{:.1}", l.design.thickness, l.design.reach, l.design.top, l.design.length)).collect::<Vec<_>>());
    for (l, m) in ledge_outs.iter_mut().zip(m) {
        l.mark = m;
    }

    // --- stairs: one for each storey with a well above it
    let mut stairs = Vec::new();
    for k in 1..n {
        for p in lay.levels[k].panels.iter().filter(|p| p.usage == PanelUse::Stair) {
            let (lo, hi) = bounds(&p.polygon);
            stairs.push(stair::design(k, (lo.x, lo.y, hi.x - lo.x, hi.y - lo.y), s.storeys[k - 1], b.live[&RoomKind::Staircase], 1.2, b.fck_beam, b.fy, b.slab_cover(), true));
        }
    }

    let mut remarks: Vec<Remark> = missing.into_iter().map(|t| Remark { weight: Weight::Stop, text: t, about: None }).collect();
    if raft && !b.raft {
        remarks.push(Remark { weight: Weight::Look, text: "Separate footings would touch each other or cover more than 60 % of the building, so the foundation is one raft. Set the foundation by hand if you want footings.".into(), about: Some("f1".into()) });
    }
    if !raft {
        let share = covered / site;
        if share > 0.6 {
            remarks.push(Remark { weight: Weight::Look, text: format!("Footings cover {:.0} % of the building. Above about 60 % a raft is usually cheaper and safer.", share * 100.0), about: None });
        }
    }
    let floors = (0..n).map(|k| Floor { index: k, name: names[k].clone(), level: r3(s.heights[k]), height: s.storeys.get(k).copied().unwrap_or(0.0) }).collect();
    let mut balance = sol.balance;
    balance.rounds = rounds;
    balance.combinations = combos.len();
    let mut d = Design { version: VERSION, basis: b.clone(), floors, columns, beams: outs, slabs: slab_outs, ledges: ledge_outs, footings, stairs, joints, lateral: sol.report, balance, bars: vec![], steel: vec![], volumes: vec![], remarks, ok: false };
    let all = checks_of(&d);
    d.balance.checks = all.0;
    d.balance.members = all.1;
    d.ok = all.2 && !d.remarks.iter().any(|r| r.weight == Weight::Stop) && d.lateral.floors.iter().all(|f| f.drift_x <= 0.004 && f.drift_y <= 0.004);
    (d.bars, d.steel, d.volumes) = crate::bbs::schedule(&d);
    d
}

/// Number of checks, number of members, all passed.
fn checks_of(d: &Design) -> (usize, usize, bool) {
    let mut n = (0, 0, true);
    let mut add = |c: &[Check], ok: bool| {
        n.0 += c.len();
        n.1 += 1;
        n.2 &= ok;
    };
    d.beams.iter().for_each(|b| add(&b.design.checks, b.ok));
    d.columns.iter().for_each(|c| c.storeys.iter().for_each(|s| add(&s.design.checks, c.ok)));
    d.slabs.iter().filter_map(|s| s.design.as_ref().map(|x| (x, s.ok))).for_each(|(x, ok)| add(&x.checks, ok));
    d.ledges.iter().for_each(|l| add(&l.design.checks, l.ok));
    d.footings.iter().for_each(|f| add(&f.design.checks, f.ok));
    d.stairs.iter().for_each(|s| add(&s.checks, s.checks.iter().take(4).all(Check::ok)));
    d.joints.iter().for_each(|j| add(&j.checks, j.checks.iter().all(Check::ok)));
    n
}

/// Says which members fail when nothing else has said so.
fn explain(d: &mut Design) {
    let worst = |c: &[Check]| c.iter().filter(|c| !c.ok()).max_by(|a, b| a.ratio.total_cmp(&b.ratio)).map(|c| format!("{} ({})", c.name.to_lowercase(), c.clause));
    let mut add: Vec<Remark> = Vec::new();
    let mut say = |what: String, why: Option<String>, id: &str| {
        add.push(Remark { weight: Weight::Stop, text: format!("{what} does not pass: {}.", why.unwrap_or_else(|| "no arrangement of bars fits".into())), about: Some(id.into()) })
    };
    for b in d.beams.iter().filter(|b| !b.ok) {
        say(format!("Beam {} on {}", b.mark, d.floors[b.floor].name.to_lowercase()), worst(&b.design.checks), &b.id);
    }
    for c in d.columns.iter().filter(|c| !c.ok) {
        say(format!("Column {} at {}", c.mark, c.name), c.storeys.iter().find_map(|s| worst(&s.design.checks)), &c.id);
    }
    for f in d.footings.iter().filter(|f| !f.ok) {
        say(format!("Footing {}", f.mark), worst(&f.design.checks), &f.id);
    }
    for s in d.slabs.iter().filter(|s| !s.ok) {
        say(format!("Slab {} on {}", s.mark, d.floors[s.floor].name.to_lowercase()), s.design.as_ref().and_then(|x| worst(&x.checks)), &s.id);
    }
    for l in d.ledges.iter().filter(|l| !l.ok) {
        say(format!("Projection {}", l.mark), worst(&l.design.checks), &l.id);
    }
    for j in d.joints.iter().filter(|j| !j.checks.iter().all(Check::ok)) {
        say(format!("The joint of the column at {} on {}", d.columns.iter().find(|c| c.id == j.column).map_or("", |c| c.name.as_str()), d.floors[j.floor].name.to_lowercase()), worst(&j.checks), &j.column);
    }
    d.remarks.extend(add);
}

/// What an engineer would point out before signing.
fn advise(d: &mut Design, i: &ProjectIntake, r: &Resolved, plans: &[&FloorPlan], stilt: bool, given: bool) {
    let mut say = |weight: Weight, text: String, about: Option<String>| d.remarks.push(Remark { weight, text, about });
    let ground = plans[r.storeys.iter().position(|s| s.kind == StoreyKind::Ground).unwrap_or(0)];
    let parking: f64 = ground.rooms.iter().filter(|r| r.kind == RoomKind::Parking).map(|r| r.area()).sum();
    let all: f64 = ground.rooms.iter().map(|r| r.area()).sum();
    if stilt || (all > 0.0 && parking > 0.5 * all) {
        say(Weight::Look, "The ground floor is open for parking. In an earthquake such a storey is the weak one: IS 1893-1:2016 cl. 7.10 asks for shear walls or braces in it. This design has columns only.".into(), None);
    }
    if r.storeys.iter().any(|s| s.kind == StoreyKind::Basement) {
        say(Weight::Look, "The retaining walls and the floor of the basement are not part of this design. They need the ground water level from the soil report.".into(), None);
    }
    if r.foundation == intake::FoundationType::Pile {
        say(Weight::Look, "The project asks for piles. Piles and their caps are not designed here: use the column loads from the report for them.".into(), None);
    }
    if matches!(i.structure.soil, intake::SoilType::BlackCotton | intake::SoilType::FilledUp) {
        say(Weight::Look, "Black cotton or filled ground moves with the seasons. Footings on it need a soil engineer's advice first.".into(), None);
    }
    if r.walls_are_rcc {
        say(Weight::Look, "The project is planned with cast concrete walls. Here they only count as weight: the frame carries everything.".into(), None);
    }
    if i.building.lifts > 0 {
        say(Weight::Look, "The lift pit and the machine loads depend on the lift you buy. Check them with the maker's drawing.".into(), None);
    }
    let reach = d.footings.iter().map(|f| {
        // past the outer columns
        let (lo, hi) = d.columns.iter().fold(([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]), |(l, h), c| ([l[0].min(c.at[0]), l[1].min(c.at[1])], [h[0].max(c.at[0]), h[1].max(c.at[1])]));
        let z = &f.design;
        (lo[0] - z.x).max(z.x + z.lx - hi[0]).max(lo[1] - z.y).max(z.y + z.ly - hi[1])
    }).fold(0.0, f64::max);
    say(Weight::Look, format!("Footings reach up to {reach:.2} m past the centre of the outer walls. If the plot ends closer than that, those columns need strap or combined footings."), None);
    for b in d.beams.iter().filter(|b| b.ends.iter().any(|e| e == "free")) {
        say(Weight::Look, format!("Beam {} ends without a support. Its deflection and the anchorage of its top bars need a second look.", b.mark), Some(b.id.clone()));
    }
    for s in d.slabs.iter().filter(|s| s.irregular) {
        say(Weight::Note, format!("Slab {} on {} is not a rectangle. It is designed for the rectangle around it, which is on the safe side.", s.mark, d.floors[s.floor].name.to_lowercase()), Some(s.id.clone()));
    }
    for l in d.ledges.iter().filter(|l| l.design.reach > 1.8) {
        say(Weight::Look, format!("The projection {} reaches {:.2} m. Above 1.8 m use beams at its sides.", l.mark, l.design.reach), Some(l.id.clone()));
    }
    for s in d.stairs.iter().filter(|s| s.checks.iter().any(|c| !c.ok())) {
        say(Weight::Look, format!("The stairs to storey {} have {} risers of {:.0} mm and treads of {:.0} mm in the space on the plan. That is steeper than the building code likes. Give the stairs more room.", s.storey + 1, s.risers, s.riser, s.tread), None);
    }
    for t in d.lateral.irregular.clone() {
        say(Weight::Look, format!("{t}."), None);
    }
    if d.lateral.floors.iter().any(|f| f.q_x > 0.2 || f.q_y > 0.2) {
        say(Weight::Look, "The frame is soft enough that its own sway adds load (IS 456 Annex E). Make the columns larger.".into(), None);
    }
    if !given {
        say(Weight::Note, "The app placed the columns. You can move, add or take away columns on the plan.".into(), None);
    }
    say(Weight::Note, "The top of the stairs, the lift room and the tank stand are not drawn in the plans and are not designed. Their weight is included.".into(), None);
    let mut seen = std::collections::HashSet::new();
    d.remarks.retain(|r| seen.insert(r.text.clone()));
    d.remarks.sort_by_key(|r| match r.weight {
        Weight::Stop => 0,
        Weight::Look => 1,
        Weight::Note => 2,
    });
}

/// Distance from a point to the nearest beam, for tests.
pub fn off_beam(d: &Design, floor: usize, p: Point) -> f64 {
    d.beams.iter().filter(|b| b.floor == floor).map(|b| dist_to_segment(p, Point::new(b.a[0], b.a[1]), Point::new(b.b[0], b.b[1]))).fold(f64::INFINITY, f64::min)
}

/// Columns by the grid lines they stand on: letters along Y, numbers along X.
/// Columns closer than 0.2 m share a line. The drawings use the same rule.
fn grid_names(at: &[Point]) -> Vec<String> {
    let lines = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v.into_iter().fold(Vec::new(), |mut out: Vec<f64>, x| {
            if out.last().is_none_or(|l| x - l > 0.2) {
                out.push(x);
            }
            out
        })
    };
    let near = |l: &[f64], v: f64| l.iter().enumerate().min_by(|a, b| (a.1 - v).abs().total_cmp(&(b.1 - v).abs())).map_or(0, |(i, _)| i);
    let (xs, ys) = (lines(at.iter().map(|p| p.x).collect()), lines(at.iter().map(|p| p.y).collect()));
    let letter = |i: usize| (b'A' + (i % 26) as u8) as char;
    at.iter()
        .map(|p| {
            let r = near(&ys, p.y);
            let row = if r < 26 { letter(r).to_string() } else { format!("{}{}", letter(r / 26 - 1), letter(r)) };
            format!("{row}{}", near(&xs, p.x) + 1)
        })
        .collect()
}
