//! From the trained PLY to a small file for the browser: soft dust and pieces
//! far outside the house are taken out, sizes become metres, and the rest is
//! packed as SPZ version 2 (about a tenth of the size).

use std::io::Write;
use std::path::Path;

use anyhow::{Context, bail, ensure};
use flate2::Compression;
use flate2::write::GzEncoder;

use crate::math::{V3, add, mul};

/// Harmonics kept for each colour: 3 for the first degree, 8 for two.
const BANDS: [usize; 4] = [0, 3, 8, 15];

pub struct Packed {
    pub count: usize,
    pub bytes: u64,
}

/// `keep`: is this point (in metres) part of the house?
pub fn pack(ply: &Path, out: &Path, scale: f64, shift: V3, degree: usize, keep: impl Fn(V3) -> bool) -> anyhow::Result<Packed> {
    let data = std::fs::read(ply)?;
    let end = data.windows(11).take(20_000).position(|w| w == b"end_header\n").context("no PLY header")? + 11;
    let head = std::str::from_utf8(&data[..end])?;
    ensure!(head.contains("format binary_little_endian"), "PLY is not binary");
    let mut n = 0usize;
    let mut names = Vec::new();
    let mut here = false;
    for l in head.lines() {
        let w: Vec<&str> = l.split_whitespace().collect();
        match w.as_slice() {
            ["element", "vertex", c] => { n = c.parse()?; here = true; }
            ["element", ..] => here = false,
            ["property", "float", name] if here => names.push(*name),
            ["property", ..] if here => bail!("unexpected column: {l}"),
            _ => {}
        }
    }
    let at = |k: &str| names.iter().position(|x| *x == k).with_context(|| format!("no column {k}"));
    let (x, dc, op, sc, ro) = (at("x")?, at("f_dc_0")?, at("opacity")?, at("scale_0")?, at("rot_0")?);
    let rest = names.iter().filter(|k| k.starts_with("f_rest_")).count() / 3;
    let from = if rest > 0 { at("f_rest_0")? } else { 0 };
    let degree = (0..=degree.min(3)).rev().find(|d| BANDS[*d] <= rest).unwrap_or(0);
    let bands = BANDS[degree];
    let w = names.len();
    ensure!(data.len() >= end + n * w * 4, "PLY is cut off");
    let get = |i: usize, c: usize| { let p = end + (i * w + c) * 4; f32::from_le_bytes([data[p], data[p + 1], data[p + 2], data[p + 3]]) };
    let grow = scale.ln() as f32;

    let place = |i: usize| add(mul([get(i, x) as f64, get(i, x + 1) as f64, get(i, x + 2) as f64], scale), shift);
    let kept: Vec<usize> = (0..n).filter(|&i| {
        let a = 1.0 / (1.0 + (-get(i, op)).exp());
        let big = (0..3).map(|k| get(i, sc + k)).fold(f32::MIN, f32::max) + grow;
        a > 0.02 && big.is_finite() && big < 1.6 && (0..3).all(|k| get(i, x + k).is_finite()) && keep(place(i))
    }).collect();
    let n = kept.len();
    ensure!(n > 0, "nothing is left of the house");

    let mut b = Vec::with_capacity(16 + n * (20 + bands * 3));
    b.extend(0x5053_474e_u32.to_le_bytes());
    b.extend(2u32.to_le_bytes());
    b.extend((n as u32).to_le_bytes());
    const FINE: u8 = 12;
    b.extend([degree as u8, FINE, 0, 0]);
    for &i in &kept {
        for v in place(i) {
            let f = ((v * f64::from(1u32 << FINE)).round() as i32).clamp(-8_388_608, 8_388_607);
            b.extend(&f.to_le_bytes()[..3]);
        }
    }
    let byte = |v: f32| v.round().clamp(0.0, 255.0) as u8;
    b.extend(kept.iter().map(|&i| byte(255.0 / (1.0 + (-get(i, op)).exp()))));
    // colours: (colour - 0.5) / 0.15 as the format wants it
    b.extend(kept.iter().flat_map(|&i| (0..3).map(move |k| (i, k))).map(|(i, k)| byte((get(i, dc + k) * 0.15 + 0.5) * 255.0)));
    b.extend(kept.iter().flat_map(|&i| (0..3).map(move |k| (i, k))).map(|(i, k)| byte((get(i, sc + k) + grow + 10.0) * 16.0)));
    for &i in &kept {
        let mut q = [get(i, ro + 1), get(i, ro + 2), get(i, ro + 3), get(i, ro)];
        let l = q.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9) * if q[3] < 0.0 { -1.0 } else { 1.0 };
        q = q.map(|v| v / l);
        b.extend((0..3).map(|k| byte(q[k] * 127.5 + 127.5)));
    }
    for &i in &kept {
        for h in 0..bands {
            for k in 0..3 {
                // coarse steps pack much better and cannot be seen
                let step = if h < 3 { 8.0 } else { 16.0 };
                let v = get(i, from + k * rest + h) * 128.0 + 128.0;
                b.push(((v / step).round() * step).clamp(0.0, 255.0) as u8);
            }
        }
    }
    let mut z = GzEncoder::new(std::fs::File::create(out)?, Compression::new(6));
    z.write_all(&b)?;
    z.finish()?.sync_all()?;
    Ok(Packed { count: n, bytes: std::fs::metadata(out)?.len() })
}
