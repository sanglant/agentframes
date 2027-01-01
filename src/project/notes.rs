//! What a person wants an agent to do or to correct, and what the agent says to it. The notes lie in `notes.json` beside the
//! film and are no part of its revision. The letter that takes them to an agent, and who waits for one, lie in `.agentframes/`.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{ensure, Context, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

use super::media::save;
use super::ops::Op;
use super::Project;
use crate::system::{self, born};

const FILE: &str = "notes.json";
const FOLDER: &str = ".agentframes/agent";

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum By {
    Person,
    Agent,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Can still be changed.
    Open,
    /// An agent has it.
    Sent,
    Done,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum What {
    Element,
    Clip,
    Voice,
    Audio,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub kind: What,
    /// The voice of a scene has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// What a note is about. Without a scene that is the film, and its times count from there.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Spot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<Item>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<f64>,
    /// Shares of the width and height of the picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point: Option<(f64, f64)>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub by: By,
    pub text: String,
    pub at: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Note {
    pub id: String,
    pub by: By,
    pub text: String,
    pub state: State,
    #[serde(flatten)]
    pub spot: Spot,
    /// The film as it was when the note was written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    /// Unix time in milliseconds.
    pub at: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replies: Vec<Reply>,
}

/// A file that an agent thinks would fit, for the person to take or to leave. It is no note: nobody has to do or answer anything.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Suggestion {
    pub id: String,
    pub src: String,
    /// Why.
    pub text: String,
    /// What a sound would be to the film.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
    /// Seconds of the scene, or of the film without one, at which it should be heard or seen.
    #[serde(default)]
    pub from: f64,
    /// It stays when it is not wanted, or the agent would suggest it again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dismissed: bool,
    /// The track or element that came of it. It counts only as long as the film has that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<String>,
    pub at: u64,
}

#[derive(Serialize, Deserialize, Clone, Default, PartialEq)]
#[serde(deny_unknown_fields)]
struct Notes {
    #[serde(default)]
    notes: Vec<Note>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    suggestions: Vec<Suggestion>,
}

/// Notes on their way to an agent that runs already.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Letter {
    pub name: String,
    pub notes: Vec<String>,
    pub message: Option<String>,
    /// The film when the person last sent something: what they changed since is told, too.
    pub since: Option<String>,
    pub at: u64,
}

/// What has to be known for the next letter.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Past {
    pub revision: Option<String>,
    /// The number of the last note, so that an answer to one that was deleted does not reach another.
    pub number: u64,
    /// The agent that was last sent something, and the conversation with each.
    pub agent: Option<String>,
    pub conversations: std::collections::BTreeMap<String, String>,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_millis() as u64)
}

fn read<T: DeserializeOwned>(file: &Path) -> Result<Option<T>> {
    match std::fs::read(file) {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).with_context(|| file.display().to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| file.display().to_string()),
    }
}

/// Everything about notes, while nobody else can change it. The project must have been opened by its store before, which
/// makes `.agentframes`.
pub struct Desk {
    dir: PathBuf,
    _lock: File,
}

impl Desk {
    pub fn open(dir: &Path) -> Result<Desk> {
        let folder = dir.join(FOLDER);
        std::fs::create_dir_all(&folder).with_context(|| folder.display().to_string())?;
        let path = folder.join("lock");
        let file = File::options().write(true).create(true).truncate(false).open(&path).with_context(|| path.display().to_string())?;
        file.lock().with_context(|| path.display().to_string())?;
        Ok(Desk { dir: dir.into(), _lock: file })
    }

    fn own(&self, name: &str) -> PathBuf {
        self.dir.join(FOLDER).join(name)
    }

    fn all(&self) -> Result<Notes> {
        Ok(read(&self.dir.join(FILE))?.unwrap_or_default())
    }

    pub fn notes(&self) -> Result<Vec<Note>> {
        Ok(self.all()?.notes)
    }

    pub fn suggestions(&self) -> Result<Vec<Suggestion>> {
        Ok(self.all()?.suggestions)
    }

    /// Changes the file, unless everything in it stays as it was.
    fn change_all<T>(&self, work: impl FnOnce(&mut Notes) -> Result<T>) -> Result<T> {
        let before = self.all()?;
        let mut all = before.clone();
        let done = work(&mut all)?;
        if all != before {
            save(&self.dir.join(FILE), &format!("{:#}\n", serde_json::to_value(all)?))?;
        }
        Ok(done)
    }

    pub fn change<T>(&self, work: impl FnOnce(&mut Vec<Note>) -> Result<T>) -> Result<T> {
        self.change_all(|all| work(&mut all.notes))
    }

