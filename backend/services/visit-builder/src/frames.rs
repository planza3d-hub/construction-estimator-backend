//! From the film to clear, still pictures: three times as many as needed are
//! taken and the sharpest of each three is kept, because a walking person's
//! film is blurred now and then.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use anyhow::{Context, ensure};
use serde_json::Value;
use tokio::io::AsyncReadExt;

use crate::Told;
use crate::tools::{Tools, command};

pub struct Film {
    pub path: PathBuf,
    pub seconds: f64,
    pub fps: f64,
    /// Longest side.
    pub size: u32,
    /// Filmed for bright screens; needs turning into normal colours.
    pub hdr: bool,
}

pub async fn probe(t: &Tools, path: PathBuf) -> anyhow::Result<Film> {
    let out = command(&t.ffprobe).args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height,r_frame_rate,avg_frame_rate,color_transfer:format=duration", "-of", "json"]).arg(&path).output().await?;
    let v: Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    let s = &v["streams"][0];
    let ratio = |k: &str| s[k].as_str().and_then(|r| r.split_once('/')).and_then(|(a, b)| Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?)).filter(|f| f.is_finite() && *f > 0.0);
    let (w, h) = (s["width"].as_u64().unwrap_or(0) as u32, s["height"].as_u64().unwrap_or(0) as u32);
    let seconds = v["format"]["duration"].as_str().and_then(|d| d.parse().ok()).unwrap_or(0.0);
    if w == 0 || seconds <= 0.0 {
        return Err(Told::new("This video cannot be opened. Please export it again as MP4 and upload it once more."));
    }
    if w.max(h) < 960 {
        return Err(Told::new("This video is too small to see the rooms clearly. Please film in Full HD or, better, 4K. Videos sent through WhatsApp lose their quality: upload the original from the phone."));
    }
    if seconds < 8.0 {
        return Err(Told::new("This video is too short. Walk slowly through the whole home, about 20 seconds for each room."));
    }
    if seconds > 20.0 * 60.0 {
        return Err(Told::new("This video is longer than 20 minutes. Please upload it in two or more videos, for example one for each floor."));
    }
    Ok(Film { path, seconds, fps: ratio("avg_frame_rate").or(ratio("r_frame_rate")).unwrap_or(30.0), size: w.max(h), hdr: matches!(s["color_transfer"].as_str(), Some("arib-std-b67" | "smpte2084")) })
}

impl Film {
    /// Colours as a normal screen shows them, before anything else.
    pub fn colours(&self) -> &'static str {
        if self.hdr { "zscale=t=linear:npl=203,format=gbrpf32le,zscale=p=bt709,tonemap=mobius:desat=0,zscale=t=bt709:m=bt709:r=tv,format=yuv420p," } else { "" }
    }
}

const W: usize = 640;
const H: usize = 360;

/// How much fine detail a small grey picture has: blur takes it away.
fn sharpness(p: &[u8]) -> f64 {
    let (mut sum, mut sq, mut n) = (0.0, 0.0, 0.0);
    for y in 1..H - 1 {
        for x in 1..W - 1 {
            let i = y * W + x;
            let v = f64::from(4 * i32::from(p[i]) - i32::from(p[i - 1]) - i32::from(p[i + 1]) - i32::from(p[i - W]) - i32::from(p[i + W]));
            sum += v;
            sq += v * v;
            n += 1.0;
        }
    }
    sq / n - (sum / n).powi(2)
}
fn differs(a: &[u8], b: &[u8]) -> f64 {
    a.iter().zip(b).step_by(7).map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / (a.len() / 7) as f64
}

/// A small picture for comparing: every tenth point, brightness without its mean.
fn thumb(p: &[u8]) -> Vec<f32> {
    const S: usize = 10;
    let mut v: Vec<f32> = (0..H / S).flat_map(|y| (0..W / S).map(move |x| (x, y))).map(|(x, y)| (0..S).map(|j| p[((y * S + j) * W + x * S)..][..S].iter().map(|v| u32::from(*v)).sum::<u32>()).sum::<u32>() as f32 / (S * S) as f32).collect();
    let mean = v.iter().sum::<f32>() / v.len() as f32;
    v.iter_mut().for_each(|a| *a -= mean);
    v
}

/// Marks pictures inside a fade from one scene to the next. There two rooms are
/// seen at once, and they would end up in the same place. Such a picture is a
/// mix of the one before and the one after, which no movement looks like.
fn fades(v: &[Vec<f32>], rate: f64) -> Vec<bool> {
    let w = ((rate * 0.34).round() as usize).max(1);
    let mut out = vec![false; v.len()];
    let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>() / a.len() as f32;
    for i in w..v.len().saturating_sub(w) {
        let (a, m, b) = (&v[i - w], &v[i], &v[i + w]);
        if dot(a, b) / ((dot(a, a) * dot(b, b)).sqrt() + 4.0) > 0.75 {
            continue;
        }
        let d: Vec<f32> = a.iter().zip(b).map(|(a, b)| a - b).collect();
        let of_b: Vec<f32> = m.iter().zip(b).map(|(m, b)| m - b).collect();
        let k = dot(&of_b, &d) / (dot(&d, &d) + 1.0);
        let left: Vec<f32> = of_b.iter().zip(&d).map(|(o, d)| o - k * d).collect();
        if (0.15..0.85).contains(&k) && dot(&left, &left).sqrt() < 0.24 * (dot(&d, &d).sqrt() + 1.0) {
            out[i - w..=i + w].fill(true);
        }
    }
    out
}

pub struct Shot {
    pub name: String,
    /// Seconds from the start of the film.
    pub at: f64,
    pub sharp: f64,
    pub light: f64,
}

