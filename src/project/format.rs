//! The types of `script.json` and `template.json` after every choice between variants is made.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Map, Value};

use super::check::Finding;
use super::read::{self, list, loose, loose_map, loose_option, map, words_of, Loose, Spot};
use super::speech::Program;
use super::variant::{check_only, Names};
use crate::model::{Ease, Fill, Font, Line, Linear, Prop, Radial, Shadow, Stroke};

/// Changes to elements, by element id and property. The values stay JSON; `typed` has checked that each could be read.
pub type Overrides = BTreeMap<String, Map<String, Value>>;

/// Implements `Deserialize` for types written in more than one way.
macro_rules! loose {
    ($($name:ty),*) => {
        $(impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                loose(d)
            }
        })*
    };
}

loose!(Length, Field, Cue, TrackAt, Size, Pad, Items, Anchor, Scalar, Keyframe, Sound, Look);

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Script {
    #[serde(deserialize_with = "fps")]
    pub fps: f64,
    pub languages: Vec<String>,
    #[serde(default)]
    pub cuts: Vec<String>,
    pub formats: Vec<Format>,
    pub outputs: Vec<String>,
    #[serde(default)]
    pub voice: Pads,
    #[serde(default)]
    pub audio: Vec<Track>,
    /// `null` leaves the sum of all sound as it is.
    #[serde(default = "Master::standard")]
    pub master: Option<Master>,
    #[serde(deserialize_with = "list")]
    pub scenes: Vec<Scene>,
    /// What lies above all scenes, bottom first. `from` and `to` count from the start of the film.
    #[serde(default, deserialize_with = "list")]
    pub elements: Vec<Element>,
    /// Moments of the film to cut at or to line things up with. They show nothing.
    #[serde(default)]
    pub markers: Vec<Marker>,
    /// Colours of all clips and videos; pictures and graphics keep theirs.
    #[serde(default)]
    pub look: Option<Look>,
    /// The program that writes down what is said.
    #[serde(default)]
    pub speech: Program,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Marker {
    pub at: f64,
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Format {
    pub name: String,
    pub w: usize,
    pub h: usize,
}

/// Seconds of a scene before and after its voice.
#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(deny_unknown_fields, default)]
pub struct Pads {
    pub lead: f64,
    pub tail: f64,
}

impl Default for Pads {
    fn default() -> Self {
        Pads { lead: 0.5, tail: 0.7 }
    }
}

/// Loudness of the finished sound, in LUFS and dBTP.
#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(deny_unknown_fields, default)]
pub struct Master {
    pub lufs: f64,
    pub peak: f64,
}

impl Default for Master {
    fn default() -> Self {
        Master { lufs: -14.0, peak: -1.0 }
    }
}

impl Master {
    fn standard() -> Option<Master> {
        Some(Master::default())
    }
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub id: String,
    pub src: String,
    pub role: Role,
    #[serde(default)]
    pub at: TrackAt,
    #[serde(default)]
    pub r#in: f64,
    #[serde(default)]
    pub out: Option<f64>,
    /// In dB, as is `under`: how much the music drops while someone speaks.
    #[serde(default)]
    pub volume: f64,
    #[serde(default = "under")]
    pub under: f64,
    #[serde(default = "fade_in")]
    pub fade_in: f64,
    #[serde(default = "fade_out")]
    pub fade_out: f64,
    #[serde(default)]
    pub r#loop: bool,
    /// Whether an effect may go on after the scene in which it starts; without an answer it does, and that is told.
    #[serde(default)]
    pub carry: Option<bool>,
}

fn under() -> f64 {
    -10.0
}

fn fade_in() -> f64 {
    0.08
}

fn fade_out() -> f64 {
    0.8
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Music,
    Effect,
}

/// A number that runs from one value to another.
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Count {
    #[serde(default)]
    pub from: f64,
    pub to: f64,
    /// Seconds of the scene at which it starts, and how long it runs.
    #[serde(default)]
    pub at: f64,
    #[serde(default = "Count::usual")]
    pub time: f64,
    #[serde(default = "Count::ease")]
    pub ease: Ease,
    #[serde(default)]
    pub decimals: usize,
    /// Between thousands, such as a space or a comma.
    #[serde(default)]
    pub separator: String,
    #[serde(default)]
    pub prefix: String,
    #[serde(default)]
    pub suffix: String,
}

impl Count {
    fn usual() -> f64 {
        1.5
    }

    fn ease() -> Ease {
        Ease::Power2Out
    }

    fn text(&self, value: f64) -> String {
        let plain = format!("{:.*}", self.decimals.min(6), value.abs());
        let (whole, part) = plain.split_once('.').unwrap_or((&plain, ""));
        let mut grouped = String::new();
        for (i, digit) in whole.chars().enumerate() {
            if i > 0 && (whole.len() - i) % 3 == 0 {
                grouped += &self.separator;
            }
            grouped.push(digit);
        }
        let is_zero = plain.chars().all(|c| matches!(c, '0' | '.'));
        let sign = if value < 0.0 && !is_zero { "-" } else { "" };
        let point = if part.is_empty() { "" } else { "." };
        format!("{}{sign}{grouped}{point}{part}{}", self.prefix, self.suffix)
    }

    /// Every number it shows, with the seconds from and to which it does.
    pub fn steps(&self) -> Vec<(f64, f64, String)> {
        const RATE: f64 = 30.0;
        const LONGEST: f64 = 3600.0;
        let count = (self.time.clamp(0.0, 60.0) * RATE).ceil() as usize;
        let mut all: Vec<(f64, f64, String)> = vec![(0.0, self.at.max(0.0), self.text(self.from))];
        for i in 1..=count.max(1) {
            let share = f64::from(self.ease.apply(i as f32 / count.max(1) as f32));
            let text = self.text(if i >= count { self.to } else { self.from + (self.to - self.from) * share });
            let at = self.at.max(0.0) + i as f64 / RATE;
            let last = all.last_mut().expect("it starts with one");
            let is_same = last.2 == text;
            last.1 = if is_same { at } else { at - 1.0 / RATE };
            let from = last.1;
            if !is_same {
                all.push((from, at, text));
            }
        }
        all.last_mut().expect("it starts with one").1 = LONGEST;
        all.retain(|(from, to, _)| to > from);
        all
    }
}

/// The own sound of a clip or video: how loud, and what it is to the film.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sound {
    /// In dB, on top of the level that its role gives it.
    pub volume: f64,
    /// Without a role it plays as it was recorded.
    pub role: Option<SoundRole>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SoundRole {
    /// Someone speaks: as loud as a voice, and music goes down.
    Speech,
    /// Water, wind, a market: heard, but below speech.
    Ambience,
    /// Barely there.
    Background,
}

impl<'de> Loose<'de> for Sound {
    const EXPECTS: &'static str = "a volume in dB, \"speech\", \"ambience\", \"background\" or {\"role\": one of them, \"volume\": dB}";

    fn number(n: f64) -> Option<Self> {
        Some(Sound { volume: n, role: None })
    }

    fn text(s: &str) -> Option<Self> {
        let role = serde_json::from_value(json!(s)).ok()?;
        Some(Sound { volume: 0.0, role: Some(role) })
    }

    fn object<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let SoundParts { role, volume } = SoundParts::deserialize(d)?;
        Ok(Sound { volume, role })
    }
}

impl Serialize for Sound {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self.role {
            None => s.serialize_f64(self.volume),
            Some(role) => json!({ "role": role, "volume": self.volume }).serialize(s),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SoundParts {
    #[serde(default)]
    role: Option<SoundRole>,
    #[serde(default)]
    volume: f64,
}

/// How the colours of footage are changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// -1 to 1: flatter or stronger, without cutting off light and dark.
    pub contrast: f64,
    /// 0 is grey, 1 as recorded.
    pub saturation: f64,
    /// -1 to 1.
    pub brightness: f64,
    /// -1 is cold, 1 is warm.
    pub warmth: f64,
}

/// Looks by name; `none` takes the film's look away from one clip.
pub const LOOKS: [(&str, Look); 6] = [
    ("none", Look { contrast: 0.0, saturation: 1.0, brightness: 0.0, warmth: 0.0 }),
    ("subtle", Look { contrast: 0.12, saturation: 1.07, brightness: 0.0, warmth: 0.06 }),
    ("vivid", Look { contrast: 0.28, saturation: 1.2, brightness: 0.0, warmth: 0.08 }),
    ("warm", Look { contrast: 0.08, saturation: 1.05, brightness: 0.02, warmth: 0.35 }),
    ("cool", Look { contrast: 0.08, saturation: 1.0, brightness: 0.0, warmth: -0.3 }),
    ("mono", Look { contrast: 0.18, saturation: 0.0, brightness: 0.0, warmth: 0.0 }),
];

impl Look {
    pub fn is_none(&self) -> bool {
        *self == LOOKS[0].1
    }
}

impl<'de> Loose<'de> for Look {
    const EXPECTS: &'static str =
        "\"none\", \"subtle\", \"vivid\", \"warm\", \"cool\", \"mono\" or {\"contrast\", \"saturation\", \"brightness\", \"warmth\"}";

    fn text(s: &str) -> Option<Self> {
        LOOKS.iter().find(|(name, _)| *name == s).map(|(_, look)| *look)
    }

    fn object<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let LookParts { contrast, saturation, brightness, warmth } = LookParts::deserialize(d)?;
        let is_fine = [contrast, brightness, warmth].iter().all(|n| (-1.0..=1.0).contains(n)) && (0.0..=3.0).contains(&saturation);
        if !is_fine {
            return Err(serde::de::Error::custom("contrast, brightness and warmth go from -1 to 1, saturation from 0 to 3"));
        }
        Ok(Look { contrast, saturation, brightness, warmth })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
struct LookParts {
    contrast: f64,
    saturation: f64,
    brightness: f64,
    warmth: f64,
}

impl Default for LookParts {
    fn default() -> Self {
        LookParts { contrast: 0.0, saturation: 1.0, brightness: 0.0, warmth: 0.0 }
    }
}

/// Where a track starts: film seconds, or an offset from the start of a scene.
#[derive(Clone, Debug)]
pub enum TrackAt {
    Seconds(f64),
    Scene { scene: String, offset: f64 },
}

impl Default for TrackAt {
    fn default() -> Self {
        TrackAt::Seconds(0.0)
    }
}

impl<'de> Loose<'de> for TrackAt {
    const EXPECTS: &'static str = "seconds or {\"scene\": id, \"offset\": seconds}";

    fn number(n: f64) -> Option<Self> {
        Some(TrackAt::Seconds(n))
    }

    fn object<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let SceneAt { scene, offset } = SceneAt::deserialize(d)?;
        Ok(TrackAt::Scene { scene, offset })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SceneAt {
    scene: String,
    #[serde(default)]
    offset: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    pub id: String,
    pub layout: String,
    pub length: Length,
    /// Title of a chapter that begins here, for the list of chapters beside the film.
    #[serde(default)]
    pub chapter: Option<String>,
    /// What happens here, for the people and agents who make the film.
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub fields: BTreeMap<String, Field>,
    #[serde(default, deserialize_with = "list")]
    pub clips: Vec<Clip>,
    #[serde(default)]
    pub voice: Option<Voice>,
    #[serde(default)]
    pub cues: BTreeMap<String, Cue>,
    #[serde(default, deserialize_with = "list")]
    pub elements: Vec<Extra>,
    #[serde(default)]
    pub overrides: Overrides,
    #[serde(default)]
    pub transition: Option<Transition>,
    /// Variant names, or names joined by `+`; the scene is in the outputs that match any of them.
    #[serde(default)]
    pub only: Vec<String>,
}

#[derive(Clone, Copy, Debug)]
pub enum Length {
    Seconds(f64),
    /// As long as the voice with its lead and tail.
    Voice,
}

impl<'de> Loose<'de> for Length {
    const EXPECTS: &'static str = "seconds or \"voice\"";

    fn number(n: f64) -> Option<Self> {
        Some(Length::Seconds(n))
    }

    fn text(s: &str) -> Option<Self> {
        (s == "voice").then_some(Length::Voice)
    }
}

/// What fills a slot of the layout: a text or a path, or the rows of a `repeat`.
#[derive(Clone, Debug)]
pub enum Field {
    Text(String),
    Rows(Vec<BTreeMap<String, String>>),
}

impl<'de> Loose<'de> for Field {
    const EXPECTS: &'static str = "text, a list of rows, or one value per variant name";

    fn text(s: &str) -> Option<Self> {
        Some(Field::Text(s.into()))
    }

    fn list<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Vec::deserialize(d).map(Field::Rows)
    }
}

/// A moment of the scene: seconds, or the `nth` time a phrase is spoken.
#[derive(Clone, Debug)]
pub enum Cue {
    Seconds(f64),
    Phrase { phrase: String, nth: usize },
}

impl<'de> Loose<'de> for Cue {
    const EXPECTS: &'static str = "a spoken phrase, seconds or {\"phrase\": text, \"nth\": number from 1}";

    fn number(n: f64) -> Option<Self> {
        Some(Cue::Seconds(n))
    }

    fn text(s: &str) -> Option<Self> {
        Some(Cue::Phrase { phrase: s.into(), nth: 1 })
    }

    fn object<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let Phrase { phrase, nth } = Phrase::deserialize(d)?;
        Ok(Cue::Phrase { phrase, nth: nth.get() })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Phrase {
    phrase: String,
    #[serde(default = "first")]
    nth: std::num::NonZeroUsize,
}

fn first() -> std::num::NonZeroUsize {
    std::num::NonZeroUsize::MIN
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    pub id: String,
    /// Id of the layout's `clip` element.
    pub slot: String,
    pub src: String,
    #[serde(default)]
    pub r#in: f64,
    #[serde(default)]
    pub out: Option<f64>,
    /// The point that stays visible when the picture is cropped, as shares of its width and height.
    #[serde(default = "centre")]
    pub focus: (f32, f32),
    /// Its own sound; without it the clip is silent.
    #[serde(default)]
    pub sound: Option<Sound>,
    /// Colours of this clip instead of the film's.
    #[serde(default)]
    pub look: Option<Look>,
    /// How it replaces the clip before it in its slot.
    #[serde(default)]
    pub transition: Option<Transition>,
}

fn centre() -> (f32, f32) {
    (0.5, 0.5)
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Voice {
    /// Without a file the voice is only planned: `text` gives it a likely length.
    #[serde(default)]
    pub src: Option<String>,
    #[serde(default)]
    pub timings: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    /// Seconds of the file between which it is used.
    #[serde(default)]
    pub r#in: Option<f64>,
    #[serde(default)]
    pub out: Option<f64>,
    /// The text the audio was made from.
    #[serde(default)]
    pub made_from: Option<String>,
    #[serde(default)]
    pub lead: Option<f64>,
    #[serde(default)]
    pub tail: Option<f64>,
    /// Caption lines corrected by hand.
    #[serde(default)]
    pub captions: Option<Vec<String>>,
}

/// An element only this scene has, directly above the element `after`, or on top.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Extra {
    #[serde(default)]
    pub after: Option<String>,
    pub element: Element,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Transition {
    pub kind: TransitionKind,
    #[serde(default)]
    pub direction: Option<Direction>,
    #[serde(default)]
    pub length: Option<f64>,
    #[serde(default)]
    pub ease: Option<Ease>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TransitionKind {
    Cut,
    Crossfade,
    Slide,
    Wipe,
    /// Elements of the same id move, turn, grow and change their colour from one scene to the next.
    Morph,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Template {
    pub tokens: Tokens,
    #[serde(default)]
    pub presets: BTreeMap<String, Preset>,
    #[serde(deserialize_with = "map")]
    pub layouts: BTreeMap<String, Layout>,
    /// Limits that `check` watches over, for a series that should feel the same.
    #[serde(default)]
    pub rules: Rules,
}

/// Seconds, unless said otherwise. A limit that is not given is not checked.
#[derive(Deserialize, Clone, Copy, Debug, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Rules {
    /// Between two cuts, with and without someone speaking.
    pub min_shot: Option<f64>,
    pub max_shot: Option<f64>,
    pub max_speech_shot: Option<f64>,
    pub effects_per_minute: Option<f64>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Tokens {
    #[serde(default)]
    pub colors: BTreeMap<String, String>,
    #[serde(default, deserialize_with = "loose_map")]
    pub fonts: BTreeMap<String, Font>,
    #[serde(default)]
    pub text: BTreeMap<String, TextStyle>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct TextStyle {
    pub font: String,
    pub size: f32,
    /// Pixels between letters.
    #[serde(default)]
    pub spacing: f32,
    /// Distance between lines, as a multiple of `size`.
    #[serde(default = "line_height")]
    pub line_height: f32,
    #[serde(deserialize_with = "loose")]
    pub color: Fill,
    #[serde(default)]
    pub case: Option<Case>,
    /// A line around the letters, below them.
    #[serde(default)]
    pub outline: Option<Stroke>,
}

fn line_height() -> f32 {
    1.2
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Case {
    Upper,
}

/// Motion used by name. `params` holds the defaults of the names written as `"$name"` in the tracks.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    #[serde(default)]
    pub params: BTreeMap<String, f64>,
    pub tracks: BTreeMap<Prop, Vec<Keyframe>>,
    #[serde(default)]
    pub fit: Option<Fit>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    /// Names of the formats it has been arranged for.
    pub formats: Vec<String>,
    #[serde(deserialize_with = "list")]
    pub elements: Vec<Element>,
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Group,
    Rect,
    Radials,
    Path,
    Text,
    Image,
    Svg,
    Clip,
    Captions,
    Repeat,
    Video,
    Ellipse,
    Cover,
}

impl Kind {
    const ALL: [Kind; 13] = [
        Kind::Group,
        Kind::Rect,
        Kind::Radials,
        Kind::Path,
        Kind::Text,
        Kind::Image,
        Kind::Svg,
        Kind::Clip,
        Kind::Captions,
        Kind::Repeat,
        Kind::Video,
        Kind::Ellipse,
        Kind::Cover,
    ];

    pub fn name(self) -> &'static str {
        words_of::<Kind>()[self as usize]
    }

    /// Whether elements of this kind may have the property.
    pub fn uses(self, property: &str) -> bool {
        let own: &[&str] = match self {
            Kind::Group => &["clip", "children", "row", "column"],
            Kind::Rect => &["clip", "fill", "stroke", "radius", "children", "row", "column"],
            Kind::Radials => &["fill", "layers"],
            Kind::Path => &["d", "view", "fill", "stroke", "line"],
            Kind::Ellipse => &["fill", "stroke"],
            Kind::Cover => &["amount", "radius"],
            Kind::Text => &["field", "content", "count", "style", "color", "align", "valign", "max_lines"],
            Kind::Image => &["clip", "src", "field", "outline"],
            Kind::Svg => &["clip", "src", "field"],
            Kind::Clip => &["radius"],
            Kind::Video => &["src", "field", "in", "focus", "radius", "sound", "look"],
            Kind::Captions => &["style", "color", "align", "valign", "max_lines", "max_chars", "item"],
            Kind::Repeat => &["item", "items", "where", "gap", "column", "states"],
        };
        let shared =
            ["id", "kind", "x", "y", "w", "h", "from", "to", "hidden", "opacity", "rotation", "scale", "origin", "shadow", "motion"];
        shared.contains(&property) || own.contains(&property)
    }
}

/// Every property of every kind; `Kind::uses` tells which belong together.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Element {
    pub id: String,
    pub kind: Kind,
    /// Relative to the parent's box.
    #[serde(default)]
    pub x: Option<f32>,
    #[serde(default)]
    pub y: Option<f32>,
    #[serde(default)]
    pub w: Option<Size>,
    #[serde(default)]
    pub h: Option<Size>,
    /// Seconds from which and until which it shows, counted from the start of what is around it: the scene, the film for its
    /// own elements, or a group with a time of its own. Its motion counts from there too.
    #[serde(default)]
    pub from: Option<f64>,
    #[serde(default)]
    pub to: Option<f64>,
    #[serde(default)]
    pub hidden: Option<bool>,
    #[serde(default)]
    pub opacity: Option<f32>,
    #[serde(default)]
    pub rotation: Option<f32>,
    #[serde(default)]
    pub scale: Option<f32>,
    /// Point that rotation and scale turn around; the centre without it.
    #[serde(default)]
    pub origin: Option<(f32, f32)>,
    /// Cuts the content to the box with this corner radius.
    #[serde(default)]
    pub clip: Option<f32>,
    #[serde(default)]
    pub shadow: Option<Shadow>,
    #[serde(default, deserialize_with = "loose_option")]
    pub fill: Option<Fill>,
    #[serde(default)]
    pub stroke: Option<Stroke>,
    #[serde(default)]
    pub radius: Option<f32>,
    #[serde(default)]
    pub layers: Option<Vec<Radial>>,
    #[serde(default)]
    pub d: Option<String>,
    /// The size in which `d` is written: it is stretched to the box.
    #[serde(default)]
    pub view: Option<(f32, f32)>,
    /// How the stroke of a path looks.
    #[serde(default)]
    pub line: Option<Line>,
    /// How strongly a cover blurs, in pixels.
    #[serde(default)]
    pub amount: Option<f32>,
    /// A number that counts, instead of a text.
    #[serde(default)]
    pub count: Option<Count>,
    #[serde(default)]
    pub src: Option<String>,
    /// Seconds of the video's file at its first frame.
    #[serde(default)]
    pub r#in: Option<f64>,
    /// The point of a video that stays visible when it is cropped, as shares of its width and height.
    #[serde(default)]
    pub focus: Option<(f32, f32)>,
    /// A video's own sound; without it the video is silent.
    #[serde(default)]
    pub sound: Option<Sound>,
    /// Colours of a video instead of the film's.
    #[serde(default)]
    pub look: Option<Look>,
    /// A line around what is seen of a picture, also of a cut-out one.
    #[serde(default)]
    pub outline: Option<Stroke>,
    /// Name of the scene's field with the text or the path.
    #[serde(default)]
    pub field: Option<String>,
    /// Name of a text style.
    #[serde(default)]
    pub style: Option<String>,
    #[serde(default, deserialize_with = "loose_option")]
    pub color: Option<Fill>,
    #[serde(default)]
    pub align: Option<Align>,
    #[serde(default)]
    pub valign: Option<Valign>,
    #[serde(default)]
    pub max_lines: Option<usize>,
    #[serde(default)]
    pub max_chars: Option<usize>,
    #[serde(default)]
    pub content: Option<Vec<Part>>,
    #[serde(default)]
    pub row: Option<Stack>,
    #[serde(default)]
    pub column: Option<Stack>,
    #[serde(default, deserialize_with = "list")]
    pub children: Vec<Element>,
    #[serde(default)]
    pub item: Option<Box<Element>>,
    #[serde(default)]
    pub items: Option<Items>,
    #[serde(default)]
    pub r#where: Option<Where>,
    #[serde(default)]
    pub gap: Option<f32>,
    #[serde(default)]
    pub states: Option<States>,
    #[serde(default)]
    pub motion: Vec<Motion>,
}

impl Element {
    /// Calls `f` with this element and everything inside it.
    pub fn walk<'a>(&'a self, f: &mut dyn FnMut(&'a Element)) {
        f(self);
        self.children.iter().chain(self.item.as_deref()).for_each(|inner| inner.walk(f));
    }
}

macro_rules! changeable {
    ($($name:ident)*) => {
        impl Element {
            /// Sets one property to a value from `Overrides`; `null` takes it away. A value that cannot be read changes nothing.
            pub(super) fn change(&mut self, property: &str, value: &Value) {
                let alone = json!({ "id": self.id, "kind": self.kind.name(), (property): value });
                let Ok(read) = serde_json::from_value(alone) else { return };
                // Without `..`, a new property does not compile until it is listed.
                let Element { id: _, kind: _, children: _, item: _, $($name),* } = read;
                $(if property == stringify!($name).trim_start_matches("r#") {
                    self.$name = $name;
                })*
                // The other way to say the same would otherwise stay from the template.
                match property {
                    _ if value.is_null() => {}
                    "row" => self.column = None,
                    "column" => self.row = None,
                    "content" | "src" => self.field = None,
                    "field" => (self.content, self.src) = (None, None),
                    _ => {}
                }
            }
        }
    };
}

changeable!(x y w h from to hidden opacity rotation scale origin clip shadow fill stroke radius layers d view line amount count src r#in focus sound look outline field style color align valign
    max_lines max_chars content row column items r#where gap states motion);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    Px(f32),
    /// As large as the content.
    Hug,
    /// What is left of the parent's box; along a row or a column, an equal share of it.
    Fill,
}

impl<'de> Loose<'de> for Size {
    const EXPECTS: &'static str = "pixels, \"hug\" or \"fill\"";

    fn number(n: f64) -> Option<Self> {
        pixels(n).map(Size::Px)
    }

    fn text(s: &str) -> Option<Self> {
        match s {
            "hug" => Some(Size::Hug),
            "fill" => Some(Size::Fill),
            _ => None,
        }
    }
}

fn pixels(n: f64) -> Option<f32> {
    Some(n as f32).filter(|n| n.is_finite())
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Valign {
    Top,
    Middle,
    Bottom,
}

/// A piece of text in one colour: either fixed or from a field.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Part {
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub field: Option<String>,
    #[serde(default, deserialize_with = "loose_option")]
    pub color: Option<Fill>,
}

/// How a row or a column places its children: `align` across it, `justify` along it.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Stack {
    #[serde(default)]
    pub gap: f32,
    #[serde(default)]
    pub align: Place,
    #[serde(default)]
    pub justify: Place,
    #[serde(default)]
    pub pad: Pad,
}

#[derive(Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    #[default]
    Start,
    Center,
    End,
}

/// Pixels between a box and its content: one number, or `[top and bottom, left and right]`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pad {
    pub y: f32,
    pub x: f32,
}

impl<'de> Loose<'de> for Pad {
    const EXPECTS: &'static str = "pixels or [top and bottom, left and right]";

    fn number(n: f64) -> Option<Self> {
        pixels(n).map(|n| Pad { y: n, x: n })
    }

    fn list<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        <(f32, f32)>::deserialize(d).map(|(y, x)| Pad { y, x })
    }
}

/// What a `repeat` goes over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Items {
    /// The film's scenes, limited by `where`.
    Scenes,
    /// The rows of this field.
    Field(String),
}

impl<'de> Loose<'de> for Items {
    const EXPECTS: &'static str = "\"scenes\" or {\"field\": name}";

    fn text(s: &str) -> Option<Self> {
        (s == "scenes").then_some(Items::Scenes)
    }

    fn object<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        FieldItems::deserialize(d).map(|items| Items::Field(items.field))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FieldItems {
    field: String,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Where {
    pub layout: String,
}

/// Changes to the elements inside a repeated item, by its position relative to the current scene.
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(deny_unknown_fields, default)]
pub struct States {
    pub before: Overrides,
    pub current: Overrides,
    pub after: Overrides,
}

/// Either `preset` with its parameters in `with`, or own `tracks`.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Motion {
    pub id: String,
    #[serde(default)]
    pub at: Anchor,
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(default)]
    pub with: BTreeMap<String, f64>,
    #[serde(default)]
    pub tracks: BTreeMap<Prop, Vec<Keyframe>>,
    #[serde(default)]
    pub fit: Option<Fit>,
}

