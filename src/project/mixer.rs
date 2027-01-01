//! The sound of a film, mixed in blocks of half a minute. A film of three hours would take more than 8 GB at once, and after every
//! change all of it would be mixed again; so each block is a file of its own, named by what can be heard in it.
//!
//! - A block reads what it needs of each sound straight from its file (`Tape`), with a second before it, in which filters and the
//!   limiter settle. So two blocks fit together without a step.
//! - How loud the whole film is follows from the energies of all blocks, which are kept with them. The gain is rounded
//!   (`FINE`), or a change in one place would make every block again.

use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::format::Master;
use super::level::{self, loudness, Meter, RATE, STEP};
use super::media::{each, maker, part_of};
use super::ready::give_way;
use super::sound::{amplitude, save, MusicLevel, SOUND};
use super::surround::{Pairs, Place};
use super::tone::{self, clear_for_speech, Chain, Room, Treat};
use crate::system;
use crate::video::{self, literal};

/// Goes into every key: raise it when the same film would sound different.
const RECIPE: u32 = 5;
/// Frames of a block, a whole number of `STEP`s.
pub(super) const BLOCK: usize = 30 * RATE;
/// Frames that are mixed before a block and behind it.
const LEAD: usize = RATE;
const TAIL: usize = level::AHEAD + 64;
/// Steps of the gain of the whole film, in dB.
const FINE: f64 = 0.05;
/// Seconds over which the end of a loop turns into its start.
const CROSSFADE: f64 = 1.5;
/// Quieter than this counts as silence at the ends of a loop: -50 dB.
const SILENCE: f32 = 0.003_162;
/// Raise it when the same treatment would sound different.
const TREATED: u32 = 3;
/// Frames that are treated in one go, several of them at the same time: whole steps of the meter.
const PART: usize = 60 * RATE;
/// Frames up to which somebody who waits gets a sound treated as a whole.
const SHORT: usize = 90 * RATE;
/// Where the loudest 50 ms of every even effect lie, in dB of full scale: 5 below speech. And how high its peaks may be.
const EVEN: f64 = -20.0;
const HIGHEST: f64 = -9.0;
/// How many dB a treated sound is raised or lowered at most, to be as loud as it was.
const MOST_GAIN: f64 = 12.0;
/// Bytes of a frame in a finished block: two sides with 16 bits.
const WIDE: u64 = 4;

/// How carefully a sound is made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Care {
    Exact,
    /// For somebody who waits for it: nothing is listened to or written down as a whole.
    Rough,
}

/// A file whose sound can be read from any place on.
#[derive(Clone, Debug)]
pub(super) struct Tape {
    path: PathBuf,
    /// Names the content of the file.
    hash: String,
    /// The first frame that plays, at 48 kHz, and how many there are.
    from: usize,
    count: usize,
    turns: Option<Turns>,
    /// What has to be done to it while it is read, by somebody who cannot wait for a file in which it is done.
    live: Option<Live>,
}

/// A treatment with what it has to know about the sound: its loudness after the tone, and how much louder it has to be in the end.
#[derive(Clone, Copy, Debug)]
struct Live {
    treat: Treat,
    loudness: f64,
    gain: f64,
}

/// A part that plays again and again: where something is heard in it, each end turning into the next start.
#[derive(Clone, Copy, Debug)]
struct Turns {
    first: usize,
    length: usize,
    cross: usize,
}

/// What was heard in a part of a file.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub(super) struct Scan {
    pub(super) lufs: Option<f64>,
    /// The first frame that can be heard, and the one behind the last.
    first: usize,
    end: usize,
    energies: Vec<f64>,
}

/// One sound with its place in the film.
pub(super) struct Line {
    pub(super) tape: Tape,
    /// Its first frame in the film.
    pub(super) start: usize,
    /// In dB.
    pub(super) gain: f64,
    /// Frames.
    pub(super) fades: [usize; 2],
    /// How many dB it goes down while someone speaks, and how many more only the tones of speech in it.
    pub(super) under: f64,
    pub(super) under_tone: f64,
    pub(super) room: Option<Room>,
    pub(super) is_voice: bool,
    /// Where six speakers let it be heard.
    pub(super) place: Place,
}

/// Files that ffmpeg enters exactly where it is told to. In others a place is only near, or known to a thousandth of a second.
fn is_exact(format: &str) -> bool {
    format.split(',').any(|name| ["mp4", "mov", "wav", "flac", "aiff", "w64"].contains(&name))
}

impl Tape {
    /// The sound of a file from a second on. One that cannot be entered exactly is written down once in full.
    pub(super) fn open(dir: &Path, path: &Path, hash: &str, (from, seconds): (f64, f64), care: Care) -> Result<Tape> {
        let frames = |seconds: f64| (seconds * RATE as f64).round().max(0.0) as usize;
        let (from, count) = (frames(from), frames(seconds));
        let media = video::glance(path)?;
        let (is_exact, is_folded) = (is_exact(&media.format), media.channels > 2);
        let whole_path = if care == Care::Rough || is_exact { path.to_path_buf() } else { whole(dir, path, hash, is_folded)? };
        // Files with more than two channels that had to be written down came out too quiet once, and so did all that was made of them.
        let hash = if is_folded && !is_exact { format!("{hash} folded") } else { hash.into() };
        Ok(Tape { path: whole_path, hash, from, count, turns: None, live: None })
    }

    /// Names what it plays.
    pub(super) fn name(&self) -> String {
        format!("{} {} {} {:?}", self.hash, self.from, self.count, self.turns)
    }

    /// Whether both sides say nearly the same, as with one microphone.
    pub(super) fn is_in_the_middle(&self, dir: &Path) -> Result<bool> {
        let file = dir.join(SOUND).join(format!("{}.json", name_of(&format!("sides {}", self.name()))));
        if let Some(known) = std::fs::read(&file).ok().and_then(|text| serde_json::from_slice(&text).ok()) {
            system::touch(&file);
            return Ok(known);
        }
        let (mut both, mut apart) = (0.0f64, 0.0f64);
        stream(&self.path, self.from, self.count, &mut |part| {
            for [left, right] in part.as_chunks::<2>().0 {
                both += f64::from(left + right).powi(2);
                apart += f64::from(left - right).powi(2);
            }
        })?;
        let told = apart <= both * 0.1;
        written(&file, serde_json::to_string(&told)?.as_bytes())?;
        Ok(told)
    }

    pub(super) fn count(&self) -> usize {
        self.count
    }

