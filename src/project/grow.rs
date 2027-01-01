//! Adds a language or a format to a film, with first values to correct for everything that differs by variant.

use std::collections::BTreeMap;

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
pub(super) fn planned(voice: &Value) -> Value {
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
    let before: Vec<Platform> = old.and_then(|old| serde_json::from_value(old["platforms"].clone()).ok()).unwrap_or_default();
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

    let free = |platforms: &[Platform], w: f64, h: f64| {
        let [x, y, wide, high] = platform::free(platforms);
        (!platforms.is_empty()).then_some([x * w, y * h, wide * w, high * h])
    };
    let frame = Frame { names: &names, from: &from, name };
    let whole = Area { old, new: (w as f64, h as f64), free: free(platforms, w as f64, h as f64), was_free: free(&before, old.0, old.1) };
    let mut layouts: BTreeMap<String, Seen> = BTreeMap::new();
    for (own, layout) in new.template["layouts"].as_object_mut().into_iter().flatten() {
        if let Some(formats) = layout["formats"].as_array_mut().filter(|formats| formats.iter().any(|format| *format == from.as_str())) {
            formats.push(json!(name));
        }
        frame.elements(&mut layout["elements"], whole, layouts.entry(own.clone()).or_default());
    }
    frame.elements(&mut new.script["elements"], whole, &mut Vec::new());
    for scene in new.script["scenes"].as_array_mut().into_iter().flatten() {
        let layout = frame.value(&scene["layout"], "").and_then(Value::as_str).and_then(|layout| layouts.get(layout));
        let mut seen = layout.cloned().unwrap_or_default();
        frame.elements(&mut scene["elements"], whole, &mut seen);
        for (id, change) in scene["overrides"].as_object_mut().into_iter().flatten() {
            frame.change(id, change, whole, &seen);
        }
    }
    let mut others = |map: &mut Map<String, Value>, _: Level, _: &[String]| frame.others(map);
    each_object(&mut new.script, Level::Script, &mut Vec::new(), &names, &mut others);
    each_object(&mut new.template, Level::Template, &mut Vec::new(), &names, &mut others);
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

/// The box in which something lies, in the format the new one is made from and in the new one. Places count from its corner.
#[derive(Clone, Copy)]
struct Area {
    old: (f64, f64),
    new: (f64, f64),
    /// The part of it into which goes what does not fill it, and where that was free before.
    free: Option<[f64; 4]>,
    was_free: Option<[f64; 4]>,
}

/// An element as it was, and the box around it.
type Seen = Vec<(String, Value, Area)>;

const PICTURES: [&str; 4] = ["image", "svg", "video", "clip"];
const SIDES: [&str; 4] = ["x", "y", "w", "h"];

struct Frame<'a> {
    names: &'a Names,
    from: &'a str,
    name: &'a str,
}

