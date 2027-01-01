use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops::Range;
use std::path::Path;
use std::sync::LazyLock;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use skia_safe::Path as SkPath;

use crate::color;
pub use crate::ease::Ease;
use crate::effects::{self, Given, Param, Takes};
use crate::project::media::content_hash;
use crate::stencil;
use crate::video::Matrix;

#[derive(Deserialize, Serialize, Clone)]
pub struct Film {
    pub width: usize,
    pub height: usize,
    pub fps: f64,
    pub fonts: BTreeMap<String, Font>,
    pub scenes: Vec<Scene>,
    pub audio: Vec<AudioClip>,
}

/// A font file, or a variable font at one weight.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(untagged)]
pub enum Font {
    File(String),
    Weight { src: String, wght: f32 },
}

impl Font {
    pub fn src(&self) -> &str {
        match self {
            Font::File(src) | Font::Weight { src, .. } => src,
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub struct AudioClip {
    pub src: String,
    pub at: f64,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Scene {
    pub id: String,
    pub first: usize,
    pub frames: usize,
    /// Scene time of the first frame: scenes start between frames.
    pub phase: f64,
    /// Layers below the video, bottom first.
    pub under: Vec<Node>,
    #[serde(default)]
    pub video: Option<VideoLayer>,
    /// Layers above the video.
    pub over: Vec<Node>,
}

/// How the frames of a file are made while it is read, if it does not have the size, the rate or the colours of the film: the same ones
/// as in a converted copy of it. It is written into keys, but never taken from a film in a file: it says what ffmpeg does.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Raw {
    /// Names the content of the file.
    pub hash: String,
    /// The second of the file at which frame 0 is.
    pub from: f64,
    /// Options of ffmpeg for the file, and its filters to limited-range BT.709 4:2:0.
    pub input: Vec<String>,
    pub filters: String,
}

/// Opaque, unscaled and at an even position, so its YUV pixels are copied without a colour conversion.
#[derive(Clone, Deserialize, Serialize)]
pub struct VideoLayer {
    pub src: String,
    pub first: usize,
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    #[serde(default)]
    pub matrix: Matrix,
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub raw: Option<Box<Raw>>,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Shadow {
    pub dy: f32,
    pub blur: f32,
    pub color: String,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Radial {
    pub cx: f32,
    pub cy: f32,
    pub rx: f32,
    pub ry: f32,
    pub stops: Vec<(f32, String)>,
}

/// A colour, or a gradient across the node's box.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(untagged)]
pub enum Fill {
    Solid(String),
    Linear { linear: Linear },
}

/// Angle and stops as in CSS `linear-gradient`: 180 runs from top to bottom.
#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Linear {
    pub angle: f32,
    pub stops: Vec<(f32, String)>,
}

/// A border inside the box edge, as in CSS.
#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Stroke {
    pub width: f32,
    pub color: String,
}

/// How the stroke of a path looks.
#[derive(Deserialize, Serialize, Clone, Copy, Debug, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Line {
    /// Pixels drawn and pixels left out, by turns.
    pub dash: Option<(f32, f32)>,
    pub start: Tip,
    pub end: Tip,
}

#[derive(Deserialize, Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Tip {
    #[default]
    None,
    Arrow,
    Dot,
    Bar,
}

#[derive(Deserialize, Serialize, Clone)]
pub struct Span {
    pub text: String,
    pub color: Fill,
}

/// Letters of a line that are painted where they stand in it, with its kerning and its gradient.
#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq)]
pub struct Slice {
    /// The first character that shows, and the one after the last.
    pub from: usize,
    pub to: usize,
    /// Left edge and width of the whole line.
    pub x: f32,
    pub w: f32,
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Shape {
    Group {
        children: Vec<Node>,
    },
    Rect {
        fill: Fill,
        #[serde(default)]
        radius: f32,
        #[serde(default)]
        stroke: Option<Stroke>,
        #[serde(default)]
        shadow: Option<Shadow>,
    },
    Radials {
        fill: String,
        layers: Vec<Radial>,
    },
    Ellipse {
        fill: Fill,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stroke: Option<Stroke>,
    },
    Path {
        d: String,
        fill: Fill,
        /// The size in which `d` is written, if it is not that of the box.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        view: Option<(f32, f32)>,
        /// Along the path, half on each side.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stroke: Option<Stroke>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<Line>,
    },
    /// Blurs what lies below it.
    Cover {
        amount: f32,
        #[serde(default)]
        radius: f32,
    },
    Text {
        font: String,
        size: f32,
        #[serde(default)]
        ls: f32,
        spans: Vec<Span>,
        /// Around the letters and below them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outline: Option<Stroke>,
        /// Only some letters of a line. The box of the node is theirs then.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part: Option<Slice>,
    },
    Image {
        src: String,
        /// Around what is not see-through.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outline: Option<Stroke>,
    },
    Svg {
        src: String,
    },
    Video(Reel),
    /// Two pictures that a shader mixes, by `drawn` as the share of the way.
    Passage {
        /// A name in `passage::PASSAGES`, with its values.
        how: Effect,
        before: Vec<Node>,
        after: Vec<Node>,
    },
}

/// A moving picture that is drawn like any other shape, so it can be turned, faded and covered. Its file runs at the film's
/// rate. The scene's own `video` is faster, but only stands still.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
pub struct Reel {
    pub src: String,
    /// Seconds of the scene from which it shows, and for how long.
    pub at: f64,
    pub seconds: f64,
    /// Width and height of the file.
    pub size: (usize, usize),
    /// Frame of the file that shows first.
    #[serde(default)]
    pub first: usize,
    /// The part of the picture that fills the box: x, y, width and height in the file's pixels. All of it without this.
    #[serde(default)]
    pub crop: Option<(f32, f32, f32, f32)>,
    #[serde(default = "bt709")]
    pub matrix: Matrix,
    /// How many frames of the file play; the last of them stays for the rest of the time. All that are asked for without this.
    #[serde(default)]
    pub plays: Option<usize>,
    /// The part of the picture that fills the box in every frame, from the first one that shows on; the last one stays. It takes the
    /// place of `crop`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub views: Vec<View>,
    /// How the colours of an HDR clip are changed. Others have that done by ffmpeg.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<crate::hdr::Look>,
    /// Of one that was cut out of an HDR clip: the whole clip, which still has the light.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<Box<Reel>>,
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub raw: Option<Box<Raw>>,
}

/// A part of a picture that can be turned. What lies outside of the picture is mirrored at its edge.
#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Its middle and its size in pixels of the file.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Degrees, clockwise.
    pub turn: f32,
}

fn bt709() -> Matrix {
    Matrix::Bt709
}

impl Reel {
    /// The part that shows at a time of the scene. `fps` is the film's.
    pub fn view(&self, t: f64, fps: f64) -> Option<View> {
        self.views.get(self.nth(t, fps).min(self.views.len().saturating_sub(1))).copied()
    }

