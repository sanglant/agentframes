//! Writes both files of a project and the history entry so that a crash leaves all of it or nothing.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::history::Entry;
use crate::system::{self, sync_folder};

/// What is about to be written. It is on disk before the first file changes.
#[derive(Serialize, Deserialize)]
pub struct Pending {
    pub entry: Entry,
    /// The files that change, as text.
    pub script: Option<Change>,
    pub template: Option<Change>,
}

#[derive(Serialize, Deserialize)]
pub struct Change {
    pub old: String,
    pub new: String,
}

#[derive(Debug)]
pub enum Failure {
    /// Someone else wrote one of the files in the meantime; nothing of this write is left.
    Changed,
    Io(io::Error),
}

impl From<io::Error> for Failure {
    fn from(e: io::Error) -> Self {
        Failure::Io(e)
    }
}

pub struct Journal {
    /// The project's folder.
    dir: PathBuf,
}

/// One of the two files during a write.
struct Target<'a> {
    change: &'a Change,
    path: PathBuf,
    part: PathBuf,
}

impl Target<'_> {
    fn text(&self) -> Option<String> {
        fs::read_to_string(&self.path).ok()
    }

    fn put(&self, text: &str) -> io::Result<()> {
        write(&self.part, text.as_bytes())?;
        fs::set_permissions(&self.part, fs::metadata(&self.path)?.permissions())
    }

    /// Puts the part file in place, unless the file no longer has this text. Nothing comes between looking and renaming:
    /// a program that saves in that instant is the one thing that could still be overwritten.
    fn swap(&self, expected: &str) -> Result<(), Failure> {
        step()?;
        // Looked at anew with each try, where another program can hold the file for a moment.
        let is_done = system::patiently(|| match self.text().as_deref() == Some(expected) {
            true => {
                system::unprotect(&self.path);
                fs::rename(&self.part, &self.path).map(|()| true)
            }
            false => Ok(false),
        })?;
        if !is_done {
            return Err(Failure::Changed);
        }
        step()?;
        Ok(sync_folder(&self.path)?)
    }
}

impl Journal {
    pub fn new(dir: &Path) -> Journal {
        Journal { dir: dir.into() }
    }

    fn pending(&self) -> PathBuf {
        self.dir.join(".agentframes/pending.json")
    }

    pub fn entry(&self, seq: u64) -> PathBuf {
        self.dir.join(format!(".agentframes/history/{seq}.json"))
    }

