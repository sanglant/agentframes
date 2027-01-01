//! What can be heard in a file: where it is silent, where music really begins, where someone speaks, and its beat.

use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::media::{content_hash, part_of, CLIPS};
use super::sound::decode_mono;
use crate::system;

const FOLDER: &str = ".agentframes/cache/listen";
/// Goes into every key: raise it when the same file would be heard differently.
const RECIPE: u32 = 2;
pub const RATE: usize = 48000;
/// Decibels below its loud parts at which a sound counts as silent.
const QUIET: f32 = 40.0;
/// Decibels below its loud parts at which speech ends.
const SPOKEN: f32 = 28.0;
/// A lead-in up to this many seconds is skipped without asking; a longer one is a decision about the music.
const LEAD: f64 = 3.0;
/// Seconds up to which a file can be a piece of music whose beat is looked for.
const LONGEST_MUSIC: usize = 30 * 60;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Heard {
    pub seconds: f64,
    /// Seconds of the first and the last sound.
    pub first: f64,
    pub last: f64,
    /// Where the main part of a piece of music begins.
    pub main: f64,
    /// The loudest moment, which for a hit or a whoosh is what one hears it for.
    pub loudest: f64,
    /// The stretches in which someone speaks, if this is speech.
    pub speech: Vec<(f64, f64)>,
    /// Seconds of the beats, if this is music.
    pub beats: Vec<f64>,
}

impl Heard {
    /// Where to start playing music: after silence and a short lead-in, but not after a long build-up.
    pub fn start(&self) -> f64 {
        if self.main - self.first <= LEAD {
            self.main
        } else {
            self.first
        }
    }

    /// Beats a minute, from the middle one of the distances between them.
    pub fn tempo(&self) -> Option<f64> {
        let mut gaps: Vec<f64> = self.beats.windows(2).map(|pair| pair[1] - pair[0]).collect();
        gaps.sort_by(f64::total_cmp);
        gaps.get(gaps.len() / 2).map(|gap| 60.0 / gap)
    }

    /// The second where the main part begins, if it takes so long that someone has to decide.
    pub fn build_up(&self) -> Option<f64> {
        (self.main - self.first > LEAD).then_some(self.main)
    }
}

/// Listens to a file of the project, once per content.
pub fn heard(dir: &Path, path: &Path) -> Result<Heard> {
    let hash = content_hash(&dir.join(CLIPS), path).with_context(|| path.display().to_string())?;
    let file = dir.join(FOLDER).join(format!("{hash}-{RECIPE}.json"));
    if let Some(known) = known(dir, &hash) {
        return Ok(known);
    }
    let heard = hear_file(path)?;
    std::fs::create_dir_all(dir.join(FOLDER)).with_context(|| FOLDER.to_string())?;
    let part = part_of(&file, "");
    let text = serde_json::to_string(&heard)?;
    std::fs::write(&part, text).and_then(|()| system::settle(&part, &file)).with_context(|| file.display().to_string())?;
    Ok(heard)
}

/// What was heard in the file with this content, if somebody has listened to it already.
fn known(dir: &Path, hash: &str) -> Option<Heard> {
    let file = dir.join(FOLDER).join(format!("{hash}-{RECIPE}.json"));
    let known = serde_json::from_slice(&std::fs::read(&file).ok()?).ok()?;
    system::touch(&file);
    Some(known)
}

/// When someone speaks between two seconds of a file, for which it need not be listened to as a whole.
pub(super) fn speech_in(dir: &Path, path: &Path, (from, to): (f64, f64)) -> Result<Vec<(f64, f64)>> {
    if let Some(known) = known(dir, &content_hash(&dir.join(CLIPS), path)?) {
        return Ok(known.speech);
    }
    let mut sound = Vec::new();
    super::sound::decode_part(path, from, to - from, &mut |part| sound.extend_from_slice(part))?;
    Ok(hear(&sound).speech.into_iter().map(|(start, end)| (start + from, end + from)).collect())
}