    /// At most so many frames.
    pub(super) fn cut(self, most: usize) -> Tape {
        Tape { count: self.count.min(most), ..self }
    }

    /// The same again and again, for so many frames.
    pub(super) fn looped(self, dir: &Path, room: usize, care: Care) -> Result<Tape> {
        let heard = match care {
            Care::Exact => self.scan(dir)?,
            // Where it is silent at its ends is not known without listening to all of it.
            Care::Rough => self.known(dir).unwrap_or(Scan { lufs: None, first: 0, end: self.count, energies: Vec::new() }),
        };
        let length = heard.end.saturating_sub(heard.first);
        let from = self.from + heard.first;
        if length == 0 || length >= room {
            return Ok(Tape { from, count: length, ..self });
        }
        let cross = ((CROSSFADE * RATE as f64) as usize).min(length / 3);
        Ok(Tape { count: room, turns: Some(Turns { first: from, length, cross }), ..self })
    }

    /// Frames from a place of it on, with silence where it has none.
    fn read(&self, at: usize, count: usize) -> Result<Vec<f32>> {
        let Some(live) = self.live else { return self.plain(at, count) };
        // What is heard before it lets the filters settle.
        let lead = at.min(tone::SETTLES);
        let mut all = self.plain(at - lead, count + lead)?;
        Chain::new(live.treat, live.loudness, live.gain).run(&mut all);
        all.drain(..lead * 2);
        Ok(all)
    }

    /// The same sound with a treatment, in a file of its own that is made once. Where it turns stays as it is without.
    pub(super) fn treated(self, dir: &Path, treat: Treat, care: Care) -> Result<Tape> {
        let (from, count) = self.turns.map_or((self.from, self.count), |turns| (turns.first, turns.length));
        let raw = Tape { from, count, turns: None, ..self.clone() };
        let hash = name_of(&format!("treated {TREATED} {} {from} {count} {}", self.hash, serde_json::to_string(&treat)?));
        let file = dir.join(SOUND).join(format!("treated-{hash}.w64"));
        let turns = self.turns.map(|turns| Turns { first: 0, ..turns });
        let done = Tape { path: file.clone(), hash, from: 0, count: self.count, turns, live: None };
        if file.is_file() {
            system::touch(&file);
            return Ok(done);
        }
        if care == Care::Rough && count > SHORT {
            // From its beginning it is guessed how loud it is.
            return Ok(Tape { live: Some(raw.cut(BLOCK).learned(treat)?), ..self });
        }
        let live = raw.learned(treat)?;
        let parts: Vec<usize> = (0..count.div_ceil(PART)).collect();
        // What is heard in it is told on the way, so that nobody has to listen to it again.
        let (mut energies, mut first, mut end, mut at) = (Vec::new(), None, 0, 0);
        write_sound(&file, &mut |to| {
            // A few at a time, or a long recording would lie in the memory as a whole.
            parts.chunks(8).try_for_each(|some| {
                each(some, |i| raw.part(live, *i).map(|(part, lead)| (energies_of(&part, lead), part, lead))).into_iter().try_for_each(
                    |made| {
                        let (own, part, lead) = made?;
                        let is_heard = |s: &[f32; 2]| s[0].abs().max(s[1].abs()) > SILENCE;
                        let frames = part[lead..].as_chunks::<2>().0;
                        first = first.or_else(|| frames.iter().position(is_heard).map(|i| at + i));
                        end = frames.iter().rposition(is_heard).map_or(end, |i| at + i + 1);
                        at += frames.len();
                        energies.extend(own);
                        to(&part[lead..])
                    },
                )
            })
        })?;
        let scan = Scan { lufs: loudness(&energies), first: first.unwrap_or(0), end, energies };
        let heard = Tape { count, turns: None, ..done.clone() };
        written(&heard.scan_file(dir), serde_json::to_string(&scan)?.as_bytes())?;
        Ok(done)
    }

    /// A minute of it with the treatment, after as much before it as lets the filters settle, and how many samples that is.
    fn part(&self, live: Live, i: usize) -> Result<(Vec<f32>, usize)> {
        let at = self.from + i * PART;
        // The file goes on before the part that plays, and the filters hear that.
        let lead = at.min(tone::SETTLES);
        let mut sound = frames(&self.path, at - lead, lead + PART.min(self.count - i * PART))?;
        Chain::new(live.treat, live.loudness, live.gain).run(&mut sound);
        Ok((sound, lead * 2))
    }

    /// What a treatment has to know about it. With a tone and pressed it has to be as loud as without, or `deep` would mostly make it
    /// louder and `compress` quieter. Sides and channels may change how loud it is.
    fn learned(&self, treat: Treat) -> Result<Live> {
        let least = RATE * 2 / 5;
        let measured = |treat: Treat, level: f64| -> Result<Option<f64>> {
            let live = Live { treat, loudness: level, gain: 0.0 };
            // Of a long recording some minutes tell how loud it is.
            let count = self.count.div_ceil(PART);
            let parts: Vec<usize> = (0..count).step_by(count.div_ceil(12).max(1)).collect();
            let energies = each(&parts, |i| {
                self.part(live, *i).map(|(mut part, lead)| {
                    // A hit is shorter than what the meter listens to at once.
                    if self.count < least {
                        part.resize(lead + least * 2, 0.0);
                    }
                    energies_of(&part, lead)
                })
            });
            Ok(loudness(&energies.into_iter().collect::<Result<Vec<_>>>()?.concat()))
        };
        if treat.tone.is_none() && treat.compress.is_none() {
            return Ok(Live { treat, loudness: 0.0, gain: 0.0 });
        }
        let bare = measured(Treat { tone: None, compress: None, ..treat }, 0.0)?;
        let toned = if treat.tone.is_some() { measured(Treat { compress: None, ..treat }, 0.0)? } else { bare };
        let level = toned.unwrap_or(-20.0);
        let done = if treat.compress.is_some() { measured(treat, level)? } else { toned };
        // A tone that leaves nearly nothing of a sound must not raise its noise.
        let gain = bare.zip(done).map_or(0.0, |(bare, done)| (bare - done).clamp(-MOST_GAIN, MOST_GAIN));
        Ok(Live { treat, loudness: level, gain })
    }

