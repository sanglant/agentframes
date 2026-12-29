//! Turns the placed elements of a scene into the engine's nodes: those below its clip and those above.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::check::Finding;
use super::compile::Part;
use super::format::{Kind, Look as Colours, Sound, Template};
use super::layout::{Placed, Rect};
use super::motion::{self, Moments};
use super::transition::{without_entrance, without_exit, Join};
use crate::draw::{load_image, load_svg};
use crate::model::{Ease, Fill, Node, Prop, Radial, Reel, Shadow, Shape, State, Stroke, Tween};
use crate::validate;
use crate::video::Matrix;

/// Under and over the clip.
pub type Sides = [Vec<Node>; 2];

/// The clip element whose clips the scene shows.
pub struct Shown {
    /// The element's id, inside a repeat as a path.
    pub element: String,
    pub slot: String,
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    /// The scale before the first of `tweens`.
    pub scale: f32,
    pub tweens: Vec<Tween>,
}

/// How strongly a cover blurs unless it says so: letters of usual size cannot be read any more.
const COVER: f32 = 24.0;

/// Whether one of the elements, however deep, blurs what lies below it.
pub fn covers(placed: &[Placed]) -> bool {
    placed.iter().any(|placed| placed.element.kind == Kind::Cover || covers(&placed.children))
}

/// A video that has to be prepared for a `Shape::Video`.
#[derive(Clone)]
pub struct Wanted {
    /// Stands in for the file in the node.
    pub key: String,
    /// Id of the element, and of the clip if it shows one of the scene's.
    pub element: String,
    pub clip: Option<String>,
    pub src: String,
    /// Seconds of the file at the first frame, and of the scene.
    pub from: f64,
    pub at: f64,
    pub frames: usize,
    pub size: (usize, usize),
    pub focus: (f32, f32),
    pub sound: Option<Sound>,
    /// Its own colours, instead of the film's.
    pub look: Option<Colours>,
    /// It may end earlier, because nobody said how long it shows.
    pub is_loose: bool,
    /// Its last frame stays if the file ends earlier.
    pub is_held: bool,
    /// Whether it starts and ends in this scene, or goes on in the ones before and after.
    pub starts: bool,
    pub ends: bool,
}

/// What of a scene is painted.
#[derive(Clone, Copy)]
pub struct Pass<'a> {
    /// Tells the videos of several passes over one scene apart.
    pub name: &'static str,
    /// Seconds of the scene that will be seen. A part after its end shows how the scene goes on under the next one.
    pub span: (f64, f64),
    /// Whether every clip is drawn, so that it can be mixed with others.
    pub is_drawn: bool,
    /// Elements that a morph brings from the scene before, or takes to the next one.
    pub came: &'a [String],
    pub goes: &'a [String],
}

/// How an element moves, and when it shows: for the editor.
#[derive(Clone)]
pub struct Moves {
    pub state: State,
    pub tweens: Vec<Tween>,
    pub window: (f64, f64),
}

