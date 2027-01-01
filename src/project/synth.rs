//! Sounds and music that are written as notes and made here: a track in `script/audio` with `synth` in place of `src`.
//!
//! The table `SOUNDS` holds every sound with its code, so a new one is one entry. A score becomes a file in the cache, and from
//! there on it is a track like any other: it can be listened to, cut, sped up and mixed.

use std::f64::consts::TAU;
use std::path::Path;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::sound::{save, SOUND};
use crate::system;

/// Goes into every name: raise it when the same score would sound different.
const RECIPE: u32 = 1;
const RATE: f64 = 48000.0;
/// The longest score in seconds, and the most notes in it.
const LONGEST: f64 = 1800.0;
const MOST: usize = 40_000;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Score {
    /// Beats a minute. At 60, the usual one, a beat is a second.
    #[serde(default = "calm")]
    pub bpm: f64,
    /// Second of the sound at which beat 0 lies, so that parts can begin before it.
    #[serde(default)]
    pub zero: f64,
    /// Seconds; until the last note has faded without it.
    #[serde(default)]
    pub length: Option<f64>,
    #[serde(default)]
    pub seed: u32,
    pub parts: Vec<Part>,
}

/// One sound that plays one after the other what its notes say.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub sound: String,
    /// The beat at which it begins, also below 0.
    #[serde(default)]
    pub at: f64,
    /// Without them it sounds once.
    #[serde(default)]
    pub notes: Option<String>,
    /// Beats from one note to the next.
    #[serde(default = "quarter")]
    pub step: f64,
    /// How often the notes play in all.
    #[serde(default = "once")]
    pub repeat: u32,
    /// Beats for which a note sounds; as long as it lasts in the notes, or as is usual for the sound, without it.
    #[serde(default)]
    pub length: Option<f64>,
    /// In dB.
    #[serde(default)]
    pub volume: f64,
    /// From -1, left, to 1, right.
    #[serde(default)]
    pub pan: f64,
    /// Takes away what is higher, in Hz: one number, or two between which it goes from the first note to the last.
    #[serde(default)]
    pub low_pass: Option<Cut>,
    /// The same for what is lower.
    #[serde(default)]
    pub high_pass: Option<Cut>,
    /// How much comes back from the sides a few steps later.
    #[serde(default)]
    pub echo: f64,
    /// How much it makes room for every `kick`.
    #[serde(default)]
    pub duck: f64,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(untagged)]
pub enum Cut {
    Same(f64),
    Glides([f64; 2]),
}

impl Cut {
    fn at(self, share: f64) -> f64 {
        match self {
            Cut::Same(hz) => hz,
            Cut::Glides([from, to]) => from * (to / from).powf(share.clamp(0.0, 1.0)),
        }
    }

    fn is_sound(self) -> bool {
        let fits = |hz: f64| (20.0..=20_000.0).contains(&hz);
        match self {
            Cut::Same(hz) => fits(hz),
            Cut::Glides(both) => both.into_iter().all(fits),
        }
    }
}

fn calm() -> f64 {
    60.0
}

fn quarter() -> f64 {
    0.25
}

fn once() -> u32 {
    1
}

/// One sound of the table. All are about as loud.
pub struct Sound {
    pub name: &'static str,
    pub about: &'static str,
    /// The note of an `x`, as a number in which 69 is A4. 0 for a sound without a pitch.
    usual: f64,
    /// How long it sounds, in seconds, if nobody says so, and whether a longer note makes it longer.
    seconds: f64,
    is_held: bool,
    make: fn(&Tone, &mut Dice) -> Vec<f64>,
}

/// What a sound is made from.
struct Tone {
    hz: f64,
    /// Where a slide ends.
    to: f64,
    seconds: f64,
}

impl Tone {
    fn count(&self) -> usize {
        (self.seconds * RATE).round().max(1.0) as usize
    }

