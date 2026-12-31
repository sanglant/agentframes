//! How one scene or clip replaces another. The one before goes on below or beside the new one for the length of the
//! transition, so nothing after it moves in time.

use std::collections::BTreeMap;

use super::format::{name_colors, Align, Direction, Element, Kind, Transition, TransitionKind};
use super::layout::{Placed, Rect};
use crate::draw::turned;
use crate::model::{Again, Amount, Ease, Effect, Node, Prop, Shape, State, Tween};
use crate::passage;

/// Seconds, unless the transition says otherwise.
const LENGTH: f64 = 0.5;
const CUTOUT: f64 = 0.9;
/// Pixels of the line around what comes first in a cutout.
const OUTLINE: f32 = 10.0;
/// Seconds at the ends of a scene in which a move from or to nowhere is an entrance or an exit.
const EDGE: f64 = 1.5;

/// A transition with everything decided, in seconds of the thing that comes.
#[derive(Clone, Debug)]
pub struct Join {
    pub kind: TransitionKind,
    pub direction: Option<Direction>,
    pub ease: Ease,
    pub at: f64,
    pub seconds: f64,
    /// The shader that mixes both sides, with its values.
    pub how: Option<Effect>,
}

impl Join {
    /// `None` for a plain cut. The length is a whole number of frames.
    pub fn of(transition: Option<&Transition>, fps: f64, colors: &BTreeMap<String, String>) -> Option<Join> {
        let transition = transition.filter(|transition| !transition.kind.is_cut())?;
        let usual = match transition.kind {
            TransitionKind::Cutout => CUTOUT,
            kind => passage::named(kind.name()).map_or(LENGTH, |spec| spec.length),
        };
        let frames = (transition.length.unwrap_or(usual) * fps).round().max(1.0);
        let ease = transition.ease.unwrap_or(Ease::Power2InOut);
        let (kind, direction) = (transition.kind, transition.direction);
        let how = if kind == TransitionKind::Cutout { Some(line(transition, colors)) } else { transition.how(colors) };
        Some(Join { kind, direction, ease, at: 0.0, seconds: frames / fps, how })
    }

    fn tween(&self, prop: Prop, from: f32, to: f32) -> Tween {
        // A little early, because the first frame and this time may differ by a rounding error.
        Tween { prop, from, to, at: self.at - 1e-9, dur: self.seconds, ease: self.ease, through: Vec::new(), again: None }
    }

    /// Both sides over each other. `area` is what they fill.
    pub fn mix(&self, before: Vec<Node>, after: Vec<Node>, area: Rect) -> Vec<Node> {
        let moved = |from: (f32, f32), to: (f32, f32), nodes: Vec<Node>| {
            let base = State { x: from.0, y: from.1, ..State::default() };
            let tweens = vec![self.tween(Prop::X, from.0, to.0), self.tween(Prop::Y, from.1, to.1)];
            Node { base, tweens, ..group(nodes, area) }
        };
        if let Some(how) = self.how.clone().filter(|_| self.kind != TransitionKind::Cutout) {
            let base = State { drawn: 0.0, ..State::default() };
            let shape = Shape::Passage { how, before, after };
            return vec![Node {
                base,
                tweens: vec![self.tween(Prop::Drawn, 0.0, 1.0)],
                ..Node::new(shape, [area.x, area.y, area.w, area.h])
            }];
        }
        match self.kind {
            TransitionKind::Slide => {
                let (x, y) = way(self.direction.unwrap_or(Direction::Left), area);
                let cut = |node: Node| Node { clip: Some(0.0), ..group(vec![node], area) };
                vec![cut(group(vec![moved((0.0, 0.0), (x, y), before), moved((-x, -y), (0.0, 0.0), after)], area))]
            }
            TransitionKind::Wipe => {
                // A window slides over the new picture, which stays where it is.
                let (x, y) = way(self.direction.unwrap_or(Direction::Right), area);
                let still = moved((x, y), (0.0, 0.0), after);
                vec![group(before, area), Node { clip: Some(0.0), ..moved((-x, -y), (0.0, 0.0), vec![still]) }]
            }
            _ => vec![group(before, area), self.faded(group(after, area), 0.0, 1.0)],
        }
    }

