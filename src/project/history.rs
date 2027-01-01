//! Every change of a project, who made it and how to take it back. All writes to a project go through `Store`.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::fmt;
use std::fs::{self, File};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::accept;
use super::check::Finding;
use super::diff::diff;
use super::journal::{Change, Failure, Journal, Pending};
use super::ops::{replay, Applied, Op, OpError, NAME, ORDER, PLACE};
use super::path::{find, ids_in, item_id, join, overlap, values, Place, Step};
use super::read::id_of;
use super::refs::Kind;
use super::variant::Names;
use super::{same, text, Project};
use crate::system;

/// How often an edit starts again because someone else wrote a file at that moment.
const TRIES: usize = 5;

/// How old a change must be before its time tells it from the next one.
const SETTLED: Duration = Duration::from_millis(2100);

/// How many entries back a number of a clip or motion entry stays taken, even if nobody is known to work from such an old state.
const REMEMBERED: usize = 100;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Author {
    Editor,
    Agent,
    /// Someone who wrote the files directly, by hand or with git.
    Outside,
}

/// One change, with the whole project after it.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Entry {
    pub seq: u64,
    pub revision: String,
    /// The revision before; `null` where the history starts.
    pub parent: Option<String>,
    pub author: Author,
    /// Unix time in milliseconds.
    pub at: u64,
    pub ops: Vec<Op>,
    pub inverse: Vec<Op>,
    pub touched: Vec<String>,
    /// The entry that this one took back.
    pub undoes: Option<u64>,
    /// Something the caller should know, such as that the old history could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
    pub script: Value,
    pub template: Value,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Conflict {
    pub path: String,
    /// What is there now; for a list whose order changed, the ids in order.
    pub current: Value,
}

