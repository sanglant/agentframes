//! What Linux and Windows do in different ways. The rest of the program asks here and does not know on which of them it runs.

use std::fs::Metadata;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(unix)]
#[path = "system/unix.rs"]
mod own;
#[cfg(windows)]
#[path = "system/windows.rs"]
mod own;

pub use own::{born, data_folder, end_quietly, identity, is_wsl, most_memory, own_file, show, start, widen, Group};

/// A program to start. On Windows a console program would open a window of its own if this one has none it could share.
pub fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    own::without_window(&mut command);
    command
}

/// What ends when a `Group` is told to, and at the latest with this process.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Ends {
    /// The program itself. What it starts may go on, such as a browser.
    Alone,
    /// The program and all it starts.
    WithAll,
}

/// The first program of this name in these folders, as it can be started.
pub fn program_in(folders: impl IntoIterator<Item = PathBuf>, name: &str) -> Option<PathBuf> {
    folders.into_iter().find_map(|folder| own::NAMES.iter().map(|end| folder.join(format!("{name}{end}"))).find(|file| file.is_file()))
}

/// The folders in which programs are looked for.
pub fn paths() -> Vec<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect()
}

/// The full path without links. Windows would tell it as `\\?\C:\...`, which FFmpeg, `cmd` and people cannot use.
pub fn full(path: &Path) -> io::Result<PathBuf> {
    dunce::canonicalize(path)
}

pub fn home() -> Option<PathBuf> {
    std::env::home_dir().filter(|home| !home.as_os_str().is_empty())
}

/// A path as it is written in a film and shown to people who write one: with `/` on every system.
pub fn as_written(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    Some(if cfg!(windows) { text.replace('\\', "/") } else { text.into() })
}

/// Puts a finished file in the place of another one, which a program that looks through new files may hold for a moment.
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    own::patiently(|| std::fs::rename(from, to))
}

pub fn remove(file: &Path) -> io::Result<()> {
    own::patiently(|| std::fs::remove_file(file))
}

/// Makes sure that what was renamed in the folder of this file stays so after a power cut.
pub fn sync_folder(of: &Path) -> io::Result<()> {
    of.parent().map_or(Ok(()), own::sync_folder)
}

/// Seconds and nanoseconds of the last change.
pub fn changed(metadata: &Metadata) -> io::Result<(i64, u32)> {
    let time = metadata.modified()?;
    Ok(match time.duration_since(std::time::UNIX_EPOCH) {
        Ok(after) => (after.as_secs() as i64, after.subsec_nanos()),
        Err(before) => (-(before.duration().as_secs() as i64), before.duration().subsec_nanos()),
    })
}