/// Listens to a file without holding all of it, which for three hours would take gigabytes.
fn hear_file(path: &Path) -> Result<Heard> {
    let mut sums = Sums::default();
    let mut start = Vec::new();
    decode_mono(path, &mut |part| {
        sums.hear(part);
        // Only music has a beat that somebody cuts to, and no piece of it is this long.
        let left = (LONGEST_MUSIC * RATE + 1).saturating_sub(start.len());
        start.extend_from_slice(&part[..part.len().min(left)]);
    })?;
    Ok(told(&sums, if start.len() > LONGEST_MUSIC * RATE { &[] } else { &start }))
}

pub fn hear(sound: &[f32]) -> Heard {
    let mut sums = Sums::default();
    sums.hear(sound);
    told(&sums, sound)
}

/// The energy of a sound in steps of 10 ms. Every level is made from these.
#[derive(Default)]
struct Sums {
    /// The sum of the squares up to the end of each step, from 0 on.
    until: Vec<f64>,
    sum: f64,
    count: usize,
}

const HOP: usize = RATE / 100;

impl Sums {
    fn hear(&mut self, sound: &[f32]) {
        if self.until.is_empty() {
            self.until.push(0.0);
        }
        for s in sound {
            self.sum += f64::from(*s).powi(2);
            self.count += 1;
            if self.count.is_multiple_of(HOP) {
                self.until.push(self.sum);
            }
        }
    }

    /// Up to a step, or to the end of the sound.
    fn at(&self, step: usize) -> f64 {
        self.until.get(step).copied().unwrap_or(self.sum)
    }
}

fn told(sums: &Sums, sound: &[f32]) -> Heard {
    let seconds = sums.count as f64 / RATE as f64;
    let levels = levels(sums, 2, 1);
    let loud = percentile(&levels, 0.95);
    let is_heard = |level: &f32| *level > loud - QUIET && *level > -70.0;
    let (Some(first), Some(last)) = (levels.iter().position(is_heard), levels.iter().rposition(is_heard)) else {
        return Heard { seconds, last: seconds, ..Heard::default() };
    };
    let at = |i: usize| (i as f64 * 0.01).min(seconds);
    // Speech pauses, music does not: a short file is never music.
    let beats = if seconds >= 8.0 { beats(sound) } else { Vec::new() };
    Heard {
        seconds,
        first: at(first),
        last: (at(last) + 0.02).min(seconds),
        main: main_part(sums, at(first)),
        loudest: at(loudest(sums)),
        speech: speech(&levels),
        beats,
    }
}

/// Level in decibels of windows of `long` steps of 10 ms, every `step` of them.
fn levels(sums: &Sums, long: usize, step: usize) -> Vec<f32> {
    let level = |from: usize| (10.0 * ((sums.at(from + long) - sums.at(from)) / (long * HOP) as f64 + 1e-10).log10()) as f32;
    let count = sums.count.saturating_sub(long * HOP / 2).div_ceil(HOP);
    (0..count).step_by(step).map(level).collect()
}

/// The step in the middle of the loudest 50 ms, or the first of them if the sound begins with it.
fn loudest(sums: &Sums) -> usize {
    let wide = levels(sums, 5, 1);
    let most = wide.iter().copied().fold(f32::MIN, f32::max);
    let from = wide.iter().position(|level| *level == most).unwrap_or(0);
    // A hit is at its loudest at once; what swells is so in the middle.
    let fine = levels(sums, 1, 1);
    (from..(from + 5).min(fine.len())).find(|i| fine[*i] > most).unwrap_or(from)
}

fn percentile(values: &[f32], share: f64) -> f32 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    sorted.get(((sorted.len().max(1) - 1) as f64 * share) as usize).copied().unwrap_or(-100.0)
}

