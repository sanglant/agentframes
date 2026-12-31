//! Turns the placed elements of a scene into the engine's nodes: those below its clip and those above.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use std::sync::Arc;

use super::camera::Punch;
use super::check::Finding;
use super::compile::{Paced, Part, ROUNDED};
use super::cutout::{Cutout, Subject};
use super::focus::Steer;
use super::format::{
    self, By, Element, Kind, Look as Colours, Motion, Sound, Stagger, StaggerFrom, Target, Template, Transition, TransitionKind,
};
use super::layout::{self, Placed, Rect};
use super::lines::is_space;
use super::media;
use super::motion::{self, Moments, Moved};
use super::pace::{self, Speed};
use super::read::words_of;
use super::transition::{without_entrance, without_exit, Join};
use crate::draw::{load_image, load_svg, Assets, Letter};
use crate::model::{
    Amount, Change, During, Ease, Effect, Fill, Mask, MaskBy, Node, Part as Paintable, Prop, Radial, Reel, Shadow, Shape, Slice, State,
    Stencil, Stroke, Turn, Tween,
};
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

/// Whether one of the elements, however deep, shows what lies below it changed: blurred, by its effects, or mixed with its own
/// colours.
pub fn covers(placed: &[Placed]) -> bool {
    let changes = |own: &Element| own.kind == Kind::Cover || own.blend.is_some() || own.kind == Kind::Adjust && has_effect(own);
    placed.iter().any(|placed| changes(&placed.element) || covers(&placed.children))
}

fn has_effect(own: &Element) -> bool {
    own.effects.iter().any(|effect| effect.on)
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
    pub steer: Option<Steer>,
    /// How fast it plays, counted from `at` on.
    pub paced: Option<Paced>,
    /// The box in the film, and what the cut before it does.
    pub rect: Rect,
    pub entry: Entry,
    /// What stays of it, and whether this is the picture of where that is.
    pub cutout: Option<Cutout>,
    pub is_matte: bool,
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

/// What a cut does to the video that comes with it.
#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub punch: Option<Punch>,
    pub matched: Option<Arc<Matched>>,
    /// Seconds that have passed since the cut where this part begins.
    pub since: f64,
}

/// A cut on which a thing stays in its place.
#[derive(Clone, Debug)]
pub struct Matched {
    pub old: Last,
    /// Where the thing is in both recordings, in shares of them; a face without that.
    pub boxes: (Option<[f64; 4]>, Option<[f64; 4]>),
    /// The second of the new file that shows first.
    pub second: f64,
    pub length: f64,
    pub ease: Ease,
}

/// The last picture of a video.
#[derive(Clone, Debug)]
pub struct Last {
    pub src: String,
    pub second: f64,
    pub rect: Rect,
    pub focus: (f32, f32),
    pub steer: Option<Steer>,
    /// The cut before it that came closer, and the seconds since then.
    pub punch: Option<(Punch, f64)>,
}

impl Matched {
    pub fn of(transition: Option<&Transition>, old: Last, second: f64) -> Option<Matched> {
        let how = transition.filter(|how| how.kind == TransitionKind::Match)?;
        let (length, ease) = (how.length.unwrap_or(0.8).max(0.0), how.ease.unwrap_or(Ease::Power2InOut));
        Some(Matched { old, boxes: (how.old, how.new), second, length, ease })
    }
}

impl Wanted {
    /// What it shows last.
    pub fn last(&self, fps: f64) -> Last {
        let after = self.frames.saturating_sub(1) as f64 / fps;
        let second = self.paced.as_ref().map_or(self.from + after, |paced| paced.file_at(after));
        let punch = self.entry.punch.map(|punch| (punch, self.entry.since + after));
        Last { src: self.src.clone(), second, rect: self.rect, focus: self.focus, steer: self.steer.clone(), punch }
    }
}

/// The largest video or picture in these nodes alone, where it lies in them and without its background, and what has to be prepared
/// for that. `None` if there is none.
pub fn subject(dir: &Path, nodes: &[Node], wanted: &[&Wanted], on: &Subject) -> Option<anyhow::Result<(Vec<Node>, Vec<Wanted>)>> {
    fn largest(nodes: &[Node], way: &mut Vec<usize>, best: &mut (f32, Vec<usize>)) {
        for (i, node) in nodes.iter().enumerate() {
            way.push(i);
            match &node.shape {
                Shape::Video(_) | Shape::Image { .. } if node.w * node.h > best.0 => *best = (node.w * node.h, way.clone()),
                Shape::Group { children } => largest(children, way, best),
                _ => {}
            }
            way.pop();
        }
    }
    let mut best = (0.0, Vec::new());
    largest(nodes, &mut Vec::new(), &mut best);
    let cutout = Cutout { on: on.clone(), grow: 0.0 };
    let mut more = Vec::new();
    fn alone(nodes: &[Node], way: &[usize], cut: &mut dyn FnMut(&Node) -> anyhow::Result<Node>) -> anyhow::Result<Node> {
        let node = &nodes[way[0]];
        match &node.shape {
            Shape::Group { children } => {
                let children = vec![alone(children, &way[1..], cut)?];
                Ok(Node { shape: Shape::Group { children }, ..node.clone() })
            }
            _ => cut(node),
        }
    }
    let mut cut = |node: &Node| match &node.shape {
        Shape::Image { src, outline } => {
            let cut = media::cut_picture(dir, src, &cutout)?;
            anyhow::ensure!(!media::nothing_left(&dir.join(&cut)).is_file(), "nobody or nothing stands out in \"{src}\"");
            let shape = Shape::Image { src: cut, outline: outline.clone() };
            Ok(Node { shape, ..node.clone() })
        }
        Shape::Video(reel) => {
            let Some(own) = wanted.iter().find(|own| own.key == reel.src).filter(|own| own.cutout.is_none()) else {
                return Ok(node.clone());
            };
            let named = |what: &str| Reel { src: format!("{} {what}", reel.src), ..reel.clone() };
            let (picture, matte) = (named("cut"), named("cut matte"));
            let part =
                |src: &str, is_matte| Wanted { key: src.into(), is_matte, cutout: Some(cutout.clone()), sound: None, ..(*own).clone() };
            more.extend([part(&picture.src, false), part(&matte.src, true)]);
            let plain = |reel| Node::new(Shape::Video(reel), [node.x, node.y, node.w, node.h]);
            let mask = Mask { node: plain(matte), by: MaskBy::Light, invert: false };
            let inside = Node { mask: Some(Box::new(mask)), ..plain(picture) };
            Ok(Node { shape: Shape::Group { children: vec![inside] }, ..node.clone() })
        }
        _ => Ok(node.clone()),
    };
    if best.1.is_empty() {
        return None;
    }
    let node = alone(nodes, &best.1, &mut cut);
    Some(node.map(|node| (vec![node], more)))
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
    /// Colours and paths that change.
    pub turns: Vec<Turn>,
    /// Values of effects that change, by the id of the effect.
    pub changes: Vec<(String, Change)>,
    /// When each effect that is on is there, by its id. One without a time is not listed.
    pub during: Vec<(String, During)>,
    /// The shape in which it is seen, with what changes about it.
    pub stencil: Option<Stencil>,
    /// What only parts of it do. The box of the element does not move with them.
    pub staggered: Vec<Staggered>,
}

