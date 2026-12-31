//! Plays a sound faster and slower along a map of time: `follow` like a record, `keep` without changing the pitch.
//!
//! `keep` is a phase vocoder in three bands of frequency, with a long window for the bass and a short one for the cymbals. Three
//! things keep it from sounding like one:
//!
//! - **Strikes are not stretched.** They are found first and pinned to the place that the map gives them. The windows around a
//!   strike go at speed 1, and no window hears a strike that it would put in the wrong place. What lies between two strikes takes
//!   up the difference.
//! - **Every part of the spectrum is turned as a whole** (a peak with what is around it, both channels together) by the angle at
//!   which it goes on best from the window before. So a partial keeps its shape, and left and right keep their phase.
//! - **A single voice goes on in whole periods.** Every window looks up to 5 ms around for the place that is most like what was
//!   heard last. There the phases of the input still fit, and a voice does not get hollow.
//!
//! Where the speed becomes 1 the phases come back to those of the input within half a second, and from there on it is copied.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::f64::consts::{PI, TAU};
use std::ops::{Range, RangeInclusive};

use multiversion::multiversion;

/// Output frames from one place to the next.
pub const STEP: usize = 256;
const RATE: f64 = 48000.0;

/// Where every output frame is in the input, in frames.
struct Map {
    places: Vec<f64>,
}

impl Map {
    fn new(places: &[f64]) -> Map {
        // Farther out there is only silence, and the sums with frames stay exact.
        let mut last = 0.0;
        let place = |second: &f64| {
            if second.is_finite() {
                last = (second * RATE).clamp(-1e12, 1e12);
            }
            last
        };
        Map { places: places.iter().map(place).collect() }
    }

    /// The input frame that is heard at `t`, and how many of them go by there in one output frame. Outside the map its first and
    /// last speeds go on.
    fn at(&self, t: f64) -> (f64, f64) {
        match self.places.as_slice() {
            [] => (-1e12, 1.0),
            [only] => (only + t, 1.0),
            places => {
                let k = ((t / STEP as f64).max(0.0) as usize).min(places.len() - 2);
                let speed = (places[k + 1] - places[k]) / STEP as f64;
                (places[k] + (t - (k * STEP) as f64) * speed, speed)
            }
        }
    }

    /// The same without the corners between two steps, for the width of the low pass.
    fn smooth_speed(&self, t: f64) -> f64 {
        let half = STEP as f64 / 2.0;
        let k = ((t - half) / STEP as f64).floor() * STEP as f64;
        let (a, b) = (self.at(k + half * 0.5).1.abs(), self.at(k + half * 2.5).1.abs());
        a + (b - a) * ((t - half - k) / STEP as f64).clamp(0.0, 1.0)
    }
}

/// Whole pairs, and nothing in them that would spread through a sum.
fn clean(sound: &[f32]) -> Cow<'_, [f32]> {
    let is_fine = |s: &f32| s.abs() < 1e6;
    let sound = &sound[..sound.len() / 2 * 2];
    match sound.iter().all(is_fine) {
        true => sound.into(),
        false => sound.iter().map(|s| if is_fine(s) { *s } else { 0.0 }).collect(),
    }
}

/// Zero crossings of the sinc on each side, and places in the table between two of them.
const REACH: usize = 48;
const FINE: usize = 256;
/// The middle of the low pass as a share of half the rate. The edge ends where the mirror begins.
const CUTOFF: f64 = 0.94;
const KAISER: f64 = 9.0;
/// A map that jumps would ask for a filter over the whole sound.
const FASTEST: f64 = 16.0;

/// The sound at the speed of the map, higher when it is fast and deeper when it is slow, as on a record. `places[k]` is the second of
/// the input that is heard at output frame `k * STEP`; between them it goes in a straight line.
pub fn follow(sound: &[f32], places: &[f64], count: usize) -> Vec<f32> {
    let (sound, map) = (clean(sound), Map::new(places));
    let kernel = Kernel::new();
    let mut out = vec![0.0; count * 2];
    kernel.read(&sound, &map, &mut out);
    out
}

struct Kernel {
    /// For every share of a frame the weights of the frames around it, one row after the other.
    rows: Vec<f32>,
    /// One half of the same curve, from the middle outwards.
    curve: Vec<f32>,
}

impl Kernel {
    fn new() -> Kernel {
        let bessel = |x: f64| {
            let (mut sum, mut term) = (1.0, 1.0);
            for k in 1..40 {
                term *= (x / 2.0 / k as f64).powi(2);
                sum += term;
            }
            sum
        };
        let value = |x: f64| {
            let edge = 1.0 - (x / REACH as f64).powi(2);
            if edge <= 0.0 {
                return 0.0;
            }
            let angle = PI * x * CUTOFF;
            let sinc = if x == 0.0 { 1.0 } else { angle.sin() / angle };
            CUTOFF * sinc * bessel(KAISER * edge.sqrt()) / bessel(KAISER)
        };
        let mut rows = Vec::with_capacity((FINE + 1) * REACH * 2);
        for row in 0..=FINE {
            let share = row as f64 / FINE as f64;
            let weights: Vec<f64> = (0..REACH * 2).map(|n| value(n as f64 - (REACH - 1) as f64 - share)).collect();
            let sum: f64 = weights.iter().sum();
            rows.extend(weights.iter().map(|w| (w / sum) as f32));
        }
        Kernel { rows, curve: (0..=REACH * FINE + 1).map(|n| value(n as f64 / FINE as f64) as f32).collect() }
    }

    fn read(&self, sound: &[f32], map: &Map, out: &mut [f32]) {
        let length = (sound.len() / 2) as i64;
        let mut around = Vec::new();
        for (i, o) in out.chunks_exact_mut(2).enumerate() {
            let (place, speed) = (map.at(i as f64).0, map.smooth_speed(i as f64).min(FASTEST));
            let near = place.round();
            // As exact as a second in the map can say it.
            if (place - near).abs() < 1e-4 && speed < 1.0 + 1e-6 {
                if (0..length).contains(&(near as i64)) {
                    o.copy_from_slice(&sound[near as usize * 2..][..2]);
                }
                continue;
            }
            // Rounding makes 1 a little more, which must not count as fast.
            let (whole, wide) = (place.floor() as i64, if speed < 1.0 + 1e-6 { 1.0 } else { speed });
            let reach = (REACH as f64 * wide).ceil() as i64;
            if whole + reach < 0 || whole - reach >= length {
                continue;
            }
            let (from, frames) = (whole - reach + 1, reach as usize * 2);
            let part = if from >= 0 && from + frames as i64 <= length {
                &sound[from as usize * 2..][..frames * 2]
            } else {
                around.clear();
                around.resize(frames * 2, 0.0);
                cut(sound, from, &mut around);
                &around
            };
            let share = place - whole as f64;
            let heard = if wide == 1.0 {
                let row = share * FINE as f64;
                let rows = &self.rows[(row as usize).min(FINE - 1) * REACH * 2..][..REACH * 4];
                between(part, rows, row.fract() as f32)
            } else {
                squeezed(part, &self.curve, ((reach - 1) as f64 + share) as f32, FINE as f32 / wide as f32)
            };
            o.copy_from_slice(&heard);
        }
    }
}

/// Copies the frames from `from` on, with silence outside the sound.
fn cut(sound: &[f32], from: i64, into: &mut [f32]) {
    let (length, frames) = ((sound.len() / 2) as i64, (into.len() / 2) as i64);
    let (first, last) = (from.clamp(0, length), (from + frames).clamp(0, length));
    into.fill(0.0);
    if first < last {
        let at = (first - from) as usize * 2;
        let part = &sound[first as usize * 2..last as usize * 2];
        into[at..at + part.len()].copy_from_slice(part);
    }
}

/// Every lane adds up its own pairs, or the compiler may not do several at once.
const LANES: usize = 16;

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn between(part: &[f32], rows: &[f32], share: f32) -> [f32; 2] {
    let (this, next) = rows.split_at(rows.len() / 2);
    let (mut left, mut right) = ([0f32; LANES], [0f32; LANES]);
    for ((s, a), b) in part.chunks_exact(LANES * 2).zip(this.chunks_exact(LANES)).zip(next.chunks_exact(LANES)) {
        for i in 0..LANES {
            let weight = a[i] + (b[i] - a[i]) * share;
            left[i] += s[i * 2] * weight;
            right[i] += s[i * 2 + 1] * weight;
        }
    }
    [left.iter().sum(), right.iter().sum()]
}