impl Frame<'_> {
    fn elements(&self, list: &mut Value, area: Area, seen: &mut Seen) {
        for item in list.as_array_mut().into_iter().flatten() {
            let is_extra = item.get("id").is_none() && item.get("element").is_some();
            let element = if is_extra { &mut item["element"] } else { item };
            if let Some(id) = element["id"].as_str() {
                seen.push((id.into(), element.clone(), area));
            }
            self.element(element, None, area, seen);
        }
    }

    /// What a scene changes of an element lies where that lies, and says only a part of what it is like.
    fn change(&self, id: &str, change: &mut Value, whole: Area, seen: &Seen) {
        let base = seen.iter().rev().find(|(own, ..)| own == id);
        let area = base.map_or(Area { free: None, was_free: None, ..whole }, |(_, _, area)| *area);
        self.element(change, base.map(|(_, element, _)| element), area, &mut Vec::new());
    }

    /// The parts of a key beside its format, if it counts for the format the new one is made from.
    fn rest(&self, key: &str) -> Option<String> {
        let is_format = |part: &&str| self.names.formats.iter().any(|format| format == part);
        let parts: Vec<&str> = key.split('+').filter(|part| *part != "*").collect();
        let counts = parts.iter().filter(|part| is_format(part)).all(|part| *part == self.from);
        counts.then(|| parts.into_iter().filter(|part| !is_format(part)).collect::<Vec<_>>().join("+"))
    }

    fn choice<'v>(&self, value: &'v Value) -> Option<&'v Map<String, Value>> {
        value.as_object().filter(|map| self.names.is_choice(map))
    }

    /// What a value is in the format the new one is made from, for the languages and cuts of `rest`.
    fn value<'v>(&self, value: &'v Value, rest: &str) -> Option<&'v Value> {
        let Some(map) = self.choice(value) else { return Some(value) };
        let fits = |key: &str| key == "*" || key.split('+').all(|part| part == self.from || rest.split('+').any(|own| own == part));
        let rank = |key: &str| if key == "*" { 0 } else { key.split('+').count() };
        map.iter().filter(|(key, _)| fits(key)).max_by_key(|(key, _)| rank(key)).map(|(_, value)| value)
    }

    fn element(&self, element: &mut Value, base: Option<&Value>, area: Area, seen: &mut Seen) {
        if !element.is_object() {
            return;
        }
        let mut whole = base.cloned().unwrap_or_else(|| json!({}));
        for (key, value) in element.as_object().into_iter().flatten().filter(|(key, _)| *key != "children") {
            whole[key] = value.clone();
        }
        // A place can differ by language or cut as well, and then it has a new one for each.
        let mut all: Vec<String> = SIDES
            .iter()
            .filter_map(|key| self.choice(whole.get(key)?))
            .flat_map(|map| map.keys())
            .filter_map(|key| self.rest(key))
            .collect();
        all.push(String::new());
        all.sort_by_key(|rest| (rest.split('+').filter(|part| !part.is_empty()).count(), rest.clone()));
        all.dedup();
        let old = |rest: &str| SIDES.map(|key| whole.get(key).and_then(|value| self.value(value, rest)));
        let made: Vec<([Option<f64>; 4], Area)> = all.iter().map(|rest| placed(&whole, old(rest), area)).collect();
        for (i, key) in SIDES.into_iter().enumerate() {
            if base.is_some() && element.get(key).is_none() {
                continue;
            }
            let values: Vec<(&String, Option<&Value>, Option<f64>)> =
                all.iter().zip(&made).map(|(rest, (new, _))| (rest, old(rest)[i], new[i].map(f64::round))).collect();
            self.write(element, key, &values);
        }
        // What lies freely inside keeps its place in the box around it.
        let is_arranged = whole.get("row").is_some() || whole.get("column").is_some() || whole["kind"] == "repeat";
        if element.get("children").is_some() && !is_arranged {
            self.elements(&mut element["children"], made[0].1, seen);
        }
    }

    /// Writes a side for the new format. `values` has what it was and what it becomes for each of the languages and cuts that differ.
    fn write(&self, element: &mut Value, key: &str, values: &[(&String, Option<&Value>, Option<f64>)]) {
        let is_changed = |old: Option<&Value>, new: Option<f64>| {
            new.is_some_and(|new| old.and_then(Value::as_f64).is_none_or(|old| (old - new).abs() >= 0.5))
        };
        let any = values.iter().any(|(_, old, new)| is_changed(*old, *new));
        let joined = |rest: &str| if rest.is_empty() { self.name.to_string() } else { format!("{rest}+{}", self.name) };
        let next = |old: Option<&Value>, new: Option<f64>| if is_changed(old, new) { new.map(|new| json!(new)) } else { old.cloned() };
        let usual = values.first().and_then(|(_, old, new)| next(*old, *new));
        let known = element.get(key).and_then(|value| self.choice(value)).cloned();
        let has_format = |map: &Map<String, Value>| {
            map.keys().any(|key| key.split('+').any(|part| self.names.formats.iter().any(|format| format == part)))
        };
        if !any && !known.as_ref().is_some_and(has_format) {
            return;
        }
        let own: Vec<String> = known.iter().flat_map(|map| map.keys()).filter_map(|key| self.rest(key)).collect();
        let mut map = known.unwrap_or_else(|| {
            let before = element.get(key).cloned().unwrap_or_else(|| if key == "w" { json!("fill") } else { json!(0) });
            Map::from_iter([("*".to_string(), before)])
        });
        for (rest, old, new) in values {
            let Some(value) = next(*old, *new) else { continue };
            if rest.is_empty() || own.contains(rest) || usual.as_ref() != Some(&value) {
                map.entry(joined(rest)).or_insert(value);
            }
        }
        element[key] = Value::Object(map);
    }

    /// Everything else that is chosen by format and would have no value in the new one gets that of the old one.
    fn others(&self, map: &mut Map<String, Value>) {
        if !self.names.is_choice(map) {
            return;
        }
        let parts = |key: &str| key.split('+').filter(|part| *part != "*").map(String::from).collect::<Vec<_>>();
        let keys: Vec<Vec<String>> = map.keys().map(|key| parts(key)).collect();
        let is_covered = |own: &[String]| keys.iter().any(|key| key.iter().all(|part| own.contains(part)));
        let added: Vec<(String, Value)> = map
            .iter()
            .filter(|(key, _)| parts(key).iter().any(|part| part == self.from))
            .map(|(key, value)| (rename_part(key, self.from, self.name), value.clone()))
            .filter(|(key, _)| !is_covered(&parts(key)))
            .collect();
        map.extend(added);
    }
}

