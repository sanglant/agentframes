//! Turns the motion of one element into the engine's tweens.

use std::collections::BTreeMap;

use super::check::{rounded, Finding, Site};
use super::format::{Anchor, Cue, Edge, Effect, Fit, Keyframe, Kind, Mask, Motion, Preset, Repeat, Scalar, Scene, StaggerFrom, Target};
use super::voice::Spoken;
use crate::color;
use crate::effects::{self, Takes};
use crate::model::{Again, Amount, Change, Ease, Part, Prop, State, Turn, Tween};
use crate::stencil;

/// The engine's limit for a position.
const LARGEST: f64 = 1e6;

/// What the times of a scene count from, in seconds of the scene.
pub struct Moments<'a> {
    pub site: Site<'a>,
    pub language: &'a str,
    pub scene: &'a Scene,
    pub spoken: Option<&'a Spoken>,
    /// When the voice starts.
    pub lead: f64,
    pub end: f64,
    pub fps: f64,
    /// Start of every clip, by its id.
    pub clips: BTreeMap<&'a str, f64>,
}

impl Moments<'_> {
    /// The time for a tween. One that is meant to fall on a frame goes just before it, because the engine asks from which
    /// frame on `t >= at` holds, and its `t` and our sums differ by rounding errors.
    pub fn on_frame(&self, at: f64) -> f64 {
        let frame = (at * self.fps).round() / self.fps;
        if (at - frame).abs() <= 1e-6 {
            frame - 1e-9
        } else {
            at
        }
    }
}

pub struct Context<'a> {
    pub presets: &'a BTreeMap<String, Preset>,
    pub moments: &'a Moments<'a>,
    /// The element's id, inside a repeat or captions as a path.
    pub id: &'a str,
    /// The element's values without motion.
    pub own: State,
    /// Start and end of the caption around the element.
    pub item: Option<(f64, f64)>,
    /// When the element starts and ends to show, which is what `start` and `end` mean.
    pub window: (f64, f64),
    pub kind: Kind,
    /// The kinds of the children that a `stagger` moves one after the other.
    pub parts: &'a [Kind],
    pub effects: &'a [Effect],
    pub mask: Option<&'a Mask>,
    /// The colours of the template.
    pub colors: &'a BTreeMap<String, String>,
}

/// How an element moves and changes.
#[derive(Clone, Debug, Default)]
pub struct Moved {
    /// Before the first keyframe.
    pub state: State,
    pub tweens: Vec<Tween>,
    /// Colours and paths, each with its first value.
    pub turns: Vec<(Part, String, Vec<Turn>)>,
    /// Values of effects: the id of the effect, the name of the value, its first one, and how it changes.
    pub changes: Vec<(String, String, Amount, Vec<Change>)>,
    pub found: Vec<Finding>,
}

struct Key {
    at: f64,
    value: Amount,
    ease: Ease,
    bend: Option<(f32, f32)>,
}

/// The keyframes of an entry, by what they change.
type Tracks = Vec<(Target, Vec<Key>)>;

/// One property's keyframes from one entry; there is at least one.
struct Track<'a> {
    entry: &'a Motion,
    keys: Vec<Key>,
    again: Option<Again>,
}

impl Track<'_> {
    fn start(&self) -> f64 {
        self.keys[0].at
    }

    fn end(&self) -> f64 {
        match self.again {
            Some(Again { times: u32::MAX, .. }) => f64::INFINITY,
            Some(Again { at, length, pause, times, .. }) => at + length + f64::from(times) * (length + pause),
            None => self.keys[self.keys.len() - 1].at,
        }
    }

    /// Ends that touch do not overlap, also when their times differ by a rounding error.
    fn overlaps(&self, other: &Track) -> bool {
        let before = |a: f64, b: f64| a + 1e-6 < b;
        before(self.start(), other.end()) && before(other.start(), self.end())
    }
}

/// The way from one keyframe to the next.
struct Piece {
    from: Amount,
    to: Amount,
    at: f64,
    dur: f64,
    ease: Ease,
    bend: Option<(f32, f32)>,
    again: Option<Again>,
}