/// Reads with the curve made wider, which is a low pass. `middle` is counted from the first frame of the part.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn squeezed(part: &[f32], curve: &[f32], middle: f32, fine: f32) -> [f32; 2] {
    let (mut left, mut right, mut sum) = (0f32, 0f32, 0f32);
    let last = curve.len() - 2;
    for (n, s) in part.chunks_exact(2).enumerate() {
        let at = (n as f32 - middle).abs() * fine;
        let i = (at as usize).min(last);
        let weight = curve[i] + (curve[i + 1] - curve[i]) * (at - i as f32).min(1.0);
        left += s[0] * weight;
        right += s[1] * weight;
        sum += weight;
    }
    [left / sum, right / sum]
}

/// A part of the spectrum with a window of its own.
struct Band {
    /// It ends here, in Hz.
    top: f64,
    /// Frames of the window, a power of two, and from one window to the next.
    size: usize,
    hop: usize,
    /// Every so many-th frame says all about the sound under `top`.
    thin: usize,
}

const BANDS: [Band; 3] = [
    Band { top: 400.0, size: 4096, hop: 1024, thin: 8 },
    Band { top: 5000.0, size: 2048, hop: 512, thin: 2 },
    Band { top: RATE, size: 1024, hop: 256, thin: 1 },
];

/// The sound at the speed of the map with the pitch that it has, for speeds from 0.1 to 10. `places` is the same as for `follow`.
/// Where the map stands still the sound goes on like a held note.
pub fn keep(sound: &[f32], places: &[f64], count: usize) -> Vec<f32> {
    let (sound, map) = (clean(sound), Map::new(places));
    let mut out = vec![0.0; count * 2];
    if sound.is_empty() || count == 0 {
        return out;
    }
    let strikes = strikes(&sound);
    let mut plain = vec![Plain::Unknown; count.div_ceil(STEP)];
    let mut rest = sound.to_vec();
    let calm: Vec<f32> = split(&mut rest.clone(), CALM).chunks(THIN * 2).flat_map(|s| [s[0], s[1]]).collect();
    let pins = pins(&strikes, &map, count);
    let path = Path { calm: &calm, map: &map, pins: &pins }.walk(count);
    for (n, band) in BANDS.iter().enumerate() {
        let part = if n + 1 < BANDS.len() { split(&mut rest, band.top) } else { std::mem::take(&mut rest) };
        let pins: Vec<Pin> = pins.iter().filter(|pin| pin.rise[n] >= HEARD).copied().collect();
        Stretch::new(&part, &path, &pins, band).run(&mut out, &mut plain);
    }
    // The sum of the bands is off by a rounding or two.
    for (into, plain) in out.chunks_mut(STEP * 2).zip(&plain).enumerate().filter_map(|(k, (into, plain))| match plain {
        Plain::Moved(by) => Some((into, (k * STEP) as i64 + by)),
        _ => None,
    }) {
        cut(&sound, plain, into);
    }
    hush(&mut out, &map, sound.len() / 2);
    out
}

/// Fades to silence where the map is outside the sound. The windows reach over its ends.
fn hush(out: &mut [f32], map: &Map, length: usize) {
    let is_in = |i: usize| (0.0..length as f64).contains(&map.at(i as f64).0);
    let count = out.len() / 2;
    // Frames to the nearest one inside, looked for from both sides.
    let mut far = vec![SOFT; count];
    let mut last = SOFT;
    for (i, far) in far.iter_mut().enumerate() {
        last = if is_in(i) { 0 } else { (last + 1).min(SOFT) };
        *far = last;
    }
    last = SOFT;
    for (far, s) in far.iter().zip(out.chunks_exact_mut(2)).rev() {
        last = if *far == 0 { 0 } else { (last + 1).min(SOFT) };
        let left = 1.0 - last.min(*far) as f32 / SOFT as f32;
        (s[0], s[1]) = (s[0] * left, s[1] * left);
    }
}

/// Whether a step of the output is the input, only moved by some frames.
#[derive(Clone, Copy, PartialEq)]
enum Plain {
    Unknown,
    Moved(i64),
    No,
}

/// The sudden start of a sound.
struct Strike {
    /// Frame of the input at which it gets loud, and the first one that can be heard of it.
    at: f64,
    begins: i64,
    /// How much louder it gets in every band, in nepers of power.
    rise: [f32; BANDS.len()],
}

/// A strike with its place in the output.
#[derive(Clone, Copy)]
struct Pin {
    input: i64,
    output: i64,
    begins: i64,
    rise: [f32; BANDS.len()],
}

impl Pin {
    /// Half of the window that goes at speed 1 around it. Only the shortest ones hear a cymbal.
    fn half(&self) -> f64 {
        let hears = |n: &usize| self.rise[*n] >= HEARD;
        BANDS[(1..BANDS.len()).find(hears).unwrap_or(1)].size as f64 / 2.0
    }

    fn whole(&self) -> f32 {
        self.rise.iter().sum()
    }
}

/// Window and step of the search for strikes.
const LOOK: usize = 512;
const LOOK_HOP: usize = 128;
/// Borders of the parts in which it gets louder, in bins of 94 Hz, and how many of the parts belong to each band.
const PARTS: [usize; 15] = [1, 2, 3, 5, 8, 12, 18, 27, 40, 54, 80, 110, 150, 190, 230];
const PARTS_OF: [Range<usize>; BANDS.len()] = [0..3, 3..9, 9..14];
/// It is compared with the loudest of these windows before: long enough for two beats of a low voice, or every one would count.
const BEFORE: RangeInclusive<usize> = 4..=12;
/// A strike makes a band this much louder on the mean of its parts, 1 being 4.3 dB. More than `MOST` in one part counts no more.
const RISE: f32 = 1.1;
const MOST: f32 = 3.0;
/// So much of a strike in one band can be heard in the others.
const HEARD: f32 = 0.3;

fn strikes(sound: &[f32]) -> Vec<Strike> {
    let frames = sound.len() / 2;
    let fft = Fft::new(LOOK);
    let window = hann(LOOK);
    let (mut z, mut spare) = (Spectrum::new(LOOK), Spectrum::new(LOOK));
    let mut around = vec![0.0; LOOK * 2];
    let count = frames / LOOK_HOP + 2;
    let mut power = vec![[0f32; PARTS.len() - 1]; count];
    for (n, power) in power.iter_mut().enumerate() {
        cut(sound, (n * LOOK_HOP) as i64 - LOOK as i64 / 2, &mut around);
        load(&around, &window, 1, &mut z);
        fft.run(&mut z, &mut spare);
        for (part, power) in power.iter_mut().enumerate() {
            let sum = (PARTS[part]..PARTS[part + 1]).map(|k| z.power(k)).sum::<f32>();
            *power = sum / (PARTS[part + 1] - PARTS[part]) as f32;
        }
    }
    // 70 dB under the loudest part nothing strikes.
    let floor = power.iter().flatten().fold(0f32, |a, b| a.max(*b)) * 1e-7 + 1e-12;
    let logs: Vec<_> = power.iter().map(|power| power.map(|p| (p + floor).ln())).collect();
    let rises: Vec<[f32; BANDS.len()]> = (0..count)
        .map(|n| {
            PARTS_OF.map(|parts| {
                let share = parts.len() as f32;
                let rise = |part: usize| {
                    let before = BEFORE.map(|back| if n >= back { logs[n - back][part] } else { floor.ln() });
                    (logs[n][part] - before.fold(f32::MIN, f32::max)).clamp(0.0, MOST)
                };
                parts.map(rise).sum::<f32>() / share
            })
        })
        .collect();
    let whole = |n: usize| rises[n].iter().sum::<f32>();
    let mut found: Vec<Strike> = Vec::new();
    for n in 0..count {
        if rises[n].iter().all(|rise| *rise < RISE) {
            continue;
        }
        let near = n.saturating_sub(5)..(n + 6).min(count);
        if near.clone().any(|m| whole(m) > whole(n) || (whole(m) == whole(n) && m < n)) {
            continue;
        }
        let mut rise = [0f32; BANDS.len()];
        for m in near {
            rise.iter_mut().zip(&rises[m]).for_each(|(a, b)| *a = a.max(*b));
        }
        let at = attack(sound, (n * LOOK_HOP) as i64, rise[1].max(rise[2]) < RISE);
        found.push(Strike { at: at as f64, begins: beginning(sound, at), rise });
    }
    found
}

