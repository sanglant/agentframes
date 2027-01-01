//! Templates: films in the library from which others begin. A template is a whole film, so it can be opened and changed like one.
//! It is copied into a new film and not linked, as a style is.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};

use super::check::Severity;
use super::media::{part_of, save as write_text};
use super::variant::{self, Names, Output};
use super::{files, film, grow, library, review, skills, Project};
use crate::system;

/// What the template is for, in the words of the person.
const ABOUT: &str = "about.md";
const FILM: [&str; 2] = ["script.json", "template.json"];

pub fn folder() -> PathBuf {
    library::home().join("templates")
}

fn place(name: &str) -> Result<PathBuf> {
    ensure!(library::is_title(name), "\"{name}\" cannot be the name of a template");
    Ok(folder().join(name))
}

fn names() -> Vec<String> {
    library::titles(&folder(), |name| Some(name).filter(|name| place(name).is_ok_and(|place| place.join(FILM[0]).is_file())))
}

pub fn open(name: &str) -> Result<Project> {
    let place = place(name)?;
    ensure!(place.join(FILM[0]).is_file(), "there is no template \"{name}\"; there are: {}", names().join(", "));
    Project::open(&place).with_context(|| format!("the template \"{name}\" cannot be read"))
}

/// All templates, with what one needs to choose. One that cannot be read says why.
pub fn list() -> Vec<Value> {
    let tell = |name: &String| {
        let p = match open(name) {
            Ok(p) => p,
            Err(e) => return json!({ "name": name, "trouble": format!("{e:#}") }),
        };
        let about = std::fs::read_to_string(p.dir.join(ABOUT)).ok().map(|text| text.trim().to_string());
        let keys = |value: &Value| value.as_object().map(|map| map.keys().cloned().collect::<Vec<_>>()).unwrap_or_default();
        let formats = p.script["formats"].as_array().into_iter().flatten();
        let formats: Vec<String> =
            formats.map(|format| format!("{} {}x{}", format["name"].as_str().unwrap_or_default(), format["w"], format["h"])).collect();
        json!({ "name": name, "about": about, "formats": formats, "languages": p.script["languages"], "layouts": keys(&p.template["layouts"]), "colors": p.template["tokens"]["colors"] })
    };
    names().iter().map(tell).collect()
}

/// What a template was asked to hold, for when it is saved again without saying so.
const CHOICE: &str = ".scenes.json";
/// Where templates go that were replaced.
const BEFORE: &str = ".before";