/// An entry of motion that the parts of an element play one after the other.
#[derive(Clone)]
pub struct Staggered {
    pub count: usize,
    pub each: f64,
    /// What a text is divided into. Other elements move by their children.
    pub by: Option<&'static str>,
    pub from: &'static str,
    /// Seconds from the first part to the last.
    pub spread: f64,
    /// Those of the first part.
    pub tweens: Vec<Tween>,
    pub turns: Vec<Turn>,
}

/// What is wrong with a picture file, by its path and whether it is an SVG. Shared by the scenes, so each loads once.
pub type Files = BTreeMap<(String, bool), Option<(&'static str, String)>>;

type Item = Option<(f64, f64)>;
type Window = (f64, f64);

/// Seconds after the end of a clip for which its crop is planned as well, and the longest video that is steered.
const AFTER: f64 = 2.0;
const LONGEST: f64 = 3600.0;

/// The element whose motion is read, the caption around it, and when it shows.
type Around<'p> = (&'p Placed, Item, Window);

/// A piece of a line of text that moves on its own.
#[derive(Clone, Copy)]
struct Piece {
    line: usize,
    /// Its first character in the line, and the one after its last.
    from: usize,
    to: usize,
    rect: Rect,
}

/// All pieces of one size, with how each of them moves.
struct Level {
    by: By,
    pieces: Vec<(Piece, Moved)>,
}

pub struct Painter<'a> {
    pub dir: &'a Path,
    pub template: &'a Template,
    pub format: (usize, usize),
    /// Measures the letters of a text.
    assets: &'a Assets<'a>,
    pub moments: &'a Moments<'a>,
    pub files: &'a mut Files,
    /// The clips of every slot.
    pub slots: &'a BTreeMap<&'a str, Vec<Part<'a>>>,
    pub pass: Pass<'a>,
    /// Degrees for which the shutter is open, unless an element says otherwise.
    pub motion_blur: Option<f64>,
    /// Whether a camera moves the whole scene, so that no pixel can be copied.
    pub is_moved: bool,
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
    Node::new(shape, [x, y, w, h])
}

fn group(children: Vec<Node>, rect: Rect) -> Node {
    node(Shape::Group { children }, rect)
}

impl<'a> Painter<'a> {
    pub fn new(
        dir: &'a Path,
        cx: &layout::Context<'a>,
        moments: &'a Moments<'a>,
        slots: &'a BTreeMap<&'a str, Vec<Part<'a>>>,
        files: &'a mut Files,
        pass: Pass<'a>,
    ) -> Self {
        let (parents, known) = (Vec::new(), BTreeSet::new());
        let (wanted, heard, moves, found) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        Painter {
            dir,
            template: cx.template,
            format: cx.format,
            assets: cx.assets,
            moments,
            files,
            slots,
            pass,
            motion_blur: None,
            is_moved: false,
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
            let [under, over] = self.element(element, item, window, Moved::default());
            sides[0].extend(under);
            sides[1].extend(over);
        }
        sides
    }

    /// The side on which the next element goes.
    fn side(&self) -> usize {
        usize::from(self.shown.is_some())
    }

