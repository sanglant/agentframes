//! Changes to a project as a list of small operations, each of which can be taken back.

use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::path::{find, give_id, ids_in, item_id, join, missing_ids, usable, value_mut, Miss, Place, Step, Taken};
use super::refs::{Gap, Index, Kind, Readers, Ref};
use super::variant::{Level, Names};
use super::{same, Project};

/// `before` names a neighbour in the same list; without it the item goes to the end.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
pub enum Op {
    /// Writes a value and creates the objects around it that are missing.
    Set {
        path: String,
        value: Value,
    },
    Remove {
        path: String,
    },
    /// `path` is the list.
    Insert {
        path: String,
        value: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<String>,
    },
    /// Moves an item in its list. For a key it changes only where the key stands in the file.
    Move {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<String>,
    },
    /// Changes an id or a name, and every reference to it.
    Rename {
        path: String,
        id: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Applied {
    /// Leads back to the state before.
    pub inverse: Vec<Op>,
    /// The properties that were written. `<list>//order` is the order of a list, `<item>//place` its position and
    /// `<item>//name` its name: an empty step cannot be an id.
    pub touched: Vec<String>,
    /// The operations as they were applied: with an id for each clip and motion entry that came without one.
    pub ops: Vec<Op>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum OpError {
    /// The place is missing, taken or of another shape than the operation needs.
    Place { path: String, message: String },
    /// Something to be removed is still used at these places.
    InUse(Vec<String>),
}

impl fmt::Display for OpError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            OpError::Place { path, message } => write!(f, "{path}: {message}"),
            OpError::InUse(uses) => write!(f, "still in use at {}", uses.join(", ")),
        }
    }
}

impl std::error::Error for OpError {}

pub use super::diff::diff;

pub(super) const ORDER: &str = "//order";
pub(super) const PLACE: &str = "//place";
pub(super) const NAME: &str = "//name";

/// serde_json gives up on reading a file at 128 levels, and the history stores the files a little deeper.
const DEEPEST: usize = 120;

type Done = Result<Applied, OpError>;

/// Applies all operations, or none if one of them fails.
pub fn apply(project: &mut Project, ops: &[Op]) -> Done {
    replay(project, ops, |_| true, Some(&|_| Vec::new()))
}

/// `guarded` tells for which kinds of names removing one that is in use is refused. Without `taken`, missing ids stay missing.
pub(super) fn replay(project: &mut Project, ops: &[Op], guarded: impl Fn(Kind) -> bool, taken: Taken) -> Done {
    let mut after = project.clone();
    let mut applied = Applied::default();
    let mut lost: Vec<Gap> = Vec::new();
    for op in ops {
        let before = matches!(op, Op::Remove { .. }).then(|| gaps(&after));
        let done = one(&mut after, op, taken)?;
        if let Some(before) = before {
            let missed = |gap: &Gap| !before.iter().any(|known| same_gap(known, gap));
            lost.extend(gaps(&after).into_iter().filter(|gap| guarded(gap.kind) && missed(gap)));
        }
        applied.inverse.splice(0..0, done.inverse);
        applied.ops.extend(if done.ops.is_empty() { vec![op.clone()] } else { done.ops });
        let new: Vec<String> = done.touched.into_iter().filter(|path| !applied.touched.contains(path)).collect();
        let mut seen = BTreeSet::new();
        applied.touched.extend(new.into_iter().filter(|path| seen.insert(path.clone())));
    }
    for (path, value) in [("script", &after.script), ("template", &after.template)] {
        if too_deep(value, DEEPEST) {
            return refused(path, "the file is nested too deep to be read again");
        }
    }
    if !lost.is_empty() {
        let left = gaps(&after).into_iter().filter(|gap| lost.iter().any(|known| same_gap(known, gap)));
        let uses: BTreeSet<String> = left.map(|gap| gap.path).collect();
        if !uses.is_empty() {
            return Err(OpError::InUse(uses.into_iter().collect()));
        }
    }
    *project = after;
    Ok(applied)
}

fn same_gap(a: &Gap, b: &Gap) -> bool {
    (a.kind, &a.name, &a.home) == (b.kind, &b.name, &b.home)
}

