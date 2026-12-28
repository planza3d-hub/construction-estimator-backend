//! From the film to the finished place, step by step.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::Context;
use futures_util::TryStreamExt;
use serde_json::{Value, json};

use crate::frames::{self, Film, Shot};
use crate::math::{len, sub};
use crate::model::Part;
use crate::post::{Job, Post};
use crate::tools::{Tools, command, run};
use crate::{Told, deep, photos, splats};

/// What is going on, for the person who waits.
pub struct Now(Mutex<(String, f64)>);
impl Now {
    pub fn new() -> Self {
        Self(Mutex::new(("Starting".into(), 0.0)))
    }
    pub fn set(&self, step: &str, progress: f64) {
        let mut n = self.0.lock().unwrap_or_else(|e| e.into_inner());
        *n = (step.to_string(), progress.max(n.1).min(0.99));
    }
    pub fn get(&self) -> (String, f64) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

pub struct Quality {
    /// Pictures for each second of film.
    per_second: f64,
    most: f64,
    pixels: u32,
    /// Training steps for each picture, and between which limits.
    each: usize,
    steps: (usize, usize),
    points: usize,
    details: usize,
}
impl Quality {
    fn of(name: &str) -> Self {
        match name {
            "quick" => Self { per_second: 2.0, most: 400.0, pixels: 1280, each: 20, steps: (3000, 6000), points: 500_000, details: 3000 },
            "best" => Self { per_second: 4.0, most: 1400.0, pixels: 1920, each: 80, steps: (10_000, 30_000), points: 2_000_000, details: 6000 },
            _ => Self { per_second: 3.0, most: 900.0, pixels: 1600, each: 40, steps: (6000, 15_000), points: 1_000_000, details: 6000 },
        }
    }
}

/// Fewer pictures than this do not make a place to stand in.
const FEWEST: usize = 20;

pub async fn build(t: &Tools, post: &Post, job: &Job, dir: &Path, now: &Now) -> anyhow::Result<Value> {
    let q = Quality::of(&job.quality);
    let path = dir.join(format!("film.{}", job.ext));
    now.set("Getting the video", 0.0);
    post.film(job, &path, |k| now.set("Getting the video", k * 0.02)).await?;
    let film = frames::probe(t, path).await?;

    let per_second = q.per_second.min(q.most / film.seconds).min(film.fps);
    let images = dir.join("images");
    // the copy for the browser is made beside the pictures: both only need the processor
    let copy = watch(t, &film, dir);
    let shots = async { frames::take(t, &film, &images, per_second, q.pixels, |k| now.set("Choosing the sharpest pictures", 0.02 + k * 0.08)).await };
    let (shots, copy) = tokio::join!(shots, copy);
    let (shots, rate) = shots?;
    copy?;
    if shots.len() < 14 {
        return Err(Told::new("Nothing moves in this video. Walk slowly through the home and film while walking."));
    }

    let parts = places(t, &q, dir, shots.len(), now).await?;
    let times: HashMap<String, f64> = shots.iter().map(|s| (s.name.clone(), s.at)).collect();
    let sum: usize = parts.iter().map(|(_, p)| p.len()).sum();
    tracing::info!(pictures = shots.len(), placed = sum, parts = parts.len(), "the way is known");

    // the film's own pictures, large: they are what the visitor sees
    let placed: Vec<String> = parts.iter().flat_map(|(_, p)| p.names()).map(str::to_string).collect();
    now.set("Preparing the clear pictures", 0.34);
    photos::take(t, &film, dir, &placed, rate).await?;

    let mut out = Vec::new();
    let mut done = 0.0;
    for (i, (model, part)) in parts.iter().enumerate() {
        let share = part.len() as f64 / sum as f64;
        let from = 0.35 + done * 0.6;
        let step = if parts.len() > 1 { format!("Building the home in 3D, part {} of {}", i + 1, parts.len()) } else { "Building the home in 3D".to_string() };
        now.set(&step, from);
        out.push(train(t, &q, dir, i, model, part, &placed, &times, |k| now.set(&step, from + k * share * 0.6)).await?);
        done += share;
    }

    now.set("Bringing everything back", 0.95);
    let stills = stills(t, dir, &shots, &parts, &times).await?;
    let mut poster = (f64::MIN, String::new());
    let mut list = Vec::new();
    for (i, (shot, part)) in stills.iter().enumerate() {
        let name = format!("still-{i:02}.jpg");
        post.send(job.run, &dir.join(&name), &name).await?;
        // bright and full of detail makes the best title picture
        let good = shot.sharp.max(1.0).ln() + (shot.light / 60.0).min(2.0);
        if good > poster.0 {
            poster = (good, name.clone());
        }
        list.push(json!({ "file": name, "part": part, "at": (shot.at * 100.0).round() / 100.0 }));
    }
    for (i, _) in parts.iter().enumerate() {
        let name = format!("part-{i}.spz");
        post.send(job.run, &dir.join(&name), &name).await?;
    }
    let names: Vec<String> = placed.iter().flat_map(|n| photos::files(n)).collect();
    // many small files: a few at a time, or a far-away machine waits more than it sends
    futures_util::stream::iter(names.iter().map(Ok)).try_for_each_concurrent(6, |n| async move { post.send(job.run, &dir.join(n), n).await }).await?;
    post.send(job.run, &dir.join("watch.mp4"), "watch.mp4").await?;
    Ok(json!({
        "v": job.run.simple().to_string()[..8], "seconds": film.seconds, "pictures": shots.len(), "placed": sum,
        "parts": out, "stills": list, "poster": poster.1, "watch": "watch.mp4",
    }))
}

/// A copy of the film every browser plays, ready to start at once.
async fn watch(t: &Tools, film: &Film, dir: &Path) -> anyhow::Result<()> {
    let mut c = command(&t.ffmpeg);
    c.args(["-y", "-hide_banner", "-loglevel", "error", "-threads", &(t.threads / 2).max(2).to_string(), "-i"]).arg(&film.path)
        .args(["-map", "0:v:0", "-map", "0:a:0?", "-vf", &format!("{}scale=w=1920:h=1920:force_original_aspect_ratio=decrease:force_divisible_by=2", film.colours())])
        .args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "23", "-pix_fmt", "yuv420p", "-r", "30", "-c:a", "aac", "-b:a", "128k", "-movflags", "+faststart"]).arg(dir.join("watch.mp4"));
    run(c, &dir.join("watch.log")).await
}