    /// `subject`, which is a part of `after`, jumps in over `before`, with a line around it; then the rest comes behind it.
    pub fn cut_out(&self, before: Vec<Node>, subject: Vec<Node>, after: Vec<Node>, area: Rect) -> Vec<Node> {
        let part = |prop, from, to, begin: f64, end: f64, ease| {
            let (at, dur) = (self.at - 1e-9 + self.seconds * begin, self.seconds * (end - begin));
            Tween { prop, from, to, at, dur, ease, through: Vec::new(), again: None }
        };
        let middle = (area.x + area.w / 2.0, area.y + area.h / 2.0);
        // On top until the whole picture is there, or its line would show through.
        let jump = Node {
            origin: (middle.0 - area.x, middle.1 - area.y),
            base: State { scale: 1.35, opacity: 0.0, ..State::default() },
            tweens: vec![
                part(Prop::Scale, 1.35, 1.0, 0.0, 0.3, Ease::Power3Out),
                part(Prop::Opacity, 0.0, 1.0, 0.0, 0.12, Ease::None),
                part(Prop::Opacity, 1.0, 0.0, 0.88, 1.0, Ease::None),
            ],
            effects: self.how.clone().into_iter().collect(),
            ..group(subject, area)
        };
        let rest = Node {
            base: State { opacity: 0.0, ..State::default() },
            tweens: vec![part(Prop::Opacity, 0.0, 1.0, 0.6, 0.88, self.ease)],
            ..group(after, area)
        };
        vec![group(before, area), rest, Node { clip: Some(0.0), ..group(vec![jump], area) }]
    }

    fn faded(&self, node: Node, from: f32, to: f32) -> Node {
        let area = Rect { x: node.x, y: node.y, w: node.w, h: node.h };
        Node {
            base: State { opacity: from, ..State::default() },
            tweens: vec![self.tween(Prop::Opacity, from, to)],
            ..group(vec![node], area)
        }
    }

    /// The layers of two scenes, each as its element with its nodes, bottom first. Those of the same id become one.
    pub fn morph(&self, before: Vec<(Placed, Vec<Node>)>, after: Vec<(Placed, Vec<Node>)>) -> Vec<Node> {
        let mut layers: Vec<(Option<String>, Vec<Node>)> = Vec::new();
        let mut before: Vec<(Placed, Option<Vec<Node>>)> = before.into_iter().map(|(placed, nodes)| (placed, Some(nodes))).collect();
        for (placed, nodes) in after {
            let area = Look::of(&placed).area;
            let Some(old) = before.iter_mut().find(|(old, nodes)| nodes.is_some() && is_same(old, &placed)) else {
                layers.push((None, vec![self.faded(group(nodes, area), 0.0, 1.0)]));
                continue;
            };
            let (from, to) = (Look::of(&old.0), Look::of(&placed));
            let gone = old.1.take().unwrap_or_default();
            let came = self.changed(nodes, &to, &from, &to);
            let mut both = Vec::new();
            if !looks_alike(&old.0, &placed) {
                let left = self.changed(gone, &from, &from, &to);
                // A box is covered by the new one; through a text the old one would show until the end.
                both.push(if is_box(&placed) { left } else { self.faded(left, 1.0, 0.0) });
                both.push(self.faded(came, 0.0, 1.0));
            } else {
                both.push(came);
            }
            layers.push((Some(placed.id.clone()), both));
        }
        // What leaves stays above the last layer that it lay above.
        let mut place = 0;
        for (placed, nodes) in before {
            match nodes {
                None => place = layers.iter().position(|(id, _)| id.as_ref() == Some(&placed.id)).map_or(place, |i| i + 1),
                Some(nodes) => {
                    layers.insert(place, (None, vec![self.faded(group(nodes, Look::of(&placed).area), 1.0, 0.0)]));
                    place += 1;
                }
            }
        }
        layers.into_iter().flat_map(|(_, nodes)| nodes).collect()
    }

    /// Nodes that look as `own`, going from the place, size and angle of `from` to those of `to`.
    fn changed(&self, nodes: Vec<Node>, own: &Look, from: &Look, to: &Look) -> Node {
        let state = |look: &Look| State {
            x: look.middle.0 - own.middle.0,
            y: look.middle.1 - own.middle.1,
            scale_x: look.size.0 / own.size.0,
            scale_y: look.size.1 / own.size.1,
            rotation: nearest(look.rotation - own.rotation, from.rotation - own.rotation),
            ..State::default()
        };
        let (mut a, mut b) = (state(from), state(to));
        let changing = [Prop::X, Prop::Y, Prop::ScaleX, Prop::ScaleY, Prop::Rotation];
        let tweens = changing.into_iter().map(|prop| self.tween(prop, *a.of(prop), *b.of(prop))).collect();
        Node { origin: own.middle, base: a, tweens, ..group(nodes, own.area) }
    }
}

