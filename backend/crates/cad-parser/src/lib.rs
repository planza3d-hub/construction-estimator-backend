//! CAD parser service – imports architectural floor plans from DXF (and DWG
//! via a converter, and vector PDF) into canonical [`geometry::FloorPlan`]s.
//!
//! Pipeline:
//! 1. read the file into a format-neutral *sketch* (segments per layer, texts,
//!    door/window markers), expanding blocks; detect the unit / scale;
//! 2. find the wall layers by *shape* – layers whose lines come in parallel
//!    pairs 60–620 mm apart – not only by name (layers named "wall" often hold
//!    hatching or hanger symbols, and real walls sit on layers like "wl");
//! 3. split the file into separate drawings (floors, copies, options) and
//!    drop strays far away (title blocks, stray points);
//! 4. per drawing: pair faces into centre-line walls, bridge gaps (openings),
//!    snap junctions, drop isolated bits (furniture), classify openings from
//!    blocks / door swings / window lines, columns, rooms named from labels,
//!    external walls from rooms;
//! 5. drawings that are the same layout are imported once; different ones
//!    become separate floors, named and ordered from titles such as
//!    "GROUND FLOOR PLAN" / "TYPICAL FLOOR (1ST TO 4TH)".
//!
//! The result is a *draft* for human review in the plan editor.

pub mod dwg;
mod layout;
pub mod pdf;
mod sketch;
mod walls;

pub use dwg::{DwgConverter, is_dwg};
pub use pdf::{PdfImport, import_pdf, is_pdf};

use std::collections::BTreeMap;
use std::io::Cursor;

use dxf::enums::Units;
use geometry::{Column, FloorPlan, Opening, OpeningKind, PlanSource, Point, RoomKind, SourceKind, Wall, WallKind, detect_rooms};
use serde::{Deserialize, Serialize};
use shared::Issue;

use sketch::{Sketch, Text};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerRole {
    Wall,
    Door,
    Window,
    Column,
    Room,
    Text,
    Ignored,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayerInfo {
    pub name: String,
    pub entities: usize,
    pub role: LayerRole,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrawingStatus {
    /// Imported as a floor plan.
    Imported,
    /// Same layout as another drawing (a copy) – not imported twice.
    Duplicate,
    /// No rooms could be formed (elevation, section, detail, key plan).
    NotFloorPlan,
    /// The user asked for another drawing.
    NotSelected,
}

/// One separate drawing found in the file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DrawingInfo {
    /// 1-based, in reading order (pages, then top-to-bottom, left-to-right).
    pub index: usize,
    pub label: Option<String>,
    pub width_m: f64,
    pub depth_m: f64,
    pub status: DrawingStatus,
    pub duplicate_of: Option<usize>,
    /// Floor level from the title (0 = ground, -1 = basement, 99 = terrace).
    pub floor_level: Option<i32>,
    pub rooms: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportReport {
    pub detected_unit: String,
    pub scale_to_m: f64,
    pub walls: usize,
    pub openings: usize,
    pub rooms: usize,
    pub columns: usize,
    pub layers: Vec<LayerInfo>,
    pub issues: Vec<Issue>,
    /// Every drawing found in the file.
    #[serde(default)]
    pub drawings: Vec<DrawingInfo>,
    /// The drawing this plan came from (index into `drawings`, 1-based).
    #[serde(default)]
    pub drawing: Option<usize>,
}

/// Layer-name patterns (case-insensitive "contains"); configurable per client.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayerMapping {
    pub wall: Vec<String>,
    pub door: Vec<String>,
    pub window: Vec<String>,
    pub column: Vec<String>,
    pub room: Vec<String>,
}

impl Default for LayerMapping {
    fn default() -> Self {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect();
        Self {
            wall: v(&["WALL", "A-WALL", "MASONRY", "BRICK", "BLOCKWORK"]),
            door: v(&["DOOR", "A-DOOR"]),
            window: v(&["WIN", "WINDOW", "GLAZ", "A-GLAZ", "VENT"]),
            column: v(&["COL", "COLUMN", "S-COLS", "PILLAR"]),
            room: v(&["ROOM", "AREA-IDEN", "A-AREA", "SPACE", "ROOM-NAME"]),
        }
    }
}

impl LayerMapping {
    fn role(&self, layer: &str) -> Option<LayerRole> {
        let l = layer.to_ascii_uppercase();
        let hit = |pats: &Vec<String>| pats.iter().any(|p| l.contains(&p.to_ascii_uppercase()));
        if hit(&self.column) {
            Some(LayerRole::Column)
        } else if hit(&self.door) {
            Some(LayerRole::Door)
        } else if hit(&self.window) {
            Some(LayerRole::Window)
        } else if hit(&self.wall) {
            Some(LayerRole::Wall)
        } else if hit(&self.room) {
            Some(LayerRole::Room)
        } else {
            None
        }
    }
}

/// Layers that never hold walls, whatever their geometry looks like.
fn is_annotation_layer(layer: &str) -> bool {
    let l = layer.to_ascii_uppercase();
    [
        "DIM", "TEXT", "HATCH", "FURN", "FURNITURE", "TITLE", "TIT-", "BORDER", "FRAME", "SHEET", "VIEWPORT", "VPORT", "DEFPOINTS", "GRID", "ELEC", "PLUMB", "SANIT", "LIGHT", "ASHADE", "ANNO",
        "TREE", "PLANT", "LANDSC", "CAR", "NORTH", "SYMB", "TAG", "LEADER", "AXIS", "CENTER", "CENTRE", "FLOORING", "TILE", "PATTERN",
    ]
    .iter()
    .any(|k| l.contains(k))
        // short words: "Fur", "MOBILIARIO" (furniture)
        || l.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| matches!(w, "FUR" | "FF") || w.starts_with("MOBILI") || w.starts_with("MUEBLE"))
}

#[derive(Debug, Clone, Default)]
pub struct ImportOptions {
    pub plan_id: String,
    pub name: String,
    pub levels: u32,
    /// Force the unit: "mm", "cm", "m", "in", "ft".
    pub unit: Option<String>,
    /// PDF only: force the drawing scale (the N of 1:N).
    pub scale: Option<f64>,
    /// Import only this drawing (1-based index into the report's `drawings`).
    pub part: Option<usize>,
    pub mapping: LayerMapping,
    pub file_id: Option<String>,
    pub file_name: Option<String>,
}

/// A segment in plan metres.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Seg {
    pub a: Point,
    pub b: Point,
}

fn unit_scale(u: &str) -> Option<f64> {
    Some(match u.to_ascii_lowercase().as_str() {
        "mm" | "millimeters" | "millimetres" => 0.001,
        "cm" | "centimeters" | "centimetres" => 0.01,
        "m" | "meters" | "metres" => 1.0,
        "in" | "inch" | "inches" => 0.0254,
        "ft" | "feet" | "foot" => 0.3048,
        _ => return None,
    })
}

