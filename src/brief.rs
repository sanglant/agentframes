//! Answers for an agent, who pays for every word it reads: first what there is, then in full what it asks for.

use anyhow::{ensure, Context, Result};
use serde_json::{json, Map, Value};

use crate::model::State;

/// The parts of the guide with which a first film can be written. The others are asked for by name.
const FIRST: [&str; 8] = ["The loop", "A complete film", "Script", "Scene", "Files and suggestions", "Template", "Elements", "Operations"];
/// Those that an agent over MCP has no use for.
const ELSEWHERE: [&str; 1] = ["Commands"];
/// Letters of a text that tell which one it is.
const WORDS: usize = 60;

/// The text before the first heading, and the titles with their parts, each with its heading. Examples may have headings of their own.
fn parts(guide: &str) -> (&str, Vec<(&str, &str)>) {
    let (mut starts, mut at, mut is_example) = (Vec::new(), 0, false);
    for line in guide.split_inclusive('\n') {
        if line.trim_start().starts_with("```") {
            is_example = !is_example;
        } else if let Some(title) = line.strip_prefix("### ").or(line.strip_prefix("## ")).filter(|_| !is_example) {
            starts.push((title.trim(), at));
        }
        at += line.len();
    }
    let ends = starts.iter().skip(1).map(|(_, at)| *at).chain([guide.len()]);
    let all = starts.iter().zip(ends).map(|((title, from), to)| (*title, &guide[*from..to])).collect();
    (&guide[..starts.first().map_or(guide.len(), |(_, at)| *at)], all)
}

pub fn topics(guide: &str) -> Vec<String> {
    parts(guide).1.into_iter().map(|(title, _)| title.into()).collect()
}

/// The parts of these names; `all` is the whole guide.
pub fn guide_to(guide: &str, topics: &[&str]) -> Result<String> {
    if topics.contains(&"all") {
        return Ok(guide.into());
    }
    let all = parts(guide).1;
    let mut told = String::new();
    for topic in topics {
        let part = all.iter().find(|(title, _)| title.eq_ignore_ascii_case(topic.trim()));
        let known = || all.iter().map(|(title, _)| *title).collect::<Vec<_>>().join("; ");
        told += part.with_context(|| format!("the guide has no part \"{topic}\"; it has: {}", known()))?.1;
    }
    Ok(told)
}

/// What is needed for a first film, and the names of the rest.
pub fn first_guide(guide: &str) -> String {
    let (before, all) = parts(guide);
    let first: String = all.iter().filter(|(title, _)| FIRST.contains(title)).map(|(_, part)| *part).collect();
    let rest: Vec<&str> =
        all.iter().map(|(title, _)| *title).filter(|title| !FIRST.contains(title) && !ELSEWHERE.contains(title)).collect();
    format!(
        "{before}{first}\n## More\n\nThis is the part that every film needs. Before you use something from this list, read about it with `guide` and `topics`, several at once: {}.\n",
        rest.join("; ")
    )
}

/// Names and what each is, without the values they take.
pub fn names(effects: &Value) -> Value {
    let named = |all: &Value| -> Map<String, Value> {
        let all = all.as_array().into_iter().flatten();
        all.filter_map(|one| Some((one["name"].as_str()?.to_string(), one.get("about").cloned().unwrap_or(json!(""))))).collect()
    };
    let mut sections = Map::new();
    for effect in effects["effects"].as_array().into_iter().flatten() {
        let section = sections.entry(effect["section"].as_str().unwrap_or_default()).or_insert_with(|| json!({}));
        section[effect["name"].as_str().unwrap_or_default()] = effect["about"].clone();
    }
    let eases: Vec<Value> =
        effects["eases"].as_array().into_iter().flatten().map(|family| json!(named(&family["eases"]).keys().collect::<Vec<_>>())).collect();
    json!({
        "effects": sections, "transitions": named(&effects["transitions"]), "masks": named(&effects["masks"]), "eases": eases,
        "blends": named(&effects["blends"]).keys().collect::<Vec<_>>(), "more": "`names` tells what some of these take; `word` those that fit a word",
    })
}

/// Those of exactly these names, in full.
pub fn of_names(mut effects: Value, names: &[String]) -> Result<Value> {
    let is_asked = |one: &Value| names.iter().any(|name| one["name"] == *name);
    let mut known: Vec<String> = Vec::new();
    let mut keep = |list: &mut Value| {
        let Some(list) = list.as_array_mut() else { return };
        list.retain(is_asked);
        known.extend(list.iter().filter_map(|one| one["name"].as_str().map(String::from)));
    };
    for family in effects["eases"].as_array_mut().into_iter().flatten() {
        keep(&mut family["eases"]);
    }
    ["effects", "transitions", "masks", "blends"].into_iter().for_each(|key| keep(&mut effects[key]));
    let lost: Vec<&str> = names.iter().filter(|name| !known.contains(name)).map(String::as_str).collect();
    ensure!(lost.is_empty(), "there is no effect, transition, mask, ease or blend mode \"{}\"", lost.join("\", \""));
    if let Some(eases) = effects["eases"].as_array_mut() {
        eases.retain(|family| family["eases"].as_array().is_some_and(|eases| !eases.is_empty()));
    }
    Ok(full(effects))
}