fn gaps(project: &Project) -> Vec<Gap> {
    let names = Names::of(&project.script).unwrap_or_default();
    let gaps = Index::of(project, &names).gaps();
    gaps.into_iter().map(|(gap, _)| gap).collect()
}

fn refused<T>(path: &str, message: impl Into<String>) -> Result<T, OpError> {
    Err(OpError::Place { path: path.into(), message: message.into() })
}

fn missing(at: &Place, rest: &[String]) -> OpError {
    let what = if at.value.is_array() || at.level.holds_items() { "no item" } else { "nothing" };
    OpError::Place { path: join(&at.touch, &rest.join("/")), message: format!("there is {what} called \"{}\" in {}", rest[0], at.path) }
}

fn miss(miss: Miss) -> OpError {
    match miss {
        Miss::Missing { at, rest } => missing(&at, &rest),
        Miss::Several(paths) => {
            let message = format!("several elements have this id; choose one of {}", paths.join(", "));
            OpError::Place { path: paths[0].clone(), message }
        }
        Miss::Wrong { path, message } => OpError::Place { path, message },
    }
}

fn one(project: &mut Project, op: &Op, taken: Taken) -> Done {
    let names = Names::of(&project.script).unwrap_or_default();
    match op {
        Op::Set { path, value } => set(project, &names, path, value, taken),
        Op::Remove { path } => remove(project, &names, path),
        Op::Insert { path, value, before } => insert(project, &names, path, value, before.as_deref(), taken),
        Op::Move { path, before } => shift(project, &names, path, before.as_deref()),
        Op::Rename { path, id } => rename(project, &names, path, id),
    }
}

fn too_deep(value: &Value, left: usize) -> bool {
    match value {
        Value::Array(items) => left == 0 || items.iter().any(|item| too_deep(item, left - 1)),
        Value::Object(map) => left == 0 || map.values().any(|item| too_deep(item, left - 1)),
        _ => false,
    }
}

/// Gives an id to every clip and motion entry in the value just written at `steps`, and returns the value.
fn name_items(project: &mut Project, before: &Project, steps: &[Step], taken: Taken) -> Value {
    if let Some(taken) = taken {
        let names = Names::of(&project.script).unwrap_or_default();
        let used = |list: &str| [ids_in(before, list), taken(list)].concat();
        for item in missing_ids(project, &names, Some(&used)).iter().filter(|item| item.steps.starts_with(steps)) {
            give_id(value_mut(project, &item.steps), &names, &item.id);
        }
    }
    value_mut(project, steps).clone()
}

fn walk<'a>(project: &'a Project, names: &'a Names, steps: &[Step]) -> Place<'a> {
    Place::walk(project, names, steps).expect("the steps come from this project")
}

fn holder<'a>(project: &'a Project, place: &Place<'a>, path: &str) -> Result<Place<'a>, OpError> {
    let whole = || OpError::Place { path: path.into(), message: "the whole file can only be set".into() };
    if place.steps.len() == 1 {
        return Err(whole());
    }
    place.parent(project).ok_or_else(whole)
}

/// The path that `Set` needs to put a value back here, even if it is an element with another id.
fn way(project: &Project, place: &Place) -> String {
    match (place.steps.last(), place.parent(project)) {
        (Some(Step::Key(key)), Some(parent)) if place.steps.len() > 1 => join(&parent.path, key),
        _ => place.path.clone(),
    }
}

/// The names under which others may have changed what is here, elements inside included.
fn touches(project: &Project, place: &Place) -> Vec<String> {
    let mut touched = vec![place.touch.clone()];
    if let Some(parent) = place.parent(project).filter(|_| place.steps.len() > 1) {
        touched.push(match place.steps.last() {
            Some(Step::Key(key)) if parent.is_extra() && key == "element" => place.touch.clone(),
            Some(Step::Key(key)) => join(&parent.touch, key),
            _ => join(&parent.touch, place.id().unwrap_or_default()),
        });
    }
    if place.level == Level::Element {
        touched.extend(place.elements().into_iter().map(|element| element.touch));
    }
    touched
}

