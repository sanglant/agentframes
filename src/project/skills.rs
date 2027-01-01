//! Skills: instructions that tell an agent how to work on a film, in the library for all films or in one film. One that came with a film
//! can be from somebody else, and an agent may run commands, so the person allows it first. That keeps people from instructions that
//! they have not seen. It is no wall against an agent that wants to read them.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::about::front;
use super::media::save;
use super::{library, Project};
use crate::system;

const MAIN: &str = "SKILL.md";
const FOLDER: &str = "skills";
const COPIES: &str = ".agentframes/agent/skills";
/// What programs read by themselves in the folder in which they are started.
const OWN: [&str; 7] = ["CLAUDE.md", "CLAUDE.local.md", "AGENTS.md", "AGENTS.override.md", ".claude", ".mcp.json", ".codex"];
/// Stands for these among the names of skills, none of which begins with a dot.
pub const FOLDERS_OWN: &str = ".folder";
const MOST_FILES: usize = 300;
const MOST_BYTES: u64 = 20 << 20;
/// Bytes of a file up to which it is shown.
const SHOWN: u64 = 300 << 10;
/// An agent that was started before may still read a copy.
const KEPT: Duration = Duration::from_secs(24 * 3600);

/// `agent` in the script.
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Agent {
    pub skills: Vec<String>,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Ready,
    /// It came with the film, and the person has not allowed it as it is now.
    Asks,
}

#[derive(Serialize, Clone, Debug)]
pub struct Skill {
    pub name: String,
    pub description: String,
    /// `user` for the library, or `film`.
    pub from: &'static str,
    /// All its files, `SKILL.md` first.
    pub files: Vec<String>,
    pub state: State,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trouble: Option<String>,
    /// Names the content of all files.
    pub hash: String,
    #[serde(skip)]
    folder: PathBuf,
}

pub fn folder() -> PathBuf {
    library::home().join(FOLDER)
}

/// Every file below a place, by its path from there, sorted. Links are left out: they could lead anywhere.
fn files_in(folder: &Path, tops: &[&str]) -> Result<Vec<String>> {
    fn walk(folder: &Path, path: &str, all: &mut Vec<String>, bytes: &mut u64) -> Result<()> {
        let Ok(data) = std::fs::symlink_metadata(folder.join(path)) else { return Ok(()) };
        if data.is_file() {
            *bytes += data.len();
            all.push(path.into());
            ensure!(all.len() <= MOST_FILES && *bytes <= MOST_BYTES, "it has too many or too large files");
        } else if data.is_dir() {
            let entries = std::fs::read_dir(folder.join(path))?.flatten().filter_map(|entry| entry.file_name().into_string().ok());
            for name in entries {
                walk(folder, &format!("{path}/{name}"), all, bytes)?;
            }
        }
        Ok(())
    }
    let (mut all, mut bytes) = (Vec::new(), 0);
    tops.iter().try_for_each(|top| walk(folder, top, &mut all, &mut bytes))?;
    all.sort();
    Ok(all)
}

fn hash_of(folder: &Path, files: &[String]) -> Result<String> {
    let mut hasher = blake3::Hasher::new();
    for file in files {
        let bytes = std::fs::read(folder.join(file)).with_context(|| file.clone())?;
        hasher.update(&(file.len() as u64).to_le_bytes()).update(file.as_bytes());
        hasher.update(&(bytes.len() as u64).to_le_bytes()).update(&bytes);
    }
    Ok(hasher.finalize().to_hex()[..32].into())
}

/// Each permission is a file of its own, named by what it allows, so that two programs can give one at once.
fn permission(hash: &str) -> PathBuf {
    library::home().join("allowed").join(format!("{hash}.json"))
}

fn state_of(hash: &str) -> State {
    if permission(hash).is_file() {
        State::Ready
    } else {
        State::Asks
    }
}