/// Remove the `THUMBNAILIMAGE` section (a preview bitmap) from an ASCII DXF.
/// It carries no geometry, and empty or unusual previews – which converters
/// such as LibreDWG write – make the DXF reader fail. Works on group-code
/// pairs, so a text entity that happens to contain the word is untouched.
/// Returns `None` when there is nothing to remove (or for binary DXF).
pub(crate) fn strip_thumbnail(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.starts_with(b"AutoCAD Binary DXF") || !bytes.windows(14).any(|w| w == b"THUMBNAILIMAGE") {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let val = |i: usize| lines.get(i).map(|l| l.trim()).unwrap_or("");
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let mut removed = false;
    while i < lines.len() {
        // A section header is the pairs (0, SECTION) (2, <name>).
        if i + 3 < lines.len() && val(i) == "0" && val(i + 1) == "SECTION" && val(i + 2) == "2" && val(i + 3) == "THUMBNAILIMAGE" {
            let mut j = i + 4;
            while j + 1 < lines.len() && !(val(j) == "0" && val(j + 1) == "ENDSEC") {
                j += 2;
            }
            i = (j + 2).min(lines.len());
            removed = true;
            continue;
        }
        out.push_str(lines[i]);
        if i + 1 < lines.len() {
            out.push_str(lines[i + 1]);
        }
        i += 2;
    }
    removed.then(|| out.into_bytes())
}

/// Parse DXF bytes into a draft floor plan: the first floor found. See
/// [`import_dxf_all`] for files holding several floors.
pub fn import_dxf(bytes: &[u8], opts: &ImportOptions) -> Result<(FloorPlan, ImportReport), String> {
    import_dxf_all(bytes, opts)?.into_iter().next().ok_or_else(|| "no floor plan found in the drawing".into())
}

/// Parse DXF bytes (ASCII or binary) into one draft plan per floor.
pub fn import_dxf_all(bytes: &[u8], opts: &ImportOptions) -> Result<Vec<(FloorPlan, ImportReport)>, String> {
    if dwg::is_dwg(bytes) {
        return Err("This is a DWG file; it must be converted to DXF before import (see DwgConverter).".into());
    }
    let cleaned = strip_thumbnail(bytes);
    let drawing = dxf::Drawing::load(&mut Cursor::new(cleaned.as_deref().unwrap_or(bytes))).map_err(|e| format!("could not read DXF: {e}"))?;
    let mut issues = Vec::new();
    let sk = sketch::from_dxf(&drawing, &opts.mapping);

    let (unit_label, scale) = match opts.unit.as_deref().and_then(|u| unit_scale(u).map(|s| (u.to_string(), s))) {
        Some(x) => x,
        None => match drawing.header.default_drawing_units {
            Units::Millimeters => ("mm".into(), 0.001),
            Units::Centimeters => ("cm".into(), 0.01),
            Units::Meters => ("m".into(), 1.0),
            Units::Inches => ("in".into(), 0.0254),
            Units::Feet => ("ft".into(), 0.3048),
            _ => {
                let span = sk.core_span();
                let guess = if span > 2000.0 {
                    ("mm", 0.001)
                } else if span > 300.0 {
                    ("cm", 0.01)
                } else {
                    ("m", 1.0)
                };
                issues.push(Issue::warn(
                    "import.unit_guessed",
                    format!("Drawing unit not set ($INSUNITS) – guessed '{}' from the drawing size. Re-import with the correct unit if dimensions look wrong.", guess.0),
                ));
                (guess.0.to_string(), guess.1)
            }
        },
    };
    build(sk, scale, &unit_label, issues, opts, SourceKind::Dxf, true)
}

// ───────────────────────── shared build ─────────────────────────

/// Title of a drawing ("GROUND FLOOR PLAN") and the floor it denotes.
fn floor_title(s: &str) -> Option<(Option<i32>, Option<u32>)> {
    let u = s.to_ascii_uppercase().replace(['\n', '_'], " ");
    let is_title = ["FLOOR", "PLAN", "LAYOUT", "LEVEL", "BASEMENT", "STILT", "TERRACE", "ROOF", "PARKING", "CELLAR", "MEZZANINE", "UNIT", "FLAT", "APARTMENT", "VILLA", "TOWER", "BLOCK", "WING"].iter().any(|k| u.contains(k));
    if !is_title || u.len() > 80 {
        return None;
    }
    let words: Vec<&str> = u.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let ordinal = |w: &str| -> Option<i32> {
        const NAMES: [&str; 12] = ["GROUND", "FIRST", "SECOND", "THIRD", "FOURTH", "FIFTH", "SIXTH", "SEVENTH", "EIGHTH", "NINTH", "TENTH", "ELEVENTH"];
        if let Some(i) = NAMES.iter().position(|n| *n == w) {
            return Some(i as i32);
        }
        let digits: String = w.chars().take_while(|c| c.is_ascii_digit()).collect();
        let rest = &w[digits.len()..];
        (!digits.is_empty() && ["ST", "ND", "RD", "TH"].contains(&rest)).then(|| digits.parse().ok()).flatten()
    };
    let ords: Vec<i32> = words.iter().filter_map(|w| ordinal(w)).collect();
    let level = if u.contains("BASEMENT") || u.contains("CELLAR") {
        Some(-1)
    } else if u.contains("STILT") || u.contains("PARKING") && !u.contains("FLOOR") {
        Some(0)
    } else if u.contains("TERRACE") || u.contains("ROOF") {
        Some(99)
    } else {
        ords.first().copied()
    };
    // "TYPICAL FLOOR PLAN (1ST TO 4TH)" → 4 storeys of this plan
    let levels = (u.contains("TYPICAL") && ords.len() >= 2).then(|| (ords[ords.len() - 1] - ords[0] + 1).clamp(1, 200) as u32);
    Some((level, levels))
}

fn tidy_title(s: &str) -> String {
    let one_line = s.split_whitespace().collect::<Vec<_>>().join(" ");
    // drop a "Title:" / "Drawing title -" lead-in: "TITLE: GROUND FLOOR PLAN" → "Ground Floor Plan"
    let upper = one_line.to_ascii_uppercase();
    let body = ["DRAWING TITLE", "TITLE"]
        .iter()
        .find_map(|k| upper.starts_with(k).then(|| one_line[k.len()..].trim_start_matches([':', '-', ' ', '.']).to_string()))
        .filter(|b| !b.is_empty())
        .unwrap_or(one_line);
    body.split(' ')
        .map(|w| {
            let lower = w.to_lowercase();
            let mut c = lower.chars();
            match c.next() {
                // every word in title case, whatever case it was written in
                Some(f) if w.chars().any(|ch| ch.is_alphabetic()) => f.to_uppercase().collect::<String>() + c.as_str(),
                _ => w.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

struct Built {
    plan: FloorPlan,
    /// Lines on the wall layers that are not wall faces.
    leftover: Vec<Seg>,
    /// Room types are guesses, not read from the drawing.
    guessed: bool,
    issues: Vec<Issue>,
}

/// Turn a sketch (drawing units) into floor plans.
/// Wall layers of one sheet (segments in metres): the most wall-like layer,
/// plus others that are nearly as wall-like and run the same way (hatching,
/// drawn at an angle, is left out). Also returns wall-named layers not used.
pub(crate) fn choose_wall_layers<'a>(layer_segs: &BTreeMap<&'a str, Vec<Seg>>, opts: &ImportOptions) -> (Vec<&'a str>, Vec<&'a str>) {
    let mut scored: Vec<(&str, layout::WallScore, bool)> = Vec::new();
    for (name, segs) in layer_segs {
        let role = opts.mapping.role(name);
        if matches!(role, Some(LayerRole::Door | LayerRole::Window | LayerRole::Column)) || is_annotation_layer(name) || segs.is_empty() {
            continue;
        }
        scored.push((name, layout::wall_score(segs), role == Some(LayerRole::Wall)));
    }
    let wall_like = |s: &layout::WallScore| s.is_wall_like();
    // the lead layer: most paired length running square (hatching and furniture
    // drawn at angles lose), a wall-named layer first when it is a real one
    let square = |name: &str| {
        let segs = &layer_segs[name];
        layout::axis_share(segs, layout::main_axis(segs))
    };
    let weight = |s: &(&str, layout::WallScore, bool)| s.1.paired * square(s.0);
    let top = scored.iter().filter(|s| wall_like(&s.1)).map(weight).fold(0.0, f64::max);
    let lead = scored
        .iter()
        .filter(|s| wall_like(&s.1) && s.2 && weight(s) >= 0.2 * top)
        .max_by(|a, b| weight(a).partial_cmp(&weight(b)).unwrap())
        .or_else(|| scored.iter().filter(|s| wall_like(&s.1)).max_by(|a, b| weight(a).partial_cmp(&weight(b)).unwrap()))
        .map(|s| s.0);
    let mut chosen: Vec<&str> = Vec::new();
    if let Some(lead) = lead {
        let best = scored.iter().find(|s| s.0 == lead).unwrap().1.paired;
        let axis = layout::main_axis(&layer_segs[lead]);
        for (name, s, named) in &scored {
            let share = layout::axis_share(&layer_segs[name], axis);
            let ok = *name == lead || (wall_like(s) && s.paired >= if *named { 0.1 } else { 0.25 } * best && share >= 0.6 && (*named || layout::small_object_share(&layer_segs[name]) < 0.5));
            if std::env::var_os("IMPORT_DEBUG").is_some() {
                let objects = layout::small_object_share(&layer_segs[name]);
                eprintln!("layer {name:40} total {:8.1} paired {:8.1} ratio {:.2} axis {share:.2} objects {objects:.2} named {named} -> {ok}", s.total, s.paired, s.ratio());
            }
            if ok {
                chosen.push(name);
            }
        }
    }
    if chosen.is_empty() {
        // Nothing looks like double-line walls: fall back to wall-named layers
        // (single-line walls), else the layer with the most paired faces.
        chosen = scored.iter().filter(|s| s.2).map(|s| s.0).collect();
        if chosen.is_empty() {
            if let Some(b) = scored.iter().filter(|s| s.1.paired >= 3.0).max_by(|a, b| a.1.paired.partial_cmp(&b.1.paired).unwrap()) {
                chosen.push(b.0);
            }
        }
    }
    let unused = scored.iter().filter(|s| s.2 && !chosen.contains(&s.0)).map(|s| s.0).collect();
    (chosen, unused)
}

/// Filled shapes of PDF fill layers, with touching pieces of the same colour
/// merged (a solid hatch is exported as triangles): each as its bounding box
/// when the pieces fill it, else as drawn.
fn solid_boxes(closed: &[(String, Vec<Point>)]) -> Vec<Vec<Point>> {
    let bbox = |pts: &[Point]| {
        let (x0, x1) = pts.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.x), b.max(p.x)));
        let (y0, y1) = pts.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.y), b.max(p.y)));
        (x0, y0, x1, y1)
    };
    let area = |pts: &[Point]| pts.iter().zip(pts.iter().cycle().skip(1)).map(|(a, b)| a.x * b.y - b.x * a.y).sum::<f64>().abs() / 2.0;
    let pieces: Vec<(&str, (f64, f64, f64, f64), f64)> = closed
        .iter()
        .filter(|(_, pts)| pts.len() >= 3)
        .map(|(l, pts)| (l.as_str(), bbox(pts), area(pts)))
        .filter(|(_, b, _)| (b.2 - b.0).max(b.3 - b.1) <= 1.0)
        .collect();
    // group pieces whose boxes touch (sorted sweep on x keeps this fast)
    let mut order: Vec<usize> = (0..pieces.len()).collect();
    order.sort_by(|&i, &j| pieces[i].1.0.partial_cmp(&pieces[j].1.0).unwrap());
    let mut parent: Vec<usize> = (0..pieces.len()).collect();
    fn find(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    let e = 0.01;
    for (k, &i) in order.iter().enumerate() {
        for &j in &order[k + 1..] {
            let (a, b) = (pieces[i].1, pieces[j].1);
            if b.0 > a.2 + e {
                break;
            }
            if pieces[i].0 == pieces[j].0 && b.1 <= a.3 + e && a.1 <= b.3 + e {
                let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
                if ri != rj {
                    parent[ri] = rj;
                }
            }
        }
    }
    let mut groups: std::collections::HashMap<usize, ((f64, f64, f64, f64), f64)> = std::collections::HashMap::new();
    for i in 0..pieces.len() {
        let r = find(&mut parent, i);
        let g = groups.entry(r).or_insert(((f64::MAX, f64::MAX, f64::MIN, f64::MIN), 0.0));
        let b = pieces[i].1;
        g.0 = (g.0.0.min(b.0), g.0.1.min(b.1), g.0.2.max(b.2), g.0.3.max(b.3));
        g.1 += pieces[i].2;
    }
    groups
        .into_values()
        .filter(|((x0, y0, x1, y1), a)| *a >= 0.85 * (x1 - x0) * (y1 - y0))
        .map(|((x0, y0, x1, y1), _)| vec![Point::new(x0, y0), Point::new(x1, y0), Point::new(x1, y1), Point::new(x0, y1)])
        .collect()
}

