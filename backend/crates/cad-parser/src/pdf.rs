//! PDF floor plans.
//!
//! *Vector* PDFs (plotted from AutoCAD, Revit, ArchiCAD …) keep every line:
//! the page content is interpreted (paths, text, form XObjects, CAD layers as
//! optional-content groups) into the same sketch a DXF gives, then built by
//! the shared pipeline. The drawing scale is read from dimension texts
//! (12'6", 3000) matched to the lines they label, else from a "1:100" note.
//!
//! *Scanned* PDFs hold only a picture: that picture is returned to be used as
//! a tracing underlay.

use std::collections::HashMap;

use geometry::{FloorPlan, Point, SourceKind};
use lopdf::content::Content;
use lopdf::{Dictionary, Document, Object, ObjectId};
use shared::Issue;

use crate::sketch::{Sketch, Text, Xf};
use crate::{ImportOptions, ImportReport};

/// Points → metres on paper.
const PT: f64 = 0.0254 / 72.0;
const MAX_CONTENT: usize = 64 << 20;
const MAX_OPS: usize = 3_000_000;

pub fn is_pdf(b: &[u8]) -> bool {
    b.len() > 5 && b[..b.len().min(1024)].windows(5).any(|w| w == b"%PDF-")
}

pub enum PdfImport {
    /// Floor plans read from vector drawings, one per floor.
    Vector(Vec<(FloorPlan, ImportReport)>),
    /// A scanned page: the image to trace over.
    Raster { image: Vec<u8>, ext: &'static str, page: u32, width_px: u32, height_px: u32, issues: Vec<Issue> },
}

pub fn import_pdf(bytes: &[u8], opts: &ImportOptions) -> Result<PdfImport, String> {
    let mut doc = Document::load_mem(bytes).map_err(|e| format!("could not read the PDF: {e}"))?;
    if doc.is_encrypted() && doc.decrypt("").is_err() {
        return Err("This PDF is password-protected. Remove the password (print to PDF) and upload again.".into());
    }
    let pages = doc.get_pages();
    if pages.is_empty() {
        return Err("The PDF has no pages.".into());
    }

    // Pages are laid side by side (with a wide gap) so their drawings stay separate.
    let mut sk = Sketch::default();
    let mut offset = 0.0;
    let mut layered = false;
    let mut best_image: Option<(f64, ObjectId, u32)> = None;
    let mut ops_left = MAX_OPS;
    for (&no, &page_id) in &pages {
        let mut pg = PageReader::new(&doc, no);
        let content = doc.get_page_content_with_limit(page_id, MAX_CONTENT).map_err(|e| format!("page {no}: {e}"))?;
        let res = page_resources(&doc, page_id);
        // a page stored turned (/Rotate) is read the way it prints
        let rot = page_rotation(&doc, page_id);
        let base = if rot == 0 {
            Xf::ID
        } else {
            let (s, c) = (-(rot as f64)).to_radians().sin_cos();
            Xf([c, s, -s, c, 0.0, 0.0])
        };
        pg.run(&content, &res, base, 0, &mut ops_left);
        pg.drop_inner_fill_edges();
        if let Some((x0, y0, x1, y1)) = page_box(&doc, page_id) {
            let corners = [Point::new(x0, y0), Point::new(x1, y0), Point::new(x1, y1), Point::new(x0, y1)].map(|p| base.apply(p));
            let (lo_x, hi_x) = corners.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.x), b.max(p.x)));
            let (lo_y, hi_y) = corners.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.y), b.max(p.y)));
            drop_sheet_frame(&mut pg.sk, (lo_x, lo_y, hi_x, hi_y));
        }
        layered |= pg.layered;
        for (area, id) in &pg.images {
            if best_image.is_none_or(|b| *area > b.0) {
                best_image = Some((*area, *id, no));
            }
        }
        // shift this page to the right of the previous ones
        let max_x = pg.sk.segs.values().flatten().flat_map(|(a, b)| [a.x, b.x]).fold(f64::MIN, f64::max);
        let min_x = pg.sk.segs.values().flatten().flat_map(|(a, b)| [a.x, b.x]).fold(f64::MAX, f64::min);
        if max_x > min_x {
            let dx = offset - min_x;
            merge(&mut sk, pg.sk, dx);
            sk.sheets.push((offset - 1000.0, offset + (max_x - min_x) + 1000.0));
            offset += (max_x - min_x) + 2000.0;
        } else {
            merge(&mut sk, pg.sk, 0.0);
        }
    }
    merge_text_runs(&mut sk.texts);

    let line_len: f64 = sk.segs.values().flatten().map(|(a, b)| a.dist(*b)).filter(|l| *l > 10.0).sum();
    if line_len < 1500.0 {
        // ~ fewer than 50 cm of drawn lines on paper: a scan.
        let Some((_, id, page)) = best_image else {
            let count: usize = sk.segs.values().map(Vec::len).sum();
            if count > 100 {
                return Err(format!(
                    "This PDF was exported empty: its {count} lines are all squeezed into a single point (the plot window or scale was wrong when it was printed), so the page is blank. Export the PDF again with 'Window' or 'Extents' and 'Fit to paper', or upload the DWG instead."
                ));
            }
            return Err("The PDF has no drawing in it – neither lines nor a scanned image were found.".into());
        };
        let (image, ext, w, h) = extract_image(&doc, id)?;
        return Ok(PdfImport::Raster {
            image,
            ext,
            page,
            width_px: w,
            height_px: h,
            issues: vec![Issue::warn(
                "import.scanned_pdf",
                "This PDF is a scanned picture, not a CAD drawing, so walls cannot be read from it. It has been placed under the editor: set the scale with two points of known distance, then trace the walls.",
            )],
        });
    }

    let mut issues = Vec::new();
    if !layered {
        issues.push(Issue::info(
            "import.pdf_no_layers",
            "The PDF has no CAD layers, so walls were told apart from furniture and dimensions by shape only. Exporting the PDF with layers (AutoCAD: 'Include layer information') or uploading the DWG gives a cleaner result.",
        ));
    }
    let (m_per_pt, how) = match opts.scale.filter(|s| *s > 0.0) {
        Some(n) => (n * PT, format!("1:{n} (as entered)")),
        None => match (scale_from_dimensions(&sk), scale_from_room_sizes(&sk, opts)) {
            // dimensions and room sizes disagree: room labels win when several agree
            // (each checks width and depth at once; a dimension text is only matched
            // to the nearest line, which can be the wrong one)
            (Some((rd, vd)), Some((rr, vr))) if (rd / rr - 1.0).abs() > 0.04 && (vr >= 3 || 2 * vr > vd) => (rr, format!("1:{} (from {vr} room sizes)", fmt_scale(rr / PT))),
            (Some((r, votes)), _) => {
                let n = r / PT;
                (r, format!("1:{} (from {votes} dimension{})", fmt_scale(n), if votes == 1 { "" } else { "s" }))
            }
            (None, rooms) => match (rooms, scale_from_note(&sk.texts)) {
                (Some((r, votes)), _) => (r, format!("1:{} (from {votes} room sizes)", fmt_scale(r / PT))),
                (None, Some(n)) => (n * PT, format!("1:{n} (from the scale note)")),
                (None, None) if scale_from_doors(&sk).is_some() => {
                    let (r, n) = scale_from_doors(&sk).unwrap();
                    issues.push(Issue::warn(
                        "import.scale_from_doors",
                        format!("The drawing has no readable dimensions or room sizes (its text is drawn as outlines), so the scale was estimated from {n} door swings as 1:{} – check one known room size and re-import with the right scale if it is off.", fmt_scale(r / PT)),
                    ));
                    (r, format!("1:{} (estimated from {n} doors)", fmt_scale(r / PT)))
                }
                (None, None) if scale_from_walls(&sk, opts).is_some() => {
                    let (r, _) = scale_from_walls(&sk, opts).unwrap();
                    issues.push(Issue::warn(
                        "import.scale_from_walls",
                        format!("The drawing has no readable dimensions or room sizes (its text is drawn as outlines), so the scale was estimated as 1:{} by taking the outside walls as 230 mm (9\") – check one known room size and re-import with the right scale if it is off.", fmt_scale(r / PT)),
                    ));
                    (r, format!("1:{} (estimated from wall thickness)", fmt_scale(r / PT)))
                }
                (None, None) => {
                    issues.push(Issue::warn(
                        "import.scale_assumed",
                        "The drawing scale could not be read (no dimensions or '1:100' note found) – 1:100 was assumed. Check a known room size and re-import with the correct scale if needed.",
                    ));
                    (100.0 * PT, "1:100 (assumed)".to_string())
                }
            },
        },
    };
    issues.insert(0, Issue::info("import.pdf_scale", format!("PDF drawing scale {how}.")));
    let floors = crate::build(sk, m_per_pt, &format!("pdf {how}"), issues, opts, SourceKind::Pdf, layered)?;
    Ok(PdfImport::Vector(floors))
}

