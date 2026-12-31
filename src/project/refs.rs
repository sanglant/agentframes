//! Which names a project uses where: for renaming, for refusing to remove what is in use, and for names that lead nowhere.

use std::collections::BTreeSet;

use serde_json::Value;

use super::path::{Place, Step};
use super::variant::{Level, Names};
use super::Project;
use crate::color;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Color,
    Font,
    Style,
    Preset,
    Layout,
    Scene,
    Element,
    /// An element of the kind `clip`.
    Slot,
    Clip,
    Cue,
    Field,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Color => "colour",
            Kind::Font => "font",
            Kind::Style => "text style",
            Kind::Preset => "preset",
            Kind::Layout => "layout",
            Kind::Scene => "scene",
            Kind::Element => "element",
            Kind::Slot => "clip element",
            Kind::Clip => "clip",
            Kind::Cue => "cue",
            Kind::Field => "field",
        }
    }

    /// What a plain text under this key names. Inside the format's own objects each of these keys has one meaning.
    fn of_key(key: &str) -> Option<Kind> {
        Some(match key {
            "fill" | "color" => Kind::Color,
            "font" => Kind::Font,
            "style" => Kind::Style,
            "preset" => Kind::Preset,
            "layout" => Kind::Layout,
            "scene" => Kind::Scene,
            "after" | "child" | "look_at" | "video" => Kind::Element,
            "slot" => Kind::Slot,
            "clip" => Kind::Clip,
            "cue" => Kind::Cue,
            "field" => Kind::Field,
            // Values of effects and transitions.
            _ if key.ends_with("_color") => Kind::Color,
            _ => return None,
        })
    }
}

/// The scenes in which a name is looked up.
#[derive(Clone, Debug, PartialEq)]
pub enum Readers {
    Scene(String),
    Layouts(Vec<String>),
    Every,
    /// The name is a column of the rows being repeated, not one of the scene's.
    Rows,
}

pub struct Ref<'a> {
    pub kind: Kind,
    pub name: String,
    pub place: Place<'a>,
    /// The name is the key of this place, not its value.
    pub is_key: bool,
    /// The name is only this step of the key, which is a path into a repeat such as `chapters/filter/label`.
    pub part: Option<usize>,
    pub readers: Readers,
}

/// An element as a step of a path into a repeat or captions.
struct Part {
    id: String,
    /// The repeat or captions whose `item` it is in.
    inside: Option<String>,
    /// What it goes over itself, by variant.
    over: Vec<Over>,
}

/// What the items of a repeat or of captions are called after.
enum Over {
    /// Scenes with one of these layouts; without any, all scenes.
    Scenes(Vec<String>),
    /// The rows of this field, counted from 1.
    Rows(String),
    /// Captions, counted from 1. Without an `item` there is nothing inside.
    Captions { has_item: bool },
}

pub struct Scene {
    pub id: String,
    pub layouts: Vec<String>,
    /// Its own elements by id, and whether each is a clip.
    pub elements: Vec<(String, bool)>,
    pub clips: Vec<String>,
    pub cues: Vec<String>,
    pub fields: Vec<String>,
    pub only: Vec<String>,
    parts: Vec<Part>,
    /// How many rows each field has.
    rows: Vec<(String, usize)>,
    /// What this scene's changes make a repeat go over, by the repeat's id.
    changed: Vec<(String, Over)>,
}

/// A name that leads nowhere, and the scene or layout in which it does not.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Gap {
    pub kind: Kind,
    pub name: String,
    pub home: String,
    /// Where the name is written.
    pub path: String,
    /// The change of an element that the scene does not have.
    pub is_override: bool,
}

pub struct Index<'a> {
    project: &'a Project,
    names: &'a Names,
    pub refs: Vec<Ref<'a>>,
    pub scenes: Vec<Scene>,
    parts: Vec<(String, Vec<Part>)>,
    layouts: Vec<(String, Vec<(String, bool)>)>,
    colors: Vec<String>,
    fonts: Vec<String>,
    styles: Vec<String>,
    presets: Vec<String>,
}

fn keys(place: Option<Place>) -> Vec<String> {
    place.and_then(|place| place.value.as_object()).map(|map| map.keys().cloned().collect()).unwrap_or_default()
}

fn key_of(step: &Step) -> Option<String> {
    match step {
        Step::Key(key) => Some(key.clone()),
        Step::Index(_) => None,
    }
}

