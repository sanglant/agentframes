//! What a project can be asked to do, as JSON in and out. The command line, MCP and the editor all go through here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Map, Value};
use skia_safe::Matrix;

use crate::draw::turned;
use crate::model::{Node, Shape, State};
use crate::project::check::{Finding, Severity};
use crate::project::compile::Moves;
use crate::project::files;
use crate::project::film::{self, Export, Refused, JOST};
use crate::project::format::{Element, Field, Kind, Length, Role, TrackAt};
use crate::project::grow;
use crate::project::history::{Author, EditError, Entry, Store};
use crate::project::layout::Placed;
use crate::project::ops::{apply, Op};
use crate::project::speech::{self, Program};
use crate::project::variant::{self, Output};
use crate::project::{cutting, listen, review, sound, subtitles, Project};
use crate::video;

pub const GUIDE: &str = include_str!("project/guide.md");
/// How many changes the history shows unless asked for more.
pub const RECENT: usize = 50;
const STARTER: [(&str, &str); 2] =
    [("script.json", include_str!("project/starter/script.json")), ("template.json", include_str!("project/starter/template.json"))];

fn open(dir: &Path) -> Result<Project> {
    Store::open(dir)?.project()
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
    json!({ "error": "failed", "message": format!("{e:#}") })
}

/// Makes a small film to start from in an empty or new folder.
pub fn create(dir: &Path) -> Result<Value> {
    ensure!(is_empty(dir), "{}: the folder is not empty", dir.display());
    begin(dir)
}

/// Whether nothing lies in a folder, apart from what git and other tools keep there.
pub fn is_empty(dir: &Path) -> bool {
    let is_hidden = |entry: &std::fs::DirEntry| entry.file_name().to_string_lossy().starts_with('.');
    std::fs::read_dir(dir).map_or(true, |mut entries| entries.all(|entry| entry.is_ok_and(|entry| is_hidden(&entry))))
}

pub fn has_film(dir: &Path) -> bool {
    dir.join("script.json").is_file() && dir.join("template.json").is_file()
}

