//! What a project can be asked to do, as JSON in and out. The command line, MCP and the editor all go through here.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Map, Value};
use skia_safe::{Matrix, Rect};

use crate::brief;
use crate::model::{Again, Blend, Ease, Turn, Tween};
use crate::platform::{self, Platform};
use crate::project::check::{Finding, Severity};
use crate::project::compile::Staggered;
use crate::project::files;
use crate::project::film::{self, Export, Refused, JOST};
use crate::project::format::{Element, Field, Kind, Length, Role, Target, TrackAt, TransitionKind};
use crate::project::grow;
use crate::project::history::{self, Author, Brief, EditError, Entry, Store};
use crate::project::layout::Placed;
use crate::project::notes::{self, By, Desk, Letter, Listener, Note, Reply, Spot, Suggestion, What};
use crate::project::ops::{apply, Op};
use crate::project::pace::{self, Speed};
use crate::project::speech::{self, Program};
use crate::project::standing::{self, laid, Laid};
use crate::project::variant::{self, Output};
use crate::project::{cutting, library, listen, media, review, skills, sound, styles, subtitles, surround, templates, Project};
use crate::stencil;
use crate::system;
use crate::video;
use crate::vision;

const GUIDE: &str = include_str!("project/guide.md");
/// How many changes the history shows unless asked for more.
pub const RECENT: usize = 50;
const STARTER: [(&str, &str); 2] =
    [("script.json", include_str!("project/starter/script.json")), ("template.json", include_str!("project/starter/template.json"))];

/// What git leaves out of a film.
const UNTRACKED: &[u8] = b".agentframes/\nout/\n";

fn open(dir: &Path) -> Result<Project> {
    Ok(history::read(dir)?.0)
}

/// The outputs of this name, or all of them.
fn chosen(p: &Project, name: Option<&str>) -> Result<Vec<Output>> {
    match name.filter(|name| *name != "all") {
        Some(name) => Ok(vec![film::output(p, Some(name))?]),
        None => variant::outputs(&p.script),
    }
}

/// The revision that the film has after a refused change, for the next try.
#[derive(Debug)]
struct Now(String);

impl std::fmt::Display for Now {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "the film is at revision {}", self.0)
    }
}

fn refused_at(store: &Store, e: EditError) -> anyhow::Error {
    let error = anyhow::Error::from(e);
    match store.project() {
        Ok(p) => error.context(Now(p.revision())),
        Err(_) => error,
    }
}

/// An error as an answer that a program can read.
pub fn failure(e: &anyhow::Error) -> Value {
    if let Some(edit) = e.downcast_ref::<EditError>() {
        let mut told = serde_json::to_value(edit).unwrap_or_default();
        told["message"] = json!(edit.to_string());
        if let Some(Now(revision)) = e.downcast_ref::<Now>() {
            told["revision"] = json!(revision);
        }
        return told;
    }
    if let Some(Refused(found)) = e.downcast_ref::<Refused>() {
        return json!({ "error": "invalid_film", "details": found, "message": e.to_string() });
    }
    json!({ "error": "failed", "message": library::shown(&format!("{e:#}")) })
}

/// Makes a small film to start from in an empty or new folder.
pub fn create(dir: &Path) -> Result<Value> {
    create_from(dir, None)
}

/// The same from a template of the person's library.
pub fn create_from(dir: &Path, template: Option<&str>) -> Result<Value> {
    ensure!(is_empty(dir), "{}: the folder is not empty", dir.display());
    begin(dir, template)
}

/// Whether nothing lies in a folder, apart from what git and other tools keep there.
pub fn is_empty(dir: &Path) -> bool {
    let is_hidden = |entry: &std::fs::DirEntry| entry.file_name().to_string_lossy().starts_with('.') || system::is_hidden(entry);
    std::fs::read_dir(dir).map_or(true, |mut entries| entries.all(|entry| entry.is_ok_and(|entry| is_hidden(&entry))))
}

pub fn has_film(dir: &Path) -> bool {
    dir.join("script.json").is_file() && dir.join("template.json").is_file()
}

/// Makes the small film, or one from a template, in a folder that may hold other files, none of which it touches.
pub fn begin(dir: &Path, template: Option<&str>) -> Result<Value> {
    for name in ["script.json", "template.json"] {
        ensure!(!dir.join(name).exists(), "{}: there is a {name} already", dir.display());
    }
    if let Some(name) = template {
        templates::begin(name, dir)?;
        if !dir.join(".gitignore").exists() {
            std::fs::write(dir.join(".gitignore"), UNTRACKED).with_context(|| dir.display().to_string())?;
        }
        return get(dir, None);
    }
    std::fs::create_dir_all(dir.join("assets")).with_context(|| dir.display().to_string())?;
    let license = include_bytes!("../tests/fixtures/fonts/OFL.txt");
    let files = STARTER.iter().map(|(name, text)| (*name, text.as_bytes()));
    for (name, content) in files.chain([("assets/Jost.ttf", JOST), ("assets/Jost-OFL.txt", license), (".gitignore", UNTRACKED)]) {
        let file = dir.join(name);
        if !file.exists() {
            std::fs::write(&file, content).with_context(|| file.display().to_string())?;
        }
    }
    get(dir, None)
}

/// The value at a path, or an outline of the film.
pub fn get(dir: &Path, path: Option<&str>) -> Result<Value> {
    let p = open(dir)?;
    match path.filter(|path| !path.is_empty()) {
        Some(path) => Ok(json!({ "revision": p.revision(), "path": path, "value": p.value(path)? })),
        None => outline(&p),
    }
}

/// Several values of one revision.
pub fn values(dir: &Path, paths: &[String]) -> Result<Value> {
    let p = open(dir)?;
    let values = paths.iter().map(|path| Ok((path.clone(), p.value(path)?))).collect::<Result<Map<_, _>>>()?;
    Ok(json!({ "revision": p.revision(), "values": values }))
}

/// All of the film that the editor shows, of one revision.
pub fn film(dir: &Path) -> Result<Value> {
    let p = open(dir)?;
    let mut told = outline(&p)?;
    (told["template"], told["script"]) = (p.template, p.script);
    Ok(told)
}

fn outline(p: &Project) -> Result<Value> {
    let outputs = variant::outputs(&p.script)?;
    let mut films = Vec::new();
    let mut scenes: Vec<Map<String, Value>> = Vec::new();
    for scene in p.script["scenes"].as_array().into_iter().flatten() {
        let keep = ["id", "layout", "length", "only", "note", "chapter", "fields"];
        scenes.push(keep.iter().filter_map(|key| Some((key.to_string(), scene.get(*key)?.clone()))).collect());
    }
    for output in &outputs {
        let (compiled, _) = film::compiled(p, output);
        let mut told = json!({ "name": output.name, "language": output.language, "cut": output.cut, "format": output.format });
        if let Some(compiled) = compiled {
            let film = &compiled.film;
            let frames: usize = film.scenes.iter().map(|scene| scene.frames).sum();
            (told["w"], told["h"], told["seconds"]) = (json!(film.width), json!(film.height), json!(rounded(frames as f64 / film.fps)));
            if media::has_light(&p.dir, &compiled) {
                told["hdr"] = json!(true);
            }
            for time in &compiled.scenes {
                let Some(scene) = scenes.iter_mut().find(|scene| scene["id"] == time.id) else { continue };
                let times = scene.entry("times").or_insert_with(|| json!({}));
                times[&output.name] =
                    json!({ "start": rounded(time.first as f64 / film.fps), "seconds": rounded(time.frames as f64 / film.fps) });
            }
        }
        films.push(told);
    }
    let mut layouts = Map::new();
    for (name, layout) in p.template["layouts"].as_object().into_iter().flatten() {
        let mut ids = Vec::new();
        element_ids(&layout["elements"], &mut ids);
        let mut fields = Vec::new();
        shown_fields(&layout["elements"], &mut fields);
        layouts.insert(name.clone(), json!({ "formats": layout["formats"], "elements": ids, "fields": fields }));
    }
    let found = review::check(p, &outputs);
    let mut told = json!({ "revision": p.revision(), "dir": p.dir, "fps": p.script["fps"], "outputs": films, "scenes": scenes });
    if p.script["brief"].is_string() {
        told["brief"] = p.script["brief"].clone();
    }
    told["layouts"] = Value::Object(layouts);
    told["tokens"] = p.template["tokens"].clone();
    (told["errors"], told["warnings"]) = counts(&found);
    Ok(told)
}

fn element_ids(elements: &Value, ids: &mut Vec<String>) {
    for element in elements.as_array().into_iter().flatten() {
        ids.extend(element["id"].as_str().map(String::from));
        element_ids(&element["children"], ids);
    }
}

/// The fields that a scene can give this layout.
fn shown_fields(value: &Value, fields: &mut Vec<String>) {
    match value {
        Value::Array(items) => items.iter().for_each(|item| shown_fields(item, fields)),
        Value::Object(map) => {
            for (key, inside) in map {
                match inside.as_str().filter(|_| key == "field") {
                    Some(name) if name != "caption" && !fields.iter().any(|known| known == name) => fields.push(name.into()),
                    Some(_) => {}
                    // What a repeat over rows reads belongs to the rows.
                    None if key == "item" && map.get("items").is_some_and(|items| items["field"].is_string()) => {}
                    None => shown_fields(inside, fields),
                }
            }
        }
        _ => {}
    }
}

fn rounded(seconds: f64) -> f64 {
    (seconds * 1000.0).round() / 1000.0
}

fn counts(found: &[Finding]) -> (Value, Value) {
    let errors = found.iter().filter(|finding| finding.severity == Severity::Error).count();
    (json!(errors), json!(found.len() - errors))
}

/// Applies operations made for the revision `base`, and tells what is wrong with the film afterwards.
pub fn edit(dir: &Path, base: &str, ops: Value, author: Author) -> Result<Value> {
    let ops: Vec<Op> =
        serde_json::from_value(ops).context("the operations must be a list such as [{\"op\": \"set\", \"path\": ..., \"value\": ...}]")?;
    let store = Store::open(dir)?;
    let before = open(dir).map(|p| anchors(&p)).unwrap_or_default();
    let entry = store.edit(base, author, ops).map_err(|e| refused_at(&store, e))?;
    let mut told = after(&store, &entry)?;
    let moved = slipped(&before, &anchors(&left_by(dir, &entry)));
    if !moved.is_empty() {
        told["slipped"] = json!(moved);
    }
    Ok(told)
}

/// In which scene each thing with a time of the film starts, and when.
fn anchors(p: &Project) -> BTreeMap<String, (f64, String, f64)> {
    let mut found = BTreeMap::new();
    let Ok(output) = film::output(p, None) else { return found };
    let (Some(compiled), _) = film::compiled(p, &output) else { return found };
    let scene_at = |at: f64| {
        let time = compiled.scenes.iter().rev().find(|time| time.first as f64 / compiled.film.fps <= at + 1e-6)?;
        Some((time.id.clone(), at - time.first as f64 / compiled.film.fps))
    };
    let mut add = |path: String, at: &Value| {
        let Some(at) = at.as_f64().filter(|at| *at > 0.0) else { return };
        if let Some((scene, offset)) = scene_at(at) {
            found.insert(path, (at, scene, offset));
        }
    };
    let items = |key: &str| p.script[key].as_array().into_iter().flatten();
    items("elements").for_each(|item| add(format!("script/elements/{}", item["id"].as_str().unwrap_or_default()), &item["from"]));
    let effects = items("audio").filter(|track| track["role"] == "effect");
    effects.for_each(|item| add(format!("script/audio/{}", item["id"].as_str().unwrap_or_default()), &item["at"]));
    found
}