/// The ids of the items around and at this place.
fn ids_on_way(project: &Project, names: &Names, steps: &[Step]) -> Vec<Option<String>> {
    let is_item = |place: &Place, last: bool| match place.steps.last() {
        Some(Step::Index(_)) => true,
        Some(Step::Key(key)) => key == "item" && place.level == Level::Element && !last,
        None => false,
    };
    let places = (1..=steps.len()).filter_map(|n| Place::walk(project, names, &steps[..n]));
    places.filter(|place| is_item(place, place.steps.len() == steps.len())).map(|place| place.id().map(String::from)).collect()
}

fn keep_ids(before: Vec<Option<String>>, project: &Project, names: &Names, steps: &[Step], path: &str) -> Result<(), OpError> {
    if ids_on_way(project, names, steps) != before {
        return refused(path, "this would change or drop the id of an item; use `rename` for that");
    }
    Ok(())
}

fn set(project: &mut Project, names: &Names, path: &str, value: &Value, taken: Taken) -> Done {
    if too_deep(value, DEEPEST) {
        return refused(path, "the value is nested too deep");
    }
    let before = project.clone();
    let place = match find(&before, names, path) {
        Ok(place) => place,
        Err(Miss::Missing { at, rest }) => {
            let (at_steps, at_path) = (at.steps.clone(), at.path.clone());
            creatable(&at, &rest, names)?;
            let steps: Vec<Step> = at_steps.iter().cloned().chain(rest.iter().cloned().map(Step::Key)).collect();
            let ids = ids_on_way(project, names, &steps);
            create(project, &at_steps, &rest, value.clone());
            keep_ids(ids, project, names, &steps, path)?;
            let ops = vec![Op::Set { path: path.into(), value: name_items(project, &before, &steps, taken) }];
            let touched = touches(project, &walk(project, names, &steps));
            return Ok(Applied { inverse: uncreate(&at_path, &rest), touched, ops });
        }
        Err(other) => return Err(miss(other)),
    };
    let mut value = value.clone();
    if let (Some(Step::Index(_)), Level::Clip | Level::Motion, Some(id)) = (place.steps.last(), place.level, place.id()) {
        // The path says already which item this is.
        give_id(&mut value, names, id);
    }
    if place.steps.len() == 1 && !value.is_object() {
        return refused(path, "the file must hold one JSON object");
    }
    let inverse = vec![Op::Set { path: way(&before, &place), value: place.value.clone() }];
    let mut touched = touches(&before, &place);
    let ids = ids_on_way(&before, names, &place.steps);
    *value_mut(project, &place.steps) = value;
    keep_ids(ids, project, names, &place.steps, path)?;
    let value = name_items(project, &before, &place.steps, taken);
    if same(place.value, &value) {
        return Ok(Applied::default());
    }
    let ops = vec![Op::Set { path: path.into(), value }];
    touched.extend(touches(project, &walk(project, names, &place.steps)));
    Ok(Applied { inverse, touched, ops })
}

/// Whether `rest` can be written into the object `at`: only plain objects come into being on the way.
fn creatable(at: &Place, rest: &[String], names: &Names) -> Result<(), OpError> {
    let is_choice = at.is_choice();
    let into_list = at.id().is_none() && at.level == Level::Element && is_choice && !names.is_choice_key(&rest[0]);
    if at.value.is_array() || into_list {
        return Err(missing(at, rest));
    }
    let mut level = at.level;
    for (i, step) in rest.iter().enumerate() {
        let chosen = !level.is_named() && names.is_choice_key(step) && (i > 0 || is_choice);
        level = if chosen { level } else { level.inside(step) };
        if level.holds_items() && rest.get(i + 1).is_some_and(|next| !names.is_choice_key(next)) {
            return refused(&join(&at.touch, &rest.join("/")), format!("there is no item called \"{}\"; use `insert`", rest[i + 1]));
        }
    }
    Ok(())
}

fn create(project: &mut Project, at: &[Step], rest: &[String], value: Value) {
    let inner = rest[1..].iter().rev().fold(value, |value, key| json!({ (key): value }));
    value_mut(project, at)[rest[0].as_str()] = inner;
}