#[derive(Serialize, Clone, Debug)]
#[serde(tag = "error", content = "details", rename_all = "snake_case")]
pub enum EditError {
    /// Someone else changed these since the base.
    Conflict(Vec<Conflict>),
    Invalid(Vec<Finding>),
    /// Something to be removed is still used at these paths.
    InUse(Vec<String>),
    /// The history does not know this revision, or not what happened since.
    UnknownBase,
    /// A file could not be read or written.
    Io(String),
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            EditError::Conflict(found) => {
                let each: Vec<String> = found.iter().map(|c| format!("{} is now {}", c.path, c.current)).collect();
                write!(f, "changed by someone else: {}", each.join("; "))
            }
            EditError::Invalid(found) => {
                write!(f, "{}", found.iter().map(|finding| finding.message.as_str()).collect::<Vec<_>>().join("; "))
            }
            EditError::InUse(uses) => write!(f, "still in use at {}", uses.join(", ")),
            EditError::UnknownBase => write!(f, "the history does not reach back to this revision; read the project again"),
            EditError::Io(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for EditError {}

fn io(e: impl Into<anyhow::Error>) -> EditError {
    EditError::Io(format!("{:#}", e.into()))
}

fn invalid(path: &str, message: String) -> EditError {
    EditError::Invalid(vec![Finding::error("invalid-operation", path, format!("{path}: {message}"), Some("read the project again".into()))])
}

pub struct Store {
    dir: PathBuf,
    journal: Journal,
}

/// Held while a project is read or written. The file holds the last number given to an entry.
struct Lock(File);

impl Lock {
    fn last(&mut self) -> u64 {
        let mut text = String::new();
        let read = self.0.rewind().and_then(|()| self.0.read_to_string(&mut text));
        read.ok().and_then(|_| text.trim().parse().ok()).unwrap_or(0)
    }

    /// Only matters if the history folder is lost, so a failure is no reason to stop.
    fn set_last(&mut self, seq: u64) {
        let _ = self.0.set_len(0).and_then(|()| self.0.rewind()).and_then(|()| write!(self.0, "{seq}"));
    }
}

/// The project as it is on disk, and the entry that recorded it.
struct State {
    project: Project,
    texts: [String; 2],
    /// The newest entry.
    last: Entry,
}

/// A change that is ready to be checked and written.
struct Plan {
    after: Project,
    applied: Applied,
    undoes: Option<u64>,
}

/// Size and time of change of both files.
type Stamps = [(u64, SystemTime); 2];

fn stamps(dir: &Path) -> Option<Stamps> {
    let of = |name: &str| fs::metadata(dir.join(name)).and_then(|data| Ok((data.len(), data.modified()?))).ok();
    Some([of("script.json")?, of("template.json")?])
}

/// Whether a file with this time that is changed again now would get another time. Some file systems count in steps of two seconds.
fn is_settled(changed: SystemTime) -> bool {
    changed.elapsed().is_ok_and(|age| age > SETTLED)
}

/// The film as it is now, and its revision. The editor asks for them with every picture, so they are read again only when one of
/// the files has changed.
pub fn read(dir: &Path) -> Result<(Project, String)> {
    struct Known {
        /// None as long as the files are so young that another change might not show in them.
        stamps: Option<Stamps>,
        content: [blake3::Hash; 2],
        project: Project,
        revision: String,
    }
    static KNOWN: LazyLock<Mutex<HashMap<PathBuf, Known>>> = LazyLock::new(Mutex::default);
    let now = || stamps(dir).filter(|stamps| stamps.iter().all(|(_, time)| is_settled(*time)));
    let content = || -> Option<[blake3::Hash; 2]> {
        let hash = |name: &str| fs::read(dir.join(name)).ok().map(|bytes| blake3::hash(&bytes));
        Some([hash("script.json")?, hash("template.json")?])
    };
    let before = now();
    if let Some(known) = KNOWN.lock().unwrap().get(dir).filter(|known| before.is_some() && known.stamps == before) {
        return Ok((known.project.clone(), known.revision.clone()));
    }
    // Right after a change, as with every picture while somebody works, the text itself says whether it is still the same. Reading
    // it takes a hundredth of the time that it takes to understand it.
    let text = content();
    if let Some(known) = KNOWN.lock().unwrap().get_mut(dir).filter(|known| text == Some(known.content)) {
        known.stamps = before.filter(|before| stamps(dir).as_ref() == Some(before));
        return Ok((known.project.clone(), known.revision.clone()));
    }
    let project = Store::open(dir)?.project()?;
    let revision = project.revision();
    // Only if nobody has written meanwhile.
    if let Some(content) = text.filter(|text| content().as_ref() == Some(text)) {
        let stamps = before.filter(|before| stamps(dir).as_ref() == Some(before));
        KNOWN.lock().unwrap().insert(dir.into(), Known { stamps, content, project: project.clone(), revision: revision.clone() });
    }
    Ok((project, revision))
}

/// A change without the film after it.
#[derive(Clone)]
pub struct Brief {
    pub seq: u64,
    pub revision: String,
    pub author: Author,
    pub at: u64,
    pub ops: Vec<Op>,
    pub touched: Vec<String>,
    pub undoes: Option<u64>,
}

impl From<Entry> for Brief {
    fn from(entry: Entry) -> Brief {
        let Entry { seq, revision, author, at, ops, touched, undoes, .. } = entry;
        Brief { seq, revision, author, at, ops, touched, undoes }
    }
}

impl Store {
    /// Finishes or drops a write that was interrupted. Files that cannot be read are reported by the first edit.
    pub fn open(dir: &Path) -> Result<Store> {
        let is_project = ["script.json", "template.json"].iter().any(|name| dir.join(name).symlink_metadata().is_ok());
        ensure!(is_project, "{}: there is no script.json", dir.display());
        let dir = system::full(dir).with_context(|| dir.display().to_string())?;
        let store = Store { journal: Journal::new(&dir), dir };
        let mut lock = store.lock()?;
        let _ = store.sync(&mut lock);
        Ok(store)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Reads both files as one state, which `Project::open` cannot promise while someone writes.
    pub fn project(&self) -> Result<Project> {
        let _lock = self.lock()?;
        Project::open(&self.dir)
    }

    /// Applies the operations to the newest state, if nobody changed the same properties after `base`.
    /// If the values are there already nothing is written, and the entry that comes back has no operations.
    pub fn edit(&self, base: &str, author: Author, ops: Vec<Op>) -> Result<Entry, EditError> {
        self.change(author, |state| {
            let since = self.after(&state.last, |entry| entry.revision == base)?;
            let changed: Vec<&String> = since.iter().flat_map(|entry| &entry.touched).collect();
            let names = Names::of(&state.project.script).unwrap_or_default();
            let mut after = state.project.clone();
            let applied = replay(&mut after, &ops, |_| true, Some(&self.taken(since.len()))).map_err(|e| match e {
                OpError::InUse(uses) => EditError::InUse(uses),
                OpError::Place { path, .. } if changed.iter().any(|changed| overlap(changed, &path)) => {
                    EditError::Conflict(conflicts(&state.project, &names, [&path]))
                }
                OpError::Place { path, message } => invalid(&path, message),
            })?;
            let after_names = Names::of(&after.script).unwrap_or_default();
            let is_changed = |path: &&String| {
                let both = [(&state.project, &names), (&after, &after_names)].map(|(project, names)| content(project, names, path, None));
                changed.iter().any(|changed| overlap(changed, path)) && both[0] != both[1]
            };
            let lost: Vec<&String> = applied.touched.iter().filter(is_changed).collect();
            if !lost.is_empty() {
                return Err(EditError::Conflict(conflicts(&state.project, &names, lost)));
            }
            Ok(Plan { after, applied, undoes: None })
        })
    }

    /// Takes back one entry, if what it wrote is still there.
    pub fn undo(&self, seq: u64, author: Author) -> Result<Entry, EditError> {
        self.change(author, |state| {
            let entry = self.load(seq).ok_or_else(|| invalid("history", format!("there is no entry {seq} that can be read")))?;
            if entry.inverse.is_empty() {
                return Err(invalid("history", format!("entry {seq} starts the history, so there is nothing to go back to")));
            }
            let written = Project { dir: self.dir.clone(), script: entry.script.clone(), template: entry.template.clone() };
            let (now, then) = (Names::of(&state.project.script).unwrap_or_default(), Names::of(&written.script).unwrap_or_default());
            let is_changed = |path: &&String| {
                let left = content(&state.project, &now, path, Some((&written, &then)));
                left != content(&written, &then, path, Some((&state.project, &now)))
            };
            let lost: Vec<&String> = entry.touched.iter().filter(is_changed).collect();
            if !lost.is_empty() {
                return Err(EditError::Conflict(conflicts(&state.project, &now, lost)));
            }
            // What was renamed since can only be followed in an unbroken history.
            let since = self.after(&state.last, |entry| entry.seq == seq).unwrap_or_default();
            let ops = still_needed(&state.project, written, &entry, &since);
            let mut after = state.project.clone();
            // A field, a cue or a clip that a layout uses may be missing, or its first definition could never be taken back.
            let mut applied =
                replay(&mut after, &ops, |kind| !matches!(kind, Kind::Cue | Kind::Field | Kind::Clip), Some(&self.taken(since.len())))
                    .map_err(|e| match e {
                        OpError::InUse(uses) => EditError::InUse(uses),
                        OpError::Place { path, .. } => EditError::Conflict(conflicts(&state.project, &now, [&path])),
                    })?;
            // Objects that only held the value are no change of their own.
            let is_around = |path: &str| entry.touched.iter().any(|touched| touched.len() > path.len() && overlap(touched, path));
            applied.touched.retain(|path| entry.touched.contains(path) || !is_around(path));
            Ok(Plan { after, applied, undoes: Some(seq) })
        })
    }

    /// The changes after a revision, oldest first. Fails with `EditError::UnknownBase` if the history does not have it.
    pub fn since(&self, revision: &str) -> Result<Vec<Entry>> {
        let mut lock = self.lock()?;
        let last = match self.sync(&mut lock) {
            Ok(state) => state.last,
            // The files cannot be read now; the history still can.
            Err(e) => self.newest().ok_or(e)?,
        };
        Ok(self.after(&last, |entry| entry.revision == revision)?)
    }

    /// The last changes, oldest first.
    pub fn recent(&self, count: usize) -> Result<Vec<Entry>> {
        let _lock = self.lock()?;
        let mut entries: Vec<Entry> = self.numbers().into_iter().take(count).filter_map(|seq| self.load(seq)).collect();
        entries.reverse();
        Ok(entries)
    }

    /// The same in brief. Each entry holds the whole film, so what was read once is kept: the editor asks after every change.
    pub fn briefs(&self, count: usize) -> Result<Vec<Brief>> {
        type Known = HashMap<PathBuf, ((u64, SystemTime), Brief)>;
        static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Mutex::default);
        let _lock = self.lock()?;
        let brief = |seq: u64| {
            let file = self.journal.entry(seq);
            let stamp = fs::metadata(&file).and_then(|data| Ok((data.len(), data.modified()?))).ok()?;
            if let Some((_, brief)) = KNOWN.lock().unwrap().get(&file).filter(|(known, _)| *known == stamp) {
                return Some(brief.clone());
            }
            let brief = Brief::from(self.load(seq)?);
            if is_settled(stamp.1) {
                KNOWN.lock().unwrap().insert(file, (stamp, brief.clone()));
            }
            Some(brief)
        };
        let mut briefs: Vec<Brief> = self.numbers().into_iter().take(count).filter_map(brief).collect();
        briefs.reverse();
        Ok(briefs)
    }

    /// One change in full, if the history still has it.
    pub fn entry(&self, seq: u64) -> Result<Entry> {
        let _lock = self.lock()?;
        self.load(seq).with_context(|| format!("there is no change {seq} in the history"))
    }

    fn change(&self, author: Author, plan: impl Fn(&State) -> Result<Plan, EditError>) -> Result<Entry, EditError> {
        let mut lock = self.lock().map_err(io)?;
        for _ in 0..TRIES {
            let mut state = self.sync(&mut lock)?;
            // The entry that starts a new history says why; the first edit after it passes that on.
            let notice = state.last.notice.take().filter(|_| state.last.parent.is_none());
            let Plan { after, applied, undoes } = plan(&state)?;
            let is_same = [(&state.project.script, &after.script), (&state.project.template, &after.template)].map(|(a, b)| same(a, b));
            if is_same == [true, true] {
                let nothing =
                    Entry { author, at: now(), ops: vec![], inverse: vec![], touched: vec![], undoes: None, notice, ..state.last };
                return Ok(nothing);
            }
            accept::check(&state.project, &after, &applied.touched, undoes.is_some()).map_err(EditError::Invalid)?;

            let [script, template] = self.changes(&state, &after, is_same)?;
            let entry = Entry {
                seq: self.next(&mut lock),
                revision: after.revision(),
                parent: Some(state.last.revision),
                author,
                at: now(),
                ops: applied.ops,
                inverse: applied.inverse,
                touched: applied.touched,
                undoes,
                notice,
                script: after.script,
                template: after.template,
            };
            let pending = Pending { entry, script, template };
            match self.journal.commit(&pending) {
                Ok(()) => {
                    lock.set_last(pending.entry.seq);
                    return Ok(pending.entry);
                }
                Err(Failure::Changed) => continue,
                Err(Failure::Io(e)) => return Err(io(e)),
            }
        }
        Err(EditError::Io("someone else keeps writing the project's files; try again".into()))
    }

    /// The new text of each file that changes.
    fn changes(&self, state: &State, after: &Project, is_same: [bool; 2]) -> Result<[Option<Change>; 2], EditError> {
        let names = Names::of(&after.script).unwrap_or_default();
        let olds = [&state.project.script, &state.project.template];
        let news = [&after.script, &after.template];
        let patched: Vec<Option<String>> =
            (0..2).map(|i| text::patch(system::unmarked(&state.texts[i]), olds[i], news[i], &names)).collect();
        let whole = |i: usize| format!("{:#}\n", news[i]);
        let mut texts = [0, 1].map(|i| if is_same[i] { state.texts[i].clone() } else { patched[i].clone().unwrap_or_else(|| whole(i)) });
        let reads_back = |texts: &[String; 2]| {
            let read = Project::parse(&self.dir, &texts[0], &texts[1]);
            read.is_ok_and(|read| same(&read.script, &after.script) && same(&read.template, &after.template))
        };
        if !reads_back(&texts) {
            texts = [0, 1].map(|i| if is_same[i] { state.texts[i].clone() } else { whole(i) });
            if !reads_back(&texts) {
                return Err(EditError::Io("the result could not be read back, so nothing was written".into()));
            }
        }
        let [script, template] = texts;
        let [old_script, old_template] = state.texts.clone();
        let change = |old: String, new: String| (old != new).then_some(Change { old, new });
        Ok([change(old_script, script), change(old_template, template)])
    }

    /// Waits for others, then cleans up after a crash.
    fn lock(&self) -> Result<Lock> {
        let own = self.dir.join(".agentframes");
        let history = own.join("history");
        if fs::metadata(&history).is_ok_and(|found| !found.is_dir()) {
            system::rename(&history, &own.join("history.damaged"))?;
        }
        fs::create_dir_all(&history).with_context(|| history.display().to_string())?;
        let ignore = own.join(".gitignore");
        if !ignore.exists() {
            fs::write(&ignore, "*\n").with_context(|| ignore.display().to_string())?;
        }
        let path = own.join("lock");
        let file = File::options().read(true).write(true).create(true).truncate(false).open(&path);
        let file = file.with_context(|| path.display().to_string())?;
        file.lock().with_context(|| path.display().to_string())?;
        self.journal.recover().context("the last write was interrupted and cannot be cleaned up")?;
        Ok(Lock(file))
    }

    /// Reads the files, and records what was changed past the store.
    fn sync(&self, lock: &mut Lock) -> Result<State, EditError> {
        let read = |name: &str| {
            let path = self.dir.join(name);
            fs::read_to_string(&path).with_context(|| path.display().to_string()).map_err(io)
        };
        let texts = [read("script.json")?, read("template.json")?];
        let project = Project::parse(&self.dir, &texts[0], &texts[1]).map_err(io)?;
        let revision = project.revision();
        let last = self.newest();
        if let Some(last) = last.as_ref().filter(|last| last.revision == revision) {
            return Ok(State { project, texts, last: last.clone() });
        }

        let mut entry = Entry {
            seq: self.next(lock),
            revision,
            parent: None,
            author: Author::Outside,
            at: now(),
            ops: Vec::new(),
            inverse: Vec::new(),
            touched: Vec::new(),
            undoes: None,
            notice: None,
            script: project.script.clone(),
            template: project.template.clone(),
        };
        match last {
            Some(last) => {
                let mut old = Project { dir: self.dir.clone(), script: last.script, template: last.template };
                entry.ops = diff(&old, &project);
                let applied = replay(&mut old, &entry.ops, |_| false, None).map_err(io)?;
                (entry.inverse, entry.touched, entry.parent) = (applied.inverse, applied.touched, Some(last.revision));
            }
            None if entry.seq > 1 => {
                entry.notice = Some(format!("the history could not be read; a new one starts with entry {}", entry.seq));
            }
            None => {}
        }
        self.journal.record(&entry).map_err(io)?;
        lock.set_last(entry.seq);
        Ok(State { project, texts, last: entry })
    }

    fn numbers(&self) -> Vec<u64> {
        let files = fs::read_dir(self.dir.join(".agentframes/history")).into_iter().flatten().flatten();
        let number = |file: fs::DirEntry| file.file_name().to_str()?.strip_suffix(".json")?.parse::<u32>().ok().map(u64::from);
        let mut numbers: Vec<u64> = files.filter_map(number).collect();
        numbers.sort_unstable_by(|a, b| b.cmp(a));
        numbers
    }

    fn next(&self, lock: &mut Lock) -> u64 {
        self.numbers().first().copied().unwrap_or(0).max(lock.last()) + 1
    }

    /// An entry that says what it said when it was written.
    fn load(&self, seq: u64) -> Option<Entry> {
        let entry: Entry = serde_json::from_slice(&fs::read(self.journal.entry(seq)).ok()?).ok()?;
        let content = Project { dir: PathBuf::new(), script: entry.script.clone(), template: entry.template.clone() };
        (entry.seq == seq && content.revision() == entry.revision).then_some(entry)
    }

    /// `None` without a history, and if its last entry is damaged: older ones do not say what the files were.
    fn newest(&self) -> Option<Entry> {
        self.load(*self.numbers().first()?)
    }

    /// The ids a list had in recent states: a number that meant an item to someone is not given to another one. `since` counts the
    /// entries after the base of the edit, all of which are looked at.
    fn taken(&self, since: usize) -> impl Fn(&str) -> Vec<String> + '_ {
        let past = OnceCell::new();
        move |list| {
            let state = |entry: Entry| Project { dir: PathBuf::new(), script: entry.script, template: entry.template };
            let recent = || self.numbers().into_iter().take(REMEMBERED.max(since + 1)).filter_map(|seq| self.load(seq)).map(state);
            let past: &Vec<Project> = past.get_or_init(|| recent().collect());
            past.iter().flat_map(|state| ids_in(state, list)).collect()
        }
    }

    /// The entries after the last one that is the base, oldest first.
    fn after(&self, last: &Entry, is_base: impl Fn(&Entry) -> bool) -> Result<Vec<Entry>, EditError> {
        let mut found: Vec<Entry> = Vec::new();
        for seq in self.numbers() {
            let entry = if seq == last.seq { last.clone() } else { self.load(seq).ok_or(EditError::UnknownBase)? };
            let is_next = found.last().is_none_or(|next| next.parent.as_ref() == Some(&entry.revision));
            if !is_next {
                break;
            }
            if is_base(&entry) {
                found.reverse();
                return Ok(found);
            }
            found.push(entry);
        }
        Err(EditError::UnknownBase)
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_millis() as u64)
}

/// What the history means by one of its names, comparable between two states. The order of a list counts only
/// for the items that `other` has as well.
fn content(project: &Project, names: &Names, touched: &str, other: Option<(&Project, &Names)>) -> Vec<Value> {
    if let Some(list) = touched.strip_suffix(ORDER) {
        let ids = |project, names| -> Vec<Value> {
            let list = find(project, names, list).ok();
            list.iter().flat_map(Place::inside).map(|item| json!(item.id())).collect()
        };
        let own = ids(project, names);
        let theirs = other.map(|(other, names)| ids(other, names));
        return own.into_iter().filter(|id| theirs.as_ref().is_none_or(|theirs| theirs.contains(id))).collect();
    }
    let exists = touched.strip_suffix(PLACE).or(touched.strip_suffix(NAME));
    match exists {
        Some(path) => vec![json!(!values(project, names, path).is_empty())],
        // As text, because two objects are equal even if their keys are in another order.
        None => values(project, names, touched).into_iter().map(|value| json!(value.to_string())).collect(),
    }
}

/// What to show for paths that were changed by someone else.
fn conflicts<'a>(project: &Project, names: &Names, touched: impl IntoIterator<Item = &'a String>) -> Vec<Conflict> {
    let mut found: Vec<Conflict> = Vec::new();
    for path in touched {
        let (path, current) = match path.strip_suffix(ORDER) {
            Some(list) => (list, Value::Array(content(project, names, path, None))),
            None => {
                let path = path.strip_suffix(PLACE).or(path.strip_suffix(NAME)).unwrap_or(path);
                let current = values(project, names, path);
                (path, if current.len() > 1 { json!(current) } else { current.first().map_or(Value::Null, |value| (*value).clone()) })
            }
        };
        if !found.iter().any(|known| known.path == path) {
            found.push(Conflict { path: path.into(), current });
        }
    }
    found
}