    /// What brings the loudest moment of an effect to where that of every other one is, in dB.
    pub(super) fn evened(&self, dir: &Path) -> Result<f64> {
        let file = dir.join(SOUND).join(format!("{}.json", name_of(&format!("burst {} {} {}", self.hash, self.from, self.count))));
        if let Some(known) = std::fs::read(&file).ok().and_then(|text| serde_json::from_slice(&text).ok()) {
            system::touch(&file);
            return Ok(known);
        }
        let (mut hops, mut sum, mut count, mut peak) = (Vec::new(), 0.0f64, 0, 0.0f32);
        stream(&self.path, self.from, self.count, &mut |part| {
            for [left, right] in part.as_chunks::<2>().0 {
                sum += (f64::from(*left).powi(2) + f64::from(*right).powi(2)) / 2.0;
                peak = peak.max(left.abs()).max(right.abs());
                count += 1;
                if count == RATE / 100 {
                    hops.push(sum);
                    (sum, count) = (0.0, 0);
                }
            }
        })?;
        hops.push(sum);
        // A shorter sound counts as if silence followed.
        let most = (0..hops.len()).map(|i| hops[i..(i + 5).min(hops.len())].iter().sum::<f64>()).fold(0.0, f64::max);
        let (rms, peak) = (10.0 * (most / (RATE / 20) as f64 + 1e-12).log10(), 20.0 * f64::from(peak + 1e-9).log10());
        let gain = (EVEN - rms).min(HIGHEST - peak).min(12.0);
        written(&file, serde_json::to_string(&gain)?.as_bytes())?;
        Ok(gain)
    }

    fn plain(&self, at: usize, count: usize) -> Result<Vec<f32>> {
        let Some(Turns { first, length, cross }) = self.turns else {
            let count_here = count.min(self.count.saturating_sub(at));
            let mut all = frames(&self.path, self.from + at, count_here)?;
            all.resize(count * 2, 0.0);
            return Ok(all);
        };
        let mut all = vec![0.0; count * 2];
        let step = (length - cross).max(1);
        let share = |i: usize| (i as f32 / cross.max(1) as f32 * std::f32::consts::FRAC_PI_2).sin();
        // The turn before may still fade out here.
        for turn in (at / step).saturating_sub(1)..=(at + count) / step {
            let begins = turn * step;
            let (from, to) = (at.max(begins), (at + count).min(begins + length).min(self.count));
            if from >= to {
                continue;
            }
            let own = frames(&self.path, first + from - begins, to - from)?;
            for (n, s) in own.as_chunks::<2>().0.iter().enumerate() {
                let i = from - begins + n;
                let coming = if turn > 0 && i < cross { share(i) } else { 1.0 };
                let going = if i >= step { share(length - i) } else { 1.0 };
                let to = (from - at + n) * 2;
                all[to] += s[0] * coming * going;
                all[to + 1] += s[1] * coming * going;
            }
        }
        Ok(all)
    }

    fn scan_file(&self, dir: &Path) -> PathBuf {
        dir.join(SOUND).join(format!("{}.json", name_of(&format!("scan {RECIPE} {} {} {}", self.hash, self.from, self.count))))
    }

    /// What was heard in it, if somebody has listened to it already.
    fn known(&self, dir: &Path) -> Option<Scan> {
        let file = self.scan_file(dir);
        let known = serde_json::from_slice(&std::fs::read(&file).ok()?).ok()?;
        system::touch(&file);
        Some(known)
    }

    /// Its loudness in LUFS. Roughly, that of its beginning will do.
    pub(super) fn loudness(&self, dir: &Path, care: Care) -> Result<Option<f64>> {
        if self.live.is_some() {
            let mut meter = Meter::default();
            meter.hear(&self.read(0, BLOCK.min(self.count))?);
            return Ok(loudness(&meter.energies));
        }
        let known = (care == Care::Rough).then(|| self.known(dir)).flatten();
        let beginning = || if care == Care::Rough { self.clone().cut(BLOCK).scan(dir) } else { self.scan(dir) };
        Ok(known.map_or_else(beginning, Ok)?.lufs)
    }

    /// Listens to all of it, once.
    pub(super) fn scan(&self, dir: &Path) -> Result<Scan> {
        if let Some(known) = self.known(dir) {
            return Ok(known);
        }
        let file = self.scan_file(dir);
        let (mut meter, mut at, mut first, mut end) = (Meter::default(), 0, None, 0);
        stream(&self.path, self.from, self.count, &mut |part| {
            let is_heard = |s: &[f32; 2]| s[0].abs().max(s[1].abs()) > SILENCE;
            let frames = part.as_chunks::<2>().0;
            first = first.or_else(|| frames.iter().position(is_heard).map(|i| at + i));
            end = frames.iter().rposition(is_heard).map_or(end, |i| at + i + 1);
            at += frames.len();
            meter.hear(part);
        })?;
        let scan = Scan { lufs: loudness(&meter.energies), first: first.unwrap_or(0), end, energies: meter.energies };
        written(&file, serde_json::to_string(&scan)?.as_bytes())?;
        Ok(scan)
    }
}

pub(super) fn name_of(what: &str) -> String {
    blake3::hash(what.as_bytes()).to_hex()[..32].to_string()
}

pub(super) fn written(file: &Path, bytes: &[u8]) -> Result<()> {
    let folder = file.parent().context("a file has a folder")?;
    std::fs::create_dir_all(folder).with_context(|| folder.display().to_string())?;
    let part = part_of(file, "");
    let saved = std::fs::write(&part, bytes).and_then(|()| system::settle(&part, file));
    saved.inspect_err(|_| drop(std::fs::remove_file(&part))).with_context(|| file.display().to_string())
}

/// ffmpeg's own step from mono to stereo lowers the sound by 3 dB. A track that begins late gets the silence before it, and one with
/// gaps keeps its length.
fn filter(path: &Path) -> Result<String> {
    let channels = video::glance(path)?.channels;
    let stereo = if channels == 1 { "pan=stereo|c0=c0|c1=c0" } else { "aformat=channel_layouts=stereo" };
    Ok(format!("aresample=48000:async=1:first_pts=0,{stereo}"))
}