    /// How many frames have shown before this time of the scene.
    pub fn nth(&self, t: f64, fps: f64) -> usize {
        ((t - self.at) * fps).round().max(0.0) as usize
    }

    pub fn shows(&self, t: f64) -> bool {
        t >= self.at - 1e-6 && t < self.at + self.seconds - 1e-6
    }

    pub fn frame(&self, t: f64, fps: f64) -> usize {
        let n = self.nth(t, fps);
        self.first + self.plays.map_or(n, |plays| n.min(plays.saturating_sub(1)))
    }

    pub fn frames(&self, fps: f64) -> usize {
        let frames = (self.seconds * fps).round() as usize;
        self.plays.map_or(frames, |plays| frames.min(plays))
    }
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Tween {
    pub prop: Prop,
    pub from: f32,
    pub to: f32,
    pub at: f64,
    pub dur: f64,
    pub ease: Ease,
    /// Values on the way, at equal distances along a bent path, both ends included. Without them the way is straight.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub through: Vec<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub again: Option<Again>,
}

impl Tween {
    /// The value at a time from the start on.
    pub fn value(&self, t: f64) -> f32 {
        let p = ((t - self.at) / self.dur).min(1.0) as f32;
        if p >= 1.0 {
            return self.to;
        }
        let share = self.ease.apply(p);
        if self.through.len() < 2 {
            return self.from + (self.to - self.from) * share;
        }
        // An ease that overshoots goes on in the direction of the first or last piece.
        let along = share * (self.through.len() - 1) as f32;
        let i = (along.max(0.0) as usize).min(self.through.len() - 2);
        self.through[i] + (self.through[i + 1] - self.through[i]) * (along - i as f32)
    }
}

/// A number, or a word such as a colour.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Amount {
    Number(f32),
    Switch(bool),
    Word(String),
}

/// An entry of motion that plays more than once.
#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq)]
pub struct Again {
    /// When the first play starts, and how long each lasts.
    pub at: f64,
    pub length: f64,
    /// Seconds between two plays, in which the last picture stays.
    pub pause: f64,
    /// How many times more; `u32::MAX` goes on for good.
    pub times: u32,
    /// Every second play runs backwards.
    pub yoyo: bool,
}

impl Again {
    /// The time within the first play that shows the same.
    pub fn first(&self, t: f64) -> f64 {
        let span = self.length + self.pause;
        if t < self.at || span <= 0.0 {
            return t;
        }
        // A little early, because a frame that begins a play may differ from its time by a rounding error.
        let n = ((t - self.at) / span + 1e-9).floor().min(f64::from(self.times));
        let within = (t - self.at - n * span).clamp(0.0, self.length);
        self.at + if self.yoyo && n % 2.0 == 1.0 { self.length - within } else { within }
    }
}

/// The time that counts for something that may play more than once.
fn played(again: Option<Again>, t: f64) -> f64 {
    again.map_or(t, |again| again.first(t))
}

/// From one value of an effect to the next.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
pub struct Change {
    pub name: String,
    pub from: Amount,
    pub to: Amount,
    pub at: f64,
    pub dur: f64,
    pub ease: Ease,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub again: Option<Again>,
}

/// An effect with its values, or how a passage runs.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
pub struct Effect {
    pub kind: String,
    /// Those that are not as usual.
    #[serde(default)]
    pub values: BTreeMap<String, Amount>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<Change>,
}

fn share(at: f64, dur: f64, ease: Ease, t: f64) -> f32 {
    let p = ((t - at) / dur).min(1.0) as f32;
    if p >= 1.0 {
        1.0
    } else {
        ease.apply(p)
    }
}

/// The colour at a share of the way between two, which have been checked before.
pub fn mixed(from: &str, to: &str, share: f32) -> String {
    let (Ok(a), Ok(b)) = (color::parse(from), color::parse(to)) else { return to.into() };
    let part = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * share).round().clamp(0.0, 255.0) as u8;
    format!("#{:02x}{:02x}{:02x}{:02x}", part(a.r(), b.r()), part(a.g(), b.g()), part(a.b(), b.b()), part(a.a(), b.a()))
}