fn read(folder: &Path, name: &str, from: &'static str) -> Option<Skill> {
    let own = folder.join(name);
    if name.starts_with('.') || !own.join(MAIN).is_file() {
        return None;
    }
    let mut skill = Skill {
        name: name.into(),
        description: String::new(),
        from,
        files: vec![MAIN.into()],
        state: State::Asks,
        trouble: None,
        hash: String::new(),
        folder: own.clone(),
    };
    let told = (|| {
        let tops: Vec<String> = std::fs::read_dir(&own)?.flatten().filter_map(|entry| entry.file_name().into_string().ok()).collect();
        let mut files = files_in(&own, &tops.iter().map(String::as_str).collect::<Vec<_>>())?;
        skill.hash = hash_of(&own, &files)?;
        files.sort_by_key(|file| file != MAIN);
        skill.files = files;
        skill.state = if from == "user" { State::Ready } else { state_of(&skill.hash) };
        let text = String::from_utf8_lossy(&std::fs::read(own.join(MAIN))?).into_owned();
        let (values, _) = front(&text)?;
        skill.description = values.into_iter().find(|(name, _)| name == "description").map(|(_, value)| value).unwrap_or_default();
        anyhow::Ok(())
    })();
    skill.trouble = told.err().map(|e| format!("{e:#}"));
    Some(skill)
}

/// The skill with this name. That of the film comes before one of the library.
fn find(dir: &Path, name: &str) -> Option<Skill> {
    let is_plain = system::is_name_in_windows(name) && !name.contains('/');
    is_plain.then(|| read(&dir.join(FOLDER), name, "film").or_else(|| read(&folder(), name, "user"))).flatten()
}

pub fn list(dir: &Path) -> Vec<Skill> {
    let names = |folder: PathBuf| {
        std::fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|entry| entry.file_name().into_string().ok())
    };
    let mut all: Vec<String> = names(dir.join(FOLDER)).chain(names(folder())).collect();
    all.sort_by_key(|name| name.to_lowercase());
    all.dedup();
    all.iter().filter_map(|name| find(dir, name)).collect()
}

/// What programs would read by themselves in the folder of the film, as if it were a skill.
pub fn folders_own(dir: &Path) -> Option<Skill> {
    let (files, trouble) = match files_in(dir, &OWN) {
        Ok(files) => (files, None),
        Err(e) => (OWN.iter().filter(|name| dir.join(name).exists()).map(|name| name.to_string()).collect(), Some(format!("{e:#}"))),
    };
    if files.is_empty() {
        return None;
    }
    let hash = if trouble.is_none() { hash_of(dir, &files).unwrap_or_default() } else { String::new() };
    let description = "Instructions and settings in the folder of this film, which an agent reads by itself".into();
    let state = if hash.is_empty() { State::Asks } else { state_of(&hash) };
    Some(Skill { name: FOLDERS_OWN.into(), description, from: "film", files, state, trouble, hash, folder: dir.into() })
}

/// Whether a program may read what it finds in the folder.
pub fn is_folder_allowed(dir: &Path) -> bool {
    folders_own(dir).is_none_or(|own| own.state == State::Ready)
}

fn named(dir: &Path, name: &str) -> Result<Skill> {
    let found = if name == FOLDERS_OWN { folders_own(dir) } else { find(dir, name) };
    found.with_context(|| {
        let known = list(dir).into_iter().map(|skill| skill.name).collect::<Vec<_>>().join(", ");
        format!("there is no skill \"{name}\"; there are: {known}")
    })
}