    /// The files that change, always in the same order. A link stays one: its target is what is written.
    fn targets<'a>(&self, pending: &'a Pending) -> Vec<Target<'a>> {
        let files = [("script.json", &pending.script), ("template.json", &pending.template)];
        let target = |(name, change): (&str, &'a Option<Change>)| {
            let path = self.dir.join(name);
            let path = system::full(&path).unwrap_or(path);
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            let part = path.with_file_name(format!(".{file}.{}.part", pending.entry.revision));
            change.as_ref().map(|change| Target { change, path, part })
        };
        files.into_iter().filter_map(target).collect()
    }

    pub fn commit(&self, pending: &Pending) -> Result<(), Failure> {
        let done = self.start(pending).and_then(|()| self.finish(pending));
        if done.is_err() {
            // If this fails too, the journal stays and the next one to open the project repeats it.
            let _ = self.roll_back(pending);
        }
        done
    }

    fn start(&self, pending: &Pending) -> Result<(), Failure> {
        Ok(replace(&self.pending(), &serde_json::to_vec(pending).map_err(io::Error::from)?)?)
    }

    fn finish(&self, pending: &Pending) -> Result<(), Failure> {
        let targets = self.targets(pending);
        for target in &targets {
            target.put(&target.change.new)?;
        }
        // While a part file is there, its file still has the old text. `recover` relies on it.
        for target in &targets {
            target.swap(&target.change.old)?;
        }
        self.close(pending)
    }

    /// The files are written: records it and drops the journal.
    fn close(&self, pending: &Pending) -> Result<(), Failure> {
        self.record(&pending.entry)?;
        // The write is complete. A journal that stays is recognised by its entry.
        let _ = remove(&self.pending());
        Ok(())
    }

    pub fn record(&self, entry: &Entry) -> io::Result<()> {
        replace(&self.entry(entry.seq), &serde_json::to_vec(entry)?)
    }

    /// Puts the old text back wherever the new one is, and leaves what others wrote.
    fn roll_back(&self, pending: &Pending) -> io::Result<()> {
        let targets = self.targets(pending);
        for target in &targets {
            if target.text().as_ref() == Some(&target.change.new) {
                target.put(&target.change.old)?;
                match target.swap(&target.change.new) {
                    Ok(()) | Err(Failure::Changed) => {}
                    Err(Failure::Io(e)) => return Err(e),
                }
            }
        }
        // The last one first: `recover` reads from an earlier part file that is gone that its file was renamed.
        targets.iter().rev().try_for_each(|target| remove(&target.part))?;
        remove(&self.entry(pending.entry.seq))?;
        remove(&self.pending())
    }

    /// Finishes or drops what a crash left behind.
    pub fn recover(&self) -> io::Result<()> {
        // A journal that was never finished: the files are as they were.
        remove(&self.pending().with_extension("json.part"))?;
        let text = match fs::read(self.pending()) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        // It is renamed into place when complete, so a damaged one tells nothing about the files.
        let Ok(pending) = serde_json::from_slice::<Pending>(&text) else { return remove(&self.pending()) };
        let targets = self.targets(&pending);
        let recorded = fs::read(self.entry(pending.entry.seq)).ok().and_then(|text| serde_json::from_slice::<Entry>(&text).ok());
        if recorded.is_some_and(|entry| entry.revision == pending.entry.revision && entry.at == pending.entry.at) {
            targets.iter().try_for_each(|target| remove(&target.part))?;
            return remove(&self.pending());
        }

        let texts: Vec<Option<String>> = targets.iter().map(Target::text).collect();
        let is_new = |i: usize| texts[i].as_ref() == Some(&targets[i].change.new);
        let is_old = |i: usize| texts[i].as_ref() == Some(&targets[i].change.old);
        // Someone may have edited a file after the crash. Whether they saw the new text follows from the order of a write:
        // all part files are made first, then each is renamed, and an earlier file is new before a later one.
        let saw_new = |i: usize| {
            let was_reached = i > 0 || (1..targets.len()).any(|later| is_new(later) || targets[later].part.exists());
            was_reached && !targets[i].part.exists() && (0..i).all(is_new)
        };
        if !(0..targets.len()).all(|i| is_new(i) || is_old(i) || saw_new(i)) {
            return self.roll_back(&pending);
        }
        let left: Vec<&Target> = targets.iter().enumerate().filter(|(i, _)| is_old(*i)).map(|(_, target)| target).collect();
        left.iter().try_for_each(|target| target.put(&target.change.new))?;
        for target in left {
            match target.swap(&target.change.old) {
                Ok(()) => {}
                // Someone is writing right now, so this has to be looked at again.
                Err(Failure::Changed) => return self.recover(),
                Err(Failure::Io(e)) => return Err(e),
            }
        }
        targets.iter().try_for_each(|target| remove(&target.part))?;
        self.record(&pending.entry)?;
        remove(&self.pending())
    }
}

/// Every change of the disk goes through the functions below, one step each, so tests can stop between any two.
fn step() -> io::Result<()> {
    #[cfg(test)]
    tests::step()?;
    Ok(())
}

fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    step()?;
    let mut file = File::create(path)?;
    file.write_all(bytes)?;
    step()?;
    file.sync_all()
}

fn rename(from: &Path, to: &Path) -> io::Result<()> {
    step()?;
    system::rename(from, to)?;
    step()?;
    sync_folder(to)
}

