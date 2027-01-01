//! The mix for six speakers. It is taken out of the finished stereo mix: what belongs to the speaker in the middle and to those behind is
//! gathered beside the stereo sum, goes through the same gains, and is taken away from the front. So a player that folds the six
//! channels into two, as phones do, gives the stereo mix again, and nothing can be balanced differently in the two.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::format::{Master, SoundRole};
use super::level::{self, loudness, Meter};
use super::media::{each, AT_ONCE};
use super::mixer::{self, Line, Mixer};
use super::sound::SOUND;
use super::tone::Treat;
use crate::system;

/// Raise it when the same mix would sound different.
const RECIPE: u32 = 1;
/// What players count the middle and the back with when they fold them into two sides, after BS.775, and what makes up for it.
const FOLD: f32 = std::f32::consts::FRAC_1_SQRT_2;
const UP: f32 = std::f32::consts::SQRT_2;
/// How much louder than in front the norm counts what comes from behind, in energy.
const BEHIND: f64 = 1.41;
/// How much of it is heard from behind, unless the film says otherwise.
const MUSIC: f64 = 0.5;
const PLACE: f64 = 0.3;
const ROOM: f64 = 0.5;
/// The bit rate. ffmpeg's encoder takes far less than it may; told 640k it takes nearly as much, and its noise lies up to 10 dB higher.
const RATE: &str = "960k";

/// Where a sound is heard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Place {
    from: From,
    behind: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum From {
    /// As in stereo.
    Front,
    /// What both sides have in common comes from the middle.
    Middle,
    /// Only what differs between the sides is heard from behind, so that a singer, a kick and a bass stay in front.
    Sides,
}

impl Place {
    pub(super) fn of(treat: Treat, is_voice: bool, is_music: bool, role: Option<SoundRole>) -> Place {
        let is_speech = is_voice || role == Some(SoundRole::Speech);
        let (from, usual) = match role {
            // Who was put to one side stays there.
            _ if is_speech && treat.pan.is_none_or(|pan| pan == 0.0) => (From::Middle, 0.0),
            _ if is_music => (From::Sides, MUSIC),
            Some(SoundRole::Ambience | SoundRole::Background) => (From::Front, PLACE),
            _ => (From::Front, 0.0),
        };
        Place { from, behind: treat.behind.unwrap_or(usual) as f32 }
    }

    /// That of the echo of a room around it.
    pub(super) fn of_room(self) -> Place {
        Place { from: From::Front, behind: self.behind.max(ROOM as f32) }
    }
}

/// What does not come from the front, beside a stereo sum: pairs of samples for the middle speaker, whose second one stays silent for
/// the deep channel, and for the two behind.
pub(super) struct Pairs {
    pub(super) middle: Vec<f32>,
    pub(super) back: Vec<f32>,
}

impl Pairs {
    pub(super) fn new(samples: usize) -> Pairs {
        Pairs { middle: vec![0.0; samples], back: vec![0.0; samples] }
    }

    /// Takes what a sound, which is in the stereo sum from sample `at` on, has for these speakers.
    pub(super) fn add(&mut self, at: usize, sound: &[f32], Place { from, behind }: Place) {
        if from == From::Front && behind == 0.0 {
            return;
        }
        let places = self.middle[at..].as_chunks_mut::<2>().0.iter_mut().zip(self.back[at..].as_chunks_mut::<2>().0);
        for ([left, right], (middle, back)) in sound.as_chunks::<2>().0.iter().zip(places) {
            if from == From::Sides {
                let side = UP * behind * (left - right) / 2.0;
                (back[0], back[1]) = (back[0] + side, back[1] - side);
                continue;
            }
            (back[0], back[1]) = (back[0] + UP * behind * left, back[1] + UP * behind * right);
            if from == From::Middle {
                middle[0] += UP * (1.0 - behind) * (left + right) / 2.0;
            }
        }
    }

    /// The three pairs as they are heard, front first, of a stereo sum that has gone through the chain of the film. `held` is what the
    /// stereo mix keeps its peaks under.
    pub(super) fn finish(mut self, mut front: Vec<f32>, factor: f32, held: Option<f32>) -> [Vec<f32>; 3] {
        let most = held.unwrap_or(1.0);
        for pair in [&mut front, &mut self.middle, &mut self.back] {
            pair.iter_mut().for_each(|s| *s *= factor);
        }
        if let Some(gains) = held.and_then(|held| level::gains(&front, held)) {
            [&mut front, &mut self.middle, &mut self.back].into_iter().for_each(|pair| level::apply(pair, &gains));
        }
        // One speaker alone has to be 3 dB louder than two. What it cannot give without clipping stays in front.
        level::limit(&mut self.middle, most);
        level::limit(&mut self.back, most);
        for ((front, middle), back) in
            front.as_chunks_mut::<2>().0.iter_mut().zip(self.middle.as_chunks::<2>().0).zip(self.back.as_chunks::<2>().0)
        {
            *front = [0, 1].map(|side| front[side] - FOLD * (middle[0] + back[side]));
        }
        let mut all = [front, self.middle, self.back];
        // The front can only rarely be higher than the stereo was.
        if let Some(gains) = level::gains_of(&all.each_ref().map(Vec::as_slice), most) {
            all.iter_mut().for_each(|pair| level::apply(pair, &gains));
        }
        all
    }
}