impl Effect {
    /// What it takes as an effect. A transition may have the same name, and takes what its own table says.
    pub fn params(&self) -> &'static [Param] {
        effects::named(&self.kind).map_or(&[], |spec| spec.params)
    }

    pub fn given(&self, t: f64) -> Given {
        self.values_at(self.params(), t)
    }

    /// Whether the film gives this value, or changes it.
    pub fn has(&self, name: &str) -> bool {
        self.values.contains_key(name) || self.changes.iter().any(|change| change.name == name)
    }

    /// The values at a moment, with the usual ones for the rest.
    pub fn values_at(&self, params: &'static [Param], t: f64) -> Given {
        let mut now = self.values.clone();
        for change in &self.changes {
            let t = played(change.again, t);
            if t < change.at {
                continue;
            }
            let share = share(change.at, change.dur, change.ease, t);
            let value = match (&change.from, &change.to) {
                (Amount::Number(a), Amount::Number(b)) => Amount::Number(a + (b - a) * share),
                (Amount::Word(a), Amount::Word(b)) if share < 1.0 => Amount::Word(mixed(a, b, share)),
                (_, to) => to.clone(),
            };
            now.insert(change.name.clone(), value);
        }
        let number = |name: &str| now.get(name).and_then(|value| if let Amount::Number(n) = value { Some(*n) } else { None });
        let word = |name: &str| now.get(name).and_then(|value| if let Amount::Word(word) = value { Some(word.as_str()) } else { None });
        let switch = |name: &str| now.get(name).and_then(|value| if let Amount::Switch(is_on) = value { Some(*is_on) } else { None });
        Given::new(params, number, word, switch)
    }

    pub fn is_static(&self) -> bool {
        self.changes.is_empty() && !effects::named(&self.kind).is_some_and(|spec| (spec.moves)(&self.given(0.0)))
    }

    /// Whether the picture differs between two moments although what it is made from does not.
    pub fn differs(&self, before: f64, now: f64) -> bool {
        !self.is_static()
            && (self.given(before) != self.given(now) || effects::named(&self.kind).is_some_and(|spec| (spec.moves)(&self.given(now))))
    }

    /// How far it paints outside of its layer, in pixels of the film.
    pub fn reach(&self, t: f64, size: [f32; 2]) -> f32 {
        effects::named(&self.kind).map_or(0.0, |spec| (spec.reach)(&self.given(t), size).max(0.0))
    }

    /// The values with a wrong name or type, or outside of their limits, each with what is wrong with it.
    pub fn faults(&self, params: &[Param]) -> Vec<(String, String)> {
        let all = self
            .values
            .iter()
            .map(|(name, value)| (name, value))
            .chain(self.changes.iter().flat_map(|c| [(&c.name, &c.from), (&c.name, &c.to)]));
        let mut found = Vec::new();
        for (name, value) in all {
            let Some(param) = params.iter().find(|param| param.name == name) else {
                let known: Vec<&str> = params.iter().map(|param| param.name).collect();
                found.push((name.clone(), format!("\"{}\" has no value `{name}`; it has: {}", self.kind, known.join(", "))));
                continue;
            };
            let wanted = match (param.takes, value) {
                (Takes::Number { least, most, .. }, Amount::Number(n)) if n.is_finite() && *n >= least && *n <= most => continue,
                (Takes::Color(_), Amount::Word(word)) if color::parse(word).is_ok() => continue,
                (Takes::Choice(words), Amount::Word(word)) if words.contains(&word.as_str()) => continue,
                (Takes::Switch(_), Amount::Switch(_)) => continue,
                (Takes::Number { least, most, .. }, _) => format!("a number from {least} to {most}"),
                (Takes::Color(_), _) => "a colour".into(),
                (Takes::Choice(words), _) => format!("one of {}", words.join(", ")),
                (Takes::Switch(_), _) => "true or false".into(),
            };
            let value = serde_json::to_string(value).unwrap_or_default();
            found.push((name.clone(), format!("`{name}` of \"{}\" is {value}, but has to be {wanted}", self.kind)));
        }
        found
    }
}