/// What stays at its second of the film although the scene below has moved: after a change of lengths it shows at another moment.
fn slipped(before: &BTreeMap<String, (f64, String, f64)>, now: &BTreeMap<String, (f64, String, f64)>) -> Vec<Value> {
    let mut moved = Vec::new();
    for (path, (at, scene, offset)) in now {
        let Some((old_at, old_scene, old_offset)) = before.get(path) else { continue };
        if (at - old_at).abs() > 1e-6 || scene == old_scene && (offset - old_offset).abs() < 0.02 {
            continue;
        }
        let was = format!("{} s into \"{old_scene}\"", rounded(*old_offset));
        let is = format!("{} s into \"{scene}\"", rounded(*offset));
        moved.push(json!({ "path": path, "at": at, "was": was, "is": is, "keep": rounded(at + old_offset - offset),
            "message": format!("{path} starts at {} s of the film as before, but that was {was} and is now {is}", rounded(*at)) }));
    }
    moved
}

pub fn undo(dir: &Path, seq: u64, author: Author) -> Result<Value> {
    let store = Store::open(dir)?;
    let entry = store.undo(seq, author).map_err(|e| refused_at(&store, e))?;
    after(&store, &entry)
}

/// The film as a change left it, without reading it again.
fn left_by(dir: &Path, entry: &Entry) -> Project {
    Project { dir: dir.into(), script: entry.script.clone(), template: entry.template.clone() }
}

fn after(store: &Store, entry: &Entry) -> Result<Value> {
    let mut told = json!({ "revision": entry.revision, "seq": entry.seq, "ops": entry.ops });
    if let Some(notice) = &entry.notice {
        told["notice"] = json!(notice);
    }
    // The film is written already; a note that lost its element is no reason to call the change failed.
    let p = left_by(store.dir(), entry);
    if let Err(e) = notes::follow(&p.dir, &p, &entry.ops) {
        told["notice"] = json!(format!("the notes do not follow the new names: {e:#}"));
    }
    // The change is written; a film that cannot be checked is told, not taken for a failed edit.
    // The editor asks for the whole check by itself and goes on meanwhile; an agent reads this answer.
    let check = if entry.author == Author::Editor { review::check_quickly } else { review::check };
    match variant::outputs(&p.script).map(|outputs| check(&p, &outputs)) {
        Ok(found) => told["findings"] = json!(found),
        Err(e) => told["notice"] = json!(format!("the film cannot be checked: {e:#}")),
    }
    Ok(told)
}

pub fn check(dir: &Path, output: Option<&str>) -> Result<Value> {
    let p = open(dir)?;
    let found = review::check(&p, &chosen(&p, output)?);
    let (errors, warnings) = counts(&found);
    Ok(json!({ "revision": p.revision(), "errors": errors, "warnings": warnings, "findings": found }))
}

/// Writes one picture per time and returns the files.
pub fn frames(dir: &Path, output: Option<&str>, times: &[f64], into: &Path) -> Result<Value> {
    let p = open(dir)?;
    let output = film::output(&p, output)?;
    library::spare(into)?;
    std::fs::create_dir_all(into).with_context(|| into.display().to_string())?;
    let mut files = Vec::new();
    for time in times {
        let file = into.join(format!("{}-{time}.png", output.name));
        film::frame(&p, &output, *time, &file)?;
        files.push(json!({ "time": time, "file": file }));
    }
    Ok(json!({ "revision": p.revision(), "output": output.name, "frames": files }))
}

/// One picture with the scenes of an output, or with chosen times, of one output or of all.
pub fn sheet(dir: &Path, output: Option<&str>, times: Option<&[f64]>, png: &Path) -> Result<Value> {
    let p = open(dir)?;
    let outputs = if output == Some("all") { variant::outputs(&p.script)? } else { vec![film::output(&p, output)?] };
    library::spare(png)?;
    film::sheet(&p, &outputs, times, png)?;
    let names: Vec<&str> = outputs.iter().map(|output| output.name.as_str()).collect();
    Ok(json!({ "revision": p.revision(), "output": names.join(", "), "file": png }))
}

/// Which moments somebody wants to see: one, these, or a stretch with a step.
#[derive(Default, Clone)]
pub struct Moments {
    pub at: Option<f64>,
    pub times: Vec<f64>,
    pub from: Option<f64>,
    pub to: Option<f64>,
    /// Seconds from one to the next. Without it there are `SPREAD` of them.
    pub every: Option<f64>,
}

/// How many moments of a stretch are shown unless a step is given.
const SPREAD: usize = 12;

impl Moments {
    pub fn are_several(&self) -> bool {
        !self.times.is_empty() || self.from.is_some() || self.to.is_some() || self.every.is_some()
    }

    /// The times on the frames of something that lasts this long; none if nothing was asked for.
    pub fn times(&self, seconds: f64, fps: f64) -> Result<Option<Vec<f64>>> {
        if !self.times.is_empty() {
            return Ok(Some(self.at.into_iter().chain(self.times.iter().copied()).collect()));
        }
        if !self.are_several() {
            return Ok(self.at.map(|at| vec![at]));
        }
        let fps = if fps > 0.0 { fps } else { 30.0 };
        let (from, to) = (self.from.unwrap_or(0.0), self.to.unwrap_or(seconds).min(seconds));
        ensure!(
            from >= 0.0 && from < seconds && to >= from,
            "`from` and `to` have to lie in the {seconds:.2} s that there are, `from` first"
        );
        let frame = |time: f64| (time * fps).round() as u64;
        let (first, last) = (frame(from), frame(to).min(frame(seconds).saturating_sub(1)).max(frame(from)));
        let step = match self.every {
            Some(every) => {
                ensure!(every > 0.0, "`every` is a number of seconds above 0");
                (every * fps).max(1.0)
            }
            None => ((last - first) as f64 / (SPREAD - 1) as f64).max(1.0),
        };
        let count = ((last - first) as f64 / step + 1e-3) as usize + 1;
        ensure!(
            count <= film::MOMENTS,
            "that would be {count} moments, and one picture shows {}; take a longer `every` or a shorter stretch",
            film::MOMENTS
        );
        let all: Vec<u64> = (0..count).map(|i| first + (i as f64 * step).round() as u64).collect();
        Ok(Some(all.into_iter().map(|n| n.min(last) as f64 / fps).collect()))
    }
}

/// The picture at a time as a JPEG, with its longer side at most this long, for a reader that takes no files; or several moments in
/// one, or the middle of every scene if none is asked for. Of an `area` (x, y, w, h in shares) only that is shown.
pub fn picture(dir: &Path, output: Option<&str>, moments: &Moments, longest: usize, area: Option<[f64; 4]>) -> Result<Vec<u8>> {
    let p = open(dir)?;
    let output = film::output(&p, output)?;
    let (seconds, fps) = lasts(&p, &output)?;
    match moments.times(seconds, fps)?.as_deref() {
        Some([time]) => film::picture(&p, &output, *time, longest, area),
        times => film::film_moments(&p, &output, times, area),
    }
}

/// How far a render is, in frames of all its outputs.
pub struct Progress<'a> {
    pub output: &'a str,
    pub done: usize,
    pub total: usize,
}

/// Renders one output or all of them. Nothing is written if one of them has an error.
pub fn render(dir: &Path, output: Option<&str>, into: Option<&Path>, how: &Export, told: &(dyn Fn(Progress) + Sync)) -> Result<Value> {
    let mut p = open(dir)?;
    let revision = p.revision();
    let own = film::output(&p, None).and_then(|output| Ok(p.typed(&output).map_err(Refused)?.0.fps))?;
    let other_fps = how.fps.filter(|fps| (fps - own).abs() > 1e-6);
    if let Some(fps) = other_fps {
        ensure!((1.0..=240.0).contains(&fps), "{fps} frames per second are not from 1 to 240");
        p.script["fps"] = json!(fps);
    }
    let outputs = chosen(&p, output)?;
    let found = review::check(&p, &outputs);
    if review::has_errors(&found) {
        bail!(Refused(found));
    }
    let into: PathBuf = into.map_or_else(|| p.dir.join("out"), Path::to_path_buf);
    library::spare(&into)?;
    let files = outputs.iter().map(|output| target(&p, &into, output, how, outputs.len() > 1, other_fps)).collect::<Result<Vec<_>>>()?;
    // Before the work: at its end the old film could not give way to the new one.
    let all: Vec<PathBuf> = files.iter().cloned().chain(files.iter().filter(|_| how.surround).map(|file| surround::beside(file))).collect();
    if let Some(held) = all.iter().find(|file| file.is_file() && !system::can_replace(file)) {
        bail!("another program has {} open; close it there first, or choose another name", held.display());
    }
    let mut films = Vec::new();
    let mut later: Vec<Finding> = Vec::new();
    let frames =
        |output: &Output| film::compiled(&p, output).0.map_or(0, |c| c.film.scenes.iter().map(|scene| scene.frames).sum::<usize>());
    let total = outputs.iter().map(frames).sum();
    let done = AtomicUsize::new(0);
    for (i, output) in outputs.iter().enumerate() {
        let tell = |more: usize| told(Progress { output: &output.name, done: done.fetch_add(more, Ordering::Relaxed) + more, total });
        tell(0);
        let file = files[i].clone();
        let film::Exported { report, found, surround } = film::exported(&p, output, &file, how, &tell)?;
        let cached = report.scenes.iter().filter(|scene| scene.cached).count();
        let took = rounded(report.seconds);
        let mut film = json!({ "output": output.name, "file": file, "frames": report.frames, "took": took, "scenes": report.scenes.len(), "cached": cached });
        surround.into_iter().for_each(|file| film["surround"] = json!(file));
        for (kind, text) in beside(&p, output) {
            let file = file.with_file_name(format!("{}.{kind}", file.file_stem().unwrap_or_default().to_string_lossy()));
            std::fs::write(&file, text).with_context(|| file.display().to_string())?;
            film[if kind == "srt" { "subtitles" } else { "chapters" }] = json!(file);
        }
        films.push(film);
        later.extend(found.into_iter().filter(|finding| !later.contains(finding)).collect::<Vec<_>>());
    }
    Ok(json!({ "revision": revision, "fps": other_fps.unwrap_or(own), "films": films, "findings": later }))
}

/// The file for one output. It must not be one that the film is made of.
fn target(p: &Project, into: &Path, output: &Output, how: &Export, is_one_of_many: bool, fps: Option<f64>) -> Result<PathBuf> {
    let name = match how.name.as_deref().map(|name| name.trim().trim_end_matches(".mp4").trim()) {
        Some(name) => {
            let is_plain = !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', '\0']) && name.len() <= 200;
            ensure!(is_plain && system::is_file_name(&format!("{name}.mp4")), "\"{name}\" cannot be the name of a file");
            if is_one_of_many {
                format!("{name}-{}", output.name)
            } else {
                name.to_string()
            }
        }
        None => fps.map_or_else(|| output.name.clone(), |fps| format!("{}-{fps}fps", output.name)),
    };
    let name = if how.is_hdr() { name + "-hdr" } else { name };
    let file = into.join(format!("{name}.mp4"));
    let own: Vec<PathBuf> = [Some(file.clone()), how.surround.then(|| surround::beside(&file))]
        .into_iter()
        .flatten()
        .filter_map(|file| system::full(&file).ok())
        .collect();
    // Any text can stand there, and Windows looks for some of them in the network.
    let is_near = |src: &str| !cfg!(windows) || src.to_lowercase().ends_with(".mp4");
    let is_same =
        |src: &str| is_near(src) && library::path(&p.dir, src).is_ok_and(|src| system::full(&src).is_ok_and(|src| own.contains(&src)));
    let mut sources = Vec::new();
    texts(&p.script, &mut sources);
    texts(&p.template, &mut sources);
    if let Some(src) = sources.into_iter().find(|src| is_same(src)) {
        bail!("{} is \"{src}\", which the film uses; choose another name", file.display());
    }
    Ok(file)
}

fn texts<'a>(value: &'a Value, into: &mut Vec<&'a str>) {
    match value {
        Value::String(text) => into.push(text),
        Value::Array(items) => items.iter().for_each(|item| texts(item, into)),
        Value::Object(map) => map.values().for_each(|item| texts(item, into)),
        _ => {}
    }
}