/// Makes the small film in a folder that may hold other files, none of which it touches.
pub fn begin(dir: &Path) -> Result<Value> {
    for name in ["script.json", "template.json"] {
        ensure!(!dir.join(name).exists(), "{}: there is a {name} already", dir.display());
    }
    std::fs::create_dir_all(dir.join("assets")).with_context(|| dir.display().to_string())?;
    let license = include_bytes!("../tests/fixtures/fonts/OFL.txt");
    let files = STARTER.iter().map(|(name, text)| (*name, text.as_bytes()));
    for (name, content) in
        files.chain([("assets/Jost.ttf", JOST), ("assets/Jost-OFL.txt", license), (".gitignore", b".agentframes/\nout/\n")])
    {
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
                    None if key == "item" && map["items"]["field"].is_string() => {}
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
    let before = store.project().map(|p| anchors(&p)).unwrap_or_default();
    let entry = store.edit(base, author, ops).map_err(|e| refused_at(&store, e))?;
    let mut told = after(&store, &entry)?;
    let moved = store.project().map(|p| slipped(&before, &anchors(&p))).unwrap_or_default();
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

fn after(store: &Store, entry: &Entry) -> Result<Value> {
    let mut told = json!({ "revision": entry.revision, "seq": entry.seq, "ops": entry.ops });
    if let Some(notice) = &entry.notice {
        told["notice"] = json!(notice);
    }
    // The change is written; a film that cannot be checked is told, not taken for a failed edit.
    let found = store.project().and_then(|p| Ok(review::check(&p, &variant::outputs(&p.script)?)));
    match found {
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
    film::sheet(&p, &outputs, times, png)?;
    let names: Vec<&str> = outputs.iter().map(|output| output.name.as_str()).collect();
    Ok(json!({ "revision": p.revision(), "output": names.join(", "), "file": png }))
}

/// The picture at a time, or the contact sheet, as a JPEG for a reader that takes no files.
pub fn picture(dir: &Path, output: Option<&str>, time: Option<f64>, width: usize) -> Result<Vec<u8>> {
    let p = open(dir)?;
    let output = film::output(&p, output)?;
    let Some(time) = time else {
        let folder = p.dir.join(".agentframes/cache/frames");
        std::fs::create_dir_all(&folder).with_context(|| folder.display().to_string())?;
        let png = folder.join(format!("sheet-{}.png", std::process::id()));
        let drawn =
            film::sheet(&p, std::slice::from_ref(&output), None, &png).and_then(|()| std::fs::read(&png).context("the contact sheet"));
        let _ = std::fs::remove_file(&png);
        return film::jpeg(&drawn?, width);
    };
    film::picture(&p, &output, time, width)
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
    let files = outputs.iter().map(|output| target(&p, &into, output, how, outputs.len() > 1, other_fps)).collect::<Result<Vec<_>>>()?;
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
        let (report, found) = film::export(&p, output, &file, how, &tell)?;
        let cached = report.scenes.iter().filter(|scene| scene.cached).count();
        let took = rounded(report.seconds);
        let mut film = json!({ "output": output.name, "file": file, "frames": report.frames, "took": took, "scenes": report.scenes.len(), "cached": cached });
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
            ensure!(is_plain, "\"{name}\" cannot be the name of a file");
            if is_one_of_many {
                format!("{name}-{}", output.name)
            } else {
                name.to_string()
            }
        }
        None => fps.map_or_else(|| output.name.clone(), |fps| format!("{}-{fps}fps", output.name)),
    };
    let file = into.join(format!("{name}.mp4"));
    let is_same = |src: &str| matches!((p.dir.join(src).canonicalize(), file.canonicalize()), (Ok(a), Ok(b)) if a == b);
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
    let folder = folder.ancestors().find(|folder| folder.is_dir()).context("there is no such folder")?.canonicalize()?;
    let mut names: Vec<String> = std::fs::read_dir(&folder)
        .with_context(|| folder.display().to_string())?
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    let films: Vec<String> = std::fs::read_dir(&folder)?
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.ends_with(".mp4") && !name.starts_with('.'))
        .collect();
    let home = std::env::var("HOME").ok();
    Ok(json!({ "path": folder, "parent": folder.parent(), "home": home, "folders": names, "films": films }))
}

/// A folder as a person writes it: `~` is home, and a path without a start begins at the film's folder.
pub fn place(dir: &Path, path: &str) -> PathBuf {
    let path = path.trim();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match (path.strip_prefix('~'), home) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => home.join(rest.trim_start_matches('/')),
        _ => dir.join(path),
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
pub fn add_format(dir: &Path, name: &str, size: (usize, usize), from: Option<&str>, author: Author) -> Result<Value> {
    grown(dir, author, |p| grow::format(p, name, size, from))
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
        Some(revision) => store.since(revision)?,
        None => store.recent(count.min(1000))?,
    };
    let told = |entry: &Entry| {
        let Entry { seq, revision, author, at, ops, touched, undoes, .. } = entry;
        json!({ "seq": seq, "revision": revision, "author": author, "at": at, "ops": ops, "touched": touched, "undoes": undoes })
    };
    Ok(json!({ "revision": store.project()?.revision(), "changes": entries.iter().map(told).collect::<Vec<_>>() }))
}

/// Copies a file into the project's `assets` and tells what it is.
pub fn import(dir: &Path, file: &Path) -> Result<Value> {
    let name = file.file_name().context("the path has no file name")?.to_string_lossy().into_owned();
    let content = std::fs::File::open(file).with_context(|| file.display().to_string())?;
    receive(dir, &name, content)
}

/// Like `import`, for content that comes from elsewhere.
pub fn receive(dir: &Path, name: &str, content: impl std::io::Read) -> Result<Value> {
    Store::open(dir)?;
    Ok(json!(files::import(dir, name, content)?))
}