/// What of a shape changes that is no number of its state.
#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    Fill,
    /// Of a text.
    Color,
    Stroke,
    D,
}

/// A colour that turns into another one, or a path.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
pub struct Turn {
    pub part: Part,
    pub from: String,
    pub to: String,
    pub at: f64,
    pub dur: f64,
    pub ease: Ease,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub again: Option<Again>,
}

impl Turn {
    /// Whether something happens between two moments.
    pub fn differs(&self, before: f64, now: f64) -> bool {
        self.again.is_some() || now >= self.at && before < self.at + self.dur
    }

    fn value(&self, t: f64) -> String {
        let share = share(self.at, self.dur, self.ease, t);
        match self.part {
            _ if share == 1.0 => self.to.clone(),
            Part::D => {
                let between =
                    SkPath::from_svg(&self.from).zip(SkPath::from_svg(&self.to)).and_then(|(from, to)| to.interpolate(&from, share));
                between.map_or_else(|| self.to.clone(), |path| path.to_svg())
            }
            _ => mixed(&self.from, &self.to, share),
        }
    }
}

/// How the colours of a layer mix with those below it, as in CSS.
#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Blend {
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
    Add,
}

impl Blend {
    pub const ALL: [Blend; 16] = [
        Blend::Multiply,
        Blend::Screen,
        Blend::Overlay,
        Blend::Darken,
        Blend::Lighten,
        Blend::ColorDodge,
        Blend::ColorBurn,
        Blend::HardLight,
        Blend::SoftLight,
        Blend::Difference,
        Blend::Exclusion,
        Blend::Hue,
        Blend::Saturation,
        Blend::Color,
        Blend::Luminosity,
        Blend::Add,
    ];
}

/// Something that lies on a flat surface in a video and goes along with it in perspective, or that hangs in its room.
#[derive(Deserialize, Serialize, Clone)]
pub struct Pin {
    pub node: Node,
    /// The box of the film (x, y, width and height) that covers the surface. `node` lies in it.
    pub area: [f32; 4],
    /// Where the corners of the surface are in every frame from the first one that the video shows on, in shares of its picture:
    /// top left, top right, bottom right, bottom left. The last one stays, and without corners nothing shows.
    #[serde(default)]
    pub spots: Vec<Option<[[f32; 2]; 4]>>,
    /// Stands in for `area` and `spots` until the video is prepared.
    #[serde(default, skip_serializing)]
    pub mark: Option<Mark>,
}

/// Where a surface was marked, and how something lies on it.
#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Mark {
    /// Without them it hangs in the room where it stands itself, and goes along with the background.
    #[serde(default)]
    pub corners: Option<[[f64; 2]; 4]>,
    /// The part of the background to go by, in shares of the picture: x, y, width and height.
    #[serde(default)]
    pub by: Option<[f64; 4]>,
    /// Second of the file.
    pub at: f64,
    /// Whether what lies there is stretched until it covers the surface, or keeps its proportions.
    pub is_stretched: bool,
    /// How much of the surface it covers in the direction in which it reaches farther.
    pub size: f64,
    /// The element, and where it is written.
    pub element: String,
    pub path: String,
}