/// The texts here, one per variant.
fn texts<'a>(place: &Place<'a>) -> Vec<(String, Place<'a>)> {
    place.variants().into_iter().filter_map(|leaf| Some((leaf.value.as_str()?.to_string(), leaf))).collect()
}

fn names_of(place: Option<Place>) -> Vec<String> {
    place.iter().flat_map(texts).map(|(name, _)| name).collect()
}

fn elements(list: Option<Place>) -> Vec<(String, bool)> {
    let is_clip = |element: &Place| {
        let inner = element.variants().into_iter().filter_map(|e| if e.is_extra() { e.key("element") } else { Some(e) });
        inner.flat_map(|e| e.variants()).any(|e| names_of(e.key("kind")).iter().any(|kind| kind == "clip"))
    };
    let elements = list.iter().flat_map(Place::elements).collect::<Vec<_>>();
    elements.iter().filter_map(|element| Some((element.id()?.to_string(), is_clip(element)))).collect()
}

/// The repeat or captions whose `item` a place is in.
fn holder<'a>(project: &'a Project, names: &'a Names, steps: &[Step]) -> Option<Place<'a>> {
    let is = |key: &'static str| move |step: &Step| matches!(step, Step::Key(k) if k == key);
    let item = steps.iter().rposition(is("item"))?;
    Place::walk(project, names, &steps[..item]).filter(|_| steps[..item].iter().any(is("elements")))
}

fn is_captions(element: &Place) -> bool {
    element.variants().iter().any(|entry| names_of(entry.key("kind")).iter().any(|kind| kind == "captions"))
}

fn parts(project: &Project, names: &Names, list: &Place) -> Vec<Part> {
    let part = |element: &Place| {
        let inner = if element.is_extra() { element.key("element")? } else { element.clone() };
        let inside = holder(project, names, &element.steps).and_then(|holder| holder.id().map(String::from));
        Some(Part { id: element.id()?.into(), inside, over: inner.variants().iter().flat_map(over).collect() })
    };
    list.elements().iter().filter_map(part).collect()
}

/// What an element goes over, or the change of one.
fn over(element: &Place) -> Vec<Over> {
    if is_captions(element) {
        return vec![Over::Captions { has_item: element.key("item").is_some() }];
    }
    let Some(items) = element.key("items") else {
        let limit = element.key("where").map(|_| Over::Scenes(limits(element)));
        return limit.into_iter().collect();
    };
    let one = |items: &Place| match items.value.is_object() {
        true => names_of(items.key("field")).into_iter().map(Over::Rows).collect(),
        false => vec![Over::Scenes(limits(element))],
    };
    items.variants().iter().flat_map(one).collect()
}

/// The layouts that a repeat over scenes is limited to.
fn limits(repeat: &Place) -> Vec<String> {
    repeat.key("where").iter().flat_map(Place::variants).flat_map(|limit| names_of(limit.key("layout"))).collect()
}

impl<'a> Index<'a> {
    pub fn of(project: &'a Project, names: &'a Names) -> Index<'a> {
        let script = Place::root(project, names, "script").expect("a known root");
        let template = Place::root(project, names, "template").expect("a known root");
        let tokens = |kind: &str| keys(template.key("tokens").and_then(|tokens| tokens.key(kind)));

