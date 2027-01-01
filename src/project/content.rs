//! What a scene shows: the layout with the scene's own elements, changes applied, items repeated, names looked up.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::check::{Finding, Severity, Site};
use super::format::{Case, Element, Extra, Field, Items, Kind, Overrides, Scene, TextStyle};
use super::layout::Context;
use super::library;
use super::lines::{cleaned, Broken};
use super::voice;
use crate::model::{Amount, Fill, Span};
use crate::{color, effects};

/// Shown for a colour that does not exist.
const MAGENTA: &str = "#ff00ff";
const MAX_CHARS: usize = 44;

/// Where a `field` is looked up.
enum Values<'a> {
    Scene(&'a Scene),
    Row(&'a BTreeMap<String, String>),
    /// The text of a caption is its field `caption`; the others are those outside.
    Caption(&'a str, &'a Values<'a>),
}

impl Values<'_> {
    fn text(&self, name: &str) -> Option<&str> {
        match self {
            Values::Scene(scene) => match scene.fields.get(name)? {
                Field::Text(text) => Some(text),
                Field::Rows(_) => None,
            },
            Values::Row(row) => row.get(name).map(String::as_str),
            Values::Caption(text, _) if name == "caption" => Some(text),
            Values::Caption(_, outside) => outside.text(name),
        }
    }

    fn rows(&self, name: &str) -> Option<&[BTreeMap<String, String>]> {
        match self {
            Values::Scene(scene) => match scene.fields.get(name)? {
                Field::Rows(rows) => Some(rows),
                Field::Text(_) => None,
            },
            Values::Row(_) => None,
            Values::Caption(_, outside) => outside.rows(name),
        }
    }

    /// The fields with texts, or those with rows.
    fn names(&self, rows: bool) -> Vec<&str> {
        match self {
            Values::Scene(scene) => {
                scene.fields.iter().filter(|(_, field)| matches!(field, Field::Rows(_)) == rows).map(|(name, _)| name.as_str()).collect()
            }
            Values::Row(row) => row.keys().filter(|_| !rows).map(String::as_str).collect(),
            Values::Caption(_, outside) => outside.names(rows).into_iter().chain((!rows).then_some("caption")).collect(),
        }
    }
}

/// What the repeats and captions around an element mean for it.
struct Around<'a> {
    /// Start of the ids inside, such as `chapters/filter/`.
    prefix: String,
    /// The changes by state, outermost repeat first.
    states: Vec<&'a Overrides>,
    values: Values<'a>,
}

pub struct Text<'a> {
    pub style: &'a TextStyle,
    pub runs: Vec<Span>,
    pub lines: Vec<Broken>,
}

/// An element on its way to being placed.
pub struct Node<'a> {
    pub id: String,
    pub element: Element,
    pub text: Option<Text<'a>>,
    pub children: Vec<Node<'a>>,
    pub item: Option<(f64, f64)>,
    /// From the corner of the parent's box to that of its own.
    pub offset: [f32; 2],
    pub size: [f32; 2],
    /// Whether the width and the height came from the content.
    pub hugs: [bool; 2],
}

pub struct Builder<'a> {
    pub cx: &'a Context<'a>,
    scene: &'a Scene,
    pub found: Vec<Finding>,
}

impl<'a> Builder<'a> {
    pub fn new(cx: &'a Context<'a>, scene: &'a Scene) -> Self {
        Builder { cx, scene, found: Vec::new() }
    }

    /// What the scene shows, bottom first, not placed yet.
    pub fn nodes(&mut self) -> Vec<Node<'a>> {
        let elements = self.elements();
        self.expand_all(&elements, &Around { prefix: String::new(), states: Vec::new(), values: Values::Scene(self.scene) })
    }

    pub fn over(&mut self, elements: &[Element]) -> Vec<Node<'a>> {
        self.expand_all(elements, &Around { prefix: String::new(), states: Vec::new(), values: Values::Scene(self.scene) })
    }

    /// The layout's elements with the scene's own ones, each directly above the element it names, or else on top.
    fn elements(&mut self) -> Vec<Element> {
        let layouts = &self.cx.template.layouts;
        let own = layouts.get(&self.scene.layout).map(|layout| layout.elements.as_slice());
        if own.is_none() {
            self.unknown(None, "layout", &self.scene.layout, layouts.keys().map(String::as_str).collect());
        }
        let (mut named, on_top): (Vec<&Extra>, Vec<&Extra>) = self.scene.elements.iter().partition(|extra| extra.after.is_some());
        let mut elements = woven(own.unwrap_or_default(), &mut named);
        for extra in on_top {
            elements.extend(woven(std::slice::from_ref(&extra.element), &mut named));
        }
        while !named.is_empty() {
            // The others follow one that is still to come, or name each other in a circle.
            let is_lost = |extra: &&Extra| !named.iter().any(|other| Some(&other.element.id) == extra.after.as_ref());
            let lost = named.iter().position(is_lost);
            let extra = named.remove(lost.unwrap_or_default());
            let (id, after) = (&extra.element.id, extra.after.as_deref().unwrap_or_default());
            if lost.is_some() {
                let mut known = Vec::new();
                elements.iter().for_each(|element| element.walk(&mut |e| known.push(e.id.as_str())));
                self.unknown(Some(id), "element", after, known);
            } else {
                let message = format!("`after` leads from \"{after}\" back to this element");
                self.note("unknown-reference", Some(id), message, "remove `after` from one of them".into());
            }
            elements.extend(woven(std::slice::from_ref(&extra.element), &mut named));
        }
        elements
    }
}

