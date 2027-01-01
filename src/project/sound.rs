//! Mixes the sound of one output into one file: voices, clip sound, music that goes down under speech, and effects.
//! The levels and the way music moves follow `tools/film.py` of `youtube-film-kit`, whose author agreed.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{ensure, Context, Result};

use super::check::{Finding, Severity};
use super::compile::{Compiled, Paced};
use super::format::{Master, Role, Script, SoundRole, Track, TrackAt};
use super::listen::heard;
use super::media::{content_hash, each, part_of, AT_ONCE, CLIPS};
use super::pace::{self, Pitch, Speed};
use super::{stretch, Project};
use crate::system;
use crate::video::{self, literal};

pub(super) const SOUND: &str = ".agentframes/cache/sound";
/// Goes into every key: raise it when the same film would sound different.
const RECIPE: u32 = 4;
const RATE: f64 = 48000.0;
/// Loudness of speech and of music on its own before the master level is set, in LUFS.
const SPEECH: f64 = -15.0;
const MUSIC: f64 = -20.0;
/// Loudness of the places that clips bring along.
const AMBIENCE: f64 = -21.0;
const BACKGROUND: f64 = -28.0;
/// A sound that starts later than this in its file, or an effect that goes on for longer than this after its scene, is told.
const LATE: f64 = 0.3;
/// Seconds in which music goes down before speech, and comes back after it.
const DOWN: f64 = 0.8;
const UP: f64 = 1.2;
/// Music stays down in pauses shorter than this, inside one scene and between two.
const PAUSE: f64 = 8.0;
const PAUSE_BETWEEN: f64 = 4.0;
/// Seconds over which the end of a loop turns into its start.
const CROSSFADE: f64 = 1.5;
/// Keeps a cut in a sound from clicking.
const EDGE: f64 = 0.01;
/// Quieter than this counts as silence at the ends of a loop: -50 dB.
const SILENCE: f32 = 0.003_162;

/// One channel at `listen::RATE`, to be measured and not to be heard.
pub(super) fn decode_mono(path: &Path) -> Result<Vec<f32>> {
    let mut c = video::ffmpeg();
    c.arg("-i").arg(literal(path)).args(["-map", "0:a:0", "-ac", "1", "-ar", "48000", "-f", "f32le", "-"]);
    let (bytes, _) = pipe(c, &[])?;
    Ok(bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect())
}

/// Interleaved left and right.
type Stereo = Vec<f32>;

/// A sound with its place in the film.
struct Piece {
    src: PathBuf,
    /// Where it starts in the source, and how long it plays at most.
    from: f64,
    seconds: f64,
    /// Where it does not play as fast as it was recorded.
    paced: Option<Paced>,
    /// Seconds of the film.
    at: f64,
    /// In dB, on top of the level its role gives it.
    volume: f64,
    fade_in: f64,
    fade_out: f64,
    role: Part,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Voice,
    /// Effects, and clips without a role: as loud as the file is.
    Plain,
    /// The sound of a clip that has a role in the film.
    Clip(SoundRole),
    Music {
        under: f64,
        is_loop: bool,
    },
}

/// The mix as a path from the project folder, or none if the film is silent. Tracks that cannot be used give findings,
/// which name no output.
pub fn mix(p: &Project, script: &Script, compiled: &Compiled) -> Result<(Option<String>, Vec<Finding>)> {
    let (pieces, found) = pieces(p, script, compiled);
    if pieces.is_empty() {
        return Ok((None, found));
    }
    let frames = compiled.film.scenes.iter().map(|scene| scene.frames).sum::<usize>();
    let total = (frames as f64 / script.fps * RATE).round() as usize;
    let talk = talk(p, &pieces, &compiled.talk);
    let mut what = format!("{RECIPE} {total} {:?} {talk:?}", script.master);
    for piece in &pieces {
        let hash = content_hash(&p.dir.join(CLIPS), &piece.src).with_context(|| piece.src.display().to_string())?;
        let Piece { from, seconds, at, volume, fade_in, fade_out, role, .. } = piece;
        what += &format!(" {hash} {from} {seconds} {at} {volume} {fade_in} {fade_out} {role:?}");
        if let Some(Paced { speed, played, .. }) = &piece.paced {
            what += &format!(" {} {played}", serde_json::to_string(speed)?);
        }
    }
    let name = format!("{SOUND}/{}.wav", &blake3::hash(what.as_bytes()).to_hex()[..32]);
    let file = p.dir.join(&name);
    if !file.is_file() {
        let mixed = mixed(&pieces, &talk, total, script.master)?;
        save(&file, &mixed)?;
    } else {
        system::touch(&file);
    }
    Ok((Some(name), found))
}