        let mut scenes = Vec::new();
        for item in script.key("scenes").iter().flat_map(Place::items) {
            let Some(id) = item.id() else { continue };
            let entries = item.variants();
            let all = |key: &str| entries.iter().filter_map(|entry| entry.key(key)).collect::<Vec<_>>();
            let only =
                |list: &Place| list.value.as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect::<Vec<_>>();
            let field_rows = |field: &Place| {
                let count = field.variants().iter().filter_map(|field| field.value.as_array().map(Vec::len)).max()?;
                Some((field.steps.last().and_then(key_of)?, count))
            };
            let changes = |change: &Place| {
                let id = change.steps.last().and_then(key_of);
                change.variants().iter().flat_map(over).filter_map(|over| Some((id.clone()?, over))).collect::<Vec<_>>()
            };
            scenes.push(Scene {
                parts: all("elements").iter().flat_map(|list| parts(project, names, list)).collect(),
                rows: all("fields").iter().flat_map(Place::inside).filter_map(|field| field_rows(&field)).collect(),
                changed: all("overrides").iter().flat_map(Place::inside).flat_map(|change| changes(&change)).collect(),
                id: id.into(),
                layouts: all("layout").into_iter().flat_map(|layout| names_of(Some(layout))).collect(),
                elements: all("elements").into_iter().flat_map(|list| elements(Some(list))).collect(),
                clips: all("clips").iter().flat_map(Place::items).filter_map(|clip| clip.id().map(String::from)).collect(),
                cues: all("cues").into_iter().flat_map(|map| keys(Some(map))).collect(),
                fields: all("fields").into_iter().flat_map(|map| keys(Some(map))).collect(),
                only: all("only").iter().flat_map(Place::variants).flat_map(|list| only(&list)).collect(),
            });
        }
        let (mut layouts, mut layout_parts) = (Vec::new(), Vec::new());
        for layout in template.key("layouts").iter().flat_map(Place::inside) {
            let lists: Vec<Place> = layout.variants().iter().filter_map(|layout| layout.key("elements")).collect();
            let name = layout.path.rsplit('/').next().unwrap_or_default().to_string();
            layout_parts.push((name.clone(), lists.iter().flat_map(|list| parts(project, names, list)).collect()));
            layouts.push((name, lists.into_iter().flat_map(|list| elements(Some(list))).collect()));
        }