/// A room label without the size run into it: "TOILET6' X" → "TOILET",
/// "KITCHEN 8'6\"X7'" → "KITCHEN".
fn room_name(s: &str) -> String {
    let s = s.trim();
    let Some(q) = s.find(['\'', '"', '′', '″']) else { return s.to_string() };
    s[..q].trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-' || c.is_whitespace()).trim().to_string()
}

/// A column-sized rectangle (metres): sides 0.15–0.9 m, nearly fills its box.
fn is_column_box(pts: &[Point]) -> bool {
    if !(4..=6).contains(&pts.len()) {
        return false;
    }
    let (x0, x1) = pts.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.x), b.max(p.x)));
    let (y0, y1) = pts.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.y), b.max(p.y)));
    let (w, h) = (x1 - x0, y1 - y0);
    let area = pts.iter().zip(pts.iter().cycle().skip(1)).map(|(a, b)| a.x * b.y - b.x * a.y).sum::<f64>().abs() / 2.0;
    (0.15..=0.9).contains(&w) && (0.15..=0.9).contains(&h) && w.max(h) <= 3.0 * w.min(h) && area >= 0.85 * w * h
}

/// Some wall face ends within 0.1 m of the outline's box.
fn near_walls(pts: &[Point], walls: &[Seg]) -> bool {
    let (x0, x1) = pts.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.x), b.max(p.x)));
    let (y0, y1) = pts.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.y), b.max(p.y)));
    let m = 0.1;
    walls.iter().flat_map(|s| [s.a, s.b]).any(|p| p.x >= x0 - m && p.x <= x1 + m && p.y >= y0 - m && p.y <= y1 + m)
}

/// Segments of a sketch per layer, in metres.
pub(crate) fn layer_segs_m(sk: &Sketch, scale: f64) -> BTreeMap<&str, Vec<Seg>> {
    let sc = |p: Point| Point::new(p.x * scale, p.y * scale);
    sk.segs.iter().map(|(l, v)| (l.as_str(), v.iter().map(|(a, b)| Seg { a: sc(*a), b: sc(*b) }).filter(|s| s.a.dist(s.b) > 0.02).collect())).collect()
}

/// Wall layers chosen sheet by sheet (each PDF page may draw walls differently),
/// wall-named layers not used, and the wall face segments (metres).
pub(crate) fn wall_faces<'a>(sk: &Sketch, layer_segs: &BTreeMap<&'a str, Vec<Seg>>, scale: f64, opts: &ImportOptions) -> (Vec<&'a str>, Vec<&'a str>, Vec<Seg>) {
    let sheets: Vec<(f64, f64)> = if sk.sheets.is_empty() { vec![(f64::MIN, f64::MAX)] } else { sk.sheets.iter().map(|(a, b)| (a * scale, b * scale)).collect() };
    let mut chosen: Vec<&str> = Vec::new();
    let mut named_unused: Vec<&str> = Vec::new();
    let mut wall_raw: Vec<Seg> = Vec::new();
    for &(x0, x1) in &sheets {
        let on_sheet = |s: &Seg| (x0..x1).contains(&((s.a.x + s.b.x) / 2.0));
        let sheet_segs: BTreeMap<&str, Vec<Seg>> = layer_segs.iter().map(|(l, v)| (*l, v.iter().filter(|s| on_sheet(s)).copied().collect::<Vec<_>>())).filter(|(_, v)| !v.is_empty()).collect();
        let (c, unused) = choose_wall_layers(&sheet_segs, opts);
        for l in c {
            wall_raw.extend(sheet_segs[l].iter().copied());
            if !chosen.contains(&l) {
                chosen.push(l);
            }
        }
        for l in unused {
            if !named_unused.contains(&l) {
                named_unused.push(l);
            }
        }
    }
    named_unused.retain(|l| !chosen.contains(l));
    (chosen, named_unused, wall_raw)
}