/// `End`: the times in the tracks are shares of the time left in the scene.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    End,
}

/// The moment a motion counts from; offsets are in seconds.
#[derive(Clone, Debug, PartialEq)]
pub enum Anchor {
    Start(f64),
    End(f64),
    Cue { cue: String, offset: f64 },
    Clip { clip: String, offset: f64 },
    Item { edge: Edge, offset: f64 },
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    Start,
    End,
}

impl Default for Anchor {
    fn default() -> Self {
        Anchor::Start(0.0)
    }
}

impl<'de> Loose<'de> for Anchor {
    const EXPECTS: &'static str =
        "seconds, {\"start\": s}, {\"end\": s}, or one of \"cue\", \"clip\" and \"item\" with an optional \"offset\"";

    fn number(n: f64) -> Option<Self> {
        Some(Anchor::Start(n))
    }

    fn object<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let named = AnchorNames::deserialize(d)?;
        let offset = named.offset.unwrap_or_default();
        match (named.start, named.end, named.cue, named.clip, named.item, named.offset) {
            (Some(s), None, None, None, None, None) => Ok(Anchor::Start(s)),
            (None, Some(s), None, None, None, None) => Ok(Anchor::End(s)),
            (None, None, Some(cue), None, None, _) => Ok(Anchor::Cue { cue, offset }),
            (None, None, None, Some(clip), None, _) => Ok(Anchor::Clip { clip, offset }),
            (None, None, None, None, Some(edge), _) => Ok(Anchor::Item { edge, offset }),
            _ => Err(serde::de::Error::custom(format!("expected {}", Self::EXPECTS))),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnchorNames {
    #[serde(default)]
    start: Option<f64>,
    #[serde(default)]
    end: Option<f64>,
    #[serde(default)]
    cue: Option<String>,
    #[serde(default)]
    clip: Option<String>,
    #[serde(default)]
    item: Option<Edge>,
    #[serde(default)]
    offset: Option<f64>,
}

/// `[time, value, ease, [out, in]]`; the ease belongs to the way into this keyframe. The last pair bends that way: `out` leads
/// away from the value before, `in` arrives at this one.
#[derive(Clone, Debug)]
pub struct Keyframe {
    pub at: Scalar,
    pub value: Scalar,
    pub ease: Ease,
    pub bend: Option<(f32, f32)>,
}

impl<'de> Loose<'de> for Keyframe {
    const EXPECTS: &'static str = "[time, value], [time, value, ease] or [time, value, ease, [out, in]]";

    fn list<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Items;
        impl<'de> serde::de::Visitor<'de> for Items {
            type Value = Keyframe;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str(Keyframe::EXPECTS)
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Keyframe, A::Error> {
                let missing = |n| serde::de::Error::invalid_length(n, &Keyframe::EXPECTS);
                let at = seq.next_element()?.ok_or_else(|| missing(0))?;
                let value = seq.next_element()?.ok_or_else(|| missing(1))?;
                let ease = seq.next_element()?.unwrap_or(Ease::Power1Out);
                Ok(Keyframe { at, value, ease, bend: seq.next_element()? })
            }
        }
        d.deserialize_seq(Items)
    }
}

/// A number, or a preset's parameter written as `"$name"`.
#[derive(Clone, Debug, PartialEq)]
pub enum Scalar {
    Number(f64),
    Param(String),
}

impl<'de> Loose<'de> for Scalar {
    const EXPECTS: &'static str = "a number or a parameter as \"$name\"";