    fn written(&self, f: impl FnMut(f64) -> f64) -> Vec<f64> {
        (0..self.count()).map(|n| n as f64 / RATE).map(f).collect()
    }
}

const fn sound(
    name: &'static str,
    about: &'static str,
    (usual, seconds, is_held): (f64, f64, bool),
    make: fn(&Tone, &mut Dice) -> Vec<f64>,
) -> Sound {
    Sound { name, about, usual, seconds, is_held, make }
}

pub const SOUNDS: &[Sound] = &[
    sound("kick", "bass drum", (0.0, 0.3, false), |tone, dice| {
        let mut turn = 0.0;
        let click = passed(&noise(tone.count(), dice), Kind::High, 3000.0);
        let body = tone.written(|t| {
            turn += (46.0 + 190.0 * (-t * 36.0).exp()) / RATE;
            (2.6 * (TAU * turn).sin()).tanh() * (-t * 12.0).exp()
        });
        body.iter().zip(click).enumerate().map(|(n, (a, b))| 0.75 * a + 0.3 * b * (-(n as f64) / RATE * 420.0).exp()).collect()
    }),
    sound("snare", "snare drum", (0.0, 0.25, false), |tone, dice| {
        let wires = passed(&noise(tone.count(), dice), Kind::High, 1800.0);
        let body = tone.written(|t| (TAU * 190.0 * t).sin() * (-t * 28.0).exp());
        body.iter().zip(wires).enumerate().map(|(n, (a, b))| 0.5 * a + 0.35 * b * (-(n as f64) / RATE * 17.0).exp()).collect()
    }),
    sound("clap", "hands", (0.0, 0.28, false), |tone, dice| {
        let hands = passed(&passed(&noise(tone.count(), dice), Kind::High, 900.0), Kind::Low, 6500.0);
        let at = |t: f64, from: f64, fast: f64| if t >= from { (-(t - from) * fast).exp() } else { 0.0 };
        let loud = tone.written(|t| at(t, 0.0, 190.0) + at(t, 0.011, 190.0) + at(t, 0.022, 190.0) + 0.75 * at(t, 0.03, 19.0));
        hands.iter().zip(loud).map(|(a, b)| 0.55 * a * b).collect()
    }),
    sound("hat", "closed cymbal", (0.0, 0.1, false), |tone, dice| cymbal(tone, dice, 48.0)),
    sound("open-hat", "open cymbal", (0.0, 0.35, false), |tone, dice| cymbal(tone, dice, 11.0)),
    sound("crash", "large cymbal, for the first beat of something new", (0.0, 1.8, false), |tone, dice| cymbal(tone, dice, 2.8)),
    sound("bass", "distorted deep bass (808); slides with `A1>E1`", (33.0, 0.6, true), |tone, _| {
        let mut turn = 0.0;
        tone.written(|t| {
            let slide = ((t - tone.seconds * 0.55) / (tone.seconds * 0.3)).clamp(0.0, 1.0);
            turn += tone.hz * (tone.to / tone.hz).powf(slide) * (1.0 + 1.6 * (-t * 55.0).exp()) / RATE;
            (3.4 * (TAU * turn).sin()).tanh() * (-t * 2.1).exp() * 0.6
        })
    }),
    sound("cowbell", "the melody of phonk", (69.0, 0.34, false), |tone, _| {
        let plain = tone.written(|t| square(tone.hz * t) + 0.75 * square(tone.hz * 1.504 * t));
        let shaped = passed(&passed(&plain, Kind::High, tone.hz * 0.8), Kind::Low, (tone.hz * 6.0).min(15_000.0));
        let loud = |t: f64| (-t * 13.0).exp() * 0.8 + (-t * 60.0).exp() * 0.5;
        shaped.iter().enumerate().map(|(n, x)| 0.45 * (x * 1.5).tanh() * loud(n as f64 / RATE)).collect()
    }),
    sound("bell", "soft bell", (81.0, 1.6, false), |tone, _| {
        tone.written(|t| {
            let parts = [(1.0, 1.0, 2.2), (2.0, 0.5, 3.4), (3.01, 0.3, 5.0), (4.2, 0.18, 8.0)];
            0.3 * parts.into_iter().map(|(by, much, fast)| much * (TAU * tone.hz * by * t).sin() * (-t * fast).exp()).sum::<f64>()
        })
    }),
    sound("pluck", "short string", (69.0, 0.5, false), |tone, _| {
        let plain = tone.written(|t| saw(tone.hz * t) * (-t * 9.0).exp());
        passed(&plain, Kind::Low, (tone.hz * 5.0).min(12_000.0)).iter().map(|x| x * 0.5).collect()
    }),
    sound("pad", "soft chord tone that swells", (57.0, 2.0, true), |tone, _| {
        let plain = tone.written(|t| {
            let swell = (t / 0.25).min(1.0).min((tone.seconds - t) / 0.3).max(0.0);
            (saw(tone.hz * t) + saw(tone.hz * 1.006 * t + 0.3) + saw(tone.hz * 0.994 * t + 0.6)) * swell
        });
        passed(&plain, Kind::Low, (tone.hz * 4.0).min(6_000.0)).iter().map(|x| x * 0.16).collect()
    }),
    sound("riser", "noise and a tone that climb to the next beat", (0.0, 4.0, true), |tone, dice| {
        let plain = noise(tone.count(), dice);
        let (deep, high) = (passed(&passed(&plain, Kind::High, 500.0), Kind::Low, 2500.0), passed(&plain, Kind::High, 3500.0));
        let mut turn = 0.0;
        deep.iter()
            .zip(high)
            .enumerate()
            .map(|(n, (a, b))| {
                let share = n as f64 / RATE / tone.seconds;
                turn += 180.0 * 2f64.powf(share * 2.6) / RATE;
                (a * (1.0 - share) + b * share) * share.powf(2.4) * 0.5 + 0.16 * (TAU * turn).sin() * share.powi(3)
            })
            .collect()
    }),
    sound("sweep", "something passes by, loudest in its middle", (0.0, 0.6, true), |tone, dice| {
        let plain = noise(tone.count(), dice);
        let low = passed(&passed(&plain, Kind::High, 250.0), Kind::Low, 900.0);
        let high = passed(&passed(&plain, Kind::High, 900.0), Kind::Low, 4200.0);
        low.iter()
            .zip(high)
            .enumerate()
            .map(|(n, (a, b))| {
                let share = n as f64 / RATE / tone.seconds;
                (1.6 * a * (1.0 - share) + b * (share * TAU / 2.0).sin()) * (share * TAU / 2.0).sin().max(0.0).powf(2.2) * 0.9
            })
            .collect()
    }),
    sound("hit", "deep blow with a long end", (0.0, 1.6, false), |tone, dice| {
        let mut turn = 0.0;
        let dust = passed(&noise(tone.count(), dice), Kind::Low, 1200.0);
        let body = tone.written(|t| {
            turn += (42.0 + 95.0 * (-t * 22.0).exp()) / RATE;
            (TAU * turn).sin() * (-t * 3.6).exp()
        });
        body.iter().zip(dust).enumerate().map(|(n, (a, b))| 0.8 * a + 0.5 * b * (-(n as f64) / RATE * 16.0).exp()).collect()
    }),
    sound("glitch", "a signal that hangs and breaks, for as long as the note", (0.0, 0.3, true), |tone, dice| {
        let count = tone.count();
        let mut all = vec![0.0; count];
        let mut from = 0;
        while from < count {
            let long = ((0.02 + 0.055 * dice.roll()) * RATE) as usize;
            let (kind, hz) = ((dice.roll() * 3.0) as usize, [220.0, 440.0, 660.0, 1320.0, 1760.0][(dice.roll() * 4.99) as usize]);
            let grain: Vec<f64> = noise((RATE / (70.0 + 110.0 * dice.roll())) as usize, dice);
            let loud = 0.5 + 0.5 * dice.roll();
            for n in 0..long.min(count - from) {
                let x = match kind {
                    0 => 0.5 * square(hz * n as f64 / RATE),
                    1 => grain[n / 24 % grain.len()],
                    _ => grain[n % grain.len()],
                };
                let edge = (n.min(long - n) as f64 / 60.0).min(1.0);
                all[from + n] = (x * 7.0).round() / 7.0 * edge * loud;
            }
            from += long + if dice.roll() < 0.35 { (0.05 * dice.roll() * RATE) as usize } else { 0 };
        }
        passed(&passed(&all, Kind::High, 180.0), Kind::Low, 7500.0).iter().map(|x| x * 0.55).collect()
    }),
    sound("hum", "a lamp or a transformer that buzzes, for as long as the note", (0.0, 1.0, true), |tone, dice| {
        let fizz = passed(&noise(tone.count(), dice), Kind::High, 4000.0);
        let hum = tone.written(|t| {
            [(100.0, 0.5), (200.0, 0.35), (300.0, 0.22), (500.0, 0.14), (700.0, 0.1)]
                .into_iter()
                .map(|(hz, much)| much * (TAU * hz * t).sin())
                .sum()
        });
        let edge = |n: usize| (n.min(tone.count() - n) as f64 / 400.0).min(1.0);
        hum.iter().zip(fizz).enumerate().map(|(n, (a, b))| 0.35 * (a * 1.6).tanh() * edge(n) + 0.03 * b * edge(n)).collect()
    }),
    sound("crackle", "sparks, fewer and fewer, for as long as the note", (0.0, 1.0, true), |tone, dice| {
        let mut all = vec![0.0; tone.count()];
        for _ in 0..(tone.seconds * 60.0).ceil() as usize {
            let from = (dice.roll().powi(2) * tone.seconds * RATE) as usize;
            let (long, loud) = ((0.012 * RATE) as usize, 0.15 + 0.6 * dice.roll().powi(3));
            for (n, x) in noise(long, dice).into_iter().enumerate() {
                if let Some(to) = all.get_mut(from + n) {
                    *to += x * loud * (-(n as f64) / RATE * 500.0).exp();
                }
            }
        }
        passed(&all, Kind::High, 2200.0)
    }),
    sound("pop", "a party popper or a cork", (0.0, 0.45, false), |tone, dice| {
        let bang = passed(&passed(&noise(tone.count(), dice), Kind::High, 300.0), Kind::Low, 6000.0);
        let mut turn = 0.0;
        let body = tone.written(|t| {
            turn += (70.0 + 160.0 * (-t * 40.0).exp()) / RATE;
            (TAU * turn).sin() * (-t * 18.0).exp()
        });
        bang.iter().zip(body).enumerate().map(|(n, (a, b))| 0.8 * a * (-(n as f64) / RATE * 38.0).exp() + 0.45 * b).collect()
    }),
    sound("tick", "a clock or a click", (0.0, 0.05, false), |tone, dice| {
        let click = passed(&noise(tone.count(), dice), Kind::High, 2500.0);
        let body = tone.written(|t| (TAU * 2100.0 * t).sin() * (-t * 160.0).exp());
        body.iter().zip(click).enumerate().map(|(n, (a, b))| 0.5 * a + 0.5 * b * (-(n as f64) / RATE * 400.0).exp()).collect()
    }),
];

