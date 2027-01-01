//! A film as people and agents write it: `script.json` and `template.json`.

pub mod about;
mod accept;
pub mod camera;
pub mod check;
pub mod compile;
mod content;
pub mod cutout;
pub mod cutting;
mod diff;
pub mod files;
pub mod film;
pub mod focus;
pub mod format;
pub mod grow;
pub mod history;
mod journal;
mod kept;
pub mod layout;
mod level;
pub mod library;
mod lines;
pub mod listen;
pub mod media;
mod mixer;
mod motion;
mod nodes;
pub mod notes;
pub mod ops;
pub mod pace;
mod path;
pub mod pin;
mod read;
mod ready;
mod refs;
pub mod review;
pub mod skills;
pub mod sound;
pub mod speech;
pub mod standing;
mod steer;
mod stretch;
pub mod styles;
pub mod subtitles;
pub mod surround;
pub mod synth;
pub mod templates;
mod text;
pub mod tone;
mod transition;
pub mod variant;
pub mod voice;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{ensure, Context, Result};
use serde_json::Value;

use crate::model::Font;
use crate::system;

use check::Finding;
use format::{Script, Template};
use read::{Source, Spot};
use variant::{Choices, Level, Names, Output};

#[derive(Clone, Debug)]
pub struct Project {
    pub dir: PathBuf,
    pub script: Value,
    pub template: Value,
}

impl Project {
    /// Reads both files as they are. While others write, or after a crash, `history::Store::project` is the safe way to read.
    pub fn open(dir: &Path) -> Result<Project> {
        let read = |name: &str| {
            let path = dir.join(name);
            std::fs::read_to_string(&path).with_context(|| path.display().to_string())
        };
        Project::parse(dir, &read("script.json")?, &read("template.json")?)
    }

    fn parse(dir: &Path, script: &str, template: &str) -> Result<Project> {
        let read = |name: &str, text: &str| -> Result<Value> {
            let (path, text) = (dir.join(name), system::unmarked(text));
            let _: read::NoKeyTwice = serde_json::from_str(text).with_context(|| path.display().to_string())?;
            let value: Value = serde_json::from_str(text).with_context(|| path.display().to_string())?;
            ensure!(value.is_object(), "{}: the file must hold one JSON object", path.display());
            Ok(value)
        };
        Ok(Project { dir: dir.into(), script: read("script.json", script)?, template: read("template.json", template)? })
    }

    /// The value at a path such as `script/scenes/intro/fields/title`.
    pub fn value(&self, path: &str) -> Result<Value> {
        let names = Names::of(&self.script).unwrap_or_default();
        path::find(self, &names, path.trim_matches('/')).map(|place| place.value.clone()).map_err(|miss| match miss {
            path::Miss::Missing { at, rest } => {
                let known: Vec<String> = match at.level.holds_items() {
                    true => at.items().iter().filter_map(|item| item.id().map(String::from)).collect(),
                    false => at.value.as_object().map(|map| map.keys().cloned().collect()).unwrap_or_default(),
                };
                let step = rest.first().map(String::as_str).unwrap_or_default();
                anyhow::anyhow!("{} has no \"{step}\"; it has: {}", at.path, known.join(", "))
            }
            path::Miss::Several(paths) => anyhow::anyhow!("{path} means several elements: {}", paths.join(", ")),
            path::Miss::Wrong { path, message } => anyhow::anyhow!("{path}: {message}"),
        })
    }

    /// Follows the content of both files, not their white space.
    pub fn revision(&self) -> String {
        // Writing and hashing both texts takes milliseconds for a long film, and every picture asks several times.
        static KNOWN: Mutex<Vec<([u64; 2], String)>> = Mutex::new(Vec::new());
        let mark = [&self.script, &self.template].into_iter().fold([1, 2], kept::mark);
        let known = || KNOWN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((_, revision)) = known().iter().find(|(other, _)| *other == mark) {
            return revision.clone();
        }
        let revision = self.hashed();
        let mut known = known();
        if known.len() >= 16 {
            known.remove(0);
        }
        known.push((mark, revision.clone()));
        revision
    }

    fn hashed(&self) -> String {
        let mut hasher = blake3::Hasher::new();
        for text in [&self.script, &self.template].map(|value| format!("{value:#}\n")) {
            hasher.update(&(text.len() as u64).to_le_bytes());
            hasher.update(text.as_bytes());
        }
        hasher.finalize().to_hex()[..12].to_string()
    }