    fn number(n: f64) -> Option<Self> {
        Some(Scalar::Number(n))
    }

    fn text(s: &str) -> Option<Self> {
        s.strip_prefix('$').filter(|name| !name.is_empty()).map(|name| Scalar::Param(name.into()))
    }
}

/// The engine's own reading of `film.json` lets unknown fields pass, so projects read these types here.
impl<'de> Loose<'de> for Fill {
    const EXPECTS: &'static str = "a colour or {\"linear\": {\"angle\": degrees, \"stops\": [[0, colour], [1, colour]]}}";

    fn text(s: &str) -> Option<Self> {
        Some(Fill::Solid(s.into()))
    }

    fn object<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Gradient::deserialize(d).map(|g| Fill::Linear { linear: g.linear })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Gradient {
    linear: Linear,
}

impl<'de> Loose<'de> for Font {
    const EXPECTS: &'static str = "a path or {\"src\": path, \"wght\": weight}";

    fn text(s: &str) -> Option<Self> {
        Some(Font::File(s.into()))
    }

    fn object<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Weight::deserialize(d).map(|Weight { src, wght }| Font::Weight { src, wght })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Weight {
    src: String,
    wght: f32,
}

struct Rate(f64);

impl<'de> Loose<'de> for Rate {
    const EXPECTS: &'static str = "frames per second above 0 and up to 1000, as a number or as text such as \"30000/1001\"";