fn fmt_scale(n: f64) -> String {
    if (n - n.round()).abs() < 0.05 { format!("{}", n.round()) } else { format!("{n:.1}") }
}

fn merge(into: &mut Sketch, from: Sketch, dx: f64) {
    let sh = |p: Point| Point::new(p.x + dx, p.y);
    for (l, v) in from.segs {
        into.segs.entry(l).or_default().extend(v.into_iter().map(|(a, b)| (sh(a), sh(b))));
    }
    into.closed.extend(from.closed.into_iter().map(|(l, v)| (l, v.into_iter().map(sh).collect())));
    into.fills.extend(from.fills.into_iter().map(|(l, v)| (l, v.into_iter().map(sh).collect())));
    into.texts.extend(from.texts.into_iter().map(|t| Text { at: sh(t.at), ..t }));
    into.hints.extend(from.hints.into_iter().map(|h| crate::sketch::Hint { at: sh(h.at), ..h }));
    for (l, n) in from.layer_count {
        *into.layer_count.entry(l).or_default() += n;
    }
}

/// PDF writers often split one label into several text runs ("BED", "ROOM"):
/// join runs on the same baseline that follow each other closely.
fn merge_text_runs(texts: &mut Vec<Text>) {
    texts.sort_by(|a, b| b.at.y.partial_cmp(&a.at.y).unwrap().then(a.at.x.partial_cmp(&b.at.x).unwrap()));
    let mut out: Vec<Text> = Vec::with_capacity(texts.len());
    for t in texts.drain(..) {
        if let Some(last) = out.last_mut() {
            let same_line = (last.at.y - t.at.y).abs() < 0.3 * last.h.max(t.h) && (last.h - t.h).abs() <= 0.15 * last.h.max(t.h);
            let end = last.at.x + 0.6 * last.h * last.s.chars().count() as f64;
            if same_line && t.at.x >= last.at.x && t.at.x - end < 1.2 * last.h.max(t.h) {
                let space = if t.at.x - end > 0.15 * t.h { " " } else { "" };
                last.s = format!("{}{}{}", last.s, space, t.s);
                continue;
            }
        }
        out.push(t);
    }
    *texts = out;
}

/// Length written on a drawing: 12'6", 12'-6", 3'4 1/2", 9", or 3000 (mm).
pub(crate) fn parse_length(s: &str) -> Option<f64> {
    let t = s.trim().replace(['′', '’'], "'").replace(['″', '”'], "\"").replace("''", "\"");
    let inches = |s: &str| -> Option<f64> {
        let s = s.trim().trim_start_matches('-').trim().trim_end_matches('"').trim();
        if s.is_empty() {
            return Some(0.0);
        }
        let mut total = 0.0;
        for part in s.split_whitespace() {
            if let Some((a, b)) = part.split_once('/') {
                let (a, b): (f64, f64) = (a.parse().ok()?, b.parse().ok()?);
                if b == 0.0 {
                    return None;
                }
                total += a / b;
            } else {
                total += part.parse::<f64>().ok()?;
            }
        }
        (total < 12.0).then_some(total)
    };
    if let Some((ft, rest)) = t.split_once('\'') {
        let ft: f64 = ft.trim().parse().ok()?;
        let inch = inches(rest)?;
        let m = (ft * 12.0 + inch) * 0.0254;
        return (0.3..=60.0).contains(&m).then_some(m);
    }
    if t.ends_with('"') {
        let i = inches(&t)?;
        return (i >= 6.0).then_some(i * 0.0254);
    }
    if (3..=5).contains(&t.len()) && t.chars().all(|c| c.is_ascii_digit()) {
        let v: f64 = t.parse().ok()?;
        return (600.0..=30000.0).contains(&v).then_some(v / 1000.0);
    }
    None
}

/// Metres per PDF unit from dimension texts and the lines they sit on.
fn scale_from_dimensions(sk: &Sketch) -> Option<(f64, usize)> {
    let segs: Vec<(Point, Point)> = sk.segs.values().flatten().copied().collect();
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    let cell = 50.0;
    for (i, (a, b)) in segs.iter().enumerate() {
        if a.dist(*b) < 8.0 {
            continue;
        }
        let m = a.add(*b).scale(0.5);
        grid.entry(((m.x / cell).floor() as i64, (m.y / cell).floor() as i64)).or_default().push(i);
    }
    let mut ratios: Vec<f64> = Vec::new();
    for t in &sk.texts {
        let Some(len_m) = parse_length(&t.s) else { continue };
        let h = if t.h > 0.0 { t.h } else { 6.0 };
        let c = Point::new(t.at.x + 0.3 * h * t.s.chars().count() as f64, t.at.y + 0.5 * h);
        let (gx, gy) = ((c.x / cell).floor() as i64, (c.y / cell).floor() as i64);
        let mut cands: Vec<f64> = Vec::new();
        for dx in -2..=2 {
            for dy in -2..=2 {
                for &i in grid.get(&(gx + dx, gy + dy)).into_iter().flatten() {
                    let (a, b) = segs[i];
                    let (tt, d) = geometry::primitives::project(c, a, b);
                    let l = a.dist(b);
                    // the dimension line runs past the text, which sits just beside it
                    if d <= 3.0 * h && tt > -h && tt < l + h && l >= 3.0 * h {
                        cands.push(len_m / l);
                    }
                }
            }
        }
        cands.sort_by(|a, b| a.partial_cmp(b).unwrap());
        cands.dedup_by(|a, b| (*a / *b - 1.0).abs() < 0.005);
        ratios.extend(cands);
    }
    if ratios.len() < 3 {
        return None;
    }
    // vote in 1 % log bins
    let bin = |r: f64| (r.ln() / 1.01f64.ln()).round() as i64;
    let mut votes: HashMap<i64, usize> = HashMap::new();
    for r in &ratios {
        *votes.entry(bin(*r)).or_default() += 1;
    }
    let score = |k: i64| votes.get(&(k - 1)).unwrap_or(&0) + votes.get(&k).unwrap_or(&0) + votes.get(&(k + 1)).unwrap_or(&0);
    let (best, n) = votes.keys().map(|&k| (k, score(k))).max_by_key(|x| (x.1, -x.0))?;
    let runner = votes.keys().filter(|&&k| (k - best).abs() > 2).map(|&k| score(k)).max().unwrap_or(0);
    if n < 3 || n * 2 < runner * 3 {
        return None;
    }
    let mut near: Vec<f64> = ratios.into_iter().filter(|r| (bin(*r) - best).abs() <= 1).collect();
    near.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mut r = near[near.len() / 2];
    // snap to a standard drawing scale when within 2 %
    const STD: [f64; 24] = [10.0, 20.0, 25.0, 30.0, 40.0, 48.0, 50.0, 60.0, 64.0, 75.0, 80.0, 96.0, 100.0, 120.0, 125.0, 150.0, 192.0, 200.0, 250.0, 300.0, 400.0, 500.0, 750.0, 1000.0];
    if let Some(s) = STD.iter().find(|s| ((r / PT) / **s - 1.0).abs() < 0.02) {
        r = s * PT;
    }
    Some((r, n))
}