/// For each of `count` parts, by how many seconds it comes later than the entry says. What counts from the end is done in
/// time: there the last part keeps the time, and the others go before it.
pub fn delays(entry: &Motion, count: usize) -> Vec<f64> {
    let Some(stagger) = entry.stagger else { return vec![0.0; count] };
    let last = count.saturating_sub(1);
    let steps: Vec<f64> = match stagger.from {
        StaggerFrom::Start => (0..count).map(|i| i as f64).collect(),
        StaggerFrom::End => (0..count).rev().map(|i| i as f64).collect(),
        // Twice the distance from the middle is a whole number, and halving it lets the nearest start at once.
        StaggerFrom::Middle => (0..count).map(|i| ((2 * i).abs_diff(last) / 2) as f64).collect(),
        StaggerFrom::Random => shuffled(count).into_iter().map(|i| i as f64).collect(),
    };
    let leaves = matches!(entry.at, Anchor::End(_) | Anchor::Item { edge: Edge::End, .. });
    let first = if leaves { steps.iter().copied().fold(0.0, f64::max) } else { 0.0 };
    steps.into_iter().map(|step| (step - first) * stagger.each).collect()
}

/// The numbers below `count` in an order that looks like chance and is the same every time.
fn shuffled(count: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..count).collect();
    let mut seed = count as u64;
    for i in (1..count).rev() {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        order.swap(i, (seed >> 33) as usize % (i + 1));
    }
    order
}

/// The state before the first keyframe, and one piece per pair of keyframes in time order. An entry with a fault is left out.
/// Each entry comes later by its seconds, and only the tracks that `takes` wants are used.
pub fn moved(entries: &[(&Motion, f64)], cx: &Context, takes: &dyn Fn(&Target) -> bool) -> Moved {
    let mut moved = Moved { state: cx.own, ..Moved::default() };
    let mut by_target: BTreeMap<Target, Vec<Track>> = BTreeMap::new();
    // The tweens that are bent, with their handles.
    let mut bends: BTreeMap<usize, (f32, f32)> = BTreeMap::new();
    for (entry, later) in entries {
        match cx.tracks(entry, *later) {
            Ok((tracks, again)) => {
                for (target, keys) in tracks.into_iter().filter(|(target, _)| takes(target)) {
                    by_target.entry(target).or_default().push(Track { entry, keys, again });
                }
            }
            Err(finding) => moved.found.push(*finding),
        }
    }
    for (target, mut tracks) in by_target {
        // Of two that start together the shorter goes first, or its value would hide the other.
        tracks.sort_by(|a, b| a.start().total_cmp(&b.start()).then(a.end().total_cmp(&b.end())));
        let mut pieces = Vec::new();
        for (i, track) in tracks.iter().enumerate() {
            let again = track.again;
            if let Some(other) = tracks[..i].iter().find(|other| other.overlaps(track)) {
                let (one, two, name) = (&other.entry.id, &track.entry.id, target.name());
                let message = format!("\"{one}\" and \"{two}\" both change `{name}` at the same time");
                let fix = "let one end before the other starts, or join them into one track";
                let finding = *cx.error("motion-overlap", track.entry, message, fix.into());
                moved.found.push(Finding { time: Some(rounded(track.start())), ..finding });
            }
            if let ([key], true) = (&track.keys[..], i > 0) {
                let (from, to) = (key.value.clone(), key.value.clone());
                pieces.push(Piece { from, to, at: key.at, dur: 0.0, ease: Ease::None, bend: None, again });
            }
            for pair in track.keys.windows(2) {
                let [a, b] = pair else { unreachable!("windows of two") };
                let (from, to) = (a.value.clone(), b.value.clone());
                pieces.push(Piece { from, to, at: a.at, dur: b.at - a.at, ease: b.ease, bend: b.bend, again });
            }
        }
        let first = tracks[0].keys[0].value.clone();
        let number = |amount: &Amount| if let Amount::Number(n) = amount { *n } else { 0.0 };
        let word = |amount: &Amount| if let Amount::Word(word) = amount { word.clone() } else { String::new() };
        match target {
            Target::Prop(prop) => {
                *moved.state.of(prop) = number(&first);
                for Piece { from, to, at, dur, ease, bend, again } in pieces {
                    bends.extend(bend.map(|bend| (moved.tweens.len(), bend)));
                    moved.tweens.push(Tween { prop, from: number(&from), to: number(&to), at, dur, ease, through: Vec::new(), again });
                }
            }
            Target::Part(part) => {
                let turn = |Piece { from, to, at, dur, ease, again, .. }: Piece| Turn {
                    part,
                    from: word(&from),
                    to: word(&to),
                    at,
                    dur,
                    ease,
                    again,
                };
                moved.turns.push((part, word(&first), pieces.into_iter().map(turn).collect()));
            }
            Target::Effect { id, value } => {
                let change =
                    |Piece { from, to, at, dur, ease, again, .. }: Piece| Change { name: value.clone(), from, to, at, dur, ease, again };
                let changes = pieces.into_iter().map(change).collect();
                moved.changes.push((id, value.clone(), first, changes));
            }
        }
    }
    curve(&mut moved.tweens, &bends);
    moved
}