/// The folders in a folder of this computer, to choose where a film goes. A path without a start begins at the film's folder.
pub fn folders(dir: &Path, path: Option<&str>) -> Result<Value> {
    let folder = place(dir, path.unwrap_or("out"));
    // The one that is asked for may not be made yet.
    let folder = system::full(folder.ancestors().find(|folder| folder.is_dir()).context("there is no such folder")?)?;
    let mut names: Vec<String> = std::fs::read_dir(&folder)
        .with_context(|| folder.display().to_string())?
        .flatten()
        .filter(|entry| entry.path().is_dir() && !system::is_hidden(entry))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    let films: Vec<String> = std::fs::read_dir(&folder)?
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| (name.ends_with(".mp4") || cfg!(windows) && name.to_lowercase().ends_with(".mp4")) && !name.starts_with('.'))
        .collect();
    let home = system::home();
    let mut told = json!({ "path": folder, "parent": folder.parent(), "home": home, "folders": names, "films": films });
    let drives = system::drives();
    if !drives.is_empty() {
        told["drives"] = json!(drives);
    }
    Ok(told)
}

/// A folder as a person writes it: `~` is home, and a path without a start begins at the film's folder.
pub fn place(dir: &Path, path: &str) -> PathBuf {
    let path = path.trim();
    let home = system::home();
    match (path.strip_prefix('~'), home) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with(std::path::is_separator) => {
            home.join(rest.trim_start_matches(std::path::is_separator))
        }
        _ => dir.join(system::given(path)),
    }
}

/// The texts that go beside a film, with the end of their file names.
fn beside(p: &Project, output: &Output) -> Vec<(&'static str, String)> {
    let (Some(compiled), Ok((script, _))) = (film::compiled(p, output).0, p.typed(output)) else { return Vec::new() };
    let chapters = subtitles::chapter_list(&subtitles::chapters(&script, &compiled));
    [("srt", subtitles::srt(&script, &compiled)), ("chapters.txt", chapters)]
        .into_iter()
        .filter_map(|(kind, text)| Some((kind, text?)))
        .collect()
}

/// Seconds of a part that is rendered to be looked at. A longer one is what `render` is for.
const LONGEST_PART: f64 = 20.0;

/// Renders a short part of the film into the cache and tells which seconds it covers.
pub fn part(dir: &Path, output: Option<&str>, from: f64, to: f64) -> Result<Value> {
    ensure!(from >= 0.0 && to > from, "a part needs `from` and a later `to`");
    let p = open(dir)?;
    let output = film::output(&p, output)?;
    let to = to.min(from + LONGEST_PART);
    let name = format!("{}-part.mp4", output.name);
    let file = p.dir.join(".agentframes/cache/preview").join(&name);
    let (from, to) = film::part(&p, &output, (from, to), &file)?;
    Ok(json!({ "revision": p.revision(), "output": output.name, "file": file, "name": name, "from": rounded(from), "to": rounded(to) }))
}

/// Adds a language with its outputs. What differs by language starts as a copy of `from`, to be translated.
pub fn add_language(dir: &Path, name: &str, from: Option<&str>, author: Author) -> Result<Value> {
    grown(dir, author, |p| grow::language(p, name, from))
}

/// Adds a format with its outputs and a first arrangement of everything, to be corrected.
pub fn add_format(
    dir: &Path,
    name: &str,
    size: Option<(usize, usize)>,
    from: Option<&str>,
    platforms: &[String],
    author: Author,
) -> Result<Value> {
    let known = || platform::PLATFORMS.iter().map(|about| about.key).collect::<Vec<_>>().join(", ");
    let named = |key: &String| Platform::named(key).with_context(|| format!("there is no platform \"{key}\"; there are: {}", known()));
    let platforms = platforms.iter().map(named).collect::<Result<Vec<_>>>()?;
    let size = size.or((!platforms.is_empty()).then_some(platform::SIZE)).context("the format needs a size such as 1080x1920")?;
    grown(dir, author, |p| grow::format(p, name, size, from, &platforms))
}

/// The apps for which a film can be checked, and what each lays over the picture.
pub fn platforms() -> Value {
    platform::told()
}

fn grown(dir: &Path, author: Author, ops: impl Fn(&Project) -> Result<Vec<Op>>) -> Result<Value> {
    let store = Store::open(dir)?;
    let p = store.project()?;
    let entry = store.edit(&p.revision(), author, ops(&p)?).map_err(|e| refused_at(&store, e))?;
    after(&store, &entry)
}

/// One change with what it replaced: `inverse` holds the operations that lead back.
pub fn change(dir: &Path, seq: u64) -> Result<Value> {
    let Entry { revision, parent, author, at, ops, inverse, touched, undoes, .. } = Store::open(dir)?.entry(seq)?;
    Ok(json!({ "seq": seq, "revision": revision, "parent": parent, "author": author, "at": at, "ops": ops, "inverse": inverse,
        "touched": touched, "undoes": undoes }))
}

/// The changes after a revision, or the last `count`, oldest first.
pub fn history(dir: &Path, since: Option<&str>, count: usize) -> Result<Value> {
    let store = Store::open(dir)?;
    let entries = match since {
        Some(revision) => store.since(revision)?.into_iter().map(Brief::from).collect(),
        None => store.briefs(count.min(1000))?,
    };
    let told = |entry: &Brief| {
        let Brief { seq, revision, author, at, ops, touched, undoes } = entry;
        json!({ "seq": seq, "revision": revision, "author": author, "at": at, "ops": ops, "touched": touched, "undoes": undoes })
    };
    Ok(json!({ "revision": history::read(dir)?.1, "changes": entries.iter().map(told).collect::<Vec<_>>() }))
}

// ---------- What a film can use

/// How to write a film. The names of what there is come from the program itself, so that none is missing.
pub fn guide() -> String {
    let listed = |all: &Value| {
        let names: Vec<String> =
            all.as_array().into_iter().flatten().filter_map(|one| Some(format!("`{}`", one["name"].as_str()?))).collect();
        names.join(" ")
    };
    let mut sections: Vec<(String, Vec<Value>)> = Vec::new();
    for effect in crate::effects::told().as_array().into_iter().flatten() {
        let section = effect["section"].as_str().unwrap_or_default();
        match sections.iter_mut().find(|(known, _)| known == section) {
            Some((_, all)) => all.push(effect.clone()),
            None => sections.push((section.into(), vec![effect.clone()])),
        }
    }
    let effects: Vec<String> = sections.into_iter().map(|(section, all)| format!("- {section}: {}", listed(&json!(all)))).collect();
    let eases: Vec<String> = crate::ease::told().as_array().into_iter().flatten().map(|family| listed(&family["eases"])).collect();
    let sounds: Vec<String> = crate::project::synth::SOUNDS.iter().map(|sound| format!("| `{}` | {} |", sound.name, sound.about)).collect();
    GUIDE
        .replace("{effects}", &effects.join("\n"))
        .replace("{transitions}", &listed(&crate::passage::told()))
        .replace("{eases}", &eases.join(", "))
        .replace("{masks}", &listed(&crate::stencil::told()))
        .replace("{sounds}", &sounds.join("\n"))
        .replace("{blends}", &listed(&json!(Blend::ALL.map(|blend| json!({ "name": blend })))))
}

/// The titles of the parts of the guide.
pub fn topics() -> Vec<String> {
    brief::topics(&guide())
}

/// These parts of the guide.
pub fn guide_to(topics: &[&str]) -> Result<String> {
    brief::guide_to(&guide(), topics)
}

/// Every effect, transition, mask, ease and way to blend, or those whose names contain a word: what each does and takes.
pub fn effects(word: Option<&str>) -> Value {
    let (word, mut told) = (word.unwrap_or_default().to_lowercase(), Map::new());
    let has = |value: &Value| {
        ["name", "section", "about"].iter().any(|key| value[*key].as_str().is_some_and(|text| text.to_lowercase().contains(&word)))
    };
    let kept = |all: Value| Value::Array(all.as_array().into_iter().flatten().filter(|value| has(value)).cloned().collect());
    told.insert("effects".into(), kept(crate::effects::told()));
    told.insert("transitions".into(), kept(transitions()));
    told.insert("masks".into(), kept(crate::stencil::told()));
    let mut eases = crate::ease::told();
    for family in eases.as_array_mut().into_iter().flatten() {
        if !family["family"].as_str().is_some_and(|name| name.to_lowercase().contains(&word)) {
            family["eases"] = kept(family["eases"].take());
        }
    }
    eases.as_array_mut().into_iter().for_each(|all| all.retain(|family| family["eases"].as_array().is_some_and(|eases| !eases.is_empty())));
    told.insert("eases".into(), eases);
    told.insert("blends".into(), kept(json!(Blend::ALL.map(|blend| json!({ "name": blend })))));
    Value::Object(told)
}

/// Those that move and fade layers, and those of the table.
fn transitions() -> Value {
    let ways =
        json!({ "name": "direction", "takes": "choice", "words": ["left", "right", "up", "down"], "unit": "", "about": "where it goes" });
    let way = |usual: &str| {
        let mut way = ways.clone();
        way["usual"] = json!(usual);
        json!([way])
    };
    let own = |kind: TransitionKind| json!(crate::effects::told_params(kind.params()));
    let plain = [
        ("cut", "Nothing: the next one is there at once.", 0.0, json!([])),
        ("crossfade", "The next one fades in over this one.", 0.5, json!([])),
        ("slide", "Both move, one pushes the other away.", 0.5, way("left")),
        ("wipe", "An edge uncovers the next one.", 0.5, way("right")),
        ("morph", "What is in both scenes travels to its new place, the rest fades. Between scenes only.", 0.5, json!([])),
        ("punch-in", "A hard cut to a closer view, which stays until the next cut.", 0.12, own(TransitionKind::PunchIn)),
        (
            "match",
            "A cut on which a face, or the thing in two boxes, stays in its place and size; then the new picture goes to its own framing.",
            0.8,
            json!([]),
        ),
        ("j-cut", "The picture cuts, and the new sound was heard before.", 0.6, json!([])),
        ("l-cut", "The picture cuts, and the old sound goes on.", 0.6, json!([])),
        (
            "cutout",
            "The person in the next picture jumps in first, cut out and with a line around, then the rest of it comes.",
            0.9,
            own(TransitionKind::Cutout),
        ),
    ];
    let mut all: Vec<Value> = plain
        .into_iter()
        .map(|(name, about, length, params)| json!({ "name": name, "about": about, "length": length, "params": params }))
        .collect();
    all.extend(crate::passage::told().as_array().into_iter().flatten().cloned());
    json!(all)
}

/// The curve of an ease from its start to its end, at equal distances in time.
pub fn curve(name: &str) -> Result<Value> {
    const POINTS: usize = 120;
    let ease = Ease::try_from(name.to_string()).map_err(|e| anyhow::anyhow!(e))?;
    // On a way of 1000 pixels a finer step than this cannot be seen.
    let points = (0..=POINTS).map(|i| (f64::from(ease.apply(i as f32 / POINTS as f32)) * 1e5).round() / 1e5);
    Ok(json!({ "name": String::from(ease), "curve": points.collect::<Vec<_>>() }))
}

// ---------- Notes to an agent

/// How often somebody who waits looks for a letter.
const LOOK: Duration = Duration::from_millis(200);
/// Stands for an agent that runs already, among the names of programs.
pub const OPEN: &str = "open";

/// The notes that are written down, with those whose scene is gone marked, and nothing else that follows from the film.
pub fn plain_notes(dir: &Path) -> Result<Value> {
    let p = open(dir)?;
    let mut told = json!(Desk::open(&p.dir)?.notes()?);
    for note in told.as_array_mut().into_iter().flatten() {
        if is_gone(&p, note["scene"].as_str()) {
            note["gone"] = json!(true);
        }
    }
    Ok(told)
}

fn is_gone(p: &Project, scene: Option<&str>) -> bool {
    scene.is_some_and(|scene| p.value(&format!("script/scenes/{scene}")).is_err())
}

/// All notes as an agent needs them, with a letter that waits, which stays where it is.
pub fn notes(dir: &Path) -> Result<Value> {
    let p = open(dir)?;
    let (all, letter, past) = {
        let desk = Desk::open(&p.dir)?;
        (desk.notes()?, desk.letter(), desk.past())
    };
    let since = letter.as_ref().map_or(past.revision, |letter| letter.since.clone());
    told_notes(&p, all.iter(), letter.and_then(|letter| letter.message), since.as_deref())
}