/// Of the content of a node only what lies in this shape is seen. `stencil` has the table of the shapes.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
pub struct Stencil {
    /// The name of the shape with its values.
    #[serde(flatten)]
    pub how: Effect,
    /// The shape itself, for a `path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub d: Option<String>,
    /// The size in which `d` is written: it is stretched to the shape's box. Without it the path fills that itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<(f32, f32)>,
}

impl Stencil {
    pub fn differs(&self, before: f64, now: f64) -> bool {
        !self.how.changes.is_empty() && self.how.values_at(stencil::PARAMS, before) != self.how.values_at(stencil::PARAMS, now)
    }
}

/// The content of a node is seen only where this node is.
#[derive(Deserialize, Serialize, Clone)]
pub struct Mask {
    pub node: Node,
    #[serde(default)]
    pub by: MaskBy,
    #[serde(default)]
    pub invert: bool,
}

#[derive(Deserialize, Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MaskBy {
    #[default]
    Alpha,
    Light,
}

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Debug, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum Prop {
    Opacity,
    X,
    Y,
    Scale,
    ScaleX,
    ScaleY,
    Rotation,
    Blur,
    ClipRight,
    ClipBottom,
    /// The share of a line that is drawn already, from 0 to 1.
    Drawn,
    /// Width, height and corner radius of the shape itself, in pixels.
    W,
    H,
    Radius,
}

impl Prop {
    /// Whether it changes the shape and not the place of all that an element shows.
    pub fn is_of_shape(self) -> bool {
        matches!(self, Prop::Drawn | Prop::W | Prop::H | Prop::Radius)
    }
}

#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct State {
    pub opacity: f32,
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotation: f32,
    pub blur: f32,
    pub clip_right: f32,
    pub clip_bottom: f32,
    #[serde(skip_serializing_if = "is_one")]
    pub drawn: f32,
    /// As the shape has it, unless these are set.
    #[serde(skip_serializing_if = "is_unset")]
    pub w: f32,
    #[serde(skip_serializing_if = "is_unset")]
    pub h: f32,
    #[serde(skip_serializing_if = "is_unset")]
    pub radius: f32,
}

/// Stands for a size that a state leaves as it is. Not a number would not be equal to itself.
const UNSET: f32 = f32::MIN;

fn is_unset(n: &f32) -> bool {
    *n == UNSET
}

fn is_one(n: &f32) -> bool {
    *n == 1.0
}

impl Default for State {
    fn default() -> Self {
        State {
            opacity: 1.0,
            x: 0.0,
            y: 0.0,
            scale: 1.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation: 0.0,
            blur: 0.0,
            clip_right: 0.0,
            clip_bottom: 0.0,
            drawn: 1.0,
            w: UNSET,
            h: UNSET,
            radius: UNSET,
        }
    }
}

impl State {
    pub fn of(&mut self, prop: Prop) -> &mut f32 {
        match prop {
            Prop::Opacity => &mut self.opacity,
            Prop::X => &mut self.x,
            Prop::Y => &mut self.y,
            Prop::Scale => &mut self.scale,
            Prop::ScaleX => &mut self.scale_x,
            Prop::ScaleY => &mut self.scale_y,
            Prop::Rotation => &mut self.rotation,
            Prop::Blur => &mut self.blur,
            Prop::ClipRight => &mut self.clip_right,
            Prop::ClipBottom => &mut self.clip_bottom,
            Prop::Drawn => &mut self.drawn,
            Prop::W => &mut self.w,
            Prop::H => &mut self.h,
            Prop::Radius => &mut self.radius,
        }
    }

    /// Width, height and radius, those that are set.
    pub fn sizes(&self) -> [Option<f32>; 3] {
        [self.w, self.h, self.radius].map(|n| Some(n.max(0.0)).filter(|_| !is_unset(&n)))
    }
}

#[derive(Deserialize, Serialize, Clone)]
pub struct Node {
    #[serde(flatten)]
    pub shape: Shape,
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
    #[serde(default)]
    pub w: f32,
    #[serde(default)]
    pub h: f32,
    /// Transform origin in the parent's coordinates.
    #[serde(default)]
    pub origin: (f32, f32),
    /// Clip the content to x, y, w, h with this corner radius.
    #[serde(default)]
    pub clip: Option<f32>,
    #[serde(default)]
    pub drop: Option<Shadow>,
    #[serde(default)]
    pub base: State,
    #[serde(default)]
    pub tweens: Vec<Tween>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub turns: Vec<Turn>,
    /// Run in this order on the picture of the node, before its place, angle, size and opacity.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<Effect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend: Option<Blend>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<Box<Mask>>,
    /// Comes before the effects, as `mask`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stencil: Option<Box<Stencil>>,
    /// Seconds for which a frame is exposed: what moves in that time is blurred along its way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shutter: Option<f64>,
    /// What lies on surfaces in the picture of a video, the lowest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pins: Vec<Pin>,
}

