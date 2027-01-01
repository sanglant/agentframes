//! How loud a sound is, and a limiter. Both go on from one part of a sound to the next, so a film of hours needs no more memory
//! than one of a minute, and a part that has not changed is not measured again.
//!
//! Loudness is that of ITU-R BS.1770 with the gates of EBU R 128, as in `ebur128` of ffmpeg; a test compares the two.

use multiversion::multiversion;

/// Frames of a second. All sound here has two sides, one sample after the other.
pub(super) const RATE: usize = 48000;
/// Frames for which one sum of energy is kept: loudness looks at four of them together, and goes on by one.
pub(super) const STEP: usize = RATE / 10;

/// Loudness is weighted as ears hear: higher tones more, very deep ones hardly.
const SHELF: [f64; 5] = [1.535_124_859_586_97, -2.691_696_189_406_38, 1.198_392_810_852_85, -1.690_659_293_182_41, 0.732_480_774_215_85];
const DEEP: [f64; 5] = [1.0, -2.0, 1.0, -1.990_047_454_833_98, 0.990_072_250_366_21];

/// The places between two samples, where a wave can be higher than at both: three between each two, and the sample itself a quarter
/// of a step later. From annex 2 of BS.1770.
const BETWEEN: [[f32; TAPS]; 4] = {
    let a = [
        0.001_708_984_4,
        0.010_986_328,
        -0.019_653_32,
        0.033_203_125,
        -0.059_448_242,
        0.137_329_1,
        0.972_167_97,
        -0.102_294_92,
        0.047_607_42,
        -0.026_611_328,
        0.014_892_578,
        -0.008_300_781,
    ];
    let b = [
        -0.029_174_805,
        0.029_296_875,
        -0.051_757_812,
        0.089_111_33,
        -0.166_503_9,
        0.465_087_9,
        0.779_785_16,
        -0.200_317_38,
        0.101_562_5,
        -0.058_227_54,
        0.033_081_055,
        -0.018_920_898,
    ];
    [a, b, turned(b), turned(a)]
};
const TAPS: usize = 12;

const fn turned(row: [f32; TAPS]) -> [f32; TAPS] {
    let mut out = [0.0; TAPS];
    let mut i = 0;
    while i < TAPS {
        out[i] = row[TAPS - 1 - i];
        i += 1;
    }
    out
}

#[derive(Clone, Copy, Default)]
struct Filter([f64; 2]);

impl Filter {
    #[inline(always)]
    fn next(&mut self, [b0, b1, b2, a1, a2]: [f64; 5], x: f64) -> f64 {
        let y = b0 * x + self.0[0];
        self.0 = [b1 * x - a1 * y + self.0[1], b2 * x - a2 * y];
        y
    }
}

/// Listens to a sound part by part.
#[derive(Default)]
pub(super) struct Meter {
    filters: [[Filter; 2]; 2],
    sum: f64,
    count: usize,
    /// The sum of the squares of both sides, for every whole `STEP`.
    pub(super) energies: Vec<f64>,
}

impl Meter {
    pub(super) fn hear(&mut self, sound: &[f32]) {
        for frame in sound.as_chunks::<2>().0 {
            for (x, [shelf, deep]) in frame.iter().zip(&mut self.filters) {
                let y = deep.next(DEEP, shelf.next(SHELF, f64::from(*x)));
                self.sum += y * y;
            }
            self.count += 1;
            if self.count == STEP {
                self.energies.push(self.sum);
                (self.sum, self.count) = (0.0, 0);
            }
        }
    }

    /// Forgets what was heard, but not the filters: for the moment at which the part begins that counts.
    pub(super) fn begin(&mut self) {
        (self.sum, self.count) = (0.0, 0);
        self.energies.clear();
    }
}

/// Integrated loudness in LUFS. `None` for silence, and for a sound too short to have one.
pub(super) fn loudness(energies: &[f64]) -> Option<f64> {
    let lufs = |mean: f64| -0.691 + 10.0 * mean.max(1e-30).log10();
    let windows: Vec<f64> = energies.windows(4).map(|four| four.iter().sum::<f64>() / (4 * STEP) as f64).collect();
    let mean = |least: f64| {
        let (sum, count) = windows.iter().filter(|mean| lufs(**mean) > least).fold((0.0, 0), |(sum, n), mean| (sum + mean, n + 1));
        (count > 0).then(|| sum / f64::from(count))
    };
    let gate = lufs(mean(-70.0)?) - 10.0;
    mean(gate.max(-70.0)).map(lufs).filter(|lufs| *lufs > -69.0)
}