/// When someone speaks: the voices, and what is said in clips.
fn talk(p: &Project, pieces: &[Piece], voices: &[(f64, f64, String)]) -> Vec<(f64, f64, String)> {
    let mut all = voices.to_vec();
    for (n, piece) in pieces.iter().enumerate().filter(|(_, piece)| piece.role == Part::Clip(SoundRole::Speech)) {
        let end = piece.paced.as_ref().map_or(piece.from + piece.seconds, |paced| paced.file_at(piece.seconds));
        // A file that cannot be heard now is told where it is decoded.
        let speech = heard(&p.dir, &piece.src).map(|heard| heard.speech).unwrap_or_default();
        let inside = speech.into_iter().filter(|(from, to)| *from < end && *to > piece.from);
        let moved = |second: f64| {
            let second = second.clamp(piece.from.min(end), end);
            piece.at + piece.paced.as_ref().map_or(second - piece.from, |paced| paced.pace.played_at(second) - paced.played)
        };
        all.extend(inside.map(|(from, to)| (moved(from), moved(to), format!("clip {n}"))));
    }
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all
}

/// What is wrong with the tracks, without mixing them.
pub fn inspect(p: &Project, script: &Script, compiled: &Compiled) -> Vec<Finding> {
    pieces(p, script, compiled).1
}

fn pieces(p: &Project, script: &Script, compiled: &Compiled) -> (Vec<Piece>, Vec<Finding>) {
    let (mut pieces, mut found) = (Vec::new(), Vec::new());
    let plain = |src: PathBuf, from, seconds, at, volume, role| Piece {
        src,
        from,
        seconds,
        paced: None,
        at,
        volume,
        fade_in: EDGE,
        fade_out: EDGE,
        role,
    };
    for voice in &compiled.voices {
        let Some(audio) = voice.spoken.audio.clone() else { continue };
        let piece = plain(audio, voice.spoken.from, voice.spoken.seconds, voice.at, 0.0, Part::Voice);
        pieces.push(Piece { fade_in: 0.0, fade_out: 0.0, ..piece });
    }
    for sound in &compiled.sounds {
        // What is wrong with the file is told when the video itself is prepared.
        let src = p.dir.join(&sound.src);
        let Ok(media) = video::probe(&src) else { continue };
        let left = sound.paced.as_ref().map_or(media.seconds - sound.from, |paced| paced.pace.played_at(media.seconds) - paced.played);
        let seconds = sound.seconds.min(left);
        if media.channels > 0 && seconds > 0.0 {
            let role = sound.sound.role.map_or(Part::Plain, Part::Clip);
            let piece = plain(src, sound.from, seconds, sound.at, sound.sound.volume, role);
            // Where only the scene changes, the sound goes on.
            let edge = |is_there: bool| if is_there { EDGE } else { 0.0 };
            let (fade_in, fade_out) = (sound.fades.0.unwrap_or(edge(sound.starts)), sound.fades.1.unwrap_or(edge(sound.ends)));
            pieces.push(Piece { fade_in, fade_out, paced: sound.paced.clone(), ..piece });
        }
    }
    let scenes = p.script["scenes"].as_array();
    let is_scene = |id: &str| scenes.is_some_and(|scenes| scenes.iter().any(|scene| scene["id"] == id));
    for track in &script.audio {
        let place = format!("script/audio/{}", track.id);
        let found = std::cell::RefCell::new(&mut found);
        let finding = |code, message: String, fix: &str| Finding::error(code, &place, format!("{place}: {message}"), Some(fix.into()));
        let note = |code, message: String, fix: &str| found.borrow_mut().push(finding(code, message, fix));
        let warn = |code, message: String, fix: &str| {
            found.borrow_mut().push(Finding { severity: Severity::Warning, ..finding(code, message, fix) });
        };
        let at = match &track.at {
            TrackAt::Seconds(at) => *at,
            TrackAt::Scene { scene, offset } => match compiled.scenes.iter().find(|time| time.id == *scene) {
                Some(time) => time.first as f64 / script.fps + offset,
                // The scene may only be missing from this output, and the track goes with it.
                None if is_scene(scene) => continue,
                None => {
                    note("unknown-reference", format!("there is no scene \"{scene}\""), "use the id of a scene");
                    continue;
                }
            },
        };
        let src = p.dir.join(&track.src);
        if !src.is_file() {
            note("missing-file", format!("there is no file \"{}\"", track.src), "correct the path, which starts at the project folder");
            continue;
        }
        let seconds = match video::probe(&src) {
            Ok(media) if media.channels > 0 => media.seconds,
            Ok(_) => {
                note("invalid-value", format!("\"{}\" has no sound", track.src), "use a sound file");
                continue;
            }
            Err(e) => {
                note("invalid-value", format!("\"{}\" cannot be read: {e:#}", track.src), "use a sound file that ffmpeg can read");
                continue;
            }
        };
        let faults = faults(track, seconds);
        if faults.is_empty() {
            let mut piece = piece(track, src, seconds, at);
            // An effect belongs to the scene in which it starts.
            let scene = compiled.scenes.iter().find(|time| at < (time.first + time.frames) as f64 / script.fps - 1e-6);
            let end = scene.map_or(f64::MAX, |time| (time.first + time.frames) as f64 / script.fps);
            let is_last = compiled.scenes.last().is_none_or(|last| scene.is_some_and(|scene| scene.id == last.id));
            let over = piece.at + piece.seconds - end;
            if track.role == Role::Effect && over > LATE && !is_last {
                if track.carry == Some(false) {
                    (piece.seconds, piece.fade_out) = (end - piece.at, piece.fade_out.min(0.15));
                } else if track.carry.is_none() {
                    let next = "is still heard in the next scene for";
                    warn(
                        "sound-over-cut",
                        format!("it {next} {:.1} s", over),
                        "set `carry` to true if it may, or to false to end it there",
                    );
                }
            }
            // In what was written here, nothing is there by mistake.
            if track.r#in == 0.0 && track.synth.is_none() {
                if let Ok(heard) = heard(&p.dir, &piece.src) {
                    let start = heard.start();
                    if let Some(main) = heard.build_up().filter(|_| track.role == Role::Music) {
                        let message = format!("the music builds up for {:.0} s; its main part begins at {main:.2} s", main - heard.first);
                        warn("slow-start", message, "set `in` to that second, or to one just before it if the build-up is wanted");
                    } else if start > LATE {
                        let message = format!("the first {start:.2} s of the file are silent or only lead in");
                        warn("slow-start", message, "set `in` to that second");
                    }
                }
            }
            pieces.push(piece);
        }
        faults.into_iter().for_each(|(message, fix)| note("out-of-range", message, fix));
    }
    (pieces, found)
}

