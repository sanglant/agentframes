use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::video::Matrix;

#[derive(Deserialize, Serialize)]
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

#[derive(Deserialize, Serialize)]
pub struct AudioClip {
    pub src: String,
    pub at: f64,
}

#[derive(Deserialize, Serialize)]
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

/// Opaque, unscaled and at an even position, so its YUV pixels are copied without a colour conversion.
#[derive(Deserialize, Serialize)]
pub struct VideoLayer {
    pub src: String,
    pub first: usize,
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    #[serde(default)]
    pub matrix: Matrix,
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
}

fn bt709() -> Matrix {
    Matrix::Bt709
}

impl Reel {
    pub fn shows(&self, t: f64) -> bool {
        t >= self.at - 1e-6 && t < self.at + self.seconds - 1e-6
    }

    pub fn frame(&self, t: f64, fps: f64) -> usize {
        let n = ((t - self.at) * fps).round().max(0.0) as usize;
        self.first + self.plays.map_or(n, |plays| n.min(plays.saturating_sub(1)))
    }

    pub fn frames(&self, fps: f64) -> usize {
        let frames = (self.seconds * fps).round() as usize;
        self.plays.map_or(frames, |plays| frames.min(plays))
    }
}

#[derive(Deserialize, Serialize, Clone)]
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
}

/// Written as its GSAP name, such as `power2Out` or `backOut(1.7)`.
#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(try_from = "String", into = "String")]
pub enum Ease {
    None,
    Power1In,
    Power1Out,
    Power1InOut,
    Power2In,
    Power2Out,
    Power2InOut,
    Power3In,
    Power3Out,
    Power3InOut,
    ExpoIn,
    ExpoOut,
    SineIn,
    SineOut,
    SineInOut,
    BackIn(f32),
    BackOut(f32),
    Back2Out,
    /// The curve of CSS `cubic-bezier`, by its two handles.
    Bezier(f32, f32, f32, f32),
}

/// Every ease without a number.
const EASES: [(&str, Ease); 16] = [
    ("none", Ease::None),
    ("power1In", Ease::Power1In),
    ("power1Out", Ease::Power1Out),
    ("power1InOut", Ease::Power1InOut),
    ("power2In", Ease::Power2In),
    ("power2Out", Ease::Power2Out),
    ("power2InOut", Ease::Power2InOut),
    ("power3In", Ease::Power3In),
    ("power3Out", Ease::Power3Out),
    ("power3InOut", Ease::Power3InOut),
    ("expoIn", Ease::ExpoIn),
    ("expoOut", Ease::ExpoOut),
    ("sineIn", Ease::SineIn),
    ("sineOut", Ease::SineOut),
    ("sineInOut", Ease::SineInOut),
    ("back2Out", Ease::Back2Out),
];

impl TryFrom<String> for Ease {
    type Error = String;

    fn try_from(name: String) -> std::result::Result<Self, String> {
        // A huge overshoot would leave the range of numbers that can be drawn.
        let number = |of: &str| {
            let inside = name.strip_prefix(of)?.strip_prefix('(')?.strip_suffix(')')?;
            inside.parse::<f32>().ok().filter(|n| (0.0..=100.0).contains(n))
        };
        let bezier = || {
            let inside = name.strip_prefix("bezier(")?.strip_suffix(')')?;
            let numbers: Vec<f32> = inside.split(',').map(|n| n.trim().parse().ok()).collect::<Option<_>>()?;
            let [a, b, c, d] = numbers[..] else { return None };
            // Time cannot run backwards, the value may overshoot.
            let is_fine = [a, c].iter().all(|x| (0.0..=1.0).contains(x)) && [b, d].iter().all(|y| (-10.0..=10.0).contains(y));
            is_fine.then_some(Ease::Bezier(a, b, c, d))
        };
        let named = EASES.iter().find(|(known, _)| *known == name).map(|(_, ease)| *ease);
        named.or_else(bezier).or_else(|| number("backIn").map(Ease::BackIn)).or_else(|| number("backOut").map(Ease::BackOut)).ok_or_else(|| {
            let known: Vec<&str> = EASES.iter().map(|(known, _)| *known).collect();
            format!("unknown ease \"{name}\"; known: {}, backIn(n), backOut(n) with n from 0 to 100, bezier(x1,y1,x2,y2) with x from 0 to 1 and y from -10 to 10", known.join(", "))
        })
    }
}

impl From<Ease> for String {
    fn from(ease: Ease) -> String {
        match ease {
            Ease::BackIn(n) => format!("backIn({n})"),
            Ease::BackOut(n) => format!("backOut({n})"),
            Ease::Bezier(a, b, c, d) => format!("bezier({a},{b},{c},{d})"),
            _ => {
                let same = |(_, other): &&(&str, Ease)| std::mem::discriminant(other) == std::mem::discriminant(&ease);
                EASES.iter().find(same).expect("every plain ease is listed").0.into()
            }
        }
    }
}

