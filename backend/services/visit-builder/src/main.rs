//! Turns the film of a finished house into a place to walk through.
//!
//! It runs where the graphics card is: this PC now, a rented machine later.
//! It has no port and no database; it asks `visits-service` for work, does it
//! with ffmpeg, COLMAP and Brush, and brings the files back.

mod deep;
mod frames;
mod math;
mod model;
mod photos;
mod post;
mod splats;
mod tools;
mod work;

use std::path::PathBuf;
use std::time::Duration;

use service_kit::env_or;

/// Something the person who filmed can do better, in plain words.
#[derive(Debug)]
pub struct Told(String);
impl Told {
    pub fn new(s: &str) -> anyhow::Error {
        anyhow::Error::new(Self(s.to_string()))
    }
}
impl std::fmt::Display for Told {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Told {}

const BROKEN: &str = "Something went wrong while building. Please try again; if it happens again, try the quality \"Quick\".";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // with a key of its own it does not need, and should not get, the others
    let internal = if env_or("BUILDER_KEY", "").is_empty() {
        Some(service_kit::init()?.internal)
    } else {
        service_kit::logs();
        None
    };
    let tools = tools::Tools::find()?;
    let post = post::Post::new(internal.as_deref())?;
    let root = PathBuf::from(env_or("BUILDER_DIR", &std::env::temp_dir().join("visit-builder").to_string_lossy()));
    std::fs::create_dir_all(&root)?;
    // what a stopped run left behind: only folders with the name of a run
    for d in std::fs::read_dir(&root)?.flatten().filter(|d| uuid::Uuid::parse_str(&d.file_name().to_string_lossy()).is_ok()) {
        let _ = std::fs::remove_dir_all(d.path());
    }
    let keep = env_or("BUILDER_KEEP", "") == "1";
    tracing::info!(threads = tools.threads, dir = %root.display(), "visit-builder waits for films");
    let mut quiet = false;
    loop {
        let job = tokio::select! {
            j = post.claim() => j,
            _ = tokio::signal::ctrl_c() => return Ok(()),
        };
        let job = match job {
            Ok(Some(j)) => j,
            Ok(None) => { quiet = false; tokio::time::sleep(Duration::from_secs(5)).await; continue }
            Err(e) => {
                if !quiet { tracing::warn!("{e:#}"); }
                quiet = true;
                tokio::time::sleep(Duration::from_secs(10)).await;
                continue;
            }
        };
        let dir = root.join(job.run.to_string());
        std::fs::create_dir_all(&dir)?;
        let now = work::Now::new();
        let start = std::time::Instant::now();
        tracing::info!(run = %job.run, quality = job.quality, mb = job.size / 1_000_000, "a film came");
        let alive = async {
            loop {
                let (step, k) = now.get();
                if !post.beat(job.run, &step, k).await { return }
                tokio::time::sleep(Duration::from_secs(4)).await;
            }
        };
        tokio::select! {
            r = work::build(&tools, &post, &job, &dir, &now) => {
                let r = match r {
                    Ok(v) => { tracing::info!(seconds = start.elapsed().as_secs(), "the home is ready"); post.end(job.run, Some(v), "").await }
                    Err(e) => {
                        tracing::error!("{e:#}");
                        let said = e.downcast_ref::<Told>().map_or(BROKEN, |t| t.0.as_str());
                        post.end(job.run, None, said).await
                    }
                };
                if let Err(e) = r { tracing::error!("the result could not be handed over: {e:#}") }
            }
            () = alive => tracing::info!("this work was stopped"),
            _ = tokio::signal::ctrl_c() => return Ok(()),
        }
        if !keep {
            // programs that were just stopped may hold their files for a moment
            tokio::time::sleep(Duration::from_secs(1)).await;
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