impl Node {
    pub fn new(shape: Shape, [x, y, w, h]: [f32; 4]) -> Node {
        Node {
            shape,
            x,
            y,
            w,
            h,
            origin: (0.0, 0.0),
            clip: None,
            drop: None,
            base: State::default(),
            tweens: Vec::new(),
            turns: Vec::new(),
            effects: Vec::new(),
            blend: None,
            mask: None,
            stencil: None,
            shutter: None,
            pins: Vec::new(),
        }
    }

    /// Whether the node is certainly invisible for all of this time of the scene.
    fn is_hidden(&self, from: f64, to: f64) -> bool {
        let is_over = |reel: &Reel| reel.at + reel.seconds < from || reel.at > to;
        if matches!(&self.shape, Shape::Video(reel) if self.effects.is_empty() && is_over(reel)) {
            return true;
        }
        let mut opacity = self.base.opacity;
        for tween in self.tweens.iter().filter(|tween| tween.prop == Prop::Opacity && tween.at <= to) {
            if tween.again.is_some() || tween.at + tween.dur >= from {
                return false;
            }
            opacity = tween.to;
        }
        opacity <= 0.0
    }

    /// The nodes in here, whatever they are for.
    pub fn inside(&self) -> impl Iterator<Item = &Node> {
        let [a, b]: [&[Node]; 2] = match &self.shape {
            Shape::Group { children } => [children, &[]],
            Shape::Passage { before, after, .. } => [before, after],
            _ => [&[], &[]],
        };
        a.iter().chain(b).chain(self.mask.as_deref().map(|mask| &mask.node)).chain(self.pins.iter().map(|pin| &pin.node))
    }