/// Keeps a film as a template: how it looks, what lies over the whole of it, its music, and these scenes. Without `scenes` it is the
/// first one of every layout, so that each layout shows how it is filled, without its clips. One that is replaced is kept beside.
pub fn save(p: &Project, name: &str, about: Option<&str>, scenes: &[String], may_replace: bool) -> Result<Value> {
    // On some systems other letters would be another folder, and the person would have two of them.
    let name = names().into_iter().find(|known| known.to_lowercase() == name.to_lowercase()).unwrap_or_else(|| name.into());
    let to = place(&name)?;
    ensure!(may_replace || !to.exists(), "there is a template \"{name}\" already");
    let is_itself = to.exists() && system::full(&to).is_ok_and(|to| system::full(&p.dir).is_ok_and(|own| own == to));
    ensure!(!is_itself, "this film is the template \"{name}\" itself, and has every change already");
    let mut scenes = scenes.to_vec();
    if scenes.is_empty() {
        let chosen = std::fs::read_to_string(to.join(CHOICE)).ok().and_then(|text| serde_json::from_str::<Vec<String>>(&text).ok());
        scenes = chosen.unwrap_or_default();
        scenes.retain(|scene| p.script["scenes"].as_array().into_iter().flatten().any(|own| own["id"] == **scene));
    }
    let (kept, left_out) = trimmed(p, &scenes)?;
    let part = part_of(&folder().join(".new"), "");
    let made = (|| {
        copy(&kept, &part)?;
        if !scenes.is_empty() {
            write_text(&part.join(CHOICE), &format!("{}\n", json!(scenes)))?;
        }
        match about.map(str::trim).filter(|about| !about.is_empty()) {
            Some(about) => write_text(&part.join(ABOUT), &format!("{about}\n"))?,
            None if to.join(ABOUT).is_file() => drop(std::fs::copy(to.join(ABOUT), part.join(ABOUT))?),
            None => {}
        }
        let new = Project::open(&part)?;
        let found = review::check(&new, &variant::outputs(&new.script)?);
        let errors: Vec<String> = found.into_iter().filter(|found| found.severity == Severity::Error).map(|found| found.message).collect();
        ensure!(errors.is_empty(), "the film cannot be a template like this; correct it, or choose other `scenes`: {}", errors.join("; "));
        // Checking leaves a cache.
        let _ = std::fs::remove_dir_all(part.join(".agentframes"));
        if !to.exists() {
            system::rename(&part, &to)?;
            return Ok(None);
        }
        // Somebody may have worked in it as in any film, so nothing of it is thrown away.
        let folder = folder().join(BEFORE);
        std::fs::create_dir_all(&folder).with_context(|| folder.display().to_string())?;
        let before = (1..).map(|n| folder.join(format!("{name} {n}"))).find(|place| !place.exists()).context("a free name")?;
        system::rename(&to, &before)?;
        if let Err(e) = system::rename(&part, &to) {
            let _ = system::rename(&before, &to);
            return Err(e.into());
        }
        Ok(Some(before))
    })();
    let _ = std::fs::remove_dir_all(&part);
    let before = made?;
    let p = open(&name)?;
    let bytes: u64 = used(&p)?.iter().filter_map(|file| std::fs::metadata(p.dir.join(file)).ok()).map(|file| file.len()).sum();
    let ids: Vec<&Value> = p.script["scenes"].as_array().into_iter().flatten().map(|scene| &scene["id"]).collect();
    let mut told = json!({ "name": name, "folder": p.dir, "scenes": ids, "left_out": left_out, "bytes": bytes });
    if let Some(before) = before {
        told["before"] = json!(before);
    }
    Ok(told)
}

/// Puts the files of a template into the folder of a new film. A file that is there already and another one stops it before anything
/// is written.
pub fn begin(name: &str, dir: &Path) -> Result<()> {
    let p = open(name)?;
    for file in used(&p)? {
        let own = dir.join(&file);
        if own.exists() {
            let is_same = std::fs::read(&own)? == std::fs::read(p.dir.join(&file))?;
            ensure!(is_same, "{}: there is another file of this name already", own.display());
        }
    }
    copy(&p, dir)
}

fn copy(p: &Project, to: &Path) -> Result<()> {
    for file in used(p)? {
        let (from, to) = (p.dir.join(&file), to.join(&file));
        if to.exists() {
            continue;
        }
        let folder = to.parent().context("a file lies in a folder")?;
        std::fs::create_dir_all(folder).with_context(|| folder.display().to_string())?;
        std::fs::copy(&from, &to).with_context(|| from.display().to_string())?;
    }
    std::fs::create_dir_all(to)?;
    for (name, value) in FILM.iter().zip([&p.script, &p.template]) {
        write_text(&to.join(name), &format!("{value:#}\n"))?;
    }
    Ok(())
}