/// Takes away what `create` made, innermost first.
fn uncreate(at: &str, rest: &[String]) -> Vec<Op> {
    (1..=rest.len()).rev().map(|n| Op::Remove { path: join(at, &rest[..n].join("/")) }).collect()
}

/// The next item's id. `Err` if there is one that cannot be named, so that only the whole list can be put back.
fn next_id(list: &Place, index: usize) -> Result<Option<String>, ()> {
    let Some(next) = list.index(index + 1) else { return Ok(None) };
    let id = next.id().filter(|id| list.inside().iter().filter(|item| item.id() == Some(id)).count() == 1);
    id.map(|id| Some(id.to_string())).ok_or(())
}

fn next_key(object: &Place, key: &str) -> Option<String> {
    object.value.as_object()?.keys().skip_while(|k| *k != key).nth(1).cloned()
}

fn remove(project: &mut Project, names: &Names, path: &str) -> Done {
    let place = find(project, names, path).map_err(miss)?;
    let parent = holder(project, &place, path)?;
    let mut touched = touches(project, &place);
    let (steps, value) = (place.steps.clone(), place.value.clone());
    let (last, around) = steps.split_last().expect("a place has steps");
    let inverse = match last {
        Step::Index(i) => vec![match next_id(&parent, *i) {
            Ok(before) => Op::Insert { path: parent.path.clone(), value, before },
            Err(()) => {
                touched.push(parent.touch.clone());
                Op::Set { path: way(project, &parent), value: parent.value.clone() }
            }
        }],
        Step::Key(key) => {
            let path = way(project, &place);
            let back = next_key(&parent, key).map(|next| Op::Move { path: path.clone(), before: Some(next) });
            [Op::Set { path, value }].into_iter().chain(back).collect()
        }
    };
    let guarded = if matches!(last, Step::Key(_)) { &steps } else { around };
    let ids = ids_on_way(project, names, guarded);
    match (last, value_mut(project, around)) {
        (Step::Index(i), Value::Array(items)) => drop(items.remove(*i)),
        // `remove` would put the last key in its place.
        (Step::Key(key), Value::Object(map)) => drop(map.shift_remove(key)),
        _ => unreachable!("the step was found here"),
    }
    keep_ids(ids, project, names, guarded, path)?;
    Ok(Applied { inverse, touched, ops: Vec::new() })
}

fn insert(project: &mut Project, names: &Names, path: &str, value: &Value, before: Option<&str>, taken: Taken) -> Done {
    if too_deep(value, DEEPEST) {
        return refused(path, "the value is nested too deep");
    }
    let mut undo_list = Vec::new();
    let steps = match find(project, names, path) {
        Ok(place) if place.value.is_array() && place.level.holds_items() => place.steps,
        Ok(place) => return refused(&place.touch, "this is no list of items with ids; use `set`"),
        Err(Miss::Missing { at, rest }) => {
            creatable(&at, &rest, names)?;
            let (at_steps, at_path) = (at.steps.clone(), at.path.clone());
            create(project, &at_steps, &rest, json!([]));
            undo_list = uncreate(&at_path, &rest);
            let steps: Vec<Step> = at_steps.into_iter().chain(rest.into_iter().map(Step::Key)).collect();
            if !walk(project, names, &steps).level.holds_items() {
                return refused(path, "this is no list of items with ids; use `set`");
            }
            steps
        }
        Err(other) => return Err(miss(other)),
    };

    let list = walk(project, names, &steps);
    let position = |id: &str| list.inside().iter().position(|item| item.id() == Some(id));
    if let Some(id) = item_id(value, names) {
        if !usable(id) {
            return refused(&list.touch, format!("the id \"{id}\" is empty or has a slash"));
        }
        if position(id).is_some() {
            return refused(&join(&list.touch, id), "there is already an item with this id");
        }
    }
    let index = match before {
        Some(id) => position(id).ok_or_else(|| missing(&list, &[id.to_string()]))?,
        None => list.value.as_array().map_or(0, Vec::len),
    };
    let old = project.clone();
    value_mut(project, &steps).as_array_mut().expect("checked above").insert(index, value.clone());
    let item: Vec<Step> = steps.iter().cloned().chain([Step::Index(index)]).collect();
    let value = name_items(project, &old, &item, taken);
    let item = walk(project, names, &steps).index(index).expect("just inserted");
    if item.id().is_none() {
        return refused(path, "the item needs an `id`");
    }
    let inverse = [Op::Remove { path: item.path.clone() }].into_iter().chain(undo_list).collect();
    let ops = vec![Op::Insert { path: path.into(), value, before: before.map(String::from) }];
    Ok(Applied { inverse, touched: touches(project, &item), ops })
}