pub fn assets(dir: &Path) -> Result<Value> {
    Store::open(dir)?;
    Ok(json!({ "assets": files::list(dir) }))
}

/// The sound of the whole film as it is now, as a path from its folder. None if nothing can be heard.
pub fn sound(dir: &Path, output: Option<&str>) -> Result<Value> {
    let p = open(dir)?;
    let output = film::output(&p, output)?;
    let (compiled, found) = film::compiled(&p, &output);
    let compiled = compiled.ok_or(Refused(found))?;
    let (script, _) = p.typed(&output).map_err(Refused)?;
    let (src, _) = sound::mix(&p, &script, &compiled)?;
    Ok(json!({ "revision": p.revision(), "output": output.name, "src": src }))
}

/// The file of one of the film's fonts, by its name in the template or by its path there.
pub fn font(dir: &Path, name: &str) -> Result<Vec<u8>> {
    let p = open(dir)?;
    let fonts = p.template["tokens"]["fonts"].as_object();
    let mut fonts = fonts.into_iter().flatten().filter_map(|(name, font)| Some((name, font.as_str().or(font["src"].as_str())?)));
    let (_, src) = fonts.find(|(known, src)| *known == name || *src == name).with_context(|| format!("there is no font \"{name}\""))?;
    std::fs::read(p.dir.join(src)).with_context(|| src.to_string())
}

/// An element of a scene or of the film, with its place among the others and its moves.
struct Laid<'a> {
    placed: &'a Placed,
    moves: &'a Moves,
    /// Position of the element around it in the same list.
    parent: Option<usize>,
}