/// Names and what they are, for the guide.
pub fn told() -> Value {
    json!(SOUNDS
        .iter()
        .map(|sound| json!({ "name": sound.name, "about": sound.about, "has_pitch": sound.usual > 0.0 }))
        .collect::<Vec<_>>())
}

/// Always the same chances for the same score.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn noise(count: usize, dice: &mut Dice) -> Vec<f64> {
    (0..count.max(1)).map(|_| (dice.roll() + dice.roll() + dice.roll()) * 2.0 - 3.0).collect()
}

fn square(turn: f64) -> f64 {
    if turn.rem_euclid(1.0) < 0.5 {
        1.0
    } else {
        -1.0
    }
}

fn saw(turn: f64) -> f64 {
    turn.rem_euclid(1.0) * 2.0 - 1.0
}

fn cymbal(tone: &Tone, dice: &mut Dice, fast: f64) -> Vec<f64> {
    let metal = passed(&noise(tone.count(), dice), Kind::High, 7000.0);
    metal.iter().enumerate().map(|(n, x)| 0.45 * x * (-(n as f64) / RATE * fast).exp()).collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Low,
    High,
}

fn passed(from: &[f64], kind: Kind, hz: f64) -> Vec<f64> {
    gliding(from, kind, |_| hz)
}