/// Room-size label: "10'9\"X9'10\"", "12'3\" x 15'3\"", "3000 X 3600".
pub(crate) fn parse_room_size(s: &str) -> Option<(f64, f64)> {
    let t = s.trim().replace('×', "X").replace('*', "X").replace('x', "X");
    let one = |t: &str| -> Option<(f64, f64)> {
        let (a, b) = t.split_once('X')?;
        let (a, b) = (parse_length(a)?, parse_length(b)?);
        (a >= 0.8 && b >= 0.8 && a <= 30.0 && b <= 30.0).then_some((a, b))
    };
    // the size may follow the room name on the same line ("KITCHEN 8'6\"X7'")
    one(&t).or_else(|| t.char_indices().filter(|(_, c)| *c == ' ').find_map(|(i, _)| one(&t[i + 1..])))
}

/// Metres per PDF unit from room-size labels ("ROOM 1 10'9\"X9'10\""): the clear
/// width and depth around each label, measured to the wall faces, against the sizes written.
fn scale_from_room_sizes(sk: &Sketch, opts: &ImportOptions) -> Option<(f64, usize)> {
    let labels: Vec<(Point, (f64, f64))> = sk
        .texts
        .iter()
        .filter_map(|t| {
            let size = parse_room_size(&t.s)?;
            let h = if t.h > 0.0 { t.h } else { 6.0 };
            Some((Point::new(t.at.x + 0.3 * h * t.s.chars().count() as f64, t.at.y + 0.5 * h), size))
        })
        .collect();
    if labels.len() < 2 {
        return None;
    }
    // walls found at a trial scale; distances are then measured in PDF units
    let trial = 100.0 * PT;
    let layer_segs = crate::layer_segs_m(sk, trial);
    let (_, _, walls) = crate::wall_faces(sk, &layer_segs, trial, opts);
    let walls: Vec<(Point, Point)> = walls.iter().map(|s| (s.a.scale(1.0 / trial), s.b.scale(1.0 / trial))).collect();
    let axis = crate::layout::main_axis(&walls.iter().map(|(a, b)| crate::Seg { a: a.scale(trial), b: b.scale(trial) }).collect::<Vec<_>>()).to_radians();
    let (ux, uy) = (Point::new(axis.cos(), axis.sin()), Point::new(-axis.sin(), axis.cos()));
    // distance from p along d to the nearest wall line
    let ray = |p: Point, d: Point| -> Option<f64> {
        let mut best: Option<f64> = None;
        for &(a, b) in &walls {
            let e = b.sub(a);
            let den = d.cross(e);
            if den.abs() < 1e-9 {
                continue;
            }
            let w = a.sub(p);
            let t = w.cross(e) / den;
            let u = w.cross(d) / den;
            if t > 0.5 && (-0.001..=1.001).contains(&u) && best.is_none_or(|x| t < x) {
                best = Some(t);
            }
        }
        best
    };
    let mut ratios: Vec<f64> = Vec::new();
    for (c, (la, lb)) in &labels {
        let (Some(x0), Some(x1), Some(y0), Some(y1)) = (ray(*c, ux), ray(*c, ux.scale(-1.0)), ray(*c, uy), ray(*c, uy.scale(-1.0))) else { continue };
        let (wx, wy) = (x0 + x1, y0 + y1);
        // the label may give width × depth either way round
        let mut fit: Option<(f64, f64)> = None;
        for (a, b) in [(la, lb), (lb, la)] {
            let (r1, r2) = (a / wx, b / wy);
            let err = (r1 / r2 - 1.0).abs();
            if err < 0.06 && fit.is_none_or(|f| err < f.1) {
                fit = Some(((r1 * r2).sqrt(), err));
            }
        }
        if let Some((r, _)) = fit {
            ratios.push(r);
        }
    }
    if std::env::var_os("IMPORT_DEBUG").is_some() {
        eprintln!("room-size labels {} walls {} ratios {:?}", labels.len(), walls.len(), ratios.iter().map(|r| r / PT).collect::<Vec<_>>());
    }
    if ratios.len() < 2 {
        return None;
    }
    let bin = |r: f64| (r.ln() / 1.02f64.ln()).round() as i64;
    let mut votes: HashMap<i64, usize> = HashMap::new();
    for r in &ratios {
        *votes.entry(bin(*r)).or_default() += 1;
    }
    let score = |k: i64| votes.get(&(k - 1)).unwrap_or(&0) + votes.get(&k).unwrap_or(&0) + votes.get(&(k + 1)).unwrap_or(&0);
    let (best, n) = votes.keys().map(|&k| (k, score(k))).max_by_key(|x| (x.1, -x.0))?;
    if n < 2 {
        return None;
    }
    let mut near: Vec<f64> = ratios.into_iter().filter(|r| (bin(*r) - best).abs() <= 1).collect();
    near.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mut r = near[near.len() / 2];
    const STD: [f64; 14] = [20.0, 25.0, 30.0, 40.0, 48.0, 50.0, 60.0, 75.0, 96.0, 100.0, 120.0, 125.0, 150.0, 200.0];
    if let Some(s) = STD.iter().find(|s| ((r / PT) / **s - 1.0).abs() < 0.03) {
        r = s * PT;
    }
    Some((r, n))
}

/// Metres per PDF unit from door swings: a door leaf is about 0.9 m
/// (750–1000 mm), so the median swing radius gives the scale.
fn scale_from_doors(sk: &Sketch) -> Option<(f64, usize)> {
    let mut r: Vec<f64> = sk.hints.iter().filter(|h| h.from_arc && h.width > 0.0).map(|h| h.width).collect();
    if r.len() < 3 {
        return None;
    }
    r.sort_by(|a, b| a.partial_cmp(b).unwrap());
    // the common leaf size: the median of the middle half (wardrobe and main doors aside)
    let mid = &r[r.len() / 4..(r.len() * 3).div_ceil(4)];
    let med = mid[mid.len() / 2];
    let mut m = 0.85 / med;
    const STD: [f64; 9] = [20.0, 25.0, 30.0, 40.0, 50.0, 75.0, 100.0, 150.0, 200.0];
    if let Some(s) = STD.iter().find(|s| ((m / PT) / **s - 1.0).abs() < 0.08) {
        m = s * PT;
    }
    // a door at 1:10 or 1:1000 is a misread arc, not a scale
    ((10.0..=500.0).contains(&(m / PT))).then_some((m, r.len()))
}