/// The elements in the order in which the painter met them: each before those inside it.
fn laid<'a>(placed: &'a [Placed], moves: &'a [Moves]) -> Vec<Laid<'a>> {
    fn add<'a>(placed: &'a [Placed], moves: &'a [Moves], parent: Option<usize>, all: &mut Vec<Laid<'a>>) {
        for element in placed {
            let i = all.len();
            // One that shows nothing has no moves of its own, and nothing inside.
            let Some(own) = moves.get(i) else { return };
            all.push(Laid { placed: element, moves: own, parent });
            add(&element.children, moves, Some(i), all);
        }
    }
    let mut all = Vec::new();
    add(placed, moves, None, &mut all);
    all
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
        let tweens = laid.moves.tweens.iter().map(|tween| {
            let (start, end) = (rounded(begin + tween.at), rounded(begin + tween.at + tween.dur));
            json!({ "prop": tween.prop, "from": tween.from, "to": tween.to, "start": start, "end": end, "ease": tween.ease, "through": tween.through })
        });
        let tweens: Vec<Value> = tweens.collect();
        let source = source(laid.placed.id.as_str());
        json!({
            "id": laid.placed.id, "kind": own.kind.name(), "source": source, "from": rounded(begin + from), "to": rounded(begin + to),
            "timed": own.from.is_some() || own.to.is_some(), "text": words(laid.placed), "src": own.src, "in": own.r#in, "sound": own.sound,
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
                let end = clip.out.map_or(time.frames as f64 / fps, |out| start + (out - clip.r#in).max(0.0));
                starts.insert(&clip.slot, end);
                json!({ "id": clip.id, "slot": clip.slot, "src": clip.src, "in": clip.r#in, "out": clip.out, "sound": clip.sound, "transition": clip.transition,
                    "from": rounded(begin + start), "to": rounded(begin + end) })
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
            let from = match &track.at {
                TrackAt::Seconds(at) => Some(*at),
                TrackAt::Scene { scene, offset } => {
                    compiled.scenes.iter().find(|time| time.id == *scene).map(|time| time.first as f64 / fps + offset)
                }
            };
            let used = track.out.or(seconds).map(|out| (out - track.r#in).max(0.0));
            let to = from.zip(used).map(|(from, used)| if track.r#loop { length } else { (from + used).min(length) });
            let role = if track.role == Role::Music { "music" } else { "effect" };
            json!({ "id": track.id, "role": role, "src": track.src, "from": from.map(rounded), "to": to.map(rounded), "in": track.r#in, "out": track.out,
                "seconds": seconds, "loop": track.r#loop, "volume": track.volume, "scene": matches!(&track.at, TrackAt::Scene { .. }) })
        })
        .collect();
    Ok(json!({
        "revision": p.revision(), "output": output.name, "fps": fps, "w": compiled.film.width, "h": compiled.film.height, "seconds": rounded(length),
        "scenes": scenes, "elements": elements, "audio": tracks, "markers": script.markers,
    }))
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
    let mut all = Vec::new();
    for (placed, moves, is_film) in [(&compiled.placed[i], &compiled.moves[i][0], false), (&compiled.over[i], &compiled.moves[i][1], true)]
    {
        let before = all.len();
        let laid = laid(placed, moves);
        let mut around: Vec<(Matrix, bool)> = Vec::new();
        for Laid { placed, moves, parent } in &laid {
            let (element, r) = (&placed.element, placed.rect);
            let state = {
                let node = Node { base: moves.state, tweens: moves.tweens.clone(), ..bare() };
                node.at(t)
            };
            let origin = element.origin.unwrap_or((r.w / 2.0, r.h / 2.0));
            let (outer, is_seen) = parent.map_or((Matrix::default(), true), |parent| around[parent]);
            let m = Matrix::concat(&outer, &turned((r.x + origin.0, r.y + origin.1), &state));
            let shows = t >= moves.window.0 - 1e-6 && t < moves.window.1 - 1e-6 && placed.item.is_none_or(|(from, to)| t >= from && t < to);
            let is_seen = is_seen && shows && state.opacity > 0.0;
            around.push((m, is_seen));
            let id = placed.id.as_str();
            all.push(json!({
                "id": id, "kind": element.kind.name(), "source": if is_film { "film" } else if own.contains(id) { "scene" } else { "layout" },
                "parent": parent.map(|parent| parent + before), "x": r.x, "y": r.y, "w": r.w, "h": r.h, "seen": is_seen, "opacity": state.opacity, "state": state,
                "matrix": [m.scale_x(), m.skew_y(), m.skew_x(), m.scale_y(), m.translate_x(), m.translate_y()],
                "free": parent.is_none_or(|parent| !arranges(&laid[parent].placed.element)), "rotation": element.rotation.unwrap_or(0.0),
                "field": element.field, "style": element.style, "src": element.src, "text": words(placed),
            }));
        }
    }
    let fields = scene.fields.iter().filter_map(|(name, field)| match field {
        Field::Text(text) => Some((name.clone(), json!(text))),
        Field::Rows(_) => None,
    });
    let fields: Map<String, Value> = fields.collect();
    Ok(json!({ "revision": p.revision(), "scene": scene.id, "fields": fields, "elements": all }))
}

fn bare() -> Node {
    let shape = Shape::Group { children: Vec::new() };
    Node { shape, x: 0.0, y: 0.0, w: 0.0, h: 0.0, origin: (0.0, 0.0), clip: None, drop: None, base: State::default(), tweens: Vec::new() }
}

/// A small picture of a file of the project, or how loud it is over its length.
pub fn thumb(dir: &Path, src: &str, seconds: f64, width: usize) -> Result<Vec<u8>> {
    files::thumb(&source(dir, src)?, seconds, width)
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
        "main": rounded(heard.main), "speech": speech, "tempo": heard.tempo().map(|bpm| (bpm * 10.0).round() / 10.0), "beats": beats }))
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

fn source(dir: &Path, src: &str) -> Result<PathBuf> {
    let path = dir.join(src);
    ensure!(files::kind_of(&path).is_some() && path.is_file(), "there is no picture, video or sound \"{src}\"");
    Ok(path)
}
