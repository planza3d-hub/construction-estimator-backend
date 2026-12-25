//! DWG → DXF conversion through an external converter.
//!
//! DWG is Autodesk's closed binary format; no Rust library reads it. The
//! server converts the upload to DXF with one of two command-line tools and
//! then runs the normal DXF import:
//!
//! - **ODA File Converter** (Open Design Alliance, free; most robust,
//!   supports every DWG version): `DWG_CONVERTER=oda`
//! - **GNU LibreDWG** `dwg2dxf` (open source, GPL-3; run as a separate
//!   program): `DWG_CONVERTER=libredwg`
//!
//! `DWG_CONVERTER_PATH` points at the executable. Uploaded files are untrusted
//! input to a native parser, so each conversion runs in its own temporary
//! folder with a time limit and the folder is always removed afterwards.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConverterKind {
    Oda,
    LibreDwg,
}

#[derive(Debug, Clone)]
pub struct DwgConverter {
    pub kind: ConverterKind,
    pub exe: PathBuf,
    pub timeout: Duration,
}

/// Result of a conversion.
#[derive(Debug, Clone)]
pub struct Converted {
    pub dxf: Vec<u8>,
    /// AutoCAD release the DWG was saved in, e.g. "AutoCAD 2018".
    pub dwg_version: &'static str,
    pub converter: &'static str,
}

/// AutoCAD release from the 6-byte DWG header.
pub fn dwg_version(bytes: &[u8]) -> Option<&'static str> {
    Some(match bytes.get(0..6)? {
        b"AC1009" => "AutoCAD R11/R12",
        b"AC1012" => "AutoCAD R13",
        b"AC1014" => "AutoCAD R14",
        b"AC1015" => "AutoCAD 2000",
        b"AC1018" => "AutoCAD 2004",
        b"AC1021" => "AutoCAD 2007",
        b"AC1024" => "AutoCAD 2010",
        b"AC1027" => "AutoCAD 2013",
        b"AC1032" => "AutoCAD 2018",
        h if h.starts_with(b"AC10") || h.starts_with(b"AC1") => "AutoCAD (unknown release)",
        _ => return None,
    })
}

pub fn is_dwg(bytes: &[u8]) -> bool {
    dwg_version(bytes).is_some()
}

impl DwgConverter {
    /// Configure from `DWG_CONVERTER` (`oda` | `libredwg`) and
    /// `DWG_CONVERTER_PATH`. Returns `Ok(None)` when DWG import is not set up.
    pub fn from_env() -> Result<Option<Self>, String> {
        let kind = match std::env::var("DWG_CONVERTER").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
            "" | "none" | "off" => return Ok(None),
            "oda" => ConverterKind::Oda,
            "libredwg" | "dwg2dxf" => ConverterKind::LibreDwg,
            other => return Err(format!("DWG_CONVERTER must be 'oda' or 'libredwg', not '{other}'")),
        };
        let exe = PathBuf::from(std::env::var("DWG_CONVERTER_PATH").map_err(|_| "DWG_CONVERTER_PATH is required when DWG_CONVERTER is set".to_string())?);
        if !exe.is_file() {
            return Err(format!("DWG converter not found at {}", exe.display()));
        }
        let secs = std::env::var("DWG_CONVERT_TIMEOUT_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(60);
        Ok(Some(Self { kind, exe, timeout: Duration::from_secs(secs) }))
    }

