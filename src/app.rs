//! What a project can be asked to do, as JSON in and out. The command line, MCP and the editor all go through here.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Map, Value};

use crate::project::check::{Finding, Severity};
use crate::project::film::{self, Export, Refused, JOST};
use crate::project::format::{Field, Kind};
use crate::project::history::{Author, EditError, Entry, Store};
use crate::project::layout::Placed;
use crate::project::ops::Op;
use crate::project::variant::{self, Output};
use crate::project::{review, Project};

pub const GUIDE: &str = include_str!("project/guide.md");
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

/// An error as an answer that a program can read.
pub fn failure(e: &anyhow::Error) -> Value {
    if let Some(edit) = e.downcast_ref::<EditError>() {
        let mut told = serde_json::to_value(edit).unwrap_or_default();
        told["message"] = json!(edit.to_string());
        return told;
    }
    if let Some(Refused(found)) = e.downcast_ref::<Refused>() {
        return json!({ "error": "invalid_film", "details": found, "message": e.to_string() });
    }
    json!({ "error": "failed", "message": format!("{e:#}") })
}

/// Makes a small film to start from in an empty or new folder.
pub fn create(dir: &Path) -> Result<Value> {
    let is_free = std::fs::read_dir(dir).map_or(true, |mut entries| entries.next().is_none());
    ensure!(is_free, "{}: the folder is not empty", dir.display());
    std::fs::create_dir_all(dir.join("assets")).with_context(|| dir.display().to_string())?;
    let license = include_bytes!("../tests/fixtures/fonts/OFL.txt");
    let files = STARTER.iter().map(|(name, text)| (*name, text.as_bytes()));
    for (name, content) in
        files.chain([("assets/Jost.ttf", JOST), ("assets/Jost-OFL.txt", license), (".gitignore", b".agentframes/\nout/\n")])
    {
        std::fs::write(dir.join(name), content).with_context(|| dir.join(name).display().to_string())?;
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
        let keep = ["id", "layout", "length", "only", "fields"];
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
        layouts.insert(name.clone(), json!({ "formats": layout["formats"], "elements": ids }));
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
    let entry = store.edit(base, author, ops)?;
    after(&store, &entry)
}

pub fn undo(dir: &Path, seq: u64, author: Author) -> Result<Value> {
    let store = Store::open(dir)?;
    let entry = store.undo(seq, author)?;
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

pub fn sheet(dir: &Path, output: Option<&str>, png: &Path) -> Result<Value> {
    let p = open(dir)?;
    let output = film::output(&p, output)?;
    film::sheet(&p, &output, png)?;
    Ok(json!({ "revision": p.revision(), "output": output.name, "file": png }))
}

/// The picture at a time, or the contact sheet, as a JPEG for a reader that takes no files.
pub fn picture(dir: &Path, output: Option<&str>, time: Option<f64>, width: usize) -> Result<Vec<u8>> {
    let p = open(dir)?;
    let output = film::output(&p, output)?;
    let Some(time) = time else {
        let folder = p.dir.join(".agentframes/cache/frames");
        std::fs::create_dir_all(&folder).with_context(|| folder.display().to_string())?;
        let png = folder.join(format!("sheet-{}.png", std::process::id()));
        let drawn = film::sheet(&p, &output, &png).and_then(|()| std::fs::read(&png).context("the contact sheet"));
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
    let p = open(dir)?;
    let outputs = chosen(&p, output)?;
    let found = review::check(&p, &outputs);
    if review::has_errors(&found) {
        bail!(Refused(found));
    }
    let into: PathBuf = into.map_or_else(|| p.dir.join("out"), Path::to_path_buf);
    let mut films = Vec::new();
    let mut later: Vec<Finding> = Vec::new();
    let frames =
        |output: &Output| film::compiled(&p, output).0.map_or(0, |c| c.film.scenes.iter().map(|scene| scene.frames).sum::<usize>());
    let total = outputs.iter().map(frames).sum();
    let done = AtomicUsize::new(0);
    for output in &outputs {
        let tell = |more: usize| told(Progress { output: &output.name, done: done.fetch_add(more, Ordering::Relaxed) + more, total });
        tell(0);
        let file = into.join(format!("{}.mp4", output.name));
        let (report, found) = film::export(&p, output, &file, how, &tell)?;
        let cached = report.scenes.iter().filter(|scene| scene.cached).count();
        let took = rounded(report.seconds);
        films.push(json!({ "output": output.name, "file": file, "frames": report.frames, "took": took, "scenes": report.scenes.len(), "cached": cached }));
        later.extend(found.into_iter().filter(|finding| !later.contains(finding)).collect::<Vec<_>>());
    }
    Ok(json!({ "revision": p.revision(), "films": films, "findings": later }))
}

/// The changes after a revision, or the last ones, oldest first.
pub fn history(dir: &Path, since: Option<&str>) -> Result<Value> {
    let store = Store::open(dir)?;
    let entries = match since {
        Some(revision) => store.since(revision)?,
        None => store.recent(50)?,
    };
    let told = |entry: &Entry| {
        let Entry { seq, revision, author, at, ops, touched, undoes, .. } = entry;
        json!({ "seq": seq, "revision": revision, "author": author, "at": at, "ops": ops, "touched": touched, "undoes": undoes })
    };
    Ok(json!({ "revision": store.project()?.revision(), "changes": entries.iter().map(told).collect::<Vec<_>>() }))
}

/// Where everything in one scene is, for pointing at it in the picture.
pub fn boxes(dir: &Path, output: Option<&str>, scene: &str) -> Result<Value> {
    let p = open(dir)?;
    let output = film::output(&p, output)?;
    let (compiled, found) = film::compiled(&p, &output);
    let compiled = compiled.ok_or(Refused(found))?;
    let i = compiled
        .scenes
        .iter()
        .position(|time| time.id == scene)
        .with_context(|| format!("there is no scene \"{scene}\" in {}", output.name))?;
    let (script, _) = p.typed(&output).map_err(Refused)?;
    let mut all = Vec::new();
    flat(&compiled.placed[i], &mut all);
    let fields: Map<String, Value> = script.scenes[i]
        .fields
        .iter()
        .filter_map(|(name, field)| match field {
            Field::Text(text) => Some((name.clone(), json!(text))),
            Field::Rows(_) => None,
        })
        .collect();
    Ok(json!({ "revision": p.revision(), "scene": scene, "fields": fields, "elements": all }))
}

fn flat(placed: &[Placed], all: &mut Vec<Value>) {
    for element in placed {
        let own = &element.element;
        let (r, kind) = (element.rect, own.kind.name());
        let mut told =
            json!({ "id": element.id, "kind": kind, "x": r.x, "y": r.y, "w": r.w, "h": r.h, "field": own.field, "style": own.style });
        if own.kind == Kind::Text {
            told["text"] = json!(element.lines.iter().flat_map(|line| &line.spans).map(|span| span.text.as_str()).collect::<String>());
        }
        all.push(told);
        flat(&element.children, all);
    }
}