/// How loud a mix is, and how far below all of it lies what comes from behind.
#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
pub struct Loudness {
    pub lufs: Option<f64>,
    /// In dB, `None` for nothing.
    pub behind: Option<f64>,
}

/// Everything that is needed to make the sound of a film for six speakers, whatever else is going on.
pub struct Surround {
    pub(super) dir: PathBuf,
    pub(super) lines: Vec<Line>,
    pub(super) talk: Vec<(f64, f64, String)>,
    pub(super) total: usize,
    pub(super) master: Option<Master>,
    pub(super) speech: f64,
    /// Of the stereo mix.
    pub(super) blocks: mixer::Blocks,
    /// Length of the picture.
    pub(super) seconds: f64,
}

impl Surround {
    /// The finished track in the cache.
    pub fn make(&mut self) -> Result<(PathBuf, Loudness)> {
        for line in &mut self.lines {
            // Two people with a microphone on each side would come out of the wrong speaker in opposite phase.
            if line.place.from == From::Middle && !line.tape.is_in_the_middle(&self.dir)? {
                line.place.from = From::Front;
            }
        }
        let (voice, gain) = self.blocks.levels;
        let mut what = format!("surround {RECIPE} {RATE} {} {} {voice:.3} {gain:.3} {:?}", self.total, self.seconds, self.blocks.files);
        self.lines.iter().for_each(|line| what += &format!(" | {} {} {:?}", line.tape.name(), line.start, line.place));
        let file = self.dir.join(SOUND).join(format!("surround-{}.m4a", mixer::name_of(&what)));
        let told = file.with_extension("json");
        if let Some(known) = std::fs::read(&told).ok().and_then(|text| serde_json::from_slice(&text).ok()).filter(|_| file.is_file()) {
            [&file, &told].into_iter().for_each(|file| system::touch(file));
            return Ok((file, known));
        }
        let mixer = Mixer::for_six(&self.dir, &self.lines, &self.talk, self.total, self.master, self.speech, voice);
        let held = self.master.map(mixer::held);
        let blocks: Vec<usize> = (0..self.total.div_ceil(mixer::BLOCK)).collect();
        let (mut energies, mut behind, mut all) = (Vec::new(), 0.0, 0.0);
        let filter = format!("aformat=channel_layouts=5.1,apad,atrim=end={}", self.seconds);
        let how = ["-af", &filter, "-c:a", "aac", "-b:a", RATE];
        mixer::write_as(&file, ".m4a", 6, &how, &mut |to| {
            // A few at a time, or a long film would lie in the memory as a whole.
            for some in blocks.chunks(AT_ONCE) {
                for made in each(some, |i| mixer.six(*i, gain, held).map(heard)) {
                    let (sound, own) = made?;
                    for [front, back] in own {
                        energies.push(front + BEHIND * back);
                        (all, behind) = (all + front + BEHIND * back, behind + BEHIND * back);
                    }
                    to(&sound)?;
                }
            }
            Ok(())
        })?;
        let share = (behind > 0.0 && all > 0.0).then(|| 10.0 * f64::log10(behind / all));
        let loud = Loudness { lufs: loudness(&energies), behind: share };
        mixer::written(&told, serde_json::to_string(&loud)?.as_bytes())?;
        Ok((file, loud))
    }
}

/// The six channels one after the other in every frame, as ffmpeg names `5.1`, and the energies of what comes from the front and from
/// behind. The first `lead` samples of each pair only let the meter settle.
fn heard((pairs, inside): ([Vec<f32>; 3], std::ops::Range<usize>)) -> (Vec<f32>, Vec<[f64; 2]>) {
    let energies = pairs.each_ref().map(|pair| {
        let mut meter = Meter::default();
        meter.hear(&pair[..inside.start]);
        meter.begin();
        meter.hear(&pair[inside.clone()]);
        meter.energies
    });
    let [front, middle, back] = pairs.each_ref().map(|pair| pair[inside.clone()].as_chunks::<2>().0);
    let sound = front.iter().zip(middle).zip(back).flat_map(|((f, m), b)| [f[0], f[1], m[0], m[1], b[0], b[1]]).collect();
    let energies = (0..energies[0].len()).map(|i| [energies[0][i] + energies[1][i], energies[2][i]]).collect();
    (sound, energies)
}

/// The film beside `film` with this sound.
pub fn beside(film: &Path) -> PathBuf {
    film.with_file_name(format!("{}-5.1.mp4", film.file_stem().unwrap_or_default().to_string_lossy()))
}

