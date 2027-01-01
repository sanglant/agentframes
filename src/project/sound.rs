//! Mixes the sound of one output into one file: voices, clip sound, music that goes down under speech, and effects.
//! The levels and the way music moves follow `tools/film.py` of `youtube-film-kit`, whose author agreed.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use anyhow::{ensure, Context, Result};

use super::check::{rounded, Finding, Severity};
use super::compile::{Compiled, Paced};
use super::format::{Level, Master, Role, Script, SoundDefaults, SoundRole, Track, TrackAt};
use super::library;
use super::listen::{self, heard};
use super::media::{content_hash, each, part_of, CLIPS};
use super::mixer::{self, taped, Around, Care, Line, Tape};
pub use super::mixer::{Blocks, Rough, LONG};
use super::pace::{self, Pitch, Speed};
use super::surround::{Loudness, Place, Surround};
use super::tone::Treat;
use super::{stretch, Project};
use crate::system;
use crate::video::{self, literal};

pub const SOUND: &str = ".agentframes/cache/sound";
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
/// Keeps a cut in a sound from clicking.
const EDGE: f64 = 0.01;
/// Gives one channel at `listen::RATE`, to be measured and not to be heard, part by part.
pub(super) fn decode_mono(path: &Path, hear: &mut dyn FnMut(&[f32])) -> Result<()> {
    decode_part(path, 0.0, f64::INFINITY, hear)
}

