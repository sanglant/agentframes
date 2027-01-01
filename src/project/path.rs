//! Paths into a project: `script/scenes/filter/fields/label/pl`, `template/layouts/chapter/elements/logo/x`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use serde_json::{json, Value};

use super::check::Finding;
use super::format::Element;
use super::read::words_of;
use super::variant::{Level, Names};
use super::Project;

/// One step in the JSON itself, where list items are counted.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Key(String),
    Index(usize),
}

/// A value in a project, and what it is called.
#[derive(Clone)]
pub struct Place<'a> {
    names: &'a Names,
    pub value: &'a Value,
    pub level: Level,
    pub steps: Vec<Step>,
    /// Leads back to this place.
    pub path: String,
    /// Names the property in the history. An element has one such name however it was reached, which elements of the same id
    /// in different variants share.
    pub touch: String,
    elements: Option<Elements<'a>>,
}

/// The `elements` of the layout or scene a place is in.
#[derive(Clone)]
struct Elements<'a> {
    value: &'a Value,
    path: Arc<str>,
    /// How many elements have each id, counted when it is wanted for the second time: whoever goes through a long list asks for
    /// every one of them.
    counts: Arc<(AtomicBool, OnceLock<HashMap<String, usize>>)>,
}

/// Why a path leads nowhere.
pub enum Miss<'a> {
    /// The value at `at` has nothing called `rest[0]`.
    Missing {
        at: Box<Place<'a>>,
        rest: Vec<String>,
    },
    /// Elements of the same id in different variants, by the paths that tell them apart.
    Several(Vec<String>),
    Wrong {
        path: String,
        message: String,
    },
}

pub fn join(path: &str, step: &str) -> String {
    format!("{path}/{step}")
}

/// Whether one place is the other or lies inside it.
pub fn overlap(a: &str, b: &str) -> bool {
    let inside = |outer: &str, inner: &str| inner.strip_prefix(outer).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
    inside(a, b) || inside(b, a)
}

/// Whether an id can be a step of a path.
pub fn usable(id: &str) -> bool {
    !id.is_empty() && !id.contains('/')
}

/// The id of a list item. An item written per variant has one if all its entries agree.
pub fn item_id<'a>(item: &'a Value, names: &Names) -> Option<&'a str> {
    let map = item.as_object()?;
    if let Some(id) = map.get("id") {
        return id.as_str();
    }
    if names.is_choice(map) {
        let mut ids = map.values().map(|entry| item_id(entry, names));
        let first = ids.next()??;
        return ids.all(|id| id == Some(first)).then_some(first);
    }
    item_id(map.get("element")?, names)
}

pub fn value_mut<'a>(project: &'a mut Project, steps: &[Step]) -> &'a mut Value {
    let mut value = match &steps[0] {
        Step::Key(root) if root == "script" => &mut project.script,
        _ => &mut project.template,
    };
    for step in &steps[1..] {
        value = match step {
            Step::Key(key) => &mut value[key.as_str()],
            Step::Index(index) => &mut value[*index],
        };
    }
    value
}

/// Calls `f` with the id of every element in a list or an element, at any depth, itself included.
fn each_id(value: &Value, names: &Names, f: &mut dyn FnMut(&str)) {
    match value {
        Value::Array(items) => items.iter().for_each(|item| each_id(item, names, f)),
        Value::Object(_) => {
            if let Some(id) = item_id(value, names) {
                f(id);
            }
            each_inner(value, names, f);
        }
        _ => {}
    }
}

fn each_inner(value: &Value, names: &Names, f: &mut dyn FnMut(&str)) {
    let Some(map) = value.as_object() else { return };
    if names.is_choice(map) {
        let lists = item_id(value, names).is_none();
        return map.values().for_each(|entry| if lists { each_id(entry, names, f) } else { each_inner(entry, names, f) });
    }
    match map.get("element").filter(|_| !map.contains_key("id")) {
        Some(element) => each_inner(element, names, f),
        None => ["children", "item"].iter().filter_map(|key| map.get(*key)).for_each(|value| each_id(value, names, f)),
    }
}