    /// `given` is what the element around it does to its shape.
    fn element(&mut self, placed: &'a Placed, item: Item, around: Window, given: Moved) -> Sides {
        let item = placed.item.or(item);
        let own = &placed.element;
        let start = around.0 + own.from.unwrap_or_default();
        let window = (start, own.to.map_or(around.1, |to| (around.0 + to).min(around.1)));
        let seen = item.map_or(window, |(from, to)| (window.0.max(from), window.1.min(to)));
        let during: Vec<Option<During>> = own.effects.iter().map(|effect| self.during(effect, around.0, seen)).collect();
        if let (Some(from), Some(to)) = (own.from, own.to) {
            if to <= from {
                let message = format!("it shows until {to} s, which is not after its start at {from} s");
                self.note(placed, "out-of-range", message, "set `to` to a later time, or remove it");
            }
        }
        // Captions show one after the other, so a time of the scene fits only some of them.
        if item.is_none() {
            self.look_at_times(placed, around.0, seen);
        }
        let own_state = State {
            opacity: own.opacity.unwrap_or(1.0),
            rotation: own.rotation.unwrap_or_default(),
            scale: own.scale.unwrap_or(1.0),
            ..State::default()
        };
        let is_split = own.motion.iter().any(|entry| entry.stagger.is_some()) && (!placed.lines.is_empty() || !parts(placed).is_empty());
        let whole: Vec<(&Motion, f64)> =
            own.motion.iter().filter(|entry| !is_split || entry.stagger.is_none()).map(|entry| (entry, 0.0)).collect();
        let around = (placed, item, window);
        let Moved { mut state, mut tweens, mut turns, changes, .. } = self.motion(around, &whole, own_state, &|_| true);
        self.stay(placed, own_state, (&mut state, &mut tweens), window);
        let staggered = if is_split { self.staggered(around) } else { Vec::new() };
        let stencil = stencil(placed, &changes);
        self.moves.push(Moves {
            state,
            tweens: tweens.clone(),
            window,
            turns: turns.iter().flat_map(|(_, _, turns)| turns.clone()).collect(),
            changes: changes.iter().flat_map(|(id, _, _, all)| all.iter().map(|change| (id.clone(), change.clone()))).collect(),
            during: own.effects.iter().zip(&during).filter_map(|(effect, during)| Some((effect.id.clone(), (*during)?))).collect(),
            stencil: stencil.clone(),
            staggered,
        });
        // What the element says about its shape itself counts more than what is given.
        for prop in [Prop::Drawn, Prop::W, Prop::H, Prop::Radius] {
            let is_free = *state.of(prop) == *State::default().of(prop) && !tweens.iter().any(|tween| tween.prop == prop);
            if is_free {
                *state.of(prop) = *{ given.state }.of(prop);
                tweens.extend(given.tweens.iter().filter(|tween| tween.prop == prop).cloned());
            }
        }
        let more: Vec<_> = given.turns.into_iter().filter(|(part, ..)| !turns.iter().any(|(own, ..)| own == part)).collect();
        turns.extend(more);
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
        // What changes the shape belongs to the shape, or it would be lost where the element has children as well.
        let (of_shape, tweens): (Vec<Tween>, Vec<Tween>) = tweens.into_iter().partition(|tween| tween.prop.is_of_shape());
        let State { drawn, w, h, radius, .. } = state;
        let form = State { drawn, w, h, radius, ..State::default() };
        let State { drawn, w, h, radius, .. } = State::default();
        let state = State { drawn, w, h, radius, ..state };
        let effects = self.effects(placed, &changes, &during);
        let shutter = self.shutter(placed, &tweens);
        let mut look = Look { state, tweens, shadow: own.shadow.clone(), is_cut: false, effects, shutter, mask: None, stencil, is_split };
        look.is_cut = (state.clip_right, state.clip_bottom) != (0.0, 0.0) || look.tweens.iter().any(|t| is_cut(t.prop));
        // The engine draws the shadow of a box itself, but it would cut that too.
        let of_box = if own.kind == Kind::Rect && !look.is_cut && look.stencil.is_none() { look.shadow.take() } else { None };

        let first = self.side();
        let mut content = Sides::default();
        content[first] = self.body(placed, of_box, window);
        for node in content[first].iter_mut().filter(|node| node.tweens.is_empty()) {
            if own.kind != Kind::Text {
                (node.base, node.tweens) = (form, of_shape.clone());
            }
            dress(node, &turns);
        }
        if is_split && own.kind == Kind::Text {
            content[first] = self.split(around, std::mem::take(&mut content[first]));
        }
        self.parents.push(placed);
        let (children, mask) = self.children(around, is_split);
        self.parents.pop();
        look.mask = mask;
        for (side, children) in children.into_iter().enumerate().filter(|(_, children)| !children.is_empty()) {
            match own.clip.filter(|_| own.kind == Kind::Rect) {
                Some(radius) => content[side].push(Node { clip: Some(radius), ..group(children, placed.rect) }),
                None => content[side].extend(children),
            }
        }
        let [under, over] = content;
        // The shadow lies below everything the element shows, so also below the clip.
        let above = Look { shadow: look.shadow.clone().filter(|_| first == 1), ..look.clone() };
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
        let Look { state, tweens, shadow, is_cut: cuts, effects, shutter, mask, stencil, is_split } = look;
        let is_group = matches!(own.kind, Kind::Group | Kind::Repeat | Kind::Captions);
        // A line of text is smaller than the box that a cut is measured from.
        let is_alone = !is_group
            && children.is_empty()
            && content.len() == 1
            && !(own.kind == Kind::Text && (cuts || is_split || !effects.is_empty() || stencil.is_some()));
        let mut whole = if is_alone { content.remove(0) } else { group(content, *rect) };
        let (x, y) = own.origin.unwrap_or((rect.w / 2.0, rect.h / 2.0));
        whole.origin = (rect.x + x, rect.y + y);
        whole.clip = match own.kind {
            Kind::Clip | Kind::Video => own.radius.filter(|radius| *radius > 0.0),
            kind => own.clip.filter(|_| kind != Kind::Rect && kind.uses("clip")),
        };
        let is_changed = !effects.is_empty() || mask.is_some() || stencil.is_some();
        (whole.effects, whole.mask, whole.stencil) = (effects, mask.map(Box::new), stencil.map(Box::new));
        // A node that is the shape itself keeps what changes the shape.
        let State { drawn, w, h, radius, .. } = whole.base;
        let of_shape = std::mem::take(&mut whole.tweens);
        if shadow.is_some() && (is_alone || cuts || whole.clip.is_some() || is_changed) {
            // The engine casts the shadow of a group's children, so what cuts or changes them goes on a node inside.
            let (cut, rest): (Vec<Tween>, _) = tweens.into_iter().partition(|t| is_cut(t.prop));
            let origin = whole.origin;
            whole.base = State { clip_right: state.clip_right, clip_bottom: state.clip_bottom, drawn, w, h, radius, ..State::default() };
            whole.tweens = [cut, of_shape].concat();
            whole = Node { origin, base: State { clip_right: 0.0, clip_bottom: 0.0, ..state }, tweens: rest, ..group(vec![whole], *rect) };
        } else {
            (whole.base, whole.tweens) = (State { drawn, w, h, radius, ..state }, [tweens, of_shape].concat());
        }
        (whole.drop, whole.blend, whole.shutter) = (shadow, own.blend, shutter);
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
            again: None,
        };
        // Under the next scene everything goes on, and without its effects it would look different there at once.
        let is_last = placed.element.kind == Kind::Adjust && end >= self.moments.end - 1e-6;
        let mut tweens = vec![jump(0.0, 1.0, start)];
        if !(is_last && self.pass.span.1 > self.moments.end) {
            tweens.push(jump(1.0, 0.0, end));
        }
        let base = State { opacity: 0.0, ..State::default() };
        // The box of the node inside: that of a text may be larger than the engine takes, and its lines fine.
        let rect = Rect { x: node.x, y: node.y, w: node.w, h: node.h };
        Node { base, tweens, ..group(vec![node], rect) }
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
            Kind::Adjust if !has_effect(own) => return Vec::new(),
            Kind::Adjust => {
                // In a group with others it changes only them, and where nothing is painted there is nothing. `Node::adjust` tells
                // which groups it goes through.
                let is_bare = |parent: &Element| parent.kind == Kind::Group && !has_effect(parent) && parent.shadow.is_none();
                let ground = self.parents.iter().all(|parent| parent.children.len() == 1 && is_bare(&parent.element));
                Shape::Adjust { radius: own.radius.unwrap_or_default(), ground }
            }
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
                    let src = match Cutout::used(&own.cutout).map(|cutout| media::cut_picture(self.dir, &src, cutout)) {
                        Some(Ok(cut)) => {
                            if media::nothing_left(&self.dir.join(&cut)).is_file() {
                                let message = format!("nothing in \"{src}\" stands out from its background, so the cutout is empty");
                                let place = format!("elements/{}", placed.id);
                                let finding =
                                    self.moments.site.error("cutout-lost", &place, Some(&placed.id), message, media::EMPTY.into());
                                self.add(placed, super::review::warning(finding));
                            }
                            cut
                        }
                        Some(Err(e)) => {
                            return self.lacks(
                                placed,
                                &format!("its background cannot be taken away: {e:#}"),
                                "use another picture, or remove `cutout`",
                            )
                        }
                        None => src,
                    };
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
            let shape = Shape::Text { font, size: style.size, ls: style.spacing, spans, outline, part: None };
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