/// The second from which a whole second is about as loud as the usual loud parts, a hair before the hit that begins it.
fn main_part(sums: &Sums, first: f64) -> f64 {
    let wide = levels(sums, 40, 5);
    let loudest = wide.iter().copied().fold(-100.0, f32::max);
    let body: Vec<f32> = wide.iter().copied().filter(|level| *level > loudest - 25.0).collect();
    let usual = percentile(&body, 0.5) - 4.5;
    let lasts = |i: usize| {
        let next = &wide[i..(i + 20).min(wide.len())];
        wide[i] >= usual && next.iter().sum::<f32>() / next.len() as f32 >= usual
    };
    let Some(main) = (0..wide.len()).find(|i| lasts(*i)) else { return first };
    // The window sees the hit up to 0.4 s before it sounds.
    let fine = levels(sums, 5, 1);
    let from = main * 5;
    let hit = fine.iter().skip(from).take(60).position(|level| *level >= usual).unwrap_or(0);
    ((from + hit) as f64 * 0.01 - 0.02).max(first)
}

/// Stretches of speech: loud for a while, so a mouse click is none, and joined over the short gaps between words.
fn speech(levels: &[f32]) -> Vec<(f64, f64)> {
    let limit = percentile(levels, 0.95) - SPOKEN;
    let loud: Vec<usize> = levels.iter().map(|level| usize::from(*level > limit && *level > -60.0)).collect();
    let mut found: Vec<(usize, usize)> = Vec::new();
    for i in (0..loud.len()).filter(|i| loud[*i] == 1) {
        match found.last_mut() {
            Some(last) if i - last.1 <= 12 => last.1 = i,
            _ => found.push((i, i)),
        }
    }
    found.retain(|(from, to)| to - from >= 8);
    let mut joined: Vec<(usize, usize)> = Vec::new();
    for (from, to) in found {
        match joined.last_mut() {
            Some(last) if from - last.1 <= 25 => last.1 = to,
            _ => joined.push((from, to)),
        }
    }
    joined.into_iter().map(|(from, to)| (from as f64 * 0.01, to as f64 * 0.01 + 0.02)).collect()
}

/// Window of the spectrum in samples, and steps of the onsets per second.
const WINDOW: usize = 2048;
const STEPS: usize = 100;

/// Seconds of the beats: how strongly notes begin over time, the usual distance between them, and then the evenly spaced
/// chain that hits the strongest ones.
pub fn beats(sound: &[f32]) -> Vec<f64> {
    let onsets = onsets(sound);
    let Some(period) = period(&onsets) else { return Vec::new() };
    // A little wider, so that a beat may come a moment early or late.
    let smooth: Vec<f32> = (0..onsets.len())
        .map(|i| {
            let around = (i as isize - 4)..=(i as isize + 4);
            let part = |j: isize| Some(onsets.get(usize::try_from(j).ok()?)? * (-0.5 * ((j - i as isize) as f32 / 2.0).powi(2)).exp());
            around.filter_map(part).sum()
        })
        .collect();
    let spread = (smooth.iter().map(|v| v * v).sum::<f32>() / smooth.len().max(1) as f32).sqrt();
    let (short, long) = ((period * 0.6) as usize, (period * 1.6) as usize);
    let mut best = smooth.clone();
    let mut before: Vec<Option<usize>> = vec![None; smooth.len()];
    for i in short.max(1)..smooth.len() {
        let cost = |gap: usize| -24.0 * (gap as f32 / period as f32).ln().powi(2) * spread;
        let last = (short.max(1)..=long.min(i)).map(|gap| (best[i - gap] + cost(gap), i - gap)).max_by(|a, b| a.0.total_cmp(&b.0));
        // Near the start there may be no beat before this one.
        if let Some((value, at)) = last.filter(|(_, at)| i >= long || smooth[*at] > spread) {
            best[i] += value;
            before[i] = Some(at);
        }
    }
    let end = smooth.len().saturating_sub(period as usize + 1);
    let mut at = (end..smooth.len()).max_by(|a, b| best[*a].total_cmp(&best[*b]));
    let mut found = Vec::new();
    while let Some(i) = at {
        found.push(i as f64 / STEPS as f64);
        at = before[i];
    }
    found.reverse();
    found
}