    pub fn change_suggestions<T>(&self, work: impl FnOnce(&mut Vec<Suggestion>) -> Result<T>) -> Result<T> {
        self.change_all(|all| work(&mut all.suggestions))
    }

    /// Keeps a suggestion under a name of its own.
    pub fn suggest(&self, new: Suggestion) -> Result<Suggestion> {
        self.change_suggestions(|all| {
            // None is ever taken out, so their number is free.
            let new = Suggestion { id: format!("s{}", all.len() + 1), ..new };
            all.push(new.clone());
            Ok(new)
        })
    }

    pub fn add(&self, text: &str, spot: Spot, by: By, revision: String) -> Result<Note> {
        let mut past = self.past();
        self.change(|notes| {
            let taken = notes.iter().filter_map(|note| note.id.strip_prefix('n')?.parse::<u64>().ok()).max().unwrap_or(0);
            past.number = past.number.max(taken) + 1;
            self.remember(&past)?;
            let id = format!("n{}", past.number);
            let note = Note { id, by, text: text.into(), state: State::Open, spot, revision: Some(revision), at: now(), replies: vec![] };
            notes.push(note.clone());
            Ok(note)
        })
    }

    /// `None` without a letter, and for one that cannot be read: its notes still say that they were sent.
    pub fn letter(&self) -> Option<Letter> {
        read(&self.own("letter.json")).ok().flatten()
    }

    pub fn leave(&self, letter: &Letter) -> Result<()> {
        save(&self.own("letter.json"), &serde_json::to_string(letter)?)
    }

    pub fn drop_letter(&self) -> Result<()> {
        match system::remove(&self.own("letter.json")) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e).context("the letter cannot be taken"),
            _ => Ok(()),
        }
    }

    /// Takes notes out of a letter that nobody took yet, and the letter away if it says nothing without them.
    pub fn take_out(&self, ids: &[String]) -> Result<()> {
        let Some(mut letter) = self.letter().filter(|letter| letter.notes.iter().any(|id| ids.contains(id))) else { return Ok(()) };
        letter.notes.retain(|id| !ids.contains(id));
        if letter.notes.is_empty() && letter.message.is_none() {
            return self.drop_letter();
        }
        self.leave(&letter)
    }

    pub fn past(&self) -> Past {
        read(&self.own("past.json")).ok().flatten().unwrap_or_default()
    }

    pub fn remember(&self, past: &Past) -> Result<()> {
        save(&self.own("past.json"), &serde_json::to_string(past)?)
    }
}

pub fn has_letter(dir: &Path) -> bool {
    dir.join(FOLDER).join("letter.json").exists()
}

pub fn letter(dir: &Path) -> Result<Option<Letter>> {
    Ok(Desk::open(dir)?.letter())
}

/// The note with this id, to be changed.
pub fn by_id<'a>(notes: &'a mut [Note], id: &str) -> Result<&'a mut Note> {
    let known = notes.iter().map(|note| note.id.as_str()).collect::<Vec<_>>().join(", ");
    notes.iter_mut().find(|note| note.id == id).with_context(|| format!("there is no note \"{id}\"; there are: {known}"))
}

/// The id of an element that is not inside a repeat: `points/1/text` is `text`.
pub fn last_name(id: &str) -> &str {
    id.rsplit('/').find(|step| step.parse::<usize>().is_err()).unwrap_or(id)
}

/// Keeps notes on what was renamed.
pub fn follow(dir: &Path, project: &Project, ops: &[Op]) -> Result<()> {
    let renames: Vec<(Vec<&str>, &str)> = ops
        .iter()
        .filter_map(|op| match op {
            Op::Rename { path, id } => Some((path.split('/').collect(), id.as_str())),
            _ => None,
        })
        .collect();
    if renames.is_empty() || !dir.join(FILE).exists() {
        return Ok(());
    }
    let layout_of = |scene: &str| project.value(&format!("script/scenes/{scene}/layout")).ok();
    Desk::open(dir)?.change_all(|Notes { notes, suggestions }| {
        for (path, new) in &renames {
            let old = *path.last().expect("a path has a step");
            for suggestion in suggestions.iter_mut() {
                let (name, is_it) = match path.as_slice() {
                    ["script", "scenes", _] => (&mut suggestion.scene, true),
                    ["script", "audio" | "elements", _] => (&mut suggestion.added, suggestion.scene.is_none() || path[1] == "audio"),
                    ["script", "scenes", scene, "elements", _] => (&mut suggestion.added, suggestion.scene.as_deref() == Some(*scene)),
                    _ => continue,
                };
                if is_it && name.as_deref() == Some(old) {
                    *name = Some((*new).into());
                }
            }
            for spot in notes.iter_mut().map(|note| &mut note.spot) {
                let scene = spot.scene.as_deref();
                let (is_here, kind) = match path.as_slice() {
                    ["script", "scenes", id] => {
                        if scene == Some(id) {
                            spot.scene = Some((*new).into());
                        }
                        continue;
                    }
                    ["script", "scenes", id, "clips", _] => (scene == Some(id), What::Clip),
                    ["script", "scenes", id, "elements", ..] => (scene == Some(id), What::Element),
                    ["script", "audio", _] => (true, What::Audio),
                    ["script", "elements", ..] => (true, What::Element),
                    ["template", "layouts", name, "elements", ..] => {
                        (scene.and_then(layout_of).is_some_and(|layout| layout.to_string().contains(&format!("\"{name}\""))), What::Element)
                    }
                    _ => continue,
                };
                let Some(id) = spot.item.as_mut().filter(|item| is_here && item.kind == kind).and_then(|item| item.id.as_mut()) else {
                    continue;
                };
                *id = id.split('/').map(|step| if step == old { *new } else { step }).collect::<Vec<_>>().join("/");
            }
        }
        Ok(())
    })
}