/// All the sound of a file, in one that can be entered anywhere. Where more channels are folded into two, their sum may be higher than
/// whole numbers can say, and ffmpeg would make all of it quieter for that.
fn whole(dir: &Path, path: &Path, hash: &str, is_folded: bool) -> Result<PathBuf> {
    let ending = if is_folded { ".w64" } else { ".flac" };
    let file = dir.join(SOUND).join(format!("whole-{}{ending}", &hash[..hash.len().min(32)]));
    if file.is_file() {
        system::touch(&file);
        return Ok(file);
    }
    std::fs::create_dir_all(dir.join(SOUND))?;
    let part = part_of(&file, ending);
    let mut c = video::ffmpeg();
    c.arg("-i").arg(literal(path)).args(["-map", "0:a:0", "-af"]);
    if is_folded {
        c.args([&format!("{}:sample_fmts=fltp", filter(path)?), "-c:a", "pcm_f32le", "-f", "w64"]);
    } else {
        c.args([&filter(path)?, "-sample_fmt", "s32", "-c:a", "flac", "-compression_level", "2"]);
    }
    c.arg(literal(&part));
    let out = c.stdin(Stdio::null()).output().context("ffmpeg")?;
    let made = || -> Result<()> {
        ensure!(out.status.success(), "{}: {}", path.display(), String::from_utf8_lossy(&out.stderr).trim());
        Ok(system::settle(&part, &file)?)
    };
    made().inspect_err(|_| drop(std::fs::remove_file(&part)))?;
    Ok(file)
}

/// Gives the frames from a place of a file on to `f`, in parts, until so many have come or the file ends.
fn stream(path: &Path, from: usize, count: usize, f: &mut dyn FnMut(&[f32])) -> Result<()> {
    if count == 0 {
        return Ok(());
    }
    // ffmpeg enters at a whole second, where the samples of every usual rate lie on each other: the same frame always comes out the
    // same, from wherever the reading began. What a decoder needs to get going lies in the second before.
    let second = (from / RATE).saturating_sub(1);
    let mut skip = from - second * RATE;
    let mut c = video::ffmpeg();
    c.args(["-ss", &second.to_string(), "-t", &format!("{:.6}", (skip + count) as f64 / RATE as f64 + 0.05), "-i"]).arg(literal(path));
    c.args(["-map", "0:a:0", "-af", &filter(path)?, "-f", "f32le", "-"]);
    let mut left = count;
    run(c, path, &mut |sound| {
        let skipped = skip.min(sound.len() / 2);
        skip -= skipped;
        let taken = left.min(sound.len() / 2 - skipped);
        left -= taken;
        f(&sound[skipped * 2..(skipped + taken) * 2]);
    })
}

/// Gives what an ffmpeg that reads `path` writes as 32 bit numbers to `f`, in parts of an even length.
pub(super) fn run(mut c: Command, path: &Path, f: &mut dyn FnMut(&[f32])) -> Result<()> {
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().context("ffmpeg")?;
    let (mut pipe, mut says) = (child.stdout.take().context("no pipe from ffmpeg")?, child.stderr.take().context("no pipe")?);
    system::widen(&pipe);
    let mut bytes = vec![0u8; 1 << 16];
    let mut sound = Vec::with_capacity(bytes.len() / 4);
    let mut held = 0;
    loop {
        let got = pipe.read(&mut bytes[held..])?;
        // A sound with one side may end on half of a pair.
        let whole = if got == 0 { held / 4 * 4 } else { (held + got) / 8 * 8 };
        sound.clear();
        sound.extend(bytes[..whole].as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)));
        f(&sound);
        if got == 0 {
            break;
        }
        bytes.copy_within(whole..held + got, 0);
        held = held + got - whole;
    }
    let mut said = String::new();
    let _ = says.read_to_string(&mut said);
    let status = child.wait()?;
    ensure!(status.success(), "{}: ffmpeg failed ({status}): {}", path.display(), said.trim());
    Ok(())
}

fn frames(path: &Path, from: usize, count: usize) -> Result<Vec<f32>> {
    let mut all = Vec::with_capacity(count * 2);
    stream(path, from, count, &mut |part| all.extend_from_slice(part))?;
    all.resize(count * 2, 0.0);
    Ok(all)
}

/// The energies of a sound after its first samples, which only let the meter settle.
fn energies_of(sound: &[f32], lead: usize) -> Vec<f64> {
    let mut meter = Meter::default();
    meter.hear(&sound[..lead]);
    meter.begin();
    meter.hear(&sound[lead..]);
    meter.energies
}

/// Writes a sound that comes in parts as a file that can be entered anywhere, however long it is and however loud.
fn write_sound(file: &Path, make: Make) -> Result<()> {
    write_as(file, ".w64", 2, &["-c:a", "pcm_f32le", "-f", "w64"], make)
}

/// Gives a sound to another function, part by part.
type Make<'a> = &'a mut dyn FnMut(&mut dyn FnMut(&[f32]) -> Result<()>) -> Result<()>;

/// The same with other numbers of channels and ways to write it.
pub(super) fn write_as(file: &Path, ending: &str, channels: usize, how: &[&str], make: Make) -> Result<()> {
    let folder = file.parent().context("a file has a folder")?;
    std::fs::create_dir_all(folder).with_context(|| folder.display().to_string())?;
    let part = part_of(file, ending);
    let mut c = video::ffmpeg();
    c.args(["-f", "f32le", "-ar", "48000", "-ac", &channels.to_string(), "-i", "-"]).args(how).arg(literal(&part));
    let mut work = || -> Result<()> {
        let mut child = c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().context("ffmpeg")?;
        let mut pipe = std::io::BufWriter::with_capacity(1 << 20, child.stdin.take().context("no pipe to ffmpeg")?);
        let given = make(&mut |sound| sound.iter().try_for_each(|s| pipe.write_all(&s.to_le_bytes())).context("ffmpeg takes no more"));
        let given = given.and_then(|()| pipe.flush().context("ffmpeg takes no more"));
        drop(pipe);
        let out = child.wait_with_output()?;
        ensure!(out.status.success(), "{}: {}", file.display(), String::from_utf8_lossy(&out.stderr).trim());
        given?;
        Ok(system::settle(&part, file)?)
    };
    work().inspect_err(|_| drop(std::fs::remove_file(&part)))
}

/// A sound that was worked out in memory, as a file that can be entered anywhere.
pub(super) fn taped(dir: &Path, what: &str, make: impl FnOnce() -> Result<Vec<f32>>) -> Result<Tape> {
    let hash = name_of(&format!("{RECIPE} {what}"));
    let file = dir.join(SOUND).join(format!("paced-{hash}.wav"));
    if file.is_file() {
        system::touch(&file);
    } else {
        save(&file, &make()?)?;
    }
    let count = (video::glance(&file)?.seconds * RATE as f64).round() as usize;
    Ok(Tape { path: file, hash, from: 0, count, turns: None, live: None })
}