fn faults(track: &Track, seconds: f64) -> Vec<(String, &'static str)> {
    let mut faults = Vec::new();
    if !(track.r#in >= 0.0 && track.r#in < seconds) {
        let message = format!("`in` is {} s, but the file has {seconds} s", track.r#in);
        faults.push((message, "set `in` to a time inside the file"));
    }
    if track.out.is_some_and(|out| out <= track.r#in) {
        faults.push(("`out` is not after `in`".into(), "set `out` to a later time, or remove it"));
    }
    if track.fade_in < 0.0 || track.fade_out < 0.0 {
        faults.push(("a fade cannot be shorter than 0 s".into(), "set the fade to 0 or more"));
    }
    if track.under > 0.0 {
        faults.push(("`under` would make the music louder while someone speaks".into(), "set `under` to 0 or below"));
    }
    faults
}

fn piece(track: &Track, src: PathBuf, seconds: f64, at: f64) -> Piece {
    let role = match track.role {
        Role::Music => Part::Music { under: track.under, is_loop: track.r#loop },
        Role::Effect => Part::Plain,
    };
    let out = track.out.unwrap_or(seconds).min(seconds);
    // What would play before the film starts is skipped.
    let skipped = if track.r#loop { 0.0 } else { (-at).max(0.0) };
    let at = at.max(0.0);
    let speed = Speed::used(&track.speed);
    let paced = Paced::of(&track.speed, track.r#in, skipped, f64::MAX);
    let from = pace::reaches(speed, track.r#in, skipped);
    let seconds = (pace::takes(speed, track.r#in, out) - skipped).max(0.0);
    let (volume, fade_in, fade_out) = (track.volume, track.fade_in, track.fade_out);
    Piece { src, from, seconds, paced, at, volume, fade_in, fade_out, role }
}

/// How many dB something goes down while someone speaks.
fn lowered(role: Part) -> f64 {
    match role {
        Part::Music { under, .. } => under,
        Part::Clip(SoundRole::Ambience) => BACKGROUND - AMBIENCE,
        _ => 0.0,
    }
}

fn amplitude(db: f64) -> f32 {
    10f64.powf(db / 20.0) as f32
}

fn mixed(pieces: &[Piece], talk: &[(f64, f64, String)], total: usize, master: Option<Master>) -> Result<Stereo> {
    let mut sum: Stereo = vec![0.0; total * 2];
    let mut voices: Stereo = vec![0.0; total * 2];
    let start = |piece: &Piece| (piece.at * RATE).round() as usize;
    let heard: Vec<&Piece> = pieces.iter().filter(|piece| start(piece) < total && piece.seconds > 0.0).collect();
    // Some at a time, because a program decodes each, and not all, because they lie in memory. They are added in their order.
    let made = heard.chunks(AT_ONCE).flat_map(|some| some.iter().zip(each(some, |piece| levelled(piece, total - start(piece), master))));
    for (piece, made) in made {
        let (sound, level) = made?;
        let at = start(piece);
        let gain = amplitude(level + piece.volume);
        let into = if piece.role == Part::Voice { &mut voices } else { &mut sum };
        let into = &mut into[at * 2..];
        match piece.role {
            Part::Music { .. } | Part::Clip(SoundRole::Ambience) if lowered(piece.role) < 0.0 && !talk.is_empty() => {
                let under = lowered(piece.role);
                let levels = music_level(talk, total, 0.0, under);
                for (i, (o, s)) in into.chunks_exact_mut(2).zip(sound.chunks_exact(2)).enumerate() {
                    let gain = gain * levels[at + i];
                    o[0] += s[0] * gain;
                    o[1] += s[1] * gain;
                }
            }
            _ => into.iter_mut().zip(&sound).for_each(|(o, s)| *o += s * gain),
        }
    }
    let level = match master {
        Some(_) => loudness(&voices)?.map_or(0.0, |(lufs, _)| SPEECH - lufs),
        None => 0.0,
    };
    let gain = amplitude(level);
    sum.iter_mut().zip(&voices).for_each(|(o, s)| *o += s * gain);
    match master {
        Some(master) => mastered(sum, master),
        None => Ok(sum),
    }
}

/// The sound of a piece in the room that is left for it, and how many dB it has to be raised.
fn levelled(piece: &Piece, room: usize, master: Option<Master>) -> Result<(Stereo, f64)> {
    let mut sound = decode(piece)?;
    if let Part::Music { is_loop: true, .. } = piece.role {
        sound = looped(&sound, room);
    }
    sound.truncate(room * 2);
    // Without a master level nobody asked for other levels than those of the files.
    let level = match piece.role {
        Part::Music { .. } if master.is_some() => loudness(&sound)?.map_or(0.0, |(lufs, _)| MUSIC - lufs),
        Part::Clip(role) if master.is_some() => {
            // Raising a very quiet recording further would mostly raise its noise.
            let (wanted, most) = match role {
                SoundRole::Speech => (SPEECH, 20.0),
                SoundRole::Ambience => (AMBIENCE, 12.0),
                SoundRole::Background => (BACKGROUND, 12.0),
            };
            loudness(&sound)?.map_or(0.0, |(lufs, _)| (wanted - lufs).min(most))
        }
        _ => 0.0,
    };
    fade(&mut sound, piece.fade_in, piece.fade_out);
    Ok((sound, level))
}

/// How loud music is at every sample, as a factor: `solo` dB on its own, `under` dB while someone speaks.
pub fn music_level(talk: &[(f64, f64, String)], total: usize, solo: f64, under: f64) -> Vec<f32> {
    let mut spans: Vec<(f64, f64, &str)> = Vec::new();
    for (start, end, scene) in talk {
        match spans.last_mut() {
            Some(last) if start - last.1 < if last.2 == scene { PAUSE } else { PAUSE_BETWEEN } => {
                *last = (last.0, end.max(last.1), scene);
            }
            _ => spans.push((*start, *end, scene)),
        }
    }
    let mut levels = vec![amplitude(solo); total];
    let sample = |t: f64| ((t * RATE).max(0.0) as usize).min(total);
    for (start, end, _) in spans {
        let from = sample(start - DOWN);
        for (i, level) in levels[from..sample(end + UP).max(from)].iter_mut().enumerate() {
            let t = (from + i) as f64 / RATE;
            let share = ((t - start + DOWN) / DOWN).min((end + UP - t) / UP).clamp(0.0, 1.0);
            let share = share * share * (3.0 - 2.0 * share);
            *level = level.min(amplitude(solo + (under - solo) * share));
        }
    }
    levels
}

/// The sound again and again, each end turning into the next start, until it fills `room` samples.
fn looped(sound: &[f32], room: usize) -> Stereo {
    let is_heard = |s: &[f32]| s[0].abs().max(s[1].abs()) > SILENCE;
    let first = sound.chunks_exact(2).position(is_heard).unwrap_or(0);
    let last = sound.chunks_exact(2).rposition(is_heard).map_or(0, |i| i + 1);
    let once = &sound[first * 2..last * 2];
    let length = once.len() / 2;
    if length == 0 || length >= room {
        return once.to_vec();
    }
    let cross = ((CROSSFADE * RATE) as usize).min(length / 3);
    let step = length - cross;
    let mut all = vec![0.0; room * 2];
    for (turn, at) in (0..room).step_by(step.max(1)).enumerate() {
        for (i, s) in once.chunks_exact(2).enumerate().take(room - at) {
            let share = |i: usize| (i as f32 / cross.max(1) as f32 * std::f32::consts::FRAC_PI_2).sin();
            let coming = if turn > 0 && i < cross { share(i) } else { 1.0 };
            let going = if i >= step { share(length - i) } else { 1.0 };
            all[(at + i) * 2] += s[0] * coming * going;
            all[(at + i) * 2 + 1] += s[1] * coming * going;
        }
    }
    all
}

fn fade(sound: &mut [f32], fade_in: f64, fade_out: f64) {
    let length = sound.len() / 2;
    // The usual fade out is longer than many effects.
    let [up, down] = [fade_in, fade_out].map(|seconds| ((seconds * RATE) as usize).min(length / 2));
    for (i, s) in sound.chunks_exact_mut(2).enumerate() {
        let left = length - 1 - i;
        let share = |n: usize, of: usize| if n < of { n as f32 / of as f32 } else { 1.0 };
        let gain = share(i, up) * share(left, down);
        s[0] *= gain;
        s[1] *= gain;
    }
}

fn decode(piece: &Piece) -> Result<Stereo> {
    let Some(paced) = &piece.paced else { return decoded(piece, piece.from, piece.seconds) };
    // With a little more on both sides, which the methods look at.
    let begin = (paced.file_at(0.0) - 0.25).max(0.0);
    let end = paced.file_at(piece.seconds) + 0.25;
    let sound = decoded(piece, begin, end - begin)?;
    let count = (piece.seconds * RATE).round() as usize;
    let place = |n: usize| paced.file_at((n * stretch::STEP) as f64 / RATE) - begin;
    let places: Vec<f64> = (0..=count.div_ceil(stretch::STEP) + 1).map(place).collect();
    Ok(match paced.speed.pitch {
        Pitch::Keep => stretch::keep(&sound, &places, count),
        Pitch::Follow => stretch::follow(&sound, &places, count),
    })
}

fn decoded(piece: &Piece, from: f64, seconds: f64) -> Result<Stereo> {
    let name = || piece.src.display().to_string();
    let channels = video::probe(&piece.src).with_context(name)?.channels;
    // ffmpeg's own step from mono to stereo lowers the sound by 3 dB.
    let stereo = if channels == 1 { "pan=stereo|c0=c0|c1=c0" } else { "aformat=channel_layouts=stereo" };
    let mut c = video::ffmpeg();
    c.args(["-ss", &format!("{from:.6}"), "-t", &format!("{seconds:.6}"), "-i"]).arg(literal(&piece.src));
    c.args(["-map", "0:a:0", "-af", &format!("aresample=48000,{stereo}"), "-f", "f32le", "-"]);
    let (bytes, _) = pipe(c, &[]).with_context(name)?;
    Ok(samples(&bytes))
}

fn samples(bytes: &[u8]) -> Stereo {
    let mut all: Stereo = bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    all.truncate(all.len() / 2 * 2);
    all
}

/// Runs ffmpeg with these samples as its input, and returns what it wrote and what it said.
fn pipe(mut c: Command, input: &[f32]) -> Result<(Vec<u8>, String)> {
    c.stdin(if input.is_empty() { Stdio::null() } else { Stdio::piped() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn().context("ffmpeg")?;
    let (stdin, mut stdout, mut stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let (written, said) = std::thread::scope(|scope| {
        scope.spawn(move || {
            let Some(mut stdin) = stdin else { return };
            // A failed ffmpeg stops reading, which its status tells better.
            let _ = input.chunks(1 << 14).try_for_each(|part| {
                let bytes: Vec<u8> = part.iter().flat_map(|s| s.to_le_bytes()).collect();
                stdin.write_all(&bytes)
            });
        });
        let said = scope.spawn(move || {
            let mut said = Vec::new();
            let _ = stderr.as_mut().map(|stderr| stderr.read_to_end(&mut said));
            String::from_utf8_lossy(&said).into_owned()
        });
        let mut written = Vec::new();
        let _ = stdout.as_mut().map(|stdout| stdout.read_to_end(&mut written));
        (written, said.join().unwrap_or_default())
    });
    let status = child.wait()?;
    ensure!(status.success(), "ffmpeg failed ({status}): {}", said.trim());
    Ok((written, said))
}

fn from_samples(c: &mut Command) {
    c.args(["-f", "f32le", "-ar", "48000", "-ac", "2", "-i", "-"]);
}

/// Integrated loudness in LUFS and true peak in dBTP. `None` for silence, and for sound too short to have a loudness.
pub fn loudness(sound: &[f32]) -> Result<Option<(f64, f64)>> {
    if sound.iter().all(|s| *s == 0.0) {
        return Ok(None);
    }
    let mut c = system::command("ffmpeg");
    c.args(["-hide_banner", "-nostats"]);
    from_samples(&mut c);
    c.args(["-af", "ebur128=peak=true:framelog=quiet", "-f", "null", "-"]);
    let (_, said) = pipe(c, sound)?;
    let summary = said.rsplit("Summary:").next().unwrap_or_default();
    let value = |name: &str| {
        let line = summary.lines().find_map(|line| line.trim().strip_prefix(name))?;
        line.split_whitespace().next()?.parse::<f64>().ok()
    };
    let (Some(lufs), Some(peak)) = (value("I:"), value("Peak:")) else { return Ok(None) };
    Ok((lufs > -69.0).then_some((lufs, peak)))
}

/// Brings the sum to the master's loudness and holds its peaks under the limit.
fn mastered(sum: Stereo, master: Master) -> Result<Stereo> {
    let Some((lufs, peak)) = loudness(&sum)? else { return Ok(sum) };
    let mut gain = master.lufs - lufs;
    if peak + gain <= master.peak {
        let factor = amplitude(gain);
        return Ok(sum.into_iter().map(|s| s * factor).collect());
    }
    // A limiter takes some loudness away, so what is missing is added and tried again.
    let mut best = Vec::new();
    for _ in 0..4 {
        best = limited(&sum, gain, master.peak)?;
        let Some((lufs, _)) = loudness(&best)? else { break };
        if (master.lufs - lufs).abs() <= 0.1 {
            break;
        }
        gain += master.lufs - lufs;
    }
    Ok(best)
}

fn limited(sum: &[f32], gain: f64, peak: f64) -> Result<Stereo> {
    let mut c = video::ffmpeg();
    from_samples(&mut c);
    // At four times the rate the limiter also sees the peaks between samples. Coming back adds a little, hence the margin.
    let limit = amplitude(peak - 0.3);
    let filter =
        format!("volume={gain}dB,aresample=192000,alimiter=limit={limit}:attack=5:release=50:level=disabled:latency=1,aresample=48000");
    c.args(["-af", &filter, "-f", "f32le", "-ac", "2", "-"]);
    let mut all = samples(&pipe(c, sum)?.0);
    all.resize(sum.len(), 0.0);
    Ok(all)
}

/// Copies a part of a finished mix, given by its start and length.
pub fn cut(mix: &Path, (start, seconds): (f64, f64), to: &Path) -> Result<()> {
    let mut c = video::ffmpeg();
    c.args(["-ss", &format!("{start:.6}"), "-t", &format!("{seconds:.6}"), "-i"]).arg(literal(mix));
    c.args(["-c:a", "pcm_s24le"]).arg(literal(to));
    pipe(c, &[]).map(drop)
}

pub(super) fn save(file: &Path, sound: &[f32]) -> Result<()> {
    let folder = file.parent().context("a file has a folder")?;
    std::fs::create_dir_all(folder).with_context(|| folder.display().to_string())?;
    let part = part_of(file, ".wav");
    let mut c = video::ffmpeg();
    from_samples(&mut c);
    c.args(["-c:a", "pcm_s24le"]).arg(literal(&part));
    let saved = pipe(c, sound).and_then(|_| system::settle(&part, file).with_context(|| file.display().to_string()));
    saved.inspect_err(|_| drop(std::fs::remove_file(&part)))
}