pub(crate) fn build(sk: Sketch, scale: f64, unit_label: &str, mut issues: Vec<Issue>, opts: &ImportOptions, kind: SourceKind, layered: bool) -> Result<Vec<(FloorPlan, ImportReport)>, String> {
    let sc = |p: Point| Point::new(p.x * scale, p.y * scale);

    // ── texts (one per line), hints, outlines in metres ──
    let mut texts: Vec<Text> = Vec::new();
    for t in &sk.texts {
        let h = t.h * scale;
        for (k, line) in t.s.lines().map(str::trim).filter(|l| !l.is_empty()).enumerate() {
            texts.push(Text { at: sc(t.at).sub(Point::new(0.0, k as f64 * h.max(0.1) * 1.4)), s: line.to_string(), h });
        }
    }
    let hints: Vec<(Point, LayerRole, f64, bool)> = sk
        .hints
        .iter()
        .map(|h| (sc(h.at), h.role, h.width * scale, h.from_arc))
        // a door swing is 0.5–1.4 m; other arcs are furniture or curved walls
        .filter(|h| !h.3 || (0.5..=1.4).contains(&h.2))
        .collect();
    let closed: Vec<(String, Vec<Point>)> = sk.closed.iter().map(|(l, pts)| (l.clone(), pts.iter().map(|p| sc(*p)).collect())).collect();
    let layer_segs = layer_segs_m(&sk, scale);

    // ── which layers hold walls: by geometry, helped by names; chosen per
    // sheet (PDF page), since each sheet may draw its walls differently ──
    let (chosen, named_unused, wall_raw) = wall_faces(&sk, &layer_segs, scale, opts);
    if !layered && chosen.iter().any(|l| pdf::is_pen_layer(l)) {
        let pens: Vec<String> = chosen.iter().map(|l| l.trim_start_matches("PDF ").to_string()).collect();
        issues.push(Issue::info("import.wall_pens", format!("Walls read from the line style{} {} (the PDF has no layers, so line colour and weight were used instead).", if pens.len() > 1 { "s" } else { "" }, pens.join(", "))));
    } else if layered && !chosen.is_empty() {
        let mut msg = format!("Walls read from layer{} {}", if chosen.len() > 1 { "s" } else { "" }, chosen.iter().map(|l| format!("'{l}'")).collect::<Vec<_>>().join(", "));
        if !named_unused.is_empty() {
            msg += &format!(
                "; layer{} {} named like walls but not drawn as walls (e.g. hatching or symbols) – ignored",
                if named_unused.len() > 1 { "s" } else { "" },
                named_unused.iter().map(|l| format!("'{l}'")).collect::<Vec<_>>().join(", ")
            );
        }
        issues.push(Issue::info("import.wall_layers", msg + "."));
    }
    let layers: Vec<LayerInfo> = sk
        .layer_count
        .iter()
        .map(|(name, n)| LayerInfo {
            name: name.clone(),
            entities: *n,
            role: if chosen.contains(&name.as_str()) {
                LayerRole::Wall
            } else {
                match opts.mapping.role(name) {
                    Some(LayerRole::Wall) | None => LayerRole::Ignored,
                    Some(r) => r,
                }
            },
        })
        .collect();

    // PDFs without layers: columns are small filled squares the wall lines stop
    // at. Their outlines join the walls (so rooms close) and they count as columns.
    let mut wall_raw = wall_raw;
    // filled shapes on wall layers are wall poché, not columns
    let fills: Vec<(String, Vec<Point>)> = sk
        .fills
        .iter()
        .filter(|(l, _)| opts.mapping.role(l) != Some(LayerRole::Wall) && !chosen.contains(&l.as_str()))
        .map(|(l, pts)| (l.clone(), pts.iter().map(|p| sc(*p)).collect()))
        .collect();
    let fill_columns: Vec<Vec<Point>> = solid_boxes(&fills).into_iter().filter(|pts| is_column_box(pts) && near_walls(pts, &wall_raw)).collect();
    for pts in &fill_columns {
        for k in 0..pts.len() {
            let (a, b) = (pts[k], pts[(k + 1) % pts.len()]);
            if a.dist(b) > 0.02 {
                wall_raw.push(Seg { a, b });
            }
        }
    }
    let wall_segs = layout::drop_stacks(layout::dedupe(wall_raw));
    if wall_segs.is_empty() {
        issues.push(Issue::error(
            "import.no_wall_layer",
            "No walls found: no layer has lines drawn as wall faces (pairs of parallel lines 60–620 mm apart), and no layer is named WALL / MASONRY / BRICK. Rename the wall layer, re-export, or trace the walls in the editor.",
        ));
    }

    // ── separate drawings ──
    // window and door lines bridge the wall gaps they fill, so a plan with wide
    // openings stays one drawing
    let links: Vec<Seg> = layer_segs
        .iter()
        .filter(|(l, _)| matches!(opts.mapping.role(l), Some(LayerRole::Window | LayerRole::Door)))
        .flat_map(|(_, v)| v.iter().copied())
        .filter(|s| s.a.dist(s.b) <= 3.0)
        .collect();
    let parts = layout::parts_linked(&wall_segs, &links, 1.5);
    let n = parts.len();
    let nearest_part = |p: Point, margin: f64| -> Option<usize> {
        parts
            .iter()
            .enumerate()
            .map(|(i, q)| {
                let dx = (q.lo.x - p.x).max(p.x - q.hi.x).max(0.0);
                let dy = (q.lo.y - p.y).max(p.y - q.hi.y).max(0.0);
                (i, dx.hypot(dy), q)
            })
            .filter(|(_, d, q)| *d <= margin.max(0.35 * (q.hi.x - q.lo.x).max(q.hi.y - q.lo.y)).min(margin * 4.0))
            .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap())
            .map(|(i, _, _)| i)
    };
    // titles: the tallest title-like text closest to each drawing
    let mut titles: Vec<Option<(String, f64, Option<i32>, Option<u32>)>> = vec![None; n];
    for t in &texts {
        let Some((level, levels)) = floor_title(&t.s) else { continue };
        if RoomKind::from_label(&t.s) != RoomKind::Other && level.is_none() {
            continue;
        }
        if let Some(i) = nearest_part(t.at, 4.0) {
            let better = titles[i].as_ref().is_none_or(|(_, h, lv, _)| (level.is_some() && lv.is_none()) || (level.is_some() == lv.is_some() && t.h > *h));
            if better {
                titles[i] = Some((t.s.clone(), t.h, level, levels));
            }
        }
    }
    let part_segs: Vec<Vec<Seg>> = parts.iter().map(|p| p.members.iter().map(|&i| wall_segs[i]).collect()).collect();
    let inside = |i: usize, p: Point| parts[i].contains(p, 1.0);
    let detail = |i: usize| -> usize {
        let labels = texts.iter().filter(|t| inside(i, t.at) && RoomKind::from_label(&t.s) != RoomKind::Other).count();
        let marks = hints.iter().filter(|h| inside(i, h.0)).count();
        labels * 2 + marks
    };
    // copies: the same layout, unless titled as different floors
    let mut dup_of: Vec<Option<usize>> = vec![None; n];
    for i in 0..n {
        if dup_of[i].is_some() {
            continue;
        }
        let mut group = vec![i];
        for j in (i + 1)..n {
            let lv = |k: usize| titles[k].as_ref().and_then(|t| t.2);
            let different_floors = matches!((lv(i), lv(j)), (Some(a), Some(b)) if a != b);
            if dup_of[j].is_none() && !different_floors && layout::same_layout(&part_segs[i], &part_segs[j]) {
                group.push(j);
            }
        }
        // keep the most detailed copy (room names, doors, windows)
        let rep = *group.iter().max_by_key(|&&k| (detail(k), std::cmp::Reverse(k))).unwrap();
        for &k in &group {
            if k != rep {
                dup_of[k] = Some(rep);
            }
        }
    }

    let selected: Vec<usize> = match opts.part {
        Some(k) if k >= 1 && k <= n => vec![k - 1],
        Some(k) => return Err(format!("drawing {k} not found – the file has {n} drawing{}", if n == 1 { "" } else { "s" })),
        None => (0..n).filter(|&i| dup_of[i].is_none()).collect(),
    };

    // ── build each selected drawing ──
    let mut built: Vec<(usize, Built)> = Vec::new();
    for &i in &selected {
        let segs = &part_segs[i];
        let t: Vec<&Text> = texts.iter().filter(|t| inside(i, t.at)).collect();
        let h: Vec<(Point, LayerRole, f64, bool)> = hints.iter().filter(|h| inside(i, h.0)).copied().collect();
        let c: Vec<&Vec<Point>> = closed
            .iter()
            .filter(|(l, _)| opts.mapping.role(l) == Some(LayerRole::Column))
            .map(|(_, p)| p)
            .chain(fill_columns.iter())
            .filter(|pts| pts.first().is_some_and(|p| inside(i, *p)))
            .collect();
        built.push((i, build_part(segs, &t, &h, &c, opts, kind, unit_label, layered)));
    }
    if parts.is_empty() {
        built.push((0, build_part(&[], &[], &[], &[], opts, kind, unit_label, layered)));
    }
    // A floor plan has rooms; when some drawings have *named* rooms, boxes
    // without names (title blocks, legends, details) do not count.
    let named = |b: &Built| if b.guessed { 0 } else { b.plan.rooms.iter().filter(|r| r.kind != RoomKind::Other).count() };
    let any_named = built.iter().any(|(_, b)| named(b) > 0);
    let any_rooms = built.iter().any(|(_, b)| !b.plan.rooms.is_empty());
    let mut status: Vec<DrawingStatus> = (0..n).map(|i| if dup_of[i].is_some() { DrawingStatus::Duplicate } else { DrawingStatus::NotSelected }).collect();
    // beam / slab / footing layouts form grids of "rooms" but have no doors or windows
    let most_openings = built.iter().map(|(_, b)| b.plan.openings.len()).max().unwrap_or(0);
    if opts.part.is_none() && any_rooms {
        built.retain(|(i, b)| {
            // (a parking / stilt floor also has few openings, but has a named room or two)
            let structural = most_openings >= 6 && b.plan.openings.len() <= 2 && named(b) == 0;
            let keep = !structural && if any_named { named(b) > 0 } else { !b.plan.rooms.is_empty() };
            if !keep && *i < n {
                status[*i] = DrawingStatus::NotFloorPlan;
            }
            keep
        });
    }
    for (i, _) in &built {
        if *i < n {
            status[*i] = DrawingStatus::Imported;
        }
    }
    // floors in building order when every imported drawing names its floor
    let level_of = |i: usize| titles.get(i).and_then(|t| t.as_ref()).and_then(|t| t.2);
    if built.iter().all(|(i, _)| level_of(*i).is_some()) {
        built.sort_by_key(|(i, _)| level_of(*i).unwrap());
    }
    let drawings: Vec<DrawingInfo> = parts
        .iter()
        .enumerate()
        .map(|(i, p)| DrawingInfo {
            index: i + 1,
            label: titles[i].as_ref().map(|t| tidy_title(&t.0)),
            width_m: ((p.hi.x - p.lo.x) * 100.0).round() / 100.0,
            depth_m: ((p.hi.y - p.lo.y) * 100.0).round() / 100.0,
            status: status[i],
            duplicate_of: dup_of[i].map(|k| k + 1),
            floor_level: level_of(i),
            rooms: built.iter().find(|(k, _)| *k == i).map(|(_, b)| b.plan.rooms.len()).unwrap_or(0),
        })
        .collect();

    if n > 1 {
        let imported = drawings.iter().filter(|d| d.status == DrawingStatus::Imported).count();
        let copies = drawings.iter().filter(|d| d.status == DrawingStatus::Duplicate).count();
        let other = drawings.iter().filter(|d| d.status == DrawingStatus::NotFloorPlan).count();
        let mut msg = format!("The file contains {n} separate drawings: imported {imported} as floor plan{}", if imported == 1 { "" } else { "s" });
        if copies > 0 {
            msg += &format!("; {copies} identical cop{} skipped", if copies == 1 { "y" } else { "ies" });
        }
        if other > 0 {
            msg += &format!("; {other} without rooms (elevation / section / detail) skipped");
        }
        issues.push(Issue::info("import.multiple_drawings", msg + ". Choose another drawing in the import report if needed."));
    }

    let multi = built.len() > 1;
    let out = built
        .into_iter()
        .enumerate()
        .map(|(k, (i, b))| {
            let mut plan = b.plan;
            let title = titles.get(i).and_then(|t| t.clone());
            if multi {
                plan.name = match &title {
                    Some((s, ..)) => tidy_title(s),
                    None => format!("{} – drawing {}", opts.name, i + 1),
                };
            }
            if let Some((_, _, _, Some(levels))) = title {
                plan.levels = levels;
            }
            let mut all = issues.clone();
            all.extend(b.issues);
            let report = ImportReport {
                detected_unit: unit_label.to_string(),
                scale_to_m: scale,
                walls: plan.walls.len(),
                openings: plan.openings.len(),
                rooms: plan.rooms.len(),
                columns: plan.columns.len(),
                layers: layers.clone(),
                issues: all,
                drawings: drawings.clone(),
                drawing: (i < n).then_some(i + 1),
            };
            let _ = k;
            (plan, report)
        })
        .collect();
    Ok(out)
}