/// The frame near `n` at which it gets loud.
fn attack(sound: &[f32], n: i64, is_low: bool) -> i64 {
    /// It is compared with what was before for so long, a beat of a low voice, and looked for from here to there.
    const PAST: usize = 576;
    const FROM: usize = 384;
    const TO: usize = 320;
    let mut around = vec![0.0; (PAST + FROM + TO) * 2];
    let start = n - (PAST + FROM) as i64;
    cut(sound, start, &mut around);
    let mut last = [around[0], around[1]];
    let width = if is_low { 96 } else { 16 };
    let (mut sum, mut powers) = (0f64, VecDeque::from(vec![0f64; width]));
    // The steps from frame to frame show a stroke over a loud bass.
    let loud = around.chunks_exact(2).map(|s| {
        let by = if is_low { [s[0], s[1]] } else { [s[0] - last[0], s[1] - last[1]] };
        last = [s[0], s[1]];
        let power = (by[0] * by[0] + by[1] * by[1]) as f64;
        sum += power - powers.pop_front().unwrap_or(0.0);
        powers.push_back(power);
        sum.max(0.0) as f32
    });
    let loud: Vec<f32> = loud.collect();
    let most = |part: &[f32]| part.iter().fold(0f32, |a, b| a.max(*b));
    let floor = most(&loud) * 0.02 + 1e-12;
    // A block at a time, because the way back below finds the frame.
    let better = |a: (f32, usize), i: usize| {
        let by = loud[i] / (most(&loud[i - PAST..i - width * 2]) + floor);
        if by > a.0 {
            (by, i)
        } else {
            a
        }
    };
    let (_, best) = (PAST..loud.len()).step_by(4).fold((0.0, PAST + FROM), better);
    let before = most(&loud[best - PAST..best - width * 2]);
    let edge = before + (loud[best] - before) * 0.15;
    let first = (best - width * 2..best).find(|i| loud[*i] > edge).unwrap_or(best);
    start + first as i64
}

/// The first frame of the strike that gets loud at `at`. A string that is plucked swells for some milliseconds.
fn beginning(sound: &[f32], at: i64) -> i64 {
    /// It is looked for from here on, in power over so many frames, against so many frames before.
    const FROM: usize = 288;
    const OVER: usize = 96;
    const PAST: usize = 576;
    /// So much louder than before is a beginning.
    const MORE: f32 = 1.5;
    let mut around = vec![0.0; (PAST + OVER + FROM) * 2];
    let start = at - (PAST + OVER + FROM) as i64;
    cut(sound, start, &mut around);
    let end = around.len() / 2;
    let first = |steps: bool| {
        let power = |i: usize| {
            let by = |k: usize| around[i * 2 + k] - if steps { around[i * 2 - 2 + k] } else { 0.0 };
            by(0) * by(0) + by(1) * by(1)
        };
        let loud = |i: usize| (i + 1 - OVER..=i).map(power).sum::<f32>();
        let before = (OVER..PAST + OVER).step_by(4).map(loud).fold(0f32, f32::max);
        let edge = before * MORE + 1e-9;
        (PAST + OVER..end).rev().take_while(|i| loud(*i) > edge).last().unwrap_or(end)
    };
    start + first(false).min(first(true)) as i64
}

/// Of two strikes closer than this in the input or the output only the stronger one is held: some window has to hear what lies
/// between them.
const CLOSE: [i64; 2] = [1440, 1200];

/// Where the strikes are heard. A map that goes back and forth plays one several times; backwards nothing strikes.
fn pins(strikes: &[Strike], map: &Map, count: usize) -> Vec<Pin> {
    let mut pins: Vec<Pin> = Vec::new();
    for k in 0..count.div_ceil(STEP) + 16 {
        let from = (k * STEP) as f64;
        // The end is the same number as the next beginning, or a strike could fall between them.
        let ((a, speed), b) = (map.at(from), map.at(from + STEP as f64).0);
        if speed < 1e-3 {
            continue;
        }
        let first = strikes.partition_point(|strike| strike.at < a);
        for strike in strikes[first..].iter().take_while(|strike| strike.at < b) {
            let output = (from + (strike.at - a) / speed).round() as i64;
            let pin = Pin { input: strike.at as i64, output, begins: strike.begins, rise: strike.rise };
            match pins.last_mut() {
                Some(last) if (pin.input - last.input).abs() < CLOSE[0] || output - last.output < CLOSE[1] => {
                    if pin.whole() > last.whole() {
                        *last = pin;
                    }
                }
                _ => pins.push(pin),
            }
        }
    }
    pins
}

/// Takes what is under `top` Hz out of the sound, and gives it back.
fn split(sound: &mut [f32], top: f64) -> Vec<f32> {
    // The filter is as long as its edge has to be steep: half of the frequency.
    let half = ((RATE / top * 4.0) as usize).clamp(16, 1024);
    let size = (half * 8).next_power_of_two();
    let mut weights = vec![0.0; size * 2];
    let mut sum = 0.0;
    for n in 0..=half * 2 {
        let x = n as f64 - half as f64;
        let angle = TAU * top / RATE * x;
        let sinc = if x == 0.0 { 1.0 } else { angle.sin() / angle };
        let w = sinc * (0.5 + 0.5 * (PI * x / (half + 1) as f64).cos());
        weights[(n + size - half) % size * 2] = w as f32;
        sum += w;
    }
    let fft = Fft::new(size);
    let (mut filter, mut z, mut spare) = (Spectrum::new(size), Spectrum::new(size), Spectrum::new(size));
    let ones = vec![1.0; size];
    load(&weights, &ones, 1, &mut filter);
    fft.run(&mut filter, &mut spare);
    // An even filter has a real spectrum.
    let scale = 1.0 / sum as f32 / size as f32;
    let gains: Vec<f32> = filter.re.iter().map(|g| g * scale).collect();

    let room = size - half * 2;
    let mut low = vec![0.0; sound.len()];
    let mut around = vec![0.0; size * 2];
    for (n, into) in low.chunks_mut(room * 2).enumerate() {
        cut(sound, (n * room) as i64 - half as i64, &mut around);
        load(&around, &ones, 1, &mut z);
        fft.run(&mut z, &mut spare);
        for ((re, im), g) in z.re.iter_mut().zip(&mut z.im).zip(&gains) {
            (*re, *im) = (*re * g, *im * g);
        }
        fft.back(&mut z, &mut spare);
        for (s, (re, im)) in into.chunks_exact_mut(2).zip(z.re[half..].iter().zip(&z.im[half..])) {
            (s[0], s[1]) = (*re, *im);
        }
    }
    sound.iter_mut().zip(&low).for_each(|(s, low)| *s -= low);
    low
}

/// A strike may be this far off in a window, in frames. Otherwise the window does not hear it.
const OFF: i64 = 48;
/// The window ends this far before a strike that it may not hear, over so many frames.
const SOFT: i64 = 144;
/// How long a strike lasts that is over for a window.
const STRUCK: i64 = 240;
/// Its phases are taken from the input from here on, as a share of half a window before it.
const FRESH: f64 = 0.6;
/// A part of the spectrum that a strike makes this much louder in power begins anew with it. The others go on.
const NEW: f32 = 2.0;
/// Frames in which the sound comes back to the place of the map after a strike, at least.
const BACK: f64 = 4800.0;