impl Elements<'_> {
    fn count(&self, id: &str, names: &Names) -> usize {
        let (is_asked, counts) = &*self.counts;
        if !is_asked.swap(true, Ordering::Relaxed) {
            let mut count = 0;
            each_id(self.value, names, &mut |own| count += usize::from(own == id));
            return count;
        }
        let all = counts.get_or_init(|| {
            let mut all = HashMap::new();
            each_id(self.value, names, &mut |own| *all.entry(own.to_string()).or_default() += 1);
            all
        });
        all.get(id).copied().unwrap_or(0)
    }
}

impl<'a> Place<'a> {
    pub fn root(project: &'a Project, names: &'a Names, root: &str) -> Option<Place<'a>> {
        let (value, level) = match root {
            "script" => (&project.script, Level::Script),
            "template" => (&project.template, Level::Template),
            _ => return None,
        };
        let steps = vec![Step::Key(root.into())];
        Some(Place { names, value, level, steps, path: root.into(), touch: root.into(), elements: None })
    }

    pub fn walk(project: &'a Project, names: &'a Names, steps: &[Step]) -> Option<Place<'a>> {
        let (Step::Key(root), rest) = steps.split_first()? else { return None };
        rest.iter().try_fold(Place::root(project, names, root)?, |place, step| match step {
            Step::Key(key) => place.key(key),
            Step::Index(index) => place.index(*index),
        })
    }

    pub fn is_choice(&self) -> bool {
        !self.level.is_named() && self.value.as_object().is_some_and(|map| self.names.is_choice(map))
    }

    /// An entry of a scene's own elements: the element with its place in the stack.
    pub fn is_extra(&self) -> bool {
        let extra = |map: &serde_json::Map<String, Value>| !map.contains_key("id") && map.contains_key("element");
        self.level == Level::Element && !self.is_choice() && self.value.as_object().is_some_and(extra)
    }

    /// Lists of elements, one per variant.
    fn is_choice_of_lists(&self) -> bool {
        self.level == Level::Element && self.is_choice() && item_id(self.value, self.names).is_none()
    }

    pub fn id(&self) -> Option<&'a str> {
        item_id(self.value, self.names)
    }

    fn enter(&self, value: &'a Value, level: Level, step: Step, name: &str) -> Place<'a> {
        let steps = self.steps.iter().cloned().chain([step]).collect();
        let (path, touch) = (join(&self.path, name), join(&self.touch, name));
        Place { names: self.names, value, level, steps, path, touch, elements: self.elements.clone() }
    }

    /// Calls an element by its id alone, however deep it is.
    fn by_element_id(mut self) -> Place<'a> {
        let (Some(id), Some(elements)) = (self.id(), &self.elements) else { return self };
        self.touch = join(&elements.path, id);
        if elements.count(id, self.names) == 1 && elements.value.get(id).is_none() {
            self.path = self.touch.clone();
        }
        self
    }

    pub fn key(&self, key: &str) -> Option<Place<'a>> {
        let value = self.value.as_object()?.get(key)?;
        let step = Step::Key(key.into());
        if self.is_choice() {
            return Some(self.enter(value, self.level, step, key));
        }
        let level = self.level.inside(key);
        let mut place = self.enter(value, level, step, key);
        if key == "element" && self.is_extra() {
            (place.path, place.touch) = (self.path.clone(), self.touch.clone());
        } else if key == "elements" && level == Level::Element {
            place.elements = Some(Elements { value, path: place.path.as_str().into(), counts: Arc::default() });
        } else if key == "item" && level == Level::Element {
            place = place.by_element_id();
        }
        Some(place)
    }

    pub fn index(&self, index: usize) -> Option<Place<'a>> {
        let value = self.value.as_array()?.get(index)?;
        let id = item_id(value, self.names).filter(|_| self.level.holds_items());
        let place = self.enter(value, self.level.item(), Step::Index(index), id.unwrap_or(&index.to_string()));
        Some(if self.level == Level::Element { place.by_element_id() } else { place })
    }

    /// The values of a list or an object.
    pub fn inside(&self) -> Vec<Place<'a>> {
        match self.value {
            Value::Array(items) => (0..items.len()).filter_map(|i| self.index(i)).collect(),
            Value::Object(map) => map.keys().filter_map(|key| self.key(key)).collect(),
            _ => Vec::new(),
        }
    }

    /// The items of a list, or of the lists of every variant.
    pub fn items(&self) -> Vec<Place<'a>> {
        match self.value {
            Value::Array(_) => self.inside(),
            _ if self.is_choice() => self.inside().iter().flat_map(Place::items).collect(),
            _ => Vec::new(),
        }
    }

    /// The value, or the value of every variant.
    pub fn variants(&self) -> Vec<Place<'a>> {
        if self.is_choice() {
            self.inside().iter().flat_map(Place::variants).collect()
        } else {
            vec![self.clone()]
        }
    }

    /// What holds this place. The whole file has nothing around it.
    pub fn parent(&self, project: &'a Project) -> Option<Place<'a>> {
        Place::walk(project, self.names, &self.steps[..self.steps.len() - 1])
    }

    /// The elements in a list or an element, itself included, at any depth.
    pub fn elements(&self) -> Vec<Place<'a>> {
        let mut found = Vec::new();
        self.each_element(&mut |element| found.push(element.clone()));
        found
    }

    fn each_element(&self, f: &mut dyn FnMut(&Place<'a>)) {
        if self.value.is_array() || self.is_choice_of_lists() {
            return self.inside().iter().for_each(|inner| inner.each_element(f));
        }
        if self.id().is_some() {
            f(self);
        }
        for variant in self.variants() {
            let element = if variant.is_extra() { variant.key("element") } else { Some(variant) };
            for element in element.iter().flat_map(Place::variants) {
                ["children", "item"].iter().filter_map(|key| element.key(key)).for_each(|inner| inner.each_element(f));
            }
        }
    }

    /// How many elements lie inside each other here.
    pub fn nesting(&self) -> usize {
        if self.value.is_array() || self.is_choice() {
            return self.inside().iter().map(Place::nesting).max().unwrap_or(0);
        }
        if self.is_extra() {
            return self.key("element").map_or(0, |element| element.nesting());
        }
        let inner = ["children", "item"].iter().filter_map(|key| self.key(key)).map(|inner| inner.nesting()).max();
        usize::from(self.value.is_object()) + inner.unwrap_or(0)
    }

    fn missing(self, rest: &[&str], project: &Project) -> Miss<'a> {
        let (mut level, mut keys, mut left) = (self.level, Vec::new(), rest);
        while let Some(step) = left.first() {
            let count = if level == Level::Overrides { new_override(left, project, self.names) } else { 1 };
            keys.push(left[..count].join("/"));
            let is_choice = !level.is_named() && self.names.is_choice_key(step);
            level = if is_choice { level } else { level.inside(step) };
            left = &left[count..];
        }
        Miss::Missing { at: Box::new(self), rest: keys }
    }

    /// How many steps of a path the key takes that they lead to here. Only the key of an override can have slashes.
    fn key_steps(&self, rest: &[&str]) -> usize {
        let has = |count: &usize| self.value.get(rest[..*count].join("/")).is_some();
        let longest = if self.level == Level::Overrides { rest.len() } else { 1 };
        (1..=longest).rev().find(has).unwrap_or(1)
    }

    /// Everything these steps lead to.
    fn reach(&self, steps: &[&str]) -> Vec<Place<'a>> {
        if steps.is_empty() {
            return vec![self.clone()];
        }
        let (key, rest) = steps.split_at(self.key_steps(steps));
        self.all(&key.join("/")).iter().flat_map(|place| place.reach(rest)).collect()
    }

    fn wrong(&self, rest: &[&str], message: String) -> Miss<'a> {
        Miss::Wrong { path: join(&self.touch, &rest.join("/")), message }
    }

    /// Everything called `step` here.
    fn all(&self, step: &str) -> Vec<Place<'a>> {
        if self.is_extra() && !["after", "element"].contains(&step) {
            return self.key("element").iter().flat_map(|element| element.all(step)).collect();
        }
        let named = |places: Vec<Place<'a>>| places.into_iter().filter(|place| place.id() == Some(step)).collect();
        match self.key(step) {
            Some(inner) => vec![inner],
            None if self.is_choice_of_lists() || self.value.is_array() && self.level == Level::Element => named(self.elements()),
            None if self.value.is_array() && self.level.holds_items() => named(self.inside()),
            None => Vec::new(),
        }
    }

    /// The item called `rest[0]`: directly in this list, or for elements at any depth.
    fn item(&self, rest: &[&str], project: &Project) -> Result<Place<'a>, Miss<'a>> {
        let named = |places: Vec<Place<'a>>| places.into_iter().filter(|place| place.id() == Some(rest[0])).collect::<Vec<_>>();
        // Only what has the name becomes a place: a long list is gone through for every step of every path.
        let own = self.value.as_array().into_iter().flatten().enumerate().filter(|(_, item)| item_id(item, self.names) == Some(rest[0]));
        let mut found: Vec<Place<'a>> = own.filter_map(|(i, _)| self.index(i)).collect();
        if found.len() > 1 {
            return Err(self.wrong(rest, format!("the id \"{}\" is used more than once; set the whole list", rest[0])));
        }
        if found.is_empty() && self.level == Level::Element {
            found = named(self.elements());
        }
        match found.len() {
            0 => Err(self.clone().missing(rest, project)),
            1 => Ok(found.remove(0)),
            _ => Err(Miss::Several(found.into_iter().map(|place| place.path).collect())),
        }
    }
}

