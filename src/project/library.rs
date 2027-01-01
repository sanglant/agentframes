//! The person's own files, outside of every film: sounds and videos that must not lie in one, such as those that somebody bought.
//! A film names them `user:whoosh.mp3`. That is no path: on Windows `film\user:x` would be a hidden part of a file called `user`. So
//! it is turned into the real one in few places (`path`, `placed`), and back wherever somebody reads about it (`shown`, `told`).

use std::path::{Path, PathBuf, MAIN_SEPARATOR};

use anyhow::{bail, ensure, Context, Result};
use serde_json::Value;

use crate::system;

const SIGN: &str = "user:";
const ASSETS: &str = "assets";

/// Where everything lies that belongs to the person and not to a film.
pub fn home() -> PathBuf {
    let given = std::env::var_os("AGENTFRAMES_HOME").filter(|given| !given.is_empty());
    given.and_then(|given| std::path::absolute(given).ok()).unwrap_or_else(|| system::data_folder().join("agentframes"))
}

pub fn assets() -> PathBuf {
    home().join(ASSETS)
}

/// The name in the library, if this is one.
pub fn name(text: &str) -> Option<&str> {
    text.strip_prefix(SIGN)
}

/// How a film names a file of the library.
pub fn named(name: &str) -> String {
    format!("{SIGN}{name}")
}

/// What is wrong with a name. The rules of Windows count everywhere, because the same film may be opened there.
pub fn fault(name: &str) -> Option<String> {
    let bad = name.split('/').find(|part| part.is_empty() || !system::is_name_in_windows(part))?;
    Some(match bad {
        "" => format!("\"{SIGN}{name}\" leads to no file of the library"),
        bad => format!("\"{bad}\" cannot be the name of a file on every system"),
    })
}

/// Whether the person can keep something here under this name, as a style or a template, on every system.
pub(super) fn is_title(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 100 && !name.contains('/') && !name.starts_with('.') && system::is_name_in_windows(name)
}

/// The names of what the person keeps in a folder, in order. `of` tells the name of an entry that is such a thing.
pub(super) fn titles(folder: &Path, of: impl Fn(String) -> Option<String>) -> Vec<String> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|entry| entry.file_name().into_string().ok());
    let mut names: Vec<String> = entries.filter_map(of).collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

/// Where the file is that a film names, in its own folder or in the library.
pub fn path(dir: &Path, text: &str) -> Result<PathBuf> {
    let Some(name) = name(text) else { return Ok(dir.join(text)) };
    if let Some(fault) = fault(name) {
        bail!(fault);
    }
    Ok(name.split('/').fold(assets(), |path, part| path.join(part)))
}

/// A name in the library as the path that `dir.join` leaves as it is; any other text stays. Whether the file is there is not asked.
pub(super) fn placed(text: &str) -> Result<String> {
    if name(text).is_none() {
        return Ok(text.into());
    }
    system::as_written(&path(Path::new(""), text)?).context("the folder of the library has a name that is no text")
}

/// The folder of the library as it stands at the start of its paths, in the spellings that occur.
fn starts() -> Vec<String> {
    let folder = assets();
    let native = folder.to_str().map(|folder| format!("{folder}{MAIN_SEPARATOR}"));
    let mut all: Vec<String> = system::as_written(&folder).map(|folder| format!("{folder}/")).into_iter().chain(native).collect();
    all.dedup();
    all
}

/// A text with the names of the library in place of its paths.
pub fn shown(text: &str) -> String {
    starts().iter().fold(text.to_string(), |text, start| if text.contains(start) { text.replace(start, SIGN) } else { text })
}

/// An answer in which every `src` is as the film has it.
pub fn told(mut answer: Value) -> Value {
    fn walk(value: &mut Value, starts: &[String]) {
        match value {
            Value::Array(items) => items.iter_mut().for_each(|item| walk(item, starts)),
            Value::Object(map) => {
                for (key, value) in map {
                    match value {
                        Value::String(src) if key == "src" => {
                            if let Some(name) = starts.iter().find_map(|start| src.strip_prefix(start)) {
                                *src = named(name);
                            }
                        }
                        value => walk(value, starts),
                    }
                }
            }
            _ => {}
        }
    }
    walk(&mut answer, &starts());
    answer
}

/// How the file is really called if only large and small letters differ.
pub(super) fn other_case(name: &str) -> Option<String> {
    let (mut folder, mut real, mut differs) = (assets(), Vec::new(), false);
    for part in name.split('/') {
        let entries: Vec<String> =
            std::fs::read_dir(&folder).ok()?.flatten().filter_map(|entry| entry.file_name().into_string().ok()).collect();
        let found = match entries.iter().any(|entry| entry == part) {
            true => part.to_string(),
            false => {
                differs = true;
                entries.into_iter().find(|entry| entry.to_lowercase() == part.to_lowercase())?
            }
        };
        folder.push(&found);
        real.push(found);
    }
    differs.then(|| real.join("/"))
}

/// How to bring back a file that is not there. `src` is as a film has it, or as `placed` made it.
pub(super) fn missing(src: &str) -> String {
    let shown = shown(src);
    let Some(name) = name(&shown) else { return "correct the path, which starts at the project folder".into() };
    match other_case(name) {
        Some(real) => format!("write \"{}\", as the file is called", named(&real)),
        None => format!("put the file into {}, the folder for your own files, or correct the name", assets().display()),
    }
}

/// Keeps what is written from landing among the files that other films use.
pub fn spare(folder: &Path) -> Result<()> {
    let full = |path: &Path| {
        let path = std::path::absolute(path).ok()?;
        let there = path.ancestors().find(|path| path.exists())?;
        system::full(there).ok()
    };
    let own = system::full(&assets()).ok();
    let is_inside = own.is_some_and(|own| full(folder).is_some_and(|folder| folder.starts_with(own)));
    ensure!(!is_inside, "{} is the folder for your own files, which other films use; choose another one", folder.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_lead_to_one_file_on_every_system() {
        for name in ["whoosh.mp3", "hits/big one.wav", "Zażółć/gęślą d'jaźń.mp4"] {
            assert_eq!(fault(name), None, "{name}");
        }
        for name in
            ["", "/etc/x.mp3", "../x.mp3", "a/../x.mp3", "./x.mp3", "C:/x.mp3", "a\\b.mp3", "nul.mp3", "a//b.mp3", "x.", "what?.mp3"]
        {
            assert!(fault(name).is_some() && path(Path::new("film"), &named(name)).is_err(), "{name}");
        }
    }

    #[test]
    fn a_path_and_back() {
        assert_eq!(placed("assets/x.mp3").unwrap(), "assets/x.mp3");
        let there = placed("user:hits/x.mp3").unwrap();
        assert_eq!(Path::new("film").join(&there), Path::new(&there), "it does not begin at the film");
        assert!(there.ends_with("/assets/hits/x.mp3") && !there.contains(SIGN), "{there}");
        assert_eq!(shown(&format!("there is no file \"{there}\"")), "there is no file \"user:hits/x.mp3\"");
        let native = assets().join("x.mp3");
        assert_eq!(shown(&native.display().to_string()), "user:x.mp3");
        let answer = serde_json::json!({ "clips": [{ "src": there, "text": there }] });
        assert_eq!(told(answer), serde_json::json!({ "clips": [{ "src": "user:hits/x.mp3", "text": there }] }));
    }
}