    fn number(n: f64) -> Option<Self> {
        (n > 0.0 && n <= 1000.0).then_some(Rate(n))
    }

    fn text(s: &str) -> Option<Self> {
        let (n, d) = s.split_once('/')?;
        Self::number(f64::from(n.parse::<u32>().ok()?) / f64::from(d.parse::<u32>().ok()?))
    }
}

fn fps<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    loose(d).map(|Rate(fps)| fps)
}

/// Every word that is a key somewhere in the format. A variant with such a name would make a plain object look like a choice.
pub(super) fn keys() -> BTreeSet<&'static str> {
    macro_rules! words {
        ($($name:ty),*) => { [$(words_of::<$name>()),*] };
    }
    let words = words![
        Script,
        Marker,
        Count,
        Line,
        SoundParts,
        LookParts,
        Rules,
        Format,
        Pads,
        Master,
        Track,
        SceneAt,
        Scene,
        Phrase,
        Clip,
        Voice,
        Extra,
        Transition,
        Template,
        Tokens,
        TextStyle,
        Preset,
        Layout,
        Element,
        Part,
        Stack,
        FieldItems,
        Where,
        States,
        Motion,
        AnchorNames,
        Prop,
        Shadow,
        Stroke,
        Radial,
        Gradient,
        Linear,
        Weight
    ];
    words.into_iter().flatten().copied().collect()
}

/// What the types alone do not refuse in a template.
pub(super) fn check_template(template: &Template, at: &Spot, found: &mut Vec<Finding>) {
    let layouts = at.key("layouts");
    for (name, layout) in &template.layouts {
        let at = layouts.key(name);
        check_id(name, &at, found);
        let list = at.key("elements");
        let mut ids = Vec::new();
        layout.elements.iter().for_each(|element| check_element(element, &list, &mut ids, found));
        check_unique(&ids, &at, found);
    }
}

/// What the types alone do not refuse in a script. A scene's own elements share their ids with its layout.
pub(super) fn check_script(script: &Script, template: Option<&Template>, names: &Names, at: &Spot, found: &mut Vec<Finding>) {
    check_ids(script.audio.iter().map(|track| &track.id), &at.key("audio"), found);
    let mut over = Vec::new();
    script.elements.iter().for_each(|element| check_element(element, &at.key("elements"), &mut over, found));
    check_unique(&over, &at.key("elements"), found);
    let scenes = at.key("scenes");
    check_ids(script.scenes.iter().map(|scene| &scene.id), &scenes, found);
    for scene in &script.scenes {
        let at = scenes.scene(&scene.id);
        check_ids(scene.clips.iter().map(|clip| &clip.id), &at.key("clips"), found);
        check_only(&scene.only, names, &at.key("only"), found);
        check_overrides(&scene.overrides, &at.key("overrides"), found);

        let mut own = Vec::new();
        scene.elements.iter().for_each(|extra| check_element(&extra.element, &at.key("elements"), &mut own, found));
        check_unique(&own, &at, found);
        let layout = template.and_then(|t| t.layouts.get(&scene.layout));
        let mut shared = Vec::new();
        layout.into_iter().flat_map(|l| &l.elements).for_each(|element| element.walk(&mut |e| shared.push(e.id.as_str())));
        for id in own.iter().collect::<BTreeSet<_>>().into_iter().filter(|id| shared.contains(id)) {
            let message = format!("layout \"{}\" already has an element \"{id}\"", scene.layout);
            found.push(at.key("elements").element(id).error("duplicate-id", message, Some("give it another id".into())));
        }
    }
}

fn check_element<'a>(element: &'a Element, list: &Spot, ids: &mut Vec<&'a str>, found: &mut Vec<Finding>) {
    element.walk(&mut |element| {
        let at = list.element(&element.id);
        ids.push(&element.id);
        check_id(&element.id, &at, found);
        if element.row.is_some() && element.column.is_some() {
            found.push(row_and_column(&at));
        }
        check_properties(element, &at, found);
    });
}