    pub fn name(&self) -> &'static str {
        match self.kind {
            ConverterKind::Oda => "ODA File Converter",
            ConverterKind::LibreDwg => "LibreDWG",
        }
    }

    /// Convert DWG bytes to DXF bytes (blocking; call from a worker thread).
    pub fn convert(&self, dwg: &[u8]) -> Result<Converted, String> {
        let version = dwg_version(dwg).ok_or("The file is not a DWG drawing.")?;
        if matches!(version, "AutoCAD R11/R12") {
            return Err("This DWG is from AutoCAD R12 or older. Open it in a current CAD program and save it again, then upload.".into());
        }
        let work = TempDir::new()?;
        let input_dir = work.0.join("in");
        let output_dir = work.0.join("out");
        std::fs::create_dir_all(&input_dir).map_err(io)?;
        std::fs::create_dir_all(&output_dir).map_err(io)?;
        let input = input_dir.join("plan.dwg");
        std::fs::write(&input, dwg).map_err(io)?;
        let output = output_dir.join("plan.dxf");

        let mut cmd = Command::new(&self.exe);
        match self.kind {
            // ODAFileConverter <in dir> <out dir> <version> <type> <recurse> <audit> [filter]
            ConverterKind::Oda => {
                cmd.arg(&input_dir).arg(&output_dir).args(["ACAD2018", "DXF", "0", "1", "*.DWG"]);
            }
            // R2000 DXF is the most widely supported text DXF.
            ConverterKind::LibreDwg => {
                cmd.args(["-y", "--as", "r2000", "-o"]).arg(&output).arg(&input);
            }
        }
        cmd.current_dir(&work.0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| format!("could not start the DWG converter: {e}"))?;

        let deadline = Instant::now() + self.timeout;
        let status = loop {
            match child.try_wait().map_err(io)? {
                Some(s) => break s,
                None if Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("DWG conversion took longer than {} s and was stopped. Try saving the drawing as DXF.", self.timeout.as_secs()));
                }
                None => std::thread::sleep(Duration::from_millis(100)),
            }
        };
        let mut stderr = String::new();
        if let Some(mut e) = child.stderr.take() {
            use std::io::Read;
            let _ = e.read_to_string(&mut stderr);
        }
        // LibreDWG may exit non-zero on recoverable warnings while still
        // writing a usable file, so the output file is what counts.
        match std::fs::read(&output) {
            Ok(dxf) if dxf.len() > 64 => Ok(Converted { dxf, dwg_version: version, converter: self.name() }),
            _ => {
                let detail = stderr.lines().filter(|l| !l.trim().is_empty()).last().unwrap_or("").trim().chars().take(200).collect::<String>();
                Err(format!(
                    "The DWG ({version}) could not be converted (exit {}). {}Save it as DXF from your CAD program and upload the DXF.",
                    status.code().map_or("signal".to_string(), |c| c.to_string()),
                    if detail.is_empty() { String::new() } else { format!("Converter said: {detail}. ") }
                ))
            }
        }
    }
}

fn io(e: std::io::Error) -> String {
    format!("DWG conversion failed: {e}")
}

/// A private temporary folder removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Result<Self, String> {
        static N: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("ce-dwg-{}-{}-{}", std::process::id(), nanos, N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&p).map_err(io)?;
        Ok(Self(p))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_versions() {
        assert_eq!(dwg_version(b"AC1032\0\0\0"), Some("AutoCAD 2018"));
        assert_eq!(dwg_version(b"AC1015xxxx"), Some("AutoCAD 2000"));
        assert!(is_dwg(b"AC1027...."));
        assert!(!is_dwg(b"  0\nSECTION\n"));
        assert!(!is_dwg(b"AC"));
    }

    #[test]
    fn missing_converter_is_reported() {
        let c = DwgConverter { kind: ConverterKind::LibreDwg, exe: PathBuf::from("Z:/definitely/not/here/dwg2dxf.exe"), timeout: Duration::from_secs(5) };
        let err = c.convert(b"AC1032 not really a drawing").unwrap_err();
        assert!(err.contains("could not start"), "{err}");
    }

    #[test]
    fn rejects_non_dwg() {
        let c = DwgConverter { kind: ConverterKind::LibreDwg, exe: PathBuf::from("x"), timeout: Duration::from_secs(5) };
        assert!(c.convert(b"  0\nSECTION").is_err());
    }
}