    /// Finds effects whose time lies outside of `seen`, in which the element shows.
    fn look_at_times(&mut self, placed: &Placed, start: f64, seen: Window) {
        for own in placed.element.effects.iter().filter(|effect| effect.on) {
            let late = own.from.filter(|from| start + from >= seen.1 - 1e-6).map(|from| ("starts", from, "is gone by then"));
            let early = own.to.filter(|to| start + to <= seen.0 + 1e-6).map(|to| ("ends", to, "comes later"));
            if let Some((does, at, why)) = late.or(early) {
                let message = format!("the effect \"{}\" {does} at {at} s, but the element {why}", own.id);
                self.unseen(placed, message, "give the effect a time within that of its element; both count from the same moment");
            }
        }
    }

    /// Finds elements of the kind `adjust` that change nothing. Below those of the film lie the scenes.
    pub fn look_below(&mut self, placed: &[Placed], is_film: bool) {
        for (i, own) in placed.iter().enumerate() {
            if own.element.kind == Kind::Adjust && !has_effect(&own.element) {
                self.unseen(own, "it has no effect that is on, so it changes nothing".into(), "give it `effects`, or remove it");
            } else if own.element.kind == Kind::Adjust && i == 0 && !is_film {
                self.unseen(own, "nothing lies below it that it could change".into(), "`move` it above what it should change");
            }
            // One that is alone in a group changes what lies below that.
            self.look_below(if own.children.len() > 1 { &own.children } else { &[] }, false);
        }
    }

    fn unseen(&mut self, placed: &Placed, message: String, fix: &str) {
        let place = format!("elements/{}", placed.id);
        let finding = self.moments.site.error("effect-unseen", &place, Some(&placed.id), message, fix.into());
        self.add(placed, super::review::warning(finding));
    }

    /// When an effect is there, if it has a time. That counts from `start`; a fade without `from` or `to` begins or ends with the
    /// element, which shows in the window `seen`.
    fn during(&self, own: &format::Effect, start: f64, seen: Window) -> Option<During> {
        let (mut fade_in, mut fade_out) = (own.fade_in.max(0.0), own.fade_out.max(0.0));
        let from = own.from.map(|from| start + from).or((fade_in > 0.0).then_some(seen.0));
        let to = own.to.map(|to| (start + to).min(seen.1)).or((fade_out > 0.0).then_some(seen.1));
        // What lasts to the end stays as long as the element does, which may go on below the next scene.
        let to = to.filter(|to| fade_out > 0.0 || *to < seen.1 - 1e-6);
        if from.is_none() && to.is_none() {
            return None;
        }
        // Fades that do not fit into the time share it.
        let room = to.unwrap_or(seen.1) - from.unwrap_or(seen.0);
        if room > 0.0 && fade_in + fade_out > room {
            let share = room / (fade_in + fade_out);
            (fade_in, fade_out) = (fade_in * share, fade_out * share);
        }
        let on_frame = |at: Option<f64>| at.map(|at| self.moments.on_frame(at));
        Some(During { from: on_frame(from), to: on_frame(to), fade_in, fade_out })
    }

    /// The effects that are on, with their values and how these change, each with its time.
    fn effects(&self, placed: &Placed, changes: &[(String, String, Amount, Vec<Change>)], during: &[Option<During>]) -> Vec<Effect> {
        // One whose time comes only after the end of its element is never seen. `look_at_times` tells that.
        let is_seen = |during: &Option<During>| during.and_then(|own| own.from.zip(own.to)).is_none_or(|(from, to)| from < to);
        let made =
            placed.element.effects.iter().zip(during).filter(|(effect, during)| effect.on && is_seen(during)).map(|(own, during)| {
                let mut effect = Effect { kind: own.kind.clone(), values: own.values.clone(), changes: Vec::new(), during: *during };
                for (_, name, first, all) in changes.iter().filter(|(id, ..)| *id == own.id) {
                    effect.values.insert(name.clone(), first.clone());
                    effect.changes.extend(all.clone());
                }
                effect
            });
        // One that does not exist is told where the format is checked.
        made.filter(|effect| crate::effects::named(&effect.kind).is_some()).collect()
    }

    /// Seconds for which the element is exposed, if it moves as a whole.
    fn shutter(&self, placed: &Placed, tweens: &[Tween]) -> Option<f64> {
        let degrees = placed.element.motion_blur.or(self.motion_blur).filter(|degrees| *degrees > 0.0)?;
        let moves = |tween: &Tween| matches!(tween.prop, Prop::X | Prop::Y | Prop::Scale | Prop::ScaleX | Prop::ScaleY | Prop::Rotation);
        tweens.iter().any(moves).then_some(degrees / 360.0 / self.moments.fps)
    }

    /// The children, without the one that says where the others are seen.
    fn children(&mut self, (placed, item, window): Around<'a>, is_split: bool) -> (Sides, Option<Mask>) {
        let own = placed.element.mask.as_ref();
        let count = parts(placed).len();
        let mut entries = Vec::new();
        if is_split {
            entries = placed.element.motion.iter().filter(|entry| entry.stagger.is_some()).map(|e| (e, motion::delays(e, count))).collect();
        }
        let (mut sides, mut mask, mut i) = (Sides::default(), None, 0);
        for child in &placed.children {
            if let Some(format::Mask::Child { by, invert, .. }) = own.filter(|own| own.child() == Some(child.element.id.as_str())) {
                let made = self.element(child, item, window, Moved::default());
                let node = group(made.into_iter().flatten().collect(), placed.rect);
                mask = Some(Mask { node, by: *by, invert: *invert });
                continue;
            }
            let mut made;
            if is_split {
                let entries: Vec<(&Motion, f64)> = entries.iter().map(|(entry, delays)| (*entry, delays[i])).collect();
                i += 1;
                let kind = child.element.kind;
                let of_shape = |target: &Target| match target {
                    Target::Prop(Prop::Radius) | Target::Part(_) => kind.uses(&target.name()),
                    Target::Prop(prop) => prop.is_of_shape(),
                    Target::Effect { .. } => false,
                };
                let given = self.part((placed, item, window), &entries, &of_shape);
                made = self.element(child, item, window, given);
                let moved = self.part((placed, item, window), &entries, &is_of_place);
                for nodes in made.iter_mut().filter(|nodes| !nodes.is_empty()) {
                    *nodes = vec![self.moving(placed, std::mem::take(nodes), child.rect, &moved)];
                }
            } else {
                made = self.element(child, item, window, Moved::default());
            }
            sides.iter_mut().zip(made).for_each(|(side, nodes)| side.extend(nodes));
        }
        let Some(own) = own.and_then(format::Mask::child) else { return (sides, None) };
        if mask.is_none() && !placed.element.kind.uses("children") {
            let message = format!("an element of the kind \"{}\" has no children to be its mask", placed.element.kind.name());
            self.note(placed, "kind-mismatch", message, format::NO_CHILD);
        } else if mask.is_none() {
            let known = placed.children.iter().map(|child| child.element.id.as_str()).collect();
            let place = format!("elements/{}/mask", placed.id);
            self.add(placed, self.moments.site.unknown(&place, Some(&placed.id), "child", own, known));
        }
        (sides, mask)
    }