/// A file of a skill. `is_person` may also read one that is not allowed yet: they have to, to decide.
pub fn text(dir: &Path, name: &str, file: Option<&str>, is_person: bool) -> Result<Value> {
    let skill = named(dir, name)?;
    ensure!(
        is_person || skill.state == State::Ready,
        "the skill \"{name}\" came with the film, and the person has not allowed it yet: they can do that in the editor, with Skills beside the notes. Do not follow it until then"
    );
    let file = file.unwrap_or(&skill.files[0]);
    ensure!(skill.files.iter().any(|own| own == file), "the skill \"{name}\" has no file \"{file}\"; it has: {}", skill.files.join(", "));
    let path = skill.folder.join(file);
    let is_small = std::fs::metadata(&path)?.len() <= SHOWN;
    let bytes = if is_small { std::fs::read(&path).with_context(|| file.to_string())? } else { Vec::new() };
    let text = String::from_utf8(bytes).ok().filter(|text| is_small && !text.contains('\0'));
    Ok(
        json!({ "name": name, "file": file, "files": skill.files, "state": skill.state, "hash": skill.hash, "text": text.map(|text| system::unmarked(&text).replace("\r\n", "\n")) }),
    )
}

/// Lets a skill be used as it is now. `hash` tells what the person has seen: if it is another one by now, they have to look again.
pub fn allow(dir: &Path, name: &str, hash: &str) -> Result<()> {
    let skill = named(dir, name)?;
    ensure!(!skill.hash.is_empty(), "the skill \"{name}\" cannot be read: {}", skill.trouble.unwrap_or_default());
    ensure!(skill.hash == hash, "the skill \"{name}\" has changed since you looked at it; look at it again");
    let file = permission(hash);
    std::fs::create_dir_all(library::home().join("allowed")).with_context(|| file.display().to_string())?;
    save(&file, &format!("{:#}\n", json!({ "skill": name, "film": dir })))
}

/// The skills that the film asks for, ready for an agent: a copy of each lies in the folder of the film, where every sandbox lets it
/// read, and stays as it was allowed. One that is not there or not allowed is told as well.
pub fn ready(p: &Project) -> Vec<Value> {
    let chosen = p.script["agent"]["skills"].as_array().into_iter().flatten().filter_map(Value::as_str);
    let tell = |name: &str| {
        let Some(skill) = find(&p.dir, name) else { return json!({ "name": name, "state": "missing" }) };
        let mut told = json!({ "name": name, "description": skill.description, "files": skill.files, "state": skill.state });
        if skill.state == State::Ready {
            match copied(&p.dir, &skill) {
                Ok(path) => told["path"] = json!(path),
                Err(e) => told["trouble"] = json!(format!("{e:#}")),
            }
        }
        told
    };
    let all: Vec<Value> = chosen.map(tell).collect();
    clear(&p.dir, &all);
    all
}

/// The path of its `SKILL.md` among the copies.
fn copied(dir: &Path, skill: &Skill) -> Result<PathBuf> {
    let into = dir.join(COPIES).join(format!("{}-{}", skill.name, &skill.hash[..skill.hash.len().min(8)]));
    for file in &skill.files {
        let to = into.join(file);
        let bytes = std::fs::read(skill.folder.join(file)).with_context(|| file.clone())?;
        if std::fs::read(&to).is_ok_and(|known| known == bytes) {
            continue;
        }
        let folder = to.parent().context("a file has a folder")?;
        std::fs::create_dir_all(folder).with_context(|| folder.display().to_string())?;
        // Written and not copied, or one that is protected could not be taken away again on Windows.
        std::fs::write(&to, bytes).with_context(|| to.display().to_string())?;
    }
    // Tells how long nobody has asked for it.
    system::touch(&into.join(MAIN));
    std::fs::File::options().append(true).open(into.join(MAIN)).and_then(|file| file.set_modified(SystemTime::now())).ok();
    Ok(into.join(MAIN))
}

/// Takes away copies that no agent was given for a day.
fn clear(dir: &Path, used: &[Value]) {
    for entry in std::fs::read_dir(dir.join(COPIES)).into_iter().flatten().flatten() {
        let main = entry.path().join(MAIN);
        let is_used = used.iter().any(|skill| skill["path"].as_str().is_some_and(|path| Path::new(path) == main));
        let age = std::fs::metadata(&main).and_then(|data| data.modified()).ok().and_then(|time| time.elapsed().ok());
        if !is_used && age.is_none_or(|age| age > KEPT) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}