/// Metres per PDF unit from wall thickness, the last resort: Indian masonry
/// walls are 230 mm (9") outside and 115 mm (4½") inside, and the outside
/// walls carry most of the length, so the thick walls are taken as 230 mm.
fn scale_from_walls(sk: &Sketch, opts: &ImportOptions) -> Option<(f64, usize)> {
    let trial = 100.0 * PT;
    let layer_segs = crate::layer_segs_m(sk, trial);
    let (_, _, faces) = crate::wall_faces(sk, &layer_segs, trial, opts);
    let faces = crate::layout::drop_stacks(crate::layout::dedupe(faces));
    if faces.len() > 20_000 {
        return None;
    }
    let built = crate::walls::build_walls(&faces, &[], false, &[]);
    let mut ts: Vec<(f64, f64)> = built.walls.iter().map(|w| (w.t, w.a.dist(w.b))).filter(|(_, l)| *l >= 0.5).collect();
    if ts.len() < 6 {
        return None;
    }
    ts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    let total: f64 = ts.iter().map(|x| x.1).sum();
    let mut acc = 0.0;
    let t75 = ts.iter().find(|(_, l)| {
        acc += l;
        acc >= 0.75 * total
    })?.0;
    let mut m = trial * 0.23 / t75;
    const STD: [f64; 9] = [20.0, 25.0, 30.0, 40.0, 50.0, 75.0, 100.0, 150.0, 200.0];
    if let Some(s) = STD.iter().find(|s| ((m / PT) / **s - 1.0).abs() < 0.08) {
        m = s * PT;
    }
    ((10.0..=500.0).contains(&(m / PT))).then_some((m, ts.len()))
}

/// "SCALE 1:100", "1 : 50", "1/8" = 1'-0"".
fn scale_from_note(texts: &[Text]) -> Option<f64> {
    let mut found: HashMap<i64, usize> = HashMap::new();
    for t in texts {
        let u = t.s.to_ascii_uppercase().replace(' ', "");
        if let Some(i) = u.find("1:") {
            let digits: String = u[i + 2..].chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = digits.parse::<i64>() {
                if (20..=1000).contains(&n) && (i == 0 || !u.as_bytes()[i - 1].is_ascii_digit()) {
                    *found.entry(n).or_default() += 1;
                }
            }
        }
        // imperial: a/b" = 1'
        if let Some(eq) = u.find("\"=1'") {
            let lhs = &u[..eq];
            let frac: String = lhs.chars().rev().take_while(|c| c.is_ascii_digit() || *c == '/').collect::<String>().chars().rev().collect();
            if let Some((a, b)) = frac.split_once('/') {
                if let (Ok(a), Ok(b)) = (a.parse::<f64>(), b.parse::<f64>()) {
                    if a > 0.0 {
                        *found.entry((12.0 * b / a).round() as i64).or_default() += 1;
                    }
                }
            }
        }
    }
    found.into_iter().max_by_key(|x| (x.1, -x.0)).map(|x| x.0 as f64)
}

// ───────────────────────── content interpreter ─────────────────────────

fn deref<'a>(doc: &'a Document, o: &'a Object) -> &'a Object {
    match o {
        Object::Reference(id) => doc.get_object(*id).unwrap_or(o),
        _ => o,
    }
}

fn dict<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Dictionary> {
    match deref(doc, o) {
        Object::Dictionary(d) => Some(d),
        Object::Stream(s) => Some(&s.dict),
        _ => None,
    }
}

fn get<'a>(doc: &'a Document, d: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    d.get(key).ok().map(|o| deref(doc, o))
}

fn num(o: &Object) -> Option<f64> {
    match o {
        Object::Integer(i) => Some(*i as f64),
        Object::Real(r) => Some(*r),
        _ => None,
    }
}

fn name(o: &Object) -> Option<&[u8]> {
    match o {
        Object::Name(n) => Some(n),
        _ => None,
    }
}

/// The page's MediaBox (inherited through the page tree).
/// The page's /Rotate (inherited), as 0, 90, 180 or 270 degrees clockwise.
fn page_rotation(doc: &Document, page_id: ObjectId) -> i64 {
    let mut node = doc.get_object(page_id).ok().and_then(|o| dict(doc, o)).cloned();
    for _ in 0..32 {
        let Some(d) = node else { return 0 };
        if let Some(r) = d.get(b"Rotate").ok().and_then(|o| num(deref(doc, o))) {
            return ((r as i64) % 360 + 360) % 360 / 90 * 90;
        }
        node = d.get(b"Parent").ok().and_then(|o| dict(doc, o)).cloned();
    }
    0
}

fn page_box(doc: &Document, page_id: ObjectId) -> Option<(f64, f64, f64, f64)> {
    let mut node = doc.get_object(page_id).ok().and_then(|o| dict(doc, o)).cloned();
    for _ in 0..32 {
        let d = node?;
        if let Some(Object::Array(v)) = d.get(b"MediaBox").ok().map(|o| deref(doc, o)) {
            if v.len() == 4 {
                let n: Vec<f64> = v.iter().map(|o| num(deref(doc, o)).unwrap_or(0.0)).collect();
                return Some((n[0].min(n[2]), n[1].min(n[3]), n[0].max(n[2]), n[1].max(n[3])));
            }
        }
        node = d.get(b"Parent").ok().and_then(|o| dict(doc, o)).cloned();
    }
    None
}

/// Remove the sheet frame: lines along the page edges and lines spanning most
/// of the page (borders, the page background). They would otherwise join
/// separate drawings on the sheet into one.
fn drop_sheet_frame(sk: &mut Sketch, (x0, y0, x1, y1): (f64, f64, f64, f64)) {
    let (w, h) = (x1 - x0, y1 - y0);
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let (ex, ey) = (0.03 * w, 0.03 * h);
    let frame = |a: &Point, b: &Point| {
        let spans = (a.x - b.x).abs() > 0.7 * w || (a.y - b.y).abs() > 0.7 * h;
        // a border runs along an edge for a good part of the sheet
        let long_x = (a.x - b.x).abs() > 0.3 * w;
        let long_y = (a.y - b.y).abs() > 0.3 * h;
        let on_edge = (long_y && ((a.x - x0 < ex && b.x - x0 < ex) || (x1 - a.x < ex && x1 - b.x < ex))) || (long_x && ((a.y - y0 < ey && b.y - y0 < ey) || (y1 - a.y < ey && y1 - b.y < ey)));
        spans || on_edge
    };
    for v in sk.segs.values_mut() {
        v.retain(|(a, b)| !frame(a, b));
    }
    sk.closed.retain(|(_, pts)| !pts.windows(2).any(|p| frame(&p[0], &p[1])));
}