/// Build a drawing, then try the lines that are not wall faces as balcony
/// edges: kept only where they close a new space outside the rooms already found.
fn build_part(segs: &[Seg], texts: &[&Text], hints: &[(Point, LayerRole, f64, bool)], cols: &[&Vec<Point>], opts: &ImportOptions, kind: SourceKind, unit_label: &str, layered: bool) -> Built {
    let base = build_once(segs, texts, hints, cols, &[], opts, kind, unit_label);
    if !layered || kind == SourceKind::Pdf || base.leftover.is_empty() || base.leftover.len() > 60 || base.plan.rooms.is_empty() {
        return base;
    }
    // an edge that stops at a column carries on through it
    let lines: Vec<Seg> = base
        .leftover
        .iter()
        .map(|s| {
            let through = |p: Point, from: Point| {
                let u = p.sub(from).unit();
                // already beside the wall it runs into
                let met = base.plan.walls.iter().any(|w| {
                    let (t, d) = geometry::primitives::project(p, w.start, w.end);
                    u.cross(w.dir()).abs() > 0.5 && d <= w.thickness / 2.0 + 0.1 && t >= -0.3 && t <= w.length() + 0.3
                });
                if met {
                    return p;
                }
                cols.iter().map(|c| bounds(c)).find(|(lo, hi)| p.x >= lo.x - 0.05 && p.x <= hi.x + 0.05 && p.y >= lo.y - 0.05 && p.y <= hi.y + 0.05).map_or(p, |(lo, hi)| {
                    let far = [lo, hi].iter().map(|q| q.sub(p).dot(u)).fold(0.0, f64::max);
                    p.add(u.scale(far))
                })
            };
            Seg { a: through(s.a, s.b), b: through(s.b, s.a) }
        })
        .collect();
    let with = build_once(segs, texts, hints, cols, &lines, opts, kind, unit_label);
    let new_rooms = |p: &FloorPlan| -> Vec<Vec<Point>> {
        p.rooms
            .iter()
            .filter(|r| {
                let c = geometry::primitives::centroid(&r.polygon);
                let (lo, hi) = bounds(&r.polygon);
                !base.plan.rooms.iter().any(|o| geometry::primitives::point_in_polygon(c, &o.polygon)) && (1.5..=40.0).contains(&r.area()) && (hi.x - lo.x).min(hi.y - lo.y) >= 0.7
            })
            .map(|r| r.polygon.clone())
            .collect()
    };
    let found = new_rooms(&with.plan);
    if found.is_empty() {
        return base;
    }
    // keep only the lines that bound one of the new spaces
    let used: Vec<Seg> = lines
        .iter()
        .filter(|s| {
            let on = |p: Point| found.iter().any(|poly| geometry::primitives::dist_to_polygon_boundary(p, poly) <= 0.2);
            let at = |k: f64| s.a.add(s.b.sub(s.a).scale(k));
            on(at(0.3)) && on(at(0.7)) || on(at(0.5)) && (on(at(0.25)) || on(at(0.75)))
        })
        .copied()
        .collect();
    let mut with = build_once(segs, texts, hints, cols, &used, opts, kind, unit_label);
    let extra = new_rooms(&with.plan).len();
    // The rooms found before must all still be there, unchanged.
    let intact = base.plan.rooms.iter().all(|r| with.plan.rooms.iter().any(|q| (q.area() - r.area()).abs() <= 0.05 * r.area() + 0.1 && geometry::primitives::centroid(&q.polygon).dist(geometry::primitives::centroid(&r.polygon)) < 0.3));
    if extra == 0 || !intact {
        return base;
    }
    with.issues.push(Issue::info("import.balconies", format!("{extra} balcony / utility space(s) read from single edge lines; the edge is taken as a 1.0 m high parapet – check in the editor.")));
    with
}