/// A filter of two poles whose edge may move. `hz` gets the number of the sample.
fn gliding(from: &[f64], kind: Kind, hz: impl Fn(usize) -> f64) -> Vec<f64> {
    let (mut near, mut far) = (0.0, 0.0);
    let (mut g, mut all) = (0.0, Vec::with_capacity(from.len()));
    let damp = std::f64::consts::SQRT_2;
    for (n, x) in from.iter().enumerate() {
        if n % 32 == 0 {
            g = (TAU / 2.0 * hz(n).clamp(10.0, 21_000.0) / RATE).tan();
        }
        // A state variable filter, which stays calm while its edge moves.
        let high = (x - (damp + g) * near - far) / (1.0 + g * (g + damp));
        let band = g * high + near;
        let low = g * band + far;
        (near, far) = (g * high + band, g * band + low);
        all.push(if kind == Kind::Low { low } else { high });
    }
    all
}

/// One note: the step at which it begins, how many it lasts, and its pitch, if it has one.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Note {
    step: usize,
    lasts: usize,
    pitch: Option<(f64, f64)>,
    is_loud: bool,
}

/// From `x..x`, or `A4 . C5 - E1>A1!`, and how many steps that is.
fn notes(text: &str) -> Result<(Vec<Note>, usize), String> {
    let (mut all, mut steps) = (Vec::<Note>::new(), 0);
    let mut is_held = false;
    for word in text.split_whitespace() {
        let signs: Vec<String> =
            if word.chars().all(|c| "xX.-|".contains(c)) { word.chars().map(String::from).collect() } else { vec![word.into()] };
        for sign in signs {
            match sign.as_str() {
                "|" => continue,
                "." => is_held = false,
                "-" => {
                    let last = all.last_mut().filter(|_| is_held).ok_or("a `-` holds the note before it, but there is none")?;
                    last.lasts += 1;
                }
                "x" | "X" => {
                    all.push(Note { step: steps, lasts: 1, pitch: None, is_loud: sign == "X" });
                    is_held = true;
                }
                other => {
                    let (name, is_loud) = other.strip_suffix('!').map_or((other, false), |name| (name, true));
                    let (from, to) = name.split_once('>').unwrap_or((name, name));
                    let read = |name: &str| pitch(name).ok_or_else(|| format!("\"{name}\" is no note"));
                    all.push(Note { step: steps, lasts: 1, pitch: Some((read(from)?, read(to)?)), is_loud });
                    is_held = true;
                }
            }
            steps += 1;
        }
    }
    Ok((all, steps))
}