/// How finely a bent path is measured, and how many pieces it keeps.
const MEASURED: usize = 256;
const PIECES: usize = 64;

/// Lays the values of bent tweens along their path. Across and down belong together if they run at the same time: only then
/// the ease means the distance along the curve, and nothing speeds up or slows down in the bends.
fn curve(tweens: &mut [Tween], bends: &BTreeMap<usize, (f32, f32)>) {
    let mut done = Vec::new();
    for &i in bends.keys() {
        if done.contains(&i) {
            continue;
        }
        let own = &tweens[i];
        let other = match own.prop {
            Prop::X => Some(Prop::Y),
            Prop::Y => Some(Prop::X),
            _ => None,
        };
        let goes_along = |t: &Tween| Some(t.prop) == other && (t.at, t.dur, t.ease, t.again) == (own.at, own.dur, own.ease, own.again);
        let pair = tweens.iter().position(goes_along);
        let handles = |i: usize| {
            let tween = &tweens[i];
            let straight = (tween.to - tween.from) / 3.0;
            let (out, into) = bends.get(&i).copied().unwrap_or((straight, -straight));
            [tween.from, tween.from + out, tween.to + into, tween.to]
        };
        let paths: Vec<(usize, [f32; 4])> = [Some(i), pair].into_iter().flatten().map(|i| (i, handles(i))).collect();
        let at = |[a, b, c, d]: [f32; 4], u: f32| {
            let v = 1.0 - u;
            v * v * v * a + 3.0 * v * v * u * b + 3.0 * v * u * u * c + u * u * u * d
        };
        let place = |n: usize| paths.iter().map(|(_, path)| at(*path, n as f32 / MEASURED as f32)).collect::<Vec<_>>();
        let mut lengths = vec![0.0f32];
        for n in 1..=MEASURED {
            let step = place(n - 1).iter().zip(place(n)).map(|(a, b)| (a - b).powi(2)).sum::<f32>().sqrt();
            lengths.push(lengths[n - 1] + step);
        }
        let whole = lengths[MEASURED];
        done.extend(paths.iter().map(|(i, _)| *i));
        if whole <= 0.0 {
            continue;
        }
        let shares: Vec<f32> = (0..=PIECES)
            .map(|piece| {
                let wanted = whole * piece as f32 / PIECES as f32;
                let n = lengths.partition_point(|length| *length < wanted).clamp(1, MEASURED);
                let step = lengths[n] - lengths[n - 1];
                let part = if step > 0.0 { (wanted - lengths[n - 1]) / step } else { 0.0 };
                (n as f32 - 1.0 + part) / MEASURED as f32
            })
            .collect();
        for (i, path) in paths.clone() {
            tweens[i].through = shares.iter().map(|share| at(path, *share)).collect();
        }
    }
}