fn told_notes<'a>(p: &Project, notes: impl Iterator<Item = &'a Note>, message: Option<String>, since: Option<&str>) -> Result<Value> {
    let mut films = BTreeMap::new();
    let mut told = Vec::new();
    for note in notes {
        let spot = &note.spot;
        let output = film::output(p, spot.output.as_deref()).or_else(|_| film::output(p, None));
        let start = match (&output, &spot.scene) {
            (Ok(output), Some(scene)) => {
                let starts = films.entry(output.name.clone()).or_insert_with(|| starts(p, output));
                starts.get(scene).copied()
            }
            _ => spot.scene.is_none().then_some(0.0),
        };
        let mut own = json!(note);
        let time = start.zip(spot.from.or(spot.scene.is_some().then_some(0.0))).map(|(start, from)| rounded(start + from));
        let until = start.zip(spot.to).map(|(start, to)| rounded(start + to));
        own["where"] = json!(place_of(spot, time.filter(|_| spot.from.is_some()), until));
        own["paths"] = json!(paths_of(p, spot));
        // The start of a scene often shows nothing yet, so without a time of its own it is not offered as a moment to look at.
        if let Some(time) = time.filter(|_| spot.from.is_some()) {
            own["time"] = json!(time);
        }
        if is_gone(p, spot.scene.as_deref()) {
            own["gone"] = json!(true);
        }
        told.push(own);
    }
    let changes = since.and_then(|since| changed_by_hand(&p.dir, since));
    Ok(json!({ "revision": p.revision(), "dir": p.dir, "brief": p.script["brief"], "message": message, "notes": told, "changes": changes,
        "suggestions": told_suggestions(p, &Desk::open(&p.dir)?.suggestions()?), "skills": skills::ready(p) }))
}

/// When each scene of an output begins.
fn starts(p: &Project, output: &Output) -> BTreeMap<String, f64> {
    let (Some(compiled), _) = film::compiled(p, output) else { return BTreeMap::new() };
    compiled.scenes.iter().map(|time| (time.id.clone(), time.first as f64 / compiled.film.fps)).collect()
}

fn place_of(spot: &Spot, time: Option<f64>, until: Option<f64>) -> String {
    let mut words = Vec::new();
    let scene = spot.scene.as_ref().map(|scene| format!("scene \"{scene}\""));
    let item = spot.item.as_ref().map(|item| {
        let kind = match item.kind {
            What::Element => "element",
            What::Clip => "clip",
            What::Voice => "voice",
            What::Audio => "sound",
        };
        item.id.as_ref().map_or_else(|| kind.to_string(), |id| format!("{kind} \"{id}\""))
    });
    words.push(match (item, scene) {
        (Some(item), Some(scene)) => format!("{item} in {scene}"),
        (Some(one), None) | (None, Some(one)) => one,
        (None, None) => "the whole film".into(),
    });
    match (time, until) {
        (Some(from), Some(to)) if to > from => words.push(format!("{from} to {to} s of the film")),
        (Some(at), _) => words.push(format!("at {at} s of the film")),
        _ => {}
    }
    if let Some((x, y)) = spot.point {
        words.push(format!("at {:.0}% of the width and {:.0}% of the height", x * 100.0, y * 100.0));
    }
    words.extend(spot.output.as_ref().filter(|_| spot.from.is_some()).map(|output| format!("output {output}")));
    words.join(", ")
}

/// Where in the film the thing is written that a note is about.
fn paths_of(p: &Project, spot: &Spot) -> Vec<String> {
    let scene = spot.scene.as_ref().map(|scene| format!("script/scenes/{scene}"));
    let Some(item) = &spot.item else { return scene.into_iter().filter(|path| p.value(path).is_ok()).collect() };
    let id = item.id.as_deref().unwrap_or_default();
    let mut paths = Vec::new();
    match (item.kind, scene) {
        (What::Clip, Some(scene)) => paths.push(format!("{scene}/clips/{id}")),
        (What::Voice, Some(scene)) => paths.push(format!("{scene}/voice")),
        (What::Audio, _) => paths.push(format!("script/audio/{id}")),
        (What::Element, Some(scene)) => {
            let own = notes::last_name(id);
            paths.push(format!("{scene}/elements/{own}"));
            let layout = p.value(&format!("{scene}/layout")).ok();
            for name in layout.iter().flat_map(|layout| match layout {
                Value::Object(choices) => choices.values().filter_map(Value::as_str).collect(),
                layout => layout.as_str().into_iter().collect::<Vec<_>>(),
            }) {
                paths.push(format!("template/layouts/{name}/elements/{own}"));
            }
            paths.retain(|path| p.value(path).is_ok());
            if paths.iter().any(|path| path.starts_with("template/")) {
                // Written or not, this is where a change for this scene alone belongs.
                paths.push(format!("{scene}/overrides/{id}"));
            }
            return paths;
        }
        (What::Element, None) => paths.push(format!("script/elements/{}", notes::last_name(id))),
        _ => {}
    }
    paths.retain(|path| p.value(path).is_ok());
    paths
}

/// What the person changed in the editor after a revision, each place once; `None` if the history does not reach back to it.
fn changed_by_hand(dir: &Path, since: &str) -> Option<Vec<String>> {
    let entries = Store::open(dir).and_then(|store| store.since(since)).ok()?;
    let mut paths: Vec<String> = Vec::new();
    for path in entries.iter().filter(|entry| entry.author == Author::Editor).flat_map(|entry| &entry.touched) {
        let path = path.split("//").next().unwrap_or(path);
        if !paths.iter().any(|known| known == path) {
            paths.push(path.into());
        }
    }
    Some(paths)
}

/// What the person changed since they last sent something, `None` before the first time.
pub fn changes_since(dir: &Path) -> Result<Option<Vec<String>>> {
    let dir = &open(dir)?.dir;
    let past = Desk::open(dir)?.past();
    Ok(past.revision.and_then(|since| changed_by_hand(dir, &since)))
}

fn wording(text: &str) -> Result<&str> {
    Some(text.trim()).filter(|text| !text.is_empty()).context("the text is empty")
}

/// `what` has the `text` and, if it is about something, `scene`, `item`, `output`, `from`, `to` and `point`.
pub fn add_note(dir: &Path, mut what: Value, by: By) -> Result<Value> {
    let p = open(dir)?;
    let text = what.as_object_mut().and_then(|what| what.remove("text")).context("a note is an object with a `text`")?;
    let text = wording(text.as_str().context("`text` must be a text")?)?.to_string();
    let spot: Spot = serde_json::from_value(what).context("the place of the note")?;
    notes::check_spot(&spot)?;
    if let Some(scene) = &spot.scene {
        p.value(&format!("script/scenes/{scene}"))?;
    }
    if spot.output.is_some() {
        film::output(&p, spot.output.as_deref())?;
    }
    Ok(json!(Desk::open(&p.dir)?.add(&text, spot, by, p.revision())?))
}

/// Corrects a note that no agent has yet.
pub fn change_note(dir: &Path, id: &str, text: &str) -> Result<Value> {
    let text = wording(text)?;
    Desk::open(&open(dir)?.dir)?.change(|notes| {
        let note = notes::by_id(notes, id)?;
        ensure!(note.state == notes::State::Open, "an agent has the note \"{id}\" already; reply to it instead");
        note.text = text.into();
        Ok(json!(note))
    })
}

pub fn remove_notes(dir: &Path, ids: &[String]) -> Result<Value> {
    let desk = Desk::open(&open(dir)?.dir)?;
    desk.change(|notes| {
        ids.iter().try_for_each(|id| notes::by_id(notes, id).map(|_| ()))?;
        notes.retain(|note| !ids.contains(&note.id));
        Ok(())
    })?;
    desk.take_out(ids)?;
    Ok(json!({ "removed": ids }))
}

/// Says something to a note. It is done if an agent says so, and open again otherwise.
pub fn answer_note(dir: &Path, id: &str, text: &str, by: By, is_done: bool) -> Result<Value> {
    let text = wording(text)?;
    let desk = Desk::open(&open(dir)?.dir)?;
    let told = desk.change(|notes| {
        let note = notes::by_id(notes, id)?;
        note.replies.push(Reply { by, text: text.into(), at: notes::now() });
        note.state = if is_done { notes::State::Done } else { notes::State::Open };
        Ok(json!(note))
    })?;
    match by {
        // Whoever answers has read the letter.
        By::Agent if desk.letter().is_some_and(|letter| letter.notes.iter().any(|known| known == id)) => desk.drop_letter()?,
        By::Agent => {}
        By::Person => desk.take_out(&[id.into()])?,
    }
    Ok(told)
}

/// Gives notes to an agent: they count as sent. A letter that nobody took yet goes along with one for the same agent, and is
/// taken back for another.
fn hand_over(dir: &Path, name: &str, agent: &str, ids: &[String], message: Option<&str>) -> Result<(Project, Letter)> {
    let p = open(dir)?;
    let message = message.map(str::trim).filter(|message| !message.is_empty()).map(String::from);
    let desk = Desk::open(&p.dir)?;
    let (mut past, old) = (desk.past(), desk.letter());
    let since = old.as_ref().map_or_else(|| past.revision.clone(), |old| old.since.clone());
    let has_changes = || since.as_deref().and_then(|since| changed_by_hand(&p.dir, since)).is_some_and(|changes| !changes.is_empty());
    ensure!(!ids.is_empty() || message.is_some() || has_changes(), "there is nothing to send: write a note or a message first");
    let mut letter = Letter { name: name.into(), notes: ids.to_vec(), message, since, at: notes::now() };
    let mut left = Vec::new();
    match old {
        Some(old) if agent == OPEN => {
            letter.notes.splice(..0, old.notes.into_iter().filter(|id| !ids.contains(id)));
            letter.message = [old.message, letter.message].into_iter().flatten().reduce(|a, b| format!("{a}\n{b}"));
        }
        old => left.extend(old.into_iter().flat_map(|old| old.notes).filter(|id| !ids.contains(id))),
    }
    desk.change(|notes| {
        for id in ids {
            let note = notes::by_id(notes, id)?;
            // One that was sent may go again: the agent that had it can be gone.
            ensure!(note.state != notes::State::Done, "the note \"{id}\" is done; reply to it first");
            note.state = notes::State::Sent;
        }
        let left = notes.iter_mut().filter(|note| note.state == notes::State::Sent && left.contains(&note.id));
        left.for_each(|note| note.state = notes::State::Open);
        letter.notes.retain(|id| notes.iter().any(|note| note.id == *id));
        Ok(())
    })?;
    desk.drop_letter()?;
    (past.revision, past.agent) = (Some(p.revision()), Some(agent.into()));
    desk.remember(&past)?;
    Ok((p, letter))
}

/// Leaves notes for an agent that runs already, which takes them when it looks.
pub fn leave_letter(dir: &Path, name: &str, ids: &[String], message: Option<&str>) -> Result<()> {
    let (p, letter) = hand_over(dir, name, OPEN, ids, message)?;
    Desk::open(&p.dir)?.leave(&letter)
}

/// Gives notes to an agent that is started for them, and answers with what it has to know.
pub fn send_notes(dir: &Path, name: &str, agent: &str, ids: &[String], message: Option<&str>) -> Result<Value> {
    let (p, letter) = hand_over(dir, name, agent, ids, message)?;
    read_letter(&p, &letter)
}

fn read_letter(p: &Project, letter: &Letter) -> Result<Value> {
    let all = Desk::open(&p.dir)?.notes()?;
    told_notes(p, all.iter().filter(|note| letter.notes.contains(&note.id)), letter.message.clone(), letter.since.as_deref())
}

/// Opens notes again that an agent was given and did not answer.
pub fn unsent(dir: &Path, ids: &[String]) -> Result<()> {
    Desk::open(&open(dir)?.dir)?.change(|notes| {
        let left = notes.iter_mut().filter(|note| note.state == notes::State::Sent && ids.contains(&note.id));
        left.for_each(|note| note.state = notes::State::Open);
        Ok(())
    })
}