pub fn find<'a>(project: &'a Project, names: &'a Names, path: &str) -> Result<Place<'a>, Miss<'a>> {
    let wrong = |message: &str| Miss::Wrong { path: path.into(), message: message.into() };
    let steps: Vec<&str> = path.split('/').collect();
    if steps.contains(&"") {
        return Err(wrong("a path has no empty steps"));
    }
    let mut place = Place::root(project, names, steps[0]).ok_or_else(|| wrong("a path starts with `script` or `template`"))?;
    let mut rest = &steps[1..];
    while let Some(step) = rest.first() {
        if place.is_extra() && !["after", "element"].contains(step) {
            place = place.key("element").expect("an extra has an element");
            continue;
        }
        let count = place.key_steps(rest);
        place = match place.value {
            Value::Object(_) => match place.key(&rest[..count].join("/")) {
                Some(inner) => inner,
                None if place.is_choice_of_lists() => place.item(rest, project)?,
                None => return Err(place.missing(rest, project)),
            },
            Value::Array(_) if place.level.holds_items() => place.item(rest, project)?,
            Value::Array(_) => return Err(place.wrong(rest, format!("{} is a list without ids: set the whole list", place.path))),
            plain => return Err(place.wrong(rest, format!("{} is {plain}, which has nothing inside", place.path))),
        };
        rest = &rest[count..];
    }
    Ok(place)
}