/// The page's resource dictionary, inherited through the page tree.
fn page_resources(doc: &Document, page_id: ObjectId) -> Dictionary {
    let mut node = doc.get_object(page_id).ok().and_then(|o| dict(doc, o)).cloned();
    for _ in 0..32 {
        let Some(d) = node else { break };
        if let Some(r) = d.get(b"Resources").ok().and_then(|o| dict(doc, o)) {
            return r.clone();
        }
        node = d.get(b"Parent").ok().and_then(|o| dict(doc, o)).cloned();
    }
    Dictionary::new()
}

struct Font {
    two_byte: bool,
    map: HashMap<u32, String>,
}

impl Font {
    fn decode(&self, bytes: &[u8]) -> String {
        let mut s = String::new();
        if self.two_byte {
            for c in bytes.chunks(2) {
                let code = if c.len() == 2 { (c[0] as u32) << 8 | c[1] as u32 } else { c[0] as u32 };
                if let Some(t) = self.map.get(&code) {
                    s.push_str(t);
                }
            }
        } else {
            for &b in bytes {
                match self.map.get(&(b as u32)) {
                    Some(t) => s.push_str(t),
                    None => s.push(b as char), // WinAnsi ≈ Latin-1 for the characters used on drawings
                }
            }
        }
        s
    }
}

fn load_font(doc: &Document, d: &Dictionary) -> Font {
    let two_byte = get(doc, d, b"Subtype").and_then(name) == Some(b"Type0");
    let mut map = HashMap::new();
    if let Some(Object::Stream(s)) = get(doc, d, b"ToUnicode") {
        if let Ok(data) = s.decompressed_content_with_limit(1 << 20).or_else(|_| Ok::<_, lopdf::Error>(s.content.clone())) {
            parse_cmap(&String::from_utf8_lossy(&data), &mut map);
        }
    }
    Font { two_byte, map }
}

fn hex_u32(s: &str) -> Option<u32> {
    u32::from_str_radix(s.trim_matches(|c| c == '<' || c == '>'), 16).ok()
}

fn hex_str(s: &str) -> String {
    let h = s.trim_matches(|c| c == '<' || c == '>');
    let units: Vec<u16> = (0..h.len() / 4).filter_map(|i| u16::from_str_radix(&h[i * 4..i * 4 + 4], 16).ok()).collect();
    if units.is_empty() && h.len() == 2 {
        return u8::from_str_radix(h, 16).map(|b| (b as char).to_string()).unwrap_or_default();
    }
    String::from_utf16_lossy(&units)
}