/// The files in the film's folder that it names, with what is written about them. Those of the library stay there.
fn used(p: &Project) -> Result<BTreeSet<String>> {
    fn walk(p: &Project, value: &Value, is_timings: bool, into: &mut BTreeSet<String>) -> Result<()> {
        match value {
            Value::Array(items) => items.iter().try_for_each(|item| walk(p, item, is_timings, into)),
            Value::Object(map) => map.iter().try_for_each(|(key, value)| walk(p, value, is_timings || key == "timings", into)),
            Value::String(text) => {
                let path = Path::new(text);
                // Any text may look like the name of a file that is none of the film's.
                if library::name(text).is_some() || files::kind_of(path).is_none() && !is_timings || !p.dir.join(path).is_file() {
                    return Ok(());
                }
                let is_inside = path.components().all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
                ensure!(is_inside, "\"{text}\" lies outside of the film, so others cannot have it; import it into the film first");
                into.insert(text.clone());
                let license =
                    (files::kind_of(path) == Some("font")).then(|| text.rsplit_once('.').map(|(stem, _)| format!("{stem}-OFL.txt")));
                let beside = [Some(format!("{text}.md")), license.flatten()].into_iter().flatten();
                into.extend(beside.filter(|file| p.dir.join(file).is_file()));
                Ok(())
            }
            _ => Ok(()),
        }
    }
    let mut all = BTreeSet::new();
    walk(p, &p.script, false, &mut all)?;
    walk(p, &p.template, false, &mut all)?;
    Ok(all)
}

/// Every layout that a scene has in some variant.
fn layouts(scene: &Value) -> Vec<String> {
    match &scene["layout"] {
        Value::String(name) => vec![name.clone()],
        Value::Object(choices) => choices.values().filter_map(|name| name.as_str().map(String::from)).collect(),
        _ => vec![String::new()],
    }
}

/// A voice as a plan. One that only its word times tell gets its text from them.
fn planned(p: &Project, outputs: &[Output], choice: Option<&str>, scene: &str, voice: &Value) -> Value {
    let is_told = !voice["text"].is_null() || !voice["made_from"].is_null();
    let said = || {
        let output =
            outputs.iter().find(|output| choice.is_none_or(|key| key == "*" || key.split('+').any(|part| part == output.language)))?;
        let voices = &film::compiled(p, output).0?.voices;
        Some(voices.iter().find(|voice| voice.scene == scene)?.spoken.text.clone())
    };
    let mut voice = voice.clone();
    if let Some(text) = (!is_told && voice.is_object()).then(said).flatten().filter(|text| !text.is_empty()) {
        voice["text"] = json!(text);
    }
    grow::planned(&voice)
}

/// Takes away what hangs on a clip, such as a text on a wall in it, and tells the ids.
fn unclipped(value: &mut Value, lost: &mut Vec<String>) {
    // In effects and masks `clip` is a number.
    let hangs = |value: &Value| value.get("clip").is_some_and(|clip| !clip.is_number());
    match value {
        Value::Array(items) => {
            items.retain(|item| {
                // An element of a scene lies in `element`, beside what it stands after.
                let own = item.get("element").unwrap_or(item);
                let is_lost = own.as_object().is_some_and(|own| own.values().any(hangs));
                lost.extend(own["id"].as_str().filter(|_| is_lost).map(String::from));
                !is_lost
            });
            for item in items.iter_mut().filter_map(Value::as_object_mut) {
                if item.get("after").is_some_and(|after| lost.iter().any(|id| after == id)) {
                    item.shift_remove("after");
                }
            }
            items.iter_mut().for_each(|item| unclipped(item, lost));
        }
        Value::Object(map) => {
            map.retain(|_, value| !hangs(value));
            map.values_mut().for_each(|value| unclipped(value, lost));
        }
        _ => {}
    }
}