/// What stands for a mix: the blocks it is made of, and how many frames it has.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Blocks {
    pub frames: usize,
    /// Names in the folder of the sounds. Parts that sound the same have the same one.
    pub files: Vec<String>,
    /// How loud all of it is, if it was brought to a level.
    #[serde(skip)]
    pub lufs: Option<f64>,
    /// What brought the voices, and then the whole film, to their loudness, in dB.
    #[serde(skip)]
    pub(super) levels: (f64, f64),
}

/// How loud a block is before the gain of the whole film.
#[derive(Serialize, Deserialize, Clone)]
struct Loud {
    energies: Vec<f64>,
    peak: f32,
}

pub(super) struct Mixer<'a> {
    dir: &'a Path,
    folder: PathBuf,
    lines: &'a [Line],
    music: MusicLevel,
    voice: f64,
    total: usize,
    names: Vec<String>,
    /// What is done to all of the film, and how loud it counts as.
    whole: Option<(Treat, f64)>,
    /// Frames that are mixed behind a block.
    tail: usize,
}

impl Line {
    /// Frames for which it is heard after its end.
    fn tail(&self) -> usize {
        self.room.map_or(0, Room::tail)
    }
}

/// The treatment of the whole film. Its loudness is that of speech, which is known before anything is mixed: if it followed from the
/// result, both would chase each other.
fn of_master(master: Option<Master>, speech: f64) -> Option<(Treat, f64)> {
    let master = master?;
    let treat = Treat { tone: master.tone, compress: master.compress, ..Treat::default() };
    Some((treat.own()?, speech))
}

/// Makes every block of a film that is not there yet, and tells all of them. `total` is its length in frames. `speech` is the
/// loudness to which all voices together are brought, if there is a master level.
pub(super) fn mixed(
    dir: &Path,
    lines: &[Line],
    talk: &[(f64, f64, String)],
    total: usize,
    master: Option<Master>,
    speech: f64,
) -> Result<Blocks> {
    let voices: Vec<&Line> = lines.iter().filter(|line| line.is_voice).collect();
    let scans = each(&voices, |line| line.tape.scan(dir)).into_iter().collect::<Result<Vec<_>>>()?;
    // They speak one after the other, so what is heard of all is what is heard of each.
    let energies: Vec<f64> = scans.iter().flat_map(|scan| scan.energies.iter().copied()).collect();
    let voice = master.and_then(|_| loudness(&energies)).map_or(0.0, |lufs| fine(speech - lufs));
    let mut mixer = Mixer {
        dir,
        folder: dir.join(SOUND),
        lines,
        music: MusicLevel::new(talk),
        voice,
        total,
        names: Vec::new(),
        whole: of_master(master, speech),
        tail: TAIL,
    };
    std::fs::create_dir_all(&mixer.folder).with_context(|| mixer.folder.display().to_string())?;
    mixer.names = (0..total.div_ceil(BLOCK)).map(|i| mixer.name(i)).collect();
    mixer.finished(master)
}

fn fine(gain: f64) -> f64 {
    (gain / FINE).round() * FINE
}

/// What the peaks of a film are held under, as a factor of full scale.
pub(super) fn held(master: Master) -> f32 {
    amplitude(master.peak - 0.3)
}