fn parse_cmap(text: &str, map: &mut HashMap<u32, String>) {
    // tokens: <hex>, [, ], and whitespace-separated words ("<01><0041>" are two tokens)
    let mut toks: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_hex = false;
    for ch in text.chars() {
        if in_hex {
            cur.push(ch);
            if ch == '>' {
                toks.push(std::mem::take(&mut cur));
                in_hex = false;
            }
            continue;
        }
        match ch {
            '<' | '[' | ']' => {
                if !cur.is_empty() {
                    toks.push(std::mem::take(&mut cur));
                }
                if ch == '<' {
                    cur.push(ch);
                    in_hex = true;
                } else {
                    toks.push(ch.to_string());
                }
            }
            c if c.is_whitespace() => {
                if !cur.is_empty() {
                    toks.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        toks.push(cur);
    }
    let mut i = 0;
    while i < toks.len() {
        match toks[i].as_str() {
            "beginbfchar" => {
                i += 1;
                while i + 1 < toks.len() && toks[i] != "endbfchar" {
                    if let Some(c) = hex_u32(&toks[i]) {
                        map.insert(c, hex_str(&toks[i + 1]));
                    }
                    i += 2;
                }
            }
            "beginbfrange" => {
                i += 1;
                while i + 2 < toks.len() && toks[i] != "endbfrange" {
                    let (lo, hi) = (hex_u32(&toks[i]), hex_u32(&toks[i + 1]));
                    if toks[i + 2] == "[" {
                        let mut k = i + 3;
                        let mut code = lo.unwrap_or(0);
                        while k < toks.len() && toks[k] != "]" {
                            map.insert(code, hex_str(&toks[k]));
                            code += 1;
                            k += 1;
                        }
                        i = k + 1;
                    } else {
                        if let (Some(lo), Some(hi)) = (lo, hi) {
                            let base = hex_str(&toks[i + 2]);
                            let mut units: Vec<u16> = base.encode_utf16().collect();
                            for code in lo..=hi.min(lo + 0xFFFF) {
                                map.insert(code, String::from_utf16_lossy(&units));
                                if let Some(last) = units.last_mut() {
                                    *last = last.wrapping_add(1);
                                }
                            }
                        }
                        i += 3;
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
}

/// Graphics state that tells drawing layers apart in a PDF without CAD layers.
#[derive(Debug, Clone, Copy)]
struct Style {
    stroke: [f64; 3],
    fill: [f64; 3],
    /// Line width in page units.
    width: f64,
}

impl Default for Style {
    fn default() -> Self {
        Self { stroke: [0.0; 3], fill: [0.0; 3], width: 1.0 }
    }
}

fn gray(v: f64) -> [f64; 3] {
    [v; 3]
}

fn cmyk(c: f64, m: f64, y: f64, k: f64) -> [f64; 3] {
    [(1.0 - c) * (1.0 - k), (1.0 - m) * (1.0 - k), (1.0 - y) * (1.0 - k)]
}

fn hex(c: [f64; 3]) -> String {
    let b = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c[0]), b(c[1]), b(c[2]))
}

impl Style {
    /// Pseudo-layer name: "PDF pen #rrggbb 0.70" for strokes, "PDF fill #rrggbb" for fills.
    fn layer(&self, stroked: bool) -> String {
        if stroked {
            format!("PDF pen {} {:.2}", hex(self.stroke), (self.width * 20.0).round() / 20.0)
        } else {
            format!("PDF fill {}", hex(self.fill))
        }
    }
}

/// A layer made up from the pen, not a CAD layer.
pub(crate) fn is_pen_layer(name: &str) -> bool {
    name.starts_with("PDF pen ") || name.starts_with("PDF fill ")
}

struct PageReader<'a> {
    doc: &'a Document,
    sk: Sketch,
    layered: bool,
    images: Vec<(f64, ObjectId)>,
    fonts: HashMap<ObjectId, Font>,
    page: u32,
    /// Graphics state at the start (a form inherits its caller's).
    style0: Style,
    /// Edges of filled shapes, counted: an edge shared by two fills is inside
    /// a solid area (a solid hatch is exported as triangles), not an outline.
    fill_edges: HashMap<(String, EdgeKey), usize>,
}

type EdgeKey = (i64, i64, i64, i64);

fn edge_key(a: Point, b: Point) -> EdgeKey {
    let q = |v: f64| (v * 20.0).round() as i64;
    let (p, r) = ((q(a.x), q(a.y)), (q(b.x), q(b.y)));
    let (p, r) = if p <= r { (p, r) } else { (r, p) };
    (p.0, p.1, r.0, r.1)
}

impl<'a> PageReader<'a> {
    fn new(doc: &'a Document, page: u32) -> Self {
        Self { doc, sk: Sketch::default(), layered: false, images: Vec::new(), fonts: HashMap::new(), page, style0: Style::default(), fill_edges: HashMap::new() }
    }

    /// Drop edges shared by two filled shapes (inside a solid area).
    fn drop_inner_fill_edges(&mut self) {
        let inner: std::collections::HashSet<&(String, EdgeKey)> = self.fill_edges.iter().filter(|(_, n)| **n >= 2).map(|(k, _)| k).collect();
        if inner.is_empty() {
            return;
        }
        for (layer, segs) in self.sk.segs.iter_mut() {
            segs.retain(|(a, b)| !inner.contains(&(layer.clone(), edge_key(*a, *b))));
        }
        self.fill_edges.clear();
    }

    fn run(&mut self, content: &[u8], res: &Dictionary, base: Xf, depth: usize, ops_left: &mut usize) {
        let Ok(content) = Content::decode(content) else { return };
        let doc = self.doc;
        let mut ctm = base;
        let mut gs = self.style0;
        let mut stack: Vec<(Xf, Style)> = Vec::new();
        let mut layers: Vec<Option<String>> = Vec::new();
        // path state
        let mut subpaths: Vec<(Vec<Point>, bool)> = Vec::new();
        let mut cur: Option<Point> = None;
        let mut start: Option<Point> = None;
        let mut curves: Vec<[Point; 4]> = Vec::new();
        // text state
        let (mut tm, mut tlm) = (Xf::ID, Xf::ID);
        let (mut font_key, mut size, mut leading) = (None::<ObjectId>, 0.0f64, 0.0f64);

        let ops = content.operations;
        for op in &ops {
            if *ops_left == 0 {
                return;
            }
            *ops_left -= 1;
            let a = &op.operands;
            let f = |i: usize| a.get(i).and_then(num).unwrap_or(0.0);
            let oc_layer = layers.iter().rev().flatten().next().cloned();
            match op.operator.as_str() {
                "q" => stack.push((ctm, gs)),
                "Q" => (ctm, gs) = stack.pop().unwrap_or((base, self.style0)),
                "w" => gs.width = f(0) * ctm.scale(),
                "G" => gs.stroke = gray(f(0)),
                "g" => gs.fill = gray(f(0)),
                "RG" => gs.stroke = [f(0), f(1), f(2)],
                "rg" => gs.fill = [f(0), f(1), f(2)],
                "K" => gs.stroke = cmyk(f(0), f(1), f(2), f(3)),
                "k" => gs.fill = cmyk(f(0), f(1), f(2), f(3)),
                "CS" => gs.stroke = [0.0; 3],
                "cs" => gs.fill = [0.0; 3],
                "SC" | "SCN" | "sc" | "scn" => {
                    let v: Vec<f64> = a.iter().filter_map(num).collect();
                    let c = match v.len() {
                        1 => Some(gray(v[0])),
                        3 => Some([v[0], v[1], v[2]]),
                        4 => Some(cmyk(v[0], v[1], v[2], v[3])),
                        _ => None,
                    };
                    if let Some(c) = c {
                        if op.operator.starts_with('S') {
                            gs.stroke = c;
                        } else {
                            gs.fill = c;
                        }
                    }
                }
                "cm" => ctm = Xf([f(0), f(1), f(2), f(3), f(4), f(5)]).then(&ctm),
                "m" => {
                    let p = ctm.apply(Point::new(f(0), f(1)));
                    subpaths.push((vec![p], false));
                    cur = Some(p);
                    start = Some(p);
                }
                "l" => {
                    let p = ctm.apply(Point::new(f(0), f(1)));
                    match subpaths.last_mut() {
                        Some((pts, _)) if cur.is_some() => pts.push(p),
                        _ => subpaths.push((vec![p], false)),
                    }
                    cur = Some(p);
                }
                "c" | "v" | "y" => {
                    let p0 = cur.unwrap_or_default();
                    let (p1, p2, p3) = match op.operator.as_str() {
                        "c" => (Point::new(f(0), f(1)), Point::new(f(2), f(3)), Point::new(f(4), f(5))),
                        "v" => (Point::default(), Point::new(f(0), f(1)), Point::new(f(2), f(3))),
                        _ => (Point::new(f(0), f(1)), Point::new(f(2), f(3)), Point::new(f(2), f(3))),
                    };
                    let p3w = ctm.apply(p3);
                    let p1w = if op.operator == "v" { p0 } else { ctm.apply(p1) };
                    let p2w = ctm.apply(p2);
                    curves.push([p0, p1w, p2w, p3w]);
                    // a curve breaks the straight run
                    subpaths.push((vec![p3w], false));
                    cur = Some(p3w);
                }
                "h" => {
                    if let (Some((pts, closed)), Some(s)) = (subpaths.last_mut(), start) {
                        if pts.len() > 1 {
                            *closed = true;
                        }
                        cur = Some(s);
                    }
                }
                "re" => {
                    let (x, y, w, h) = (f(0), f(1), f(2), f(3));
                    let pts = vec![ctm.apply(Point::new(x, y)), ctm.apply(Point::new(x + w, y)), ctm.apply(Point::new(x + w, y + h)), ctm.apply(Point::new(x, y + h))];
                    cur = Some(pts[0]);
                    start = Some(pts[0]);
                    subpaths.push((pts, true));
                }
                "S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" => {
                    // filling closes every subpath
                    let close_all = !matches!(op.operator.as_str(), "S");
                    // Without CAD layers, the pen (colour + weight) stands in for the
                    // layer: CAD plots give walls, furniture, doors and hatching their own.
                    let stroked = matches!(op.operator.as_str(), "S" | "s" | "B" | "B*" | "b" | "b*");
                    // white on white paper is invisible: a mask behind text (wipeout), not linework
                    let white = |c: [f64; 3]| c.iter().all(|v| *v >= 0.97);
                    let filled = !matches!(op.operator.as_str(), "S" | "s");
                    if (!stroked || white(gs.stroke)) && (!filled || white(gs.fill)) {
                        subpaths.clear();
                        curves.clear();
                        cur = None;
                        continue;
                    }
                    let layer = oc_layer.clone().unwrap_or_else(|| gs.layer(stroked));
                    for (pts, closed) in subpaths.drain(..) {
                        if pts.len() >= 2 {
                            if op.operator != "S" && op.operator != "s" {
                                if pts.len() >= 3 {
                                    self.sk.fills.push((layer.clone(), pts.clone()));
                                }
                                for k in 0..pts.len() {
                                    let (a, b) = (pts[k], pts[(k + 1) % pts.len()]);
                                    *self.fill_edges.entry((layer.clone(), edge_key(a, b))).or_default() += 1;
                                }
                            }
                            self.sk.push_poly(&layer, &pts, closed || close_all);
                        }
                    }
                    for [p0, p1, p2, p3] in curves.drain(..) {
                        // a circular arc: centre where the end normals meet
                        let (t0, t3) = (p1.sub(p0), p3.sub(p2));
                        if t0.dist(Point::default()) < 1e-6 || t3.dist(Point::default()) < 1e-6 {
                            continue;
                        }
                        if let Some(c) = geometry::primitives::line_intersection(p0, t0.perp(), p3, t3.perp()) {
                            let (r0, r3) = (c.dist(p0), c.dist(p3));
                            if r0 > 1e-6 && (r0 - r3).abs() < 0.08 * r0 {
                                self.sk.push_arc(c, r0, p0, p3);
                            }
                        }
                    }
                    *self.sk.layer_count.entry(layer.clone()).or_default() += 1;
                    cur = None;
                }
                "n" => {
                    subpaths.clear();
                    curves.clear();
                    cur = None;
                }
                "BT" => {
                    tm = Xf::ID;
                    tlm = Xf::ID;
                }
                "Tf" => {
                    size = f(1);
                    font_key = a.first().and_then(name).and_then(|n| {
                        let fonts = get(doc, res, b"Font").and_then(|o| dict(doc, o))?;
                        match fonts.get(n).ok()? {
                            Object::Reference(id) => Some(*id),
                            _ => None,
                        }
                    });
                    if let Some(id) = font_key {
                        if !self.fonts.contains_key(&id) {
                            if let Some(d) = doc.get_object(id).ok().and_then(|o| dict(doc, o)) {
                                self.fonts.insert(id, load_font(doc, d));
                            }
                        }
                    }
                }
                "TL" => leading = f(0),
                "Td" | "TD" => {
                    if op.operator == "TD" {
                        leading = -f(1);
                    }
                    tlm = Xf([1.0, 0.0, 0.0, 1.0, f(0), f(1)]).then(&tlm);
                    tm = tlm;
                }
                "Tm" => {
                    tlm = Xf([f(0), f(1), f(2), f(3), f(4), f(5)]);
                    tm = tlm;
                }
                "T*" => {
                    tlm = Xf([1.0, 0.0, 0.0, 1.0, 0.0, -leading]).then(&tlm);
                    tm = tlm;
                }
                "Tj" | "TJ" | "'" | "\"" => {
                    if matches!(op.operator.as_str(), "'" | "\"") {
                        tlm = Xf([1.0, 0.0, 0.0, 1.0, 0.0, -leading]).then(&tlm);
                        tm = tlm;
                    }
                    let mut raw: Vec<u8> = Vec::new();
                    let push = |o: &Object, raw: &mut Vec<u8>| {
                        if let Object::String(b, _) = o {
                            raw.extend_from_slice(b);
                        }
                    };
                    match op.operator.as_str() {
                        "TJ" => {
                            if let Some(Object::Array(items)) = a.first() {
                                for it in items {
                                    push(it, &mut raw);
                                }
                            }
                        }
                        "\"" => {
                            if let Some(o) = a.get(2) {
                                push(o, &mut raw);
                            }
                        }
                        _ => {
                            if let Some(o) = a.first() {
                                push(o, &mut raw);
                            }
                        }
                    }
                    let text = match font_key.and_then(|id| self.fonts.get(&id)) {
                        Some(font) => font.decode(&raw),
                        None => raw.iter().map(|&b| b as char).collect(),
                    };
                    let trm = tm.then(&ctm);
                    let h = size * trm.y_scale();
                    let at = trm.apply(Point::default());
                    let clean: String = text.chars().filter(|c| !c.is_control()).collect();
                    if !clean.trim().is_empty() {
                        self.sk.texts.push(Text { at, s: clean.trim().to_string(), h });
                    }
                    // advance roughly by the text width so the next run starts after it
                    let n = text.chars().count() as f64;
                    tm = Xf([1.0, 0.0, 0.0, 1.0, 0.55 * size * n, 0.0]).then(&tm);
                }
                "BDC" => {
                    let is_oc = a.first().and_then(name) == Some(b"OC");
                    let layer_name = if is_oc {
                        let props = match a.get(1) {
                            Some(Object::Name(n)) => get(doc, res, b"Properties").and_then(|o| dict(doc, o)).and_then(|p| p.get(n).ok()).and_then(|o| dict(doc, o)),
                            Some(o) => dict(doc, o),
                            None => None,
                        };
                        props.and_then(|d| get(doc, d, b"Name")).and_then(|o| match o {
                            Object::String(b, _) => Some(decode_pdf_string(b)),
                            _ => None,
                        })
                    } else {
                        None
                    };
                    if layer_name.is_some() {
                        self.layered = true;
                    }
                    layers.push(layer_name);
                }
                "BMC" => layers.push(None),
                "EMC" => {
                    layers.pop();
                }
                "Do" => {
                    let Some(n) = a.first().and_then(name) else { continue };
                    let Some(xobjs) = get(doc, res, b"XObject").and_then(|o| dict(doc, o)) else { continue };
                    let Some(Object::Reference(id)) = xobjs.get(n).ok() else { continue };
                    let Ok(Object::Stream(st)) = doc.get_object(*id) else { continue };
                    match get(doc, &st.dict, b"Subtype").and_then(name) {
                        Some(b"Image") => {
                            let (o, x, y) = (ctm.apply(Point::default()), ctm.apply(Point::new(1.0, 0.0)), ctm.apply(Point::new(0.0, 1.0)));
                            self.images.push((o.dist(x) * o.dist(y), *id));
                        }
                        Some(b"Form") if depth < 12 => {
                            let m = match get(doc, &st.dict, b"Matrix") {
                                Some(Object::Array(v)) if v.len() == 6 => Xf([num(&v[0]).unwrap_or(1.0), num(&v[1]).unwrap_or(0.0), num(&v[2]).unwrap_or(0.0), num(&v[3]).unwrap_or(1.0), num(&v[4]).unwrap_or(0.0), num(&v[5]).unwrap_or(0.0)]),
                                _ => Xf::ID,
                            };
                            let inner_res = get(doc, &st.dict, b"Resources").and_then(|o| dict(doc, o)).cloned().unwrap_or_else(|| res.clone());
                            let data = st.decompressed_content_with_limit(MAX_CONTENT).unwrap_or_else(|_| st.content.clone());
                            // a form drawn inside an optional-content group keeps that layer
                            let mut inner = PageReader::new(doc, self.page);
                            inner.fonts = std::mem::take(&mut self.fonts);
                            inner.style0 = gs;
                            inner.run(&data, &inner_res, m.then(&ctm), depth + 1, ops_left);
                            inner.drop_inner_fill_edges();
                            self.fonts = std::mem::take(&mut inner.fonts);
                            self.layered |= inner.layered;
                            self.images.extend(inner.images);
                            let outer = oc_layer.clone();
                            let key_of = |l: String| if is_pen_layer(&l) { outer.clone().unwrap_or(l) } else { l };
                            for (l, v) in inner.sk.segs {
                                self.sk.segs.entry(key_of(l)).or_default().extend(v);
                            }
                            for (l, pts) in inner.sk.closed {
                                self.sk.closed.push((key_of(l), pts));
                            }
                            for (l, pts) in inner.sk.fills {
                                self.sk.fills.push((key_of(l), pts));
                            }
                            for (l, n) in inner.sk.layer_count {
                                let key = key_of(l);
                                *self.sk.layer_count.entry(key).or_default() += n;
                            }
                            self.sk.texts.extend(inner.sk.texts);
                            self.sk.hints.extend(inner.sk.hints);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }
}

fn decode_pdf_string(b: &[u8]) -> String {
    if b.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = b[2..].chunks(2).filter(|c| c.len() == 2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&units)
    } else {
        b.iter().map(|&c| c as char).collect()
    }
}

/// The scanned picture as a JPEG or PNG file.
fn extract_image(doc: &Document, id: ObjectId) -> Result<(Vec<u8>, &'static str, u32, u32), String> {
    let Ok(Object::Stream(st)) = doc.get_object(id) else { return Err("the scanned image could not be read".into()) };
    let w = get(doc, &st.dict, b"Width").and_then(num).unwrap_or(0.0) as u32;
    let h = get(doc, &st.dict, b"Height").and_then(num).unwrap_or(0.0) as u32;
    let filters: Vec<Vec<u8>> = match get(doc, &st.dict, b"Filter") {
        Some(Object::Name(n)) => vec![n.clone()],
        Some(Object::Array(v)) => v.iter().filter_map(|o| name(o).map(<[u8]>::to_vec)).collect(),
        _ => vec![],
    };
    if filters.last().is_some_and(|f| f == b"DCTDecode") && filters.len() == 1 {
        return Ok((st.content.clone(), "jpg", w, h));
    }
    let unsupported = filters.iter().find(|f| matches!(f.as_slice(), b"JBIG2Decode" | b"CCITTFaxDecode" | b"JPXDecode" | b"DCTDecode"));
    if let Some(f) = unsupported {
        return Err(format!(
            "This PDF is a scanned picture stored as {} – save the page as a PNG or JPG image (any PDF viewer can export it) and upload that.",
            String::from_utf8_lossy(f)
        ));
    }
    let data = st.decompressed_content_with_limit(256 << 20).map_err(|e| format!("the scanned image could not be read: {e}"))?;
    let bpc = get(doc, &st.dict, b"BitsPerComponent").and_then(num).unwrap_or(8.0) as u8;
    // Palette images ([/Indexed base hival lookup]) map straight onto an indexed PNG.
    if let Some(Object::Array(cs)) = get(doc, &st.dict, b"ColorSpace") {
        if cs.first().and_then(name) == Some(b"Indexed") && cs.len() == 4 {
            let base_gray = matches!(deref(doc, &cs[1]), Object::Name(n) if n == b"DeviceGray" || n == b"CalGray");
            let lookup: Vec<u8> = match deref(doc, &cs[3]) {
                Object::String(b, _) => b.clone(),
                Object::Stream(s) => s.decompressed_content_with_limit(1 << 16).unwrap_or_else(|_| s.content.clone()),
                _ => Vec::new(),
            };
            let palette: Vec<u8> = if base_gray { lookup.iter().flat_map(|g| [*g, *g, *g]).collect() } else { lookup };
            let depth = match bpc {
                1 => png::BitDepth::One,
                2 => png::BitDepth::Two,
                4 => png::BitDepth::Four,
                8 => png::BitDepth::Eight,
                _ => return Err("This PDF is a scanned picture in a format that cannot be read – save the page as a PNG or JPG image and upload that.".into()),
            };
            if palette.len() < 3 || !matches!(deref(doc, &cs[1]), Object::Name(n) if n == b"DeviceRGB" || n == b"CalRGB" || n == b"DeviceGray" || n == b"CalGray") {
                return Err("This PDF is a scanned picture in a colour format that cannot be read – save the page as a PNG or JPG image and upload that.".into());
            }
            let (w, h) = (w.max(1), h.max(1));
            let mut out = Vec::new();
            {
                let mut enc = png::Encoder::new(&mut out, w, h);
                enc.set_color(png::ColorType::Indexed);
                enc.set_depth(depth);
                enc.set_palette(palette[..palette.len() / 3 * 3].to_vec());
                let mut wr = enc.write_header().map_err(|e| e.to_string())?;
                wr.write_image_data(&data).map_err(|e| format!("the scanned image could not be converted: {e}"))?;
            }
            return Ok((out, "png", w, h));
        }
    }
    let comps = match get(doc, &st.dict, b"ColorSpace") {
        Some(Object::Name(n)) if n == b"DeviceRGB" || n == b"CalRGB" => 3,
        Some(Object::Name(n)) if n == b"DeviceGray" || n == b"CalGray" => 1,
        Some(Object::Name(n)) if n == b"DeviceCMYK" => 4,
        Some(Object::Array(v)) if v.first().and_then(name) == Some(b"ICCBased") => v.get(1).and_then(|o| dict(doc, o)).and_then(|d| get(doc, d, b"N")).and_then(num).unwrap_or(3.0) as usize,
        _ if get(doc, &st.dict, b"ImageMask").is_some() => 1,
        _ => return Err("This PDF is a scanned picture in a colour format that cannot be read – save the page as a PNG or JPG image and upload that.".into()),
    };
    let (w, h) = (w.max(1), h.max(1));
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        let (ct, bits, pixels): (png::ColorType, png::BitDepth, Vec<u8>) = match (comps, bpc) {
            (1, 1) => (png::ColorType::Grayscale, png::BitDepth::One, data),
            (1, 8) => (png::ColorType::Grayscale, png::BitDepth::Eight, data),
            (3, 8) => (png::ColorType::Rgb, png::BitDepth::Eight, data),
            (4, 8) => {
                // CMYK → RGB
                let rgb = data.chunks(4).flat_map(|p| {
                    let k = 255 - p.get(3).copied().unwrap_or(0) as u16;
                    [0, 1, 2].map(|i| ((255 - p.get(i).copied().unwrap_or(0) as u16) * k / 255) as u8)
                });
                (png::ColorType::Rgb, png::BitDepth::Eight, rgb.collect())
            }
            _ => return Err("This PDF is a scanned picture in a format that cannot be read – save the page as a PNG or JPG image and upload that.".into()),
        };
        enc.set_color(ct);
        enc.set_depth(bits);
        let mut wr = enc.write_header().map_err(|e| e.to_string())?;
        wr.write_image_data(&pixels).map_err(|e| format!("the scanned image could not be converted: {e}"))?;
    }
    Ok((out, "png", w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_drawing_lengths() {
        let close = |a: Option<f64>, b: f64| a.is_some_and(|a| (a - b).abs() < 1e-6);
        assert!(close(parse_length("12'6\""), 3.81));
        assert!(close(parse_length("12'-6\""), 3.81));
        assert!(close(parse_length("3'4 1/2\""), (40.5) * 0.0254));
        assert!(close(parse_length("11'"), 11.0 * 0.3048));
        assert!(close(parse_length("3000"), 3.0));
        assert_eq!(parse_length("11'6\"X12'6\""), None);
        assert_eq!(parse_length("D1"), None);
        assert_eq!(parse_length("45"), None);
    }

    #[test]
    fn reads_scale_notes() {
        let t = |s: &str| Text { at: Point::default(), s: s.into(), h: 1.0 };
        assert_eq!(scale_from_note(&[t("SCALE 1:100")]), Some(100.0));
        assert_eq!(scale_from_note(&[t("Scale - 1 : 50")]), Some(50.0));
        assert_eq!(scale_from_note(&[t("1/8\" = 1'-0\"")]), Some(96.0));
        assert_eq!(scale_from_note(&[t("21:30 hrs")]), None);
    }

    #[test]
    fn cmap_ranges_and_chars() {
        let mut m = HashMap::new();
        parse_cmap("2 beginbfchar\n<0003> <0020>\n<0024><0041>\nendbfchar\n1 beginbfrange\n<0026> <0028> <0043>\nendbfrange", &mut m);
        assert_eq!(m.get(&3).map(String::as_str), Some(" "));
        assert_eq!(m.get(&0x24).map(String::as_str), Some("A"));
        assert_eq!(m.get(&0x28).map(String::as_str), Some("E"));
    }
}