fn woven(elements: &[Element], extras: &mut Vec<&Extra>) -> Vec<Element> {
    let mut all = Vec::new();
    for element in elements {
        all.push(Element { children: woven(&element.children, extras), ..element.clone() });
        // An item is drawn many times, so what follows one of its parts goes above all of them.
        let mut names = vec![element.id.as_str()];
        element.item.iter().for_each(|item| item.walk(&mut |e| names.push(&e.id)));
        let (above, rest) = extras.iter().partition(|extra| extra.after.as_deref().is_some_and(|after| names.contains(&after)));
        *extras = rest;
        let above: Vec<&Extra> = above;
        above.into_iter().for_each(|extra| all.extend(woven(std::slice::from_ref(&extra.element), extras)));
    }
    all
}

fn change(element: &mut Element, changes: Option<&Map<String, Value>>) {
    changes.into_iter().flatten().for_each(|(property, value)| element.change(property, value));
}

impl<'a> Builder<'a> {
    fn expand_all(&mut self, elements: &[Element], around: &Around) -> Vec<Node<'a>> {
        elements.iter().filter_map(|element| self.expand(element, around)).collect()
    }

    fn expand(&mut self, element: &Element, around: &Around) -> Option<Node<'a>> {
        let mut element = element.clone();
        let id = element.id.clone();
        around.states.iter().for_each(|state| change(&mut element, state.get(&id)));
        change(&mut element, self.scene.overrides.get(&id));
        self.build(element, format!("{}{id}", around.prefix), around)
    }

    fn build(&mut self, mut element: Element, id: String, around: &Around) -> Option<Node<'a>> {
        if id != element.id {
            change(&mut element, self.scene.overrides.get(&id));
        }
        if element.hidden == Some(true) {
            return None;
        }
        self.paint_all(&mut element, &id);
        let mut text = None;
        let mut children = Vec::new();
        match element.kind {
            Kind::Text if element.count.is_some() => children = self.counted(&mut element, &id, around),
            Kind::Text => text = Some(self.text(&element, &id, around)?),
            Kind::Image | Kind::Svg | Kind::Video => {
                if let Some(field) = &element.field {
                    element.src = Some(self.field(field, &id, around)?.to_string());
                }
                // Here and not earlier: states, overrides and fields can all name a file.
                if let Some(src) = &mut element.src {
                    match library::placed(src) {
                        Ok(path) => *src = path,
                        Err(e) => {
                            self.note("invalid-value", Some(&id), format!("{e:#}"), "correct the name".into());
                            return None;
                        }
                    }
                }
            }
            Kind::Repeat => children = self.repeated(&element, &id, around),
            Kind::Captions => children = self.captions(&mut element, &id, around),
            _ => children = self.expand_all(&element.children, around),
        }
        (element.children, element.item) = (Vec::new(), None);
        Some(Node { id, element, text, children, item: None, offset: [0.0; 2], size: [0.0; 2], hugs: [false; 2] })
    }

    fn repeated(&mut self, element: &Element, id: &str, around: &Around) -> Vec<Node<'a>> {
        let (Some(item), Some(items)) = (&element.item, &element.items) else {
            let fix = "add `items`, such as \"scenes\", and the element `item`";
            self.note("invalid-value", Some(id), "a repeat needs `items` and `item`".into(), fix.into());
            return Vec::new();
        };
        let inside = |name: &str| format!("{id}/{name}/");
        let mut nodes = Vec::new();
        match items {
            Items::Scenes => {
                let (scenes, layouts) = (&self.cx.script.scenes, &self.cx.template.layouts);
                let layout = element.r#where.as_ref().map(|only| &only.layout);
                if let Some(layout) = layout.filter(|layout| !layouts.contains_key(*layout)) {
                    self.unknown(Some(id), "layout", layout, layouts.keys().map(String::as_str).collect());
                }
                let now = scenes.iter().position(|scene| scene.id == self.scene.id);
                for (i, scene) in scenes.iter().enumerate().filter(|(_, scene)| layout.is_none_or(|layout| scene.layout == *layout)) {
                    let state = element.states.as_ref().map(|states| match Some(i).cmp(&now) {
                        std::cmp::Ordering::Less => &states.before,
                        std::cmp::Ordering::Equal => &states.current,
                        std::cmp::Ordering::Greater => &states.after,
                    });
                    let states = around.states.iter().copied().chain(state).collect();
                    nodes.extend(self.expand(item, &Around { prefix: inside(&scene.id), states, values: Values::Scene(scene) }));
                }
            }
            Items::Field(name) => {
                let Some(rows) = around.values.rows(name) else {
                    self.unknown(Some(id), "field with rows", name, around.values.names(true));
                    return Vec::new();
                };
                for (i, row) in rows.iter().enumerate() {
                    let prefix = inside(&(i + 1).to_string());
                    nodes.extend(self.expand(item, &Around { prefix, states: around.states.clone(), values: Values::Row(row) }));
                }
            }
        }
        nodes
    }

    /// One node per caption. Without an `item`, the element's look and motion move to each of them.
    fn captions(&mut self, element: &mut Element, id: &str, around: &Around) -> Vec<Node<'a>> {
        let (Some(voice), Some(spoken)) = (&self.scene.voice, self.cx.spoken.get(&self.scene.id)) else { return Vec::new() };
        let captions = match voice.captions.as_ref().filter(|lines| !lines.is_empty()) {
            Some(lines) => voice::hand_captions(spoken, lines).0,
            None => voice::captions(spoken, element.max_chars.unwrap_or(MAX_CHARS)),
        };
        let lead = voice.lead.unwrap_or(self.cx.script.voice.lead);
        let times = captions.into_iter().map(|line| (line.start + lead, line.end + lead, line.text)).collect();
        self.one_by_one(element, id, around, times)
    }

    /// A number that counts: one text for each value, all in the same place.
    fn counted(&mut self, element: &mut Element, id: &str, around: &Around) -> Vec<Node<'a>> {
        let Some(count) = element.count.take() else { return Vec::new() };
        if !(count.time >= 0.0 && count.time <= 60.0 && [count.from, count.to, count.at].iter().all(|n| n.is_finite())) {
            self.note("out-of-range", Some(id), "`count` runs from 0 to 60 s".into(), "correct its `time`".into());
            return Vec::new();
        }
        element.kind = Kind::Captions;
        self.one_by_one(element, id, around, count.steps())
    }

    /// One node per text, each in its time.
    fn one_by_one(&mut self, element: &mut Element, id: &str, around: &Around, texts: Vec<(f64, f64, String)>) -> Vec<Node<'a>> {
        let item = element.item.take();
        let mut own = Element { kind: Kind::Text, x: None, y: None, field: Some("caption".into()), content: None, ..element.clone() };
        if item.is_none() {
            (element.opacity, element.rotation, element.scale, element.origin) = (None, None, None, None);
            (element.shadow, element.motion) = (None, Vec::new());
            (own.from, own.to) = (None, None);
            // Looked up once here, so that a wrong name is not reported for every caption.
            let Some(style) = self.style(&own, id) else { return Vec::new() };
            own.color = own.color.or_else(|| Some(self.paint(&style.color, id)));
        }
        let mut nodes = Vec::new();
        for (i, (from, to, text)) in texts.iter().enumerate() {
            let prefix = format!("{id}/{}", i + 1);
            let values = Values::Caption(text, &around.values);
            let node = match &item {
                Some(item) => self.expand(item, &Around { prefix: prefix + "/", states: around.states.clone(), values }),
                None => self.build(own.clone(), prefix, &Around { prefix: String::new(), states: Vec::new(), values }),
            };
            nodes.extend(node.map(|node| Node { item: Some((*from, *to)), ..node }));
        }
        nodes
    }

    fn style(&mut self, element: &Element, id: &str) -> Option<&'a TextStyle> {
        let tokens = &self.cx.template.tokens;
        let Some(name) = &element.style else {
            let fix = "add the name of a text style of the template";
            self.note("invalid-value", Some(id), "text needs a `style`".into(), fix.into());
            return None;
        };
        let Some(style) = tokens.text.get(name) else {
            self.unknown(Some(id), "text style", name, tokens.text.keys().map(String::as_str).collect());
            return None;
        };
        if !tokens.fonts.contains_key(&style.font) {
            self.unknown(Some(id), "font", &style.font, tokens.fonts.keys().map(String::as_str).collect());
            return None;
        }
        Some(style)
    }

    fn text(&mut self, element: &Element, id: &str, around: &Around) -> Option<Text<'a>> {
        let style = self.style(element, id)?;
        let color = match &element.color {
            Some(color) => color.clone(),
            None => self.paint(&style.color, id),
        };
        let mut runs = Vec::new();
        let mut add = |text: &str, color: Fill| {
            let text = cleaned(text);
            runs.push(Span { text: if style.case == Some(Case::Upper) { text.to_uppercase() } else { text }, color });
        };
        match (&element.content, &element.field) {
            (Some(parts), _) => {
                for part in parts {
                    let text = match &part.field {
                        Some(field) => self.field(field, id, around)?,
                        None => part.text.as_deref().unwrap_or_default(),
                    };
                    let color = part.color.as_ref().map_or_else(|| color.clone(), |own| self.paint(own, id));
                    add(text, color);
                }
            }
            (None, Some(field)) => add(self.field(field, id, around)?, color),
            (None, None) => {
                self.note("invalid-value", Some(id), "text needs `field` or `content`".into(), "add one of them".into());
                return None;
            }
        }
        let all: String = runs.iter().map(|run| run.text.replace('\n', " ")).collect();
        let missing = self.cx.assets.missing_letters(&style.font, &all);
        if !missing.is_empty() {
            let message = format!("the font \"{}\" has no letters for \"{}\"", style.font, missing.escape_debug());
            self.note("missing-glyph", Some(id), message, "use a font that has them, or other letters".into());
        }
        Some(Text { style, runs, lines: Vec::new() })
    }

    fn field<'v>(&mut self, name: &str, id: &str, around: &'v Around) -> Option<&'v str> {
        let text = around.values.text(name);
        if text.is_none() {
            let known = around.values.names(false);
            let has = if known.is_empty() { "it has none".into() } else { format!("it has {}", known.join(", ")) };
            let message = format!("the scene gives no \"{name}\", so this shows nothing; {has}");
            let fix = format!("give the scene the field \"{name}\", or \"\" to leave it out");
            let finding = self.site().error("field-missing", &place(Some(id)), Some(id), message, fix);
            self.found.push(Finding { severity: Severity::Warning, ..finding });
        }
        text
    }

    /// Replaces the names of colours by the colours.
    fn paint_all(&mut self, element: &mut Element, id: &str) {
        for fill in [&mut element.fill, &mut element.color].into_iter().flatten() {
            *fill = self.paint(fill, id);
        }
        let stops = element.layers.iter_mut().flatten().flat_map(|layer| &mut layer.stops).map(|(_, color)| color);
        let edges = [&mut element.stroke, &mut element.outline].map(|line| line.as_mut().map(|line| &mut line.color));
        let edges = edges.into_iter().chain([element.shadow.as_mut().map(|s| &mut s.color)]);
        for color in edges.flatten().chain(stops) {
            *color = self.color(color, id);
        }
        for effect in &mut element.effects {
            let params = effects::named(&effect.kind).map_or(&[][..], |spec| spec.params);
            for param in params.iter().filter(|param| matches!(param.takes, effects::Takes::Color(_))) {
                if let Some(Amount::Word(color)) = effect.values.get_mut(param.name) {
                    *color = self.color(color, id);
                }
            }
        }
    }

    fn paint(&mut self, fill: &Fill, id: &str) -> Fill {
        let mut fill = fill.clone();
        match &mut fill {
            Fill::Solid(color) => *color = self.color(color, id),
            Fill::Linear { linear } => linear.stops.iter_mut().for_each(|(_, color)| *color = self.color(color, id)),
        }
        fill
    }

    fn color(&mut self, name: &str, id: &str) -> String {
        let colors = &self.cx.template.tokens.colors;
        let color = colors.get(name).map_or(name, String::as_str);
        if color::parse(color).is_ok() {
            return color.into();
        }
        if colors.contains_key(name) {
            let message = format!("the colour \"{name}\" is \"{color}\", which is no colour");
            let fix = "write it in `template/tokens/colors` as #rgb, #rgba, #rrggbb or #rrggbbaa";
            self.note("invalid-value", Some(id), message, fix.into());
            return MAGENTA.into();
        }
        self.unknown(Some(id), "colour", name, colors.keys().map(String::as_str).collect());
        MAGENTA.into()
    }

    fn unknown(&mut self, id: Option<&str>, what: &str, name: &str, known: Vec<&str>) {
        self.found.push(self.site().unknown(&place(id), id, what, name, known));
    }

    pub fn note(&mut self, code: &'static str, id: Option<&str>, message: String, fix: String) {
        self.found.push(self.site().error(code, &place(id), id, message, fix));
    }

    fn site(&self) -> Site<'a> {
        Site { output: &self.cx.output.name, scene: &self.scene.id }
    }
}

fn place(id: Option<&str>) -> String {
    id.map_or_else(|| "layout".into(), |id| format!("elements/{id}"))
}