/// `A4` is 69, and a step of 1 is half a tone.
fn pitch(name: &str) -> Option<f64> {
    let mut signs = name.chars();
    let tone = match signs.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest = signs.as_str();
    let (by, octave) = match rest.as_bytes().first()? {
        b'#' => (1, &rest[1..]),
        b'b' => (-1, &rest[1..]),
        _ => (0, rest),
    };
    let octave: i32 = octave.parse().ok().filter(|octave| (0..=8).contains(octave))?;
    Some(f64::from((octave + 1) * 12 + tone + by))
}

fn hz(pitch: f64) -> f64 {
    440.0 * 2f64.powf((pitch - 69.0) / 12.0)
}

impl Score {
    pub fn faults(&self) -> Vec<(String, String)> {
        let mut faults = Vec::new();
        let mut note = |message: String, fix: &str| faults.push((message, fix.to_string()));
        if !(20.0..=400.0).contains(&self.bpm) {
            note(format!("`bpm` is {}", self.bpm), "use 20 to 400 beats a minute");
        }
        if !(0.0..=LONGEST).contains(&self.zero) || self.length.is_some_and(|length| !(length > 0.0 && length <= LONGEST)) {
            note("`zero` or `length` is no time inside of the sound".into(), "use seconds from 0 on");
        }
        if self.parts.is_empty() {
            note("a score without `parts` makes no sound".into(), "add one, such as {\"sound\": \"kick\", \"notes\": \"x...x...\"}");
        }
        let mut count = 0;
        for (n, part) in self.parts.iter().enumerate() {
            let name = format!("part {} (\"{}\")", n + 1, part.sound);
            if !SOUNDS.iter().any(|sound| sound.name == part.sound) {
                let known: Vec<&str> = SOUNDS.iter().map(|sound| sound.name).collect();
                note(format!("{name} is no known sound"), &format!("use one of {}", known.join(", ")));
            }
            match part.notes.as_deref().map(notes) {
                Some(Err(e)) => note(format!("{name}: {e}"), "write `x` or a note such as `F#3` for a hit, `.` for a rest, `-` to hold"),
                Some(Ok((all, _))) => count += all.len() * part.repeat as usize,
                None => count += part.repeat as usize,
            }
            let is_short = |beats: f64| beats > 0.0 && beats <= 1000.0;
            if !is_short(part.step) || part.length.is_some_and(|length| !is_short(length)) || !(1..=10_000).contains(&part.repeat) {
                note(
                    format!("{name}: `step`, `length` and `repeat` must be above 0"),
                    "`step` and `length` are beats; 0.25 is a sixteenth",
                );
            }
            if !(part.at.is_finite() && part.at.abs() <= 1e5) || !(-60.0..=24.0).contains(&part.volume) || !(-1.0..=1.0).contains(&part.pan)
            {
                note(format!("{name}: `at`, `volume` or `pan` is out of range"), "`volume` is -60 to 24 dB, `pan` -1 to 1");
            }
            if !(0.0..=1.0).contains(&part.echo) || !(0.0..=1.0).contains(&part.duck) {
                note(format!("{name}: `echo` and `duck` go from 0 to 1"), "0 is none, 1 as much as there is");
            }
            if ![part.low_pass, part.high_pass].into_iter().flatten().all(Cut::is_sound) {
                note(format!("{name}: a filter lies outside of what can be heard"), "use 20 to 20000 Hz");
            }
        }
        if count > MOST {
            note(format!("{count} notes are too many"), "split the score into several tracks");
        }
        faults
    }