/// Waits until the person sends something and takes it. `None` when the time is up or `is_over` says so.
pub fn wait_for_notes(dir: &Path, name: &str, until: Option<Instant>, is_over: &mut dyn FnMut() -> bool) -> Result<Option<Value>> {
    let dir = &open(dir)?.dir;
    let _here = Listener::new(dir, name)?;
    loop {
        if is_over() {
            return Ok(None);
        }
        // A letter comes whole, so there is no need to keep others from the desk to see that there is none.
        let taken = if !notes::has_letter(dir) {
            None
        } else {
            let desk = Desk::open(dir)?;
            let letter = desk.letter();
            if letter.is_some() {
                desk.drop_letter()?;
            }
            letter
        };
        if let Some(letter) = taken {
            return read_letter(&open(dir)?, &letter).map(Some);
        }
        if until.is_some_and(|until| Instant::now() >= until) {
            return Ok(None);
        }
        std::thread::sleep(LOOK);
    }
}

/// Copies a file into the project's `assets`, or into the person's library, and tells what it is.
pub fn import(dir: &Path, file: &Path, is_user: bool) -> Result<Value> {
    let name = file.file_name().context("the path has no file name")?.to_string_lossy().into_owned();
    let content = std::fs::File::open(file).with_context(|| file.display().to_string())?;
    receive(dir, &name, content, is_user)
}

/// Like `import`, for content that comes from elsewhere.
pub fn receive(dir: &Path, name: &str, content: impl std::io::Read, is_user: bool) -> Result<Value> {
    Store::open(dir)?;
    Ok(json!(files::import(dir, name, content, is_user.then_some(""))?))
}

/// What the film can use, from its own folder and from the library.
pub fn assets(dir: &Path) -> Result<Value> {
    Store::open(dir)?;
    let mut told = json!(files::list(dir));
    told["library"] = json!(library::assets());
    Ok(told)
}

/// The description of a file, which `text` replaces if there is one.
pub fn describe(dir: &Path, src: &str, text: Option<&str>) -> Result<Value> {
    Store::open(dir)?;
    let (asset, text) = files::described(dir, src, text)?;
    let mut told = json!(asset);
    told["text"] = json!(text);
    Ok(told)
}

/// Opens the folder of the library in the file manager, and makes it if it is not there.
pub fn show_library() -> Result<Value> {
    let folder = library::assets();
    std::fs::create_dir_all(&folder).with_context(|| folder.display().to_string())?;
    system::show(folder.as_os_str()).with_context(|| folder.display().to_string())?;
    Ok(json!({ "folder": folder }))
}

// ---------- Skills

/// The skills that a film can have, which it has, and what its folder tells agents by itself.
pub fn skills(dir: &Path, is_person: bool) -> Result<Value> {
    let p = open(dir)?;
    let chosen = &p.script["agent"]["skills"];
    let mut all = skills::list(&p.dir);
    // A description is an instruction too.
    all.iter_mut().filter(|skill| !is_person && skill.state == skills::State::Asks).for_each(skills::Skill::hide);
    Ok(
        json!({ "skills": all, "chosen": if chosen.is_array() { chosen.clone() } else { json!([]) }, "own": skills::folders_own(&p.dir), "folder": skills::folder() }),
    )
}

/// A file of a skill, its `SKILL.md` unless another is asked for.
pub fn skill(dir: &Path, name: &str, file: Option<&str>, is_person: bool) -> Result<Value> {
    skills::text(&open(dir)?.dir, name, file, is_person)
}

/// Only the editor calls this, where a person has seen the skill. An agent must not allow itself one.
pub fn allow_skill(dir: &Path, name: &str, hash: &str) -> Result<Value> {
    skills::allow(&open(dir)?.dir, name, hash)?;
    skills(dir, true)
}

// ---------- Styles

pub fn styles() -> Value {
    json!({ "styles": styles::list(), "folder": styles::folder() })
}

/// Keeps how an output of the film looks and sounds as a style for other films.
pub fn save_style(dir: &Path, name: &str, output: Option<&str>, about: Option<&str>, may_replace: bool) -> Result<Value> {
    let p = open(dir)?;
    let output = film::output(&p, output)?;
    styles::save(&p, &output, name.trim(), about, may_replace)?;
    Ok(json!({ "name": name.trim(), "output": output.name, "styles": styles::list() }))
}

/// Gives the film a style, as one change.
pub fn apply_style(dir: &Path, name: &str, author: Author) -> Result<Value> {
    grown(dir, author, |p| {
        let ops = styles::ops(p, name, false)?;
        ensure!(!ops.is_empty(), "the film has the style \"{name}\" already");
        Ok(ops)
    })
}

/// The operations of a style, to see and hear the film with it before anything is changed.
pub fn try_style(dir: &Path, name: &str) -> Result<Value> {
    Ok(json!({ "ops": styles::ops(&open(dir)?, name, true)? }))
}

// ---------- Templates

pub fn templates() -> Value {
    json!({ "templates": templates::list(), "folder": templates::folder() })
}

/// Keeps the film as a template, from which others begin: with these scenes, or the first one of every layout.
pub fn save_template(dir: &Path, name: &str, about: Option<&str>, scenes: &[String], may_replace: bool) -> Result<Value> {
    templates::save(&open(dir)?, name.trim(), about, scenes, may_replace)
}

// ---------- Suggestions: files that an agent thinks would fit

/// Seconds over which a suggested sound ends. It begins at once, or a hit would lose what it is there for.
const FADE: f64 = 0.05;
/// Seconds from which a sound is rather music, as in the editor, or has no single moment for which one hears it.
const LONG: f64 = 20.0;

/// The suggestions with what became of each: `waiting`, `added` or `dismissed`.
fn told_suggestions(p: &Project, all: &[Suggestion]) -> Vec<Value> {
    // It may have been moved to another scene or into a group.
    fn has(value: &Value, id: &str, src: &str) -> bool {
        match value {
            Value::Object(map) => {
                let is_it = map.get("id").is_some_and(|own| own == id)
                    && map
                        .get("src")
                        .is_some_and(|own| own == src || own.as_object().is_some_and(|all| all.values().any(|own| own == src)));
                is_it || map.values().any(|value| has(value, id, src))
            }
            Value::Array(items) => items.iter().any(|item| has(item, id, src)),
            _ => false,
        }
    }
    let tell = |suggestion: &Suggestion| {
        let is_there = |id: &String| ["audio", "elements", "scenes"].iter().any(|list| has(&p.script[*list], id, &suggestion.src));
        let is_added = suggestion.added.as_ref().is_some_and(is_there);
        let mut told = json!(suggestion);
        told["state"] = json!(if is_added {
            "added"
        } else if suggestion.dismissed {
            "dismissed"
        } else {
            "waiting"
        });
        if is_gone(p, suggestion.scene.as_deref()) {
            told["gone"] = json!(true);
        }
        told
    };
    all.iter().map(tell).collect()
}

pub fn suggestions(dir: &Path) -> Result<Value> {
    let p = open(dir)?;
    let all = Desk::open(&p.dir)?.suggestions()?;
    Ok(json!(told_suggestions(&p, &all)))
}

/// Leaves a file for the person to take or to leave. `what` has `src`, `text` with the reason, and may have `scene`, `from` and `role`.
pub fn suggest(dir: &Path, what: &Value) -> Result<Value> {
    let p = open(dir)?;
    let word = |key: &str| what[key].as_str().map(str::trim).filter(|text| !text.is_empty());
    let src = word("src").context("`src` is missing: a file that `assets` lists")?;
    let (asset, _) = files::described(&p.dir, src, None)?;
    ensure!(asset.kind != "font", "\"{src}\" is a font, which nobody sees or hears by itself");
    let text = word("text").context("`text` is missing: why it fits, in a sentence")?;
    let scene = word("scene");
    if let Some(scene) = scene {
        p.value(&format!("script/scenes/{scene}"))?;
    }
    let from = what["from"].as_f64().unwrap_or(0.0);
    ensure!(from.is_finite() && from >= 0.0, "`from` must be 0 or more seconds");
    let role = word("role").map(String::from).or_else(|| asset.about?.role);
    let usual =
        || (asset.kind == "sound").then(|| if asset.seconds.is_some_and(|seconds| seconds > LONG) { "music" } else { "effect" }.into());
    let role = role.or_else(usual);
    ensure!(role.as_deref().is_none_or(|role| ["music", "effect"].contains(&role)), "`role` is music or effect");
    let role = role.filter(|_| asset.kind == "sound");
    let desk = Desk::open(&p.dir)?;
    let scene = scene.map(String::from);
    let all = desk.suggestions()?;
    if let Some(old) = all.iter().find(|old| old.src == src && old.scene == scene && (old.from - from).abs() < 0.05) {
        let known = told_suggestions(&p, std::slice::from_ref(old)).remove(0);
        bail!("\"{src}\" was suggested there already, as {}, which is {}", old.id, known["state"].as_str().unwrap_or_default());
    }
    let (src, text) = (src.into(), text.into());
    let new = Suggestion { id: String::new(), src, text, role, scene, from, dismissed: false, added: None, at: notes::now() };
    Ok(told_suggestions(&p, &[desk.suggest(new)?]).remove(0))
}

/// What a person decides about a suggestion: `add` writes it into the film as one change, `dismiss` leaves it, `wait` takes that back.
pub fn settle_suggestion(dir: &Path, id: &str, what: &str, author: Author) -> Result<Value> {
    ensure!(["add", "dismiss", "wait"].contains(&what), "a suggestion can be added, dismissed, or wait");
    let store = Store::open(dir)?;
    let p = store.project()?;
    let all = Desk::open(&p.dir)?.suggestions()?;
    let known = || all.iter().map(|one| one.id.as_str()).collect::<Vec<_>>().join(", ");
    let own = all.iter().find(|one| one.id == id).with_context(|| format!("there is no suggestion \"{id}\"; there are: {}", known()))?;
    let mut told = json!({ "revision": p.revision() });
    let mut added = own.added.clone();
    if what == "add" {
        let state = told_suggestions(&p, std::slice::from_ref(own)).remove(0);
        ensure!(state["state"] != "added", "\"{id}\" is in the film already");
        ensure!(state["gone"] != true, "the scene of \"{id}\" is not in the film any more");
        // A name that another suggestion had comes back when adding that is done again.
        let held: Vec<&str> = all.iter().filter(|one| one.id != id).filter_map(|one| one.added.as_deref()).collect();
        let (ops, name) = taken(&p, own, &held)?;
        let entry = store.edit(&p.revision(), author, ops).map_err(|e| refused_at(&store, e))?;
        told = after(&store, &entry)?;
        told["added"] = json!(name);
        added = Some(name);
    }
    Desk::open(&p.dir)?.change_suggestions(|all| {
        let own = all.iter_mut().find(|one| one.id == id).context("the suggestion is gone")?;
        (own.added, own.dismissed) = (added, what == "dismiss");
        Ok(())
    })?;
    let all = Desk::open(&p.dir)?.suggestions()?;
    told["suggestions"] = json!(told_suggestions(&store.project()?, &all));
    Ok(told)
}

