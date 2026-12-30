//! Languages, cuts and formats: which value belongs to which output.

use std::collections::BTreeSet;

use anyhow::{bail, ensure, Context, Result};
use serde_json::{Map, Value};

use super::check::Finding;
use super::format;
use super::read::{suggestion, Source, Spot};

/// One film to export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    pub name: String,
    pub language: String,
    pub cut: Option<String>,
    pub format: String,
}

impl Output {
    fn has(&self, name: &str) -> bool {
        self.language == name || self.cut.as_deref() == Some(name) || self.format == name
    }

    /// How many dimensions a key such as `pl+social` names, if this output has all of them.
    fn rank(&self, key: &str) -> Option<usize> {
        if key == "*" {
            return Some(0);
        }
        key.split('+').all(|part| self.has(part)).then(|| key.split('+').count())
    }

    /// Whether a scene limited to these variants is in this output. No limit means every output.
    pub fn includes<'a>(&self, only: impl IntoIterator<Item = &'a str>) -> bool {
        let mut only = only.into_iter().peekable();
        only.peek().is_none() || only.any(|key| self.rank(key).is_some())
    }
}

/// The variant names of a film, unique across all three dimensions.
#[derive(Clone, Debug, Default)]
pub struct Names {
    pub languages: Vec<String>,
    pub cuts: Vec<String>,
    pub formats: Vec<String>,
}

impl Names {
    pub fn of(script: &Value) -> Result<Names> {
        let list = |key: &str| -> Result<Vec<String>> {
            let items = match script.get(key) {
                None if key == "cuts" => return Ok(Vec::new()),
                items => items.and_then(Value::as_array).with_context(|| format!("`{key}` must be a list"))?,
            };
            let name = |item: &Value| {
                let name = if key == "formats" { &item["name"] } else { item };
                name.as_str().map(String::from).with_context(|| format!("`{key}` holds {item}, which has no name in text"))
            };
            items.iter().map(name).collect()
        };
        let names = Names { languages: list("languages")?, cuts: list("cuts")?, formats: list("formats")? };
        let reserved = format::keys();
        let mut seen: Vec<(&str, &str)> = Vec::new();
        for (dimension, list) in names.dimensions() {
            ensure!(!list.is_empty() || dimension == "cuts", "`{dimension}` needs at least one name");
            for name in list {
                let plain = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
                ensure!(plain, "\"{name}\" in `{dimension}` may only have letters, digits and _");
                ensure!(!reserved.contains(name.as_str()), "\"{name}\" in `{dimension}` is a word of the format; choose another name");
                if let Some((_, other)) = seen.iter().find(|(known, _)| known == name) {
                    bail!("\"{name}\" is named twice, in `{other}` and `{dimension}`; every variant needs its own name");
                }
                seen.push((name, dimension));
            }
        }
        Ok(names)
    }