    /// Interleaved left and right.
    fn played(&self) -> Result<Vec<f32>> {
        let beat = 60.0 / self.bpm;
        let mut lines = Vec::new();
        let mut end: f64 = 0.0;
        for part in &self.parts {
            let sound = SOUNDS.iter().find(|sound| sound.name == part.sound).context("an unknown sound")?;
            let (written, steps) = match &part.notes {
                Some(text) => notes(text).map_err(anyhow::Error::msg)?,
                None => (vec![Note { step: 0, lasts: 1, pitch: None, is_loud: false }], 1),
            };
            let mut all = Vec::new();
            for turn in 0..part.repeat as usize {
                for note in &written {
                    let at = self.zero + (part.at + (turn * steps + note.step) as f64 * part.step) * beat;
                    let held = part
                        .length
                        .map(|length| length * beat)
                        .or((sound.is_held && part.notes.is_some()).then_some(note.lasts as f64 * part.step * beat));
                    let seconds = held.unwrap_or(sound.seconds).clamp(0.005, LONGEST);
                    end = end.max(at + seconds);
                    all.push((at, seconds, *note));
                }
            }
            lines.push((part, sound, all));
        }
        let total = self.length.unwrap_or(end);
        ensure!(total > 0.0 && total <= LONGEST, "the score lasts {total:.1} s");
        let count = (total * RATE).round() as usize;
        let mut room = vec![1.0f64; count];
        for (_, _, all) in lines.iter().filter(|(part, ..)| part.sound == "kick") {
            for (at, ..) in all.iter().filter(|(at, ..)| *at > -0.1) {
                let long = (0.13 * RATE) as usize;
                let from = (at * RATE).round() as i64;
                for n in 0..long {
                    if let Some(room) = usize::try_from(from + n as i64).ok().and_then(|i| room.get_mut(i)) {
                        *room = room.min(0.35 + 0.65 * n as f64 / long as f64);
                    }
                }
            }
        }
        let mut sum = vec![[0.0f64; 2]; count];
        for (i, (part, sound, all)) in lines.iter().enumerate() {
            let mut line = vec![0.0; count];
            let mut dice = Dice(0x9e37_79b9_7f4a_7c15 ^ (u64::from(self.seed) << 32) ^ ((i as u64 + 1) * 0x1_0001));
            let (mut first, mut last): (usize, usize) = (count, 0);
            for (at, seconds, note) in all {
                let (from, to) = note.pitch.unwrap_or((sound.usual, sound.usual));
                let made = (sound.make)(&Tone { hz: hz(from), to: hz(to), seconds: *seconds }, &mut dice);
                let (start, long) = ((at * RATE).round() as i64, made.len());
                let loud = if note.is_loud { 1.4 } else { 1.0 };
                for (n, x) in made.into_iter().enumerate() {
                    // Nothing clicks where it begins and ends.
                    let edge = ((n + 1) as f64 / 24.0).min((long - n) as f64 / 240.0).min(1.0);
                    if let Some(to) = usize::try_from(start + n as i64).ok().and_then(|i| line.get_mut(i)) {
                        *to += x * edge * loud;
                    }
                }
                let start = start.clamp(0, count as i64) as usize;
                (first, last) = (first.min(start), last.max((start + long).min(count)));
            }
            let share = |n: usize| (n as f64 - first as f64) / (last as f64 - first as f64).max(1.0);
            for (cut, kind) in [(part.low_pass, Kind::Low), (part.high_pass, Kind::High)] {
                if let Some(cut) = cut {
                    line = gliding(&line, kind, |n| cut.at(share(n)));
                }
            }
            let gain = 10f64.powf(part.volume / 20.0);
            let sides = [((1.0 - part.pan) / 2.0).sqrt(), ((1.0 + part.pan) / 2.0).sqrt()].map(|side| side * std::f64::consts::SQRT_2);
            let away = [3.0, 4.0].map(|steps| (steps * part.step * beat * RATE).round() as usize);
            for (n, to) in sum.iter_mut().enumerate() {
                let makes_room = 1.0 - part.duck * (1.0 - room[n]);
                for side in 0..2 {
                    let back = n.checked_sub(away[side]).map_or(0.0, |n| line[n]) * part.echo * 0.5;
                    to[side] += (line[n] * sides[side] + back) * gain * makes_room;
                }
            }
        }
        // Loud sums bend instead of breaking.
        let soft = |x: f64| if x.abs() < 0.6 { x } else { x.signum() * (0.6 + 0.35 * ((x.abs() - 0.6) / 0.35).tanh()) };
        Ok(sum.into_iter().flatten().map(|x| soft(x * 0.7) as f32).collect())
    }
}