/// The highest value that the wave reaches near each frame, on either side. The first `TAPS` frames only lead in.
fn heights(sound: &[f32]) -> Vec<f32> {
    let mut all = vec![0.0f32; sound.len() / 2];
    for side in 0..2 {
        // So that the loop over the taps reads one line of numbers.
        let line: Vec<f32> = std::iter::repeat_n(0.0, TAPS - 1).chain(sound.iter().skip(side).step_by(2).copied()).collect();
        raise(&mut all, &line);
    }
    all
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn raise(heights: &mut [f32], line: &[f32]) {
    const WIDE: usize = 16;
    // A whole block at a time, tap by tap: each step is the same for all of its frames.
    for (block, heights) in heights.chunks_mut(WIDE).enumerate() {
        let from = block * WIDE;
        let Some(near) = line.get(from..from + WIDE + TAPS - 1) else {
            for (n, height) in heights.iter_mut().enumerate() {
                let near = &line[from + n..][..TAPS];
                let sums = BETWEEN.map(|taps| near.iter().rev().zip(taps).map(|(s, tap)| s * tap).sum::<f32>().abs());
                *height = sums.into_iter().fold(height.max(near[TAPS - 1].abs()), f32::max);
            }
            continue;
        };
        let mut most = [0.0f32; WIDE];
        for (n, most) in most.iter_mut().enumerate() {
            *most = near[n + TAPS - 1].abs();
        }
        for taps in &BETWEEN {
            let mut sums = [0.0f32; WIDE];
            for (i, tap) in taps.iter().enumerate() {
                let own: &[f32; WIDE] = near[TAPS - 1 - i..].first_chunk().expect("the line is long enough");
                for n in 0..WIDE {
                    sums[n] += own[n] * tap;
                }
            }
            for n in 0..WIDE {
                most[n] = most[n].max(sums[n].abs());
            }
        }
        for (height, most) in heights.iter_mut().zip(most) {
            *height = height.max(most);
        }
    }
}

/// The true peak of a sound as a factor of full scale.
pub(super) fn peak(sound: &[f32]) -> f32 {
    heights(sound).into_iter().fold(0.0, f32::max)
}

/// Frames that a limiter looks ahead, so that it is down when a peak comes, and the time in which it lets go again.
pub(super) const AHEAD: usize = RATE / 200;
const LETS_GO: f32 = 0.05;
/// Frames by which the height of a wave is known late.
const LATE: usize = TAPS / 2;

/// Holds the peaks under `most`, a factor of full scale. What lies before the part that counts should be in `sound` too, about a
/// second of it, and `AHEAD` + `TAPS` frames behind it.
pub(super) fn limit(sound: &mut [f32], most: f32) {
    if let Some(gains) = gains(sound, most) {
        apply(sound, &gains);
    }
}

pub(super) fn apply(sound: &mut [f32], gains: &[f32]) {
    for (s, gain) in sound.as_chunks_mut::<2>().0.iter_mut().zip(gains) {
        s[0] *= gain;
        s[1] *= gain;
    }
}

/// What `limit` does to each frame, for others that have to go along. `None` if it has nothing to do.
pub(super) fn gains(sound: &[f32], most: f32) -> Option<Vec<f32>> {
    gains_of(&[sound], most)
}

/// The same for several pairs of channels that are held together.
pub(super) fn gains_of(pairs: &[&[f32]], most: f32) -> Option<Vec<f32>> {
    // Between two samples a wave never gets this much higher than at them.
    if pairs.iter().flat_map(|pair| pair.iter()).fold(0.0f32, |high, s| high.max(s.abs())) * 2.0 <= most {
        return None;
    }
    let mut all = pairs.iter().map(|pair| heights(pair));
    let mut heights = all.next()?;
    all.for_each(|more| heights.iter_mut().zip(more).for_each(|(height, more)| *height = height.max(more)));
    let mut gains = Vec::with_capacity(heights.len());
    let count = heights.len();
    let wanted = |n: usize| heights.get(n + LATE).map_or(1.0, |height| if *height > most { most / height } else { 1.0 });
    // The least of the next frames, by a list in which only what may still become the least stays.
    let mut waiting = std::collections::VecDeque::<(usize, f32)>::new();
    let mut ahead = 0;
    let back = 1.0 - (-1.0 / (LETS_GO * RATE as f32)).exp();
    let mut now = 1.0f32;
    let mut line = std::collections::VecDeque::from(vec![1.0f32; AHEAD]);
    let mut sum = AHEAD as f64;
    for n in 0..count {
        while ahead < (n + AHEAD).min(count) {
            let gain = wanted(ahead);
            while waiting.back().is_some_and(|last| last.1 >= gain) {
                waiting.pop_back();
            }
            waiting.push_back((ahead, gain));
            ahead += 1;
        }
        while waiting.front().is_some_and(|first| first.0 < n) {
            waiting.pop_front();
        }
        let least = waiting.front().map_or(1.0, |first| first.1);
        now = least.min(now + (1.0 - now) * back);
        // The mean of as many frames as it looks ahead comes down without a click, and is all the way down in time.
        sum += f64::from(now) - f64::from(line.pop_front().unwrap_or(1.0));
        line.push_back(now);
        gains.push((sum / AHEAD as f64).min(1.0) as f32);
    }
    Some(gains)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(seconds: f64, loud: impl Fn(f64) -> f64, hz: f64) -> Vec<f32> {
        let of = |n: usize| {
            let t = n as f64 / RATE as f64;
            [(loud(t) * (std::f64::consts::TAU * hz * t).sin()) as f32; 2]
        };
        (0..(seconds * RATE as f64) as usize).flat_map(of).collect()
    }

    fn told(sound: &[f32]) -> Option<f64> {
        let mut meter = Meter::default();
        // In parts of any length.
        sound.chunks(7777 * 2).for_each(|part| meter.hear(part));
        loudness(&meter.energies)
    }

    #[test]
    fn as_loud_as_ffmpeg_says() {
        let steps = |t: f64| {
            if t < 4.0 {
                0.3
            } else if t < 7.0 {
                0.01
            } else {
                0.1 + 0.05 * (t * 3.0).sin()
            }
        };
        for sound in [tone(6.0, |_| 0.1, 997.0), tone(12.0, steps, 220.0), tone(9.0, steps, 60.0), tone(8.0, steps, 9000.0)] {
            let (lufs, high) = super::super::sound::loudness(&sound).unwrap().unwrap();
            let own = told(&sound).unwrap();
            assert!((own - lufs).abs() < 0.11, "{own} instead of {lufs}");
            let own = 20.0 * f64::from(peak(&sound)).log10();
            assert!((own - high).abs() < 0.5, "{own} instead of {high} dBTP");
        }
        // A tone of 997 Hz at full scale on both sides is 0 LUFS by the norm, and silence has no loudness.
        assert!((told(&tone(5.0, |_| 1.0, 997.0)).unwrap() - 0.0).abs() < 0.05);
        assert!(told(&vec![0.0; RATE * 4]).is_none() && told(&tone(0.2, |_| 0.5, 440.0)).is_none());
    }

    #[test]
    fn a_limiter_holds_every_peak_and_lets_the_rest_be() {
        let loud = |t: f64| if (1.0..1.2).contains(&t) { 1.6 } else { 0.4 };
        for hz in [100.0, 1000.0, 11_000.0] {
            let sound = tone(3.0, loud, hz);
            let mut held = sound.clone();
            limit(&mut held, 0.8);
            assert!(peak(&held) < 0.8 * 1.03, "{hz}: {}", peak(&held));
            let same = |from: f64, to: f64| {
                let range = (from * RATE as f64) as usize * 2..(to * RATE as f64) as usize * 2;
                sound[range.clone()].iter().zip(&held[range]).all(|(a, b)| (a - b).abs() < 2e-3)
            };
            assert!(same(0.0, 0.99) && same(1.6, 2.9), "{hz}");
            // No step between two frames that a wave of this kind could not have.
            let most = |sound: &[f32]| sound.as_chunks::<2>().0.windows(2).map(|two| (two[1][0] - two[0][0]).abs()).fold(0.0, f32::max);
            assert!(most(&held) <= most(&sound));
        }
    }

    #[test]
    fn a_limiter_comes_to_the_same_from_a_second_before() {
        let sound = tone(5.0, |t| 0.5 + 0.9 * (t * 5.0).sin().abs(), 300.0);
        let (mut whole, mut part) = (sound.clone(), sound[2 * RATE * 2..].to_vec());
        limit(&mut whole, 0.7);
        limit(&mut part, 0.7);
        let off = whole[3 * RATE * 2..].iter().zip(&part[RATE * 2..]).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(off < 1e-4, "{off}");
    }
}
