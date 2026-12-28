//! Runs the programs that do the heavy work. They are killed when the work is
//! dropped, and run a little behind everything else on the machine.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use anyhow::{Context, bail};
use service_kit::env_or;
use tokio::process::Command;

pub struct Tools {
    pub ffmpeg: String,
    pub ffprobe: String,
    pub colmap: String,
    pub brush: String,
    pub threads: usize,
}

impl Tools {
    pub fn find() -> anyhow::Result<Self> {
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        let t = Self {
            ffmpeg: env_or("FFMPEG", "ffmpeg"),
            ffprobe: env_or("FFPROBE", "ffprobe"),
            colmap: env_or("COLMAP", "colmap"),
            brush: env_or("BRUSH", "brush_app"),
            // two thirds, so the machine can still be used
            threads: env_or("BUILDER_THREADS", "").parse().unwrap_or((threads * 2 / 3).max(2)),
        };
        for (name, path, ask) in [("FFMPEG", &t.ffmpeg, "-version"), ("FFPROBE", &t.ffprobe, "-version"), ("COLMAP", &t.colmap, "help"), ("BRUSH", &t.brush, "--version")] {
            let ok = std::process::Command::new(path).arg(ask).stdout(Stdio::null()).stderr(Stdio::null()).stdin(Stdio::null()).status();
            ok.with_context(|| format!("{path} cannot be started: set {name} to the full path of the program"))?;
        }
        Ok(t)
    }

    /// COLMAP brings its own Qt files and looks for them beside itself.
    pub fn colmap(&self, what: &str) -> Command {
        let mut c = command(&self.colmap);
        if let Some(p) = Path::new(&self.colmap).parent().and_then(Path::parent).map(|p| p.join("plugins")).filter(|p| p.is_dir()) {
            c.env("QT_PLUGIN_PATH", p);
        }
        c.arg(what);
        c
    }
}

pub fn command(program: &str) -> Command {
    let mut c = Command::new(program);
    c.kill_on_drop(true).stdin(Stdio::null());
    #[cfg(windows)]
    c.creation_flags(0x0000_4000 | 0x0800_0000); // below normal, no window
    c
}

/// Runs to the end, with everything it says in `log`.
pub async fn run(mut c: Command, log: &PathBuf) -> anyhow::Result<()> {
    let f = std::fs::File::create(log)?;
    let s = c.stdout(f.try_clone()?).stderr(f).status().await.with_context(|| format!("{c:?}"))?;
    if s.success() {
        return Ok(());
    }
    let said = std::fs::read(log).unwrap_or_default();
    let end = String::from_utf8_lossy(&said[said.len().saturating_sub(1500)..]).into_owned();
    bail!("{} ended with {s}: {end}", log.file_stem().unwrap_or_default().to_string_lossy())
}
