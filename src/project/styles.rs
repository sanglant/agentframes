//! Styles: how a film looks and sounds, kept in the library under a name, to be used in other films. A style is copied into a film and
//! not linked, so that a film stays whole without the library and does not change when its style does.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Map, Value};

use super::media::save as write_text;
use super::ops::{diff, Op};
use super::read::{Source, Spot};
use super::variant::{Choices, Level, Names, Output};
use super::{files, library, Project};
use crate::system;

/// What a style can have, and where it is in a film.
const TEMPLATE: [&str; 3] = ["tokens", "presets", "rules"];
const SCRIPT: [&str; 4] = ["look", "sound", "master", "motion_blur"];
/// Lists by name in `tokens`.
const TOKENS: [&str; 3] = ["colors", "fonts", "text"];

pub fn folder() -> PathBuf {
    library::home().join("styles")
}

fn file(name: &str) -> Result<PathBuf> {
    let is_fine =
        !name.trim().is_empty() && name.len() <= 100 && !name.contains('/') && system::is_name_in_windows(&format!("{name}.json"));
    ensure!(is_fine && !name.starts_with('.'), "\"{name}\" cannot be the name of a style");
    Ok(folder().join(format!("{name}.json")))
}

fn names() -> Vec<String> {
    let entries = std::fs::read_dir(folder()).into_iter().flatten().flatten().filter_map(|entry| entry.file_name().into_string().ok());
    let mut names: Vec<String> =
        entries.filter_map(|name| name.strip_suffix(".json").map(String::from)).filter(|name| file(name).is_ok()).collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

pub fn read(name: &str) -> Result<Map<String, Value>> {
    let text = std::fs::read_to_string(file(name)?).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => anyhow::anyhow!("there is no style \"{name}\"; there are: {}", names().join(", ")),
        _ => anyhow::anyhow!("the style \"{name}\" cannot be read: {e}"),
    })?;
    let value: Value = serde_json::from_str(system::unmarked(&text)).with_context(|| format!("the style \"{name}\" is no JSON"))?;
    let Value::Object(style) = value else { bail!("the style \"{name}\" must be one JSON object") };
    let is_known = |key: &str| key == "about" || TEMPLATE.contains(&key) || SCRIPT.contains(&key);
    if let Some(key) = style.keys().find(|key| !is_known(key)) {
        bail!("the style \"{name}\" has `{key}`, which is no part of a style: {}", [&TEMPLATE[..], &SCRIPT[..]].concat().join(", "));
    }
    Ok(style)
}

/// All styles, with what one wants to see of each. One that cannot be read says why.
pub fn list() -> Vec<Value> {
    let tell = |name: &String| match read(name) {
        Ok(style) => {
            let tokens = style.get("tokens").cloned().unwrap_or_default();
            let has = |key: &str| style.get(key).is_some_and(|value| !value.is_null());
            json!({ "name": name, "about": style.get("about"), "colors": tokens["colors"], "fonts": tokens["fonts"].as_object().map(|fonts| fonts.keys().collect::<Vec<_>>()),
                "sound": has("sound") || has("master"), "look": has("look") })
        }
        Err(e) => json!({ "name": name, "trouble": format!("{e:#}") }),
    };
    names().iter().map(tell).collect()
}

/// Keeps how one output of a film looks and sounds. Another film has other languages and formats, so every choice is made for it.
pub fn save(p: &Project, output: &Output, name: &str, about: Option<&str>, may_replace: bool) -> Result<()> {
    let file = file(name)?;
    ensure!(may_replace || !file.exists(), "there is a style \"{name}\" already");
    let names = Names::of(&p.script)?;
    let source = Source::new(&output.name);
    let mut choices = Choices { output, names: &names, found: Vec::new() };
    let script = choices.resolve(&p.script, Level::Script, &Spot::root(&source, "script"));
    let template = choices.resolve(&p.template, Level::Template, &Spot::root(&source, "template"));
    let mut style = Map::new();
    if let Some(about) = about.map(str::trim).filter(|about| !about.is_empty()) {
        style.insert("about".into(), json!(about));
    }
    for (root, keys) in [(&template, &TEMPLATE[..]), (&script, &SCRIPT[..])] {
        // `master: null` says that levels stay as they are, which is a part of how a film sounds.
        let kept = keys.iter().filter_map(|key| Some((key.to_string(), root.get(*key)?.clone())));
        style.extend(kept);
    }
    for (font, src) in fonts(style.get_mut("tokens")) {
        if library::name(src).is_some() {
            continue;
        }
        let path = p.dir.join(&*src);
        let own = path.file_name().and_then(|name| name.to_str()).with_context(|| format!("the font \"{font}\" has no file"))?.to_string();
        let content = std::fs::File::open(&path).with_context(|| format!("the font \"{font}\", {src}"))?;
        *src = files::import(&p.dir, &own, content, Some("fonts"))?.src;
    }
    std::fs::create_dir_all(folder()).with_context(|| folder().display().to_string())?;
    write_text(&file, &format!("{:#}\n", Value::Object(style)))
}

