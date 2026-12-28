//! How far away everything is in each picture. With that the browser can show
//! the real pictures in 3D: sharp as the film, and still a place to walk in.

use std::io::{Read, Write};
use std::path::Path;

use anyhow::ensure;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;

use crate::math::{M3, V3, apply, dot, rows, sub};

/// Distances for each picture, across and down.
pub const W: usize = 384;
pub const H: usize = 216;
/// Stored as `NEAR / metres`, so close things are the most exact.
pub const NEAR: f64 = 6000.0;

/// One soft point of the finished home, as it was packed.
struct Point {
    at: V3,
    /// Its three axes, already as long as the point is large.
    axes: M3,
    /// Which way it lies, when it is flat.
    lies: Option<V3>,
    big: f64,
    alpha: f32,
}
pub struct Points(Vec<Point>);

impl Points {
    /// Reads the small file that `splats::pack` wrote.
    pub fn read(spz: &Path) -> anyhow::Result<Self> {
        let mut b = Vec::new();
        GzDecoder::new(std::fs::File::open(spz)?).read_to_end(&mut b)?;
        ensure!(b.len() > 16 && b[..4] == 0x5053_474e_u32.to_le_bytes(), "not a packed home");
        let n = u32::from_le_bytes([b[8], b[9], b[10], b[11]]) as usize;
        let unit = f64::from(1u32 << b[13]);
        let (alpha, size, turn) = (16 + n * 9, 16 + n * 13, 16 + n * 16);
        ensure!(b.len() >= turn + n * 3, "the packed home is cut off");
        Ok(Self((0..n).map(|i| {
            let p = |k: usize| { let o = 16 + i * 9 + k * 3; f64::from(i32::from_le_bytes([0, b[o], b[o + 1], b[o + 2]]) >> 8) / unit };
            let s = |k: usize| (f64::from(b[size + i * 3 + k]) / 16.0 - 10.0).exp();
            let q = |k: usize| f64::from(b[turn + i * 3 + k]) / 127.5 - 1.0;
            let (x, y, z) = (q(0), q(1), q(2));
            let r = rows((1.0 - x * x - y * y - z * z).max(0.0).sqrt(), x, y, z);
            let s = [s(0), s(1), s(2)];
            let axis = |k: usize| [r[0][k], r[1][k], r[2][k]];
            let mut o = [0, 1, 2];
            o.sort_by(|a, b| s[*a].total_cmp(&s[*b]));
            Point { at: [p(0), p(1), p(2)], axes: [0, 1, 2].map(|k| axis(k).map(|v| v * s[k])), lies: (s[o[0]] < s[o[1]] * 0.6).then(|| axis(o[0])), big: s[o[2]], alpha: f32::from(b[alpha + i]) / 255.0 }
        }).collect()))
    }
}

/// Where a picture was taken from: world to camera (z ahead, y down), place, and lens
/// (focal lengths and middle as shares of the width and the height).
pub struct Eye {
    pub r: M3,
    pub at: V3,
    pub lens: [f64; 4],
}