/// Where was each picture taken? Pieces of the film that do not connect
/// (a cut, a dark door) become parts of their own.
async fn places(t: &Tools, q: &Quality, dir: &Path, pictures: usize, now: &Now) -> anyhow::Result<Vec<(PathBuf, Part)>> {
    const STEP: &str = "Finding the way that was walked";
    let (images, db, sparse) = (dir.join("images"), dir.join("way.db"), dir.join("sparse"));
    std::fs::create_dir_all(&sparse)?;
    let threads = t.threads.to_string();
    // the logs say how far it is; the numbers are what this usually takes
    let watch = |log: PathBuf, mark: &'static str, from: f64, to: f64| async move {
        loop {
            tokio::time::sleep(Duration::from_secs(3)).await;
            let n = tokio::fs::read(&log).await.map(|b| String::from_utf8_lossy(&b).matches(mark).count()).unwrap_or(0);
            now.set(STEP, from + (to - from) * (n as f64 / pictures as f64).min(1.0));
        }
    };
    let mut c = t.colmap("feature_extractor");
    c.arg("--image_path").arg(&images).arg("--database_path").arg(&db)
        .args(["--ImageReader.single_camera", "1", "--ImageReader.camera_model", "OPENCV", "--FeatureExtraction.use_gpu", "0", "--FeatureExtraction.num_threads", &threads])
        .args(["--FeatureExtraction.max_image_size", "1600", "--SiftExtraction.max_num_features", &q.details.to_string(), "--SiftExtraction.peak_threshold", "0.004"]);
    now.set(STEP, 0.1);
    let log = dir.join("features.log");
    tokio::select! { r = run(c, &log) => r?, () = watch(log.clone(), "Processed file", 0.1, 0.14) => {} }

    let mut c = t.colmap("sequential_matcher");
    c.arg("--database_path").arg(&db)
        .args(["--FeatureMatching.use_gpu", "0", "--FeatureMatching.num_threads", &threads, "--SequentialMatching.overlap", "10", "--SequentialMatching.quadratic_overlap", "1"]);
    let log = dir.join("matches.log");
    tokio::select! { r = run(c, &log) => r?, () = watch(log.clone(), "Processing image", 0.14, 0.26) => {} }

    // Coming back to a room, or a cut and then the same room again: a few
    // pictures from the whole film are compared with each other. Two doors
    // look alike, so this has to be certain.
    let mut names: Vec<String> = std::fs::read_dir(&images)?.flatten().map(|f| f.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    let few: Vec<&String> = names.iter().step_by(names.len().div_ceil(70)).collect();
    let pairs: Vec<String> = few.iter().enumerate().flat_map(|(i, a)| few.iter().skip(i + 2).map(move |b| format!("{a} {b}"))).collect();
    let list = dir.join("far.txt");
    std::fs::write(&list, pairs.join("\n"))?;
    let mut c = t.colmap("matches_importer");
    c.arg("--database_path").arg(&db).arg("--match_list_path").arg(&list)
        .args(["--match_type", "pairs", "--FeatureMatching.use_gpu", "0", "--FeatureMatching.num_threads", &threads, "--TwoViewGeometry.min_num_inliers", "40"]);
    now.set(STEP, 0.26);
    run(c, &dir.join("far.log")).await?;

    let mut c = t.colmap("global_mapper");
    c.arg("--image_path").arg(&images).arg("--database_path").arg(&db).arg("--output_path").arg(&sparse).args(["--GlobalMapper.random_seed", "1"]);
    now.set(STEP, 0.29);
    let lost = || Told::new("The way through the home cannot be followed in this video. Please film again: walk slowly and steadily, turn slowly, keep the lights on, and go through every door without a cut.");
    if let Err(e) = run(c, &dir.join("way.log")).await {
        tracing::warn!("{e:#}");
        return Err(lost());
    }
    now.set(STEP, 0.33);

    let mut parts = Vec::new();
    for d in std::fs::read_dir(&sparse)?.flatten().map(|d| d.path()).filter(|d| d.join("images.bin").is_file()) {
        let id = d.file_name().unwrap_or_default().to_string_lossy().into_owned();
        // straight pictures, as the training wants them
        let flat = dir.join(format!("flat-{id}"));
        let mut c = t.colmap("image_undistorter");
        c.arg("--image_path").arg(&images).arg("--input_path").arg(&d).arg("--output_path").arg(&flat).args(["--output_type", "COLMAP"]);
        run(c, &dir.join("flat.log")).await?;
        let text = flat.join("text");
        std::fs::create_dir_all(&text)?;
        let mut c = t.colmap("model_converter");
        c.arg("--input_path").arg(flat.join("sparse")).arg("--output_path").arg(&text).args(["--output_type", "TXT"]);
        run(c, &dir.join("text.log")).await?;
        let mut p = Part::read(&text)?;
        let mut c = t.colmap("model_converter");
        c.arg("--input_path").arg(&d).arg("--output_path").arg(&text).args(["--output_type", "TXT"]);
        run(c, &dir.join("text.log")).await?;
        p.film_lens(&text.join("cameras.txt"))?;
        std::fs::remove_dir_all(&text)?;
        if p.len() >= FEWEST.min(pictures / 4).max(8) {
            parts.push((flat, p));
        }
    }
    if parts.iter().map(|(_, p)| p.len()).sum::<usize>() * 4 < pictures {
        return Err(lost());
    }
    // in the order they were walked
    parts.sort_by(|a, b| a.1.names().next().cmp(&b.1.names().next()));
    Ok(parts)
}