/// `per_second` pictures of at most `size` pixels into `dir`. Also says how many
/// pictures a second the names count.
pub async fn take(t: &Tools, film: &Film, dir: &Path, per_second: f64, size: u32, mut tell: impl FnMut(f64)) -> anyhow::Result<(Vec<Shot>, f64)> {
    let raw = dir.with_file_name("raw");
    std::fs::create_dir_all(&raw)?;
    std::fs::create_dir_all(dir)?;
    let group = ((film.fps / per_second).floor() as usize).clamp(1, 3);
    let rate = per_second * group as f64;
    let size = size.min(film.size);
    let how = format!(
        "[0:v:0]fps={rate:.4},{}split=2[a][b];[a]scale=w={size}:h={size}:force_original_aspect_ratio=decrease:force_divisible_by=2:flags=lanczos[big];[b]scale={W}:{H}:flags=area,format=gray[small]",
        film.colours()
    );
    let log = std::fs::File::create(dir.with_file_name("frames.log"))?;
    let mut run = command(&t.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-threads", &t.threads.to_string(), "-i"]).arg(&film.path)
        .args(["-filter_complex", &how, "-map", "[big]", "-qmin", "1", "-q:v", "2", "-pix_fmt", "yuvj420p"]).arg(raw.join("%06d.jpg"))
        .args(["-map", "[small]", "-f", "rawvideo", "pipe:1"])
        .stdout(Stdio::piped()).stderr(log).spawn()?;
    let mut out = run.stdout.take().context("no pictures come out")?;
    let all = film.seconds * rate;
    let mut p = vec![0u8; W * H];
    let mut best: Option<(f64, usize, Vec<u8>)> = None;
    let mut last: Vec<u8> = Vec::new();
    let mut shots: Vec<Shot> = Vec::new();
    let mut small: Vec<Vec<f32>> = Vec::new();
    let mut n = 0usize;
    let mut keep = |b: Option<(f64, usize, Vec<u8>)>| {
        let Some((sharp, i, p)) = b else { return };
        // standing still brings nothing new
        if last.is_empty() || differs(&last, &p) > 0.9 {
            let light = p.iter().map(|v| f64::from(*v)).sum::<f64>() / p.len() as f64;
            shots.push(Shot { name: format!("{:06}.jpg", i + 1), at: i as f64 / rate, sharp, light });
            last = p;
        }
    };
    while out.read_exact(&mut p).await.is_ok() {
        let s = sharpness(&p);
        if best.as_ref().is_none_or(|b| s > b.0) {
            best = Some((s, n, p.clone()));
        }
        small.push(thumb(&p));
        n += 1;
        if n % group == 0 {
            keep(best.take());
            tell(n as f64 / all);
        }
    }
    keep(best.take());
    drop(out);
    let ok = run.wait().await?;
    ensure!(ok.success() || n > 30, "ffmpeg ended with {ok}: {}", std::fs::read_to_string(dir.with_file_name("frames.log")).unwrap_or_default());
    let fade = fades(&small, rate);
    let before = shots.len();
    shots.retain(|s| !fade[(s.at * rate).round() as usize]);
    if shots.len() < before {
        tracing::info!(left_out = before - shots.len(), "pictures inside fades");
    }
    for s in &shots {
        std::fs::rename(raw.join(&s.name), dir.join(&s.name))?;
    }
    std::fs::remove_dir_all(&raw)?;
    if !shots.is_empty() && shots.iter().map(|s| s.light).sum::<f64>() / (shots.len() as f64) < 22.0 {
        return Err(Told::new("The video is too dark. Please film in the daytime with the curtains open and all lights on."));
    }
    Ok((shots, rate))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fades_are_found_and_turning_is_not() {
        // two scenes with lamps and cupboards in different places
        let scene = |seed: usize, shift: usize| -> Vec<u8> { (0..W * H).map(|i| { let (x, y) = ((i % W + shift) / 40, i / W / 40); (((x * 7 + y * 13 + seed) * 2_654_435_761) >> 7 & 0xff) as u8 }).collect() };
        let mix = |k: f32| -> Vec<u8> { scene(1, 0).iter().zip(scene(99, 0)).map(|(a, b)| (f32::from(*a) * (1.0 - k) + f32::from(b) * k) as u8).collect() };
        let fade: Vec<Vec<f32>> = (0..24).map(|i| thumb(&mix(((i as f32 - 10.0) / 4.0).clamp(0.0, 1.0)))).collect();
        let f = fades(&fade, 9.0);
        assert!(f[11] && f[12] && f[13] && !f[2] && !f[21]);
        let turn: Vec<Vec<f32>> = (0..24).map(|i| thumb(&scene(1, i * 25))).collect();
        assert!(!fades(&turn, 9.0).contains(&true));
        let cut: Vec<Vec<f32>> = (0..24).map(|i| thumb(&scene(if i < 12 { 1 } else { 99 }, 0))).collect();
        assert!(!fades(&cut, 9.0).contains(&true));
    }
    #[test]
    fn blur_is_less_sharp() {
        let hard: Vec<u8> = (0..W * H).map(|i| if (i % W / 8 + i / W / 8) % 2 == 0 { 30 } else { 220 }).collect();
        let soft: Vec<u8> = (0..W * H).map(|i| if i < 3 || i + 3 >= hard.len() { 120 } else { (hard[i - 3..=i + 3].iter().map(|v| u32::from(*v)).sum::<u32>() / 7) as u8 }).collect();
        assert!(sharpness(&hard) > 2.0 * sharpness(&soft));
        assert!(differs(&hard, &hard) < 0.1 && differs(&hard, &soft) > 1.0);
    }
}