fn shift(project: &mut Project, names: &Names, path: &str, before: Option<&str>) -> Done {
    let place = find(project, names, path).map_err(miss)?;
    let parent = holder(project, &place, path)?;
    let (last, around) = place.steps.split_last().expect("a place has steps");
    match last {
        Step::Index(from) => {
            let position = |id: &str| parent.inside().iter().position(|item| item.id() == Some(id));
            let to = match before {
                Some(id) => position(id).ok_or_else(|| missing(&parent, &[id.to_string()]))?,
                None => parent.inside().len(),
            };
            if to == *from || to == from + 1 {
                return Ok(Applied::default());
            }
            let mut touched = vec![format!("{}{ORDER}", parent.touch), format!("{}{PLACE}", place.touch)];
            let inverse = vec![match next_id(&parent, *from) {
                Ok(before) => Op::Move { path: place.path.clone(), before },
                Err(()) => {
                    touched.push(parent.touch.clone());
                    Op::Set { path: way(project, &parent), value: parent.value.clone() }
                }
            }];
            let (from, around) = (*from, around.to_vec());
            let items = value_mut(project, &around).as_array_mut().expect("an index leads into a list");
            let item = items.remove(from);
            items.insert(if to > from { to - 1 } else { to }, item);
            Ok(Applied { inverse, touched, ops: Vec::new() })
        }
        Step::Key(key) => {
            let keys: Vec<String> = parent.value.as_object().into_iter().flatten().map(|(key, _)| key.clone()).collect();
            if let Some(before) = before.filter(|before| !keys.iter().any(|key| key == before)) {
                return Err(missing(&parent, &[before.to_string()]));
            }
            let next = next_key(&parent, key);
            if before == Some(key) || next.as_deref() == before {
                return Ok(Applied::default());
            }
            let inverse = vec![Op::Move { path: way(project, &place), before: next }];
            let touched = vec![format!("{}{PLACE}", join(&parent.touch, key))];
            let (key, around) = (key.clone(), around.to_vec());
            let map = value_mut(project, &around).as_object_mut().expect("a key leads into an object");
            let value = map.shift_remove(&key).expect("found above");
            let to = before.and_then(|before| map.keys().position(|key| key == before)).unwrap_or(map.len());
            map.shift_insert(to, key, value);
            Ok(Applied { inverse, touched, ops: Vec::new() })
        }
    }
}

type Reads = Box<dyn Fn(&Index, &Ref) -> bool>;

/// Everything that carries a name: items by the steps to them, or keys of an object.
struct Named {
    items: Vec<Vec<Step>>,
    /// Who looks the name up.
    reads: Reads,
}

/// Whether a place is named by its key, not by an id.
fn is_key(place: &Place) -> bool {
    matches!(place.steps.last(), Some(Step::Key(key)) if key != "item" || place.level != Level::Element)
}

/// The scene or layout a place is in.
fn owner(project: &Project, names: &Names, steps: &[Step]) -> Option<String> {
    let mut places = (2..=steps.len()).filter_map(|n| Place::walk(project, names, &steps[..n]));
    let owner = places.find(|place| {
        let around = &steps[..place.steps.len() - 1];
        let level = Place::walk(project, names, around).map(|around| around.level);
        match place.steps.last() {
            Some(Step::Index(_)) => level == Some(Level::Scene),
            Some(Step::Key(_)) => level == Some(Level::Layouts),
            None => false,
        }
    })?;
    match owner.steps.last() {
        Some(Step::Key(name)) => Some(name.clone()),
        _ => owner.id().map(String::from),
    }
}