/// How many steps belong to the key of an override that is not there yet: `label`, or a path into a repeat such as
/// `chapters/filter/label`. The key ends before a property of the element.
fn new_override(rest: &[&str], project: &Project, names: &Names) -> usize {
    let is_property = |step: &str| words_of::<Element>().contains(&step) || names.is_choice_key(step);
    let is_number = |step: &str| step.parse::<usize>().is_ok();
    let mut count = 1;
    while let Some(item) = rest.get(count).filter(|item| !is_property(item)) {
        count += match rest.get(count + 1) {
            // A caption without an item, or a property that does not exist.
            None => return count + usize::from(is_number(item)),
            Some(next) if is_number(item) && is_property(next) && !has_element(project, names, next) => return count + 1,
            Some(_) => 2,
        };
    }
    count
}

fn has_element(project: &Project, names: &Names, id: &str) -> bool {
    let holders = [("script", "scenes"), ("template", "layouts")].into_iter();
    let holders = holders.filter_map(|(root, key)| Place::root(project, names, root)?.key(key)).flat_map(|holders| {
        if holders.level.is_named() {
            holders.inside()
        } else {
            holders.items()
        }
    });
    let lists = holders.chain(Place::root(project, names, "script"));
    let lists = lists.flat_map(|holder| holder.variants()).filter_map(|holder| holder.key("elements"));
    lists.flat_map(|list| list.elements()).any(|element| element.id() == Some(id))
}

/// Every value that a name from the history stands for: elements of one id in several variants share theirs.
pub fn values<'a>(project: &'a Project, names: &'a Names, touch: &str) -> Vec<&'a Value> {
    let steps: Vec<&str> = touch.split('/').collect();
    let root = Place::root(project, names, steps[0]);
    root.iter().flat_map(|root| root.reach(&steps[1..])).map(|place| place.value).collect()
}

/// The ids that a list has had, by its name in the history.
pub type Taken<'a> = Option<&'a dyn Fn(&str) -> Vec<String>>;