    /// The film as one output sees it: one value per choice, and only the scenes that output has.
    pub fn typed(&self, output: &Output) -> Result<(Script, Template), Vec<Finding>> {
        static TYPED: kept::Last<Result<(Script, Template), Vec<Finding>>> = kept::Last::new(6);
        let typed = TYPED.get(self, format!("{} {}", self.revision(), output.name), || {
            let typed = self.read_as(output);
            // The sounds that were made from notes lie in the cache, which may be cleared.
            let made = typed.as_ref().ok().map(|(script, _)| {
                let sources = script.audio.iter().filter(|track| track.synth.is_some()).map(|track| self.dir.join(&track.src));
                sources.map(|path| (path.clone(), kept::stamp(&path))).collect()
            });
            (typed, made)
        });
        (*typed).clone()
    }

    fn read_as(&self, output: &Output) -> Result<(Script, Template), Vec<Finding>> {
        let source = Source::new(&output.name);
        let (script_at, template_at) = (Spot::root(&source, "script"), Spot::root(&source, "template"));
        let names = Names::of(&self.script).map_err(|e| vec![script_at.error("invalid-variant", e.to_string(), None)])?;

        // With the ids in place, the other errors of the same items are found too.
        let missing = path::missing_ids(self, &names, None);
        let mut named = self.clone();
        missing.iter().for_each(|item| path::give_id(path::value_mut(&mut named, &item.steps), &names, &item.id));

        let mut choices = Choices { output, names: &names, found: Vec::new() };
        let script = choices.resolve(&named.script, Level::Script, &script_at);
        let left_out = |scene: &&Value| !scene["only"].as_array().is_none_or(|only| output.includes(only.iter().filter_map(Value::as_str)));
        let left_out: Vec<&str> = script["scenes"].as_array().into_iter().flatten().filter(left_out).filter_map(read::id_of).collect();
        choices.found.retain(|f| !f.scene.as_deref().is_some_and(|scene| left_out.contains(&scene)));
        let template = choices.resolve(&named.template, Level::Template, &template_at);
        let mut found = choices.found;
        found.extend(missing.iter().map(|item| item.finding(&output.name)));

        let script: Option<Script> = read::read(&script, &script_at, &mut found);
        let template: Option<Template> = read::read(&template, &template_at, &mut found);
        if let Some(template) = &template {
            format::check_template(template, &template_at, &mut found);
        }
        if let Some(script) = &script {
            format::check_script(script, template.as_ref(), &names, &script_at, &mut found);
        }
        match (script, template) {
            (Some(mut script), Some(mut template)) if found.is_empty() => {
                script.scenes.retain(|s| output.includes(s.only.iter().map(String::as_str)));
                place_files(&mut script, &mut template, (&script_at, &template_at), &mut found);
                if !found.is_empty() {
                    return Err(found);
                }
                for track in &mut script.audio {
                    let Some(score) = &track.synth else { continue };
                    let at = script_at.key("audio").key(&track.id).key("synth");
                    let fix = || Some("check that the project folder can be written to, and that ffmpeg is installed".into());
                    track.src = synth::made(&self.dir, score).map_err(|e| vec![at.error("invalid-value", format!("{e:#}"), fix())])?;
                }
                Ok((script, template))
            }
            _ => Err(found),
        }
    }
}

/// Turns the names of the library into paths, wherever nothing can change them any more. Elements follow when they are built.
fn place_files(script: &mut Script, template: &mut Template, (script_at, template_at): (&Spot, &Spot), found: &mut Vec<Finding>) {
    let mut place = |src: &mut String, at: &dyn Fn() -> Finding| match library::placed(src) {
        Ok(path) => *src = path,
        Err(e) => {
            let Finding { message, .. } = at();
            found.push(Finding { message: format!("{message}{e:#}"), ..at() });
        }
    };
    fn wrong(at: Spot) -> Finding {
        at.error("invalid-value", String::new(), Some("correct the name".into()))
    }
    for track in &mut script.audio {
        let id = track.id.clone();
        place(&mut track.src, &|| wrong(script_at.key("audio").key(&id).key("src")));
    }
    for scene in &mut script.scenes {
        let at = script_at.key("scenes").scene(&scene.id);
        for clip in &mut scene.clips {
            let id = clip.id.clone();
            place(&mut clip.src, &|| wrong(at.key("clips").key(&id).key("src")));
        }
        for (key, file) in scene.voice.iter_mut().flat_map(|voice| [("src", &mut voice.src), ("timings", &mut voice.timings)]) {
            file.iter_mut().for_each(|file| place(file, &|| wrong(at.key("voice").key(key))));
        }
    }
    for (name, font) in &mut template.tokens.fonts {
        let (Font::File(src) | Font::Weight { src, .. }) = font;
        place(src, &|| wrong(template_at.key("tokens").key("fonts").key(name)));
    }
}

/// Whether two values are written alike: the same keys in the same order, and the same numbers.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
        (Value::Object(a), Value::Object(b)) => a.len() == b.len() && a.iter().zip(b).all(|((k, a), (l, b))| k == l && same(a, b)),
        _ => a == b,
    }
}