#[allow(clippy::too_many_arguments)]
async fn train(t: &Tools, q: &Quality, dir: &Path, i: usize, model: &Path, part: &Part, all: &[String], times: &HashMap<String, f64>, mut tell: impl FnMut(f64)) -> anyhow::Result<Value> {
    let steps = (part.len() * q.each).clamp(q.steps.0, q.steps.1) / 1000 * 1000;
    let out = dir.join(format!("train-{i}"));
    std::fs::create_dir_all(&out)?;
    let log = dir.join(format!("train-{i}.log"));
    // a look now and then shows how far it is
    let look = (steps / 6).max(500);
    let mut c = command(&t.brush);
    let n = |v: usize| v.to_string();
    c.arg(model).args(["--total-steps", &n(steps), "--max-splats", &n(q.points), "--sh-degree", "1", "--max-resolution", &q.pixels.to_string()])
        // measured on pictures the training did not see: more points than this
        // make plain walls blotchy, fewer make furniture soft
        .args(["--growth-stop-iter", &n(steps * 7 / 10), "--growth-grad-threshold", "0.00002", "--refine-every", "100", "--ssim-weight", "0.3"])
        .args(["--eval-every", "10000000", "--export-every", &n(look), "--export-name", "p_{iter}.ply", "--export-path"]).arg(&out);
    let seen = || -> Vec<(usize, PathBuf)> {
        let mut v: Vec<_> = std::fs::read_dir(&out).into_iter().flatten().flatten().filter_map(|e| {
            let n = e.file_name().to_string_lossy().strip_prefix("p_")?.strip_suffix(".ply")?.parse().ok()?;
            Some((n, e.path()))
        }).collect();
        v.sort();
        v
    };
    {
        let work = run(c, &log);
        tokio::pin!(work);
        let start = std::time::Instant::now();
        let mut each = None::<f64>;
        loop {
            tokio::select! {
                r = &mut work => { r?; break; }
                () = tokio::time::sleep(Duration::from_secs(2)) => {
                    let v = seen();
                    if let Some((n, _)) = v.last() {
                        each = Some(each.unwrap_or(start.elapsed().as_secs_f64() / *n as f64));
                        // only the last one is needed
                        for (_, p) in &v[..v.len() - 1] { let _ = std::fs::remove_file(p); }
                    }
                    let by_time = each.map_or(0.0, |e| start.elapsed().as_secs_f64() / e / steps as f64 / 1.3);
                    let known = v.last().map_or(0.0, |(n, _)| *n as f64 / steps as f64);
                    tell(by_time.clamp(known, known + 0.16).min(0.98));
                }
            }
        }
    }
    let (_, ply) = seen().pop().context("the training left no result")?;
    let s = part.stand();
    let way = part.places(&s);
    let spz = dir.join(format!("part-{i}.spz"));
    // dust right where people walk, and anything far beyond the view from the balcony
    let keep = move |p| {
        let near = way.iter().map(|c| len(sub(p, *c))).fold(f64::MAX, f64::min);
        near > 0.12 && near < 70.0
    };
    let (scale, shift) = (s.scale, s.shift);
    let packed = tokio::task::spawn_blocking(move || splats::pack(&ply, &spz, scale, shift, 1, keep)).await??;
    let _ = std::fs::remove_dir_all(&out);
    let spz = dir.join(format!("part-{i}.spz"));
    let far = photos::Deep::new(dir, &spz, part, all)?;
    for from in (0..far.len()).step_by(64) {
        tokio::task::block_in_place(|| far.some(from..from + 64, t.threads))?;
        tokio::task::yield_now().await;
    }
    let (fov, shape) = part.view();
    let turn = crate::math::quat(&s.turn).map(|v| (v * 1e6).round() / 1e6);
    tracing::info!(part = i, points = packed.count, bytes = packed.bytes, steps, upright = s.clear, "part is ready");
    Ok(json!({ "file": format!("part-{i}.spz"), "count": packed.count, "bytes": packed.bytes, "turn": turn, "fov": fov, "shape": shape, "lens": { "flat": part.flat(), "film": part.film() }, "deep": [deep::W, deep::H], "path": part.path(&s, times) }))
}