    fn dimensions(&self) -> [(&'static str, &[String]); 3] {
        [("languages", &self.languages), ("cuts", &self.cuts), ("formats", &self.formats)]
    }

    pub(super) fn all(&self) -> impl Iterator<Item = &str> {
        self.languages.iter().chain(&self.cuts).chain(&self.formats).map(String::as_str)
    }

    pub(super) fn has(&self, name: &str) -> bool {
        self.all().any(|known| known == name)
    }

    /// Whether a key of a choice can look like this.
    pub(super) fn is_choice_key(&self, key: &str) -> bool {
        key == "*" || key.split('+').all(|part| self.has(part))
    }

    pub(super) fn is_choice(&self, map: &Map<String, Value>) -> bool {
        !map.is_empty() && map.keys().all(|key| self.is_choice_key(key))
    }

    /// Whether some output could match this key: it names each dimension at most once.
    fn can_match(&self, key: &str) -> bool {
        self.dimensions().iter().all(|(_, names)| key.split('+').filter(|part| names.iter().any(|n| n == part)).count() <= 1)
    }
}

/// The films to export, as listed in the script.
pub fn outputs(script: &Value) -> Result<Vec<Output>> {
    let names = Names::of(script)?;
    let listed = script.get("outputs").and_then(Value::as_array).context("`outputs` must be a list of names")?;
    ensure!(!listed.is_empty(), "`outputs` is empty, so there is no film to make");
    let mut outputs: Vec<Output> = Vec::new();
    for item in listed {
        let name = item.as_str().with_context(|| format!("`outputs` holds {item}, which is not a name"))?;
        let output = output(name, &names)?;
        let same = |o: &&Output| (&o.language, &o.cut, &o.format) == (&output.language, &output.cut, &output.format);
        if let Some(same) = outputs.iter().find(same) {
            bail!("outputs \"{}\" and \"{name}\" are the same film", same.name);
        }
        outputs.push(output);
    }
    Ok(outputs)
}

fn output(name: &str, names: &Names) -> Result<Output> {
    let parts: Vec<&str> = name.split('-').collect();
    if let Some(part) = parts.iter().find(|part| !names.has(part)) {
        bail!("output \"{name}\": \"{part}\" is not a variant name{}", suggestion(part, names.all()).0);
    }
    let [language, cut, format] = names.dimensions().map(|(dimension, known)| {
        let mut named = parts.iter().filter(|part| known.iter().any(|k| k == *part));
        match (named.next(), named.next()) {
            (Some(part), None) => Ok(Some(part.to_string())),
            (None, _) if known.is_empty() => Ok(None),
            _ => bail!("output \"{name}\" must have exactly one name from `{dimension}`: {}", known.join(", ")),
        }
    });
    let [language, format] = [language, format].map(|part| Ok::<_, anyhow::Error>(part?.expect("this dimension is never empty")));
    Ok(Output { name: name.into(), language: language?, cut: cut?, format: format? })
}

/// What a JSON value is, which decides whether an object there can be a choice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Level {
    Plain,
    Script,
    Track,
    Scene,
    Clip,
    Fields,
    Field,
    /// A map from the author's names to plain values.
    Named,
    Template,
    Tokens,
    Presets,
    Preset,
    Layouts,
    Layout,
    Element,
    Motion,
    Effect,
    States,
    Overrides,
    /// The changes to one element.
    Changes,
}

impl Level {
    /// Maps whose keys the author names. Such a name may equal a variant's, so only their values can be choices.
    pub fn is_named(self) -> bool {
        matches!(self, Level::Fields | Level::Named | Level::Tokens | Level::Presets | Level::Layouts | Level::Overrides)
    }

    /// Whether a list here holds items with ids. Every other list is one value.
    pub fn holds_items(self) -> bool {
        matches!(self, Level::Track | Level::Scene | Level::Clip | Level::Element | Level::Motion | Level::Effect)
    }

    pub fn inside(self, key: &str) -> Level {
        match (self, key) {
            (Level::Script, "audio") => Level::Track,
            (Level::Script, "scenes") => Level::Scene,
            (Level::Scene, "clips") => Level::Clip,
            (Level::Scene, "fields") => Level::Fields,
            (Level::Scene, "cues") | (Level::Preset, "params") | (Level::Motion, "with") => Level::Named,
            (Level::Scene, "overrides") | (Level::States, _) => Level::Overrides,
            (Level::Fields, _) => Level::Field,
            (Level::Template, "tokens") => Level::Tokens,
            (Level::Tokens, _) => Level::Named,
            (Level::Template, "presets") => Level::Presets,
            (Level::Presets, _) => Level::Preset,
            (Level::Template, "layouts") => Level::Layouts,
            (Level::Layouts, _) => Level::Layout,
            (Level::Script | Level::Scene | Level::Layout, "elements") | (Level::Element, "children" | "item" | "element") => {
                Level::Element
            }
            (Level::Element | Level::Changes, "motion") => Level::Motion,
            (Level::Element | Level::Changes, "effects") => Level::Effect,
            (Level::Element | Level::Changes, "states") => Level::States,
            (Level::Overrides, _) => Level::Changes,
            _ => Level::Plain,
        }
    }