/// The sound in which the windows look for a place that goes on well: under so many Hz, and every so many-th frame of it.
const CALM: f64 = 4000.0;
const THIN: usize = 4;
/// How far they look, in thin frames, and how much they compare: two periods of a low voice.
const AWAY: i64 = 60;
const ALIKE: usize = 256;
/// What the farthest place must be better by.
const FAR: f32 = 0.05;
/// From here on up to 1 two places are so much alike that it is one voice, and its phases are brought back to those of the input.
const ONE_VOICE: f32 = 0.85;
const PULL: f32 = 0.25;
/// By no more than this share of the frequency, which is 6 cents.
const DETUNED: f32 = 0.0035;
/// The same where the speed becomes 1 again and the input itself can take over soon: a share of the frequency, and at least so
/// many Hz.
const HOME: [f32; 2] = [0.006, 1.5];

/// Every so many frames of the output a place is chosen.
const PACE: usize = 256;
/// Half of the longest window.
const WIDE: i64 = 2048;

/// Finds where the windows hear the input. All bands go the same way, or a sound in two of them would fall apart.
struct Path<'a> {
    calm: &'a [f32],
    map: &'a Map,
    pins: &'a [Pin],
}

#[derive(Clone, Copy)]
struct Place {
    /// The input frame.
    at: i64,
    /// 1 where it is one voice, 0 where the place follows only from the map.
    trust: f32,
    is_at_speed_one: bool,
}

impl Path<'_> {
    fn walk(&self, count: usize) -> Vec<Place> {
        let mut off = 0;
        // What rounding took from the last place that was found, or the pitch would be off by it.
        let mut lost = 0.0;
        let one = |n: usize| {
            let t = (n * PACE) as i64;
            let is_at_speed_one = self.is_at_speed_one(t);
            let (mut at, is_held) = self.held(t);
            let mut trust = 0.0;
            if n > 0 && !is_held && !is_at_speed_one {
                if n % 2 == 1 {
                    at = t + off;
                } else {
                    let back = PACE as i64;
                    let (by, alike) = self.alike(t + off - back, at - back);
                    let by = by + lost;
                    lost = by - by.round();
                    let by = by.round() as i64;
                    trust = ((alike - ONE_VOICE) / (1.0 - ONE_VOICE)).clamp(0.0, 1.0);
                    at += by;
                    let next = self.pins.partition_point(|pin| pin.output <= t);
                    if let Some(pin) = self.pins.get(next).filter(|pin| at > pin.begins - SOFT && at - by <= pin.begins - SOFT) {
                        at = pin.begins - SOFT;
                    }
                    if let Some(pin) = next.checked_sub(1).map(|n| &self.pins[n]).filter(|pin| at < pin.input + STRUCK) {
                        at = at.max((at - by).min(pin.input + STRUCK));
                    }
                }
            }
            off = at - t;
            Place { at, trust, is_at_speed_one }
        };
        (0..(count + WIDE as usize) / PACE + 1).map(one).collect()
    }

    fn is_at_speed_one(&self, t: i64) -> bool {
        let [a, b, c] = [t - WIDE, t, t + WIDE].map(|t| self.map.at(t as f64).0 - t as f64);
        (a - b).abs() < 1e-3 && (c - b).abs() < 1e-3
    }

    /// The input frame for `t` in the output by the strikes alone, and whether one of them holds it there.
    fn held(&self, t: i64) -> (i64, bool) {
        let next = self.pins.partition_point(|pin| pin.output <= t);
        let (last, next) = (next.checked_sub(1).map(|n| self.pins[n]), self.pins.get(next).copied());
        let place = |t: f64| self.map.at(t).0;
        let [behind, ahead] = [last, next].map(|pin| pin.map_or(0.0, |pin| pin.half()));
        // How far the pinned windows reach, if two strikes are close.
        let room = match (last, next) {
            (Some(a), Some(b)) => (((b.output - a.output).min((b.input - a.input).max(0))) as f64 / (ahead + behind)).min(1.0),
            _ => 1.0,
        };
        let (ahead, behind) = (ahead * room, behind * room);
        let now = t as f64;
        let after = last.map(|pin| (pin, now - pin.output as f64));
        let until = next.map(|pin| (pin, pin.output as f64 - now));
        match (after, until) {
            (Some((pin, by)), _) if by <= behind => (pin.input + t - pin.output, true),
            (_, Some((pin, by))) if by < ahead => (pin.input + t - pin.output, true),
            _ => {
                let gap = |end: f64, by: f64| by - (place(end) - end);
                let off = [
                    after.map(|(pin, by)| (gap(pin.output as f64 + behind, (pin.input - pin.output) as f64), by - behind)),
                    until.map(|(pin, by)| (gap(pin.output as f64 - ahead, (pin.input - pin.output) as f64), by - ahead)),
                ];
                let speed = self.map.at(now).1.abs().max(0.05);
                let span = |off: f64| (off.abs() * 2.0 / speed).max(BACK);
                let by = match off {
                    [Some((a, from)), Some((b, to))] if from + to < span(a) + span(b) => a + (b - a) * from / (from + to),
                    _ => off.iter().flatten().map(|(off, far)| off * (1.0 - far / span(*off)).max(0.0)).sum(),
                };
                // A half would go up and down with the last digit.
                ((place(now) - now + by + 1e-4).round() as i64 + t, false)
            }
        }
    }

    /// Looks around `place` for what is most like the sound around `gone`. Gives how far it is away and how much it is alike.
    fn alike(&self, gone: i64, place: i64) -> (f64, f32) {
        let thin = |frame: i64| frame.div_euclid(THIN as i64);
        let mut old = [0f32; ALIKE * 2];
        let mut new = [0f32; (ALIKE + AWAY as usize * 2) * 2];
        // The part of a frame that is lost by `thin` moves both.
        let rest = gone.rem_euclid(THIN as i64);
        cut(self.calm, thin(gone) - ALIKE as i64 / 2, &mut old);
        let first = thin(place - rest + THIN as i64 / 2);
        cut(self.calm, first - ALIKE as i64 / 2 - AWAY, &mut new);
        let whole: f32 = old.iter().map(|s| s * s).sum();
        if whole < 1e-9 {
            return (0.0, 0.0);
        }
        let mut power: f32 = new[..ALIKE * 2].iter().map(|s| s * s).sum();
        let mut marks = [0f32; AWAY as usize * 2 + 1];
        let mut like = marks;
        for (n, (mark, like)) in marks.iter_mut().zip(&mut like).enumerate() {
            let part = &new[n * 2..][..ALIKE * 2];
            *like = dot(&old, part) / (whole * power).sqrt().max(1e-9);
            let far = (n as f32 - AWAY as f32) / AWAY as f32;
            *mark = *like - FAR * far * far;
            if let Some(add) = new.get((n + ALIKE) * 2..(n + ALIKE) * 2 + 2) {
                power = (power + add[0] * add[0] + add[1] * add[1] - part[0] * part[0] - part[1] * part[1]).max(0.0);
            }
        }
        let best = (0..marks.len()).fold(0, |a, b| if marks[b] > marks[a] { b } else { a });
        // Between the thin frames the likeness is a parabola.
        let bend = if best > 0 && best + 1 < like.len() {
            let (a, b, c) = (like[best - 1], like[best], like[best + 1]);
            if a + c < b * 2.0 {
                ((a - c) / (a - b * 2.0 + c) / 2.0).clamp(-0.5, 0.5)
            } else {
                0.0
            }
        } else {
            0.0
        };
        let by = ((first + best as i64 - AWAY) * THIN as i64 + rest - place) as f64 + (bend * THIN as f32) as f64;
        (by, like[best])
    }
}

/// Where strikes leave less than this share of the windows the sound gets quieter, instead of their rests being blown up.
const LEAST: f32 = 0.4;

struct Stretch<'a> {
    sound: &'a [f32],
    path: &'a [Place],
    pins: &'a [Pin],
    hop: i64,
    half: i64,
    /// The bins that the band has anything in.
    bins: Range<usize>,
    window: Vec<f32>,
    thin: usize,
    /// For the way in, with the thin frames, and for the way out with all.
    fft: Fft,
    fft_back: Fft,
    spare: Spectrum,
    wide: Spectrum,
    wide_spare: Spectrum,
    around: Vec<f32>,
    gate: Vec<f32>,
}

/// Where a window hears the input.
#[derive(Clone, Copy, PartialEq)]
struct Window {
    middle: i64,
    /// The strikes that it must not hear, before and after.
    after: Option<i64>,
    until: Option<i64>,
}