/// Pictures along the way: for the title, the rooms and the reader.
async fn stills<'a>(t: &Tools, dir: &Path, shots: &'a [Shot], parts: &[(PathBuf, Part)], times: &HashMap<String, f64>) -> anyhow::Result<Vec<(&'a Shot, usize)>> {
    let home: HashMap<&str, usize> = parts.iter().enumerate().flat_map(|(i, (_, p))| p.names().map(move |n| (n, i))).collect();
    let known: Vec<(&Shot, usize)> = shots.iter().filter(|s| times.contains_key(&s.name)).filter_map(|s| Some((s, *home.get(s.name.as_str())?))).collect();
    let many = (known.last().map_or(0.0, |s| s.0.at) / 4.0).clamp(12.0, 40.0) as usize;
    let mut out = Vec::new();
    for k in 0..many.min(known.len()) {
        let (a, b) = (k * known.len() / many.min(known.len()), (k + 1) * known.len() / many.min(known.len()));
        let best = known[a..b.max(a + 1)].iter().max_by(|x, y| x.0.sharp.total_cmp(&y.0.sharp)).context("no picture")?;
        let name = format!("still-{:02}.jpg", out.len());
        let mut c = command(&t.ffmpeg);
        c.args(["-y", "-loglevel", "error", "-i"]).arg(dir.join("images").join(&best.0.name)).args(["-vf", "scale=w=1280:h=1280:force_original_aspect_ratio=decrease:force_divisible_by=2", "-q:v", "4"]).arg(dir.join(&name));
        run(c, &dir.join("still.log")).await?;
        out.push(*best);
    }
    Ok(out)
}