/// The film without what belongs to it alone: its brief, the other scenes, recorded voices, and what has a second of this film. Also
/// the elements and sounds that were left out, by id.
fn trimmed(p: &Project, wanted: &[String]) -> Result<(Project, Value)> {
    let all: Vec<&Value> = p.script["scenes"].as_array().into_iter().flatten().collect();
    let id = |scene: &Value| scene["id"].as_str().unwrap_or_default().to_string();
    if let Some(lost) = wanted.iter().find(|name| !all.iter().any(|scene| id(scene) == **name)) {
        bail!("there is no scene \"{lost}\"; there are: {}", all.iter().map(|scene| id(scene)).collect::<Vec<_>>().join(", "));
    }
    let mut shown = BTreeSet::new();
    // Every scene is asked, so that the layouts of one that stays count for those after it.
    let is_kept = |scene: &&&Value| {
        if wanted.is_empty() {
            layouts(scene).into_iter().filter(|name| shown.insert(name.clone())).count() > 0
        } else {
            wanted.contains(&id(scene))
        }
    };
    let scenes: Vec<Value> = all.iter().filter(is_kept).map(|scene| (**scene).clone()).collect();
    let kept: BTreeSet<String> = scenes.iter().map(id).collect();
    let (names, outputs) = (Names::of(&p.script)?, variant::outputs(&p.script)?);

    let (mut new, mut pinned) = (p.clone(), Vec::new());
    let script = new.script.as_object_mut().context("a script is an object")?;
    ["brief", "markers"].into_iter().for_each(|key| drop(script.shift_remove(key)));
    script.insert("scenes".into(), Value::Array(scenes));
    for scene in new.script["scenes"].as_array_mut().into_iter().flatten().filter_map(Value::as_object_mut) {
        scene.shift_remove("note");
        if wanted.is_empty() {
            // An example shows how a layout is filled. Its recordings are of this film, and large.
            scene.shift_remove("clips");
            let mut lost = Vec::new();
            for key in ["elements", "overrides"] {
                scene.get_mut(key).into_iter().for_each(|value| unclipped(value, &mut lost));
            }
            pinned.extend(lost.into_iter().map(|element| format!("{}/{element}", scene["id"].as_str().unwrap_or_default())));
        }
        let id = scene["id"].as_str().unwrap_or_default().to_string();
        let Some(voice) = scene.get_mut("voice") else { continue };
        match voice.as_object_mut() {
            Some(choices) if names.is_choice(choices) => {
                choices.iter_mut().for_each(|(key, voice)| *voice = planned(p, &outputs, Some(key), &id, voice))
            }
            _ => *voice = planned(p, &outputs, None, &id, voice),
        }
    }
    // Asked for by index, a list that is not there would be written as `null`.
    fn list<'a>(script: &'a mut Value, at: &str) -> Option<&'a mut Vec<Value>> {
        script.pointer_mut(at)?.as_array_mut()
    }
    /// Keeps some, and tells the ids of the others.
    fn taken(list: &mut Vec<Value>, stays: &dyn Fn(&Value) -> bool) -> Vec<String> {
        let lost = list.iter().filter(|one| !stays(one)).filter_map(|one| one["id"].as_str().map(String::from)).collect();
        list.retain(stays);
        lost
    }
    let mut timed = Vec::new();
    let is_start = |value: &Value| value.is_null() || value.as_f64() == Some(0.0);
    if let Some(elements) = list(&mut new.script, "/elements") {
        timed = taken(elements, &|element| is_start(&element["from"]) && element["to"].is_null());
    }
    let mut sounds = Vec::new();
    if let Some(tracks) = list(&mut new.script, "/audio") {
        let is_lost = |at: &Value| at["scene"].as_str().is_some_and(|scene| !kept.contains(scene));
        sounds = taken(tracks, &|track| is_start(&track["at"]) || track["at"]["scene"].is_string() && !is_lost(&track["at"]));
        for track in tracks.iter_mut().filter_map(Value::as_object_mut) {
            if track.get("until").is_some_and(|until| is_lost(until) || until.is_number()) {
                track.shift_remove("until");
            }
        }
    }
    // A skill that came with this film does not come along.
    if let Some(chosen) = list(&mut new.script, "/agent/skills") {
        let own: Vec<String> = skills::list(&p.dir).into_iter().filter(|skill| skill.from == "film").map(|skill| skill.name).collect();
        chosen.retain(|name| !own.iter().any(|own| name == own));
    }
    timed.extend(pinned);
    Ok((new, json!({ "elements": timed, "audio": sounds })))
}
