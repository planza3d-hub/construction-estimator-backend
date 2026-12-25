//! Format-neutral drawing content ("sketch") in drawing units, and the DXF
//! reader that fills it. PDF pages fill the same structure (see `pdf`).

use std::collections::{BTreeMap, HashMap};

use dxf::Drawing;
use dxf::entities::{Entity, EntityType};
use geometry::Point;

use crate::{LayerMapping, LayerRole};

#[derive(Debug, Clone)]
pub(crate) struct Text {
    pub at: Point,
    pub s: String,
    /// Text height (drawing units); 0 when unknown.
    pub h: f64,
}

/// A door / window marker: a block insert or a door-swing arc.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Hint {
    pub at: Point,
    pub role: LayerRole,
    /// Leaf / opening width (drawing units); 0 when unknown.
    pub width: f64,
    /// From a loose arc (door swing) rather than a door/window block.
    pub from_arc: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Sketch {
    /// Straight segments per layer (lines, polyline edges, PDF path edges).
    pub segs: BTreeMap<String, Vec<(Point, Point)>>,
    /// Closed outlines per layer (column candidates).
    pub closed: Vec<(String, Vec<Point>)>,
    pub texts: Vec<Text>,
    pub hints: Vec<Hint>,
    pub layer_count: BTreeMap<String, usize>,
    /// Filled shapes (PDF): solid columns and wall poché.
    pub fills: Vec<(String, Vec<Point>)>,
    /// x-ranges of separate sheets (PDF pages laid side by side); empty = one sheet.
    pub sheets: Vec<(f64, f64)>,
}

impl Sketch {
    pub fn push_poly(&mut self, layer: &str, pts: &[Point], closed: bool) {
        let list = self.segs.entry(layer.to_string()).or_default();
        for w in pts.windows(2) {
            list.push((w[0], w[1]));
        }
        if closed && pts.len() > 2 {
            list.push((pts[pts.len() - 1], pts[0]));
            self.closed.push((layer.to_string(), pts.to_vec()));
        }
    }

    /// A door-swing arc: centre `c`, radius `r`, endpoints `p0`, `p1`.
    pub fn push_arc(&mut self, c: Point, r: f64, p0: Point, p1: Point) {
        if r <= 0.0 {
            return;
        }
        let (u, v) = (p0.sub(c).scale(1.0 / r), p1.sub(c).scale(1.0 / r));
        let sweep = u.dot(v).clamp(-1.0, 1.0).acos().to_degrees();
        if !(40.0..=105.0).contains(&sweep) {
            return;
        }
        let bis = u.add(v);
        let at = if bis.dist(Point::new(0.0, 0.0)) > 1e-9 { c.add(bis.unit().scale(0.6 * r)) } else { c };
        self.hints.push(Hint { at, role: LayerRole::Door, width: r, from_arc: true });
    }

    /// Bounds of the bulk of the geometry (5th–95th percentile), robust to strays.
    pub fn core_span(&self) -> f64 {
        let mut xs: Vec<f64> = Vec::new();
        let mut ys: Vec<f64> = Vec::new();
        for l in self.segs.values() {
            for (a, b) in l {
                xs.extend([a.x, b.x]);
                ys.extend([a.y, b.y]);
            }
        }
        if xs.is_empty() {
            return 0.0;
        }
        let pct = |v: &mut Vec<f64>| {
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let n = v.len();
            v[(n * 95 / 100).min(n - 1)] - v[n * 5 / 100]
        };
        pct(&mut xs).max(pct(&mut ys))
    }
}

/// Affine transform: x' = a·x + c·y + e, y' = b·x + d·y + f (PDF convention).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Xf(pub [f64; 6]);