/// The operations that put a suggested file into the film, and the id it gets there.
fn taken(p: &Project, own: &Suggestion, held: &[&str]) -> Result<(Vec<Op>, String)> {
    let (asset, _) = files::described(&p.dir, &own.src, None)?;
    let stem = Path::new(library::name(&own.src).unwrap_or(&own.src)).file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    let plain: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let plain = plain.split('-').filter(|part| !part.is_empty()).collect::<Vec<_>>().join("-");
    let plain = if plain.starts_with(|c: char| c.is_ascii_alphabetic()) { plain } else { format!("{}-{plain}", asset.kind) };
    let mut ids = Vec::new();
    texts(&p.script, &mut ids);
    texts(&p.template, &mut ids);
    let is_free = |name: &String| !ids.contains(&name.as_str()) && !held.contains(&name.as_str());
    let plain = plain.trim_end_matches('-').to_string();
    let name = std::iter::once(plain.clone()).chain((2..).map(|n| format!("{plain}-{n}"))).find(is_free).expect("the names do not end");
    let round = |n: f64| (n * 1000.0).round() / 1000.0;
    let op = if asset.kind == "sound" {
        let role = own.role.as_deref().unwrap_or("effect");
        // What one hears it for lies on the moment, not where the file begins.
        let hit = match asset.about.as_ref().and_then(|about| about.hit) {
            Some(hit) => hit,
            None if role == "effect" && asset.seconds.is_none_or(|seconds| seconds <= LONG) => {
                listen::heard(&p.dir, &library::path(&p.dir, &own.src)?)?.loudest
            }
            None => 0.0,
        };
        let at = match &own.scene {
            Some(scene) => json!({ "scene": scene, "offset": round(own.from - hit) }),
            None => json!(round((own.from - hit).max(0.0))),
        };
        let mut track = json!({ "id": name, "src": own.src, "role": role, "at": at });
        if role == "effect" {
            (track["fade_in"], track["fade_out"], track["carry"]) = (json!(0), json!(FADE), json!(true));
        }
        json!({ "op": "insert", "path": "script/audio", "value": track })
    } else {
        // In the middle and half as large as the picture, to be put where it belongs.
        let (w, h) = asset.size.map_or((1.0, 1.0), |(w, h)| (w as f64, h as f64));
        let sides = |format: &Value| {
            let (all_w, all_h) = (format["w"].as_f64().unwrap_or(1920.0), format["h"].as_f64().unwrap_or(1080.0));
            let k = (all_w / 2.0 / w).min(all_h / 2.0 / h);
            [(all_w - w * k) / 2.0, (all_h - h * k) / 2.0, w * k, h * k].map(|n| n.round() as i64)
        };
        let formats: Vec<(&str, [i64; 4])> = p.script["formats"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|format| Some((format["name"].as_str()?, sides(format))))
            .collect();
        let mut element = json!({ "id": name, "kind": asset.kind, "src": own.src });
        for (i, key) in ["x", "y", "w", "h"].into_iter().enumerate() {
            element[key] = match formats.as_slice() {
                [(_, sides)] => json!(sides[i]),
                all => Value::Object(all.iter().map(|(format, sides)| (format.to_string(), json!(sides[i]))).collect()),
            };
        }
        if own.from > 0.0 {
            element["from"] = json!(round(own.from));
        }
        let list = own.scene.as_ref().map_or_else(|| "script/elements".into(), |scene| format!("script/scenes/{scene}/elements"));
        let value = if own.scene.is_some() { json!({ "element": element }) } else { element };
        json!({ "op": "insert", "path": list, "value": value })
    };
    Ok((vec![serde_json::from_value(op)?], name))
}

/// Makes the small copies of the videos from which the film plays, as far as they are not there.
pub fn copies(dir: &Path, output: Option<&str>) -> Result<Value> {
    let p = open(dir)?;
    film::copies(&p, &film::output(&p, output)?)?;
    Ok(json!({ "revision": p.revision() }))
}

/// A picture of the film while it plays.
pub fn playing(dir: &Path, output: Option<&str>, seconds: f64, width: usize) -> Result<Vec<u8>> {
    let p = open(dir)?;
    film::playing(&p, &film::output(&p, output)?, seconds, width)
}

/// The sound of the whole film as it is now, as a path from its folder. None if nothing can be heard.
pub fn sound(dir: &Path, output: Option<&str>) -> Result<Value> {
    let p = open(dir)?;
    let output = film::output(&p, output)?;
    let (compiled, found) = film::compiled(&p, &output);
    let compiled = compiled.ok_or(Refused(found))?;
    let (script, _) = p.typed(&output).map_err(Refused)?;
    // In blocks: the server puts them together as they are asked for.
    let src = sound::mixed(&p, &script, &compiled)?.0.map(|(name, _)| name);
    Ok(json!({ "revision": p.revision(), "output": output.name, "src": src }))
}

/// The roughly mixed sounds that a player may still read, the newest last: the project, a name for its revision and the output, and the sound.
type Roughs = Mutex<VecDeque<(PathBuf, String, Arc<sound::Rough>)>>;
static ROUGHS: Roughs = Mutex::new(VecDeque::new());

/// The sound of the film to be heard at once from a second on, while `sound` still works. It begins at the second `from` of the film.
/// `ops` are changes that are not kept, so that a slider can be heard while it moves.
pub fn sound_now(dir: &Path, output: Option<&str>, second: f64, ops: Value) -> Result<Value> {
    let p = drafted(dir, ops)?;
    let output = film::output(&p, output)?;
    let revision = p.revision();
    let key = blake3::hash(format!("{revision} {}", output.name).as_bytes()).to_hex()[..32].to_string();
    let told = |src: Option<String>, first: usize| json!({ "revision": &revision, "output": &output.name, "src": src, "from": first * sound::LONG, "rough": true });
    let name = |first: usize| Some(format!("{}/rough-{key}-{first}.wav", sound::SOUND));
    let known = |key: &str| {
        let all = ROUGHS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        all.iter().find(|(known, own, _)| known == dir && own == key).map(|(.., rough)| rough.clone())
    };
    if let Some(rough) = known(&key) {
        let first = rough.ready(second)?;
        return Ok(told(name(first), first));
    }
    let (compiled, found) = film::compiled(&p, &output);
    let compiled = compiled.ok_or(Refused(found))?;
    let (script, _) = p.typed(&output).map_err(Refused)?;
    let Some(rough) = sound::rough(&p, &script, &compiled, second)? else { return Ok(told(None, 0)) };
    let first = rough.ready(second)?;
    let mut all = ROUGHS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    all.retain(|(known, own, _)| (known.as_path(), own) != (dir, &key));
    all.push_back((dir.to_path_buf(), key.clone(), rough));
    if all.len() > 4 {
        all.pop_front();
    }
    Ok(told(name(first), first))
}

/// A sound that `sound_now` has named, and the block with which its file begins.
pub fn rough_sound(dir: &Path, file: &str) -> Option<(Arc<sound::Rough>, usize)> {
    let (key, first) = file.strip_prefix("rough-")?.strip_suffix(".wav")?.split_once('-')?;
    let all = ROUGHS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let rough = all.iter().find(|(known, own, _)| known == dir && own == key).map(|(.., rough)| rough.clone());
    Some((rough?, first.parse().ok()?))
}

/// The file of one of the film's fonts, by its name in the template or by its path there.
pub fn font(dir: &Path, name: &str) -> Result<Vec<u8>> {
    let p = open(dir)?;
    let fonts = p.template["tokens"]["fonts"].as_object();
    let mut fonts = fonts.into_iter().flatten().filter_map(|(name, font)| Some((name, font.as_str().or(font["src"].as_str())?)));
    let (_, src) = fonts.find(|(known, src)| *known == name || *src == name).with_context(|| format!("there is no font \"{name}\""))?;
    std::fs::read(library::path(&p.dir, src)?).with_context(|| src.to_string())
}

/// Ids of the elements that a list of elements has, at any depth.
fn ids<'a>(elements: impl Iterator<Item = &'a Element>) -> BTreeSet<&'a str> {
    let mut found = BTreeSet::new();
    elements.for_each(|element| {
        element.walk(&mut |e| {
            found.insert(e.id.as_str());
        })
    });
    found
}

/// Whether a row, a column or a repeat decides where the elements inside this one lie.
fn arranges(element: &Element) -> bool {
    element.row.is_some() || element.column.is_some() || matches!(element.kind, Kind::Repeat | Kind::Captions)
}

fn words(placed: &Placed) -> Option<String> {
    let spans = placed.lines.iter().flat_map(|line| &line.spans);
    (placed.element.kind == Kind::Text).then(|| spans.map(|span| span.text.as_str()).collect::<Vec<_>>().join(" "))
}

/// The way from one value to the next, in a scene that starts at `begin`. `again` tells its first play; without `times` it goes on
/// until the element is gone.
fn bar_of(prop: &str, [from, to]: [Value; 2], begin: f64, (at, dur): (f64, f64), ease: Ease, again: Option<Again>) -> Value {
    let (start, end) = (rounded(begin + at), rounded(begin + at + dur));
    let mut told = json!({ "prop": prop, "from": from, "to": to, "start": start, "end": end, "ease": ease, "through": [] });
    if let Some(Again { at, length, pause, times, yoyo }) = again {
        let times = Some(times).filter(|times| *times < u32::MAX);
        told["again"] = json!({ "at": rounded(begin + at), "length": rounded(length), "pause": pause, "times": times, "yoyo": yoyo });
    }
    told
}

fn tween_bar(tween: &Tween, begin: f64) -> Value {
    let ends = [json!(tween.from), json!(tween.to)];
    let mut told = bar_of(&Target::Prop(tween.prop).name(), ends, begin, (tween.at, tween.dur), tween.ease, tween.again);
    told["through"] = json!(tween.through);
    told
}

fn turn_bar(turn: &Turn, begin: f64) -> Value {
    bar_of(&Target::Part(turn.part).name(), [json!(turn.from), json!(turn.to)], begin, (turn.at, turn.dur), turn.ease, turn.again)
}