/// The fonts of `tokens` by name, each with the place where its file is written.
fn fonts(tokens: Option<&mut Value>) -> Vec<(String, &mut String)> {
    let mut all = Vec::new();
    for (name, font) in tokens.and_then(|tokens| tokens.get_mut("fonts")?.as_object_mut()).into_iter().flatten() {
        let src = if font.is_object() { font.get_mut("src") } else { Some(font) };
        if let Some(Value::String(src)) = src {
            all.push((name.clone(), src));
        }
    }
    all
}

/// The operations that give a film a style. What both have is replaced, what only the film has stays. To be tried, the fonts stay in
/// the library; to be kept, they are copied into the film.
pub fn ops(p: &Project, name: &str, is_tried: bool) -> Result<Vec<Op>> {
    let mut style = read(name)?;
    for (font, src) in fonts(style.get_mut("tokens")) {
        let path = library::path(&p.dir, src)?;
        let own = path.file_name().and_then(|name| name.to_str()).with_context(|| format!("the font \"{font}\" has no file"))?.to_string();
        if is_tried {
            // A film that took the style has the same font in its own folder.
            let there = format!("assets/{own}");
            let content = |path: &Path| std::fs::read(path).ok();
            if content(&path).is_some_and(|font| content(&p.dir.join(&there)) == Some(font)) {
                *src = there;
            }
            continue;
        }
        let content = std::fs::File::open(&path).with_context(|| format!("the font \"{font}\" of the style, {src}"))?;
        *src = files::import(&p.dir, &own, content, None)?.src;
    }
    let mut new = p.clone();
    for key in SCRIPT {
        if let Some(value) = style.remove(key) {
            new.script[key] = value;
        }
    }
    if let Some(rules) = style.remove("rules") {
        new.template["rules"] = rules;
    }
    let mut tokens = style.remove("tokens").unwrap_or_default();
    if let Some(first) = p.script["formats"][0]["name"].as_str() {
        keep_sizes(&mut tokens["text"], &p.template["tokens"]["text"], first);
    }
    for key in TOKENS {
        blend(&mut new.template["tokens"], key, tokens[key].take());
    }
    let mut presets = style.remove("presets").unwrap_or_default();
    if let Some(presets) = presets.as_object_mut() {
        // One that does not know what the film's motions tell it would leave the film without a picture.
        let mut used = BTreeMap::new();
        [&p.script, &p.template].into_iter().for_each(|root| told_to_presets(root, &mut used));
        presets
            .retain(|name, preset| used.get(name.as_str()).is_none_or(|told| told.iter().all(|name| preset["params"].get(name).is_some())));
    }
    blend(&mut new.template, "presets", presets);
    Ok(diff(p, &new))
}

/// Texts that have another size in every format keep that, as much larger or smaller as the style makes them in the first one.
fn keep_sizes(new: &mut Value, old: &Value, first: &str) {
    for (name, text) in new.as_object_mut().into_iter().flatten() {
        let (Some(size), Some(sizes)) = (text["size"].as_f64(), old[name]["size"].as_object()) else { continue };
        let Some(usual) = sizes.get(first).or_else(|| sizes.get("*")).or_else(|| sizes.values().next()).and_then(Value::as_f64) else {
            continue;
        };
        if usual <= 0.0 || !sizes.values().all(Value::is_number) {
            continue;
        }
        let scaled = |old: &Value| {
            let new = (old.as_f64().unwrap_or(usual) * size / usual * 100.0).round() / 100.0;
            if size == usual {
                old.clone()
            } else {
                json!(new)
            }
        };
        text["size"] = sizes.iter().map(|(key, old)| (key.clone(), scaled(old))).collect();
    }
}

/// Which parameters the motions of a film give to each preset.
fn told_to_presets<'v>(value: &'v Value, used: &mut BTreeMap<&'v str, BTreeSet<&'v str>>) {
    match value {
        Value::Array(items) => items.iter().for_each(|item| told_to_presets(item, used)),
        Value::Object(map) => {
            if let (Some(preset), Some(with)) = (map.get("preset").and_then(Value::as_str), map.get("with").and_then(Value::as_object)) {
                used.entry(preset).or_default().extend(with.keys().map(String::as_str));
            }
            map.values().for_each(|value| told_to_presets(value, used));
        }
        _ => {}
    }
}

/// Puts entries by name into those that are there.
fn blend(into: &mut Value, key: &str, from: Value) {
    let Value::Object(from) = from else { return };
    if from.is_empty() {
        return;
    }
    let to = &mut into[key];
    match to {
        Value::Object(to) => to.extend(from),
        to => *to = Value::Object(from),
    }
}