    /// How entries of its motion move the element or a part of it, which has these values of its own. Each entry comes later by
    /// its seconds, and only the tracks that `takes` wants are used.
    fn motion(&mut self, around: Around, entries: &[(&Motion, f64)], own: State, takes: &dyn Fn(&Target) -> bool) -> Moved {
        let (placed, item, window) = around;
        let parts: Vec<Kind> = parts(placed).into_iter().map(|part| part.element.kind).collect();
        let cx = motion::Context {
            presets: &self.template.presets,
            moments: self.moments,
            id: &placed.id,
            own,
            item,
            window,
            kind: placed.element.kind,
            parts: &parts,
            effects: &placed.element.effects,
            mask: placed.element.mask.as_ref(),
            colors: &self.template.tokens.colors,
        };
        let mut moved = motion::moved(entries, &cx, takes);
        std::mem::take(&mut moved.found).into_iter().for_each(|finding| self.add(placed, finding));
        moved
    }

    /// An element that a morph brings from the scene before is there already, and one that goes on does not leave.
    fn stay(&self, placed: &Placed, rest: State, (state, tweens): (&mut State, &mut Vec<Tween>), window: Window) {
        let (came, goes) = (self.pass.came.contains(&placed.id), self.pass.goes.contains(&placed.id));
        // What repeats is neither an entrance nor an exit.
        let repeats: Vec<Prop> = tweens.iter().filter(|tween| tween.again.is_some()).map(|tween| tween.prop).collect();
        let (kept, mut once): (Vec<Tween>, Vec<Tween>) = std::mem::take(tweens).into_iter().partition(|t| repeats.contains(&t.prop));
        if came {
            without_entrance(rest, state, &mut once, window.0);
        }
        if goes {
            without_exit(rest, &mut once, window.1);
        }
        *tweens = [kept, once].concat();
    }

    /// How one part moves, as `motion`, but in a morph without its entrance and exit.
    fn part(&mut self, around: Around, entries: &[(&Motion, f64)], takes: &dyn Fn(&Target) -> bool) -> Moved {
        let (placed, _, window) = around;
        let mut moved = self.motion(around, entries, State::default(), takes);
        // The last of them may arrive long after the first, and the first may leave long before the last.
        let late = entries.iter().map(|(_, later)| later.abs()).fold(0.0, f64::max);
        self.stay(placed, State::default(), (&mut moved.state, &mut moved.tweens), (window.0 + late, window.1 - late));
        moved
    }

    /// Nodes that move together around their middle.
    fn moving(&self, placed: &Placed, mut nodes: Vec<Node>, rect: Rect, moved: &Moved) -> Node {
        // Inside a layer of its own there would be nothing to mix with.
        let blend = if let [node] = &mut nodes[..] { node.blend.take() } else { None };
        let Rect { x, y, w, h } = rect;
        let (base, tweens, shutter) = (moved.state, moved.tweens.clone(), self.shutter(placed, &moved.tweens));
        Node { origin: (x + w / 2.0, y + h / 2.0), base, tweens, shutter, blend, ..group(nodes, rect) }
    }

    /// What the parts of an element do, for the editor.
    fn staggered(&mut self, around: Around) -> Vec<Staggered> {
        let placed = around.0;
        let is_text = placed.element.kind == Kind::Text;
        let mut all = Vec::new();
        for entry in &placed.element.motion {
            let Some(Stagger { each, by, from }) = entry.stagger else { continue };
            let count = if is_text { self.pieces(placed, by).len() } else { parts(placed).len() };
            let delays = motion::delays(entry, count);
            let (first, last) = delays.iter().fold((f64::MAX, f64::MIN), |(first, last), n| (first.min(*n), last.max(*n)));
            if count == 0 {
                continue;
            }
            let Moved { tweens, turns, .. } = self.part(around, &[(entry, first)], &|_| true);
            let turns = turns.into_iter().flat_map(|(_, _, turns)| turns).collect();
            let (by, from) = (words_of::<By>()[by as usize], words_of::<StaggerFrom>()[from as usize]);
            all.push(Staggered { count, each, by: is_text.then_some(by), from, spread: last - first, tweens, turns });
        }
        all
    }

    /// The pieces of a text, without the spaces between them.
    fn pieces(&self, placed: &Placed, by: By) -> Vec<Piece> {
        let Some(style) = placed.element.style.as_ref().and_then(|name| self.template.tokens.text.get(name)) else { return Vec::new() };
        let mut pieces = Vec::new();
        for (i, line) in placed.lines.iter().enumerate() {
            let text: String = line.spans.iter().map(|span| span.text.as_str()).collect();
            let letters = self.assets.letters(&style.font, style.size, style.spacing, &text);
            let spaces: Vec<bool> = text.chars().map(is_space).collect();
            let words = letters.split(|letter| spaces[letter.from]).filter(|word| !word.is_empty());
            let made: Vec<&[Letter]> = match by {
                By::Lines => vec![&letters[..]],
                By::Words => words.collect(),
                By::Letters => words.flat_map(|word| word.chunks(1)).collect(),
            };
            for letters in made {
                let (left, right) = letters.iter().fold((f32::MAX, f32::MIN), |(a, b), letter| (a.min(letter.left), b.max(letter.right)));
                let (from, to) = (letters[0].from, letters[letters.len() - 1].to);
                pieces.push(Piece { line: i, from, to, rect: Rect { x: line.x + left, y: line.y, w: right - left, h: line.h } });
            }
        }
        pieces
    }