/// Without what is empty, `false` or not there, and without the values of a state that change nothing.
fn full(value: Value) -> Value {
    let is_said = |value: &Value| match value {
        Value::Null | Value::Bool(false) => false,
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
        _ => true,
    };
    match value {
        Value::Array(items) => Value::Array(items.into_iter().map(full).collect()),
        Value::Object(map) => {
            let usual = json!(State::default());
            let all = map.into_iter().map(|(key, mut value)| {
                if let Some(state) = value.as_object_mut().filter(|_| key == "base") {
                    state.retain(|key, value| usual.get(key) != Some(value));
                }
                (key, full(value))
            });
            Value::Object(all.filter(|(_, value)| is_said(value)).collect())
        }
        value => value,
    }
}

/// The words of a bar and of what is inside it.
fn words(bar: &Value, into: &mut Vec<String>) {
    into.extend(bar["text"].as_str().filter(|text| !text.is_empty()).map(String::from));
    bar["inside"].as_array().into_iter().flatten().for_each(|inside| words(inside, into));
}

/// What a bar is and when it shows.
fn short(bar: &Value) -> Value {
    let mut told =
        json!({ "id": bar["id"], "kind": bar["kind"], "from": bar["from"], "to": bar["to"], "src": bar["src"], "hidden": bar["hidden"] });
    let mut text = Vec::new();
    words(bar, &mut text);
    let text = text.join(" ");
    if !text.is_empty() {
        let is_long = text.chars().count() > WORDS;
        told["text"] = json!(text.chars().take(WORDS).chain(is_long.then_some('…')).collect::<String>());
    }
    told
}

/// The timeline with one line for each thing; or a scene of it in full, with what of the whole film falls into it.
pub fn timeline(mut told: Value, scene: Option<&str>) -> Result<Value> {
    let each = |list: &mut Value, change: &dyn Fn(&Value) -> Value| {
        list.as_array_mut().into_iter().flatten().for_each(|one| *one = change(one));
    };
    let Some(id) = scene else {
        for scene in told["scenes"].as_array_mut().into_iter().flatten() {
            each(&mut scene["elements"], &short);
            each(
                &mut scene["clips"],
                &|clip| json!({ "id": clip["id"], "src": clip["src"], "in": clip["in"], "from": clip["from"], "to": clip["to"] }),
            );
        }
        each(&mut told["elements"], &short);
        told["more"] = json!("`scene` tells one in full, with all motion");
        return Ok(full(told));
    };
    let scenes = told["scenes"].as_array().context("a timeline has scenes")?;
    let known = || scenes.iter().filter_map(|scene| scene["id"].as_str()).collect::<Vec<_>>().join(", ");
    let own =
        scenes.iter().find(|scene| scene["id"] == id).with_context(|| format!("there is no scene \"{id}\"; there are: {}", known()))?;
    let own = own.clone();
    let time = |of: &Value, key: &str, usual: f64| of[key].as_f64().unwrap_or(usual);
    let (from, to) = (time(&own, "from", 0.0), time(&own, "to", f64::MAX));
    for key in ["elements", "audio"] {
        if let Some(list) = told[key].as_array_mut() {
            list.retain(|one| time(one, "from", 0.0) < to && time(one, "to", f64::MAX) > from);
        }
    }
    if let Some(list) = told["markers"].as_array_mut() {
        list.retain(|one| (from..to).contains(&time(one, "at", 0.0)));
    }
    told["scenes"] = json!([own]);
    Ok(full(told))
}

/// What a change answers: without the operations that were sent, and without warnings that this agent has read already.
/// `read` are the findings it knows.
pub fn change(mut told: Value, sent: &Value, read: &mut Vec<Value>) -> Value {
    let Some(found) = told.get_mut("findings").and_then(Value::as_array_mut) else { return told };
    let all: Vec<Value> = found.drain(..).map(full).collect();
    let new: Vec<&Value> = all.iter().filter(|finding| finding["severity"] == "error" || !read.contains(finding)).collect();
    let known = all.len() - new.len();
    told["findings"] = json!(new);
    if known > 0 {
        told["known_warnings"] = json!(known);
    }
    *read = all;
    let Some(ops) = told.get_mut("ops").and_then(Value::as_array_mut) else { return told };
    let word = |op: &Value, key: &str| op[key].as_str().unwrap_or_default().to_string();
    match sent.as_array() {
        Some(sent) => ops.retain(|op| !sent.contains(op)),
        // Operations that the program made itself are many; where they wrote is enough.
        None => ops.iter_mut().for_each(|op| *op = json!(format!("{} {}", word(op, "op"), word(op, "path")))),
    }
    if ops.is_empty() {
        told.as_object_mut().map(|told| told.remove("ops"));
    }
    told
}

/// The findings of a check, all of them: who asks for it wants to see them.
pub fn check(mut told: Value, read: &mut Vec<Value>) -> Value {
    told["findings"] =
        Value::Array(told["findings"].as_array_mut().map(std::mem::take).unwrap_or_default().into_iter().map(full).collect());
    *read = told["findings"].as_array().cloned().unwrap_or_default();
    told
}