/// The file with the sound of a score, as a path from the project folder. It is made once.
pub(super) fn made(dir: &Path, score: &Score) -> Result<String> {
    let what = format!("{RECIPE} {}", serde_json::to_string(score)?);
    let name = format!("{SOUND}/synth-{}.wav", &blake3::hash(what.as_bytes()).to_hex()[..32]);
    let file = dir.join(&name);
    if file.is_file() {
        system::touch(&file);
    } else {
        save(&file, &score.played()?)?;
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(value: Value) -> Score {
        serde_json::from_value(value).unwrap()
    }

    fn loud(sound: &[f32], from: f64, to: f64) -> f32 {
        let at = |second: f64| (second * RATE) as usize * 2;
        sound[at(from)..at(to).min(sound.len())].iter().fold(0.0, |most, x| most.max(x.abs()))
    }

    #[test]
    fn notes_in_both_ways_to_write_them() {
        let plain = |step, lasts, is_loud| Note { step, lasts, pitch: None, is_loud };
        assert_eq!(notes("x..X|x-"), Ok((vec![plain(0, 1, false), plain(3, 1, true), plain(4, 2, false)], 6)));
        let (all, steps) = notes("A4 . C5! - Bb1>E1 ..").unwrap();
        assert_eq!((all.len(), steps, all[1].lasts, all[1].is_loud), (3, 7, 2, true));
        assert_eq!([all[0].pitch, all[2].pitch], [Some((69.0, 69.0)), Some((34.0, 28.0))]);
        assert!(notes("H4").is_err() && notes("-x").is_err() && notes("A").is_err() && notes("x.-").is_err());
    }

    #[test]
    fn every_sound_is_heard_and_ends() {
        for sound in SOUNDS {
            let score = read(json!({ "length": 6, "parts": [{ "sound": sound.name, "at": 0.5 }] }));
            assert!(score.faults().is_empty());
            let played = score.played().unwrap();
            let most = loud(&played, 0.0, 6.0);
            assert!((0.12..0.96).contains(&most), "{} reaches {most}", sound.name);
            assert!(loud(&played, 0.0, 0.499) == 0.0 && loud(&played, 0.52 + sound.seconds, 6.0) < 1e-6, "{}", sound.name);
            assert_eq!(played, score.played().unwrap(), "{}", sound.name);
        }
    }

    #[test]
    fn a_beat_lies_where_it_is_written() {
        // Beat 0 at 1 s, half a second a beat.
        let score =
            read(json!({ "bpm": 120, "zero": 1, "parts": [{ "sound": "tick", "at": -1, "step": 1, "notes": "x.x", "repeat": 2 }] }));
        let played = score.played().unwrap();
        for at in [0.5, 1.5, 2.0, 3.0] {
            assert!(loud(&played, at, at + 0.02) > 0.1 && loud(&played, at - 0.1, at - 0.001) < 1e-3, "{at}");
        }
        assert!((played.len() as f64 / 2.0 / RATE - 3.05).abs() < 1e-3);
    }

    #[test]
    fn what_makes_no_sense() {
        let part = |more: Value| {
            let mut part = json!({ "sound": "kick", "notes": "x" });
            part.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            json!({ "parts": [part] })
        };
        for wrong in [
            json!({ "parts": [] }),
            json!({ "bpm": 5, "parts": [{ "sound": "kick" }] }),
            part(json!({ "sound": "drum" })),
            part(json!({ "notes": "H7" })),
            part(json!({ "step": 0 })),
            part(json!({ "pan": 2 })),
            part(json!({ "echo": 3 })),
            part(json!({ "low_pass": [0, 900] })),
            part(json!({ "repeat": 9000, "notes": "xxxxxxxx" })),
        ] {
            assert_eq!(read(wrong.clone()).faults().len(), 1, "{wrong}");
        }
    }
}