/// What a rename of this place has to change together.
fn named(project: &Project, names: &Names, index: &Index, place: &Place, [old, new]: [&str; 2], path: &str) -> Result<Named, OpError> {
    let home = owner(project, names, &place.steps);
    let scenes = Place::root(project, names, "script").and_then(|script| script.key("scenes"));
    let with_id = |places: Vec<Place>, id: &str| -> Vec<Vec<Step>> {
        places.into_iter().filter(|place| place.id() == Some(id)).map(|place| place.steps).collect()
    };
    let everywhere = |kind: Kind, items: Vec<Vec<Step>>| Ok(Named { items, reads: Box::new(move |_: &Index, r: &Ref| r.kind == kind) });
    if is_key(place) {
        let parent = holder(project, place, path)?;
        let collection = place.steps.len().checked_sub(2).map(|i| &place.steps[i]);
        let collection = match collection {
            Some(Step::Key(key)) => key.as_str(),
            _ => "",
        };
        return match (parent.level, collection) {
            _ if parent.is_choice() => refused(path, "a variant is renamed in `languages`, `cuts` or `formats`"),
            (Level::Named, "colors") => everywhere(Kind::Color, vec![place.steps.clone()]),
            (Level::Named, "fonts") => everywhere(Kind::Font, vec![place.steps.clone()]),
            (Level::Named, "text") => everywhere(Kind::Style, vec![place.steps.clone()]),
            (Level::Presets, _) => everywhere(Kind::Preset, vec![place.steps.clone()]),
            (Level::Layouts, _) => everywhere(Kind::Layout, vec![place.steps.clone()]),
            (Level::Named, "cues") => shared(scenes, index, Kind::Cue, [old, new], &home.unwrap_or_default()),
            (Level::Fields, _) => shared(scenes, index, Kind::Field, [old, new], &home.unwrap_or_default()),
            _ => refused(path, "only items, tokens, presets, layouts, cues and fields have a name to change"),
        };
    }
    match place.level {
        Level::Scene => everywhere(Kind::Scene, with_id(scenes.iter().flat_map(Place::items).collect(), old)),
        Level::Clip => shared(scenes, index, Kind::Clip, [old, new], &home.unwrap_or_default()),
        Level::Element => {
            let home = home.unwrap_or_default();
            let is_layout = place.steps[0] == Step::Key("template".into());
            let has = |list: Option<&[(String, bool)]>| list.is_some_and(|ids| ids.iter().any(|(id, _)| id == old));
            if is_layout {
                let torn = |scene: &&super::refs::Scene| {
                    let others = scene.layouts.iter().filter(|layout| **layout != home).any(|layout| has(index.layout(layout)));
                    scene.layouts.contains(&home) && others
                };
                if let Some(scene) = index.scenes.iter().find(torn) {
                    let message = format!("scene \"{}\" also uses another layout with an element \"{old}\"", scene.id);
                    return refused(path, message);
                }
            }
            let depth = place.steps.iter().position(|step| *step == Step::Key("elements".into())).unwrap_or(0);
            let list = walk(project, names, &place.steps[..=depth]);
            let reads = move |index: &Index, r: &Ref| {
                let here = match &r.readers {
                    Readers::Scene(id) if !is_layout => *id == home,
                    Readers::Scene(_) => index.scenes_reading(&r.readers).iter().any(|scene| scene.layouts.contains(&home)),
                    Readers::Layouts(layouts) => is_layout && layouts.contains(&home),
                    _ => false,
                };
                here && matches!(r.kind, Kind::Element | Kind::Slot)
            };
            Ok(Named { items: with_id(list.elements(), old), reads: Box::new(reads) })
        }
        _ => Ok(Named { items: vec![place.steps.clone()], reads: Box::new(|_: &Index, _: &Ref| false) }),
    }
}

