#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::LazyLock;

use agentframes::model::Film;
use agentframes::project::Project;
use agentframes::system;

pub mod filmed;

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!("af-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        // As the program tells it, which on Windows can be longer than what the system calls the folder for such files.
        TempDir(system::full(&dir).unwrap())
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
        // On Windows a program that was just ended can hold its files a moment longer.
        let _ = system::patiently(|| std::fs::remove_dir_all(&self.0));
    }
}

/// The name of a folder that needs care everywhere it is written.
pub const AWKWARD: &str = if cfg!(windows) { "Film 'Zażółć' & Co d'Arc" } else { "Film \"Zażółć\" d'Arc" };

/// Makes a link, unless this person may not make one, as usual on Windows.
pub fn link(to: &Path, from: &Path) -> bool {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, from).unwrap();
    #[cfg(windows)]
    if let Err(e) = std::os::windows::fs::symlink_file(to, from) {
        eprintln!("without a link: {e}");
        return false;
    }
    true
}

/// Puts a stand-in for a program into a folder; `stand_in.rs` tells as what. On Windows npm starts programs from a `.cmd` file.
pub fn stand_in(folder: &Path, name: &str, what: &str, is_from_npm: bool) {
    static MADE: LazyLock<PathBuf> = LazyLock::new(|| {
        // Nothing ends a static, so a folder for temporary files would stay behind.
        let test = std::env::current_exe().unwrap();
        let name = format!("stand-in-{}.exe", test.file_stem().unwrap().to_str().unwrap());
        let (source, file) =
            (Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/common/stand_in.rs"), Path::new(env!("CARGO_TARGET_TMPDIR")).join(name));
        let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let made = Command::new(compiler).args(["--edition", "2021", "-o"]).arg(&file).arg(source).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        file
    });
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(folder.join(format!("{name}.do")), format!("{what}\n{}", env!("CARGO_BIN_EXE_agentframes"))).unwrap();
    if cfg!(windows) && is_from_npm {
        std::fs::copy(&*MADE, folder.join(format!("{name}-own.exe"))).unwrap();
        std::fs::write(folder.join(name), "#!/bin/sh\nexit 9\n").unwrap();
        std::fs::write(folder.join(format!("{name}.cmd")), format!("@ECHO off\r\n\"%~dp0\\{name}-own.exe\" %*\r\n")).unwrap();
    } else {
        std::fs::copy(&*MADE, folder.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))).unwrap();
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