    pub fn item(self) -> Level {
        match self {
            Level::Field => Level::Named,
            level => level,
        }
    }
}

/// Replaces every choice inside one value by the entry for this output. `Project::typed` does it for whole files,
/// where maps with the author's names as keys are no choices.
/// Without a match the first candidate stands in, so later steps still see a value of the right type.
pub fn resolve(value: &Value, output: &Output, names: &Names) -> (Value, Vec<Finding>) {
    let source = Source::new(&output.name);
    let mut choices = Choices { output, names, found: Vec::new() };
    let value = choices.resolve(value, Level::Plain, &Spot::root(&source, ""));
    (value, choices.found)
}

pub(super) struct Choices<'a> {
    pub output: &'a Output,
    pub names: &'a Names,
    pub found: Vec<Finding>,
}

impl Choices<'_> {
    pub fn resolve(&mut self, value: &Value, level: Level, at: &Spot) -> Value {
        self.pick(value, level, false, at).expect("only an optional value is left out")
    }

    /// `None` for an optional value that has no entry for this output.
    fn pick(&mut self, value: &Value, level: Level, optional: bool, at: &Spot) -> Option<Value> {
        let map = match value {
            Value::Array(items) => {
                let mut item = |(i, item): (usize, &Value)| self.resolve(item, level.item(), &at.item(item, i));
                return Some(items.iter().enumerate().map(&mut item).collect());
            }
            Value::Object(map) => map,
            plain => return Some(plain.clone()),
        };
        if level.is_named() || !self.names.is_choice(map) {
            let mut inside = |(key, value): (&String, &Value)| {
                let to = level.inside(key);
                // A change that is not made for this output leaves the template's value.
                let optional = level == Level::Changes || matches!(to, Level::Changes | Level::States);
                Some((key.clone(), self.pick(value, to, optional, &at.child(key, value))?))
            };
            return Some(Value::Object(map.iter().filter_map(&mut inside).collect()));
        }

        let Choices { output, names, found } = self;
        let keys = || map.keys().map(String::as_str);
        for key in keys().filter(|key| !names.can_match(key)) {
            let message = format!("\"{key}\" names one dimension twice, so it never matches");
            found.push(at.error("invalid-value", message, Some(format!("split \"{key}\" into one entry per name"))));
        }
        let best = keys().filter_map(|key| output.rank(key)).max();
        let matching: Vec<&str> = keys().filter(|key| best.is_some() && output.rank(key) == best).collect();
        if matching.is_empty() {
            if optional {
                return None;
            }
            let message = format!("no value for {}, only for {}", output.name, keys().collect::<Vec<_>>().join(", "));
            found.push(at.error("no-value", message, Some(format!("add a value for \"{}\", or \"*\" for the rest", output.language))));
        }
        if matching.len() > 1 {
            let message = format!("{} match {} equally well", matching.join(" and "), output.name);
            found.push(at.error("ambiguous-value", message, Some("add an entry that joins the names with +".into())));
        }
        let key = matching.first().copied().or_else(|| keys().next()).expect("a choice has entries");
        at.picked(key);
        self.pick(&map[key], level, optional, at)
    }
}

/// What is wrong with a scene's `only`.
pub(super) fn check_only(only: &[String], names: &Names, at: &Spot, found: &mut Vec<Finding>) {
    let parts: BTreeSet<&str> = only.iter().filter(|key| *key != "*").flat_map(|key| key.split('+')).collect();
    for part in parts.into_iter().filter(|part| !names.has(part)) {
        let (hint, fix) = suggestion(part, names.all());
        found.push(at.error("invalid-value", format!("\"{part}\" is not a variant name{hint}"), Some(fix)));
    }
    for key in only.iter().filter(|key| !names.can_match(key)) {
        found.push(at.error("invalid-value", format!("\"{key}\" names one dimension twice, so it never matches"), None));
    }
}
