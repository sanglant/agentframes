//! Turns the motion of one element into the engine's tweens.

use std::collections::BTreeMap;

use super::check::{rounded, Finding, Site};
use super::format::{Anchor, Cue, Edge, Fit, Keyframe, Motion, Preset, Scalar, Scene};
use super::read::words_of;
use super::voice::Spoken;
use crate::model::{Ease, Prop, State, Tween};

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
}

struct Key {
    at: f64,
    value: f32,
    ease: Ease,
}

/// One property's keyframes from one entry; there is at least one.
struct Track<'a> {
    entry: &'a Motion,
    keys: Vec<Key>,
}

impl Track<'_> {
    fn start(&self) -> f64 {
        self.keys[0].at
    }

    fn end(&self) -> f64 {
        self.keys[self.keys.len() - 1].at
    }

    /// Ends that touch do not overlap, also when their times differ by a rounding error.
    fn overlaps(&self, other: &Track) -> bool {
        let before = |a: f64, b: f64| a + 1e-6 < b;
        before(self.start(), other.end()) && before(other.start(), self.end())
    }
}

pub fn name(prop: Prop) -> &'static str {
    words_of::<Prop>()[prop as usize]
}

/// The state before the first keyframe, and one tween per pair of keyframes in time order. An entry with a fault is left out.
pub fn tweens(entries: &[Motion], cx: &Context) -> (State, Vec<Tween>, Vec<Finding>) {
    let (mut state, mut tweens, mut found) = (cx.own, Vec::new(), Vec::new());
    let mut by_prop: BTreeMap<Prop, Vec<Track>> = BTreeMap::new();
    for entry in entries {
        match cx.tracks(entry) {
            Ok(tracks) => tracks.into_iter().for_each(|(prop, keys)| by_prop.entry(prop).or_default().push(Track { entry, keys })),
            Err(finding) => found.push(*finding),
        }
    }
    for (prop, mut tracks) in by_prop {
        // Of two that start together the shorter goes first, or its value would hide the other.
        tracks.sort_by(|a, b| a.start().total_cmp(&b.start()).then(a.end().total_cmp(&b.end())));
        for (i, track) in tracks.iter().enumerate() {
            if let Some(other) = tracks[..i].iter().find(|other| other.overlaps(track)) {
                let message = format!("\"{}\" and \"{}\" both change `{}` at the same time", other.entry.id, track.entry.id, name(prop));
                let fix = "let one end before the other starts, or join them into one track";
                found.push(Finding { time: Some(rounded(track.start())), ..*cx.error("motion-overlap", track.entry, message, fix.into()) });
            }
            if i == 0 {
                *state.of(prop) = track.keys[0].value;
            } else if let [key] = &track.keys[..] {
                tweens.push(Tween { prop, from: key.value, to: key.value, at: key.at, dur: 0.0, ease: Ease::None });
            }
            tweens.extend(track.keys.windows(2).map(|pair| {
                let [a, b] = pair else { unreachable!("windows of two") };
                Tween { prop, from: a.value, to: b.value, at: a.at, dur: b.at - a.at, ease: b.ease }
            }));
        }
    }
    (state, tweens, found)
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

    /// The entry's keyframes in seconds of the scene, or the first thing wrong with it.
    fn tracks(&self, entry: &Motion) -> Result<Vec<(Prop, Vec<Key>)>, Box<Finding>> {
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
        let start = self.start(entry)?;
        let stretch = if fit == Some(Fit::End) { (self.window.1 - start).max(0.0) } else { 1.0 };
        let track = |(prop, keys): (&Prop, &Vec<Keyframe>)| Ok((*prop, self.keys(entry, *prop, keys, &params, start, stretch)?));
        tracks.iter().map(track).collect()
    }

    fn keys(
        &self,
        entry: &Motion,
        prop: Prop,
        keys: &[Keyframe],
        params: &BTreeMap<String, f64>,
        start: f64,
        stretch: f64,
    ) -> Result<Vec<Key>, Box<Finding>> {
        let invalid = |message: String, fix: &str| Err(self.error("invalid-value", entry, message, fix.into()));
        let number = |scalar: &Scalar| match scalar {
            Scalar::Number(n) => Ok(*n),
            Scalar::Param(name) => {
                let known = params.keys().map(String::as_str).collect();
                params.get(name).copied().ok_or_else(|| self.unknown(entry, "parameter", &format!("${name}"), known))
            }
        };
        let own = match prop {
            Prop::X => self.own.x,
            Prop::Y => self.own.y,
            Prop::Rotation => self.own.rotation,
            _ => 0.0,
        };
        if keys.is_empty() {
            return invalid(format!("the track `{}` has no keyframes", name(prop)), "add keyframes such as [0, 0], or remove the track");
        }
        let mut read = Vec::new();
        let mut last = f64::NEG_INFINITY;
        for key in keys {
            let (at, value) = (number(&key.at)?, number(&key.value)?);
            if let Some(n) = [at, value].into_iter().find(|n| n.abs() > LARGEST) {
                return invalid(format!("{n} in the track `{}` is out of range", name(prop)), "use a number from -1000000 to 1000000");
            }
            if at < last {
                let message = format!("the track `{}` runs backwards in time, from {last} to {at}", name(prop));
                return invalid(message, "put the keyframes in the order of their times");
            }
            last = at;
            read.push(Key { at: self.moments.on_frame(start + at * stretch), value: own + value as f32, ease: key.ease });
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