impl Context<'_> {
    fn error(&self, code: &'static str, entry: &Motion, message: String, fix: String) -> Box<Finding> {
        Box::new(self.moments.site.error(code, &self.place(entry), Some(self.id), message, fix))
    }

    fn unknown(&self, entry: &Motion, what: &str, name: &str, known: Vec<&str>) -> Box<Finding> {
        Box::new(self.moments.site.unknown(&self.place(entry), Some(self.id), what, name, known))
    }

    fn place(&self, entry: &Motion) -> String {
        format!("elements/{}/motion/{}", self.id, entry.id)
    }

    /// The entry's keyframes in seconds of the scene and how it plays again, or the first thing wrong with it.
    fn tracks(&self, entry: &Motion, later: f64) -> Result<(Tracks, Option<Again>), Box<Finding>> {
        if entry.stagger.is_some() && self.kind == Kind::Captions {
            let message = "captions show one at a time, so they cannot move one after the other".to_string();
            return Err(self.error("kind-mismatch", entry, message, "give the `stagger` to a motion of the `item`".into()));
        }
        let mut params = BTreeMap::new();
        let (mut tracks, mut fit) = (&entry.tracks, entry.fit);
        if let Some(name) = &entry.preset {
            let known = || self.presets.keys().map(String::as_str).collect();
            let preset = self.presets.get(name).ok_or_else(|| self.unknown(entry, "preset", name, known()))?;
            params = preset.params.clone();
            if let Some(name) = entry.with.keys().find(|name| !params.contains_key(*name)) {
                return Err(self.unknown(entry, "parameter", name, params.keys().map(String::as_str).collect()));
            }
            params.extend(entry.with.clone());
            (tracks, fit) = (&preset.tracks, preset.fit);
            if tracks.is_empty() {
                let message = format!("the preset \"{name}\" has no `tracks`, so it moves nothing");
                return Err(self.error("invalid-value", entry, message, "add tracks to the preset, or remove this motion".into()));
            }
        }
        let times = match entry.repeat {
            None | Some(Repeat::Times(0)) => None,
            Some(Repeat::Times(times)) => Some(times),
            Some(Repeat::End) => Some(u32::MAX),
        };
        if fit == Some(Fit::End) && times.is_some() {
            let message = "`fit` lets it last until the end, so there is no time left to `repeat` it".into();
            return Err(self.error("invalid-value", entry, message, "remove `repeat`, or `fit`".into()));
        }
        let start = self.start(entry)? + later;
        let stretch = if fit == Some(Fit::End) { (self.window.1 - start).max(0.0) } else { 1.0 };
        let track = |(target, keys): (&Target, &Vec<Keyframe>)| {
            let keys = self.keys(entry, target, keys, &params, start, stretch)?;
            Ok((target.clone(), keys))
        };
        let tracks = tracks.iter().map(track).collect::<Result<Vec<_>, Box<Finding>>>()?;
        // One play goes from the first keyframe of all tracks to the last.
        let all = || tracks.iter().flat_map(|(_, keys)| keys).map(|key| key.at);
        let at = all().fold(f64::INFINITY, f64::min);
        let length = all().fold(at, f64::max) - at;
        let again = times.filter(|_| length > 0.0).map(|times| Again { at, length, pause: entry.pause, times, yoyo: entry.yoyo });
        Ok((tracks, again))
    }

    /// Whether a track with this id changes the element's mask. An effect may have been called so before there were shapes.
    fn is_mask(&self, id: &str) -> bool {
        id == Mask::ID && (self.mask.is_some_and(|mask| mask.stencil().is_some()) || !self.effects.iter().any(|effect| effect.id == id))
    }

    /// Whether the target takes words, which here are colours or paths. The element has to have what a track names.
    fn takes_words(&self, entry: &Motion, target: &Target) -> Result<bool, Box<Finding>> {
        let name = target.name();
        let has = |kind: Kind| kind.uses(&name) || kind == Kind::Captions && name == "color";
        let is_staggered = entry.stagger.is_some();
        let is_there = match target {
            Target::Prop(Prop::Radius) | Target::Part(_) if is_staggered && !self.parts.is_empty() => self.parts.iter().copied().any(has),
            Target::Prop(Prop::Radius) | Target::Part(_) => has(self.kind),
            // One that shows nothing itself has nothing to blur or to draw.
            Target::Prop(Prop::Blur | Prop::Drawn) if self.kind == Kind::Adjust => false,
            Target::Prop(prop) => !(is_staggered && self.kind == Kind::Text && prop.is_of_shape()),
            Target::Effect { id, .. } if is_staggered => {
                let what = if self.is_mask(id) { "the mask" } else { "an effect" };
                let message = format!("`{name}` belongs to {what} of the whole element, so `stagger` cannot divide it");
                return Err(self.error("invalid-value", entry, message, format!("move `{name}` to an entry without `stagger`")));
            }
            Target::Effect { .. } => true,
        };
        if !is_there && is_staggered && !self.parts.is_empty() {
            let message = format!("none of the children has `{name}`, so it cannot change");
            return Err(self.error("kind-mismatch", entry, message, format!("remove the track `{name}`")));
        }
        if !is_there {
            let message = format!("an element of the kind \"{}\" has no `{name}`, so it cannot change", self.kind.name());
            return Err(self.error("kind-mismatch", entry, message, format!("remove the track `{name}`")));
        }
        let Target::Effect { id, value } = target else { return Ok(matches!(target, Target::Part(_))) };
        let (kind, params) = if self.is_mask(id) {
            let Some(own) = self.mask.and_then(Mask::stencil) else {
                let message = format!("the element has no mask with a `shape`, so `{name}` cannot change");
                let fix = format!("give it a `mask` such as {{\"shape\": \"circle\"}}, or remove the track `{name}`");
                return Err(self.error("unknown-reference", entry, message, fix));
            };
            (&own.how.kind, stencil::PARAMS)
        } else {
            let known = || self.effects.iter().map(|effect| effect.id.as_str()).collect();
            let effect = self.effects.iter().find(|effect| effect.id == *id).ok_or_else(|| self.unknown(entry, "effect", id, known()))?;
            // An effect that does not exist is a finding of its own.
            let Some(spec) = effects::named(&effect.kind) else { return Ok(false) };
            (&effect.kind, spec.params)
        };
        let known = || params.iter().map(|param| param.name).collect();
        let param = params.iter().find(|param| param.name == value).ok_or_else(|| self.unknown(entry, "value", value, known()))?;
        match param.takes {
            Takes::Number { .. } => Ok(false),
            Takes::Color(_) => Ok(true),
            _ => {
                let message = format!("`{value}` of \"{}\" has no steps in between, so it cannot be animated", kind);
                Err(self.error("invalid-value", entry, message, format!("remove the track `{name}`")))
            }
        }
    }

    fn keys(
        &self,
        entry: &Motion,
        target: &Target,
        keys: &[Keyframe],
        params: &BTreeMap<String, f64>,
        start: f64,
        stretch: f64,
    ) -> Result<Vec<Key>, Box<Finding>> {
        let name = target.name();
        let takes_words = self.takes_words(entry, target)?;
        let invalid = |message: String, fix: &str| Err(self.error("invalid-value", entry, message, fix.into()));
        let number = |scalar: &Scalar| match scalar {
            Scalar::Number(n) => Ok(*n),
            Scalar::Param(name) => {
                let known = params.keys().map(String::as_str).collect();
                params.get(name).copied().ok_or_else(|| self.unknown(entry, "parameter", &format!("${name}"), known))
            }
            Scalar::Word(word) => {
                let message = format!("\"{word}\" in the track `{name}` is no number");
                Err(self.error("invalid-value", entry, message, "write a number, or a parameter as \"$name\"".into()))
            }
        };
        let word = |scalar: &Scalar| match scalar {
            Scalar::Word(word) if *target == Target::Part(Part::D) => Ok(word.clone()),
            Scalar::Word(word) => match self.colors.get(word) {
                Some(color) => Ok(color.clone()),
                None if color::parse(word).is_ok() => Ok(word.clone()),
                None => Err(self.unknown(entry, "colour", word, self.colors.keys().map(String::as_str).collect())),
            },
            _ => {
                let message = format!("the track `{name}` needs a text in every keyframe");
                Err(self.error(
                    "invalid-value",
                    entry,
                    message,
                    "write a colour such as \"ink\" or \"#ff6b3d\", or path data for `d`".into(),
                ))
            }
        };
        let own = match target {
            Target::Prop(Prop::X) => self.own.x,
            Target::Prop(Prop::Y) => self.own.y,
            Target::Prop(Prop::Rotation) => self.own.rotation,
            _ => 0.0,
        };
        if keys.is_empty() {
            return invalid(format!("the track `{name}` has no keyframes"), "add keyframes such as [0, 0], or remove the track");
        }
        let mut read = Vec::new();
        let mut last = f64::NEG_INFINITY;
        for key in keys {
            let at = number(&key.at)?;
            let value = if takes_words { Amount::Word(word(&key.value)?) } else { Amount::Number(number(&key.value)? as f32) };
            let size = if let Amount::Number(n) = value { f64::from(n) } else { 0.0 };
            if let Some(n) = [at, size].into_iter().find(|n| n.abs() > LARGEST) {
                return invalid(format!("{n} in the track `{name}` is out of range"), "use a number from -1000000 to 1000000");
            }
            if matches!(target, Target::Prop(Prop::W | Prop::H | Prop::Radius)) && size < 0.0 {
                return invalid(format!("{size} in the track `{name}` is below 0"), "use 0 or more pixels");
            }
            if at < last {
                let message = format!("the track `{name}` runs backwards in time, from {last} to {at}");
                return invalid(message, "put the keyframes in the order of their times");
            }
            if key.bend.is_some_and(|(out, into)| [out, into].iter().any(|n| f64::from(n.abs()) > LARGEST)) {
                return invalid(format!("a bend in the track `{name}` is out of range"), "use numbers from -1000000 to 1000000");
            }
            last = at;
            let value = if let Amount::Number(n) = value { Amount::Number(own + n) } else { value };
            read.push(Key { at: self.moments.on_frame(start + at * stretch), value, ease: key.ease, bend: key.bend });
        }
        Ok(read)
    }

    /// The moment the entry counts from.
    fn start(&self, entry: &Motion) -> Result<f64, Box<Finding>> {
        let Moments { scene, language, lead, .. } = *self.moments;
        match &entry.at {
            Anchor::Start(seconds) => Ok(self.window.0 + seconds),
            Anchor::End(seconds) => Ok(self.window.1 + seconds),
            Anchor::Cue { cue, offset } => {
                let Some(moment) = scene.cues.get(cue) else {
                    let message = format!("scene \"{}\" has no cue \"{cue}\" in \"{language}\"", scene.id);
                    let fix = format!("add \"{cue}\" to the `cues` of the scene, as a spoken phrase or in seconds");
                    return Err(self.error("cue-undefined", entry, message, fix));
                };
                let at = match moment {
                    Cue::Seconds(seconds) => *seconds,
                    Cue::Phrase { phrase, nth } => lead + self.spoken(entry, cue, phrase, *nth)?,
                };
                Ok(at + offset)
            }
            Anchor::Clip { clip, offset } => {
                let known = || self.moments.clips.keys().copied().collect();
                let at = self.moments.clips.get(clip.as_str()).ok_or_else(|| self.unknown(entry, "clip", clip, known()))?;
                Ok(at + offset)
            }
            Anchor::Item { edge, offset } => {
                let Some((from, to)) = self.item else {
                    let fix = "count from the scene, a cue or a clip instead";
                    return Err(self.error("invalid-value", entry, "`item` only means something inside captions".into(), fix.into()));
                };
                Ok(if *edge == Edge::Start { from } else { to } + offset)
            }
        }
    }

    /// When the voice says the phrase, from its own start.
    fn spoken(&self, entry: &Motion, cue: &str, phrase: &str, nth: usize) -> Result<f64, Box<Finding>> {
        let Moments { scene, language, spoken, .. } = *self.moments;
        let missing = |why: String, fix: &str| {
            let message = format!("the cue \"{cue}\" of scene \"{}\" in \"{language}\" is \"{phrase}\", but {why}", scene.id);
            Err(self.error("cue-not-spoken", entry, message, fix.into()))
        };
        match spoken {
            // The voice cannot be read, which is a finding of its own.
            None if scene.voice.is_some() => Ok(0.0),
            None => missing("the scene has no voice".into(), "add a `voice`, or give the cue in seconds"),
            Some(spoken) if spoken.text.is_empty() => {
                missing("the voice has no word times".into(), "add `timings` to the voice, or give the cue in seconds")
            }
            Some(spoken) => match spoken.cue(phrase, nth) {
                Some(at) => Ok(at),
                None if nth > 1 => missing(format!("the voice does not say it {nth} times"), "lower `nth`, or use another phrase"),
                None => missing("the voice does not say it".into(), "use words exactly as the voice says them, or give the cue in seconds"),
            },
        }
    }
}