/// A name of one scene that a shared layout may use, so that other scenes have to follow.
fn shared(scenes: Option<Place>, index: &Index, kind: Kind, [old, new]: [&str; 2], scene: &str) -> Result<Named, OpError> {
    let sharing = index.sharing(kind, old, scene);
    let mut items = Vec::new();
    for scene in scenes.iter().flat_map(Place::items).filter(|item| item.id().is_some_and(|id| sharing.contains(id))) {
        for entry in scene.variants() {
            let key = match kind {
                Kind::Clip => "clips",
                Kind::Cue => "cues",
                _ => "fields",
            };
            let Some(list) = entry.key(key) else { continue };
            let found = if kind == Kind::Clip { list.items() } else { list.key(old).into_iter().collect() };
            let is_taken = if kind == Kind::Clip { found.iter().any(|clip| clip.id() == Some(new)) } else { list.key(new).is_some() };
            if is_taken {
                return refused(&join(&list.touch, new), format!("the name \"{new}\" is taken in a scene that shares a layout"));
            }
            let is_old = |place: &Place| kind != Kind::Clip || place.id() == Some(old);
            items.extend(found.into_iter().filter(is_old).map(|place| place.steps));
        }
    }
    let reads =
        move |index: &Index, r: &Ref| r.kind == kind && index.scenes_reading(&r.readers).iter().any(|scene| sharing.contains(&scene.id));
    Ok(Named { items, reads: Box::new(reads) })
}

/// The tracks that change a value of this effect, each with its name.
fn tracks_of<'a>(project: &'a Project, names: &'a Names, effect: &Place, id: &str) -> Vec<(Place<'a>, String)> {
    let list = effect.steps.iter().rposition(|step| matches!(step, Step::Key(key) if key == "effects"));
    let Some(element) = list.filter(|_| effect.level == Level::Effect).and_then(|at| Place::walk(project, names, &effect.steps[..at]))
    else {
        return Vec::new();
    };
    let entries = element.key("motion").into_iter().flat_map(|motion| motion.variants()).flat_map(|motion| motion.inside());
    let entries = entries.flat_map(|entry| entry.variants());
    let tracks = entries.filter_map(|entry| entry.key("tracks")).flat_map(|tracks| tracks.variants()).flat_map(|tracks| tracks.inside());
    let named = tracks.filter_map(|track| match track.steps.last() {
        Some(Step::Key(key)) if key.strip_prefix(id).is_some_and(|rest| rest.starts_with('.')) => Some((track.clone(), key.clone())),
        _ => None,
    });
    named.collect()
}