impl<'a> Stretch<'a> {
    fn new(sound: &'a [f32], path: &'a [Place], pins: &'a [Pin], band: &Band) -> Stretch<'a> {
        let size = band.size;
        let below = BANDS.iter().map(|other| other.top).filter(|top| *top < band.top).fold(0.0, f64::max);
        let bin = |hz: f64| (hz * size as f64 / RATE) as usize;
        Stretch {
            sound,
            path,
            pins,
            hop: band.hop as i64,
            half: size as i64 / 2,
            bins: bin(below * 0.4).max(1)..(bin(band.top * 1.6) + 4).min(size / band.thin / 2),
            window: hann(size),
            thin: band.thin,
            fft: Fft::new(size / band.thin),
            fft_back: Fft::new(size),
            spare: Spectrum::new(size / band.thin),
            wide: Spectrum::new(size),
            wide_spare: Spectrum::new(size),
            around: vec![0.0; size * 2],
            gate: vec![1.0; size],
        }
    }

    fn run(mut self, out: &mut [f32], plain: &mut [Plain]) {
        let (size, half, hop) = (self.half as usize * 2, self.half, self.hop);
        let count = (out.len() / 2) as i64;
        let [mut now, mut before, mut last] = [(); 3].map(|_| Spectrum::new(size / self.thin));
        let mut sum = vec![0f32; size * 2];
        // How much of the windows is heard at every frame, and how much it would be without strikes.
        let mut weight = vec![[0f32; 2]; size];
        let mut energy = vec![0f32; size / self.thin / 2 + 1];
        // The change that a strike makes in every bin, for the strike whose number it is.
        let mut change: (usize, Vec<bool>) = (usize::MAX, Vec::new());
        // The window before, if it was only copied.
        let mut copied: Option<Window> = None;
        for t in (0..count + half).step_by(hop as usize) {
            let next = self.pins.partition_point(|pin| pin.output <= t);
            let place = self.path[t as usize / PACE];
            let middle = place.at;
            // The nearest strikes on both sides that would come at the wrong time.
            let is_near = |pin: &&Pin| (pin.input - middle).abs() < half;
            let is_wrong = |pin: &&Pin| (t + pin.input - middle - pin.output).abs() > OFF;
            let (past, coming) = self.pins.split_at(next);
            let after = past.iter().rev().take_while(is_near).find(is_wrong).map(|pin| pin.input);
            let until = coming.iter().take_while(is_near).find(is_wrong).map(|pin| pin.begins);
            let window = Window { middle, after, until };
            let is_whole = window.after.is_none() && window.until.is_none();
            let is_same = copied.is_some_and(|last| last.middle + hop == window.middle);
            if is_whole && (is_same || t == 0) {
                copied = Some(window);
                self.copy(window, &mut sum, &mut weight);
            } else {
                if let Some(copied) = copied.take() {
                    self.hear(copied, &mut last);
                }
                let fresh = [next.wrapping_sub(1), next].into_iter().find(|n| {
                    let near = self.pins.get(*n).map(|pin| t - pin.output);
                    near.is_some_and(|by| by >= -(half as f64 * FRESH) as i64 && by < half && window.middle - self.pins[*n].input == by)
                });
                if let Some(n) = fresh.filter(|n| change.0 != *n) {
                    change = (n, self.change(n));
                }
                self.hear(Window { middle: window.middle - hop, ..window }, &mut before);
                // The last one, because its gate is needed below.
                self.hear(window, &mut now);
                let is_still = self.turn(&mut now, &before, &last, &mut energy, fresh.map(|_| change.1.as_slice()), place);
                if is_still && is_whole {
                    copied = Some(window);
                    self.copy(window, &mut sum, &mut weight);
                } else {
                    std::mem::swap(&mut now, &mut last);
                    self.sound_of(&last);
                    add(&self.wide, self.thin as f32 / size as f32, &self.window, &self.gate, &mut sum, &mut weight);
                }
            }
            let state = copied.map_or(Plain::No, |window| Plain::Moved(window.middle - t));
            let steps = ((t - half).max(0) as usize / STEP).min(plain.len())..((t + half) as usize).div_ceil(STEP).min(plain.len());
            for plain in &mut plain[steps] {
                *plain = if *plain == Plain::Unknown || *plain == state { state } else { Plain::No };
            }
            // Nothing after this window reaches the first `hop` frames any more.
            for i in 0..hop {
                let (at, i) = (t - half + i, i as usize);
                if (0..count).contains(&at) {
                    let share = 1.0 / weight[i][0].max(weight[i][1] * LEAST).max(1e-3);
                    out[at as usize * 2] += sum[i * 2] * share;
                    out[at as usize * 2 + 1] += sum[i * 2 + 1] * share;
                }
            }
            sum.copy_within(hop as usize * 2.., 0);
            weight.copy_within((hop as usize).., 0);
            sum[(size - hop as usize) * 2..].fill(0.0);
            weight[size - hop as usize..].fill([0.0; 2]);
        }
    }

    /// The spectrum of a window. Leaves in `gate` how much of every frame it hears.
    fn hear(&mut self, window: Window, z: &mut Spectrum) {
        let from = window.middle - self.half;
        cut(self.sound, from, &mut self.around);
        self.gate.fill(1.0);
        let size = self.gate.len() as i64;
        let ramp = |far: i64| 0.5 - 0.5 * (std::f32::consts::PI * (far as f32 / SOFT as f32).clamp(0.0, 1.0)).cos();
        if let Some(after) = window.after {
            for i in 0..(after + STRUCK + SOFT - from).clamp(0, size) {
                self.gate[i as usize] *= ramp(from + i - after - STRUCK);
            }
        }
        if let Some(until) = window.until {
            for i in (until - SOFT - from).clamp(0, size)..size {
                self.gate[i as usize] *= ramp(until - from - i);
            }
        }
        if window.after.is_some() || window.until.is_some() {
            for (s, gate) in self.around.chunks_exact_mut(2).zip(&self.gate) {
                (s[0], s[1]) = (s[0] * gate, s[1] * gate);
            }
        }
        load(&self.around, &self.window, self.thin, z);
        self.fft.run(z, &mut self.spare);
    }

    /// Leaves in `wide` what the spectrum sounds like, times the size of the window.
    fn sound_of(&mut self, z: &Spectrum) {
        let (few, all, end) = (z.re.len(), self.window.len(), self.bins.end);
        for (to, from) in [(&mut self.wide.re, &z.re), (&mut self.wide.im, &z.im)] {
            to[..end].copy_from_slice(&from[..end]);
            to[end..=all - end].fill(0.0);
            to[all - end + 1..].copy_from_slice(&from[few - end + 1..]);
        }
        self.fft_back.back(&mut self.wide, &mut self.wide_spare);
    }

    /// Which bins get louder with a strike.
    fn change(&mut self, n: usize) -> Vec<bool> {
        let at = self.pins[n].input;
        let [mut old, mut new] = [(); 2].map(|_| Spectrum::new(self.window.len() / self.thin));
        self.hear(Window { middle: at - self.half, after: None, until: None }, &mut old);
        self.hear(Window { middle: at + self.half / 2, after: None, until: None }, &mut new);
        let near = |z: &Spectrum, k: usize| (k.max(2) - 1..k + 2).map(|k| z.power(k)).sum::<f32>();
        (0..self.bins.end.min(new.re.len() / 2 - 1)).map(|k| near(&new, k) > near(&old, k) * NEW).collect()
    }

    /// Turns every part of the spectrum to where the last window lets it go on. `true` if nothing had to be turned.
    fn turn(
        &self,
        now: &mut Spectrum,
        before: &Spectrum,
        last: &Spectrum,
        energy: &mut [f32],
        change: Option<&[bool]>,
        place: Place,
    ) -> bool {
        let bins = self.bins.clone();
        now.powers(energy);
        // 50 dB under the rest nobody hears a phase that jumps.
        let hushed = energy[bins.clone()].iter().sum::<f32>() * 1e-5;
        let mut is_still = true;
        let mut from = bins.start;
        while from < bins.end {
            // From here up to the peak, and down to the next low.
            let mut peak = from;
            while peak + 1 < bins.end && energy[peak + 1] >= energy[peak] {
                peak += 1;
            }
            let mut to = peak + 1;
            while to < bins.end && (energy[to] <= energy[to - 1] || to < peak + 2) {
                to += 1;
            }
            let is_new = change.is_some_and(|change| {
                let new: f32 = (from..to).filter(|k| change.get(*k) == Some(&true)).map(|k| energy[k]).sum();
                new * 2.0 > energy[from..to].iter().sum()
            });
            let (mut re, mut im, both) = if is_new { (1.0, 0.0, 1.0) } else { last.against(before, from..to) };
            let length = (re * re + im * im).sqrt();
            (re, im) = if length > 1e-30 { (re / length, im / length) } else { (1.0, 0.0) };
            if place.is_at_speed_one {
                // At speed 1 the phases of the input are the right ones. They come back slowly enough not to be heard as a change of
                // pitch.
                let hz = peak as f32 * RATE as f32 / self.window.len() as f32;
                let most = std::f32::consts::TAU * (hz * HOME[0]).max(HOME[1]) * self.hop as f32 / RATE as f32;
                let angle = im.atan2(re);
                let left = angle - angle.clamp(-most, most);
                (im, re) = left.sin_cos();
            } else if place.trust > 0.0 {
                let angle = im.atan2(re);
                // The turn in one frame: places are whole frames, so that much is always left.
                let free = std::f32::consts::TAU * peak as f32 / self.window.len() as f32;
                let most = free * self.hop as f32 * DETUNED;
                let left = angle - ((angle - angle.clamp(-free, free)) * PULL).clamp(-most, most) * place.trust;
                (im, re) = left.sin_cos();
            }
            is_still &= im == 0.0 && re > 0.0 || energy[from..to].iter().sum::<f32>() < hushed;
            // Windows that do not go on from each other add up to less than one sound. The numbers are for a hop of a quarter.
            let alike = (length / both.max(1e-30)).min(1.0);
            let gain = (2.25 / (1.094 + 1.062 * alike + 0.094 * alike * alike)).sqrt();
            now.turn(from..to, re * gain, im * gain);
            from = to;
        }
        is_still
    }

    /// Adds a window as it is.
    fn copy(&mut self, window: Window, sum: &mut [f32], weight: &mut [[f32; 2]]) {
        cut(self.sound, window.middle - self.half, &mut self.around);
        for (((sum, weight), s), w) in sum.chunks_exact_mut(2).zip(weight).zip(self.around.chunks_exact(2)).zip(&self.window) {
            let w = w * w;
            sum[0] += s[0] * w;
            sum[1] += s[1] * w;
            (weight[0], weight[1]) = (weight[0] + w, weight[1] + w);
        }
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut sums = [0f32; LANES];
    for (a, b) in a.chunks_exact(LANES).zip(b.chunks_exact(LANES)) {
        for i in 0..LANES {
            sums[i] += a[i] * b[i];
        }
    }
    sums.iter().sum()
}

fn add(z: &Spectrum, scale: f32, window: &[f32], gate: &[f32], sum: &mut [f32], weight: &mut [[f32; 2]]) {
    for (i, sum) in sum.chunks_exact_mut(2).enumerate() {
        let w = window[i];
        sum[0] += z.re[i] * w * scale;
        sum[1] += z.im[i] * w * scale;
        weight[i] = [weight[i][0] + w * w * gate[i], weight[i][1] + w * w];
    }
}

fn hann(size: usize) -> Vec<f32> {
    (0..size).map(|n| (0.5 - 0.5 * (TAU * n as f64 / size as f64).cos()) as f32).collect()
}

/// A spectrum of both channels: left is the real part of the sound and right the imaginary one. Turning a frequency by an angle in
/// both channels then turns its bin by it, and the bin of the negative frequency back.
struct Spectrum {
    re: Vec<f32>,
    im: Vec<f32>,
}

impl Spectrum {
    fn new(size: usize) -> Spectrum {
        Spectrum { re: vec![0.0; size], im: vec![0.0; size] }
    }

    fn power(&self, k: usize) -> f32 {
        let m = self.re.len() - k;
        self.re[k] * self.re[k] + self.im[k] * self.im[k] + self.re[m] * self.re[m] + self.im[m] * self.im[m]
    }

    fn powers(&self, energy: &mut [f32]) {
        let n = self.re.len();
        energy[0] = 0.0;
        let up = energy[1..n / 2].iter_mut().zip(self.re[1..n / 2].iter().zip(&self.im[1..n / 2]));
        for ((e, (a, b)), (c, d)) in up.zip(self.re[n / 2 + 1..].iter().zip(&self.im[n / 2 + 1..]).rev()) {
            *e = a * a + b * b + c * c + d * d;
        }
    }

    /// The sum of this times the other turned back, over some bins and both channels: its angle is the one between them.
    fn against(&self, other: &Spectrum, bins: Range<usize>) -> (f32, f32, f32) {
        let n = self.re.len();
        let (mut re, mut im, mut this, mut that) = (0.0, 0.0, 0.0, 0.0);
        for k in bins {
            let m = n - k;
            re += self.re[k] * other.re[k] + self.im[k] * other.im[k] + self.re[m] * other.re[m] + self.im[m] * other.im[m];
            im += self.im[k] * other.re[k] - self.re[k] * other.im[k] - self.im[m] * other.re[m] + self.re[m] * other.im[m];
            this += self.power(k);
            that += other.power(k);
        }
        (re, im, (this * that).sqrt())
    }

    fn turn(&mut self, bins: Range<usize>, re: f32, im: f32) {
        let n = self.re.len();
        for k in bins {
            let m = n - k;
            (self.re[k], self.im[k]) = (self.re[k] * re - self.im[k] * im, self.im[k] * re + self.re[k] * im);
            (self.re[m], self.im[m]) = (self.re[m] * re + self.im[m] * im, self.im[m] * re - self.re[m] * im);
        }
    }
}

/// Puts every `thin`-th frame of the sound under a window, both channels as one complex number.
fn load(sound: &[f32], window: &[f32], thin: usize, z: &mut Spectrum) {
    for (((re, im), s), w) in z.re.iter_mut().zip(&mut z.im).zip(sound.chunks_exact(2).step_by(thin)).zip(window.iter().step_by(thin)) {
        (*re, *im) = (s[0] * w, s[1] * w);
    }
}

/// The Fourier transform after Stockham, four at a time, so that nothing has to be put in order at the end.
struct Fft {
    /// For every pass three factors for each group, real and imaginary parts one after the other.
    passes: Vec<Vec<f32>>,
}

/// In rows up to this long there are several groups in one register, and every frame has factors of its own.
const SHORT: usize = 4;
const SIDE: usize = 16;

impl Fft {
    /// `size` is a power of two from 64 on.
    fn new(size: usize) -> Fft {
        let mut passes = Vec::new();
        let mut stride = 1;
        while stride * 4 <= size {
            let n = size / stride;
            let angles = |k: usize| (0..n / 4).map(move |p| (-TAU * (p * k) as f64 / n as f64).sin_cos());
            let factors = (1..4).flat_map(|k| angles(k).map(|a| a.1 as f32).chain(angles(k).map(|a| a.0 as f32)));
            let times = if stride <= SHORT { stride } else { 1 };
            passes.push(factors.flat_map(|f| std::iter::repeat_n(f, times)).collect());
            stride *= 4;
        }
        Fft { passes }
    }

    fn run(&self, z: &mut Spectrum, spare: &mut Spectrum) {
        let size = z.re.len();
        let mut stride = 1;
        for factors in &self.passes {
            let pass = if stride <= SHORT { short_rows } else { long_rows };
            pass(factors, stride, &z.re, &z.im, &mut spare.re, &mut spare.im);
            std::mem::swap(z, spare);
            stride *= 4;
        }
        if stride < size {
            for part in [&mut z.re, &mut z.im] {
                let (first, second) = part.split_at_mut(stride);
                for (a, b) in first.iter_mut().zip(second) {
                    (*a, *b) = (*a + *b, *a - *b);
                }
            }
        }
    }

    /// The way back, without dividing by the size.
    fn back(&self, z: &mut Spectrum, spare: &mut Spectrum) {
        std::mem::swap(&mut z.re, &mut z.im);
        self.run(z, spare);
        std::mem::swap(&mut z.re, &mut z.im);
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn short_rows(factors: &[f32], stride: usize, re: &[f32], im: &[f32], to_re: &mut [f32], to_im: &mut [f32]) {
    let quarter = re.len() / 4;
    for n in (0..quarter).step_by(SIDE) {
        let (mut r, mut j, mut w) = ([[0f32; SIDE]; 4], [[0f32; SIDE]; 4], [[0f32; SIDE]; 6]);
        for k in 0..4 {
            r[k].copy_from_slice(&re[k * quarter + n..][..SIDE]);
            j[k].copy_from_slice(&im[k * quarter + n..][..SIDE]);
        }
        for k in 0..6 {
            w[k].copy_from_slice(&factors[k * quarter + n..][..SIDE]);
        }
        let (mut a, mut b) = ([[0f32; SIDE]; 4], [[0f32; SIDE]; 4]);
        for i in 0..SIDE {
            let w = [w[0][i], w[1][i], w[2][i], w[3][i], w[4][i], w[5][i]];
            let (x, y) = four([r[0][i], r[1][i], r[2][i], r[3][i]], [j[0][i], j[1][i], j[2][i], j[3][i]], w);
            (a[0][i], a[1][i], a[2][i], a[3][i]) = (x[0], x[1], x[2], x[3]);
            (b[0][i], b[1][i], b[2][i], b[3][i]) = (y[0], y[1], y[2], y[3]);
        }
        for (parts, to) in [(&a, &mut to_re[n * 4..][..SIDE * 4]), (&b, &mut to_im[n * 4..][..SIDE * 4])] {
            // Lengths that the compiler knows.
            if stride == 1 {
                for i in 0..SIDE {
                    for k in 0..4 {
                        to[i * 4 + k] = parts[k][i];
                    }
                }
            } else {
                for i in 0..SIDE / SHORT {
                    for k in 0..4 {
                        to[(i * 4 + k) * SHORT..][..SHORT].copy_from_slice(&parts[k][i * SHORT..][..SHORT]);
                    }
                }
            }
        }
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn long_rows(factors: &[f32], stride: usize, re: &[f32], im: &[f32], to_re: &mut [f32], to_im: &mut [f32]) {
    let quarter = re.len() / 4;
    let groups = quarter / stride;
    for (p, (to_re, to_im)) in to_re.chunks_exact_mut(stride * 4).zip(to_im.chunks_exact_mut(stride * 4)).enumerate() {
        let w = [0, 1, 2, 3, 4, 5].map(|k| factors[k * groups + p]);
        let [r0, r1, r2, r3] = [0, 1, 2, 3].map(|k| &re[p * stride + k * quarter..][..stride]);
        let [j0, j1, j2, j3] = [0, 1, 2, 3].map(|k| &im[p * stride + k * quarter..][..stride]);
        let (a0, rest) = to_re.split_at_mut(stride);
        let (a1, rest) = rest.split_at_mut(stride);
        let (a2, a3) = rest.split_at_mut(stride);
        let (b0, rest) = to_im.split_at_mut(stride);
        let (b1, rest) = rest.split_at_mut(stride);
        let (b2, b3) = rest.split_at_mut(stride);
        let (a3, b3) = (&mut a3[..stride], &mut b3[..stride]);
        for i in 0..stride {
            let (x, y) = four([r0[i], r1[i], r2[i], r3[i]], [j0[i], j1[i], j2[i], j3[i]], w);
            (a0[i], a1[i], a2[i], a3[i]) = (x[0], x[1], x[2], x[3]);
            (b0[i], b1[i], b2[i], b3[i]) = (y[0], y[1], y[2], y[3]);
        }
    }
}

/// The transform of four numbers, turned by the factors.
#[inline(always)]
fn four(r: [f32; 4], j: [f32; 4], w: [f32; 6]) -> ([f32; 4], [f32; 4]) {
    let (ar, aj, br, bj) = (r[0] + r[2], j[0] + j[2], r[0] - r[2], j[0] - j[2]);
    let (cr, cj, dr, dj) = (r[1] + r[3], j[1] + j[3], j[1] - j[3], r[3] - r[1]);
    let (xr, xj, yr, yj, zr, zj) = (br + dr, bj + dj, ar - cr, aj - cj, br - dr, bj - dj);
    let re = [ar + cr, xr * w[0] - xj * w[1], yr * w[2] - yj * w[3], zr * w[4] - zj * w[5]];
    (re, [aj + cj, xr * w[1] + xj * w[0], yr * w[3] + yj * w[2], zr * w[5] + zj * w[4]])
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: usize = RATE as usize;

    fn steady(speed: f64, count: usize) -> Vec<f64> {
        (0..count / STEP + 2).map(|k| (k * STEP) as f64 * speed / RATE).collect()
    }

    fn sine(hz: f64, frames: usize) -> Vec<f32> {
        (0..frames).flat_map(|n| [(TAU * hz * n as f64 / RATE).sin() as f32 * 0.5; 2]).collect()
    }

    /// Noise that is the same every time.
    fn noise(frames: usize) -> impl Iterator<Item = f32> {
        let mut state = 1u32;
        (0..frames).map(move |_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            state as f32 / u32::MAX as f32 * 2.0 - 1.0
        })
    }

    /// The level of a frequency in the left channel, 1 being that of `sine`, and what is left without it in dB.
    fn level(sound: &[f32], hz: f64) -> (f64, f64) {
        let frames = sound.len() / 2;
        let window = |n: usize| 1.0 - (TAU * n as f64 / frames as f64).cos();
        let left = |n: usize| sound[n * 2] as f64;
        let (mut re, mut im) = (0.0, 0.0);
        for n in 0..frames {
            let (sin, cos) = (TAU * hz * n as f64 / RATE).sin_cos();
            (re, im) = (re + left(n) * window(n) * cos, im + left(n) * window(n) * sin);
        }
        (re, im) = (re * 2.0 / frames as f64, im * 2.0 / frames as f64);
        let (mut rest, mut all) = (0.0, 1e-20);
        for n in 0..frames {
            let (sin, cos) = (TAU * hz * n as f64 / RATE).sin_cos();
            rest += ((left(n) - re * cos - im * sin) * window(n)).powi(2);
            all += (left(n) * window(n)).powi(2);
        }
        (re.hypot(im) * 2.0, 10.0 * (rest / all + 1e-20).log10())
    }

    /// The map of a film with ramps: 1, slow, 1, fast, 1.
    fn ramps(count: usize) -> Vec<f64> {
        let corners = [(0.0, 1.0), (1.0, 1.0), (1.3, 0.25), (2.5, 0.25), (2.8, 1.0), (3.5, 1.0), (3.8, 3.0), (4.6, 3.0), (5.0, 1.0)];
        let speed = |t: f64| {
            let next = corners.iter().position(|(at, _)| *at > t);
            next.map_or(1.0, |n| {
                let ((a, from), (b, to)) = (corners[n - 1], corners[n]);
                from + (to - from) * (t - a) / (b - a)
            })
        };
        let step = STEP as f64 / RATE;
        let mut place = 0.0;
        (0..count / STEP + 2)
            .map(|k| {
                let now = place;
                place += speed((k as f64 + 0.5) * step) * step;
                now
            })
            .collect()
    }

    #[test]
    fn speed_one_changes_nothing() {
        let sound: Vec<f32> = noise(SECOND * 2).collect();
        let count = SECOND;
        for play in [follow, keep] {
            assert_eq!(play(&sound, &steady(1.0, count), count), sound);
            let later: Vec<f64> = steady(1.0, count).iter().map(|place| place + 0.25).collect();
            let moved = play(&sound, &later, count);
            assert_eq!(moved[..SECOND], sound[SECOND / 2..][..SECOND]);
            assert_eq!(moved[SECOND * 3 / 2..], vec![0.0; SECOND / 2], "nothing is heard after the end");
        }
    }

    #[test]
    fn nothing_breaks_it() {
        let wild: Vec<f32> = noise(3000).map(|s| if s > 0.9 { f32::NAN } else { s * 1e30 }).collect();
        let sounds = [vec![], vec![0.5], vec![0.5, 0.5], vec![f32::NAN; 600], vec![f32::INFINITY; 601], wild, noise(20_000).collect()];
        let still = vec![0.1; 40];
        let back: Vec<f64> = (0..40).map(|k| 0.2 - k as f64 * 0.005).collect();
        let jumps: Vec<f64> = (0..40).map(|k| if k % 3 == 0 { 1e300 } else { k as f64 * 0.01 }).collect();
        let broken = vec![f64::NAN, 0.0, f64::INFINITY, 0.1, f64::NEG_INFINITY, -5.0];
        let maps = [vec![], vec![0.1], vec![f64::NAN; 3], still, back, jumps, broken, steady(0.1, 9000), steady(10.0, 9000)];
        for (sound, map) in sounds.iter().flat_map(|sound| maps.iter().map(move |map| (sound, map))) {
            for (play, count) in [follow, keep].into_iter().flat_map(|play| [(play, 0), (play, 1), (play, 9000)]) {
                let out = play(sound, map, count);
                assert_eq!(out.len(), count * 2);
                assert!(out.iter().all(|s| s.is_finite()));
            }
        }
    }

    #[test]
    fn a_record_changes_its_pitch() {
        for speed in [0.25, 0.8, 1.25, 2.0, 4.0] {
            let count = SECOND / 2;
            let sound = follow(&sine(1000.0, SECOND * 2 + 4000), &steady(speed, count), count);
            let (loud, rest) = level(&sound[2000..SECOND - 2000], 1000.0 * speed);
            assert!((loud - 1.0).abs() < 0.001 && rest < -90.0, "{speed}: {loud} {rest}");
        }
        // What would come out above half of the rate is gone, and not mirrored.
        let count = SECOND / 4;
        let sound = follow(&sine(15_000.0, SECOND), &steady(2.0, count), count);
        assert!(sound[2000..count * 2 - 2000].iter().all(|s| s.abs() < 1e-4));
    }

    #[test]
    fn a_record_follows_ramps() {
        let count = SECOND * 3;
        let places = ramps(count);
        let sound = follow(&sine(500.0, SECOND * 4), &places, count);
        let map = Map::new(&places);
        for (n, s) in sound.chunks_exact(2).enumerate().skip(200) {
            let exact = (TAU * 500.0 * map.at(n as f64).0 / RATE).sin() * 0.5;
            assert!((s[0] as f64 - exact).abs() < 1e-4, "{n}: {} {exact}", s[0]);
        }
    }

    #[test]
    fn the_pitch_stays() {
        for (speed, hz) in [(0.25, 440.0), (0.5, 50.0), (0.8, 440.0), (1.25, 3000.0), (2.0, 440.0), (4.0, 440.0)] {
            let count = SECOND;
            let sound = keep(&sine(hz, (SECOND as f64 * speed) as usize + 8000), &steady(speed, count), count);
            let (loud, rest) = level(&sound[SECOND / 2..SECOND * 3 / 2], hz);
            assert!((loud - 1.0).abs() < 0.01 && rest < -30.0, "{speed} {hz}: {loud} {rest}");
        }
    }

    #[test]
    fn strikes_come_once_and_in_time() {
        let mut sound = sine(110.0, SECOND * 7);
        sound.iter_mut().for_each(|s| *s *= 0.4);
        let strikes: Vec<usize> = (0..22).map(|n| 9000 + n * 14_111).collect();
        for at in &strikes {
            for (n, s) in noise(3000).enumerate() {
                let s = s * 0.6 * (-(n as f32) / 500.0).exp();
                sound[(at + n) * 2] += s;
                sound[(at + n) * 2 + 1] += s;
            }
        }
        let count = SECOND * 6;
        let places = ramps(count);
        let out = keep(&sound, &places, count);
        // The steps from frame to frame, in which the bass is quiet.
        let edge = |n: usize| (out[n * 2] - out[n * 2 - 2]).abs();
        let mut heard: Vec<usize> = Vec::new();
        for n in 1..count {
            if edge(n) <= 0.3 || heard.last().is_some_and(|last| n - last <= 100) {
                continue;
            }
            let before = (n.saturating_sub(1200).max(1)..n.saturating_sub(24)).map(edge).fold(0.0, f32::max);
            if edge(n) > before * 3.0 {
                heard.push(n);
            }
        }
        let wanted: Vec<f64> = strikes
            .iter()
            .filter_map(|at| {
                let second = *at as f64 / RATE;
                let k = places.partition_point(|place| *place <= second) - 1;
                let next = places.get(k + 1)?;
                Some((k as f64 + (second - places[k]) / (next - places[k])) * STEP as f64)
            })
            .filter(|at| *at < count as f64 - 100.0)
            .collect();
        assert_eq!(heard.len(), wanted.len(), "{heard:?} {wanted:?}");
        for (heard, wanted) in heard.iter().zip(&wanted) {
            assert!((*heard as f64 - wanted).abs() < 0.002 * RATE, "{heard} {wanted}");
        }
    }

    #[test]
    fn a_soft_strike_is_not_heard_before_it_comes() {
        // It swells for 6 ms, as a drum without a click.
        let drum = |n: usize| {
            let t = n as f64 / RATE;
            (TAU * (50.0 * t + 3.0 * (1.0 - (-t / 0.03).exp()))).sin() * (t / 0.006).min(1.0) * (-t / 0.1).exp()
        };
        let every = 30_000;
        let sound: Vec<f32> = (0..SECOND * 3).flat_map(|n| [drum(n % every) as f32; 2]).collect();
        for speed in [0.25, 0.5, 0.8] {
            let count = SECOND * 3;
            let out = keep(&sound, &steady(speed, count), count);
            for strike in 1..=(count as f64 * speed) as usize / every {
                let at = ((strike * every) as f64 / speed) as usize;
                let early = &out[(at - 1700) * 2..(at - 100) * 2];
                assert!(early.iter().all(|s| s.abs() < 0.03), "{speed} {strike}");
            }
        }
    }

    #[test]
    fn outside_the_sound_it_is_silent() {
        let sound: Vec<f32> = noise(SECOND).collect();
        let count = SECOND * 2;
        for speed in [0.4, 1.0, 1.7, 4.0] {
            let places: Vec<f64> = steady(speed, count).iter().map(|place| place - 0.2 * speed).collect();
            let out = keep(&sound, &places, count);
            let (from, to) = ((0.2 * RATE) as usize - 200, ((0.2 + 0.5 / speed) * RATE) as usize + 200);
            assert!(out[..from * 2].iter().chain(&out[to * 2..]).all(|s| *s == 0.0), "{speed}");
        }
    }

    #[test]
    fn the_channels_stay_together() {
        let one: Vec<f32> = noise(SECOND).zip(sine(220.0, SECOND).chunks(2)).map(|(a, b)| a * 0.2 + b[0]).collect();
        let sound: Vec<f32> = one.iter().flat_map(|s| [*s, s * -0.5]).collect();
        let count = SECOND;
        let out = keep(&sound, &steady(0.7, count), count);
        assert!(out.chunks_exact(2).all(|s| (s[1] + s[0] * 0.5).abs() < 1e-5));
    }

    #[test]
    fn the_transform_is_exact() {
        for size in [64, 128, 512, 1024] {
            let sound: Vec<f32> = noise(size * 2).collect();
            let (mut z, mut spare) = (Spectrum::new(size), Spectrum::new(size));
            load(&sound, &vec![1.0; size], 1, &mut z);
            let fft = Fft::new(size);
            fft.run(&mut z, &mut spare);
            for k in [0, 1, 7, size / 2, size - 3] {
                let (mut re, mut im) = (0.0, 0.0);
                for (n, s) in sound.chunks_exact(2).enumerate() {
                    let (sin, cos) = (-TAU * ((n * k) % size) as f64 / size as f64).sin_cos();
                    re += s[0] as f64 * cos - s[1] as f64 * sin;
                    im += s[0] as f64 * sin + s[1] as f64 * cos;
                }
                assert!((z.re[k] as f64 - re).abs() < 1e-3 && (z.im[k] as f64 - im).abs() < 1e-3);
            }
            fft.back(&mut z, &mut spare);
            assert!(sound.chunks_exact(2).enumerate().all(|(n, s)| (z.re[n] / size as f32 - s[0]).abs() < 1e-5));
        }
    }
}
