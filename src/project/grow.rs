//! Adds a language or a format to a film, with first values to correct for everything that differs by variant.

use anyhow::{ensure, Context, Result};
use serde_json::{json, Map, Value};

use super::ops::{diff, Op};
use super::variant::{self, Level, Names};
use super::Project;
use crate::platform::{self, Platform};

/// The operations that add a language. Texts that differ by language start as copies of `from`, or of the first language, and
/// a voice starts as a plan of the same text: nobody has spoken it in the new language.
pub fn language(p: &Project, name: &str, from: Option<&str>) -> Result<Vec<Op>> {
    let names = Names::of(&p.script)?;
    let from = known(&names.languages, from, "language")?;
    let mut new = p.clone();
    push(&mut new.script, "languages", json!(name))?;
    outputs(&mut new.script, p, |output| (output.language == from).then(|| rename(&output.name, &from, name)))?;
    Names::of(&new.script)?;

    let all = &names.languages;
    for scene in new.script["scenes"].as_array_mut().into_iter().flatten() {
        let Some(voice) = scene.get_mut("voice").filter(|voice| voice.is_object()) else { continue };
        let is_choice = voice.as_object().is_some_and(|map| names.is_choice(map));
        if !is_choice {
            let old = voice.take();
            *voice = Value::Object(all.iter().map(|language| (language.clone(), old.clone())).collect());
        }
    }
    let mut copy = |map: &mut Map<String, Value>, _: Level, path: &[String]| {
        if !names.is_choice(map) {
            return;
        }
        let added: Vec<(String, Value)> = map
            .iter()
            .filter(|(key, _)| key.split('+').any(|part| part == from))
            .map(|(key, value)| {
                let is_voice = path.len() == 3 && path[2] == "voice";
                (rename_part(key, &from, name), if is_voice { planned(value) } else { value.clone() })
            })
            .collect();
        for (key, value) in added {
            map.entry(key).or_insert(value);
        }
    };
    each_object(&mut new.script, Level::Script, &mut Vec::new(), &names, &mut copy);
    each_object(&mut new.template, Level::Template, &mut Vec::new(), &names, &mut copy);
    Ok(diff(p, &new))
}

/// The voice as a plan: its text, without the recording and what belongs to it.
fn planned(voice: &Value) -> Value {
    let Some(text) = voice.get("text").or_else(|| voice.get("made_from")) else { return voice.clone() };
    let kept = ["lead", "tail"].into_iter().filter_map(|key| Some((key.to_string(), voice.get(key)?.clone())));
    Value::Object([("text".to_string(), text.clone())].into_iter().chain(kept).collect())
}

/// The operations that add a format of this size. Everything placed for `from`, or for the first format, gets a first place in
/// the new one: what filled the width still does, pictures keep their shape, small things keep their size.
///
/// For `platforms` everything but what fills the picture goes into the part that their apps leave free.
pub fn format(p: &Project, name: &str, (w, h): (usize, usize), from: Option<&str>, platforms: &[Platform]) -> Result<Vec<Op>> {
    let names = Names::of(&p.script)?;
    let from = known(&names.formats, from, "format")?;
    let size = |format: &Value| Some((format["w"].as_f64()?, format["h"].as_f64()?));
    let old = p.script["formats"].as_array().into_iter().flatten().find(|format| format["name"] == from.as_str());
    let old = old.and_then(size).with_context(|| format!("the format \"{from}\" has no size"))?;
    let mut new = p.clone();
    let mut added = json!({ "name": name, "w": w, "h": h });
    if !platforms.is_empty() {
        ensure!(platform::fits((w, h)), "{w}x{h} is not upright 9:16, as these platforms show it; use 1080x1920");
        added["platforms"] = json!(platforms);
    }
    push(&mut new.script, "formats", added)?;
    outputs(&mut new.script, p, |output| (output.format == from).then(|| rename(&output.name, &from, name)))?;
    Names::of(&new.script)?;

    let free = (!platforms.is_empty()).then(|| {
        let [x, y, wide, high] = platform::free(platforms);
        [x * w as f64, y * h as f64, wide * w as f64, high * h as f64]
    });
    let frame = Frame { names: &names, from: &from, name, old, new: (w as f64, h as f64), free };
    for layout in new.template["layouts"].as_object_mut().into_iter().flat_map(|layouts| layouts.values_mut()) {
        if let Some(formats) = layout["formats"].as_array_mut().filter(|formats| formats.iter().any(|format| *format == from.as_str())) {
            formats.push(json!(name));
        }
        frame.elements(&mut layout["elements"]);
    }
    frame.elements(&mut new.script["elements"]);
    for scene in new.script["scenes"].as_array_mut().into_iter().flatten() {
        frame.elements(&mut scene["elements"]);
        for change in scene["overrides"].as_object_mut().into_iter().flat_map(|changes| changes.values_mut()) {
            frame.element(change);
        }
    }
    // Indexing puts a null where there was nothing.
    for root in [&mut new.script, &mut new.template] {
        without_nulls(root, if root.get("scenes").is_some() { &p.script } else { &p.template });
    }
    Ok(diff(p, &new))
}