/// For every spot of the picture: one divided by the distance ahead, 0 where nothing is; and how sure that is.
pub fn look(points: &Points, e: &Eye) -> Vec<(f32, f32)> {
    let [fx, fy, cx, cy] = [e.lens[0] * W as f64, e.lens[1] * H as f64, e.lens[2] * W as f64, e.lens[3] * H as f64];
    struct Flat { z: f64, x: f64, y: f64, i: [f64; 3], reach: (f64, f64), plane: Option<(V3, f64)>, big: f64, alpha: f32 }
    let mut all: Vec<Flat> = points.0.iter().filter_map(|p| {
        let c = apply(&e.r, sub(p.at, e.at));
        if c[2] < 0.12 { return None }
        let (x, y) = (c[0] / c[2] * fx + cx, c[1] / c[2] * fy + cy);
        // a point with its middle far outside would be drawn much too large; the browser leaves it out too
        if (x / W as f64 - 0.5).abs() > 0.65 || (y / H as f64 - 0.5).abs() > 0.65 { return None }
        let (mut a, mut b, mut d) = (0.25, 0.0, 0.25);
        for k in p.axes {
            let v = apply(&e.r, k);
            let (u, w) = ((v[0] - c[0] / c[2] * v[2]) * fx / c[2], (v[1] - c[1] / c[2] * v[2]) * fy / c[2]);
            a += u * u; b += u * w; d += w * w;
        }
        let reach = (2.6 * a.sqrt(), 2.6 * d.sqrt());
        if x + reach.0 < 0.0 || x - reach.0 > W as f64 || y + reach.1 < 0.0 || y - reach.1 > H as f64 { return None }
        let det = a * d - b * b;
        let plane = p.lies.map(|n| apply(&e.r, n)).map(|n| (n, dot(n, c)));
        Some(Flat { z: c[2], x, y, i: [d / det, -b / det, a / det], reach, plane, big: p.big, alpha: p.alpha })
    }).collect();
    all.sort_unstable_by(|a, b| a.z.total_cmp(&b.z));
    let mut left = vec![1f32; W * H];
    let mut open = W * H;
    let mut found = vec![0f32; W * H];
    let mut sum = vec![(0f32, 0f32); W * H];
    for s in &all {
        if open < W * H / 200 { break }
        let (y0, y1) = ((s.y - s.reach.1).floor().max(0.0) as usize, ((s.y + s.reach.1).ceil().max(0.0) as usize).min(H));
        for y in y0..y1 {
            let dy = y as f64 + 0.5 - s.y;
            // only the piece of this row that the point covers
            let k = (s.i[1] * dy).powi(2) - s.i[0] * (s.i[2] * dy * dy - 6.8);
            if k <= 0.0 { continue }
            let (m, r) = (s.x - s.i[1] * dy / s.i[0], k.sqrt() / s.i[0]);
            let (x0, x1) = ((m - r - 0.5).ceil().max(0.0) as usize, ((m + r - 0.5).ceil().max(0.0) as usize).min(W));
            for x in x0..x1 {
                let k = y * W + x;
                if left[k] < 0.06 { continue }
                let dx = x as f64 + 0.5 - s.x;
                let d = s.i[0] * dx * dx + 2.0 * s.i[1] * dx * dy + s.i[2] * dy * dy;
                let a = s.alpha * (-0.5 * d).exp() as f32;
                // a flat point is a piece of wall or floor: where the look meets it
                let z = s.plane.and_then(|(n, h)| {
                    let v = n[0] * (x as f64 + 0.5 - cx) / fx + n[1] * (y as f64 + 0.5 - cy) / fy + n[2];
                    (v.abs() > 0.03).then(|| h / v)
                }).filter(|z| *z > 0.0).unwrap_or(s.z).clamp((s.z - 2.0 * s.big).max(0.1), s.z + 2.0 * s.big) as f32;
                let part = left[k] * a;
                left[k] -= part;
                if left[k] < 0.06 { open -= 1; }
                if found[k] == 0.0 && left[k] < 0.5 { found[k] = z; }
                // what lies close to the first solid thing makes the distance smooth
                let (w, m) = &mut sum[k];
                if found[k] == 0.0 || (z - found[k]).abs() < 0.05 * found[k] {
                    if *w > 0.0 && (z - *m / *w).abs() > 0.05 * z { *w = 0.0; *m = 0.0; }
                    *w += part; *m += part * z;
                }
            }
        }
    }
    sum.iter().zip(&found).map(|((w, m), f)| if *f > 0.0 && *w > 0.0 { (w / m, *w) } else { (0.0, 0.0) }).collect()
}

/// Walls are plain and mirrors and screens fool the training, so the distances
/// are bumpy and have holes. The picture itself knows where one thing ends and
/// the next begins: in between, distances change evenly.
///
/// `d`: one divided by the distance, and how sure it is. `rgb`: the picture in the same size.
pub fn calm(d: &[(f32, f32)], rgb: &[u8]) -> Vec<f32> {
    let px = |i: usize| [rgb[i * 3], rgb[i * 3 + 1], rgb[i * 3 + 2]].map(f32::from);
    let same = |a: usize, b: usize| { let (p, q) = (px(a), px(b)); let far = (0..3).map(|k| (p[k] - q[k]).powi(2)).sum::<f32>().sqrt() / (p.iter().sum::<f32>() / 3.0 + q.iter().sum::<f32>() / 3.0 + 24.0); (-far * 14.0).exp().max(0.004) };
    let right: Vec<f32> = (0..W * H).map(|i| if i % W + 1 < W { same(i, i + 1) } else { 0.0 }).collect();
    let down: Vec<f32> = (0..W * H).map(|i| if i + W < W * H { same(i, i + W) } else { 0.0 }).collect();
    let mut v = fill(d);
    for round in 0..5 {
        let was = v.clone();
        // what does not fit its surroundings counts less from round to round
        let sure: Vec<f32> = (0..W * H).map(|i| { let (s, c) = d[i]; if c <= 0.0 { 0.0 } else { let t = 0.03 + 0.10 * s; c * if round == 0 { 0.15 } else { 0.25 / (1.0 + ((s - was[i]) / t).powi(2)).powi(2) } } }).collect();
        let bend = |a: usize, b: usize, w: f32| if round < 2 { w } else { w / (1.0 + ((was[a] - was[b]) / (0.012 + 0.05 * was[a].min(was[b]))).powi(2)) };
        let r: Vec<f32> = (0..W * H).map(|i| if right[i] > 0.0 { bend(i, i + 1, right[i]) } else { 0.0 }).collect();
        let w: Vec<f32> = (0..W * H).map(|i| if down[i] > 0.0 { bend(i, i + W, down[i]) } else { 0.0 }).collect();
        for _ in 0..24 {
            for half in 0..2 {
                for y in 0..H {
                    let mut x = (y + half) % 2;
                    while x < W {
                        let i = y * W + x;
                        let (mut a, mut b) = (sure[i] * d[i].0, sure[i] + 1e-6);
                        if x > 0 { a += r[i - 1] * v[i - 1]; b += r[i - 1]; }
                        if x + 1 < W { a += r[i] * v[i + 1]; b += r[i]; }
                        if y > 0 { a += w[i - W] * v[i - W]; b += w[i - W]; }
                        if y + 1 < H { a += w[i] * v[i + W]; b += w[i]; }
                        v[i] += 1.75 * (a / b - v[i]);
                        x += 2;
                    }
                }
            }
        }
        v.iter_mut().for_each(|v| *v = v.clamp(0.01, 9.0));
    }
    v
}