/// The sides of an element in the new box, as far as they change, and the box that it is for what lies in it.
fn placed(element: &Value, sides: [Option<&Value>; 4], area: Area) -> ([Option<f64>; 4], Area) {
    let [mut x, mut y, w, h] = sides.map(|side| side.and_then(Value::as_f64));
    let kind = element["kind"].as_str().unwrap_or_default();
    let holds = ["text", "group", "repeat", "captions"].contains(&kind);
    // Without a size these go on to the end of the box.
    let is_open = |side: usize| sides[side].map_or(holds, |value| value == "fill");
    let (mut from, mut old, mut to, mut new) = ((0.0, 0.0), area.old, (0.0, 0.0), area.new);
    let mut is_free = false;
    if let Some([left, top, wide, high]) = area.free {
        // What fills the picture is a background, and so is a recording that is as wide as it.
        let fills = |at: Option<f64>, side: usize, all: f64| {
            let own = sides[side].and_then(Value::as_f64).or_else(|| is_open(side).then(|| all - at.unwrap_or(0.0)));
            own.is_some_and(|own| own >= all * 0.95)
        };
        let (is_wide, is_high) = (fills(x, 2, area.old.0), fills(y, 3, area.old.1));
        // In a format that is upright already, a recording is as wide as the picture and less high.
        let is_recording = area.was_free.is_some() && PICTURES.contains(&kind) && (is_wide || is_high);
        is_free = kind == "text" || !(is_wide && is_high || is_recording);
        if is_free {
            (to, new) = ((left, top), (wide, high));
            if let Some([left, top, wide, high]) = area.was_free {
                (from, old) = ((left, top), (wide, high));
            }
            if element.get("pin").is_none_or(Value::is_null) {
                (x, y) = (x.or(Some(0.0)), y.or(Some(0.0)));
            }
        }
    }
    (x, y) = (x.map(|x| x - from.0), y.map(|y| y - from.1));
    let (mut left, mut wide) = along(x, w, old.0, new.0);
    let (mut top, mut high) = along(y, h, old.1, new.1);
    if let (true, Some(w), Some(h)) = (PICTURES.contains(&kind), w, h) {
        // The side that has to shrink more decides, so that the whole picture stays in sight.
        let share = (new.0.min(w * wide.unwrap_or(w) / w) / w).min(new.1 / h).min(1.0);
        let fits = |at: Option<f64>, side: f64, old: f64, new: f64| {
            let middle = (at.unwrap_or(0.0) + side / 2.0) / old * new;
            let room = (new - side * share).max(0.0);
            Some((middle - side * share / 2.0).clamp(0.0, room))
        };
        (wide, high) = (Some(w * share), Some(h * share));
        (left, top) = (fits(x, w, old.0, new.0), fits(y, h, old.1, new.1));
    }
    if is_free && holds && is_open(2) {
        // It went on to the edge of the picture, and now it ends where the free part does.
        let at = left.unwrap_or(0.0).clamp(0.0, new.0 * 0.9);
        (left, wide) = (left.map(|_| at), Some(new.0 - at));
    }
    (left, top) = (left.map(|left| left + to.0), top.map(|top| top + to.1));
    let inner = |free: Option<[f64; 4]>, x: Option<f64>, y: Option<f64>| {
        free.filter(|_| !is_free).map(|[left, top, wide, high]| [left - x.unwrap_or(0.0), top - y.unwrap_or(0.0), wide, high])
    };
    let inside = Area {
        old: (w.unwrap_or(area.old.0), h.unwrap_or(area.old.1)),
        new: (wide.or(w).unwrap_or(new.0), high.or(h).unwrap_or(new.1)),
        free: inner(area.free, left, top),
        was_free: inner(area.was_free, x, y),
    };
    ([left, top, wide, high], inside)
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