impl Ease {
    /// Same curves as GSAP 3.
    pub fn apply(self, p: f32) -> f32 {
        use std::f32::consts::{FRAC_PI_2, PI};
        let q = 1.0 - p;
        // An in-out curve is the in curve on the first half and its mirror image on the second.
        let in_out = |power: i32| if p < 0.5 { (p * 2.0).powi(power) / 2.0 } else { 1.0 - (q * 2.0).powi(power) / 2.0 };
        let expo = |p: f32| 2f32.powf(10.0 * (p - 1.0)) * p + p.powi(6) * (1.0 - p);
        let back = |p: f32, over: f32| p * p * ((over + 1.0) * p - over);
        match self {
            Ease::None => p,
            Ease::Power1In => p * p,
            Ease::Power1Out => 1.0 - q * q,
            Ease::Power1InOut => in_out(2),
            Ease::Power2In => p.powi(3),
            Ease::Power2Out => 1.0 - q.powi(3),
            Ease::Power2InOut => in_out(3),
            Ease::Power3In => p.powi(4),
            Ease::Power3Out => 1.0 - q.powi(4),
            Ease::Power3InOut => in_out(4),
            Ease::ExpoIn => expo(p),
            Ease::ExpoOut => 1.0 - expo(q),
            Ease::SineIn => 1.0 - (p * FRAC_PI_2).cos(),
            Ease::SineOut => (p * FRAC_PI_2).sin(),
            Ease::SineInOut => (1.0 - (p * PI).cos()) / 2.0,
            Ease::BackIn(over) => back(p, over),
            Ease::BackOut(over) => (p - 1.0) * (p - 1.0) * ((over + 1.0) * (p - 1.0) + over) + 1.0,
            Ease::Back2Out => Ease::BackOut(2.0).apply(p),
            Ease::Bezier(a, b, c, d) => {
                let at = |u: f32, first: f32, second: f32| {
                    let v = 1.0 - u;
                    3.0 * v * v * u * first + 3.0 * v * u * u * second + u * u * u
                };
                // The time only grows along the curve, so halving finds its place.
                let (mut low, mut high) = (0.0f32, 1.0f32);
                for _ in 0..24 {
                    let middle = (low + high) / 2.0;
                    if at(middle, a, c) < p {
                        low = middle;
                    } else {
                        high = middle;
                    }
                }
                at((low + high) / 2.0, b, d)
            }
        }
    }
}

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq)]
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
        }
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
}

impl Node {
    pub fn at(&self, t: f64) -> State {
        let mut s = self.base;
        for tween in self.tweens.iter().filter(|k| t >= k.at) {
            *s.of(tween.prop) = tween.value(t);
        }
        s
    }

    pub fn is_static(&self) -> bool {
        self.tweens.is_empty()
            && match &self.shape {
                Shape::Group { children } => children.iter().all(Node::is_static),
                Shape::Video(_) => false,
                _ => true,
            }
    }

    /// Keeps the moving pictures for which `f` is true, and may change them. It also gets the size of the box.
    pub fn retain_reels(nodes: &mut Vec<Node>, f: &mut dyn FnMut(&mut Reel, (f32, f32)) -> bool) {
        nodes.retain_mut(|node| match &mut node.shape {
            Shape::Video(reel) => f(reel, (node.w, node.h)),
            Shape::Group { children } => {
                Node::retain_reels(children, f);
                true
            }
            _ => true,
        });
    }

    /// Calls `f` with every moving picture in here.
    pub fn reels<'a>(&'a self, f: &mut dyn FnMut(&'a Reel)) {
        match &self.shape {
            Shape::Group { children } => children.iter().for_each(|child| child.reels(f)),
            Shape::Video(reel) => f(reel),
            _ => {}
        }
    }

    fn sources<'a>(&'a self, into: &mut Vec<&'a str>) {
        match &self.shape {
            Shape::Group { children } => children.iter().for_each(|c| c.sources(into)),
            Shape::Image { src, .. } | Shape::Svg { src } | Shape::Video(Reel { src, .. }) => into.push(src),
            _ => {}
        }
    }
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

pub fn asset_digests(film: &Film, base: &Path) -> Result<Digests> {
    let digest = |s: &&str| {
        let bytes = std::fs::read(base.join(s)).with_context(|| s.to_string())?;
        Ok((s.to_string(), blake3::hash(&bytes).to_hex().to_string()))
    };
    sources(film).iter().map(digest).collect()
}

fn key(parts: &[&str]) -> String {
    // A rebuilt engine may draw differently, so its own binary is part of the key. This path leads to the program that runs,
    // also after its file was replaced.
    static OWN: LazyLock<blake3::Hash> = LazyLock::new(|| blake3::hash(&std::fs::read("/proc/self/exe").expect("the running program")));
    let mut hasher = blake3::Hasher::new();
    hasher.update(OWN.as_bytes());
    for part in parts {
        hasher.update(&(part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }
    hasher.finalize().to_hex()[..24].to_string()
}

pub fn scene_key(film: &Film, scene: &Scene, digests: &Digests, encoder: &str) -> String {
    let mut sources: Vec<&str> = film.fonts.values().map(Font::src).collect();
    scene.under.iter().chain(&scene.over).for_each(|n| n.sources(&mut sources));
    sources.extend(scene.video.iter().map(|v| v.src.as_str()));
    let assets: String = sources.iter().map(|s| digests[*s].as_str()).collect();
    // `first` is left out: a scene that only moved in the film keeps its pixels.
    let body = serde_json::to_string(&(&scene.under, &scene.video, &scene.over, scene.phase, scene.frames)).unwrap();
    let fonts = serde_json::to_string(&film.fonts).unwrap();
    let canvas = format!("{}x{}@{}", film.width, film.height, film.fps);
    key(&[&canvas, encoder, &assets, &fonts, &body])
}

pub fn audio_key(film: &Film, digests: &Digests) -> String {
    let assets: String = film.audio.iter().map(|a| format!("{}@{}", digests[&a.src], a.at)).collect();
    let frames: usize = film.scenes.iter().map(|s| s.frames).sum();
    key(&[&assets, &format!("{frames}@{}", film.fps)])
}
