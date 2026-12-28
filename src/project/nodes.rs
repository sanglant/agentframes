//! Turns the placed elements of a scene into the engine's nodes: those below its clip and those above.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::check::Finding;
use super::format::{Kind, Template};
use super::layout::{Placed, Rect};
use super::motion::{self, Moments};
use crate::draw::{load_image, load_svg};
use crate::model::{Ease, Fill, Node, Prop, Radial, Shadow, Shape, State, Tween};
use crate::validate;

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

/// What is wrong with a picture file, by its path and whether it is an SVG. Shared by the scenes, so each loads once.
pub type Files = BTreeMap<(String, bool), Option<(&'static str, String)>>;

type Item = Option<(f64, f64)>;

pub struct Painter<'a> {
    pub dir: &'a Path,
    pub template: &'a Template,
    pub format: (usize, usize),
    pub moments: &'a Moments<'a>,
    pub files: &'a mut Files,
    pub shown: Option<Shown>,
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
    pub fn new(dir: &'a Path, template: &'a Template, format: (usize, usize), moments: &'a Moments<'a>, files: &'a mut Files) -> Self {
        let (parents, known) = (Vec::new(), BTreeSet::new());
        Painter { dir, template, format, moments, files, shown: None, found: Vec::new(), parents, known }
    }

    pub fn paint(&mut self, placed: &'a [Placed]) -> Sides {
        self.all(placed, None)
    }

    fn all(&mut self, placed: &'a [Placed], item: Item) -> Sides {
        let mut sides = Sides::default();
        for element in placed {
            let [under, over] = self.element(element, item);
            sides[0].extend(under);
            sides[1].extend(over);
        }
        sides
    }

    /// The side on which the next element goes.
    fn side(&self) -> usize {
        usize::from(self.shown.is_some())
    }

    fn element(&mut self, placed: &'a Placed, item: Item) -> Sides {
        let item = placed.item.or(item);
        let own = &placed.element;
        if own.kind == Kind::Clip {
            self.clip(placed, item);
            return Sides::default();
        }
        let (state, tweens) = self.motion(placed, item);
        let mut look = Look { state, tweens, shadow: own.shadow.clone(), is_cut: false };
        look.is_cut = (state.clip_right, state.clip_bottom) != (0.0, 0.0) || look.tweens.iter().any(|t| is_cut(t.prop));
        // The engine draws the shadow of a box itself, but it would cut that too.
        let of_box = if own.kind == Kind::Rect && !look.is_cut { look.shadow.take() } else { None };

        let first = self.side();
        let mut content = Sides::default();
        content[first] = self.body(placed, of_box);
        self.parents.push(placed);
        let children = self.all(&placed.children, item);
        self.parents.pop();
        for (side, children) in children.into_iter().enumerate().filter(|(_, children)| !children.is_empty()) {
            match own.clip.filter(|_| own.kind == Kind::Rect) {
                Some(radius) => content[side].push(Node { clip: Some(radius), ..group(children, placed.rect) }),
                None => content[side].extend(children),
            }
        }
        if look.shadow.is_some() && first == 0 && content[0].is_empty() {
            if let Some(Shown { element, .. }) = &self.shown {
                let message =
                    format!("the clip in \"{element}\" cannot cast the shadow of this element yet, and nothing else lies below it");
                let fix = "move the shadow to a rectangle below the clip element, as large as it";
                self.note(placed, "unsupported", message, fix);
            }
        }
        let [under, over] = content;
        // The shadow lies below everything the element shows, so also below the clip.
        let above = Look { shadow: look.shadow.clone().filter(|_| first == 1), tweens: look.tweens.clone(), ..look };
        // Here every node of the film passes with all that was put around it. What the elements inside made has passed
        // before, so a fault belongs to this one.
        [self.whole(placed, under, look), self.whole(placed, over, above)]
            .map(|node| node.and_then(|node| self.drawable(placed, node)).into_iter().collect())
    }

    /// The element as one node, or none if it shows nothing.
    fn whole(&self, placed: &Placed, mut content: Vec<Node>, look: Look) -> Option<Node> {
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
        whole.clip = own.clip.filter(|_| own.kind != Kind::Rect && own.kind.uses("clip"));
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
        Some(self.in_its_time(placed, whole))
    }

    /// Shows a caption from its start to its end only, whatever its own motion does.
    fn in_its_time(&self, placed: &Placed, node: Node) -> Node {
        let Some((start, end)) = placed.item else { return node };
        let jump = |from, to, at| Tween { prop: Prop::Opacity, from, to, at: self.moments.on_frame(at), dur: 0.0, ease: Ease::None };
        let base = State { opacity: 0.0, ..State::default() };
        // The box of the node inside: that of a text may be larger than the engine takes, and its lines fine.
        let rect = Rect { x: node.x, y: node.y, w: node.w, h: node.h };
        Node { base, tweens: vec![jump(0.0, 1.0, start), jump(1.0, 0.0, end)], ..group(vec![node], rect) }
    }

    /// What the element shows itself, without its children.
    fn body(&mut self, placed: &Placed, shadow: Option<Shadow>) -> Vec<Node> {
        let Placed { element: own, rect, .. } = placed;
        let clear = || Fill::Solid("#0000".into());
        let shape = match own.kind {
            Kind::Group | Kind::Repeat | Kind::Captions | Kind::Clip => return Vec::new(),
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
            Kind::Path => match (own.d.clone(), own.fill.clone()) {
                (Some(d), Some(fill)) => Shape::Path { d, fill },
                _ => return self.lacks(placed, "a path needs `d` and `fill`", "add the one that is missing"),
            },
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
                    Shape::Image { src }
                }
            }
        };
        self.drawable(placed, node(shape, *rect)).into_iter().collect()
    }

    fn lines(&mut self, placed: &Placed) -> Vec<Node> {
        let Some(style) = placed.element.style.as_ref().and_then(|name| self.template.tokens.text.get(name)) else { return Vec::new() };
        let mut nodes = Vec::new();
        for line in &placed.lines {
            let shape = Shape::Text { font: style.font.clone(), size: style.size, ls: style.spacing, spans: line.spans.clone() };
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

    fn motion(&mut self, placed: &Placed, item: Item) -> (State, Vec<Tween>) {
        let own = &placed.element;
        let state = State {
            opacity: own.opacity.unwrap_or(1.0),
            rotation: own.rotation.unwrap_or_default(),
            scale: own.scale.unwrap_or(1.0),
            ..State::default()
        };
        let cx = motion::Context { presets: &self.template.presets, moments: self.moments, id: &placed.id, own: state, item };
        let (state, tweens, found) = motion::tweens(&own.motion, &cx);
        found.into_iter().for_each(|finding| self.add(placed, finding));
        (state, tweens)
    }

    /// Notes where the scene's clips go, if any go into this element.
    fn clip(&mut self, placed: &Placed, item: Item) {
        let own = &placed.element;
        if !self.moments.scene.clips.iter().any(|clip| clip.slot == own.id) {
            return;
        }
        if let Some(Shown { element, .. }) = &self.shown {
            let message = format!("\"{element}\" shows a clip already, and a scene can have only one clip element with clips");
            return self.note(placed, "unsupported", message, "put the clips into one slot, or move them to another scene");
        }
        if item.is_some() {
            let message = "a clip cannot come and go with a caption yet";
            self.note(placed, "unsupported", message.into(), "move the clip element out of the captions");
        }
        for parent in self.parents.clone() {
            self.check_parent(parent, placed);
        }
        let (mut state, tweens) = self.motion(placed, item);
        let mut faults = Vec::new();
        if own.radius.is_some_and(|radius| radius != 0.0) {
            faults.push("radius");
        }
        if own.shadow.is_some() {
            faults.push("shadow");
        }
        for prop in [Prop::Opacity, Prop::X, Prop::Y, Prop::ScaleX, Prop::Rotation, Prop::Blur, Prop::ClipRight, Prop::ClipBottom] {
            if *state.of(prop) != *State::default().of(prop) || tweens.iter().any(|t| t.prop == prop) {
                faults.push(motion::name(prop));
            }
        }
        if own.origin.is_some() && (state.scale != 1.0 || tweens.iter().any(|t| t.prop == Prop::Scale)) {
            faults.push("origin");
        }
        for name in faults {
            self.note(placed, "unsupported", format!("a clip cannot have `{name}` yet"), &format!("remove `{name}` from the clip element"));
        }

        let Rect { x, y, w, h } = placed.rect;
        if w <= 0.0 || h <= 0.0 {
            return self.note(placed, "invalid-value", "the clip element has no size".into(), "give it `w` and `h`");
        }
        let (wide, high) = self.format;
        if x < 0.0 || y < 0.0 || x + w > wide as f32 || y + h > high as f32 {
            let message = format!("a clip cannot reach outside the film yet: x {x}, y {y}, w {w}, h {h} in {wide}x{high}");
            return self.note(placed, "unsupported", message, "move it inside, or make it smaller");
        }
        let [x, y, w, h] = [x, y, w, h].map(|n| n as usize);
        self.shown = Some(Shown { element: placed.id.clone(), slot: own.id.clone(), x, y, w, h, scale: state.scale, tweens });
    }

    /// The engine copies the pixels of a clip, so nothing around it may change them.
    fn check_parent(&mut self, parent: &Placed, clip: &Placed) {
        let own = &parent.element;
        let radius = own.clip.filter(|_| own.kind.uses("clip"));
        let faults = [
            (!own.motion.is_empty(), "`motion`"),
            (own.opacity.is_some_and(|n| n < 1.0), "`opacity`"),
            (own.rotation.is_some_and(|n| n != 0.0), "`rotation`"),
            (own.scale.is_some_and(|n| n != 1.0), "`scale`"),
            (radius.is_some_and(|n| n > 0.0), "round corners in `clip`"),
        ];
        for (_, name) in faults.into_iter().filter(|(is_there, _)| *is_there) {
            let message = format!("the clip in \"{}\" cannot follow {name} of the elements around it yet", clip.id);
            self.note(parent, "unsupported", message, "remove that here, or move the clip element out of this one");
        }
        let (a, b) = (parent.rect, clip.rect);
        let is_inside = b.x >= a.x && b.y >= a.y && b.x + b.w <= a.x + a.w && b.y + b.h <= a.y + a.h;
        if radius.is_some() && !is_inside {
            let message = format!("the clip in \"{}\" reaches outside this box, which cannot cut it yet", clip.id);
            self.note(parent, "unsupported", message, "make the clip element fit into the box, or remove `clip` here");
        }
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