/// The inverse of an entry as it fits the present state: without the steps for objects around its values that have become useful
/// to others, and with a neighbour that is still there. `written` is the state after the entry, `since` what came later.
fn still_needed(project: &Project, mut written: Project, entry: &Entry, since: &[Entry]) -> Vec<Op> {
    let mut state = project.clone();
    let mut ops = Vec::new();
    for op in &entry.inverse {
        // The caller applies the whole list again and reports what is wrong with it.
        let _ = replay(&mut written, std::slice::from_ref(op), |_| false, None);
        let names = Names::of(&state.script).unwrap_or_default();
        let place = |path: &str| find(&state, &names, path).ok();
        let is_own = |path: &str| {
            let touch = place(path).map_or(path.to_string(), |place| place.touch);
            entry.touched.contains(&touch) || entry.touched.iter().any(|touched| touched == path)
        };
        let is_empty = |value: &Value| value.as_object().is_some_and(|v| v.is_empty()) || value.as_array().is_some_and(|v| v.is_empty());
        let is_key = |path: &str| place(path).is_some_and(|place| matches!(place.steps.last(), Some(Step::Key(_))));
        let needed = match op {
            Op::Remove { path } => is_own(path) || place(path).is_some_and(|place| is_empty(place.value)),
            Op::Set { path, .. } => is_own(path) || place(path).is_none(),
            // Where a key stands means nothing, so its neighbour may be gone.
            Op::Move { path, before: Some(before) } if is_key(path) => {
                let around = place(path).and_then(|place| place.parent(&state));
                around.is_some_and(|around| around.key(before).is_some())
            }
            _ => true,
        };
        if !needed {
            continue;
        }
        let op = match op {
            Op::Insert { path, value, before: Some(_) } => {
                let written_names = Names::of(&written.script).unwrap_or_default();
                let id = item_id(value, &written_names).unwrap_or_default();
                let list = find(&written, &written_names, path).ok();
                let before = neighbour(list, id, place(path), since);
                Op::Insert { path: path.clone(), value: value.clone(), before }
            }
            Op::Move { path, before: Some(_) } if !is_key(path) => {
                let written_names = Names::of(&written.script).unwrap_or_default();
                let item = find(&written, &written_names, path).ok();
                let id = item.as_ref().and_then(Place::id).unwrap_or_default();
                let list = item.as_ref().and_then(|item| item.parent(&written));
                let before = neighbour(list, id, place(path).and_then(|item| item.parent(&state)), since);
                Op::Move { path: path.clone(), before }
            }
            op => op.clone(),
        };
        let _ = replay(&mut state, std::slice::from_ref(&op), |_| false, None);
        ops.push(op);
    }
    ops
}