/// Doors, windows and balconies as seen from an opening: the room on each side.
fn sides<'a>(plan: &'a FloorPlan, o: &Opening) -> [Option<&'a geometry::Room>; 2] {
    let Some(w) = plan.walls.iter().find(|w| w.id == o.wall_id) else { return [None, None] };
    let (c, n) = (w.at(o.position), w.dir().perp().scale(w.thickness / 2.0 + 0.15));
    [c.add(n), c.sub(n)].map(|p| plan.rooms.iter().find(|r| geometry::primitives::point_in_polygon(p, &r.polygon)))
}

/// Windows drawn as two short lines across a wall whose faces run through.
fn tick_windows(segs: &[Seg], walls: &[Wall], taken: &[Opening], columns: &[&Vec<Point>]) -> Vec<(String, f64, f64)> {
    use geometry::primitives::project;
    let mut out = Vec::new();
    for w in walls {
        let u = w.dir();
        let mut ticks: Vec<f64> = segs
            .iter()
            .filter(|s| {
                let l = s.a.dist(s.b);
                (l - w.thickness).abs() <= 0.04 && u.dot(s.b.sub(s.a).unit()).abs() < 0.05
            })
            .filter_map(|s| {
                let (t, d) = project(s.a.add(s.b).scale(0.5), w.start, w.end);
                (d <= 0.04 && t > 0.0 && t < w.length()).then_some(t)
            })
            .collect();
        ticks.sort_by(f64::total_cmp);
        ticks.dedup_by(|a, b| (*a - *b).abs() < 0.04);
        let blocked = |lo: f64, hi: f64| {
            let c = w.at((lo + hi) / 2.0);
            taken.iter().any(|o| o.wall_id == w.id && o.position + o.width / 2.0 > lo - 0.05 && o.position - o.width / 2.0 < hi + 0.05)
                || walls.iter().filter(|o| o.id != w.id).any(|o| {
                    [o.start, o.end].iter().any(|p| {
                        let (t, d) = project(*p, w.start, w.end);
                        d <= w.thickness && t > lo + 0.02 && t < hi - 0.02
                    })
                })
                || columns.iter().any(|pts| {
                    let (a, b) = bounds(pts);
                    c.x >= a.x - 0.05 && c.x <= b.x + 0.05 && c.y >= a.y - 0.05 && c.y <= b.y + 0.05
                })
        };
        let mut k = 0;
        while k + 1 < ticks.len() {
            let (lo, hi) = (ticks[k], ticks[k + 1]);
            if (0.45..=3.0).contains(&(hi - lo)) && !blocked(lo, hi) {
                out.push((w.id.clone(), (lo + hi) / 2.0, hi - lo));
                k += 2;
            } else {
                k += 1;
            }
        }
    }
    out
}