impl Xf {
    pub const ID: Xf = Xf([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    pub fn apply(&self, p: Point) -> Point {
        let m = self.0;
        Point::new(m[0] * p.x + m[2] * p.y + m[4], m[1] * p.x + m[3] * p.y + m[5])
    }
    /// `self` first, then `then`.
    pub fn then(&self, then: &Xf) -> Xf {
        let (a, b) = (self.0, then.0);
        Xf([
            a[0] * b[0] + a[1] * b[2],
            a[0] * b[1] + a[1] * b[3],
            a[2] * b[0] + a[3] * b[2],
            a[2] * b[1] + a[3] * b[3],
            a[4] * b[0] + a[5] * b[2] + b[4],
            a[4] * b[1] + a[5] * b[3] + b[5],
        ])
    }
    /// Average linear scale factor.
    pub fn scale(&self) -> f64 {
        let m = self.0;
        ((m[0] * m[0] + m[1] * m[1]).sqrt() + (m[2] * m[2] + m[3] * m[3]).sqrt()) / 2.0
    }
    pub fn y_scale(&self) -> f64 {
        let m = self.0;
        (m[2] * m[2] + m[3] * m[3]).sqrt()
    }
}

fn insert_xf(base: Point, loc: Point, sx: f64, sy: f64, rot_deg: f64) -> Xf {
    let (s, c) = rot_deg.to_radians().sin_cos();
    // translate(-base) → scale → rotate → translate(loc)
    let t0 = Xf([1.0, 0.0, 0.0, 1.0, -base.x, -base.y]);
    let sc = Xf([sx, 0.0, 0.0, sy, 0.0, 0.0]);
    let r = Xf([c, s, -s, c, 0.0, 0.0]);
    let t1 = Xf([1.0, 0.0, 0.0, 1.0, loc.x, loc.y]);
    t0.then(&sc).then(&r).then(&t1)
}

struct BlockInfo<'a> {
    entities: &'a [Entity],
    base: Point,
    /// Door swing radius when the block has an arc, else the largest span.
    extent: f64,
    has_arc: bool,
}

fn door_or_window_by_name(name: &str) -> Option<LayerRole> {
    let n = name.to_ascii_uppercase();
    let short_tag = |p: char| n.starts_with(p) && n.len() <= 4 && n[1..].chars().all(|c| c.is_ascii_digit() || c == '-' || c == '_');
    if n.contains("DOOR") || short_tag('D') {
        Some(LayerRole::Door)
    } else if n.contains("WINDOW") || n.contains("WIN_") || n.contains("WIN-") || n.starts_with("WIN") || n.contains("VENT") || short_tag('W') || short_tag('V') {
        Some(LayerRole::Window)
    } else {
        None
    }
}

/// Read a DXF drawing into a sketch, expanding block references.
pub(crate) fn from_dxf(drawing: &Drawing, mapping: &LayerMapping) -> Sketch {
    let mut blocks: HashMap<String, BlockInfo> = HashMap::new();
    for b in drawing.blocks() {
        let (mut xs, mut ys, mut arc_r) = (Vec::<f64>::new(), Vec::<f64>::new(), 0.0f64);
        for e in &b.entities {
            match &e.specific {
                EntityType::Line(l) => {
                    xs.extend([l.p1.x, l.p2.x]);
                    ys.extend([l.p1.y, l.p2.y]);
                }
                EntityType::Arc(a) => arc_r = arc_r.max(a.radius),
                EntityType::LwPolyline(p) => {
                    for v in &p.vertices {
                        xs.push(v.x);
                        ys.push(v.y);
                    }
                }
                _ => {}
            }
        }
        let span = |v: &Vec<f64>| if v.is_empty() { 0.0 } else { v.iter().cloned().fold(f64::MIN, f64::max) - v.iter().cloned().fold(f64::MAX, f64::min) };
        blocks.insert(
            b.name.clone(),
            BlockInfo {
                entities: &b.entities,
                base: Point::new(b.base_point.x, b.base_point.y),
                extent: if arc_r > 0.0 { arc_r } else { span(&xs).max(span(&ys)) },
                has_arc: arc_r > 0.0,
            },
        );
    }
    let mut sk = Sketch::default();
    let top: Vec<&Entity> = drawing.entities().filter(|e| !e.common.is_in_paper_space).collect();
    walk(&top, &Xf::ID, None, 0, &blocks, mapping, &mut sk);
    sk
}

const MAX_DEPTH: usize = 6;
const MAX_SEGS: usize = 600_000;

fn walk(entities: &[&Entity], xf: &Xf, parent_layer: Option<&str>, depth: usize, blocks: &HashMap<String, BlockInfo>, mapping: &LayerMapping, sk: &mut Sketch) {
    for e in entities {
        // Entities on layer 0 inside a block take the layer of the insert.
        let layer: &str = match parent_layer {
            Some(p) if e.common.layer == "0" => p,
            _ => &e.common.layer,
        };
        if depth == 0 {
            *sk.layer_count.entry(layer.to_string()).or_default() += 1;
        }
        let total: usize = sk.segs.values().map(Vec::len).sum();
        if total > MAX_SEGS {
            return;
        }
        let p = |x: f64, y: f64| xf.apply(Point::new(x, y));
        match &e.specific {
            EntityType::Line(l) => sk.segs.entry(layer.to_string()).or_default().push((p(l.p1.x, l.p1.y), p(l.p2.x, l.p2.y))),
            EntityType::LwPolyline(pl) => {
                // Object coordinates: a mirrored polyline has a −Z extrusion (x flipped).
                let flip = if pl.extrusion_direction.z < 0.0 { -1.0 } else { 1.0 };
                let pts: Vec<Point> = pl.vertices.iter().map(|v| p(flip * v.x, v.y)).collect();
                sk.push_poly(layer, &pts, pl.is_closed());
            }
            EntityType::Polyline(pl) => {
                let pts: Vec<Point> = pl.vertices().map(|v| p(v.location.x, v.location.y)).collect();
                sk.push_poly(layer, &pts, pl.is_closed());
            }
            EntityType::Arc(a) => {
                let flip = if a.normal.z < 0.0 { -1.0 } else { 1.0 };
                let (c, r) = (Point::new(flip * a.center.x, a.center.y), a.radius);
                let at = |deg: f64| {
                    let (s, co) = deg.to_radians().sin_cos();
                    Point::new(c.x + flip * r * co, c.y + r * s)
                };
                let (p0, p1) = (xf.apply(at(a.start_angle)), xf.apply(at(a.end_angle)));
                sk.push_arc(xf.apply(c), r * xf.scale(), p0, p1);
            }
            EntityType::Text(t) => sk.texts.push(Text { at: p(t.location.x, t.location.y), s: t.value.trim().to_string(), h: t.text_height * xf.y_scale() }),
            EntityType::MText(t) => sk.texts.push(Text {
                at: p(t.insertion_point.x, t.insertion_point.y),
                s: crate::strip_mtext(&t.text).trim().to_string(),
                h: t.initial_text_height * xf.y_scale(),
            }),
            EntityType::Insert(ins) => {
                let Some(b) = blocks.get(&ins.name) else { continue };
                let loc = p(ins.location.x, ins.location.y);
                let ixf = insert_xf(b.base, Point::new(ins.location.x, ins.location.y), ins.x_scale_factor, ins.y_scale_factor, ins.rotation).then(xf);
                let layer_role = mapping.role(layer);
                let name_role = door_or_window_by_name(&ins.name);
                // A block on a door layer is a door only if it has a swing or a door-like
                // name: wardrobes, shafts and pantry units often share the door layer.
                let role = match (layer_role, name_role) {
                    (_, Some(r)) => Some(r),
                    (Some(LayerRole::Door), None) if b.has_arc => Some(LayerRole::Door),
                    (Some(LayerRole::Window), None) => Some(LayerRole::Window),
                    _ => None,
                };
                if let Some(role) = role {
                    let width = b.extent * ins.x_scale_factor.abs().max(ins.y_scale_factor.abs()) * xf.scale();
                    sk.hints.push(Hint { at: loc, role, width, from_arc: false });
                    continue;
                }
                if depth < MAX_DEPTH {
                    let inner: Vec<&Entity> = b.entities.iter().collect();
                    walk(&inner, &ixf, Some(layer), depth + 1, blocks, mapping, sk);
                }
            }
            _ => {}
        }
    }
}