/// What is wrong with a picture file, by its path and whether it is an SVG. Shared by the scenes, so each loads once.
pub type Files = BTreeMap<(String, bool), Option<(&'static str, String)>>;

type Item = Option<(f64, f64)>;
type Window = (f64, f64);

pub struct Painter<'a> {
    pub dir: &'a Path,
    pub template: &'a Template,
    pub format: (usize, usize),
    pub moments: &'a Moments<'a>,
    pub files: &'a mut Files,
    /// The clips of every slot.
    pub slots: &'a BTreeMap<&'a str, Vec<Part<'a>>>,
    pub pass: Pass<'a>,
    /// Something blurs what lies below, so that must not be copied in afterwards.
    pub has_cover: bool,
    pub shown: Option<Shown>,
    pub wanted: Vec<Wanted>,
    /// The videos with sound, for as long as the scene lasts, whatever the pass shows of them.
    pub heard: Vec<Wanted>,
    /// In the order in which `flat` lists the elements.
    pub moves: Vec<Moves>,
    pub found: Vec<Finding>,
    /// The elements around the current one, outermost first.
    parents: Vec<&'a Placed>,
    /// Element, code and message of the findings, those of the engine without numbers, because a repeated item has the same fault every time.
    known: BTreeSet<(String, &'static str, String)>,
}

fn is_cut(prop: Prop) -> bool {
    matches!(prop, Prop::ClipRight | Prop::ClipBottom)
}

fn node(shape: Shape, Rect { x, y, w, h }: Rect) -> Node {
    Node { shape, x, y, w, h, origin: (0.0, 0.0), clip: None, drop: None, base: State::default(), tweens: Vec::new() }
}

fn group(children: Vec<Node>, rect: Rect) -> Node {
    node(Shape::Group { children }, rect)
}

impl<'a> Painter<'a> {
    pub fn new(
        dir: &'a Path,
        template: &'a Template,
        format: (usize, usize),
        moments: &'a Moments<'a>,
        slots: &'a BTreeMap<&'a str, Vec<Part<'a>>>,
        files: &'a mut Files,
        pass: Pass<'a>,
    ) -> Self {
        let (parents, known) = (Vec::new(), BTreeSet::new());
        let (wanted, heard, moves, found) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        Painter {
            dir,
            template,
            format,
            moments,
            files,
            slots,
            pass,
            has_cover: false,
            shown: None,
            wanted,
            heard,
            moves,
            found,
            parents,
            known,
        }
    }

    pub fn paint(&mut self, placed: &'a [Placed]) -> Sides {
        self.all(placed, None, (0.0, self.moments.end))
    }

    /// Elements of the film, whose start and end are given in seconds of this scene.
    pub fn paint_over(&mut self, placed: &'a [Placed], film: Window) -> Sides {
        self.all(placed, None, film)
    }

    fn all(&mut self, placed: &'a [Placed], item: Item, window: Window) -> Sides {
        let mut sides = Sides::default();
        for element in placed {
            let [under, over] = self.element(element, item, window);
            sides[0].extend(under);
            sides[1].extend(over);
        }
        sides
    }

    /// The side on which the next element goes.
    fn side(&self) -> usize {
        usize::from(self.shown.is_some())
    }

    fn element(&mut self, placed: &'a Placed, item: Item, around: Window) -> Sides {
        let item = placed.item.or(item);
        let own = &placed.element;
        let start = around.0 + own.from.unwrap_or_default();
        let window = (start, own.to.map_or(around.1, |to| (around.0 + to).min(around.1)));
        if let (Some(from), Some(to)) = (own.from, own.to) {
            if to <= from {
                let message = format!("it shows until {to} s, which is not after its start at {from} s");
                self.note(placed, "out-of-range", message, "set `to` to a later time, or remove it");
            }
        }
        let (mut state, mut tweens) = self.motion(placed, item, window);
        let rest = State {
            opacity: own.opacity.unwrap_or(1.0),
            rotation: own.rotation.unwrap_or_default(),
            scale: own.scale.unwrap_or(1.0),
            ..State::default()
        };
        // An element that comes from the scene before is there already, and one that goes on does not leave.
        if self.pass.came.contains(&placed.id) {
            without_entrance(rest, &mut state, &mut tweens, window.0);
        }
        if self.pass.goes.contains(&placed.id) {
            without_exit(rest, &mut tweens, window.1);
        }
        self.moves.push(Moves { state, tweens: tweens.clone(), window });
        if own.kind == Kind::Clip {
            if !self.slots.contains_key(own.id.as_str()) {
                return Sides::default();
            }
            if placed.rect.w <= 0.0 || placed.rect.h <= 0.0 {
                self.note(placed, "invalid-value", "the clip element has no size".into(), "give it `w` and `h`");
                return Sides::default();
            }
            if self.is_plain(placed, item, state, &tweens) {
                let Rect { x, y, w, h } = placed.rect;
                let [x, y, w, h] = [x, y, w, h].map(|n| n as usize);
                self.shown = Some(Shown { element: placed.id.clone(), slot: own.id.clone(), x, y, w, h, scale: state.scale, tweens });
                return Sides::default();
            }
        }
        let mut look = Look { state, tweens, shadow: own.shadow.clone(), is_cut: false };
        look.is_cut = (state.clip_right, state.clip_bottom) != (0.0, 0.0) || look.tweens.iter().any(|t| is_cut(t.prop));
        // The engine draws the shadow of a box itself, but it would cut that too.
        let of_box = if own.kind == Kind::Rect && !look.is_cut { look.shadow.take() } else { None };

        let first = self.side();
        let mut content = Sides::default();
        content[first] = self.body(placed, of_box, window);
        self.parents.push(placed);
        let children = self.all(&placed.children, item, window);
        self.parents.pop();
        for (side, children) in children.into_iter().enumerate().filter(|(_, children)| !children.is_empty()) {
            match own.clip.filter(|_| own.kind == Kind::Rect) {
                Some(radius) => content[side].push(Node { clip: Some(radius), ..group(children, placed.rect) }),
                None => content[side].extend(children),
            }
        }
        let [under, over] = content;
        // The shadow lies below everything the element shows, so also below the clip.
        let above = Look { shadow: look.shadow.clone().filter(|_| first == 1), tweens: look.tweens.clone(), ..look };
        // Here every node of the film passes with all that was put around it. What the elements inside made has passed
        // before, so a fault belongs to this one.
        [self.whole(placed, under, look, window), self.whole(placed, over, above, window)]
            .map(|node| node.and_then(|node| self.drawable(placed, node)).into_iter().collect())
    }

    /// The element as one node, or none if it shows nothing.
    fn whole(&self, placed: &Placed, mut content: Vec<Node>, look: Look, window: Window) -> Option<Node> {
        if content.is_empty() {
            return None;
        }
        let Placed { element: own, rect, children, .. } = placed;
        let Look { state, tweens, shadow, is_cut: cuts } = look;
        let is_group = matches!(own.kind, Kind::Group | Kind::Repeat | Kind::Captions);
        // A line of text is smaller than the box that a cut is measured from.
        let is_alone = !is_group && children.is_empty() && content.len() == 1 && !(own.kind == Kind::Text && cuts);
        let mut whole = if is_alone { content.remove(0) } else { group(content, *rect) };
        let (x, y) = own.origin.unwrap_or((rect.w / 2.0, rect.h / 2.0));
        whole.origin = (rect.x + x, rect.y + y);
        whole.clip = match own.kind {
            Kind::Clip | Kind::Video => own.radius.filter(|radius| *radius > 0.0),
            kind => own.clip.filter(|_| kind != Kind::Rect && kind.uses("clip")),
        };
        if shadow.is_some() && (is_alone || cuts || whole.clip.is_some()) {
            // The engine casts the shadow of a group's children, so what cuts them goes on a node inside.
            let (cut, rest) = tweens.into_iter().partition(|t| is_cut(t.prop));
            let origin = whole.origin;
            whole.base = State { clip_right: state.clip_right, clip_bottom: state.clip_bottom, ..State::default() };
            whole.tweens = cut;
            whole = Node { origin, base: State { clip_right: 0.0, clip_bottom: 0.0, ..state }, tweens: rest, ..group(vec![whole], *rect) };
        } else {
            (whole.base, whole.tweens) = (state, tweens);
        }
        whole.drop = shadow;
        Some(self.in_its_time(placed, whole, window))
    }

    /// Shows a caption or an element with a time from its start to its end only, whatever its own motion does.
    fn in_its_time(&self, placed: &Placed, node: Node, window: Window) -> Node {
        let is_timed = placed.element.from.is_some() || placed.element.to.is_some();
        let Some((start, end)) = placed.item.or(is_timed.then_some(window)) else { return node };
        let jump = |from, to, at| Tween {
            prop: Prop::Opacity,
            from,
            to,
            at: self.moments.on_frame(at),
            dur: 0.0,
            ease: Ease::None,
            through: Vec::new(),
        };
        let base = State { opacity: 0.0, ..State::default() };
        // The box of the node inside: that of a text may be larger than the engine takes, and its lines fine.
        let rect = Rect { x: node.x, y: node.y, w: node.w, h: node.h };
        Node { base, tweens: vec![jump(0.0, 1.0, start), jump(1.0, 0.0, end)], ..group(vec![node], rect) }
    }

    /// What the element shows itself, without its children.
    fn body(&mut self, placed: &Placed, shadow: Option<Shadow>, window: Window) -> Vec<Node> {
        let Placed { element: own, rect, .. } = placed;
        let clear = || Fill::Solid("#0000".into());
        let shape = match own.kind {
            Kind::Group | Kind::Repeat | Kind::Captions => return Vec::new(),
            Kind::Clip => return self.clips(placed, window),
            Kind::Video => return self.video(placed, window),
            Kind::Rect if own.fill.is_none() && own.stroke.is_none() && shadow.is_none() => return Vec::new(),
            Kind::Rect => Shape::Rect {
                fill: own.fill.clone().unwrap_or_else(clear),
                radius: own.radius.unwrap_or_default(),
                stroke: own.stroke.clone(),
                shadow,
            },
            Kind::Radials => {
                let Fill::Solid(fill) = own.fill.clone().unwrap_or_else(clear) else {
                    return self.lacks(placed, "radials lie on one colour, not on a gradient", "give `fill` one colour, or none");
                };
                let moved = |layer: &Radial| Radial { cx: rect.x + layer.cx, cy: rect.y + layer.cy, ..layer.clone() };
                Shape::Radials { fill, layers: own.layers.iter().flatten().map(moved).collect() }
            }
            Kind::Path => match own.d.clone().filter(|_| own.fill.is_some() || own.stroke.is_some()) {
                Some(d) => {
                    let fill = own.fill.clone().unwrap_or_else(clear);
                    Shape::Path { d, fill, view: own.view, stroke: own.stroke.clone(), line: own.line }
                }
                None => return self.lacks(placed, "a path needs `d`, and `fill` or `stroke`", "add what is missing"),
            },
            Kind::Ellipse if own.fill.is_none() && own.stroke.is_none() => return Vec::new(),
            Kind::Ellipse => Shape::Ellipse { fill: own.fill.clone().unwrap_or_else(clear), stroke: own.stroke.clone() },
            Kind::Cover => Shape::Cover { amount: own.amount.unwrap_or(COVER), radius: own.radius.unwrap_or_default() },
            Kind::Text => return self.lines(placed),
            Kind::Image | Kind::Svg => {
                let Some(src) = own.src.clone() else {
                    return self.lacks(placed, "a picture needs `src` or `field`", "add one of them");
                };
                if let Some((code, message)) = self.fault_of_file(&src, own.kind == Kind::Svg) {
                    let fix =
                        if code == "missing-file" { "correct the path, which starts at the project folder" } else { "use another file" };
                    self.note(placed, code, message, fix);
                    return Vec::new();
                }
                if own.kind == Kind::Svg {
                    Shape::Svg { src }
                } else {
                    Shape::Image { src, outline: own.outline.clone() }
                }
            }
        };
        self.drawable(placed, node(shape, *rect)).into_iter().collect()
    }

    fn lines(&mut self, placed: &Placed) -> Vec<Node> {
        let Some(style) = placed.element.style.as_ref().and_then(|name| self.template.tokens.text.get(name)) else { return Vec::new() };
        let colors = &self.template.tokens.colors;
        let named = |line: &Stroke| Stroke { color: colors.get(&line.color).unwrap_or(&line.color).clone(), ..line.clone() };
        let outline = style.outline.as_ref().map(named);
        let mut nodes = Vec::new();
        for line in &placed.lines {
            let (font, spans, outline) = (style.font.clone(), line.spans.clone(), outline.clone());
            let shape = Shape::Text { font, size: style.size, ls: style.spacing, spans, outline };
            nodes.extend(self.drawable(placed, node(shape, Rect { x: line.x, y: line.y, w: line.w, h: line.h })));
        }
        nodes
    }

    fn fault_of_file(&mut self, src: &str, is_svg: bool) -> Option<(&'static str, String)> {
        let dir = self.dir;
        let look = || {
            if !dir.join(src).is_file() {
                return Some(("missing-file", format!("there is no file \"{src}\"")));
            }
            let loaded = if is_svg { load_svg(dir, src).map(drop) } else { load_image(dir, src).map(drop) };
            loaded.err().map(|e| ("invalid-value", format!("{e:#}")))
        };
        self.files.entry((src.into(), is_svg)).or_insert_with(look).clone()
    }

    /// The node, unless the engine would refuse it.
    fn drawable(&mut self, placed: &Placed, node: Node) -> Option<Node> {
        let faults = validate::faults("", &node, &self.template.tokens.fonts);
        for fault in &faults {
            let message = fault.trim_start_matches(": ").to_string();
            // The numbers differ between captions and between the parts of one element, but the fault is the same.
            let words = message.replace(|c: char| c.is_ascii_digit() || ".-".contains(c), "");
            if self.known.insert((placed.element.id.clone(), "invalid-value", words)) {
                self.note(placed, "invalid-value", message, "change the value that the message names");
            }
        }
        faults.is_empty().then_some(node)
    }

    fn motion(&mut self, placed: &Placed, item: Item, window: Window) -> (State, Vec<Tween>) {
        let own = &placed.element;
        let state = State {
            opacity: own.opacity.unwrap_or(1.0),
            rotation: own.rotation.unwrap_or_default(),
            scale: own.scale.unwrap_or(1.0),
            ..State::default()
        };
        let cx = motion::Context { presets: &self.template.presets, moments: self.moments, id: &placed.id, own: state, item, window };
        let (state, tweens, found) = motion::tweens(&own.motion, &cx);
        found.into_iter().for_each(|finding| self.add(placed, finding));
        (state, tweens)
    }

    /// Whether the engine can copy the pixels of the scene's clips into this element, which is much faster than drawing them.
    fn is_plain(&self, placed: &Placed, item: Item, state: State, tweens: &[Tween]) -> bool {
        let own = &placed.element;
        let is_moved = |prop: Prop| {
            let mut own = state;
            *own.of(prop) != *State::default().of(prop) || tweens.iter().any(|t| t.prop == prop)
        };
        let turned = [Prop::Opacity, Prop::X, Prop::Y, Prop::ScaleX, Prop::Rotation, Prop::Blur, Prop::ClipRight, Prop::ClipBottom];
        let is_small = state.scale < 1.0 || tweens.iter().any(|t| t.prop == Prop::Scale && (t.from < 1.0 || t.to < 1.0));
        let has_time = own.from.is_some() || own.to.is_some();
        let has_look =
            own.radius.is_some_and(|radius| radius != 0.0) || own.shadow.is_some() || own.origin.is_some() && is_moved(Prop::Scale);
        let Rect { x, y, w, h } = placed.rect;
        let (wide, high) = self.format;
        let is_inside = x >= 0.0 && y >= 0.0 && x + w <= wide as f32 && y + h <= high as f32;
        let is_still = !turned.into_iter().any(is_moved);
        let has_joins = self.slots[own.id.as_str()].iter().any(|part| Join::of(part.clip.transition.as_ref(), self.moments.fps).is_some());
        let is_alone = !self.pass.is_drawn
            && !self.has_cover
            && !has_joins
            && self.shown.is_none()
            && item.is_none()
            && !has_time
            && !has_look
            && !is_small;
        let mut path = self.parents.iter().skip(1).copied().chain([placed]);
        let is_free = self.parents.iter().all(|parent| !changes_clip(parent, path.next().expect("a child of every parent"), placed));
        is_alone && is_still && is_inside && is_free
    }

    /// The scene's clips in this slot, each in its time.
    fn clips(&mut self, placed: &Placed, window: Window) -> Vec<Node> {
        let fps = self.moments.fps;
        let parts = &self.slots[placed.element.id.as_str()];
        let mut nodes = Vec::new();
        let mut before: Option<&Part> = None;
        for part in parts.iter().filter(|part| part.end > part.first) {
            let (at, end) = (part.first as f64 / fps, part.end as f64 / fps);
            let join = Join::of(part.clip.transition.as_ref(), fps).map(|join| Join { at, seconds: join.seconds.min(end - at), ..join });
            let below = before.replace(part).zip(join).and_then(|(old, join)| {
                let wanted = Wanted {
                    key: String::new(),
                    element: placed.id.clone(),
                    clip: Some(old.clip.id.clone()),
                    src: old.clip.src.clone(),
                    from: old.clip.r#in + (at - old.start).max(0.0),
                    at,
                    frames: 0,
                    size: (0, 0),
                    focus: old.clip.focus,
                    sound: None,
                    look: old.clip.look,
                    is_loose: false,
                    is_held: true,
                    starts: false,
                    ends: false,
                };
                self.reel(placed, wanted, (window.0.max(at), window.1.min(at + join.seconds)))
            });
            let wanted = Wanted {
                key: String::new(),
                element: placed.id.clone(),
                clip: Some(part.clip.id.clone()),
                src: part.clip.src.clone(),
                from: part.clip.r#in + (at - part.start).max(0.0),
                at,
                frames: 0,
                size: (0, 0),
                focus: part.clip.focus,
                sound: part.clip.sound,
                look: part.clip.look,
                is_loose: false,
                is_held: false,
                starts: true,
                ends: true,
            };
            let node = self.reel(placed, wanted, (window.0.max(at), window.1.min(end)));
            match join.filter(|_| below.is_some()) {
                Some(join) => nodes.extend(join.mix(below.into_iter().collect(), node.into_iter().collect(), placed.rect)),
                None => nodes.extend(node),
            }
        }
        nodes
    }

    fn video(&mut self, placed: &Placed, window: Window) -> Vec<Node> {
        let own = &placed.element;
        let Some(src) = own.src.clone() else {
            return self.lacks(placed, "a video needs `src` or `field`", "add one of them");
        };
        if placed.rect.w <= 0.0 || placed.rect.h <= 0.0 {
            return self.lacks(placed, "the video has no size", "give it `w` and `h`");
        }
        let wanted = Wanted {
            key: String::new(),
            element: placed.id.clone(),
            clip: None,
            src,
            from: own.r#in.unwrap_or_default(),
            at: window.0,
            frames: 0,
            size: (0, 0),
            focus: own.focus.unwrap_or((0.5, 0.5)),
            sound: own.sound,
            look: own.look,
            is_loose: own.to.is_none(),
            is_held: false,
            starts: true,
            ends: true,
        };
        self.reel(placed, wanted, window).into_iter().collect()
    }

    /// A node for the part of a video that shows in this window and in the scene, starting on a frame.
    fn reel(&mut self, placed: &Placed, wanted: Wanted, window: Window) -> Option<Node> {
        let fps = self.moments.fps;
        let frame = |seconds: f64| (seconds * fps - 1e-6).ceil().max(0.0) as usize;
        let (starts, ends) = (window.0 >= -1e-6, window.1 <= self.moments.end + 1e-6);
        let from_at = |at: f64| {
            let from = wanted.from + (at - wanted.at);
            // Sums of times differ by rounding errors, and a file has nothing before its start.
            if from.abs() < 1e-6 {
                0.0
            } else {
                from
            }
        };
        if wanted.sound.is_some() {
            let (first, end) = (frame(window.0), frame(window.1.min(self.moments.end)));
            let at = first as f64 / fps;
            let part = Wanted { at, from: from_at(at), frames: end.saturating_sub(first), starts, ends, ..wanted.clone() };
            self.heard.extend((end > first).then_some(part));
        }
        // What lasts to the end of the scene goes on under the next one, with its last frame if there is no more.
        let goes_on = self.pass.span.1 > self.moments.end && window.1 >= self.moments.end - 1e-6;
        let (first, end) = (window.0.max(self.pass.span.0), if goes_on { self.pass.span.1 } else { window.1.min(self.pass.span.1) });
        let (first, end) = (frame(first), frame(end));
        if end <= first {
            return None;
        }
        let (at, frames) = (first as f64 / fps, end - first);
        let even = |side: f32| ((side / 2.0).round() as usize).max(1) * 2;
        let size = (even(placed.rect.w), even(placed.rect.h));
        let key = format!("video {} of scene {}{}", self.wanted.len() + 1, self.moments.scene.id, self.pass.name);
        let reel =
            Reel { src: key.clone(), at, seconds: frames as f64 / fps, size, first: 0, crop: None, matrix: Matrix::Bt709, plays: None };
        let from = from_at(at);
        self.wanted.push(Wanted { key, starts, ends, from, at, frames, size, is_held: wanted.is_held || goes_on, ..wanted });
        self.drawable(placed, node(Shape::Video(reel), placed.rect))
    }

    fn lacks(&mut self, placed: &Placed, message: &str, fix: &str) -> Vec<Node> {
        self.note(placed, "invalid-value", message.into(), fix);
        Vec::new()
    }

    fn note(&mut self, placed: &Placed, code: &'static str, message: String, fix: &str) {
        let place = format!("elements/{}", placed.id);
        self.add(placed, self.moments.site.error(code, &place, Some(&placed.id), message, fix.into()));
    }

    fn add(&mut self, placed: &Placed, finding: Finding) {
        let message = finding.message.strip_prefix(&finding.path).unwrap_or_default().to_string();
        if self.known.insert((placed.element.id.clone(), finding.code, message)) {
            self.found.push(finding);
        }
    }
}

/// How the whole element appears.
struct Look {
    state: State,
    tweens: Vec<Tween>,
    /// Cast by everything the element shows.
    shadow: Option<Shadow>,
    /// Whether `clipRight` or `clipBottom` cuts it.
    is_cut: bool,
}

/// The engine copies the pixels of a plain clip, so nothing around it may change them.
/// `child` is the clip, or what holds it.
fn changes_clip(parent: &Placed, child: &Placed, clip: &Placed) -> bool {
    let own = &parent.element;
    let draws = |placed: &Placed| match placed.element.kind {
        Kind::Rect => placed.element.fill.is_some(),
        kind => matches!(kind, Kind::Text | Kind::Image | Kind::Svg | Kind::Path | Kind::Radials | Kind::Ellipse),
    };
    // The shadow of a rectangle is its own. That of a group is cast by what lies below the clip, if there is anything.
    let casts = own.kind != Kind::Rect && own.shadow.is_some();
    let is_bare = !parent.children.iter().take_while(|other| !std::ptr::eq(*other, child)).any(draws);
    let cut = own.clip.filter(|_| own.kind.uses("clip"));
    let (a, b) = (parent.rect, clip.rect);
    let is_inside = b.x >= a.x && b.y >= a.y && b.x + b.w <= a.x + a.w && b.y + b.h <= a.y + a.h;
    !own.motion.is_empty()
        || own.from.is_some()
        || own.to.is_some()
        || own.opacity.is_some_and(|n| n < 1.0)
        || own.rotation.is_some_and(|n| n != 0.0)
        || own.scale.is_some_and(|n| n != 1.0)
        || casts && is_bare
        || cut.is_some_and(|radius| radius > 0.0 || !is_inside)
}