/// Build one drawing's plan from its wall faces (metres).
fn build_once(segs: &[Seg], texts: &[&Text], hints: &[(Point, LayerRole, f64, bool)], cols: &[&Vec<Point>], rails: &[Seg], opts: &ImportOptions, kind: SourceKind, unit_label: &str) -> Built {
    let mut issues = Vec::new();
    let opening_points: Vec<(Point, LayerRole, f64)> = hints.iter().map(|h| (h.0, h.1, h.2)).collect();
    // The drawing marks no door anywhere: doors are plain gaps, also beside corners.
    let no_doors = !hints.iter().any(|h| h.1 == LayerRole::Door);
    let mut b = walls::build_walls(segs, &opening_points, no_doors, rails);

    // Window drawn as lines inside the opening pair up into a thin "wall" in the gap.
    let mut window_gap = vec![false; b.gaps.len()];
    let mut drop = vec![false; b.walls.len()];
    for (gi, g) in b.gaps.iter().enumerate() {
        let w = b.walls[g.wall];
        let u = w.b.sub(w.a).unit();
        for (k, p) in b.walls.iter().enumerate() {
            if k == g.wall || drop[k] || p.t >= w.t {
                continue;
            }
            let lp = p.a.dist(p.b);
            if lp > g.width + 0.1 || u.cross(p.b.sub(p.a).unit()).abs() > 0.05 {
                continue;
            }
            let mid = p.a.add(p.b).scale(0.5);
            let (t, d) = geometry::primitives::project(mid, w.a, w.b);
            if d <= w.t / 2.0 + 0.02 && (t - g.position).abs() <= g.width / 2.0 + 0.05 {
                drop[k] = true;
                window_gap[gi] = true;
            }
        }
    }
    // Isolated short bits (furniture, symbols) are not walls.
    let nw = b.walls.len();
    let mut comp: Vec<usize> = (0..nw).collect();
    fn root(c: &mut Vec<usize>, mut i: usize) -> usize {
        while c[i] != i {
            c[i] = c[c[i]];
            i = c[i];
        }
        i
    }
    for i in 0..nw {
        for j in (i + 1)..nw {
            if drop[i] || drop[j] {
                continue;
            }
            let (p, q) = (b.walls[i], b.walls[j]);
            let reach = (p.t + q.t) / 2.0 + 0.05;
            let near = [p.a, p.b].iter().any(|e| geometry::primitives::project(*e, q.a, q.b).1 <= reach && within(*e, q.a, q.b, reach))
                || [q.a, q.b].iter().any(|e| geometry::primitives::project(*e, p.a, p.b).1 <= reach && within(*e, p.a, p.b, reach));
            if near {
                let (ri, rj) = (root(&mut comp, i), root(&mut comp, j));
                comp[ri] = rj;
            }
        }
    }
    let mut comp_len: BTreeMap<usize, f64> = BTreeMap::new();
    let mut comp_longest: BTreeMap<usize, f64> = BTreeMap::new();
    for i in 0..nw {
        if !drop[i] {
            let r = root(&mut comp, i);
            let l = b.walls[i].a.dist(b.walls[i].b);
            *comp_len.entry(r).or_default() += l;
            let m = comp_longest.entry(r).or_default();
            *m = m.max(l);
        }
    }
    let biggest = comp_len.values().cloned().fold(0.0, f64::max);
    let mut dropped_bits = 0;
    for i in 0..nw {
        if drop[i] {
            continue;
        }
        let r = root(&mut comp, i);
        // short, or made only of stubs (a car or a sofa outline): not walls
        let loose = comp_len[&r] < 3.0f64.min(0.5 * biggest) || (comp_longest[&r] < 1.2 && comp_len[&r] < 0.25 * biggest);
        if !drop[i] && comp_len.len() > 1 && loose {
            drop[i] = true;
            dropped_bits += 1;
        }
    }
    // Stair treads pair up into a row of equal, evenly spaced short "walls":
    // a staircase, not walls.
    let mut stair_flights = 0;
    {
        let live: Vec<usize> = (0..nw).filter(|&i| !drop[i]).collect();
        let mut used = vec![false; nw];
        for &i in &live {
            if used[i] {
                continue;
            }
            let w = b.walls[i];
            let (li, ui) = (w.a.dist(w.b), w.b.sub(w.a).unit());
            // treads run across one flight, or across both flights of a dog-leg
            if !(0.5..=2.6).contains(&li) {
                continue;
            }
            // parallel walls of the same length, side by side (overlapping along the run)
            let mut row: Vec<(f64, usize)> = live
                .iter()
                .copied()
                .filter(|&j| {
                    let o = b.walls[j];
                    let lj = o.a.dist(o.b);
                    (lj - li).abs() <= 0.12 * li && ui.cross(o.b.sub(o.a).unit()).abs() < 0.05 && {
                        let m = o.a.add(o.b).scale(0.5);
                        let (t, _) = geometry::primitives::project(m, w.a, w.b);
                        (t - li / 2.0).abs() <= 0.15 * li
                    }
                })
                .map(|j| {
                    let m = b.walls[j].a.add(b.walls[j].b).scale(0.5);
                    (m.sub(w.a).cross(ui), j)
                })
                .collect();
            row.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            // longest chain with steady steps of 0.2–0.8 m
            let mut best: Vec<usize> = Vec::new();
            let mut cur: Vec<usize> = vec![];
            for k in 0..row.len() {
                let step_ok = k > 0 && {
                    let d = row[k].0 - row[k - 1].0;
                    (0.2..=0.8).contains(&d) && (cur.len() < 2 || (d - (row[k - 1].0 - row[k - 2].0)).abs() < 0.12)
                };
                if !step_ok {
                    cur.clear();
                }
                cur.push(k);
                if cur.len() > best.len() {
                    best = cur.clone();
                }
            }
            if best.len() >= 3 {
                stair_flights += 1;
                for k in best {
                    let j = row[k].1;
                    used[j] = true;
                    drop[j] = true;
                }
            }
        }
    }
    if stair_flights > 0 {
        issues.push(Issue::info("import.stairs", format!("{stair_flights} staircase flight(s) recognised from the tread lines – counted as staircase, not walls.")));
    }
    if dropped_bits > 0 {
        issues.push(Issue::info("import.loose_bits", format!("{dropped_bits} short double-line piece(s) not connected to the walls were ignored (furniture or symbols).")));
    }
    let mut remap = vec![usize::MAX; nw];
    let mut kept = Vec::new();
    for i in 0..nw {
        if !drop[i] {
            remap[i] = kept.len();
            kept.push(b.walls[i]);
        }
    }
    let gaps: Vec<(walls::Gap, bool)> = b.gaps.iter().zip(window_gap).filter(|(g, _)| remap[g.wall] != usize::MAX).map(|(g, wl)| (walls::Gap { wall: remap[g.wall], ..*g }, wl)).collect();
    b.walls = kept;

    let mut wall_list: Vec<Wall> = b.walls.iter().enumerate().map(|(i, w)| Wall { id: format!("w{}", i + 1), start: w.a, end: w.b, thickness: w.t, kind: WallKind::Internal, height: None }).collect();

    // ── openings ──
    let tag_texts: Vec<(Point, String)> = texts.iter().map(|t| (t.at, t.s.clone())).collect();
    let mut openings: Vec<Opening> = Vec::new();
    for (k, (g, window_lines)) in gaps.iter().enumerate() {
        let w = &wall_list[g.wall];
        let centre = w.at(g.position);
        let near = opening_points
            .iter()
            .filter(|(p, _, _)| p.dist(centre) <= g.width / 2.0 + w.thickness + 0.3)
            .min_by(|a, b| a.0.dist(centre).partial_cmp(&b.0.dist(centre)).unwrap());
        let kind = match (near.map(|x| x.1), window_lines) {
            (Some(LayerRole::Door), _) => OpeningKind::Door,
            (Some(LayerRole::Window), _) | (_, true) => {
                if g.width < 0.75 { OpeningKind::Ventilator } else { OpeningKind::Window }
            }
            _ => OpeningKind::Opening,
        };
        openings.push(Opening { id: format!("o{}", k + 1), wall_id: w.id.clone(), kind, tag: nearest_tag(&tag_texts, centre, kind), position: g.position, width: g.width, height: None, sill: None });
    }
    // Door / window blocks that did not sit in a gap (wall lines drawn continuous).
    for (p, role, width, from_arc) in hints {
        if *from_arc {
            continue; // a loose arc is only a hint for a gap, never an opening by itself
        }
        if openings.iter().any(|o| {
            let w = wall_list.iter().find(|w| w.id == o.wall_id).unwrap();
            w.at(o.position).dist(*p) <= o.width / 2.0 + w.thickness + 0.3
        }) {
            continue;
        }
        let best = wall_list
            .iter()
            .map(|w| {
                let (t, d) = geometry::primitives::project(*p, w.start, w.end);
                (w, t, d)
            })
            .filter(|(w, t, d)| *d <= w.thickness + 0.3 && *t > 0.0 && *t < w.length())
            .min_by(|a, b| a.2.partial_cmp(&b.2).unwrap());
        if let Some((w, t, _)) = best {
            let width = if *width > 0.3 && *width < 4.0 { *width } else { 0.9 };
            let kind = if *role == LayerRole::Door { OpeningKind::Door } else { OpeningKind::Window };
            let c = w.at(t);
            openings.push(Opening {
                id: format!("o{}", openings.len() + 1),
                wall_id: w.id.clone(),
                kind,
                tag: nearest_tag(&tag_texts, c, kind),
                position: t.clamp(width / 2.0, (w.length() - width / 2.0).max(width / 2.0)),
                width,
                height: None,
                sill: None,
            });
        }
    }

    // Windows marked by two lines across the wall.
    let ticks = tick_windows(segs, &wall_list, &openings, cols);
    let windows_drawn = !ticks.is_empty() || gaps.iter().any(|g| g.1) || hints.iter().any(|h| h.1 == LayerRole::Window);
    let first_tick = openings.len() + 1;
    for (k, (wall_id, position, width)) in ticks.into_iter().enumerate() {
        let kind = if width < 0.8 { OpeningKind::Ventilator } else { OpeningKind::Window };
        let c = wall_list.iter().find(|w| w.id == wall_id).unwrap().at(position);
        let width = (width * 1000.0).round() / 1000.0;
        openings.push(Opening { id: format!("o{}", first_tick + k), wall_id, kind, tag: nearest_tag(&tag_texts, c, kind), position, width, height: None, sill: None });
    }

    // ── columns ──
    let columns: Vec<Column> = cols
        .iter()
        .filter_map(|pts| {
            let (lo, hi) = bounds(pts);
            let (w, d) = (hi.x - lo.x, hi.y - lo.y);
            ((0.1..=1.5).contains(&w) && (0.1..=1.5).contains(&d)).then(|| (Point::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0), w, d))
        })
        .enumerate()
        .map(|(i, (c, w, d))| Column { id: format!("c{}", i + 1), center: c, width: (w * 1000.0).round() / 1000.0, depth: (d * 1000.0).round() / 1000.0 })
        .collect();

    // ── rooms & wall kinds ──
    let room_labels: Vec<(Point, String)> = texts
        .iter()
        .filter(|t| floor_title(&t.s).is_none_or(|(lv, _)| lv.is_none()) && (RoomKind::from_label(&t.s) != RoomKind::Other || t.s.to_ascii_uppercase().contains("ROOM")))
        .map(|t| (t.at, room_name(&t.s)))
        .filter(|(_, s)| !s.is_empty())
        .collect();
    let mut plan = FloorPlan {
        id: opts.plan_id.clone(),
        name: opts.name.clone(),
        levels: opts.levels.max(1),
        walls: wall_list.clone(),
        openings,
        rooms: vec![],
        columns,
        // flights drawn on one plan belong to one stair (a dog-leg has two)
        staircases: u32::from(stair_flights > 0),
        source: Some(PlanSource { kind, file_id: opts.file_id.clone(), file_name: opts.file_name.clone(), detected_unit: Some(unit_label.to_string()) }),
        underlay: None,
        ..Default::default()
    };
    plan.rooms = detect_rooms(&plan, &room_labels);
    // the inside of a column outline is not a room
    plan.rooms.retain(|r| {
        let (lo, hi) = bounds(&r.polygon);
        let in_column = plan.columns.iter().any(|c| {
            let (hw, hd) = (c.width / 2.0 + 0.05, c.depth / 2.0 + 0.05);
            lo.x >= c.center.x - hw && hi.x <= c.center.x + hw && lo.y >= c.center.y - hd && hi.y <= c.center.y + hd
        });
        !(in_column && r.kind == RoomKind::Other)
    });
    for w in &mut wall_list {
        // Probe both faces at several stations along the wall: a single
        // midpoint probe fails when another wall joins exactly there.
        // External = a room on one side only, at most stations.
        let n = w.dir().perp().scale(w.thickness / 2.0 + 0.15);
        let inside = |p: Point| plan.rooms.iter().any(|r| geometry::primitives::point_in_polygon(p, &r.polygon));
        let (mut one_side, mut both_sides) = (0, 0);
        for k in 1..8 {
            let at = w.at(w.length() * k as f64 / 8.0);
            match (inside(at.add(n)), inside(at.sub(n))) {
                (true, true) => both_sides += 1,
                (true, false) | (false, true) => one_side += 1,
                (false, false) => {}
            }
        }
        w.kind = if one_side > both_sides {
            WallKind::External
        } else if w.thickness <= 0.155 {
            WallKind::Partition
        } else {
            WallKind::Internal
        };
    }
    // A balcony edge drawn as one line is a parapet, on the outside.
    for (w, c) in wall_list.iter_mut().zip(&b.walls) {
        if c.rail {
            w.kind = WallKind::External;
            w.height = Some(1.0);
        }
    }
    // Spaces closed by such an edge are balconies when the drawing does not name them.
    let edges: Vec<&Wall> = wall_list.iter().zip(&b.walls).filter(|(_, c)| c.rail).map(|(w, _)| w).collect();
    for r in plan.rooms.iter_mut().filter(|r| r.kind == RoomKind::Other && is_auto_name(&r.name)) {
        if edges.iter().any(|w| geometry::primitives::dist_to_polygon_boundary(w.at(w.length() / 2.0), &r.polygon) <= 0.15) {
            r.kind = RoomKind::Balcony;
            r.name = "Balcony".into();
        }
    }
    plan.walls = wall_list;
    // ticks inside the home (shelves, wall finishes) are not windows
    let inside_ticks: Vec<String> = plan
        .openings
        .iter()
        .skip(first_tick - 1)
        .filter(|o| sides(&plan, o).iter().all(|s| s.is_some_and(|r| !matches!(r.kind, RoomKind::Balcony | RoomKind::Terrace))))
        .map(|o| o.id.clone())
        .collect();
    plan.openings.retain(|o| !inside_ticks.contains(&o.id));
    // Doorways: gaps to a balcony, and every door-wide gap when no doors are marked.
    let mut as_doors = 0;
    let found: Vec<(usize, OpeningKind)> = plan
        .openings
        .iter()
        .enumerate()
        .filter(|(_, o)| o.kind == OpeningKind::Opening)
        .filter_map(|(k, o)| {
            let s = sides(&plan, o);
            let balcony = s.iter().flatten().any(|r| matches!(r.kind, RoomKind::Balcony | RoomKind::Terrace));
            let indoor = s.iter().all(|r| r.is_some()) && !balcony;
            let wide = o.width > 1.25;
            if balcony && s.iter().all(|r| r.is_some()) || !indoor && no_doors && windows_drawn {
                Some((k, if wide { OpeningKind::SlidingDoor } else { OpeningKind::Door }))
            } else if indoor && no_doors && (0.6..=1.25).contains(&o.width) {
                Some((k, OpeningKind::Door))
            } else {
                None
            }
        })
        .collect();
    for (k, kind) in found {
        plan.openings[k].kind = kind;
        as_doors += 1;
    }
    if as_doors > 0 {
        issues.push(Issue::info("import.doors_inferred", format!("{as_doors} plain gap(s) in walls were taken as doors (over 1.25 m: sliding doors) – check in the editor.")));
    }
    // No room names on the drawing: propose types from sizes and doors.
    // (Not for PDFs: their unnamed boxes are too often not rooms.)
    let guessed_rooms = if kind == SourceKind::Pdf { 0 } else { geometry::guess_room_kinds(&mut plan) };
    if guessed_rooms > 0 {
        issues.push(Issue::warn("import.rooms_guessed", format!("The drawing has no room names, so {guessed_rooms} room type(s) were guessed from their size and doors. Check them: they decide tiles, plumbing and electrical points.")));
    }
    // Small unnamed pockets (between stair flights, beside landings, wall
    // returns) are not rooms. Drop them only after the walls are classified,
    // so walls around them stay internal.
    let before = plan.rooms.len();
    plan.rooms.retain(|r| !(r.kind == RoomKind::Other && is_auto_name(&r.name) && r.area() < MIN_UNNAMED_ROOM_M2));
    let dropped = before - plan.rooms.len();
    if dropped > 0 {
        issues.push(Issue::info(
            "import.slivers_dropped",
            format!("{dropped} small unnamed space(s) under {MIN_UNNAMED_ROOM_M2} m² (stair wells, ducts) were not counted as rooms."),
        ));
    }
    // number the unnamed rooms that remain 1, 2, 3…
    let mut n = 0;
    for r in plan.rooms.iter_mut().filter(|r| is_auto_name(&r.name)) {
        n += 1;
        r.name = format!("Room {n}");
    }
    // A plain gap in an outside wall is a window (ventilator when small) –
    // doors are drawn with a swing, passages sit between rooms.
    let mut guessed = 0;
    for o in &mut plan.openings {
        if o.kind != OpeningKind::Opening {
            continue;
        }
        if plan.walls.iter().any(|w| w.id == o.wall_id && w.kind == WallKind::External) {
            o.kind = if o.width < 0.75 { OpeningKind::Ventilator } else { OpeningKind::Window };
            let w = plan.walls.iter().find(|w| w.id == o.wall_id).unwrap();
            o.tag = nearest_tag(&tag_texts, w.at(o.position), o.kind);
            guessed += 1;
        }
    }
    if guessed > 0 {
        issues.push(Issue::info("import.windows_inferred", format!("{guessed} opening(s) in outside walls without a door swing were taken as windows / ventilators – check in the editor.")));
    }
    plan.staircases = plan.rooms.iter().filter(|r| r.kind == RoomKind::Staircase).count() as u32;

    if plan.rooms.is_empty() && !plan.walls.is_empty() {
        issues.push(Issue::warn("import.no_rooms", "No closed rooms found – check for gaps at wall junctions in the editor, then run 'Detect rooms'."));
    }
    let unlabelled = plan.rooms.iter().filter(|r| r.kind == RoomKind::Other).count();
    if unlabelled > 0 {
        issues.push(Issue::info("import.unlabelled_rooms", format!("{unlabelled} room(s) have no recognised label – set their type in the editor.")));
    }
    if plan.columns.is_empty() {
        issues.push(Issue::info("import.no_columns", "No columns found on column layers – column count will be estimated unless you add them."));
    }
    issues.extend(b.issues);
    issues.extend(geometry::validate_plan(&plan));
    Built { plan, leftover: b.leftover, guessed: guessed_rooms > 0, issues }
}