/// Writes that film. The picture is the same, packet by packet.
pub fn join(film: &Path, sound: &Path) -> Result<PathBuf> {
    let (out, part) = (beside(film), super::media::part_of(film, ".mp4"));
    crate::video::with_sound(film, sound, &part)
        .and_then(|()| system::rename(&part, &out).with_context(|| out.display().to_string()))
        .inspect_err(|_| drop(std::fs::remove_file(&part)))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::level::RATE;
    use super::super::tone::{Chain, Tone};
    use super::*;

    fn fold([front, middle, back]: &[Vec<f32>; 3]) -> Vec<f32> {
        let pairs = front.as_chunks::<2>().0.iter().zip(middle.as_chunks::<2>().0).zip(back.as_chunks::<2>().0);
        pairs.flat_map(|((f, m), b)| [0, 1].map(|side| f[side] + FOLD * (m[0] + b[side]))).collect()
    }

    /// Tones with louder moments: a voice in the middle, wide music, and a place with something from behind.
    fn sounds() -> [(Vec<f32>, Place); 3] {
        let of = |f: &dyn Fn(f64) -> [f64; 2]| (0..RATE * 4).flat_map(|n| f(n as f64 / RATE as f64).map(|s| s as f32)).collect();
        let sin = |hz: f64, t: f64| (std::f64::consts::TAU * hz * t).sin();
        let voice = of(&|t| [sin(210.0, t) * if t % 1.0 < 0.3 { 0.9 } else { 0.2 }; 2]);
        let music = of(&|t| [0.3 * sin(60.0, t) + 0.2 * sin(440.0, t), 0.3 * sin(60.0, t) + 0.2 * sin(663.0, t)]);
        let place = of(&|t| [0.2 * sin(1500.0, t), 0.1 * sin(2100.0, t)]);
        let role = |role| Place::of(Treat::default(), false, false, Some(role));
        [
            (voice, Place::of(Treat::default(), true, false, None)),
            (music, Place::of(Treat::default(), false, true, None)),
            (place, role(SoundRole::Ambience)),
        ]
    }

    #[test]
    fn six_channels_fold_back_into_the_stereo_mix() {
        let chain = || {
            Chain::new(
                Treat { tone: Some(Tone { low: 4.0, high: -3.0, ..Tone::default() }), compress: Some(0.6), ..Treat::default() },
                -15.0,
                0.0,
            )
        };
        for (is_treated, held) in [(false, None), (false, Some(0.8)), (true, Some(0.8))] {
            let (mut sum, mut pairs) = (vec![0.0; RATE * 8], Pairs::new(RATE * 8));
            for (sound, place) in sounds() {
                sum.iter_mut().zip(&sound).for_each(|(sum, s)| *sum += s);
                pairs.add(0, &sound, place);
            }
            let mut stereo = sum.clone();
            if is_treated {
                chain().run_with(&mut sum, [&mut pairs.middle, &mut pairs.back]);
                chain().run(&mut stereo);
                assert_eq!(sum, stereo);
            }
            if let Some(held) = held {
                level::limit(&mut stereo, held);
            }
            let all = pairs.finish(sum, 1.0, held);
            // A limiter has to come down first, as it does in the second before each block.
            let (folded, stereo) = (fold(&all), &stereo[RATE..]);
            let off = folded[RATE..].iter().zip(stereo).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(held.is_none() || off < 1e-4, "{is_treated} {held:?}: {off}");
            let most = all.iter().map(|pair| level::peak(&pair[RATE..])).fold(0.0, f32::max);
            assert!(most < held.unwrap_or(1.0) * 1.03, "{most}");
            assert!(all[1].iter().skip(1).step_by(2).all(|s| *s == 0.0), "nothing is on the deep channel");
            assert!(all[1].iter().step_by(2).any(|s| *s != 0.0) && all[2].iter().any(|s| *s != 0.0));
        }
    }

    #[test]
    fn every_sound_comes_from_its_place() {
        let only = |left: f32, right: f32, place: Place| {
            let sound = [left, right].repeat(100);
            let mut pairs = Pairs::new(200);
            pairs.add(0, &sound, place);
            pairs.finish(sound, 1.0, None).map(|pair| [pair[0], pair[1]].map(|s| (s * 1000.0).round() / 1000.0))
        };
        let treat = |behind: Option<f64>, pan: Option<f64>| Treat { behind, pan, ..Treat::default() };
        let voice = |treat| Place::of(treat, true, false, None);
        assert_eq!(only(0.2, 0.2, voice(Treat::default())), [[0.0, 0.0], [0.283, 0.0], [0.0, 0.0]]);
        assert_eq!(
            only(0.2, 0.2, voice(treat(None, Some(0.5)))),
            [[0.2, 0.2], [0.0, 0.0], [0.0, 0.0]],
            "who stands at one side stays there"
        );
        let music = |treat| Place::of(treat, false, true, None);
        assert_eq!(only(0.2, 0.2, music(Treat::default())), [[0.2, 0.2], [0.0, 0.0], [0.0, 0.0]]);
        assert_eq!(only(0.2, -0.2, music(Treat::default())), [[0.1, -0.1], [0.0, 0.0], [0.141, -0.141]]);
        let effect = Place::of(treat(Some(1.0), None), false, false, None);
        assert_eq!(only(0.2, 0.0, effect), [[0.0, 0.0], [0.0, 0.0], [0.283, 0.0]]);
    }
}