/// The same from a second on, for so many.
pub(super) fn decode_part(path: &Path, from: f64, seconds: f64, hear: &mut dyn FnMut(&[f32])) -> Result<()> {
    let mut c = video::ffmpeg();
    if seconds.is_finite() {
        c.args(["-ss", &format!("{from:.3}"), "-t", &format!("{seconds:.3}")]);
    }
    c.arg("-i").arg(literal(path)).args(["-map", "0:a:0", "-ac", "1", "-ar", "48000", "-f", "f32le", "-"]);
    mixer::run(c, path, hear)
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
    treat: Treat,
    level: Level,
    /// The second of the film at which it ends at the latest.
    until: f64,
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

/// The mix as a WAV file, by its path from the project folder, or none if the film is silent. Tracks that cannot be used give
/// findings, which name no output.
pub fn mix(p: &Project, script: &Script, compiled: &Compiled) -> Result<(Option<String>, Vec<Finding>)> {
    let (made, mut found) = mixed(p, script, compiled)?;
    let Some((name, blocks)) = made else { return Ok((None, found)) };
    if let Some((lufs, master)) = blocks.lufs.zip(script.master).filter(|(lufs, master)| (lufs - master.lufs).abs() > 0.5) {
        let message = format!("script/master: the film is at {lufs:.1} LUFS instead of {}, because its peaks are held", master.lufs);
        let fix = "even it out with `compress` in `master`, or let it be quieter";
        let finding = Finding::error("loudness-missed", "script/master", message, Some(fix.into()));
        found.push(Finding { severity: Severity::Warning, ..finding });
    }
    let file = p.dir.join(&name);
    if file.metadata().is_ok_and(|data| data.len() == blocks.size()) {
        system::touch(&file);
    } else {
        blocks.save(&p.dir.join(SOUND), (0, blocks.frames), &file)?;
    }
    Ok((Some(name), found))
}

/// The blocks of a mix by the name of its WAV file, which need not exist.
pub fn blocks(dir: &Path, file: &str) -> Option<Blocks> {
    let list = dir.join(SOUND).join(Path::new(file).with_extension("blocks"));
    serde_json::from_slice(&std::fs::read(list).ok()?).ok()
}

/// A sound that plays from a second of the film on for so many, if it lasts that long, and the blocks it is made of.
pub type Made = Option<(String, Blocks)>;

/// The mix in blocks, with the name that its WAV file would have.
pub fn mixed(p: &Project, script: &Script, compiled: &Compiled) -> Result<(Made, Vec<Finding>)> {
    let (pieces, found) = pieces(p, script, compiled, Care::Exact);
    if pieces.is_empty() {
        return Ok((None, found));
    }
    let Lines { lines, talk, total } = lines(p, script, compiled, &pieces)?;
    let blocks = mixer::mixed(&p.dir, &lines, &talk, total, script.master, SPEECH)?;
    let text = serde_json::to_string(&blocks)?;
    let name = format!("{SOUND}/{}.wav", &blake3::hash(text.as_bytes()).to_hex()[..32]);
    let list = p.dir.join(&name).with_extension("blocks");
    if list.is_file() {
        system::touch(&list);
    } else {
        let part = part_of(&list, "");
        std::fs::write(&part, text).and_then(|()| system::settle(&part, &list)).with_context(|| list.display().to_string())?;
    }
    Ok((Some((name, blocks)), found))
}

/// What the mixer takes, with the length of the film in frames.
struct Lines {
    lines: Vec<Line>,
    talk: Vec<(f64, f64, String)>,
    total: usize,
}

fn lines(p: &Project, script: &Script, compiled: &Compiled, pieces: &[Piece]) -> Result<Lines> {
    let frames = compiled.film.scenes.iter().map(|scene| scene.frames).sum::<usize>();
    let total = (frames as f64 / script.fps * RATE).round() as usize;
    let talk = talk(p, pieces, &compiled.talk);
    let start = |piece: &Piece| (piece.at * RATE).round() as usize;
    let heard: Vec<&Piece> = pieces.iter().filter(|piece| start(piece) < total && piece.seconds > 0.0).collect();
    let lines = each(&heard, |piece| line(&p.dir, piece, start(piece), total, script.master, Care::Exact))
        .into_iter()
        .collect::<Result<Vec<_>>>()?;
    Ok(Lines { lines, talk, total })
}

/// What is needed for the sound with six channels, unless the film is silent. The stereo mix is made first, if it is not there.
pub fn surround(p: &Project, script: &Script, compiled: &Compiled) -> Result<(Option<Surround>, Vec<Finding>)> {
    let (pieces, _) = pieces(p, script, compiled, Care::Exact);
    let warn = |code, path: &str, message: String, fix: &str| Finding {
        severity: Severity::Warning,
        ..Finding::error(code, path, format!("{path}: {message}"), Some(fix.into()))
    };
    let (Some((_, blocks)), _) = mixed(p, script, compiled)? else {
        let message = "the film has no sound, so there is none with 5.1 either".into();
        return Ok((None, vec![warn("surround-silent", "script/audio", message, "add a voice, music or a clip with sound")]));
    };
    let is_folded = |piece: &&Piece| video::glance(&piece.src).is_ok_and(|media| media.channels > 2);
    let mut folded: Vec<String> =
        pieces.iter().filter(is_folded).filter_map(|piece| system::as_written(piece.src.file_name()?.as_ref())).collect();
    folded.sort();
    folded.dedup();
    let message = || format!("{} had more than two channels, which were folded into two and placed anew", folded.join(", "));
    let found = (!folded.is_empty()).then(|| warn("surround-folded", "script", message(), "nothing, unless its own places matter"));
    let Lines { lines, talk, total } = lines(p, script, compiled, &pieces)?;
    let seconds = compiled.film.scenes.iter().map(|scene| scene.frames).sum::<usize>() as f64 / compiled.film.fps;
    let made = Surround { dir: p.dir.clone(), lines, talk, total, master: script.master, speech: SPEECH, blocks, seconds };
    Ok((Some(made), found.into_iter().collect()))
}

/// What could be better about it, now that it is made.
pub fn heard_around(script: &Script, loud: Loudness) -> Vec<Finding> {
    let warn = |code, path: &str, message: String, fix: &str| Finding {
        severity: Severity::Warning,
        ..Finding::error(code, path, format!("{path}: {message}"), Some(fix.into()))
    };
    let mut found = Vec::new();
    if loud.behind.is_none_or(|behind| behind < -35.0) {
        let fix = "give ambience, an effect or music `\"treat\": {\"behind\": 0.5}`, or a sound some `room`";
        found.push(warn("surround-front", "script/audio", "with 5.1 nearly nothing is heard from behind".into(), fix));
    }
    if let Some((lufs, master)) = loud.lufs.zip(script.master).filter(|(lufs, master)| (lufs - master.lufs).abs() > 1.5) {
        let fix = "use smaller values of `behind`: what comes from there counts as louder";
        found.push(warn(
            "surround-level",
            "script/master",
            format!("with 5.1 the film is at {lufs:.1} LUFS instead of {}", master.lufs),
            fix,
        ));
    }
    found
}

/// The sound for somebody who wants to hear the film now from a second on, or none if it is
/// silent. The mix of a long film takes minutes the first time.
pub fn rough(p: &Project, script: &Script, compiled: &Compiled, second: f64) -> Result<Option<Arc<Rough>>> {
    let (pieces, _) = pieces(p, script, compiled, Care::Rough);
    if pieces.is_empty() {
        return Ok(None);
    }
    let frames = compiled.film.scenes.iter().map(|scene| scene.frames).sum::<usize>();
    let total = (frames as f64 / script.fps * RATE).round() as usize;
    let (dir, voices, master) = (p.dir.clone(), compiled.talk.clone(), script.master);
    let around = move |from: f64, to: f64| -> Result<Around> {
        let start = |piece: &Piece| (piece.at * RATE).round() as usize;
        let is_near = |piece: &Piece, more: f64| {
            let is_loop = matches!(piece.role, Part::Music { is_loop: true, .. });
            let tail = piece.treat.room().map_or(0.0, |room| room.tail() as f64 / RATE);
            piece.at < to + more && (is_loop || piece.at + piece.seconds + tail > from - more)
        };
        let heard: Vec<&Piece> = pieces.iter().filter(|piece| is_near(piece, 0.0) && start(piece) < total && piece.seconds > 0.0).collect();
        let lines = each(&heard, |piece| line(&dir, piece, start(piece), total, master, Care::Rough));
        let speaks = |(n, piece): (usize, &Piece)| {
            if piece.role != Part::Clip(SoundRole::Speech) || !is_near(piece, PAUSE + DOWN + UP) {
                return Vec::new();
            }
            // Of a clip that lasts for hours only what is near.
            let file_at = |second: f64| {
                let played = (second - piece.at).clamp(0.0, piece.seconds);
                piece.paced.as_ref().map_or(piece.from + played, |paced| paced.file_at(played))
            };
            let part = (file_at(from - PAUSE - DOWN - UP), file_at(to + PAUSE + DOWN + UP));
            said(piece, n, listen::speech_in(&dir, &piece.src, part).unwrap_or_default())
        };
        let mut talk = voices.clone();
        talk.extend(pieces.iter().enumerate().flat_map(speaks));
        talk.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok((lines.into_iter().collect::<Result<_>>()?, talk))
    };
    let rough = Rough::new(&p.dir, Box::new(around), total, master, SPEECH, second)?;
    Ok(Some(Arc::new(rough)))
}

/// When someone speaks: the voices, and what is said in clips.
fn talk(p: &Project, pieces: &[Piece], voices: &[(f64, f64, String)]) -> Vec<(f64, f64, String)> {
    let mut all = voices.to_vec();
    for (n, piece) in pieces.iter().enumerate().filter(|(_, piece)| piece.role == Part::Clip(SoundRole::Speech)) {
        // A file that cannot be heard now is told where it is decoded.
        all.extend(said(piece, n, heard(&p.dir, &piece.src).map(|heard| heard.speech).unwrap_or_default()));
    }
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all
}

/// When somebody speaks in the film, for the speech in the file of a clip.
fn said(piece: &Piece, n: usize, speech: Vec<(f64, f64)>) -> Vec<(f64, f64, String)> {
    let end = piece.paced.as_ref().map_or(piece.from + piece.seconds, |paced| paced.file_at(piece.seconds));
    let inside = speech.into_iter().filter(|(from, to)| *from < end && *to > piece.from);
    let moved = |second: f64| {
        let second = second.clamp(piece.from.min(end), end);
        piece.at + piece.paced.as_ref().map_or(second - piece.from, |paced| paced.pace.played_at(second) - paced.played)
    };
    inside.map(|(from, to)| (moved(from), moved(to), format!("clip {n}"))).collect()
}

/// What is wrong with the tracks, without mixing them.
pub fn inspect(p: &Project, script: &Script, compiled: &Compiled) -> Vec<Finding> {
    pieces(p, script, compiled, Care::Exact).1
}

/// Roughly, no file is listened to for what could be better about it.
fn pieces(p: &Project, script: &Script, compiled: &Compiled, care: Care) -> (Vec<Piece>, Vec<Finding>) {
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
        treat: Treat::default(),
        level: Level::File,
        until: f64::INFINITY,
    };
    for voice in &compiled.voices {
        let Some(audio) = voice.spoken.audio.clone() else { continue };
        let own = script.scenes.iter().find(|scene| scene.id == voice.scene).and_then(|scene| Some(scene.voice.as_ref()?.treat));
        let piece = plain(audio, voice.spoken.from, voice.spoken.seconds, voice.at, 0.0, Part::Voice);
        pieces.push(Piece { fade_in: 0.0, fade_out: 0.0, treat: own.unwrap_or_default().or(script.sound.speech), ..piece });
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
            let usual = sound.sound.role.map_or(Treat::default(), |role| script.sound.of(role));
            pieces.push(Piece { fade_in, fade_out, paced: sound.paced.clone(), treat: sound.sound.treat.or(usual), ..piece });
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
        // The scene may only be missing from this output, and the track goes with it.
        let moment = |at: &TrackAt| match at {
            TrackAt::Seconds(at) => Some(*at),
            TrackAt::Scene { scene, offset } => {
                let time = compiled.scenes.iter().find(|time| time.id == *scene);
                if time.is_none() && !is_scene(scene) {
                    note("unknown-reference", format!("there is no scene \"{scene}\""), "use the id of a scene");
                }
                time.map(|time| time.first as f64 / script.fps + offset)
            }
        };
        let Some(at) = moment(&track.at) else { continue };
        let until = track.until.as_ref().and_then(moment).unwrap_or(f64::INFINITY);
        if until <= at.max(0.0) {
            note("out-of-range", format!("`until` is at {} s, but it begins at {} s", rounded(until), rounded(at)), "let it end later");
            continue;
        }
        let src = p.dir.join(&track.src);
        if !src.is_file() {
            let message = format!("there is no file \"{}\"", track.src);
            // An effect that only another computer has is no reason to have no film.
            let is_spared = track.role == Role::Effect && library::name(&library::shown(&track.src)).is_some();
            (if is_spared { &warn as &dyn Fn(_, _, &str) } else { &note })("missing-file", message, &library::missing(&track.src));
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
            let mut piece = piece(track, src, seconds, at, &script.sound);
            piece.until = until;
            if !track.r#loop {
                piece.seconds = piece.seconds.min(until - piece.at);
            }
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
            if track.r#in == 0.0 && track.synth.is_none() && care == Care::Exact {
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
    if track.under.is_some_and(|under| under > 0.0) {
        faults.push(("`under` would make the music louder while someone speaks".into(), "set `under` to 0 or below"));
    }
    faults
}

/// Decibels by which music goes down while someone speaks, unless the film says otherwise.
pub const UNDER: f64 = -10.0;

fn piece(track: &Track, src: PathBuf, seconds: f64, at: f64, usual: &SoundDefaults) -> Piece {
    let (role, treat) = match track.role {
        Role::Music => {
            let under = track.under.or(usual.under).unwrap_or(UNDER);
            (Part::Music { under, is_loop: track.r#loop }, track.treat.or(usual.music))
        }
        Role::Effect => (Part::Plain, track.treat),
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
    Piece { src, from, seconds, paced, at, volume, fade_in, fade_out, role, treat, level: track.level, until: f64::INFINITY }
}

/// How many dB something goes down while someone speaks.
fn lowered(role: Part) -> f64 {
    match role {
        Part::Music { under, .. } => under,
        Part::Clip(SoundRole::Ambience) => BACKGROUND - AMBIENCE,
        _ => 0.0,
    }
}

pub(super) fn amplitude(db: f64) -> f32 {
    10f64.powf(db / 20.0) as f32
}

/// A piece as the mixer takes it, in the room that is left for it.
fn line(dir: &Path, piece: &Piece, start: usize, total: usize, master: Option<Master>, care: Care) -> Result<Line> {
    let hash = content_hash(&dir.join(CLIPS), &piece.src).with_context(|| piece.src.display().to_string())?;
    let end = (piece.until * RATE).round().min(total as f64) as usize;
    let room = end.saturating_sub(start);
    let tape = match &piece.paced {
        None => Tape::open(dir, &piece.src, &hash, (piece.from, piece.seconds), care)?,
        Some(Paced { speed, played, .. }) => {
            let what = format!("{hash} {} {} {} {played}", piece.from, piece.seconds, serde_json::to_string(speed)?);
            taped(dir, &what, || decode(piece))?
        }
    };
    let tape = if let Part::Music { is_loop: true, .. } = piece.role { tape.looped(dir, room, care)? } else { tape.cut(room) };
    // One file that is longer than its time needs no second turn, and would go on.
    let tape = if piece.until.is_finite() { tape.cut(room) } else { tape };
    let tape = match piece.treat.own() {
        Some(treat) => tape.treated(dir, treat, care)?,
        None => tape,
    };
    // Without a master level nobody asked for other levels than those of the files.
    let level = match piece.role {
        _ if piece.level == Level::Even => tape.evened(dir)?,
        _ if master.is_none() => 0.0,
        Part::Music { .. } => tape.loudness(dir, care)?.map_or(0.0, |lufs| MUSIC - lufs),
        Part::Clip(role) => {
            // Raising a very quiet recording further would mostly raise its noise.
            let (wanted, most) = match role {
                SoundRole::Speech => (SPEECH, 20.0),
                SoundRole::Ambience => (AMBIENCE, 12.0),
                SoundRole::Background => (BACKGROUND, 12.0),
            };
            tape.loudness(dir, care)?.map_or(0.0, |lufs| (wanted - lufs).min(most))
        }
        _ => 0.0,
    };
    // The usual fade out is longer than many effects.
    let fades = [piece.fade_in, piece.fade_out].map(|seconds| ((seconds * RATE) as usize).min(tape.count() / 2));
    let (gain, under, is_voice) = (level + piece.volume, lowered(piece.role), piece.role == Part::Voice);
    // Only music makes room for speech, and everything else would hide it less than it hides itself.
    let under_tone = piece.treat.under_tone.filter(|_| matches!(piece.role, Part::Music { .. })).unwrap_or(0.0);
    let role = if let Part::Clip(role) = piece.role { Some(role) } else { None };
    let place = Place::of(piece.treat, is_voice, matches!(piece.role, Part::Music { .. }), role);
    Ok(Line { tape, start, gain, fades, under, under_tone, room: piece.treat.room(), is_voice, place })
}

/// When someone speaks, for the music below it.
pub(super) struct MusicLevel(Vec<(f64, f64)>);

impl MusicLevel {
    pub(super) fn new(talk: &[(f64, f64, String)]) -> MusicLevel {
        let mut spans: Vec<(f64, f64, &str)> = Vec::new();
        for (start, end, scene) in talk {
            match spans.last_mut() {
                Some(last) if start - last.1 < if last.2 == scene { PAUSE } else { PAUSE_BETWEEN } => {
                    *last = (last.0, end.max(last.1), scene);
                }
                _ => spans.push((*start, *end, scene)),
            }
        }
        MusicLevel(spans.into_iter().map(|(start, end, _)| (start, end)).collect())
    }

    /// The spans that change something between two frames, in seconds from another one.
    pub(super) fn near(&self, from: usize, to: usize, zero: usize) -> Vec<(f64, f64)> {
        let second = |frame: usize| frame as f64 / RATE;
        let is_near = |(start, end): &&(f64, f64)| start - DOWN < second(to) && end + UP > second(from);
        let round = |t: f64| ((t - second(zero)) * 1e5).round() / 1e5;
        self.0.iter().filter(is_near).map(|(start, end)| (round(*start), round(*end))).collect()
    }

    /// How loud music is at `count` frames from one on, as a factor: as it is on its own, and `under` dB lower while someone speaks.
    pub(super) fn levels(&self, first: usize, count: usize, under: f64) -> Vec<f32> {
        let mut levels = vec![1.0; count];
        let place = |t: f64| ((t * RATE).max(0.0) as usize).clamp(first, first + count) - first;
        for (start, end) in &self.0 {
            let from = place(start - DOWN);
            for (i, level) in levels[from..place(end + UP).max(from)].iter_mut().enumerate() {
                let t = (first + from + i) as f64 / RATE;
                let share = ((t - start + DOWN) / DOWN).min((end + UP - t) / UP).clamp(0.0, 1.0);
                let share = share * share * (3.0 - 2.0 * share);
                *level = f32::min(*level, amplitude(under * share));
            }
        }
        levels
    }
}

/// How loud music is at every sample of a film, as a factor: as it is on its own, `under` dB lower while someone speaks.
pub fn music_level(talk: &[(f64, f64, String)], total: usize, under: f64) -> Vec<f32> {
    MusicLevel::new(talk).levels(0, total, under)
}

fn decode(piece: &Piece) -> Result<Stereo> {
    let paced = piece.paced.as_ref().context("it plays as it was recorded")?;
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

/// Copies a part of a mix, given by its start and length, into a WAV file.
pub fn cut(dir: &Path, mix: &Blocks, (start, seconds): (f64, f64), to: &Path) -> Result<()> {
    let frame = |t: f64| (t * RATE).round().max(0.0) as usize;
    mix.save(&dir.join(SOUND), (frame(start), frame(start + seconds)), to)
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