    /// The node with everything put in place that changes its shape at this moment. What its state says stays with the state.
    pub fn now(&self, t: f64) -> Cow<'_, Node> {
        let sizes = self.at(t).sizes();
        if self.turns.is_empty() && sizes == [None; 3] {
            return Cow::Borrowed(self);
        }
        let mut now = self.clone();
        let [w, h, round] = sizes;
        (now.w, now.h) = (w.unwrap_or(self.w), h.unwrap_or(self.h));
        if let Some(round) = round {
            match &mut now.shape {
                Shape::Rect { radius, .. } | Shape::Cover { radius, .. } => *radius = round,
                _ => now.clip = Some(round),
            }
        }
        if let Shape::Video(reel) = &mut now.shape {
            reel.crop = Some(covering(reel, (self.w, self.h), (now.w, now.h)));
        }
        for turn in &self.turns {
            let t = played(turn.again, t);
            if t < turn.at {
                continue;
            }
            let value = turn.value(t);
            match (turn.part, &mut now.shape) {
                (Part::Fill, Shape::Rect { fill, .. } | Shape::Ellipse { fill, .. } | Shape::Path { fill, .. }) => {
                    *fill = Fill::Solid(value)
                }
                (Part::Fill, Shape::Radials { fill, .. }) => *fill = value,
                (Part::Color, Shape::Text { spans, .. }) => spans.iter_mut().for_each(|span| span.color = Fill::Solid(value.clone())),
                (Part::Stroke, Shape::Rect { stroke, .. } | Shape::Ellipse { stroke, .. } | Shape::Path { stroke, .. }) => {
                    stroke.iter_mut().for_each(|stroke| stroke.color.clone_from(&value));
                }
                (Part::D, Shape::Path { d, .. }) => *d = value,
                _ => {}
            }
        }
        Cow::Owned(now)
    }

    pub fn at(&self, t: f64) -> State {
        let mut s = self.base;
        for tween in &self.tweens {
            let t = played(tween.again, t);
            if t >= tween.at {
                *s.of(tween.prop) = tween.value(t);
            }
        }
        s
    }

    pub fn is_static(&self) -> bool {
        self.tweens.is_empty()
            && self.turns.is_empty()
            && !matches!(self.shape, Shape::Video(_))
            && self.effects.iter().all(Effect::is_static)
            && self.stencil.as_ref().is_none_or(|stencil| stencil.how.changes.is_empty())
            && self.inside().all(Node::is_static)
    }

    /// Keeps the moving pictures for which `f` is true, and may change them. It also gets the size of the box.
    pub fn retain_reels(nodes: &mut Vec<Node>, f: &mut dyn FnMut(&mut Reel, (f32, f32)) -> bool) {
        nodes.retain_mut(|node| {
            if let Some(mask) = &mut node.mask {
                let mut inside = vec![mask.node.clone()];
                Node::retain_reels(&mut inside, f);
                mask.node = inside.pop().unwrap_or_else(|| Node::new(Shape::Group { children: Vec::new() }, [0.0; 4]));
            }
            for pin in &mut node.pins {
                let mut inside = vec![std::mem::replace(&mut pin.node, Node::new(Shape::Group { children: Vec::new() }, [0.0; 4]))];
                Node::retain_reels(&mut inside, f);
                pin.node = inside.pop().unwrap_or_else(|| Node::new(Shape::Group { children: Vec::new() }, [0.0; 4]));
            }
            match &mut node.shape {
                Shape::Video(reel) => return f(reel, (node.w, node.h)),
                Shape::Group { children } => Node::retain_reels(children, f),
                Shape::Passage { before, after, .. } => [before, after].into_iter().for_each(|side| Node::retain_reels(side, f)),
                _ => {}
            }
            true
        });
    }

    /// Calls `f` with the nodes of all moving pictures in these.
    pub fn each_video(nodes: &mut [Node], f: &mut dyn FnMut(&mut Node)) {
        for node in nodes {
            if let Shape::Video(_) = node.shape {
                f(node);
            }
            match &mut node.shape {
                Shape::Group { children } => Node::each_video(children, f),
                Shape::Passage { before, after, .. } => [before, after].into_iter().for_each(|side| Node::each_video(side, f)),
                _ => {}
            }
            node.mask.iter_mut().for_each(|mask| Node::each_video(std::slice::from_mut(&mut mask.node), f));
            node.pins.iter_mut().for_each(|pin| Node::each_video(std::slice::from_mut(&mut pin.node), f));
        }
    }

    /// Calls `f` with everything that lies on a video in here.
    pub fn each_pin<'a>(&'a self, f: &mut dyn FnMut(&'a Reel, &'a Pin)) {
        if let Shape::Video(reel) = &self.shape {
            self.pins.iter().for_each(|pin| f(reel, pin));
        }
        self.inside().for_each(|node| node.each_pin(f));
    }

    /// Calls `f` with every moving picture in here.
    pub fn reels<'a>(&'a self, f: &mut dyn FnMut(&'a Reel)) {
        if let Shape::Video(reel) = &self.shape {
            f(reel);
            reel.light.iter().for_each(|light| f(light));
        }
        self.inside().for_each(|node| node.reels(f));
    }

    fn sources<'a>(&'a self, into: &mut Vec<&'a str>) {
        if let Shape::Image { src, .. } | Shape::Svg { src } | Shape::Video(Reel { src, .. }) = &self.shape {
            into.push(src);
        }
        if let Shape::Video(Reel { light: Some(light), .. }) = &self.shape {
            into.push(&light.src);
        }
        self.inside().for_each(|node| node.sources(into));
    }
}

/// The part of a video that covers a box of another shape than the one it was made for.
fn covering(reel: &Reel, (w, h): (f32, f32), (wide, high): (f32, f32)) -> (f32, f32, f32, f32) {
    let (x, y, cw, ch) = reel.crop.unwrap_or((0.0, 0.0, reel.size.0 as f32, reel.size.1 as f32));
    if wide <= 0.0 || high <= 0.0 || w <= 0.0 || h <= 0.0 {
        return (x, y, cw, ch);
    }
    // Pixels of the file for one of the box, across and down, as before the change.
    let (across, down) = (cw / w, ch / h);
    let k = (cw / (wide * across)).min(ch / (high * down));
    let (nw, nh) = (wide * across * k, high * down * k);
    (x + (cw - nw) / 2.0, y + (ch - nh) / 2.0, nw, nh)
}

type Digests = BTreeMap<String, String>;

/// Every file the film reads, each once.
pub fn sources(film: &Film) -> Vec<&str> {
    let mut sources: Vec<&str> = film.fonts.values().map(Font::src).collect();
    sources.extend(film.audio.iter().map(|a| a.src.as_str()));
    for scene in &film.scenes {
        scene.under.iter().chain(&scene.over).for_each(|n| n.sources(&mut sources));
        sources.extend(scene.video.iter().map(|v| v.src.as_str()));
    }
    sources.sort();
    sources.dedup();
    sources
}