fn row_and_column(at: &Spot) -> Finding {
    at.error("invalid-value", "an element is either a row or a column, not both".into(), Some("remove `row` or `column`".into()))
}

/// Rules inside single properties, which hold for an element and for the changes to one.
fn check_properties(element: &Element, at: &Spot, found: &mut Vec<Finding>) {
    for (i, part) in element.content.iter().flatten().enumerate() {
        if part.text.is_some() == part.field.is_some() {
            let message = "a part of the content needs either `text` or `field`";
            found.push(at.key("content").key(&i.to_string()).error("invalid-value", message.into(), None));
        }
    }
    check_motion(&element.motion, &at.key("motion"), found);
    if let Some(states) = &element.states {
        let at = at.key("states");
        for (name, state) in [("before", &states.before), ("current", &states.current), ("after", &states.after)] {
            check_overrides(state, &at.key(name), found);
        }
    }
}

fn check_motion(entries: &[Motion], at: &Spot, found: &mut Vec<Finding>) {
    check_ids(entries.iter().map(|entry| &entry.id), at, found);
    for entry in entries {
        let own = !entry.tracks.is_empty();
        let problem = match &entry.preset {
            Some(_) if own => "a motion has either a `preset` or `tracks`, not both",
            Some(_) if entry.fit.is_some() => "`fit` belongs to `tracks`; a preset has its own",
            None if !own => "a motion needs a `preset` or `tracks`",
            None if !entry.with.is_empty() => "`with` only works together with a `preset`",
            _ => continue,
        };
        found.push(at.key(&entry.id).error("invalid-value", problem.into(), None));
    }
}