/// The line around what comes first in a cutout.
fn line(transition: &Transition, colors: &BTreeMap<String, String>) -> Effect {
    let mut values = BTreeMap::from([("width".to_string(), Amount::Number(OUTLINE))]);
    let given = [("outline", "width"), ("outline_color", "color")];
    values.extend(given.into_iter().filter_map(|(own, name)| Some((name.to_string(), transition.values.get(own)?.clone()))));
    let mut line = Effect { kind: "outline".into(), values, changes: Vec::new() };
    name_colors(&mut line, crate::effects::named("outline").map_or(&[], |spec| spec.params), colors);
    line
}

/// The same angle, turned at most half a circle from the other one.
fn nearest(angle: f32, other: f32) -> f32 {
    angle - ((angle - other) / 360.0).round() * 360.0
}

fn way(direction: Direction, area: Rect) -> (f32, f32) {
    match direction {
        Direction::Left => (-area.w, 0.0),
        Direction::Right => (area.w, 0.0),
        Direction::Up => (0.0, -area.h),
        Direction::Down => (0.0, area.h),
    }
}

fn group(children: Vec<Node>, area: Rect) -> Node {
    Node::new(Shape::Group { children }, [area.x, area.y, area.w, area.h])
}

/// Where an element is seen at rest.
struct Look {
    area: Rect,
    middle: (f32, f32),
    size: (f32, f32),
    rotation: f32,
}

impl Look {
    fn of(placed: &Placed) -> Look {
        let own = &placed.element;
        let r = placed.rect;
        // Letters keep their shape: a text counts as a square as high as its line, standing where the text begins.
        let area = match placed.lines.first() {
            Some(line) => {
                let x = match own.align.unwrap_or(Align::Left) {
                    Align::Left => line.x + line.h / 2.0,
                    Align::Center => line.x + line.w / 2.0,
                    Align::Right => line.x + line.w - line.h / 2.0,
                };
                Rect { x: x - line.h / 2.0, y: line.y, w: line.h, h: line.h }
            }
            None => r,
        };
        let (rotation, scale) = (own.rotation.unwrap_or_default(), own.scale.unwrap_or(1.0));
        let origin = own.origin.unwrap_or((r.w / 2.0, r.h / 2.0));
        let m = turned((r.x + origin.0, r.y + origin.1), &State { rotation, scale, ..State::default() });
        let middle = m.map_point((area.x + area.w / 2.0, area.y + area.h / 2.0));
        let side = |side: f32| (side * scale).abs().max(0.01);
        Look { area, middle: (middle.x, middle.y), size: (side(area.w), side(area.h)), rotation }
    }
}

fn is_box(placed: &Placed) -> bool {
    matches!(placed.element.kind, Kind::Rect | Kind::Ellipse | Kind::Image | Kind::Video | Kind::Clip | Kind::Radials)
}

fn is_same(a: &Placed, b: &Placed) -> bool {
    a.id == b.id && a.element.kind == b.element.kind
}

/// Whether nothing but its place, size and angle differs.
fn looks_alike(a: &Placed, b: &Placed) -> bool {
    let plain = |placed: &Placed| {
        let Element { style, color, fill, stroke, radius, shadow, opacity, src, d, layers, effects, blend, mask, .. } = &placed.element;
        let look = format!(
            "{style:?}{color:?}{fill:?}{stroke:?}{radius:?}{shadow:?}{opacity:?}{src:?}{d:?}{layers:?}{effects:?}{blend:?}{mask:?}"
        );
        format!("{look}{:?}", placed.words())
    };
    // Two moments of a video are two pictures.
    !matches!(a.element.kind, Kind::Video | Kind::Clip) && a.children.is_empty() && b.children.is_empty() && plain(a) == plain(b)
}