        let mut index = Index {
            project,
            names,
            refs: Vec::new(),
            scenes,
            parts: layout_parts,
            layouts,
            colors: tokens("colors"),
            fonts: tokens("fonts"),
            styles: tokens("text"),
            presets: keys(template.key("presets")),
        };
        for root in [script, template] {
            index.collect(&root, &Readers::Every, &Readers::Every);
        }
        index
    }

    /// `fields` differs from `readers` inside a repeat, whose items show fields of the scenes it goes over.
    fn collect(&mut self, place: &Place<'a>, readers: &Readers, fields: &Readers) {
        let is_list = place.value.is_array();
        let is_choice = place.is_choice();
        let repeated = if is_choice || is_list { None } else { repeated(place) };
        for inner in place.inside() {
            let key = match inner.steps.last() {
                Some(Step::Key(key)) => key.clone(),
                _ => String::new(),
            };
            if is_list && place.level == Level::Scene {
                let scene = inner.id().map_or(Readers::Every, |id| Readers::Scene(id.into()));
                self.collect(&inner, &scene, &scene);
                continue;
            }
            if is_list || is_choice {
                self.collect(&inner, readers, fields);
                continue;
            }
            match place.level {
                Level::Layouts => {
                    let layout = Readers::Layouts(vec![key]);
                    self.collect(&inner, &layout, &layout);
                    continue;
                }
                Level::Overrides => self.add_changed(key, &inner, readers),
                level if level.is_named() => {}
                _ => {
                    if let Some(kind) = Kind::of_key(&key) {
                        let readers = if kind == Kind::Field { fields } else { readers };
                        texts(&inner).into_iter().for_each(|(name, leaf)| self.add(kind, name, &leaf, false, readers));
                    }
                    if key == "stops" {
                        let colors = inner.variants().into_iter().flat_map(|stops| stops.inside()).filter_map(|stop| stop.index(1));
                        colors.for_each(|color| {
                            texts(&color).into_iter().for_each(|(name, leaf)| self.add(Kind::Color, name, &leaf, false, readers));
                        });
                    }
                    // The keyframes of a colour.
                    if ["fill", "color", "stroke"].contains(&key.as_str()) || key.contains('.') && key.ends_with("color") {
                        let frames = inner.variants().into_iter().filter(|track| track.value.is_array()).flat_map(|track| track.inside());
                        for color in frames.filter_map(|frame| frame.index(1)) {
                            let named = texts(&color).into_iter().filter(|(name, _)| !name.starts_with('$'));
                            named.for_each(|(name, leaf)| self.add(Kind::Color, name, &leaf, false, readers));
                        }
                    }
                    if let Some(repeated) = repeated.as_ref().filter(|_| key == "item" || key == "states") {
                        self.collect(&inner, readers, repeated);
                        continue;
                    }
                }
            }
            self.collect(&inner, readers, fields);
        }
    }

    fn add(&mut self, kind: Kind, name: String, place: &Place<'a>, is_key: bool, readers: &Readers) {
        let literal = kind == Kind::Color && !self.colors.contains(&name) && color::parse(&name).is_ok();
        let is_spoken = kind == Kind::Field && name == "caption" && self.is_in_captions(place, readers);
        if !literal && !is_spoken && *readers != Readers::Rows {
            self.refs.push(Ref { kind, name, place: place.clone(), is_key, part: None, readers: readers.clone() });
        }
    }

    /// Adds the names in the key of an override. A path that leads nowhere is one name, which nothing has.
    fn add_changed(&mut self, key: String, place: &Place<'a>, readers: &Readers) {
        // Only the scene's own changes can name one item; those in `states` are for all of them.
        let is_own = matches!(&place.steps[..], [.., Step::Key(around), Step::Key(_)] if around == "overrides");
        let scene = match readers {
            Readers::Scene(id) if is_own && key.contains('/') => self.scenes.iter().find(|scene| scene.id == *id),
            _ => None,
        };
        let Some(kinds) = scene.and_then(|scene| self.resolve(scene, &key)) else {
            return self.add(Kind::Element, key, place, true, readers);
        };
        for (i, (kind, name)) in kinds.into_iter().zip(key.split('/')).enumerate() {
            let named = |kind| Ref { kind, name: name.into(), place: place.clone(), is_key: true, part: Some(i), readers: readers.clone() };
            self.refs.extend(kind.map(named));
        }
    }

    fn parts_of<'s>(&'s self, scene: &'s Scene) -> impl Iterator<Item = &'s Part> {
        let shared = self.parts.iter().filter(|(layout, _)| scene.layouts.contains(layout)).flat_map(|(_, parts)| parts);
        scene.parts.iter().chain(shared)
    }

    /// What each step of a path such as `chapters/filter/label` names, where a number names nothing. `None` if it leads nowhere.
    fn resolve(&self, scene: &Scene, path: &str) -> Option<Vec<Option<Kind>>> {
        let steps: Vec<&str> = path.split('/').collect();
        let number = |step: &str| step.parse::<usize>().ok().filter(|n| *n > 0 && n.to_string() == step);
        let (mut kinds, mut inside) = (Vec::new(), None);
        // Whose fields hold the rows of a repeat in here; rows hold none themselves.
        let mut shown = Some(scene);
        for pair in steps.chunks(2) {
            let part = self.parts_of(scene).find(|part| part.id == pair[0] && part.inside.as_deref() == inside)?;
            kinds.push(Some(Kind::Element));
            let Some(item) = pair.get(1) else { return Some(kinds) };
            let is_last = kinds.len() + 1 == steps.len();
            let changed = scene.changed.iter().filter(|(id, _)| *id == part.id).map(|(_, over)| over);
            let enter = |over: &Over| match over {
                Over::Scenes(layouts) => {
                    let fits = |scene: &Scene| layouts.is_empty() || scene.layouts.iter().any(|layout| layouts.contains(layout));
                    let next = self.scenes.iter().find(|scene| scene.id == *item && fits(scene))?;
                    (!is_last).then_some((Some(Kind::Scene), Some(next)))
                }
                Over::Rows(field) => {
                    let count = shown?.rows.iter().filter(|(name, _)| name == field).map(|(_, count)| *count).max()?;
                    number(item).filter(|n| *n <= count && !is_last).map(|_| (None, None))
                }
                Over::Captions { has_item } => number(item).filter(|_| *has_item != is_last).map(|_| (None, shown)),
            };
            let (kind, next) = part.over.iter().chain(changed).find_map(enter)?;
            kinds.push(kind);
            (shown, inside) = (next, Some(pair[0]));
        }
        Some(kinds)
    }

    /// Whether the field `caption` is the spoken line here.
    fn is_in_captions(&self, place: &Place, readers: &Readers) -> bool {
        if let Some(holder) = holder(self.project, self.names, &place.steps) {
            return is_captions(&holder);
        }
        let changed = place.steps.iter().skip_while(|step| **step != Step::Key("overrides".into())).nth(1).and_then(key_of);
        let Some(id) = changed.as_deref().and_then(|key| key.rsplit('/').next()) else { return false };
        self.scenes_reading(readers).into_iter().any(|scene| {
            let part = |id: &str| self.parts_of(scene).find(|part| part.id == id);
            let holder = part(id).and_then(|changed| part(changed.inside.as_deref()?));
            holder.is_some_and(|holder| holder.over.iter().any(|over| matches!(over, Over::Captions { .. })))
        })
    }

    pub fn layout(&self, name: &str) -> Option<&[(String, bool)]> {
        self.layouts.iter().find(|(layout, _)| layout == name).map(|(_, elements)| elements.as_slice())
    }

    pub fn scenes_reading(&self, readers: &Readers) -> Vec<&Scene> {
        let reads = |scene: &&Scene| match readers {
            Readers::Scene(id) => scene.id == *id,
            Readers::Layouts(layouts) => scene.layouts.iter().any(|layout| layouts.contains(layout)),
            Readers::Every => true,
            Readers::Rows => false,
        };
        self.scenes.iter().filter(reads).collect()
    }

    /// The names that exist where this one is looked up, by scene or layout. A home whose layout is itself missing is left out.
    fn known(&self, r: &Ref) -> Vec<(String, Vec<String>)> {
        let film = |names: &[String]| vec![(String::new(), names.to_vec())];
        let fits = |list: &[(String, bool)]| {
            list.iter().filter(|(_, is_clip)| *is_clip || r.kind != Kind::Slot).map(|(id, _)| id.clone()).collect::<Vec<_>>()
        };
        let in_scenes = |names: fn(&Scene) -> &Vec<String>| {
            self.scenes_reading(&r.readers).into_iter().map(|scene| (scene.id.clone(), names(scene).clone())).collect()
        };
        match r.kind {
            Kind::Color => film(&self.colors),
            Kind::Font => film(&self.fonts),
            Kind::Style => film(&self.styles),
            Kind::Preset => film(&self.presets),
            Kind::Layout => film(&self.layouts.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>()),
            Kind::Scene => film(&self.scenes.iter().map(|scene| scene.id.clone()).collect::<Vec<_>>()),
            Kind::Clip => in_scenes(|scene| &scene.clips),
            Kind::Cue => in_scenes(|scene| &scene.cues),
            Kind::Field => in_scenes(|scene| &scene.fields),
            Kind::Element | Kind::Slot => match &r.readers {
                Readers::Layouts(names) => names.iter().filter_map(|name| Some((name.clone(), fits(self.layout(name)?)))).collect(),
                readers => {
                    let of_scene = |scene: &Scene| {
                        let mut ids = fits(&scene.elements);
                        for layout in &scene.layouts {
                            ids.extend(fits(self.layout(layout)?));
                        }
                        Some((scene.id.clone(), ids))
                    };
                    self.scenes_reading(readers).into_iter().filter_map(of_scene).collect()
                }
            },
        }
    }

    /// Every name that leads nowhere, with the names that exist there.
    pub fn gaps(&self) -> Vec<(Gap, Vec<String>)> {
        let mut gaps = Vec::new();
        for r in &self.refs {
            for (home, known) in self.known(r) {
                if !known.contains(&r.name) {
                    let is_override = r.is_key && r.place.touch.contains("/overrides/");
                    let gap = Gap { kind: r.kind, name: r.name.clone(), home, path: r.place.touch.clone(), is_override };
                    gaps.push((gap, known));
                }
            }
        }
        gaps
    }

    /// The scenes that have to agree on the name of a cue, clip or field of this scene, because they share a layout that uses it.
    pub fn sharing(&self, kind: Kind, name: &str, scene: &str) -> BTreeSet<String> {
        let mut sharing = BTreeSet::from([scene.to_string()]);
        loop {
            let before = sharing.len();
            for r in self.refs.iter().filter(|r| r.kind == kind && r.name == name) {
                let reading: Vec<String> = self.scenes_reading(&r.readers).into_iter().map(|scene| scene.id.clone()).collect();
                if reading.iter().any(|id| sharing.contains(id)) {
                    sharing.extend(reading);
                }
            }
            if sharing.len() == before {
                return sharing;
            }
        }
    }
}

/// Whose fields the items of a repeat show; `None` for any other element.
fn repeated(place: &Place) -> Option<Readers> {
    if !matches!(place.level, Level::Element | Level::Changes) {
        return None;
    }
    let items = place.key("items")?;
    if items.variants().iter().any(|items| items.value.is_object()) {
        return Some(Readers::Rows);
    }
    let layouts = limits(place);
    Some(if layouts.is_empty() { Readers::Every } else { Readers::Layouts(layouts) })
}
