//! The film's own pictures for the browser, in two sizes, each with how far
//! away everything in it is.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::Context;

use crate::deep::{self, Points};
use crate::frames::Film;
use crate::model::Part;
use crate::tools::{Tools, command, run};

/// Longest side of the clear and of the quick pictures.
const LARGE: u32 = 2560;
const SMALL: u32 = 1280;
/// Every picture once more, tiny, to know where things end.
const GW: usize = deep::W * 2;
const GH: usize = deep::H * 2;

/// All files that belong to one picture.
pub fn files(name: &str) -> [String; 3] {
    let n = name.trim_end_matches(".jpg");
    [format!("s-{n}.jpg"), format!("l-{n}.jpg"), format!("d-{n}.deep")]
}

/// ffmpeg's words for "one of these pictures": halves of halves, because a long
/// row of sums is too deep for it.
fn any(n: &[usize]) -> String {
    match n {
        [] => "0".into(),
        [one] => format!("eq(n\\,{})", one - 1),
        _ => { let (a, b) = n.split_at(n.len() / 2); format!("({}+{})", any(a), any(b)) }
    }
}

/// `rate`: how many pictures a second the names count.
pub async fn take(t: &Tools, film: &Film, dir: &Path, names: &[String], rate: f64) -> anyhow::Result<()> {
    let raw = dir.join("rawphotos");
    std::fs::create_dir_all(&raw)?;
    let mut number: Vec<usize> = names.iter().filter_map(|n| n.trim_end_matches(".jpg").parse::<usize>().ok()).collect();
    number.sort_unstable();
    // the same pictures the way was found with, larger
    let fit = |s: u32| format!("scale=w={0}:h={0}:force_original_aspect_ratio=decrease:force_divisible_by=2:flags=lanczos", s.min(film.size));
    let pick = any(&number);
    let how = format!("[0:v:0]fps={rate:.4},select='{pick}',{}split=3[a][b][c];[a]{}[l];[b]{}[s];[c]scale={GW}:{GH}:flags=area,format=rgb24[g]", film.colours(), fit(LARGE), fit(SMALL));
    let mut c = command(&t.ffmpeg);
    c.args(["-y", "-hide_banner", "-loglevel", "error", "-threads", &t.threads.to_string(), "-i"]).arg(&film.path).arg("-filter_complex").arg(&how);
    for (k, q) in [("l", "3"), ("s", "4")] {
        c.args(["-map", &format!("[{k}]"), "-fps_mode", "passthrough", "-q:v", q, "-pix_fmt", "yuvj420p"]).arg(raw.join(format!("{k}-%06d.jpg")));
    }
    c.args(["-map", "[g]", "-fps_mode", "passthrough", "-f", "rawvideo"]).arg(dir.join("guide.rgb"));
    run(c, &dir.join("photos.log")).await?;
    for (i, n) in number.iter().enumerate() {
        let to = files(&format!("{n:06}"));
        std::fs::rename(raw.join(format!("s-{:06}.jpg", i + 1)), dir.join(&to[0]))?;
        std::fs::rename(raw.join(format!("l-{:06}.jpg", i + 1)), dir.join(&to[1]))?;
    }
    let _ = std::fs::remove_dir_all(&raw);
    Ok(())
}

/// Works out how far away everything is, for the pictures of one part.
pub struct Deep<'a> {
    dir: &'a Path,
    points: Points,
    guide: Vec<u8>,
    bend: Vec<(f64, f64)>,
    eyes: Vec<(&'a str, deep::Eye)>,
    order: Vec<&'a String>,
}
impl<'a> Deep<'a> {
    /// `all`: the names of the pictures of all parts, as they were given to `take`.
    pub fn new(dir: &'a Path, spz: &Path, part: &'a Part, all: &'a [String]) -> anyhow::Result<Self> {
        let mut order: Vec<&String> = all.iter().collect();
        order.sort();
        Ok(Self { dir, points: Points::read(spz)?, guide: std::fs::read(dir.join("guide.rgb"))?, bend: part.bend(deep::W, deep::H), eyes: part.eyes(&part.stand()), order })
    }
    pub fn len(&self) -> usize {
        self.eyes.len()
    }
    /// The picture in the size of the distances, made straight.
    fn tiny(&self, name: &str) -> anyhow::Result<Vec<u8>> {
        let size = GW * GH * 3;
        let i = self.order.iter().position(|n| *n == name).context("a picture without a number")?;
        let g = self.guide.get(i * size..(i + 1) * size).with_context(|| format!("no small picture of {name}"))?;
        let at = |v: f64, n: usize| ((v * n as f64).max(0.0) as usize).min(n - 1);
        Ok(self.bend.iter().flat_map(|(u, v)| { let o = (at(*v, GH) * GW + at(*u, GW)) * 3; [g[o], g[o + 1], g[o + 2]] }).collect())
    }
    /// Some of the pictures, so that the caller can give a sign of life in between.
    pub fn some(&self, which: std::ops::Range<usize>, threads: usize) -> anyhow::Result<()> {
        let next = AtomicUsize::new(which.start);
        std::thread::scope(|s| {
            let all: Vec<_> = (0..threads).map(|_| s.spawn(|| -> anyhow::Result<()> {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= which.end.min(self.eyes.len()) { return Ok(()) }
                    let (name, eye) = &self.eyes[i];
                    deep::write(&deep::calm(&deep::look(&self.points, eye), &self.tiny(name)?), &self.dir.join(&files(name)[2]))?;
                }
            })).collect();
            all.into_iter().try_for_each(|h| h.join().map_err(|_| anyhow::anyhow!("a thread stopped"))?)
        })
    }
}