/// Takes away the keys that only came into being by looking at them.
fn without_nulls(new: &mut Value, old: &Value) {
    match new {
        Value::Object(map) => {
            map.retain(|key, value| !value.is_null() || old.get(key).is_some());
            map.iter_mut().for_each(|(key, value)| without_nulls(value, old.get(key).unwrap_or(&Value::Null)));
        }
        Value::Array(items) => {
            items.iter_mut().enumerate().for_each(|(i, item)| without_nulls(item, old.get(i).unwrap_or(&Value::Null)));
        }
        _ => {}
    }
}

fn known(names: &[String], from: Option<&str>, what: &str) -> Result<String> {
    let first = names.first().context("a film has at least one of each")?;
    let from = from.unwrap_or(first);
    ensure!(names.iter().any(|name| name == from), "there is no {what} \"{from}\"; the film has {}", names.join(", "));
    Ok(from.into())
}

fn push(script: &mut Value, key: &str, value: Value) -> Result<()> {
    script.get_mut(key).and_then(Value::as_array_mut).with_context(|| format!("`{key}` must be a list"))?.push(value);
    Ok(())
}

fn outputs(script: &mut Value, p: &Project, make: impl Fn(&variant::Output) -> Option<String>) -> Result<()> {
    let added: Vec<String> = variant::outputs(&p.script)?.iter().filter_map(make).collect();
    added.into_iter().try_for_each(|output| push(script, "outputs", json!(output)))
}

fn rename(output: &str, from: &str, to: &str) -> String {
    output.split('-').map(|part| if part == from { to } else { part }).collect::<Vec<_>>().join("-")
}

fn rename_part(key: &str, from: &str, to: &str) -> String {
    key.split('+').map(|part| if part == from { to } else { part }).collect::<Vec<_>>().join("+")
}

/// Calls `f` with every object that could be a choice between variants, outermost first, and its path.
fn each_object(
    value: &mut Value,
    level: Level,
    path: &mut Vec<String>,
    names: &Names,
    f: &mut dyn FnMut(&mut Map<String, Value>, Level, &[String]),
) {
    match value {
        Value::Array(items) => {
            for (i, item) in items.iter_mut().enumerate() {
                path.push(i.to_string());
                each_object(item, level.item(), path, names, f);
                path.pop();
            }
        }
        Value::Object(map) => {
            if !level.is_named() {
                f(map, level, &path.iter().skip(1).cloned().collect::<Vec<_>>());
            }
            let is_choice = !level.is_named() && names.is_choice(map);
            for (key, value) in map.iter_mut() {
                path.push(key.clone());
                each_object(value, if is_choice { level } else { level.inside(key) }, path, names, f);
                path.pop();
            }
        }
        _ => {}
    }
}

/// What a new format is made from. Sizes are those of the picture, or of the group around an element.
struct Frame<'a> {
    names: &'a Names,
    from: &'a str,
    name: &'a str,
    old: (f64, f64),
    new: (f64, f64),
    /// The part of the picture into which goes what does not fill it.
    free: Option<[f64; 4]>,
}