/// What a new note is about, checked as far as it can be without the film.
pub fn check_spot(spot: &Spot) -> Result<()> {
    let is_time = |time: Option<f64>| time.is_none_or(|time| time.is_finite() && time >= 0.0);
    ensure!(is_time(spot.from), "`from` must be 0 or more seconds");
    ensure!(is_time(spot.to) && spot.to.is_none_or(|to| spot.from.is_some_and(|from| to >= from)), "`to` must come after `from`");
    let is_share = |share: f64| (0.0..=1.0).contains(&share);
    ensure!(spot.point.is_none_or(|(x, y)| is_share(x) && is_share(y)), "`point` must be shares of width and height from 0 to 1");
    Ok(())
}

// ---------- Who waits for a letter

/// What a process leaves while it runs.
#[derive(Serialize, Deserialize)]
struct Mark {
    name: String,
    born: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    editor: Option<(u32, u16)>,
}

/// Tells that somebody waits, until it is dropped.
pub struct Listener(PathBuf);

impl Listener {
    pub fn new(dir: &Path, name: &str) -> Result<Listener> {
        let process = std::process::id().to_string();
        let file = dir.join(FOLDER).join(format!("listener-{process}.json"));
        std::fs::create_dir_all(dir.join(FOLDER))?;
        save(&file, &serde_json::to_string(&Mark { name: name.into(), born: born(&process).unwrap_or_default(), editor: None })?)?;
        Ok(Listener(file))
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The names of the agents that wait for a letter now. Marks of processes that are gone are cleared away.
pub fn listeners(dir: &Path) -> Vec<String> {
    let files = std::fs::read_dir(dir.join(FOLDER)).into_iter().flatten().flatten().map(|file| file.path());
    let mut found = Vec::new();
    for file in files {
        let process = file.file_name().and_then(|name| name.to_str()?.strip_prefix("listener-")?.strip_suffix(".json"));
        let Some(process) = process else { continue };
        match read::<Mark>(&file).ok().flatten() {
            Some(mark) if born(process).as_ref() == Some(&mark.born) => found.push(mark.name),
            _ => drop(std::fs::remove_file(&file)),
        }
    }
    found.sort();
    found.dedup();
    found
}

/// Tells where the editor of this film is.
pub fn mark_editor(dir: &Path, port: u16) -> Result<()> {
    let process = std::process::id();
    let mark = Mark { name: "editor".into(), born: born(&process.to_string()).unwrap_or_default(), editor: Some((process, port)) };
    std::fs::create_dir_all(dir.join(FOLDER))?;
    save(&dir.join(FOLDER).join("editor.json"), &serde_json::to_string(&mark)?)
}

/// The port of the editor that has this film open.
pub fn editor(dir: &Path) -> Option<u16> {
    let mark: Mark = read(&dir.join(FOLDER).join("editor.json")).ok()??;
    let (process, port) = mark.editor?;
    (born(&process.to_string())? == mark.born).then_some(port)
}

/// Changes whenever something was written about notes, or somebody began or stopped waiting.
pub fn trace(dir: &Path) -> String {
    let mut hasher = blake3::Hasher::new();
    for file in [dir.join(FILE), dir.join(FOLDER).join("letter.json"), dir.join(FOLDER).join("past.json")] {
        hasher.update(&std::fs::read(file).unwrap_or_default());
        hasher.update(&[0]);
    }
    hasher.update(listeners(dir).join("/").as_bytes());
    hasher.finalize().to_hex()[..12].to_string()
}