/// Holes get what lies around them, from coarse to fine.
fn fill(d: &[(f32, f32)]) -> Vec<f32> {
    fn go(d: &[(f32, f32)], w: usize, h: usize) -> Vec<f32> {
        if w <= 2 || h <= 2 {
            let (a, b) = d.iter().fold((0.0, 1e-9), |s, v| (s.0 + v.0 * v.1, s.1 + v.1));
            return vec![if a > 0.0 { a / b } else { 0.3 }; w * h];
        }
        let (hw, hh) = (w.div_ceil(2), h.div_ceil(2));
        let mut half = vec![(0f32, 0f32); hw * hh];
        for y in 0..h {
            for x in 0..w {
                let (s, c) = d[y * w + x];
                let o = &mut half[y / 2 * hw + x / 2];
                o.0 += s * c; o.1 += c;
            }
        }
        for o in &mut half { if o.1 > 0.0 { *o = (o.0 / o.1, o.1.min(1.0)); } }
        let low = go(&half, hw, hh);
        (0..w * h).map(|i| { let (s, c) = d[i]; let c = c.min(1.0); s * c + low[i / w / 2 * hw + i % w / 2] * (1.0 - c) }).collect()
    }
    go(d, W, H)
}

/// Small enough to send: steps from left to right, high and low bytes apart.
pub fn write(d: &[f32], to: &Path) -> anyhow::Result<()> {
    let v: Vec<u16> = d.iter().map(|v| (f64::from(*v) * NEAR).round().clamp(0.0, 65535.0) as u16).collect();
    let step = |i: usize| v[i].wrapping_sub(if i % W == 0 { 0 } else { v[i - 1] });
    let mut z = GzEncoder::new(std::fs::File::create(to)?, Compression::new(8));
    z.write_all(&(0..v.len()).map(|i| (step(i) >> 8) as u8).chain((0..v.len()).map(|i| step(i) as u8)).collect::<Vec<_>>())?;
    z.finish()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A wall 3 m ahead with a cupboard 1.5 m ahead on the left, a hole in the
    /// wall and dust in the air.
    #[test]
    fn walls_become_even_and_edges_stay() {
        let near = |i: usize| i % W < 150;
        let rgb: Vec<u8> = (0..W * H).flat_map(|i| if near(i) { [120, 70, 40] } else { [210, 205, 195] }).collect();
        let d: Vec<(f32, f32)> = (0..W * H).map(|i| {
            let (x, y) = (i % W, i / W);
            if (250..310).contains(&x) && (60..120).contains(&y) { return (0.0, 0.0) }
            if (i * 7919) % 97 == 0 { return (2.0, 0.6) }
            (if near(i) { 1.0 / 1.5 } else { 1.0 / 3.0 } + ((i * 31) % 11) as f32 * 0.004 - 0.02, 0.9)
        }).collect();
        let v = calm(&d, &rgb);
        let at = |x: usize, y: usize| 1.0 / v[y * W + x];
        for (x, y, m) in [(60, 100, 1.5), (147, 100, 1.5), (153, 100, 3.0), (280, 90, 3.0), (350, 200, 3.0)] {
            assert!((at(x, y) - m).abs() < 0.12 * m, "{x} {y}: {} instead of {m}", at(x, y));
        }
    }
    /// One flat point as large as a wall, two metres ahead.
    #[test]
    fn a_wall_is_found_where_it_stands() {
        let wall = Points((0..400).map(|i| Point { at: [(i % 20) as f64 * 0.3 - 2.9, (i / 20) as f64 * 0.3 - 2.9, 2.0], axes: [[0.25, 0.0, 0.0], [0.0, 0.25, 0.0], [0.0, 0.0, 0.005]], lies: Some([0.0, 0.0, 1.0]), big: 0.25, alpha: 0.95 }).collect());
        let e = Eye { r: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], at: [0.0, 0.0, 0.5], lens: [0.5, 0.5 * W as f64 / H as f64, 0.5, 0.5] };
        let d = look(&wall, &e);
        for (x, y) in [(192, 108), (100, 60), (300, 180)] {
            assert!((1.0 / d[y * W + x].0 - 1.5).abs() < 0.02, "{:?}", d[y * W + x]);
        }
    }
}