/// Is `p` within `reach` of the segment a–b's extent (not just its infinite line)?
fn within(p: Point, a: Point, b: Point, reach: f64) -> bool {
    let (t, _) = geometry::primitives::project(p, a, b);
    t >= -reach && t <= a.dist(b) + reach
}

/// Unnamed spaces smaller than this are stair wells, ducts or wall pockets.
const MIN_UNNAMED_ROOM_M2: f64 = 1.5;

/// A name the room detector made up ("Room 7"), not one read from the drawing.
fn is_auto_name(name: &str) -> bool {
    name.strip_prefix("Room ").is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

fn bounds(pts: &[Point]) -> (Point, Point) {
    let mut lo = Point::new(f64::MAX, f64::MAX);
    let mut hi = Point::new(f64::MIN, f64::MIN);
    for p in pts {
        lo = Point::new(lo.x.min(p.x), lo.y.min(p.y));
        hi = Point::new(hi.x.max(p.x), hi.y.max(p.y));
    }
    if pts.is_empty() { (Point::default(), Point::default()) } else { (lo, hi) }
}

pub(crate) fn strip_mtext(s: &str) -> String {
    // Remove common MTEXT formatting codes: \P (paragraph), {\fArial;...}, \A1; etc.
    let s = s.replace("\\P", "\n");
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' | '}' => {}
            '\\' => {
                // skip control word up to ';' when it is a formatting code
                if matches!(chars.peek(), Some('f' | 'F' | 'H' | 'A' | 'C' | 'T' | 'Q' | 'W')) {
                    for n in chars.by_ref() {
                        if n == ';' {
                            break;
                        }
                    }
                } else if let Some(n) = chars.next() {
                    out.push(n);
                }
            }
            _ => out.push(c),
        }
    }
    out
}

fn nearest_tag(texts: &[(Point, String)], at: Point, kind: OpeningKind) -> Option<String> {
    let want: &[&str] = match kind {
        OpeningKind::Door | OpeningKind::SlidingDoor => &["D", "SD", "FD", "MD"],
        OpeningKind::Window => &["W", "KW", "FW"],
        OpeningKind::Ventilator => &["V", "KV"],
        OpeningKind::Opening => return None,
    };
    texts
        .iter()
        .filter(|(_, s)| {
            let u = s.to_ascii_uppercase();
            let letters: String = u.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
            let rest = &u[letters.len()..];
            want.contains(&letters.as_str()) && rest.chars().all(|c| c.is_ascii_digit()) && u.len() <= 4
        })
        .map(|(p, s)| (p.dist(at), s))
        .filter(|(d, _)| *d <= 1.5)
        .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap())
        .map(|(_, s)| s.to_ascii_uppercase())
}

#[cfg(test)]
mod tests;