fn check_overrides(overrides: &Overrides, at: &Spot, found: &mut Vec<Finding>) {
    for (id, properties) in overrides {
        let at = at.key(id);
        for (property, value) in properties {
            if ["id", "kind", "children", "item"].contains(&property.as_str()) {
                let message = format!("`{property}` cannot be changed for one scene or state");
                found.push(at.key(property).error("invalid-value", message, Some(format!("remove `{property}`"))));
                continue;
            }
            // Any kind with this property reads it the same way; whether it fits the element is a later check.
            let kind = Kind::ALL.into_iter().find(|kind| kind.uses(property)).unwrap_or(Kind::Group);
            let alone = json!({ "id": id, "kind": kind.name(), (property): value });
            if let Some(element) = read::read::<Element>(&alone, &at, found) {
                check_properties(&element, &at, found);
            }
        }
        if ["row", "column"].iter().all(|stack| properties.get(*stack).is_some_and(|value| !value.is_null())) {
            found.push(row_and_column(&at));
        }
    }
}

fn check_ids<'a>(ids: impl Iterator<Item = &'a String>, at: &Spot, found: &mut Vec<Finding>) {
    let ids: Vec<&str> = ids.map(String::as_str).collect();
    ids.iter().for_each(|id| check_id(id, &at.key(id), found));
    check_unique(&ids, at, found);
}

/// Ids are steps of a path and keys of `overrides`.
fn check_id(id: &str, at: &Spot, found: &mut Vec<Finding>) {
    let problem = match id {
        "" => "is empty",
        _ if id.contains('/') => "has a slash",
        _ => return,
    };
    found.push(at.error("invalid-value", format!("the id \"{id}\" {problem}"), Some("choose another id".into())));
}

fn check_unique(ids: &[&str], at: &Spot, found: &mut Vec<Finding>) {
    let mut seen = BTreeSet::new();
    let twice: BTreeSet<&str> = ids.iter().copied().filter(|id| !seen.insert(*id)).collect();
    for id in twice {
        found.push(at.error("duplicate-id", format!("the id \"{id}\" is used more than once"), Some("give each its own id".into())));
    }
}