/// A clip, an effect or a motion entry without an id, and one it can have.
pub struct Nameless {
    pub steps: Vec<Step>,
    pub path: String,
    pub id: String,
}

impl Nameless {
    pub fn finding(&self, output: &str) -> Finding {
        let list = ["clips", "effects"].into_iter().find(|list| self.path.contains(&format!("/{list}/"))).unwrap_or("motion");
        let message = format!("{}: every item of `{list}` needs an id of its own", self.path);
        let fix = format!("add \"id\": \"{}\" in the file, or set the whole `{list}`", self.id);
        Finding { outputs: vec![output.into()], ..Finding::error("missing-id", &self.path, message, Some(fix)) }
    }
}

/// The clips and motion entries without an id. Each gets the lowest number that neither its list nor `taken` has. Without `taken`
/// nobody knows which numbers were in use before, so the id is made from the content: an old one can only return with the same item.
pub fn missing_ids(project: &Project, names: &Names, taken: Taken) -> Vec<Nameless> {
    let mut found = Vec::new();
    for root in ["script", "template"].iter().filter_map(|root| Place::root(project, names, root)) {
        root.collect_nameless(taken, &mut found);
    }
    found
}

impl Place<'_> {
    fn collect_nameless(&self, taken: Taken, found: &mut Vec<Nameless>) {
        let prefix = match self.level {
            Level::Clip => "c",
            Level::Motion => "m",
            Level::Effect => "e",
            _ => "",
        };
        if !self.value.is_array() || prefix.is_empty() {
            return self.inside().iter().filter(|inner| inner.level != Level::Plain).for_each(|inner| inner.collect_nameless(taken, found));
        }
        let own = |item: &Place| item.variants().iter().find_map(|entry| entry.value.get("id")?.as_str().map(String::from));
        let items = self.inside();
        let nameless = |entry: &Place| entry.value.as_object().is_some_and(|map| !map.contains_key("id"));
        if !items.iter().flat_map(Place::variants).any(|entry| nameless(&entry)) {
            return;
        }
        let mut used: Vec<String> = items.iter().filter_map(own).collect();
        used.extend(taken.iter().flat_map(|taken| taken(&self.touch)));
        for item in &items {
            let mut id = own(item);
            for entry in item.variants().into_iter().filter(nameless) {
                let choose = || {
                    let hash = blake3::hash(item.value.to_string().as_bytes()).to_hex();
                    let from_content = (4..=hash.len()).map(|n| format!("{prefix}-{}", &hash[..n]));
                    let mut numbers = (1..).map(|n| format!("{prefix}{n}"));
                    let equals = (1..).map(|n| format!("{prefix}-{hash}-{n}"));
                    let is_free = |id: &String| !used.contains(id);
                    let id = if taken.is_some() { numbers.find(is_free) } else { from_content.chain(equals).find(is_free) };
                    id.expect("numbers do not run out")
                };
                let id = id.get_or_insert_with(choose).clone();
                used.push(id.clone());
                found.push(Nameless { steps: entry.steps, path: entry.path, id });
            }
        }
    }
}

/// Puts an id into an item, or into each of its variants, where there is none.
pub fn give_id(item: &mut Value, names: &Names, id: &str) {
    let Some(map) = item.as_object_mut().filter(|map| !map.contains_key("id")) else { return };
    if names.is_choice(map) {
        map.values_mut().for_each(|entry| give_id(entry, names, id));
    } else {
        map.shift_insert(0, "id".into(), json!(id));
    }
}

/// The ids of clips or motion entries in a list, by its name in the history. The lists of all variants count as one.
pub fn ids_in(project: &Project, list: &str) -> Vec<String> {
    fn collect(list: &Value, names: &Names, ids: &mut Vec<String>) {
        match list {
            Value::Array(items) => ids.extend(items.iter().filter_map(|item| item_id(item, names)).map(String::from)),
            Value::Object(variants) => variants.values().for_each(|list| collect(list, names, ids)),
            _ => {}
        }
    }
    let names = Names::of(&project.script).unwrap_or_default();
    let mut around = list;
    while let Some((outer, _)) = around.rsplit_once('/').filter(|(_, step)| names.is_choice_key(step)) {
        around = outer;
    }
    let mut ids = Vec::new();
    values(project, &names, around).into_iter().for_each(|list| collect(list, &names, &mut ids));
    ids
}