impl<'a> Mixer<'a> {
    /// One that only makes blocks for six speakers. Three limiters look ahead there, one after the other.
    pub(super) fn for_six(
        dir: &'a Path,
        lines: &'a [Line],
        talk: &[(f64, f64, String)],
        total: usize,
        master: Option<Master>,
        speech: f64,
        voice: f64,
    ) -> Mixer<'a> {
        let (folder, music, whole) = (dir.join(SOUND), MusicLevel::new(talk), of_master(master, speech));
        Mixer { dir, folder, lines, music, voice, total, names: Vec::new(), whole, tail: 3 * TAIL }
    }

    /// Front, middle and back of a block with what lies around it, and where it lies in there.
    pub(super) fn six(&self, i: usize, gain: f64, held: Option<f32>) -> Result<([Vec<f32>; 3], std::ops::Range<usize>)> {
        let (from, to) = self.window(i);
        let mut pairs = Pairs::new((to - from) * 2);
        let sum = self.sum(i, Some(&mut pairs), |lines, read| lines.iter().map(read).collect())?;
        Ok((pairs.finish(sum, amplitude(gain), held), self.inside(i)))
    }

    /// The frames of the film that are mixed for a block: also some before it and behind it.
    fn window(&self, i: usize) -> (usize, usize) {
        let start = (i * BLOCK).saturating_sub(LEAD);
        (start, ((i + 1) * BLOCK).min(self.total) + self.tail)
    }

    fn length(&self, i: usize) -> usize {
        BLOCK.min(self.total - i * BLOCK)
    }

    fn heard(&self, i: usize) -> impl Iterator<Item = &Line> {
        let (from, to) = self.window(i);
        self.lines.iter().filter(move |line| line.start < to && line.start + line.tape.count() + line.tail() > from)
    }

    /// Follows all that can be heard in a block and where, counted from its start: a block keeps its name when it moves with
    /// everything in it.
    fn name(&self, i: usize) -> String {
        let (from, to) = self.window(i);
        // Silence lasts from before the first block on.
        let mut what = format!("block {RECIPE} {} {}", self.length(i), (i * BLOCK - from).min(LEAD));
        for line in self.heard(i) {
            let Tape { hash, from: begins, count, turns, .. } = &line.tape;
            let gain = line.gain + if line.is_voice { self.voice } else { 0.0 };
            let at = line.start as i64 - (i * BLOCK) as i64;
            what += &format!(" | {hash} {begins} {count} {turns:?} {at} {gain:.4} {:?}", line.fades);
            if line.under < 0.0 {
                what += &format!(" {} {:?}", line.under, self.music.near(from, to, i * BLOCK));
            }
            if line.under_tone < 0.0 {
                what += &format!(" tone {} {:?}", line.under_tone, self.music.near(from, to, i * BLOCK));
            }
            if let Some(room) = line.room {
                what += &format!(" {room:?}");
            }
            if let Some(live) = line.tape.live {
                what += &format!(" {live:?}");
            }
        }
        if let Some(whole) = self.whole {
            what += &format!(" || {whole:?}");
        }
        name_of(&what)
    }

    /// The sum of everything around a block, without the gain of the whole film.
    fn mix(&self, i: usize) -> Result<Vec<f32>> {
        let kept = self.folder.join(format!("{}.mix", self.names[i]));
        if let Ok(bytes) = std::fs::read(&kept) {
            return Ok(bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect());
        }
        // One after the other: several blocks are made at the same time.
        self.sum(i, None, |lines, read| lines.iter().map(read).collect())
    }

    /// What `mix` makes. `all` reads the lines. `pairs` gets what of it is not for the two speakers in front.
    fn sum(
        &self,
        i: usize,
        mut pairs: Option<&mut Pairs>,
        all: impl FnOnce(&[&Line], &(dyn Fn(&&Line) -> Result<Vec<f32>> + Sync)) -> Vec<Result<Vec<f32>>>,
    ) -> Result<Vec<f32>> {
        let (from, to) = self.window(i);
        let mut sum = vec![0.0f32; (to - from) * 2];
        // What goes around in a room began before the window.
        let part = |line: &Line| {
            let end = (line.start + line.tape.count()).min(to);
            (line.start.max(from.saturating_sub(line.tail())).min(end), end)
        };
        let lines: Vec<&Line> = self.heard(i).collect();
        let read = |line: &&Line| {
            let (first, end) = part(line);
            line.tape.read(first - line.start, end - first)
        };
        for (line, own) in lines.iter().zip(all(&lines, &read)) {
            let mut own = own?;
            let (count, (first, end)) = (line.tape.count(), part(line));
            let gain = amplitude(line.gain + if line.is_voice { self.voice } else { 0.0 });
            let [up, down] = line.fades;
            let levels = (line.under < 0.0).then(|| self.music.levels(first, end - first, line.under));
            let share = |n: usize, of: usize| if n < of { n as f32 / of as f32 } else { 1.0 };
            if line.under_tone < 0.0 {
                clear_for_speech(&mut own, &self.music.levels(first, end - first, line.under_tone));
            }
            for (n, s) in own.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let at = first - line.start + n;
                let gain = gain * share(at, up) * share(count - 1 - at, down) * levels.as_ref().map_or(1.0, |levels| levels[n]);
                *s = [s[0] * gain, s[1] * gain];
            }
            let mut add = |own: &[f32], place: Place| {
                // Before the window lies only what the room has to know.
                let skipped = from.saturating_sub(first).min(own.len() / 2);
                let at = (first + skipped - from) * 2;
                sum[at..].iter_mut().zip(&own[skipped * 2..]).for_each(|(sum, s)| *sum += s);
                if let Some(pairs) = &mut pairs {
                    pairs.add(at, &own[skipped * 2..], place);
                }
            };
            add(&own, line.place);
            if let Some(room) = line.room {
                own.resize(((end + line.tail()).min(to) - first) * 2, 0.0);
                add(&room.around(&own), line.place.of_room());
            }
        }
        if let Some((treat, loudness)) = self.whole {
            let mut chain = Chain::new(treat, loudness, 0.0);
            match pairs {
                Some(pairs) => chain.run_with(&mut sum, [&mut pairs.middle, &mut pairs.back]),
                None => chain.run(&mut sum),
            }
        }
        Ok(sum)
    }

    /// Where a block lies in its window.
    fn inside(&self, i: usize) -> std::ops::Range<usize> {
        let before = i * BLOCK - self.window(i).0;
        before * 2..(before + self.length(i)) * 2
    }

    fn measured(&self, i: usize, sound: &[f32]) -> Loud {
        let inside = self.inside(i);
        let mut meter = Meter::default();
        meter.hear(&sound[..inside.start]);
        meter.begin();
        meter.hear(&sound[inside.clone()]);
        Loud { energies: meter.energies, peak: level::peak(&sound[inside]) }
    }

    /// How loud each block is, listened to once. What is mixed for that stays until the block is finished.
    fn louds(&self) -> Result<Vec<Loud>> {
        let all: Vec<usize> = (0..self.names.len()).collect();
        let once = self.once(&all);
        let file = |i: usize| self.folder.join(format!("{}.loud", self.names[i]));
        let read = |i: usize| std::fs::read(file(i)).ok().and_then(|text| serde_json::from_slice::<Loud>(&text).ok());
        let missing: Vec<usize> = once.into_iter().filter(|i| read(*i).is_none()).collect();
        for made in each(&missing, |i| {
            // Who plays the film hears a rough mix meanwhile.
            give_way(self.dir);
            let sound = self.mix(*i)?;
            let loud = self.measured(*i, &sound);
            let bytes: Vec<u8> = sound.iter().flat_map(|s| s.to_le_bytes()).collect();
            written(&self.folder.join(format!("{}.mix", self.names[*i])), &bytes)?;
            written(&file(*i), serde_json::to_string(&loud)?.as_bytes())
        }) {
            made?;
        }
        all.into_iter()
            .map(|i| {
                system::touch(&file(i));
                read(i).with_context(|| format!("the cache of block {i} is gone"))
            })
            .collect()
    }

    /// One of all that sound the same.
    fn once(&self, all: &[usize]) -> Vec<usize> {
        let mut seen = HashSet::new();
        all.iter().copied().filter(|i| seen.insert(&self.names[*i])).collect()
    }

    fn finished(&self, master: Option<Master>) -> Result<Blocks> {
        let all: Vec<usize> = (0..self.names.len()).collect();
        let (mut gain, mut told) = (0.0, None);
        let most = master.map(held);
        if let (Some(master), Some(most)) = (master, most) {
            let louds = self.louds()?;
            let energies = |louds: &[Loud]| louds.iter().flat_map(|loud| loud.energies.iter().copied()).collect::<Vec<f64>>();
            if let Some(lufs) = loudness(&energies(&louds)) {
                gain = fine(master.lufs - lufs);
                told = Some(lufs + gain);
                // A limiter takes some loudness away, so what is missing is added and tried again.
                for _ in 0..4 {
                    let factor = amplitude(gain);
                    let held: Vec<usize> = all.iter().copied().filter(|i| louds[*i].peak * factor > most).collect();
                    if held.is_empty() {
                        break;
                    }
                    let once = self.once(&held);
                    let limited = each(&once, |i| self.limited(*i, gain, most)).into_iter().collect::<Result<Vec<_>>>()?;
                    let of = |i: usize| once.iter().position(|one| self.names[*one] == self.names[i]).map(|at| limited[at].clone());
                    let square = f64::from(factor).powi(2);
                    let now: Vec<f64> = all
                        .iter()
                        .flat_map(|i| of(*i).unwrap_or_else(|| louds[*i].energies.iter().map(|e| e * square).collect()))
                        .collect();
                    let Some(lufs) = loudness(&now) else { break };
                    told = Some(lufs);
                    if (master.lufs - lufs).abs() <= 0.1 {
                        break;
                    }
                    gain = fine(gain + master.lufs - lufs);
                }
            }
        }
        if let Some(master) = master {
            // For a rough mix, which begins before all of the film can be measured. Without it that one measures a few places.
            let _ = written(&levels_file(&self.folder, master), serde_json::to_string(&(self.voice, gain))?.as_bytes());
        }
        let peak = master.map_or(String::new(), |master| format!(" {}", master.peak));
        let name = |i: usize| format!("{}.pcm", name_of(&format!("{} {gain:.3}{peak}", self.names[i])));
        let files: Vec<String> = all.iter().map(|i| name(*i)).collect();
        let missing: Vec<usize> = self.once(&all).into_iter().filter(|i| !self.folder.join(&files[*i]).is_file()).collect();
        for made in each(&missing, |i| self.finish(*i, self.mix(*i)?, gain, most, &self.folder.join(&files[*i]))) {
            made?;
        }
        for (i, file) in files.iter().enumerate() {
            system::touch(&self.folder.join(file));
            let _ = std::fs::remove_file(self.folder.join(format!("{}.mix", self.names[i])));
        }
        Ok(Blocks { frames: self.total, files, lufs: told, levels: (self.voice, gain) })
    }

    /// Writes a block as it is heard.
    fn finish(&self, i: usize, mut sound: Vec<f32>, gain: f64, most: Option<f32>, file: &Path) -> Result<()> {
        let factor = amplitude(gain);
        sound.iter_mut().for_each(|s| *s *= factor);
        if let Some(most) = most {
            level::limit(&mut sound, most);
        }
        written(file, &bytes(&sound[self.inside(i)]))
    }

    /// The energies of a block when its peaks are held.
    fn limited(&self, i: usize, gain: f64, most: f32) -> Result<Vec<f64>> {
        let file = self.folder.join(format!("{}.loud", name_of(&format!("held {} {gain:.3} {most}", self.names[i]))));
        if let Some(known) = std::fs::read(&file).ok().and_then(|text| serde_json::from_slice(&text).ok()) {
            system::touch(&file);
            return Ok(known);
        }
        let mut sound = self.mix(i)?;
        let factor = amplitude(gain);
        sound.iter_mut().for_each(|s| *s *= factor);
        level::limit(&mut sound, most);
        let energies = self.measured(i, &sound).energies;
        written(&file, serde_json::to_string(&energies)?.as_bytes())?;
        Ok(energies)
    }
}