    /// The lines of a text as parts that move one after the other. Lines hold words, and words hold letters, so that each entry
    /// moves what it names as a whole.
    fn split(&mut self, around: Around, lines: Vec<Node>) -> Vec<Node> {
        let entries = &around.0.element.motion;
        let mut levels: Vec<Level> = Vec::new();
        for by in [By::Lines, By::Words, By::Letters] {
            let own: Vec<&Motion> = entries.iter().filter(|entry| entry.stagger.is_some_and(|stagger| stagger.by == by)).collect();
            if own.is_empty() {
                continue;
            }
            let pieces = self.pieces(around.0, by);
            let delays: Vec<Vec<f64>> = own.iter().map(|entry| motion::delays(entry, pieces.len())).collect();
            let moved = |(i, piece): (usize, Piece)| {
                let entries: Vec<(&Motion, f64)> = own.iter().zip(&delays).map(|(entry, delays)| (*entry, delays[i])).collect();
                (piece, self.part(around, &entries, &is_of_place))
            };
            levels.push(Level { by, pieces: pieces.into_iter().enumerate().map(moved).collect() });
        }
        let has_line = lines.iter().any(|line| matches!(&line.shape, Shape::Text { outline: Some(_), .. }));
        let split = Split { placed: around.0, turns: self.colours(around, &levels), lines, has_line };
        // The line around a letter would lie on its neighbour, so all of them go below all letters.
        let layers: &[Ink] = if has_line { &[Ink::Line, Ink::Letter] } else { &[Ink::Letter] };
        let whole = |line: usize| Piece { line, from: 0, to: usize::MAX, rect: Rect::default() };
        let all =
            |ink: &Ink| (0..split.lines.len()).flat_map(|line| self.nest(&split, &levels, whole(line), &[], *ink)).collect::<Vec<_>>();
        layers.iter().flat_map(all).collect()
    }

    /// The colours of the smallest pieces, where those of every entry come together.
    fn colours(&mut self, around: Around, levels: &[Level]) -> Vec<Vec<(Paintable, String, Vec<Turn>)>> {
        let entries = &around.0.element.motion;
        let delays: Vec<Vec<f64>> = entries
            .iter()
            .map(|entry| {
                let level = levels.iter().find(|level| entry.stagger.is_some_and(|stagger| stagger.by == level.by));
                level.map_or_else(Vec::new, |level| motion::delays(entry, level.pieces.len()))
            })
            .collect();
        let Some(smallest) = levels.last() else { return Vec::new() };
        let mut all = Vec::new();
        for (piece, _) in &smallest.pieces {
            let own = entries.iter().zip(&delays).map(|(entry, delays)| {
                let level = levels.iter().find(|level| entry.stagger.is_some_and(|stagger| stagger.by == level.by));
                let i = level.and_then(|level| level.pieces.iter().position(|(around, _)| around.holds(piece)));
                (entry, i.map_or(0.0, |i| delays[i]))
            });
            let own: Vec<(&Motion, f64)> = own.collect();
            all.push(self.motion(around, &own, State::default(), &|target| matches!(target, Target::Part(_))).turns);
        }
        all
    }

    /// The pieces inside of one, with those inside of them. `around` tells when those around them are clear.
    fn nest(&self, split: &Split, levels: &[Level], within: Piece, around: &[Clear], ink: Ink) -> Vec<Node> {
        let Some((level, smaller)) = levels.split_first() else { return Vec::new() };
        let mut nodes = Vec::new();
        for (i, (piece, moved)) in level.pieces.iter().enumerate().filter(|(_, (piece, _))| within.holds(piece)) {
            let clear = if split.has_line { [around, &clear(moved)].concat() } else { Vec::new() };
            let inside =
                if smaller.is_empty() { split.inked(i, piece, &clear, ink) } else { self.nest(split, smaller, *piece, &clear, ink) };
            nodes.push(self.moving(split.placed, inside, piece.rect, moved));
        }
        nodes
    }