/// The first item that came after this one in the old list and is still in the present one, by its present id.
fn neighbour(old: Option<Place>, id: &str, now: Option<Place>, since: &[Entry]) -> Option<String> {
    let (old, now) = (old?, now?);
    let left: Vec<&str> = now.inside().iter().filter_map(Place::id).collect();
    let items = old.inside();
    let after = items.iter().filter_map(Place::id).skip_while(|other| *other != id).skip(1);
    let mut present = after.map(|id| present_id(&old.touch, id, since));
    present.find_map(|id| id.filter(|id| left.contains(&id.as_str())))
}

/// What an item of this list is called after later changes; `None` if it is not there any more.
fn present_id(list: &str, id: &str, since: &[Entry]) -> Option<String> {
    let mut id = id.to_string();
    let mut is_gone = false;
    for (entry, op) in since.iter().flat_map(|entry| entry.ops.iter().map(move |op| (entry, op))) {
        let is_touched = entry.touched.contains(&join(list, &id));
        let is_named = |path: &str| is_touched && path.rsplit('/').next() == Some(id.as_str());
        match op {
            Op::Rename { path, id: new } if !is_gone && is_named(path) => id = new.clone(),
            Op::Remove { path } if is_named(path) => is_gone = true,
            Op::Insert { value, .. } if is_touched && id_of(value) == Some(id.as_str()) => is_gone = false,
            _ => {}
        }
    }
    (!is_gone).then_some(id)
}