/// What tells the contents of the files apart. `known` is the folder that remembers the hashes, so that a large file is read only when it
/// has changed. Without one nothing is kept from one render to the next, and the names are enough.
pub fn asset_digests(film: &Film, base: &Path, known: Option<&Path>) -> Result<Digests> {
    let mut told: BTreeMap<&str, &str> = BTreeMap::new();
    for scene in &film.scenes {
        told.extend(scene.video.iter().filter_map(|v| Some((v.src.as_str(), v.raw.as_ref()?.hash.as_str()))));
        for node in scene.under.iter().chain(&scene.over) {
            node.reels(&mut |reel| told.extend(reel.raw.as_ref().map(|raw| (reel.src.as_str(), raw.hash.as_str()))));
        }
    }
    let digest = |s: &&str| {
        if let Some(hash) = told.get(s) {
            return Ok((s.to_string(), hash.to_string()));
        }
        let path = base.join(s);
        let digest = match known {
            Some(known) => content_hash(known, &path),
            None => std::fs::metadata(&path).map(|_| s.to_string()).map_err(Into::into),
        };
        Ok((s.to_string(), digest.with_context(|| s.to_string())?))
    };
    sources(film).iter().map(digest).collect()
}

fn key(parts: &[&str]) -> String {
    // A rebuilt engine may draw differently, so its own binary is part of the key.
    static OWN: LazyLock<blake3::Hash> = LazyLock::new(|| blake3::hash(&crate::system::own_file().expect("the running program")));
    let mut hasher = blake3::Hasher::new();
    hasher.update(OWN.as_bytes());
    for part in parts {
        hasher.update(&(part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }
    hasher.finalize().to_hex()[..24].to_string()
}

/// Seconds around a stretch of a scene in which an element still counts as seen there. An open shutter adds its own.
const AROUND: f64 = 0.1;

/// Names what these frames of a scene show. What cannot be seen in them is left out, so that in a long scene a change makes only those
/// frames again in which it shows.
pub fn part_key(film: &Film, scene: &Scene, frames: &Range<usize>, digests: &Digests, encoder: &str) -> String {
    let second = |frame: usize| scene.phase + frame as f64 / film.fps;
    let (from, to) = (second(frames.start) - AROUND, second(frames.end) + AROUND);
    let [under, over] = [&scene.under, &scene.over].map(|nodes| seen(nodes, from, to));
    let mut sources: Vec<&str> = film.fonts.values().map(Font::src).collect();
    under.iter().chain(&over).for_each(|n| n.sources(&mut sources));
    sources.extend(scene.video.iter().map(|v| v.src.as_str()));
    let assets: String = sources.iter().map(|s| digests[*s].as_str()).collect();
    // `first` is left out: a scene that only moved in the film keeps its pixels.
    let body = serde_json::to_string(&(&under, &scene.video, &over, scene.phase, scene.frames)).unwrap();
    let fonts = serde_json::to_string(&film.fonts).unwrap();
    let canvas = format!("{}x{}@{}", film.width, film.height, film.fps);
    key(&[&canvas, encoder, &assets, &fonts, &body])
}

/// The nodes without those that stay invisible for all of this time of the scene.
fn seen(nodes: &[Node], from: f64, to: f64) -> Vec<Node> {
    let open = |node: &Node| node.shutter.unwrap_or(0.0) / 2.0;
    let seen = |node: &Node| match &node.shape {
        // Only where nothing looks at the children but the group itself.
        Shape::Group { children } if node.effects.is_empty() && node.mask.is_none() => {
            let children = seen(children, from - open(node), to + open(node));
            Node {
                shape: Shape::Group { children },
                drop: node.drop.clone(),
                tweens: node.tweens.clone(),
                turns: node.turns.clone(),
                stencil: node.stencil.clone(),
                pins: node.pins.clone(),
                effects: Vec::new(),
                mask: None,
                ..*node
            }
        }
        _ => node.clone(),
    };
    nodes.iter().filter(|node| !node.is_hidden(from - open(node), to + open(node))).map(seen).collect()
}

pub fn audio_key(film: &Film, digests: &Digests) -> String {
    let assets: String = film.audio.iter().map(|a| format!("{}@{}", digests[&a.src], a.at)).collect();
    let frames: usize = film.scenes.iter().map(|s| s.frames).sum();
    key(&[&assets, &format!("{frames}@{}", film.fps)])
}