/// How strongly something begins, every 10 ms: the growth of the spectrum in 40 bands.
fn onsets(sound: &[f32]) -> Vec<f32> {
    let hop = RATE / STEPS;
    let window: Vec<f32> = (0..WINDOW).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / (WINDOW - 1) as f32).cos()).collect();
    let edges: Vec<f32> = (0..=40).map(|i| 40.0 * (12000.0f32 / 40.0).powf(i as f32 / 40.0)).collect();
    let bin = |hz: f32| (hz * WINDOW as f32 / RATE as f32) as usize;
    let bands: Vec<(usize, usize)> = edges.windows(2).map(|e| (bin(e[0]), bin(e[1]).max(bin(e[0]) + 1))).collect();
    let mut spectra: Vec<Vec<f32>> = Vec::new();
    for middle in (0..sound.len()).step_by(hop) {
        let sample = |i: usize| (middle + i).checked_sub(WINDOW / 2).and_then(|at| sound.get(at)).copied().unwrap_or(0.0);
        let mut real: Vec<f32> = (0..WINDOW).map(|i| sample(i) * window[i]).collect();
        let mut imaginary = vec![0.0; WINDOW];
        transform(&mut real, &mut imaginary);
        let strength = |i: usize| real[i].hypot(imaginary[i]);
        spectra.push(bands.iter().map(|(from, to)| (*from..*to).map(strength).sum()).collect());
    }
    let loudest = spectra.iter().flatten().copied().fold(1e-9, f32::max);
    spectra.iter_mut().flatten().for_each(|v| *v = (1.0 + *v / loudest * 1000.0).ln());
    let grown = |i: usize| -> f32 {
        let (Some(old), Some(new)) = (i.checked_sub(1).map(|i| &spectra[i]), spectra.get(i + 1)) else { return 0.0 };
        new.iter().zip(old).map(|(new, old)| (new - old).max(0.0)).sum::<f32>() / bands.len() as f32
    };
    let raw: Vec<f32> = (0..spectra.len()).map(grown).collect();
    let calm = |i: usize| {
        let around = &raw[i.saturating_sub(STEPS / 2)..(i + STEPS / 2).min(raw.len())];
        around.iter().sum::<f32>() / around.len() as f32
    };
    (0..raw.len()).map(|i| (raw[i] - calm(i)).max(0.0)).collect()
}

/// The distance between beats in steps: where the onsets repeat, with a liking for 85 to 170 beats a minute.
fn period(onsets: &[f32]) -> Option<f64> {
    let longest = (4 * STEPS).min(onsets.len() / 2);
    let repeats = |gap: usize| onsets.iter().zip(&onsets[gap..]).map(|(a, b)| a * b).sum::<f32>() / (onsets.len() - gap) as f32;
    let liked = |gap: usize| repeats(gap) * (-0.5 * ((gap as f32 / 50.0).log2() / 0.7).powi(2)).exp();
    let best = (26..longest).max_by(|a, b| liked(*a).total_cmp(&liked(*b)))?;
    let (left, middle, right) = (repeats(best - 1), repeats(best), repeats(best + 1));
    if middle <= 0.0 {
        return None;
    }
    let bend = left - 2.0 * middle + right;
    let shift = if bend.abs() > 1e-12 { (0.5 * (left - right) / bend).clamp(-0.5, 0.5) } else { 0.0 };
    Some(best as f64 + f64::from(shift))
}

/// Fast Fourier transform in place; the length is a power of two.
fn transform(real: &mut [f32], imaginary: &mut [f32]) {
    let n = real.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            real.swap(i, j);
            imaginary.swap(i, j);
        }
    }
    let mut size = 2;
    while size <= n {
        let angle = -2.0 * std::f32::consts::PI / size as f32;
        for k in 0..size / 2 {
            let (sin, cos) = (angle * k as f32).sin_cos();
            for start in (0..n).step_by(size) {
                let (a, b) = (start + k, start + k + size / 2);
                let (x, y) = (real[b] * cos - imaginary[b] * sin, real[b] * sin + imaginary[b] * cos);
                (real[b], imaginary[b]) = (real[a] - x, imaginary[a] - y);
                real[a] += x;
                imaginary[a] += y;
            }
        }
        size *= 2;
    }
}