fn rename(project: &mut Project, names: &Names, path: &str, new: &str) -> Done {
    let place = find(project, names, path).map_err(miss)?;
    holder(project, &place, path)?;
    let old = match (place.steps.last(), place.id()) {
        (Some(Step::Key(key)), _) if is_key(&place) => key.clone(),
        (_, Some(id)) => id.to_string(),
        _ => return refused(path, "this item has no id"),
    };
    if old == new {
        return Ok(Applied::default());
    }
    if !usable(new) {
        return refused(path, "a name is not empty and has no slash");
    }
    let index = Index::of(project, names);
    let named = named(project, names, &index, &place, [&old, new], path)?;
    let mut touched = Vec::new();
    for steps in &named.items {
        let (item, around) = (walk(project, names, steps), walk(project, names, &steps[..steps.len() - 1]));
        let taken = if is_key(&item) {
            around.key(new).is_some()
        } else {
            around.inside().iter().any(|other| other.id() == Some(new))
                || (item.level == Level::Element && element_exists(project, names, &item, new))
        };
        if taken {
            return refused(&join(&around.touch, new), format!("the name \"{new}\" is taken"));
        }
        touched.extend([join(&around.touch, &old), item.touch]);
    }
    // Afterwards nobody could tell these references from the renamed ones.
    let meant = |r: &&Ref, name: &str| r.name == name && (named.reads)(&index, r);
    if let Some(r) = index.refs.iter().find(|r| meant(r, new)) {
        return refused(&r.place.touch, format!("this already refers to \"{new}\", which does not exist yet"));
    }
    let refs: Vec<&Ref> = index.refs.iter().filter(|r| meant(r, &old)).collect();
    // The new name of each key. A path into a repeat changes only in the steps that have the name.
    let mut keys: Vec<(Vec<Step>, String)> = Vec::new();
    for r in refs.iter().filter(|r| r.is_key) {
        let Some(Step::Key(key)) = r.place.steps.last() else { continue };
        let known = keys.iter().position(|(steps, _)| *steps == r.place.steps).unwrap_or_else(|| {
            keys.push((r.place.steps.clone(), key.clone()));
            keys.len() - 1
        });
        let renamed = &mut keys[known].1;
        *renamed = match r.part {
            Some(part) => renamed.split('/').enumerate().map(|(i, step)| if i == part { new } else { step }).collect::<Vec<_>>().join("/"),
            None => new.into(),
        };
    }
    // The tracks of the element name a value of an effect as `id.value`.
    let tracks = tracks_of(project, names, &place, &old);
    for (track, key) in &tracks {
        keys.push((track.steps.clone(), key.replacen(&old, new, 1)));
    }
    let values: Vec<Vec<Step>> = refs.iter().filter(|r| !r.is_key).map(|r| r.place.steps.clone()).collect();
    let tracks = tracks.iter().flat_map(|(track, key)| {
        let around = track.touch.strip_suffix(key.as_str()).unwrap_or_default();
        [track.touch.clone(), format!("{around}{}", key.replacen(&old, new, 1))]
    });
    let touched_refs: Vec<String> = refs.iter().map(|r| r.place.touch.clone()).chain(tracks).collect();
    let (first, items) = (place.steps.clone(), named.items);
    let item_keys: Vec<bool> = items.iter().map(|steps| is_key(&walk(project, names, steps))).collect();

    for steps in &values {
        *value_mut(project, steps) = json!(new);
    }
    // Renaming a key changes the steps to everything inside, so the innermost goes first.
    let mut renamed = keys;
    renamed.extend(items.iter().zip(&item_keys).filter(|(_, is_key)| **is_key).map(|(steps, _)| (steps.clone(), new.to_string())));
    renamed.sort_by_key(|(steps, _)| std::cmp::Reverse(steps.len()));
    for (steps, _) in items.iter().zip(&item_keys).filter(|(_, is_key)| !**is_key) {
        set_id(value_mut(project, steps), names, new);
    }
    for (steps, new) in &renamed {
        let (last, around) = steps.split_last().expect("a key has steps");
        let (Step::Key(key), Value::Object(map)) = (last, value_mut(project, around)) else { continue };
        if map.contains_key(new) {
            return refused(path, format!("the name \"{new}\" is taken"));
        }
        *map = std::mem::take(map).into_iter().map(|(k, v)| if k == *key { (new.clone(), v) } else { (k, v) }).collect::<Map<_, _>>();
    }

    let followed = |steps: &[Step]| -> Vec<Step> {
        let mut steps = steps.to_vec();
        for (key, new) in renamed.iter().filter(|(key, _)| steps.starts_with(key)).collect::<Vec<_>>() {
            steps[key.len() - 1] = Step::Key(new.clone());
        }
        steps
    };
    let after = walk(project, names, &followed(&first));
    let inverse = vec![Op::Rename { path: after.path.clone(), id: old }];
    touched.extend(items.iter().map(|steps| format!("{}{NAME}", walk(project, names, &followed(steps)).touch)));
    touched.extend(touched_refs);
    Ok(Applied { inverse, touched, ops: Vec::new() })
}

fn element_exists(project: &Project, names: &Names, element: &Place, id: &str) -> bool {
    let depth = element.steps.iter().position(|step| *step == Step::Key("elements".into())).unwrap_or(0);
    walk(project, names, &element.steps[..=depth]).elements().iter().any(|other| other.id() == Some(id))
}

fn set_id(item: &mut Value, names: &Names, new: &str) {
    let Some(map) = item.as_object_mut() else { return };
    if let Some(id) = map.get_mut("id") {
        *id = json!(new);
    } else if names.is_choice(map) {
        map.values_mut().for_each(|entry| set_id(entry, names, new));
    } else if let Some(element) = map.get_mut("element") {
        set_id(element, names, new);
    }
}
