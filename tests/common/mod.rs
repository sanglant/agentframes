#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use agentframes::model::Film;
use agentframes::project::Project;

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!("af-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn small() -> Project {
    Project::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/small")).unwrap()
}

/// Writes both files of a project the way a person or git would, past the history.
pub fn write(project: &Project, dir: &Path) {
    for (name, value) in [("script.json", &project.script), ("template.json", &project.template)] {
        std::fs::write(dir.join(name), format!("{value:#}\n")).unwrap();
    }
}

/// Runs ffmpeg and returns what it wrote to stdout.
pub fn ffmpeg<S: AsRef<std::ffi::OsStr>>(args: &[S]) -> Vec<u8> {
    let out = Command::new("ffmpeg").args(["-y", "-nostats", "-loglevel", "error"]).args(args).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}

pub fn pixel(png: &Path, x: usize, y: usize) -> [u8; 3] {
    let crop = format!("format=rgb24,crop=1:1:{x}:{y}");
    let raw = ffmpeg(&["-i", png.to_str().unwrap(), "-vf", &crop, "-f", "rawvideo", "-"]);
    [raw[0], raw[1], raw[2]]
}

/// A film and the folder its paths start from, which holds the fixture font as `Jost.ttf`.
pub fn film(json: &str) -> (Film, TempDir) {
    let dir = TempDir::new();
    let font = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fonts/Jost-VariableFont_wght.ttf");
    std::fs::copy(font, dir.join("Jost.ttf")).unwrap();
    (serde_json::from_str(json).unwrap(), dir)
}