/// Everything over time, in seconds of the film: the scenes with their elements, the film's own elements, and all sound.
pub fn timeline(dir: &Path, output: Option<&str>) -> Result<Value> {
    let p = open(dir)?;
    let output = film::output(&p, output)?;
    let (compiled, found) = film::compiled(&p, &output);
    let compiled = compiled.ok_or(Refused(found))?;
    let (script, _) = p.typed(&output).map_err(Refused)?;
    let fps = compiled.film.fps;
    let length = compiled.scenes.last().map_or(0.0, |last| (last.first + last.frames) as f64 / fps);
    fn bar(all: &[Laid], i: usize, begin: f64, source: &dyn Fn(&str) -> &'static str) -> Value {
        let laid = &all[i];
        let own = &laid.placed.element;
        let (from, to) = laid.moves.window;
        let inside = (i + 1..all.len()).filter(|other| all[*other].parent == Some(i));
        let inside: Vec<Value> = inside.map(|other| bar(all, other, begin, source)).collect();
        let moves = laid.moves;
        let whole = moves.tweens.iter().map(|tween| tween_bar(tween, begin)).chain(moves.turns.iter().map(|turn| turn_bar(turn, begin)));
        let changes = moves.changes.iter().map(|(id, change)| {
            let ends = [json!(change.from), json!(change.to)];
            bar_of(&format!("{id}.{}", change.name), ends, begin, (change.at, change.dur), change.ease, change.again)
        });
        let mut tweens: Vec<Value> = whole.chain(changes).collect();
        for Staggered { count, each, by, from, spread, tweens: own, turns } in &moves.staggered {
            let parts = json!({ "count": count, "each": each, "by": by, "from": from, "spread": rounded(*spread) });
            let own = own.iter().map(|tween| tween_bar(tween, begin)).chain(turns.iter().map(|turn| turn_bar(turn, begin)));
            tweens.extend(own.map(|mut told| {
                told["parts"] = parts.clone();
                told
            }));
        }
        let source = source(laid.placed.id.as_str());
        json!({
            "id": laid.placed.id, "kind": own.kind.name(), "source": source, "from": rounded(begin + from), "to": rounded(begin + to),
            "timed": own.from.is_some() || own.to.is_some(), "text": words(laid.placed), "src": own.src, "in": own.r#in, "speed": own.speed, "sound": own.sound,
            "children": laid.placed.children.len(), "moves": own.motion.len(), "base": laid.moves.state, "tweens": tweens, "inside": inside,
        })
    }
    let mut scenes = Vec::new();
    for (i, (time, scene)) in compiled.scenes.iter().zip(&script.scenes).enumerate() {
        let begin = time.first as f64 / fps;
        let own = ids(scene.elements.iter().map(|extra| &extra.element));
        let all = laid(&compiled.placed[i], &compiled.moves[i][0]);
        let source = |id: &str| if own.contains(id) { "scene" } else { "layout" };
        let tops = (0..all.len()).filter(|i| all[*i].parent.is_none());
        let bars: Vec<Value> = tops.map(|i| bar(&all, i, begin, &source)).collect();
        let mut starts: BTreeMap<&str, f64> = BTreeMap::new();
        let clips: Vec<Value> = scene
            .clips
            .iter()
            .map(|clip| {
                let start = *starts.get(clip.slot.as_str()).unwrap_or(&0.0);
                let speed = Speed::used(&clip.speed);
                let end = clip.out.map_or(time.frames as f64 / fps, |out| start + pace::takes(speed, clip.r#in, out).max(0.0));
                starts.insert(&clip.slot, end);
                json!({ "id": clip.id, "slot": clip.slot, "src": clip.src, "in": clip.r#in, "out": clip.out, "sound": clip.sound, "transition": clip.transition,
                    "from": rounded(begin + start), "to": rounded(begin + end), "pace": pace::told(speed, clip.r#in, end - start) })
            })
            .collect();
        let voice = compiled.voices.iter().find(|voice| voice.scene == scene.id).map(|voice| {
            let own = scene.voice.as_ref().expect("a voice was read");
            json!({ "from": rounded(voice.at), "to": rounded(voice.at + voice.spoken.seconds), "src": own.src, "planned": voice.spoken.audio.is_none(),
                "text": own.text.as_ref().unwrap_or(&voice.spoken.text) })
        });
        scenes.push(json!({
            "id": scene.id, "layout": scene.layout, "note": scene.note, "chapter": scene.chapter, "from": rounded(begin), "to": rounded(begin + time.frames as f64 / fps),
            "by_voice": matches!(scene.length, Length::Voice), "transition": scene.transition, "elements": bars, "clips": clips, "voice": voice,
        }));
    }
    // An element of the film is met in every scene during which it shows.
    let elements: Vec<Value> = script
        .elements
        .iter()
        .map(|element| {
            let met = compiled.over.iter().enumerate().find_map(|(i, placed)| {
                let all = laid(placed, &compiled.moves[i][1]);
                let begin = compiled.scenes[i].first as f64 / fps;
                let top = all.iter().position(|laid| laid.parent.is_none() && laid.placed.id == element.id);
                top.map(|i| bar(&all, i, begin, &|_| "film"))
            });
            let mut told = met.unwrap_or_else(|| json!({ "id": element.id, "kind": element.kind.name(), "source": "film", "src": element.src, "hidden": true, "timed": true }));
            (told["from"], told["to"]) = (json!(element.from.unwrap_or(0.0)), json!(element.to.unwrap_or(length)));
            told
        })
        .collect();
    let tracks: Vec<Value> = script
        .audio
        .iter()
        .map(|track| {
            let seconds = video::glance(&p.dir.join(&track.src)).map(|media| media.seconds).ok();
            let moment = |at: &TrackAt| match at {
                TrackAt::Seconds(at) => Some(*at),
                TrackAt::Scene { scene, offset } => {
                    compiled.scenes.iter().find(|time| time.id == *scene).map(|time| time.first as f64 / fps + offset)
                }
            };
            let from = moment(&track.at);
            let last = track.until.as_ref().and_then(moment).unwrap_or(length).min(length);
            let used = track.out.or(seconds).map(|out| pace::takes(Speed::used(&track.speed), track.r#in, out).max(0.0));
            let paced = used.and_then(|used| pace::told(Speed::used(&track.speed), track.r#in, used));
            let to = from.zip(used).map(|(from, used)| if track.r#loop { last } else { (from + used).min(last) });
            let role = if track.role == Role::Music { "music" } else { "effect" };
            json!({ "id": track.id, "role": role, "src": track.src, "synth": track.synth.is_some(), "from": from.map(rounded), "to": to.map(rounded), "in": track.r#in, "out": track.out,
                "seconds": seconds, "loop": track.r#loop, "volume": track.volume, "scene": matches!(&track.at, TrackAt::Scene { .. }), "pace": paced })
        })
        .collect();
    Ok(library::told(json!({
        "revision": p.revision(), "output": output.name, "fps": fps, "w": compiled.film.width, "h": compiled.film.height, "seconds": rounded(length),
        "scenes": scenes, "elements": elements, "audio": tracks, "markers": script.markers,
    })))
}

/// Where everything is at one moment, for pointing at it in the picture. `matrix` leads from the element's box to the
/// picture, in the order of CSS: a, b, c, d, e, f.
pub fn boxes(dir: &Path, output: Option<&str>, seconds: f64) -> Result<Value> {
    placed_at(&open(dir)?, output, seconds)
}

/// The film as it would be with these operations, which are not kept: for what somebody is changing at this moment.
fn drafted(dir: &Path, ops: Value) -> Result<Project> {
    let ops: Vec<Op> = serde_json::from_value(ops).context("the operations cannot be read")?;
    let mut p = open(dir)?;
    apply(&mut p, &ops)?;
    Ok(p)
}

/// The picture at a time as somebody who works on the film sees it, with changes that are not kept yet.
pub fn draft(
    dir: &Path,
    output: Option<&str>,
    seconds: f64,
    width: usize,
    area: Option<[f32; 4]>,
    is_clear: bool,
    ops: Value,
) -> Result<Vec<u8>> {
    let p = drafted(dir, ops)?;
    film::quick(&p, &film::output(&p, output)?, seconds, width, area, is_clear)
}

pub fn draft_boxes(dir: &Path, output: Option<&str>, seconds: f64, ops: Value) -> Result<Value> {
    placed_at(&drafted(dir, ops)?, output, seconds)
}

fn placed_at(p: &Project, output: Option<&str>, seconds: f64) -> Result<Value> {
    let output = film::output(p, output)?;
    let (compiled, found) = film::compiled(p, &output);
    let compiled = compiled.ok_or(Refused(found))?;
    let (script, _) = p.typed(&output).map_err(Refused)?;
    let fps = compiled.film.fps;
    let n = (seconds * fps).round().max(0.0) as usize;
    let last = compiled.scenes.len().checked_sub(1).context("the film has no scenes")?;
    let i = compiled.scenes.iter().position(|time| n < time.first + time.frames).unwrap_or(last);
    let (time, scene) = (&compiled.scenes[i], &script.scenes[i]);
    let t = n.saturating_sub(time.first).min(time.frames - 1) as f64 / fps;
    let own = ids(scene.elements.iter().map(|extra| &extra.element));
    let moves = compiled.cameras.get(i).map_or(&[][..], Vec::as_slice);
    let camera = standing::camera_at(moves, (compiled.film.width, compiled.film.height), t);
    let mut all = Vec::new();
    for (placed, moves, is_film) in [(&compiled.placed[i], &compiled.moves[i][0], false), (&compiled.over[i], &compiled.moves[i][1], true)]
    {
        let before = all.len();
        let laid = laid(placed, moves);
        let mut around: Vec<(Matrix, bool)> = Vec::new();
        for one in &laid {
            let Laid { placed, moves, parent } = one;
            let (element, r, state) = (&placed.element, placed.rect, one.state(t));
            let (outer, is_seen) = parent.map_or_else(
                || (if is_film || review::shows_captions(placed) { Matrix::default() } else { camera }, true),
                |parent| around[parent],
            );
            let m = Matrix::concat(&outer, &one.turned(&state));
            let shows = t >= moves.window.0 - 1e-6 && t < moves.window.1 - 1e-6 && placed.item.is_none_or(|(from, to)| t >= from && t < to);
            // What is pinned is not where it stands itself.
            let is_seen = is_seen && shows && state.opacity > 0.0 && element.pin.is_none();
            around.push((m, is_seen));
            let id = placed.id.as_str();
            // A shape that changes its size takes its mask along.
            let [w, h, _] = if element.children.is_empty() { state.sizes() } else { [None; 3] };
            let own_box = Rect::from_xywh(r.x, r.y, w.unwrap_or(r.w), h.unwrap_or(r.h));
            let mask = moves.stencil.as_ref().map(|stencil| stencil::Placed::of(stencil, own_box, t).told(own_box));
            all.push(json!({
                "id": id, "kind": element.kind.name(), "source": if is_film { "film" } else if own.contains(id) { "scene" } else { "layout" },
                "parent": parent.map(|parent| parent + before), "x": r.x, "y": r.y, "w": r.w, "h": r.h, "seen": is_seen, "opacity": state.opacity, "state": state,
                "matrix": [m.scale_x(), m.skew_y(), m.skew_x(), m.scale_y(), m.translate_x(), m.translate_y()],
                "free": parent.is_none_or(|parent| !arranges(&laid[parent].placed.element)), "rotation": element.rotation.unwrap_or(0.0),
                "field": element.field, "style": element.style, "src": element.src, "text": words(placed), "mask": mask,
            }));
        }
    }
    let fields = scene.fields.iter().filter_map(|(name, field)| match field {
        Field::Text(text) => Some((name.clone(), json!(text))),
        Field::Rows(_) => None,
    });
    let fields: Map<String, Value> = fields.collect();
    // Leads from the scene to the picture, where its own camera has gone closer.
    let camera = [camera.scale_x(), camera.skew_y(), camera.skew_x(), camera.scale_y(), camera.translate_x(), camera.translate_y()];
    Ok(library::told(json!({ "revision": p.revision(), "scene": scene.id, "fields": fields, "camera": camera, "elements": all })))
}

/// A small picture of a file of the project, or how loud it is over its length.
pub fn thumb(dir: &Path, src: &str, seconds: f64, width: usize) -> Result<Vec<u8>> {
    files::thumb(&source(dir, src)?, seconds, width)
}

/// The faces in a video or picture at a second of the file, to write a `focus` for them. Boxes are shares of width and height.
pub fn look(dir: &Path, src: &str, seconds: f64) -> Result<Value> {
    ensure!(seconds.is_finite() && seconds >= 0.0, "a time must be 0 or more seconds of the file");
    let path = source(dir, src)?;
    let media = video::glance(&path)?;
    ensure!(media.w > 0, "\"{src}\" has no picture");
    let frame = frame_at(&path, &media, seconds)?;
    let faces = vision::faces_at(&path, &media, frame.map_or(seconds, |(_, seek)| seek))?;
    let told: Vec<Value> = faces.iter().map(|[x, y, w, h, sure]| json!({ "box": [x, y, w, h], "sure": rounded(*sure) })).collect();
    Ok(
        json!({ "src": src, "at": seconds, "frame": frame.map(|(n, _)| n), "size": [(media.w as f64 * media.sar).round(), media.h], "faces": told }),
    )
}

/// The number of the frame that a video shows at a second, and where to seek for it. A picture has none.
fn frame_at(path: &Path, media: &video::Media, seconds: f64) -> Result<Option<(usize, f64)>> {
    if files::kind_of(path) != Some("video") {
        return Ok(None);
    }
    let clock = video::Clock::of(path, media)?;
    let end = media.seconds.max(clock.end);
    ensure!(seconds <= end + 1e-3, "there is no picture at {seconds} s, the file lasts {end:.2} s");
    let n = clock.frame(seconds);
    Ok(Some((n, clock.seek(n))))
}

/// The same as a picture, with a scale at its edges. Of a part, given as x, y, width and height in shares, it shows only that.
pub fn looked(dir: &Path, src: &str, seconds: f64, longest: usize, part: Option<[f64; 4]>) -> Result<(Value, Vec<u8>)> {
    let mut told = look(dir, src, seconds)?;
    let boxes: Vec<[f64; 4]> =
        told["faces"].as_array().into_iter().flatten().filter_map(|face| serde_json::from_value(face["box"].clone()).ok()).collect();
    if let Some(part) = part {
        told["area"] = json!(part);
    }
    let [w, h] = [0, 1].map(|i| told["size"][i].as_f64().unwrap_or(1.0).max(1.0));
    // For a part all pixels of the recording count.
    let width = if part.is_some() { 1920 } else { (longest as f64 * (w / h).min(1.0)).round() as usize };
    let path = source(dir, src)?;
    let seek = frame_at(&path, &video::glance(&path)?, seconds)?.map_or(seconds, |(_, seek)| seek);
    let picture = film::measured(&files::thumb(&path, seek, width)?, &boxes, part)?;
    Ok((told, picture))
}

/// The times of these moments in an output of the film.
pub fn times(dir: &Path, output: Option<&str>, moments: &Moments) -> Result<Option<Vec<f64>>> {
    let p = open(dir)?;
    let (seconds, fps) = lasts(&p, &film::output(&p, output)?)?;
    moments.times(seconds, fps)
}

/// Seconds of an output, and its frames in each.
fn lasts(p: &Project, output: &Output) -> Result<(f64, f64)> {
    let (made, found) = film::compiled(p, output);
    let film = &made.ok_or(Refused(found))?.film;
    Ok((film.scenes.iter().map(|scene| scene.frames).sum::<usize>() as f64 / film.fps, film.fps))
}

/// Several moments of a video in one picture, such as of a recording or of a film that was rendered.
pub fn looked_through(dir: &Path, src: &str, moments: &Moments, area: Option<[f64; 4]>) -> Result<Vec<u8>> {
    let path = source(dir, src)?;
    let media = video::glance(&path)?;
    ensure!(files::kind_of(&path) == Some("video") && media.w > 0, "\"{src}\" is no video, so it has no moments");
    let clock = video::Clock::of(&path, &media)?;
    let times = moments.times(clock.end, clock.rate())?.context("which moments? `times`, or `from`, `to` and `every`")?;
    film::file_moments(&path, &times, area)
}

pub fn peaks(dir: &Path, src: &str, count: usize) -> Result<Value> {
    Ok(json!({ "src": src, "peaks": files::peaks(&source(dir, src)?, count)? }))
}

/// What can be heard in a file: silence, the start of its main part, speech and the beat, all in seconds of the file.
pub fn listen(dir: &Path, src: &str) -> Result<Value> {
    let heard = listen::heard(&open(dir)?.dir, &source(dir, src)?)?;
    let speech: Vec<_> = heard.speech.iter().map(|(from, to)| [rounded(*from), rounded(*to)]).collect();
    let beats: Vec<f64> = heard.beats.iter().copied().map(rounded).collect();
    Ok(json!({ "src": src, "seconds": rounded(heard.seconds), "first": rounded(heard.first), "last": rounded(heard.last),
        "main": rounded(heard.main), "loudest": rounded(heard.loudest), "speech": speech, "tempo": heard.tempo().map(|bpm| (bpm * 10.0).round() / 10.0), "beats": beats }))
}

/// The longest pause that stays unless another is asked for.
pub const PAUSE: f64 = 0.5;

/// Cuts pauses longer than `pause` seconds out of a clip.
pub fn tighten(dir: &Path, scene: &str, clip: &str, pause: f64, author: Author) -> Result<Value> {
    let store = Store::open(dir)?;
    let p = store.project()?;
    let own = p.script["scenes"].as_array().into_iter().flatten().find(|item| item["id"] == scene);
    let own = own.and_then(|scene| scene["clips"].as_array()?.iter().find(|item| item["id"] == clip));
    let src = own.with_context(|| format!("there is no clip \"{clip}\" in the scene \"{scene}\""))?["src"].as_str();
    let src = src.context("the file of the clip differs by variant; give it one value first")?;
    let heard = listen::heard(&p.dir, &source(dir, src)?)?;
    let output = film::output(&p, None)?;
    let fps = p.typed(&output).map_err(Refused)?.0.fps;
    let (ops, gone) = cutting::tighten(&p, scene, clip, &heard, pause, fps)?;
    if ops.is_empty() {
        return Ok(json!({ "revision": p.revision(), "removed": 0, "notice": "there is no pause that long" }));
    }
    let entry = store.edit(&p.revision(), author, ops).map_err(|e| refused_at(&store, e))?;
    let mut told = after(&store, &entry)?;
    told["removed"] = json!(rounded(gone));
    told["notice"] = json!("what else is timed in this scene, such as elements, cues and effects, stays where it was: check it");
    Ok(told)
}

/// Puts markers on the beat of a track, to cut at.
pub fn beats(dir: &Path, track: &str, every: usize, output: Option<&str>, author: Author) -> Result<Value> {
    let seen = timeline(dir, output)?;
    let own = seen["audio"].as_array().into_iter().flatten().find(|item| item["id"] == track);
    let own = own.with_context(|| format!("there is no track \"{track}\""))?;
    let starts = own["from"].as_f64().context("the track does not play in this output")?;
    let heard = listen::heard(dir, &source(dir, own["src"].as_str().unwrap_or_default())?)?;
    let length = seen["seconds"].as_f64().unwrap_or(0.0);
    grown(dir, author, |p| cutting::beats(p, track, &heard, every, starts, length))
}

/// Lets a clip or a video element of a scene play slow on the beats of a track and fast between them.
pub fn velocity(dir: &Path, scene: &str, video: &str, track: &str, how: Velocity, output: Option<&str>, author: Author) -> Result<Value> {
    ensure!((1..=64).contains(&how.every), "`every` must be from 1 to 64");
    let seen = timeline(dir, output)?;
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let music =
        list(&seen["audio"]).into_iter().find(|item| item["id"] == track).with_context(|| format!("there is no track \"{track}\""))?;
    let starts = music["from"].as_f64().context("the track does not play in this output")?;
    let heard = listen::heard(dir, &source(dir, music["src"].as_str().unwrap_or_default())?)?;
    ensure!(!heard.beats.is_empty(), "no beat can be heard in \"{track}\"");
    let own =
        list(&seen["scenes"]).into_iter().find(|item| item["id"] == scene).with_context(|| format!("there is no scene \"{scene}\""))?;
    let clip = list(&own["clips"]).into_iter().find(|item| item["id"] == video).map(|bar| ("clips", bar));
    let element =
        || list(&own["elements"]).into_iter().find(|bar| bar["id"] == video && bar["kind"] == "video").map(|bar| ("elements", bar));
    let (kind, bar) = clip.or_else(element).with_context(|| format!("the scene \"{scene}\" has no clip or video \"{video}\""))?;
    ensure!(kind == "clips" || bar["source"] == "scene", "\"{video}\" belongs to the layout, so every scene would change");
    let second = |value: &Value| value.as_f64().unwrap_or_default();
    let (begin, end, from) = (second(&bar["from"]), second(&bar["to"]).min(second(&own["to"])), second(&bar["in"]));
    let p = open(dir)?;
    let (script, _) = p.typed(&film::output(&p, output)?).map_err(Refused)?;
    let track = script.audio.iter().find(|item| item.id == track).context("the track is gone")?;
    // Beats after the end of the track are not heard, but the film may go on.
    let (speed, first, last) = (Speed::used(&track.speed), second(&music["in"]), track.out.unwrap_or(f64::INFINITY));
    let beats = heard.beats.iter().filter(|beat| (first..=last).contains(*beat)).map(|beat| starts + pace::takes(speed, first, *beat));
    let beats: Vec<f64> = beats.step_by(how.every).collect();
    let file = video::glance(&source(dir, bar["src"].as_str().context("the video has no file")?)?)?.seconds;
    let home = script.scenes.iter().find(|item| item.id == scene).context("the scene is gone")?;
    let clip = home.clips.iter().find(|clip| kind == "clips" && clip.id == video).map(|clip| &clip.speed);
    let element = || home.elements.iter().find(|extra| extra.element.id == video).map(|extra| &extra.element.speed);
    // As much of the file as it shows now, at the speed it has now, and only as long as there is something of it to show.
    let speed = clip.or_else(element).and_then(Speed::used);
    let end = end.min(begin + pace::takes(speed, from, file).max(0.0));
    let whole = pace::reaches(speed, from, end - begin).min(file) - from;
    let points = cutting::velocity(from, (begin, end), whole, bar["out"].is_null(), &beats, how.slow)?;
    let speed = json!({ "rate": points, "frames": how.frames });
    let op = json!([{ "op": "set", "path": format!("script/scenes/{scene}/{kind}/{video}/speed"), "value": speed }]);
    let ops: Vec<Op> = serde_json::from_value(op)?;
    grown(dir, author, |_| Ok(ops.clone()))
}

pub struct Velocity {
    /// How fast it is on the beat, and on which of them.
    pub slow: f64,
    pub every: usize,
    pub frames: pace::Frames,
}

/// The programs that write down speech, whether each is installed, and which one this film uses.
pub fn programs(dir: Option<&Path>) -> Result<Value> {
    let chosen =
        dir.map(|dir| Ok::<_, anyhow::Error>(open(dir)?.script["speech"].as_str().unwrap_or(Program::default().key()).to_string()));
    Ok(json!({ "chosen": chosen.transpose()?, "usual": Program::default().key(), "programs": speech::PROGRAMS.map(Program::state) }))
}

/// Writes down what is said in a file of the project, or in the voice of a scene, which then gets its word times.
pub fn transcribe(dir: &Path, what: Spoken, language: Option<&str>, with: Option<&str>, author: Author) -> Result<Value> {
    let store = Store::open(dir)?;
    let p = store.project()?;
    let first = || p.script["languages"][0].as_str().map(String::from).context("the film has no language");
    let language = language.map_or_else(first, |language| Ok(language.into()))?;
    let with = Program::named(with.or(p.script["speech"].as_str()).unwrap_or(Program::default().key()))?;
    let voice = match what {
        Spoken::File(_) => None,
        Spoken::Scene(scene) => Some(cutting::voice(&p, scene, &language)?),
    };
    let src = match (&voice, what) {
        (Some((_, voice)), _) => voice["src"].as_str().unwrap_or_default(),
        (None, Spoken::File(src)) | (None, Spoken::Scene(src)) => src,
    };
    ensure!(!src.ends_with(".json"), "\"{src}\" is an ElevenLabs file, which has its word times already");
    let said = speech::said(&p.dir, &source(dir, src)?, &language, with)?;
    ensure!(!said.words.is_empty(), "no word was heard in \"{src}\"");
    let known = voice.as_ref().and_then(|(_, voice)| cutting::aligned(cutting::known_text(voice)?, &said.words));
    let timings = files::keep_timings(&p.dir, src, &said.language, known.as_ref().unwrap_or(&said.words))?;
    let mut told = match voice {
        None => json!({ "revision": p.revision() }),
        Some((path, voice)) => {
            let ops = cutting::timed(&path, voice, &timings, &said.text());
            let entry = store.edit(&p.revision(), author, ops).map_err(|e| refused_at(&store, e))?;
            after(&store, &entry)?
        }
    };
    let own = json!({ "src": src, "program": said.program, "model": said.model, "language": said.language, "timings": timings, "text": said.text(),
        "words": said.words, "seconds": rounded(said.seconds), "took": rounded(said.took), "memory": said.memory.map(f64::round) });
    if let (Value::Object(told), Value::Object(own)) = (&mut told, own) {
        told.extend(own);
    }
    Ok(told)
}

/// What to write down.
#[derive(Clone, Copy)]
pub enum Spoken<'a> {
    File(&'a str),
    Scene(&'a str),
}

pub fn spoken<'a>(file: Option<&'a str>, scene: Option<&'a str>) -> Result<Spoken<'a>> {
    match (file, scene) {
        (Some(file), None) => Ok(Spoken::File(file)),
        (None, Some(scene)) => Ok(Spoken::Scene(scene)),
        _ => bail!("either `file` or `scene` is needed"),
    }
}

/// A sound file and its kind, for a player in the browser.
pub fn sound_file(dir: &Path, src: &str) -> Result<(PathBuf, &'static str)> {
    let path = source(dir, src)?;
    let extension = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let kinds = [
        ("mp3", "audio/mpeg"),
        ("wav", "audio/wav"),
        ("m4a", "audio/mp4"),
        ("aac", "audio/aac"),
        ("ogg", "audio/ogg"),
        ("flac", "audio/flac"),
    ];
    let kind = kinds.into_iter().find(|(own, _)| *own == extension).with_context(|| format!("\"{src}\" is no sound"))?.1;
    Ok((path, kind))
}

fn source(dir: &Path, src: &str) -> Result<PathBuf> {
    let path = library::path(dir, src)?;
    ensure!(files::kind_of(&path).is_some() && path.is_file(), "there is no picture, video or sound \"{src}\"");
    Ok(path)
}