/// The elements that move on their own: groups without a look of their own are taken apart, and so are boxes that hold others.
pub fn units(placed: &[Placed]) -> Vec<Placed> {
    let mut all = Vec::new();
    for element in placed {
        let own = &element.element;
        let is_plain = own.motion.is_empty()
            && own.from.is_none()
            && own.to.is_none()
            && element.item.is_none()
            && own.opacity.is_none_or(|n| n >= 1.0)
            && own.rotation.unwrap_or_default() == 0.0
            && own.scale.unwrap_or(1.0) == 1.0
            && own.clip.is_none()
            && own.effects.is_empty()
            && own.blend.is_none()
            && own.mask.is_none()
            && own.pin.is_none()
            && (own.shadow.is_none() || own.kind == Kind::Rect);
        match own.kind {
            Kind::Group | Kind::Repeat if is_plain => all.extend(units(&element.children)),
            Kind::Rect if is_plain && !element.children.is_empty() => {
                all.push(Placed { children: Vec::new(), ..element.clone() });
                all.extend(units(&element.children));
            }
            _ => all.push(element.clone()),
        }
    }
    all
}

/// Ids of the elements that a morph takes from one scene to the next. What lies on a surface of a video belongs to that.
pub fn carried(before: &[Placed], after: &[Placed]) -> Vec<String> {
    let units = |placed: &[Placed]| units(placed).into_iter().filter(|unit| unit.element.pin.is_none()).collect::<Vec<_>>();
    let before = units(before);
    units(after).into_iter().filter(|new| before.iter().any(|old| is_same(old, new))).map(|new| new.id).collect()
}

/// Takes the entrance away: the first moves of each property, if they start elsewhere and soon end at rest.
pub fn without_entrance(rest: State, state: &mut State, tweens: &mut Vec<Tween>, start: f64) {
    for prop in properties(tweens) {
        let calm = *{ rest }.of(prop);
        let own: Vec<usize> = (0..tweens.len()).filter(|i| tweens[*i].prop == prop).collect();
        let arrives = own.iter().position(|i| tweens[*i].to == calm && tweens[*i].at <= start + EDGE);
        if let (Some(last), true) = (arrives, *state.of(prop) != calm) {
            *state.of(prop) = calm;
            let gone = &own[..=last];
            let mut i = 0;
            tweens.retain(|_| (!gone.contains(&i), i += 1).0);
        }
    }
}

/// Takes the exit away: the last moves of each property, if they leave its rest shortly before the end.
pub fn without_exit(rest: State, tweens: &mut Vec<Tween>, end: f64) {
    for prop in properties(tweens) {
        let calm = *{ rest }.of(prop);
        let own: Vec<usize> = (0..tweens.len()).filter(|i| tweens[*i].prop == prop).collect();
        let leaves = own.iter().rposition(|i| tweens[*i].from == calm && tweens[*i].at >= end - EDGE);
        if let (Some(first), Some(last)) = (leaves, own.last()) {
            if tweens[*last].to != calm {
                let gone = &own[first..];
                let mut i = 0;
                tweens.retain(|_| (!gone.contains(&i), i += 1).0);
            }
        }
    }
}

fn properties(tweens: &[Tween]) -> Vec<Prop> {
    let mut all: Vec<Prop> = tweens.iter().map(|tween| tween.prop).collect();
    all.sort();
    all.dedup();
    all
}

/// Moves everything in time, as for a scene that goes on in the next one.
pub fn shift(nodes: &mut [Node], seconds: f64) {
    let move_loop = |again: &mut Option<Again>| again.iter_mut().for_each(|again| again.at += seconds);
    for node in nodes {
        for tween in &mut node.tweens {
            tween.at += seconds;
            move_loop(&mut tween.again);
        }
        for turn in &mut node.turns {
            turn.at += seconds;
            move_loop(&mut turn.again);
        }
        let of_mask = node.stencil.iter_mut().map(|stencil| &mut stencil.how);
        for change in node.effects.iter_mut().chain(of_mask).flat_map(|effect| &mut effect.changes) {
            change.at += seconds;
            move_loop(&mut change.again);
        }
        if let Some(mask) = &mut node.mask {
            shift(std::slice::from_mut(&mut mask.node), seconds);
        }
        node.pins.iter_mut().for_each(|pin| shift(std::slice::from_mut(&mut pin.node), seconds));
        match &mut node.shape {
            Shape::Group { children } => shift(children, seconds),
            Shape::Passage { before, after, .. } => [before, after].into_iter().for_each(|side| shift(side, seconds)),
            Shape::Video(reel) => reel.at += seconds,
            _ => {}
        }
    }
}