fn remove(path: &Path) -> io::Result<()> {
    step()?;
    match system::remove(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Writes a whole file or leaves the one that is there.
fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let part = path.with_extension("json.part");
    let done = write(&part, bytes).and_then(|()| rename(&part, path));
    if done.is_err() {
        let _ = fs::remove_file(&part);
    }
    done
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::BTreeSet;
    use std::io;
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use serde_json::json;

    use crate::project::history::{Author, EditError, Entry, Store};
    use crate::project::ops::Op;
    use crate::project::Project;

    #[derive(Clone, Copy, PartialEq)]
    enum Stop {
        /// The process ends here: nothing after it runs.
        Crash,
        /// The disk refuses this one step.
        Error,
        /// Someone writes a file at this moment.
        Edit,
    }

    thread_local! {
        static STOP: Cell<Option<(usize, Stop)>> = const { Cell::new(None) };
        static FILE: Cell<Option<&'static Path>> = const { Cell::new(None) };
    }

    pub fn step() -> io::Result<()> {
        let Some((left, stop)) = STOP.get() else { return Ok(()) };
        STOP.set((left > 0).then(|| (left - 1, stop)));
        match stop {
            _ if left > 0 => Ok(()),
            // Unlike `panic!`, this prints nothing.
            Stop::Crash => std::panic::resume_unwind(Box::new("crash")),
            Stop::Error => Err(io::Error::other("the disk is full")),
            Stop::Edit => by_hand(FILE.get().expect("a file to edit")),
        }
    }

    /// Runs `f` until the given step. Returns `None` after a crash, and whether that step was reached.
    fn stopped<T>(at: usize, stop: Stop, f: impl FnOnce() -> T) -> (Option<T>, bool) {
        STOP.set(Some((at, stop)));
        let done = catch_unwind(AssertUnwindSafe(f)).ok();
        (done, STOP.replace(None).is_none())
    }

    struct Film(PathBuf);

    impl Film {
        fn new() -> Film {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let name = format!("af-journal-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
            let dir = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&dir).unwrap();
            for name in ["script.json", "template.json"] {
                std::fs::copy(Path::new("tests/fixtures/small").join(name), dir.join(name)).unwrap();
            }
            Film(dir)
        }

        fn become_like(&self, other: &Film) {
            for dir in ["", ".agentframes", ".agentframes/history"] {
                std::fs::create_dir_all(self.0.join(dir)).unwrap();
                for file in std::fs::read_dir(other.0.join(dir)).unwrap().map(|file| file.unwrap()) {
                    if file.file_type().unwrap().is_file() {
                        std::fs::copy(file.path(), self.0.join(dir).join(file.file_name())).unwrap();
                    }
                }
            }
        }

        fn texts(&self) -> [String; 2] {
            ["script.json", "template.json"].map(|name| std::fs::read_to_string(self.0.join(name)).unwrap())
        }

        fn revision(&self) -> String {
            Project::open(&self.0).unwrap().revision()
        }

        fn entries(&self) -> Vec<Entry> {
            let files = std::fs::read_dir(self.0.join(".agentframes/history")).unwrap().map(|file| file.unwrap().path());
            let texts = files.filter(|path| path.extension().unwrap() == "json").map(|path| std::fs::read(path).unwrap());
            let mut entries: Vec<Entry> = texts.map(|text| serde_json::from_slice(&text).unwrap()).collect();
            entries.sort_by_key(|entry| entry.seq);
            entries
        }

        fn has_no_leftovers(&self) {
            for dir in ["", ".agentframes", ".agentframes/history"] {
                for file in std::fs::read_dir(self.0.join(dir)).unwrap() {
                    let name = file.unwrap().file_name().into_string().unwrap();
                    assert!(!name.contains(".part") && name != "pending.json", "{dir}/{name} was left behind");
                }
            }
        }

        /// The history says what is on disk, and the project can be edited.
        fn is_sound(&self) {
            let store = Store::open(&self.0).unwrap();
            self.has_no_leftovers();
            assert_eq!(self.entries().last().unwrap().revision, self.revision());
            store.edit(&self.revision(), Author::Agent, vec![set("script/scenes/intro/length", json!(9))]).unwrap();
            let entries = self.entries();
            assert!(entries.windows(2).all(|pair| pair[1].parent.as_ref() == Some(&pair[0].revision)));
            assert_eq!(entries.iter().map(|entry| entry.seq).collect::<BTreeSet<_>>().len(), entries.len());
        }
    }

    impl Drop for Film {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn set(path: &str, value: serde_json::Value) -> Op {
        Op::Set { path: path.into(), value }
    }

    /// Changes both files.
    fn both() -> Vec<Op> {
        vec![set("script/fps", json!(25)), set("template/tokens/colors/ink", json!("#000"))]
    }

    /// What a person might do to a file: they see its present text and change something of their own.
    fn by_hand(file: &Path) -> io::Result<()> {
        let text = std::fs::read_to_string(file)?;
        std::fs::write(file, text.replace("\"id\": \"outro\"", "\"id\": \"mine\"").replace("#f8f9fa", "#123456"))
    }

    fn is_mine(text: &str) -> bool {
        text.contains("\"mine\"") || text.contains("#123456")
    }

    fn without_mine(texts: [String; 2]) -> [String; 2] {
        texts.map(|text| text.replace("\"id\": \"mine\"", "\"id\": \"outro\"").replace("#123456", "#f8f9fa"))
    }

    fn after_edit() -> [String; 2] {
        let film = Film::new();
        Store::open(&film.0).unwrap().edit(&film.revision(), Author::Agent, both()).unwrap();
        film.texts()
    }

    #[test]
    fn crash_at_every_step() {
        let new = after_edit();
        for at in 0.. {
            let film = Film::new();
            let store = Store::open(&film.0).unwrap();
            let (base, old) = (film.revision(), film.texts());
            let (done, was_reached) = stopped(at, Stop::Crash, || store.edit(&base, Author::Agent, both()));
            if !was_reached {
                assert!(done.unwrap().is_ok() && at > 10, "only {at} steps");
                break;
            }
            // The recovery is cut off as well, at every step of its own.
            for again in 0.. {
                let copy = Film::new();
                copy.become_like(&film);
                let (_, was_reached) = stopped(again, Stop::Crash, || Store::open(&copy.0).map(drop));
                Store::open(&copy.0).unwrap();
                let texts = copy.texts();
                assert!(texts == old || texts == new, "a mix after step {at} and {again}");
                assert_eq!(copy.entries().len(), if texts == new { 2 } else { 1 }, "step {at} and {again}");
                copy.is_sound();
                if !was_reached {
                    break;
                }
            }
        }
    }

    #[test]
    fn failure_at_every_step() {
        let new = after_edit();
        for at in 0.. {
            let film = Film::new();
            let store = Store::open(&film.0).unwrap();
            let (base, old) = (film.revision(), film.texts());
            let (done, was_reached) = stopped(at, Stop::Error, || store.edit(&base, Author::Agent, both()));
            match done.unwrap() {
                Ok(_) => assert!(film.texts() == new && film.entries().len() == 2, "step {at}"),
                Err(EditError::Io(message)) => {
                    film.has_no_leftovers();
                    assert!(message.contains("disk is full"), "{message}");
                    assert!(film.texts() == old && film.entries().len() == 1, "step {at}");
                }
                Err(other) => panic!("{other:?}"),
            }
            film.is_sound();
            if !was_reached {
                break;
            }
        }
    }

    /// Someone edits one of the files after a crash, before the project is opened again.
    #[test]
    fn edit_after_a_crash() {
        let new = after_edit();
        let check = |name: &str, at: usize| {
            let film = Film::new();
            let store = Store::open(&film.0).unwrap();
            let (base, old) = (film.revision(), film.texts());
            let (_, was_reached) = stopped(at, Stop::Crash, || store.edit(&base, Author::Agent, both()));
            if !was_reached {
                return false;
            }
            by_hand(&film.0.join(name)).unwrap();
            for again in 0.. {
                let copy = Film::new();
                copy.become_like(&film);
                let (_, was_reached) = stopped(again, Stop::Crash, || Store::open(&copy.0).map(drop));
                Store::open(&copy.0).unwrap();
                let texts = copy.texts();
                assert!(texts.iter().any(|text| is_mine(text)), "the edit of {name} after step {at} is lost");
                let texts = without_mine(texts);
                assert!(texts == old || texts == new, "a mix after steps {at} and {again} and an edit of {name}");
                copy.is_sound();
                if !was_reached {
                    return true;
                }
            }
            true
        };
        const THREADS: usize = 4;
        std::thread::scope(|scope| {
            for (name, first) in ["script.json", "template.json"].iter().flat_map(|name| (0..THREADS).map(move |first| (name, first))) {
                let check = &check;
                scope.spawn(move || (first..).step_by(THREADS).take_while(|at| check(name, *at)).count());
            }
        });
    }

    /// Someone saves a file while an edit is being written. Neither may be lost.
    #[test]
    fn edit_during_a_write() {
        let mut started_again = 0;
        for name in ["script.json", "template.json"] {
            for at in 0.. {
                let film = Film::new();
                let store = Store::open(&film.0).unwrap();
                let base = film.revision();
                FILE.set(Some(Box::leak(film.0.join(name).into_boxed_path())));
                let (done, was_reached) = stopped(at, Stop::Edit, || store.edit(&base, Author::Agent, both()));
                if !was_reached {
                    break;
                }
                done.unwrap().unwrap();
                let texts = film.texts();
                assert!(texts.iter().any(|text| is_mine(text)), "the edit of {name} at step {at} is lost");
                assert!(texts[0].contains("\"fps\": 25") && texts[1].contains("\"#000\""), "step {at}");
                started_again += usize::from(film.entries().len() == 3 && film.entries()[1].author == Author::Outside);
                film.is_sound();
            }
        }
        assert!(started_again > 4, "{started_again}");
    }
}