/// Two sides with 16 bits each. A little noise, always the same, takes the place of the steps that quiet sounds would have.
fn bytes(sound: &[f32]) -> Vec<u8> {
    let mut chance = 0x9e37_79b9u32;
    let mut roll = || {
        chance ^= chance << 13;
        chance ^= chance >> 17;
        chance ^= chance << 5;
        (chance >> 8) as f32 / (1 << 24) as f32
    };
    let of = |s: &f32| {
        // Silence stays silent.
        let noise = if *s == 0.0 { 0.0 } else { roll() - roll() };
        ((s * 32767.0 + noise).round().clamp(-32768.0, 32767.0) as i16).to_le_bytes()
    };
    sound.iter().flat_map(of).collect()
}

impl Blocks {
    /// The bytes of a WAV file with this sound.
    pub fn size(&self) -> u64 {
        44 + self.frames as u64 * WIDE
    }

    fn head(&self) -> [u8; 44] {
        let data = u32::try_from(self.frames as u64 * WIDE).unwrap_or(u32::MAX - 36);
        let rate = RATE as u32;
        let mut head = [0; 44];
        let parts: [&[u8]; 13] = [
            b"RIFF",
            &(data + 36).to_le_bytes(),
            b"WAVE",
            b"fmt ",
            &16u32.to_le_bytes(),
            &1u16.to_le_bytes(),
            &2u16.to_le_bytes(),
            &rate.to_le_bytes(),
            &(rate * WIDE as u32).to_le_bytes(),
            &(WIDE as u16).to_le_bytes(),
            &16u16.to_le_bytes(),
            b"data",
            &data.to_le_bytes(),
        ];
        let mut at = 0;
        for part in parts {
            head[at..at + part.len()].copy_from_slice(part);
            at += part.len();
        }
        head
    }

    /// Writes a part of that WAV file, which need not exist, out of the blocks in this folder.
    pub fn send(&self, folder: &Path, from: u64, count: u64, to: &mut dyn Write) -> Result<()> {
        self.send_of(&|i| Ok(folder.join(self.files.get(i).context("the sound has ended")?)), from, count, to)
    }

    /// The same of blocks that `file` makes when they are wanted.
    fn send_of(&self, file: &dyn Fn(usize) -> Result<PathBuf>, from: u64, count: u64, to: &mut dyn Write) -> Result<()> {
        let (mut at, end) = (from, (from + count).min(self.size()));
        if at < 44 {
            let until = end.min(44);
            to.write_all(&self.head()[at as usize..until as usize])?;
            at = until;
        }
        while at < end {
            let long = BLOCK as u64 * WIDE;
            let (block, inside) = ((at - 44) / long, (at - 44) % long);
            let count = (long - inside).min(end - at);
            let path = file(block as usize)?;
            let mut file = std::fs::File::open(&path).with_context(|| path.display().to_string())?;
            file.seek(SeekFrom::Start(inside))?;
            ensure!(std::io::copy(&mut file.take(count), to)? == count, "{} is too short", path.display());
            at += count;
        }
        Ok(())
    }

    /// Only the frames from one to another, as a WAV file.
    pub(super) fn save(&self, folder: &Path, (from, to): (usize, usize), file: &Path) -> Result<()> {
        let (from, to) = (from.min(self.frames), to.min(self.frames));
        let part = part_of(file, ".wav");
        let save = || -> Result<()> {
            let mut out = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(&part)?);
            out.write_all(&Blocks { frames: to - from, files: Vec::new(), lufs: None, levels: (0.0, 0.0) }.head())?;
            self.send(folder, 44 + from as u64 * WIDE, (to - from) as u64 * WIDE, &mut out)?;
            out.flush()?;
            drop(out);
            Ok(system::settle(&part, file)?)
        };
        save().inspect_err(|_| drop(std::fs::remove_file(&part))).with_context(|| file.display().to_string())
    }
}

/// What can be heard around a block: its lines, and when someone speaks there.
pub(super) type Around = (Vec<Line>, Vec<(f64, f64, String)>);