impl Frame<'_> {
    fn elements(&self, list: &mut Value) {
        for item in list.as_array_mut().into_iter().flatten() {
            let is_extra = item.get("id").is_none() && item.get("element").is_some();
            self.element(if is_extra { &mut item["element"] } else { item });
        }
    }

    /// The number that a property has in the format the new one is made from.
    fn number(&self, element: &Value, key: &str) -> Option<f64> {
        let value = element.get(key)?;
        let Some(map) = value.as_object().filter(|map| self.names.is_choice(map)) else { return value.as_f64() };
        map.get(self.from).or_else(|| map.get("*")).and_then(Value::as_f64)
    }

    fn element(&self, element: &mut Value) {
        if !element.is_object() {
            return;
        }
        let [x, y, w, h] = ["x", "y", "w", "h"].map(|key| self.number(element, key));
        if let Some([left, top, wide, high]) = self.free {
            // What fills the picture is a background, and so is a recording that is as wide as it.
            let fills = |side: Option<f64>, old: f64| side.is_none_or(|side| side >= old * 0.95);
            let kind = element["kind"].as_str().unwrap_or_default();
            let is_ground = kind != "text" && fills(w, self.old.0) && fills(h, self.old.1);
            let inside = Frame { new: if is_ground { self.new } else { (wide, high) }, free: None, ..*self };
            return inside.put(element, [x, y, w, h], if is_ground { (0.0, 0.0) } else { (left, top) });
        }
        self.put(element, [x, y, w, h], (0.0, 0.0));
    }

    fn put(&self, element: &mut Value, [x, y, w, h]: [Option<f64>; 4], corner: (f64, f64)) {
        let (mut left, mut wide) = along(x, w, self.old.0, self.new.0);
        let (mut top, mut high) = along(y, h, self.old.1, self.new.1);
        let kind = element["kind"].as_str().unwrap_or_default().to_string();
        if let (true, Some(w), Some(h)) = (["image", "svg", "video", "clip"].contains(&kind.as_str()), w, h) {
            // The side that has to shrink more decides, so that the whole picture stays in sight.
            let share = (self.new.0.min(w * wide.unwrap_or(w) / w) / w).min(self.new.1 / h).min(1.0);
            let fits = |at: Option<f64>, side: f64, old: f64, new: f64| {
                let middle = (at.unwrap_or(0.0) + side / 2.0) / old * new;
                let room = (new - side * share).max(0.0);
                Some((middle - side * share / 2.0).clamp(0.0, room))
            };
            (wide, high) = (Some(w * share), Some(h * share));
            (left, top) = (fits(x, w, self.old.0, self.new.0), fits(y, h, self.old.1, self.new.1));
        }
        (left, top) = (left.map(|left| left + corner.0), top.map(|top| top + corner.1));
        for (key, old, new) in [("x", x, left), ("y", y, top), ("w", w, wide), ("h", h, high)] {
            if let (Some(old), Some(new)) = (old, new) {
                if (old - new).abs() >= 0.5 {
                    self.write(&mut element[key], new.round());
                }
            }
        }
        // What lies freely inside keeps its place in the box around it.
        let is_arranged = element.get("row").is_some() || element.get("column").is_some() || kind == "repeat";
        if element.get("children").is_some() && !is_arranged {
            let old = (w.unwrap_or(self.old.0), h.unwrap_or(self.old.1));
            let new = (wide.or(w).unwrap_or(self.new.0), high.or(h).unwrap_or(self.new.1));
            Frame { old, new, ..*self }.elements(&mut element["children"]);
        }
    }

    fn write(&self, value: &mut Value, new: f64) {
        let new = json!(new);
        match value.as_object_mut().filter(|map| self.names.is_choice(map)) {
            Some(map) => {
                let has_format = map.keys().any(|key| key.split('+').any(|part| self.names.formats.iter().any(|format| format == part)));
                if has_format || map.contains_key("*") {
                    map.entry(self.name).or_insert(new);
                }
            }
            None => {
                let old = value.take();
                *value = json!({ "*": old, (self.name): new });
            }
        }
    }
}

/// A place and a side in another length: what took at least half still takes the same share, the rest keeps its size.
fn along(at: Option<f64>, side: Option<f64>, old: f64, new: f64) -> (Option<f64>, Option<f64>) {
    let share = new / old;
    match side {
        Some(side) if side >= old / 2.0 => (at.map(|at| at * share), Some(side * share)),
        Some(side) => {
            let kept = side.min(new);
            let was_inside = at.is_some_and(|at| at >= 0.0 && at + side <= old);
            let moved = |at: f64| (at + side / 2.0) * share - kept / 2.0;
            (at.map(|at| if was_inside { moved(at).clamp(0.0, new - kept) } else { moved(at) }), Some(kept))
        }
        None => (at.map(|at| at * share), None),
    }
}
