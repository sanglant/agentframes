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

pub use own::{
    born, can_replace, data_folder, drives, end_quietly, give_back_memory, identity, is_hidden, is_wsl, most_memory, own_file, show, start,
    step_back, touch, widen, Group,
};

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
    let full = dunce::canonicalize(path)?;
    let Some(share) = full.to_str().filter(|_| cfg!(windows)).and_then(share) else { return Ok(full) };
    // `cmd`, which starts what npm installs, takes a drive as its folder and no share.
    let given = std::path::absolute(path)?;
    Ok(if given.to_str().is_some_and(|text| text.as_bytes().get(1) == Some(&b':')) { given } else { share.into() })
}

/// `\\?\UNC\nas\films` as people write it.
fn share(full: &str) -> Option<String> {
    full.strip_prefix(r"\\?\UNC\").map(|rest| format!(r"\\{rest}"))
}

/// A path as a person or an agent gives it.
pub fn given(text: &str) -> PathBuf {
    let text = text.trim();
    if cfg!(windows) {
        // The parts one by one, so that all are divided in the same way.
        return PathBuf::from(for_windows(text)).components().collect();
    }
    text.into()
}

/// Windows copies paths in quotation marks, a shell from Git writes `/c/films`, and `D:` alone would be wherever that drive was
/// used last.
fn for_windows(text: &str) -> String {
    let text = text.strip_prefix('"').and_then(|text| text.strip_suffix('"')).unwrap_or(text);
    let is_drive = |letter: &str| letter.len() == 1 && letter.as_bytes()[0].is_ascii_alphabetic();
    if let Some((letter, rest)) = text.strip_prefix('/').map(|text| text.split_once('/').unwrap_or((text, ""))) {
        if is_drive(letter) {
            return format!("{letter}:/{rest}");
        }
    }
    if text.strip_suffix(':').is_some_and(is_drive) {
        return format!("{text}/");
    }
    text.into()
}

/// Whether a file can have this name, which holds no `/`.
pub fn is_file_name(name: &str) -> bool {
    !cfg!(windows) || is_name_in_windows(name)
}

/// `D:cut.mp4` lies on another drive there and `cut: 2.mp4` inside of another file, and `nul.mp4` is no file at all.
pub fn is_name_in_windows(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let is_port = ["COM", "LPT"].iter().any(|kind| stem.strip_prefix(kind).is_some_and(|n| n.len() == 1 && ("1"..="9").contains(&n)));
    let is_device = is_port || ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str());
    !is_device && !name.ends_with(['.', ' ']) && !name.contains(|c: char| c.is_control() || r#"\/:*?"<>|"#.contains(c))
}

/// Text from a file without the mark that programs of Windows put in front of it.
pub fn unmarked(text: &str) -> &str {
    text.trim_start_matches('\u{feff}')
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
    unprotect(to);
    own::patiently(|| std::fs::rename(from, to))
}

/// Windows replaces no file that may only be read, where Linux asks whether the folder may be changed.
pub fn unprotect(file: &Path) {
    let rights = std::fs::metadata(file).ok().map(|data| data.permissions());
    if let Some(mut rights) = rights.filter(|rights| cfg!(windows) && rights.readonly()) {
        #[allow(clippy::permissions_set_readonly_false)]
        rights.set_readonly(false);
        let _ = std::fs::set_permissions(file, rights);
    }
}

/// Puts a file in place that is named by its content. One that is there already is the same, and may be in use.
pub fn settle(part: &Path, file: &Path) -> io::Result<()> {
    match std::fs::rename(part, file) {
        Err(_) if cfg!(windows) && file.is_file() => remove(part),
        Err(_) if cfg!(windows) => rename(part, file),
        done => done,
    }
}

pub use own::patiently;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_as_windows_people_write_them() {
        let given = [r#""C:\My films\a""#, "/c/Users/me", "/d", "e:", "/usr/bin", "films/a", ""].map(for_windows);
        assert_eq!(given, [r"C:\My films\a", "c:/Users/me", "d:/", "e:/", "/usr/bin", "films/a", ""]);
        assert_eq!(share(r"\\?\UNC\nas\films").as_deref(), Some(r"\\nas\films"));
        assert_eq!(share(r"C:\films"), None);
    }

    #[test]
    fn names_that_windows_refuses() {
        let good = ["Zażółć 2.mp4", "console.mp4", "com10.mp4", "a.nul.mp4", "it's & more.mp4"];
        assert_eq!(good.map(is_name_in_windows), [true; 5]);
        let bad = ["D:cut.mp4", "Trailer: final.mp4", "nul.mp4", "Com1.mp4", "a?.mp4", "a.mp4 ", "a.", "a\tb.mp4"];
        assert_eq!(bad.map(is_name_in_windows), [false; 8]);
    }

    #[test]
    fn a_file_named_by_its_content_is_settled_twice() {
        let dir = std::env::temp_dir().join(format!("af-settle-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (part, file) = (dir.join("part"), dir.join("file"));
        for _ in 0..2 {
            std::fs::write(&part, "same").unwrap();
            settle(&part, &file).unwrap();
            assert_eq!((part.exists(), std::fs::read_to_string(&file).unwrap()), (false, "same".into()));
        }
        assert_eq!(identity(&file), identity(&dir.join(".").join("file")));
        assert_ne!(identity(&file), identity(&dir));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn this_process_is_there_and_an_ended_one_is_not() {
        let own = std::process::id().to_string();
        assert!(born(&own).is_some() && born(&own) == born(&own));
        assert_eq!(born("no number"), None);
        let mut child = command(std::env::current_exe().unwrap()).arg("--list").stdout(std::process::Stdio::null()).spawn().unwrap();
        let number = child.id().to_string();
        child.wait().unwrap();
        assert_eq!(born(&number), None);
    }
}