/// The sound of a film for somebody who wants to hear it now: each block is made when the player comes to it, and nothing that would
/// need all of the film is known exactly. The careful mix takes its place as soon as it is there.
pub struct Rough {
    dir: PathBuf,
    /// Tells what is heard between two seconds.
    around: Box<dyn Fn(f64, f64) -> Result<Around> + Send + Sync>,
    total: usize,
    master: Option<Master>,
    speech: f64,
    /// What brings the voices, and then the whole film, to their loudness, in dB.
    voice: f64,
    gain: f64,
}

fn levels_file(folder: &Path, master: Master) -> PathBuf {
    let treat = of_master(Some(master), 0.0).map_or(String::new(), |whole| format!("-{}", &name_of(&format!("{whole:?}"))[..8]));
    folder.join(format!("levels-{}-{}{treat}.json", master.lufs, master.peak))
}

impl Rough {
    /// Ready to be played from this second on.
    pub(super) fn new(
        dir: &Path,
        around: Box<dyn Fn(f64, f64) -> Result<Around> + Send + Sync>,
        total: usize,
        master: Option<Master>,
        speech: f64,
        second: f64,
    ) -> Result<Rough> {
        std::fs::create_dir_all(dir.join(SOUND))?;
        let mut rough = Rough { dir: dir.into(), around, total, master, speech, voice: 0.0, gain: 0.0 };
        let Some(master) = master else { return rough.ready(second).map(|_| rough) };
        let known = std::fs::read(levels_file(&dir.join(SOUND), master)).ok();
        if let Some((voice, gain)) = known.and_then(|text| serde_json::from_slice::<(f64, f64)>(&text).ok()) {
            (rough.voice, rough.gain) = (voice, gain);
            return rough.ready(second).map(|_| rough);
        }
        // How loud the film is as a whole is guessed from where it begins to play and from a place far from there.
        let (here, blocks) = (rough.place(second), total.div_ceil(BLOCK).max(1));
        let mut places = vec![here, (here + blocks / 2) % blocks];
        places.dedup();
        let arounds = each(&places, |i| rough.near(*i)).into_iter().collect::<Result<Vec<_>>>()?;
        let voices: Vec<&Line> = arounds.iter().flat_map(|(lines, _)| lines).filter(|line| line.is_voice).collect();
        let scans = each(&voices, |line| line.tape.scan(dir)).into_iter().collect::<Result<Vec<_>>>()?;
        let energies: Vec<f64> = scans.iter().flat_map(|scan| scan.energies.iter().copied()).collect();
        rough.voice = loudness(&energies).map_or(0.0, |lufs| fine(speech - lufs));
        let all: Vec<_> = places.iter().zip(&arounds).collect();
        let sums = each(&all, |(i, around)| rough.mixer(around).sum(**i, None, |lines, read| each(lines, read)));
        let sums = sums.into_iter().collect::<Result<Vec<_>>>()?;
        let energies =
            all.iter().zip(&sums).flat_map(|((i, around), sum)| rough.mixer(around).measured(**i, sum).energies).collect::<Vec<_>>();
        // A quiet place is not made as loud as a whole film.
        rough.gain = loudness(&energies).map_or(0.0, |lufs| fine((master.lufs - lufs).clamp(-15.0, 9.0)));
        // So that the film is as loud as now after every change, until all of it has been measured.
        let _ = written(&levels_file(&dir.join(SOUND), master), serde_json::to_string(&(rough.voice, rough.gain))?.as_bytes());
        for ((i, around), sum) in all.into_iter().zip(sums) {
            rough.made(*i, around, || Ok(sum))?;
        }
        Ok(rough)
    }

    fn place(&self, second: f64) -> usize {
        ((second.max(0.0) * RATE as f64) as usize / BLOCK).min(self.total.div_ceil(BLOCK).max(1) - 1)
    }

    /// Has the block made that is heard at this second, and tells which one it is.
    pub fn ready(&self, second: f64) -> Result<usize> {
        let place = self.place(second);
        self.block(place).map(|_| place)
    }

    fn near(&self, i: usize) -> Result<Around> {
        let second = |frame: usize| frame as f64 / RATE as f64;
        (self.around)(second((i * BLOCK).saturating_sub(LEAD)), second((i + 1) * BLOCK + TAIL))
    }

    fn mixer<'a>(&'a self, (lines, talk): &'a Around) -> Mixer<'a> {
        let (folder, music) = (self.dir.join(SOUND), MusicLevel::new(talk));
        Mixer {
            dir: &self.dir,
            folder,
            lines,
            music,
            voice: self.voice,
            total: self.total,
            names: Vec::new(),
            whole: of_master(self.master, self.speech),
            tail: TAIL,
        }
    }

    /// The file of a block, made now unless it is there.
    fn block(&self, i: usize) -> Result<PathBuf> {
        let around = self.near(i)?;
        self.made(i, &around, || self.mixer(&around).sum(i, None, |lines, read| each(lines, read)))
    }

    fn made(&self, i: usize, around: &Around, sum: impl FnOnce() -> Result<Vec<f32>>) -> Result<PathBuf> {
        let mixer = self.mixer(around);
        let most = self.master.map(held);
        let name = name_of(&format!("rough {} {:.3} {most:?}", mixer.name(i), self.gain));
        let file = mixer.folder.join(format!("{name}.pcm"));
        let turn = maker(&file);
        let _turn = turn.lock().unwrap_or_else(|broken| broken.into_inner());
        if file.is_file() {
            system::touch(&file);
        } else {
            mixer.finish(i, sum()?, self.gain, most, &file)?;
        }
        Ok(file)
    }

    /// The sound from a block on: a player reads the start of a file before it goes anywhere else in it, which would be made for nothing.
    fn from_block(&self, first: usize) -> Blocks {
        Blocks { frames: self.total.saturating_sub(first * BLOCK), files: Vec::new(), lufs: None, levels: (0.0, 0.0) }
    }

    pub fn size(&self, first: usize) -> u64 {
        self.from_block(first).size()
    }

    /// Writes a part of the WAV file that it stands for, which begins with this block. What is not made yet is made on the way.
    pub fn send(&self, first: usize, from: u64, count: u64, to: &mut dyn Write) -> Result<()> {
        self.from_block(first).send_of(&|i| self.block(first + i), from, count, to)
    }
}

/// Seconds of a block.
pub const LONG: usize = BLOCK / RATE;

const _: () = assert!(BLOCK % STEP == 0);