    /// Whether the engine can copy the pixels of the scene's clips into this element, which is much faster than drawing them.
    fn is_plain(&self, placed: &Placed, item: Item, state: State, tweens: &[Tween]) -> bool {
        let own = &placed.element;
        let is_moved = |prop: Prop| {
            let mut own = state;
            *own.of(prop) != *State::default().of(prop) || tweens.iter().any(|t| t.prop == prop)
        };
        let turned = [
            Prop::Opacity,
            Prop::X,
            Prop::Y,
            Prop::ScaleX,
            Prop::Rotation,
            Prop::Blur,
            Prop::ClipRight,
            Prop::ClipBottom,
            Prop::W,
            Prop::H,
            Prop::Radius,
        ];
        let is_small = state.scale < 1.0 || tweens.iter().any(|t| t.prop == Prop::Scale && (t.from < 1.0 || t.to < 1.0));
        let has_time = own.from.is_some() || own.to.is_some();
        let has_look = own.radius.is_some_and(|radius| radius != 0.0)
            || own.shadow.is_some()
            || own.origin.is_some() && is_moved(Prop::Scale)
            || own.blend.is_some()
            || own.mask.is_some()
            || own.effects.iter().any(|effect| effect.on);
        let Rect { x, y, w, h } = placed.rect;
        let (wide, high) = self.format;
        let is_inside = x >= 0.0 && y >= 0.0 && x + w <= wide as f32 && y + h <= high as f32;
        let is_still = !turned.into_iter().any(is_moved);
        let has_joins = self.slots[own.id.as_str()]
            .iter()
            .any(|part| Join::of(part.clip.transition.as_ref(), self.moments.fps, &self.template.tokens.colors).is_some());
        let is_cut_in = |how: &Transition| matches!(how.kind, TransitionKind::PunchIn | TransitionKind::Match);
        let is_changed = |part: &Part| {
            steer(part, self.moments.fps).is_some()
                || Speed::used(&part.clip.speed).is_some()
                || part.clip.cutout.is_some()
                || part.clip.transition.as_ref().is_some_and(is_cut_in)
        };
        let is_steered = self.slots[own.id.as_str()].iter().any(is_changed);
        let is_alone = !self.pass.is_drawn
            && !is_steered
            && !self.is_moved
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
        let mut before: Option<(&Part, Entry)> = None;
        for part in parts.iter().filter(|part| part.end > part.first) {
            let (at, end) = (part.first as f64 / fps, part.end as f64 / fps);
            let join = Join::of(part.clip.transition.as_ref(), fps, &self.template.tokens.colors);
            let join = join.map(|join| Join { at, seconds: join.seconds.min(end - at), ..join });
            // What the cut before did to the old one, counted until now.
            let (cut_from, old_entry) = before
                .take()
                .map_or((None, Entry::default()), |(old, entry)| (Some(old), Entry { since: at - old.first as f64 / fps, ..entry }));
            let below = cut_from.zip(join.as_ref()).and_then(|(old, join)| {
                let wanted = Wanted {
                    key: String::new(),
                    element: placed.id.clone(),
                    clip: Some(old.clip.id.clone()),
                    src: old.clip.src.clone(),
                    from: old.clip.r#in + (at - old.start).max(0.0),
                    at,
                    frames: 0,
                    size: (0, 0),
                    focus: old.clip.focus.point(),
                    steer: steer(old, fps),
                    paced: paced(old, fps, at),
                    rect: placed.rect,
                    entry: old_entry.clone(),
                    cutout: Cutout::used(&old.clip.cutout).cloned(),
                    is_matte: false,
                    sound: None,
                    look: old.clip.look,
                    is_loose: false,
                    is_held: true,
                    starts: false,
                    ends: false,
                };
                self.reel(placed, wanted, (window.0.max(at), window.1.min(at + join.seconds)))
            });
            let transition = part.clip.transition.as_ref().filter(|_| cut_from.is_some());
            let second = pace::reaches(Speed::used(&part.clip.speed), part.clip.r#in, (at - part.start).max(0.0));
            let matched = cut_from.and_then(|old| {
                let second_of = pace::reaches(Speed::used(&old.clip.speed), old.clip.r#in, (at - 1.0 / fps - old.start).max(0.0));
                let (focus, steer) = (old.clip.focus.point(), steer(old, fps));
                let punch = old_entry.punch.map(|punch| (punch, old_entry.since - 1.0 / fps));
                let last = Last { src: old.clip.src.clone(), second: second_of, rect: placed.rect, focus, steer, punch };
                Matched::of(transition, last, second)
            });
            let punch = transition.and_then(Punch::of).map(|punch| punch.after(old_entry.punch));
            let entry = Entry { punch, matched: matched.map(Arc::new), since: 0.0 };
            before = Some((part, entry.clone()));
            let wanted = Wanted {
                key: String::new(),
                element: placed.id.clone(),
                clip: Some(part.clip.id.clone()),
                src: part.clip.src.clone(),
                from: part.clip.r#in + (at - part.start).max(0.0),
                at,
                frames: 0,
                size: (0, 0),
                focus: part.clip.focus.point(),
                steer: steer(part, fps),
                paced: paced(part, fps, at),
                rect: placed.rect,
                entry,
                cutout: Cutout::used(&part.clip.cutout).cloned(),
                is_matte: false,
                sound: part.clip.sound,
                look: part.clip.look,
                is_loose: false,
                is_held: false,
                starts: true,
                ends: true,
            };
            let node = self.reel(placed, wanted, (window.0.max(at), window.1.min(end)));
            match join.filter(|_| below.is_some()) {
                Some(join) if join.kind == TransitionKind::Cutout => {
                    let (before, after): (Vec<Node>, Vec<Node>) = (below.into_iter().collect(), node.into_iter().collect());
                    let on = transition.and_then(|how| how.on.clone()).unwrap_or(Subject::Person);
                    match subject(self.dir, &after, &self.wanted.iter().collect::<Vec<_>>(), &on) {
                        Some(Ok((alone, more))) => {
                            self.wanted.extend(more);
                            nodes.extend(join.cut_out(before, alone, after, placed.rect));
                        }
                        _ => nodes.extend(join.mix(before, after, placed.rect)),
                    }
                }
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
        let (focus, from) = (own.focus.clone().unwrap_or_default(), own.r#in.unwrap_or_default());
        let seconds = (window.1 - window.0).min(LONGEST);
        let wanted = Wanted {
            key: String::new(),
            element: placed.id.clone(),
            clip: None,
            src,
            from,
            at: window.0,
            frames: 0,
            size: (0, 0),
            focus: focus.point(),
            steer: Steer::of(&focus, own.stabilize, (from, pace::reaches(Speed::used(&own.speed), from, seconds))),
            paced: Paced::of(&own.speed, from, 0.0, seconds),
            rect: placed.rect,
            entry: Entry::default(),
            cutout: Cutout::used(&own.cutout).cloned(),
            is_matte: false,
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
        let frame = |seconds: f64| (seconds * fps - ROUNDED).ceil().max(0.0) as usize;
        let (starts, ends) = (window.0 >= -1e-6, window.1 <= self.moments.end + 1e-6);
        let from_at = |at: f64| {
            let from = wanted.paced.as_ref().map_or(wanted.from + (at - wanted.at), |paced| paced.file_at(at - wanted.at));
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
            let paced = wanted.paced.as_ref().map(|paced| paced.later(at - wanted.at));
            let part = Wanted { at, from: from_at(at), paced, frames: end.saturating_sub(first), starts, ends, ..wanted.clone() };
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
        let reel = Reel {
            src: key.clone(),
            at,
            seconds: frames as f64 / fps,
            size,
            first: 0,
            crop: None,
            matrix: Matrix::Bt709,
            plays: None,
            views: Vec::new(),
        };
        let from = from_at(at);
        let paced = wanted.paced.as_ref().map(|paced| paced.later(at - wanted.at));
        let entry = Entry { since: wanted.entry.since + at - wanted.at, ..wanted.entry.clone() };
        self.wanted.push(Wanted { key, entry, paced, starts, ends, from, at, frames, size, is_held: wanted.is_held || goes_on, ..wanted });
        let Some(last) = self.wanted.last().filter(|wanted| wanted.cutout.is_some()).cloned() else {
            return self.drawable(placed, node(Shape::Video(reel), placed.rect));
        };
        // Light where something stays, dark where the background was: a second video that masks the first.
        let key = format!("{} matte", last.key);
        let matte = node(Shape::Video(Reel { src: key.clone(), ..reel.clone() }), placed.rect);
        self.wanted.push(Wanted { key, is_matte: true, sound: None, ..last });
        let cut = Mask { node: matte, by: MaskBy::Light, invert: false };
        let cut = Node { mask: Some(Box::new(cut)), ..node(Shape::Video(reel), placed.rect) };
        self.drawable(placed, group(vec![cut], placed.rect))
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

/// How the crop of a clip changes, planned for all the time in which it shows, and a little more for the clip or scene that comes
/// over it.
fn steer(part: &Part, fps: f64) -> Option<Steer> {
    let from = part.clip.r#in;
    let end = pace::reaches(Speed::used(&part.clip.speed), from, part.end as f64 / fps - part.start + AFTER);
    Steer::of(&part.clip.focus, part.clip.stabilize, (from, end))
}

/// How fast a clip plays from this second of the scene on.
fn paced(part: &Part, fps: f64, at: f64) -> Option<Paced> {
    Paced::of(&part.clip.speed, part.clip.r#in, (at - part.start).max(0.0), part.end as f64 / fps - part.start + AFTER)
}

impl Piece {
    fn holds(&self, other: &Piece) -> bool {
        self.line == other.line && self.from <= other.from && other.to <= self.to
    }
}

/// What of a text is painted: the lines around its letters, or the letters.
#[derive(Clone, Copy, PartialEq)]
enum Ink {
    Line,
    Letter,
}

/// Opacities that are 1 while a piece is clear, and 0 while it fades or is blurred.
type Clear = (f32, Vec<Tween>);

fn clear(Moved { state, tweens, .. }: &Moved) -> Vec<Clear> {
    let of = |prop: Prop, is_clear: fn(f32) -> bool| {
        let own: Vec<&Tween> = tweens.iter().filter(|tween| tween.prop == prop).collect();
        let first = is_clear(*{ *state }.of(prop));
        let jump = |tween: &Tween, at: f64, is_clear: bool| {
            let to = f32::from(u8::from(is_clear));
            Tween { prop: Prop::Opacity, from: to, to, at, dur: 0.0, ease: Ease::None, through: Vec::new(), again: tween.again }
        };
        let jumps = |tween: &&Tween| {
            let (from, to) = (is_clear(tween.from), is_clear(tween.to));
            [jump(tween, tween.at, from && to), jump(tween, tween.at + tween.dur, to)]
        };
        (!first || !own.is_empty()).then(|| (f32::from(u8::from(first)), own.iter().flat_map(jumps).collect()))
    };
    [of(Prop::Opacity, |n| n >= 1.0), of(Prop::Blur, |n| n <= 0.0)].into_iter().flatten().collect()
}

/// A text that is taken apart.
struct Split<'s> {
    placed: &'s Placed,
    lines: Vec<Node>,
    /// Of every one of the smallest pieces.
    turns: Vec<Vec<(Paintable, String, Vec<Turn>)>>,
    /// Whether there is a line around its letters.
    has_line: bool,
}

impl Split<'_> {
    /// One of the smallest pieces, painted where it stands in its line. While it fades, its letters lie right on their own line,
    /// which would shine through them otherwise.
    fn inked(&self, i: usize, piece: &Piece, clear: &[Clear], ink: Ink) -> Vec<Node> {
        let line = &self.lines[piece.line];
        let slice = Some(Slice { from: piece.from, to: piece.to, x: line.x, w: line.w });
        let mut letters = Node { x: piece.rect.x, w: piece.rect.w, ..line.clone() };
        if !self.turns[i].is_empty() {
            dress(&mut letters, &self.turns[i]);
        }
        let mut line = Node { turns: Vec::new(), ..letters.clone() };
        if let Shape::Text { outline, part, .. } = &mut letters.shape {
            (*outline, *part) = (None, slice);
        }
        if let Shape::Text { spans, part, .. } = &mut line.shape {
            spans.iter_mut().for_each(|span| span.color = Fill::Solid("#0000".into()));
            *part = slice;
        }
        let seen = |node: Node, opacity: f32, tweens: Vec<Tween>| Node {
            base: State { opacity, ..State::default() },
            tweens,
            ..group(vec![node], piece.rect)
        };
        match ink {
            Ink::Letter => vec![clear.iter().fold(letters, |node, (first, tweens)| seen(node, *first, tweens.clone()))],
            Ink::Line => {
                let unclear = clear.iter().map(|(first, tweens)| {
                    let other = tweens.iter().map(|tween| Tween { from: 1.0 - tween.from, to: 1.0 - tween.to, ..tween.clone() });
                    seen(letters.clone(), 1.0 - first, other.collect())
                });
                [line].into_iter().chain(unclear).collect()
            }
        }
    }
}

/// Whether it changes the place, size, angle or look of all that a part shows, and not its shape.
fn is_of_place(target: &Target) -> bool {
    matches!(target, Target::Prop(prop) if !prop.is_of_shape())
}

/// The children that a `stagger` moves one after the other: not the one that only says where the others are seen.
fn parts(placed: &Placed) -> Vec<&Placed> {
    let mask = placed.element.mask.as_ref().and_then(format::Mask::child);
    placed.children.iter().filter(|child| Some(child.element.id.as_str()) != mask).collect()
}

/// The shape in which the element is seen, with what changes about it.
fn stencil(placed: &Placed, changes: &[(String, String, Amount, Vec<Change>)]) -> Option<Stencil> {
    let mut own = placed.element.mask.as_ref()?.stencil()?.clone();
    for (_, name, first, all) in changes.iter().filter(|(id, ..)| id == format::Mask::ID) {
        own.how.values.insert(name.clone(), first.clone());
        own.how.changes.extend(all.clone());
    }
    Some(own)
}

/// Puts the first colour or path into a shape, and lets it change.
fn dress(node: &mut Node, turns: &[(Paintable, String, Vec<Turn>)]) {
    for (part, first, _) in turns {
        // As a turn that is over: the shape then has the value.
        let first = Turn { part: *part, from: first.clone(), to: first.clone(), at: 0.0, dur: 0.0, ease: Ease::None, again: None };
        node.turns = vec![first];
        *node = node.now(0.0).into_owned();
    }
    node.turns = turns.iter().flat_map(|(_, _, all)| all.clone()).collect();
}

/// How the whole element appears.
#[derive(Clone)]
struct Look {
    effects: Vec<Effect>,
    shutter: Option<f64>,
    mask: Option<Mask>,
    stencil: Option<Stencil>,
    state: State,
    tweens: Vec<Tween>,
    /// Cast by everything the element shows.
    shadow: Option<Shadow>,
    /// Whether `clipRight` or `clipBottom` cuts it.
    is_cut: bool,
    /// Whether its parts have moves of their own.
    is_split: bool,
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
        || own.effects.iter().any(|effect| effect.on)
        || own.blend.is_some()
        || own.mask.is_some()
        || own.from.is_some()
        || own.to.is_some()
        || own.opacity.is_some_and(|n| n < 1.0)
        || own.rotation.is_some_and(|n| n != 0.0)
        || own.scale.is_some_and(|n| n != 1.0)
        || casts && is_bare
        || cut.is_some_and(|radius| radius > 0.0 || !is_inside)
}
