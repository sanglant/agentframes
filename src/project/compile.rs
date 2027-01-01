//! Turns one output of a project into the engine's film, the clips to prepare for it, and the times of its speech.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use super::camera::{self, Punch};
use super::check::{rounded, Finding, Site};
use super::cutout::{Cutout, Subject};
use super::focus::Steer;
use super::format::{name_colors, Clip, Element, Kind, Length, Look, Pads, Scene, Script, Sound, Template, Transition, TransitionKind};
use super::layout::{self, Placed, Rect};
use super::library;
use super::motion::Moments;
use super::nodes::{covers, subject, Entry, Files, Matched, Painter, Pass, Shown, Sides, Wanted};
pub use super::nodes::{Moves, Staggered};
use super::pace::{self, Pace, Speed};
use super::review::{shows_captions, warning};
use super::transition::{carried, shift, units, Join};
use super::variant::Output;
use super::voice::{self, Spoken};
use super::Project;
use crate::draw::{load_face, Assets, Shared, LARGEST};
use crate::model::{self, Ease, Film, Font, Node, Prop, Tween};
use crate::passage;
use crate::validate::is_side;
use crate::video;

/// Seconds that stand in for a voice that cannot be read.
const GUESS: f64 = 3.0;

#[derive(Clone)]
pub struct Compiled {
    /// Without clips and sound: `clips` and `talk` say what to add. Its paths start at the project folder.
    pub film: Film,
    pub clips: Vec<ClipJob>,
    pub scenes: Vec<SceneTime>,
    /// When someone speaks, in seconds of the film, with the scene's id.
    pub talk: Vec<(f64, f64, String)>,
    pub voices: Vec<VoiceTime>,
    /// The boxes of every scene, bottom first, in the order of `scenes`.
    pub placed: Vec<Vec<Placed>>,
    /// The same for the elements of the film that show during each scene.
    pub over: Vec<Vec<Placed>>,
    /// How the elements of `placed` and of `over` move, in the order in which they lie inside each other.
    pub moves: Vec<[Vec<Moves>; 2]>,
    /// The own sound of clips and videos.
    pub sounds: Vec<ClipSound>,
    /// The moves of the camera of each scene.
    pub cameras: Vec<Vec<camera::Move>>,
}

/// The sound of a video, in seconds of the film.
#[derive(Clone)]
pub struct ClipSound {
    pub src: String,
    pub from: f64,
    pub paced: Option<Paced>,
    pub at: f64,
    pub seconds: f64,
    pub sound: Sound,
    /// Whether the video starts and ends here, or only a scene does.
    pub starts: bool,
    pub ends: bool,
    /// Seconds in which it comes and goes, where a cut asks for it.
    pub fades: (Option<f64>, Option<f64>),
}

/// A voice and when it starts, in seconds of the film.
#[derive(Clone)]
pub struct VoiceTime {
    pub scene: String,
    pub at: f64,
    pub spoken: Spoken,
}

/// The part of a clip that one engine scene shows.
#[derive(Clone)]
pub struct ClipJob {
    /// Position of the engine scene in `film.scenes`, or of the first one with the node.
    pub index: usize,
    /// The file name in the `Shape::Video` that shows it; without one it is the video of the engine scene.
    pub node: Option<String>,
    /// It shows as long as the file lasts, if that is shorter.
    pub is_loose: bool,
    /// If the file is shorter, its last frame stays.
    pub is_held: bool,
    /// Where it is written in the project.
    pub path: String,
    /// Ids of the project's scene, its clip and the clip element.
    pub scene: String,
    pub clip: String,
    pub element: String,
    pub src: String,
    /// Seconds of the source at the first frame.
    pub from: f64,
    pub frames: usize,
    /// The box in the film, all even.
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    pub focus: (f32, f32),
    /// How what shows of it changes with time.
    pub steer: Option<Steer>,
    pub paced: Option<Paced>,
    /// Its box, and what the cut before it does.
    pub rect: Rect,
    pub entry: Entry,
    /// What stays of it, and whether this is the picture of where that is.
    pub cutout: Option<Cutout>,
    pub is_matte: bool,
    /// Times count from the first of these frames. It is 1 before the first tween, and empty if it is always 1.
    pub scale: Vec<Tween>,
    /// The clip's own sound; without it the clip is silent.
    pub sound: Option<Sound>,
    /// How its colours are changed.
    pub look: Option<Look>,
    pub grade: Grade,
}

/// Which copy of a video is wanted.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Grade {
    Full,
    /// Only if it is there: it takes long to make, and somebody waits.
    FullIfMade,
    /// None if it can be helped: an export reads the file itself, which is the same work once instead of twice.
    Direct,
    /// The same for an HDR film: HDR clips keep their light.
    Hdr,
    /// For playing in the editor.
    Small,
}

/// A video that does not play as fast as it was recorded.
#[derive(Clone, Debug, PartialEq)]
pub struct Paced {
    pub speed: Speed,
    /// Counts from the second of the file with which it begins.
    pub pace: Pace,
    /// Seconds that have played when this part of it begins, and for how long all of it is prepared.
    pub played: f64,
    pub whole: f64,
}

impl Paced {
    /// `None` for one that plays as it was recorded.
    pub fn of(speed: &Option<Speed>, from: f64, played: f64, whole: f64) -> Option<Paced> {
        Speed::used(speed).map(|speed| Paced { speed: speed.clone(), pace: Pace::new(speed, from), played, whole })
    }

    /// The same some seconds later.
    pub fn later(&self, seconds: f64) -> Paced {
        Paced { played: self.played + seconds, ..self.clone() }
    }

    pub fn file_at(&self, seconds: f64) -> f64 {
        self.pace.file_at(self.played + seconds)
    }
}

/// A scene of the project in frames of the film.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneTime {
    pub id: String,
    pub first: usize,
    pub frames: usize,
}

/// A clip in its slot.
#[derive(Clone)]
pub(super) struct Part<'a> {
    pub clip: &'a Clip,
    /// Seconds of the scene, and the frames `first..end` that show it.
    pub start: f64,
    pub stop: f64,
    pub first: usize,
    pub end: usize,
}

/// How far over a frame a time may be and still mean that frame. Whoever writes 0.467 for 14 of 30 frames a second would otherwise
/// get 15, and after some scenes the pictures would lag behind the music.
pub(super) const ROUNDED: f64 = 0.031;

/// The first frame at or after this time.
fn frame_at(seconds: f64, fps: f64) -> usize {
    (seconds * fps - ROUNDED).ceil() as usize
}

/// A film is there also with findings, unless the files cannot be read or nothing is left to show.
pub fn compile(p: &Project, o: &Output) -> (Option<Compiled>, Vec<Finding>) {
    compile_as(p, o, Grade::Full)
}

/// With small copies every clip is drawn, because the engine copies only pixels of the film's own size.
pub(super) fn compile_as(p: &Project, o: &Output, grade: Grade) -> (Option<Compiled>, Vec<Finding>) {
    let (script, template) = match p.typed(o) {
        Ok(typed) => typed,
        Err(found) => return (None, found),
    };
    let format = script.formats.iter().find(|format| format.name == o.format).expect("outputs name formats of the script");
    let found = film_faults(&p.dir, &script, &template, o, (format.w, format.h));
    if !found.is_empty() {
        return (None, found);
    }
    let shared = Shared::default();
    let assets = match Assets::new(&p.dir, &template.tokens.fonts, script.fps, &shared) {
        Ok(assets) => assets,
        // The file was there a moment ago.
        Err(e) => {
            let finding = Finding::error("missing-file", "template/tokens/fonts", format!("{e:#}"), Some("put the font file back".into()));
            return (None, vec![Finding { outputs: vec![o.name.clone()], ..finding }]);
        }
    };
    let (spoken, found) = voices(&p.dir, &script.scenes, o);
    let context =
        layout::Context { script: &script, template: &template, output: o, assets: &assets, spoken: &spoken, format: (format.w, format.h) };

    let fonts = template.tokens.fonts.clone();
    let film = Film { width: format.w, height: format.h, fps: script.fps, fonts, scenes: Vec::new(), audio: Vec::new() };
    let compiled = Compiled {
        film,
        clips: Vec::new(),
        scenes: Vec::new(),
        talk: Vec::new(),
        voices: Vec::new(),
        placed: Vec::new(),
        over: Vec::new(),
        moves: Vec::new(),
        sounds: Vec::new(),
        cameras: Vec::new(),
    };
    let mut compiler = Compiler { dir: &p.dir, cx: &context, files: Files::new(), compiled, found, grade };
    let lengths: Vec<usize> = script.scenes.iter().map(|scene| compiler.frames(scene)).collect();
    let film = lengths.iter().fold(0usize, |sum, frames| sum.saturating_add(*frames)) as f64 / script.fps;
    let mut stages: Vec<Stage> = Vec::new();
    for (scene, frames) in script.scenes.iter().zip(lengths) {
        let first = stages.last().map_or(0, |before| before.first.saturating_add(before.frames));
        let before = stages.last().map(|before| before.punch);
        let punch = scene.transition.as_ref().and_then(Punch::of).zip(before).map(|(punch, before)| punch.after(before));
        stages.push(Stage { punch, ..compiler.stage(scene, first, frames, film) });
    }
    // The first scene has nothing to come from.
    let joins: Vec<Option<Join>> = (0..stages.len()).map(|i| if i > 0 { compiler.join(&stages[i]) } else { None }).collect();
    let morphs = |i: usize| joins.get(i).and_then(Option::as_ref).is_some_and(|join| join.kind == TransitionKind::Morph);
    let shared = |i: usize| if morphs(i) { carried(&stages[i - 1].placed, &stages[i].placed) } else { Vec::new() };
    let shared: Vec<Vec<String>> = (0..=stages.len()).map(shared).collect();
    for (i, stage) in stages.iter().enumerate() {
        compiler.scene(stage, i.checked_sub(1).map(|before| &stages[before]), joins[i].clone(), [&shared[i], &shared[i + 1]]);
    }
    compiler.lead_sounds(&stages);
    for stage in stages {
        compiler.compiled.placed.push(stage.placed);
        compiler.compiled.over.push(stage.over);
    }
    (Some(compiler.compiled), compiler.found)
}

/// What stops the whole film.
fn film_faults(dir: &Path, script: &Script, template: &Template, o: &Output, (w, h): (usize, usize)) -> Vec<Finding> {
    let mut found = Vec::new();
    let mut note = |code, path: String, message: String, fix: String| {
        let message = format!("{path}: {message}");
        found.push(Finding { outputs: vec![o.name.clone()], ..Finding::error(code, &path, message, Some(fix)) });
    };
    if script.scenes.is_empty() {
        let fix = format!("add a scene, let one's `only` include {}, or remove the output", o.name);
        note("film-empty", "script/scenes".into(), format!("no scene is left for {}", o.name), fix);
    }
    if !is_side(w) || !is_side(h) {
        let message = format!("the film is {w}x{h}, but both sides must be even and from 2 to {LARGEST}");
        note("invalid-value", format!("script/formats/{}", o.format), message, "change `w` or `h`".into());
    }
    for (name, font) in &template.tokens.fonts {
        let Err(e) = load_face(dir, font) else { continue };
        let path = format!("template/tokens/fonts/{name}");
        if !dir.join(font.src()).is_file() {
            note("missing-file", path, format!("there is no file \"{}\"", font.src()), library::missing(font.src()));
        } else if load_face(dir, &Font::File(font.src().into())).is_err() {
            note("not-a-font", path, format!("{e:#}"), "use a TTF or OTF file".into());
        } else {
            note("invalid-value", path, format!("{e:#}"), "change `wght`, or use another font".into());
        }
    }
    found
}

/// The voices by scene id, all read at the same time.
fn voices(dir: &Path, scenes: &[Scene], o: &Output) -> (BTreeMap<String, Spoken>, Vec<Finding>) {
    let voiced = scenes.iter().filter_map(|scene| Some((&scene.id, scene.voice.as_ref()?)));
    let read: Vec<_> = std::thread::scope(|scope| {
        let running: Vec<_> = voiced.map(|(id, voice)| (id, voice, scope.spawn(move || voice::load(dir, voice)))).collect();
        running.into_iter().map(|(id, voice, reading)| (id, voice, reading.join().expect("reading a voice"))).collect()
    });
    let (mut spoken, mut found) = (BTreeMap::new(), Vec::new());
    for (id, voice, read) in read {
        let e = match read {
            Ok(read) => {
                spoken.insert(id.clone(), read);
                continue;
            }
            Err(e) => e,
        };
        let missing = [voice.src.as_ref(), voice.timings.as_ref()].into_iter().flatten().find(|file| !dir.join(file).is_file());
        let (code, message, fix) = match missing {
            Some(file) => ("missing-file", format!("there is no file \"{file}\""), library::missing(file)),
            None => ("invalid-value", format!("{e:#}"), "use an ElevenLabs file with timestamps, or a sound file with `timings`".into()),
        };
        found.push(Site { output: &o.name, scene: id }.error(code, "voice", None, message, fix));
    }
    (spoken, found)
}

/// A scene with everything in its place, ready to be painted.
struct Stage<'a> {
    scene: &'a Scene,
    first: usize,
    frames: usize,
    /// Length of the whole film in seconds.
    film: f64,
    slots: BTreeMap<&'a str, Vec<Part<'a>>>,
    placed: Vec<Placed>,
    /// The elements of the film that show during the scene.
    over: Vec<Placed>,
    /// What the cut before it does, if that goes closer.
    punch: Option<Punch>,
}

struct Painted {
    sides: Sides,
    /// Instead of `sides` where every clip is drawn: the nodes of each element.
    each: Vec<Vec<Node>>,
    over: Sides,
    shown: Option<Shown>,
    found: Vec<Finding>,
    moves: [Vec<Moves>; 2],
    wanted: Vec<(bool, Wanted)>,
    heard: Vec<Wanted>,
}

struct Compiler<'a> {
    dir: &'a Path,
    cx: &'a layout::Context<'a>,
    files: Files,
    compiled: Compiled,
    found: Vec<Finding>,
    grade: Grade,
}

impl<'a> Compiler<'a> {
    /// Places everything of a scene. `film` is the length of the whole film in seconds.
    fn stage(&mut self, scene: &'a Scene, first: usize, frames: usize, film: f64) -> Stage<'a> {
        let cx = self.cx;
        let fps = cx.script.fps;
        let site = Site { output: &cx.output.name, scene: &scene.id };
        let slots = self.slots(scene, site, frames);
        let (placed, found) = layout::place(cx, scene);
        self.found.extend(found);
        self.check_slots(scene, site);
        let (begin, end) = (first as f64 / fps, frames as f64 / fps);
        let shows = |e: &&Element| e.from.unwrap_or_default() < begin + end - 1e-6 && e.to.is_none_or(|to| to > begin + 1e-6);
        let elements: Vec<Element> = cx.script.elements.iter().filter(shows).cloned().collect();
        let (over, found) = layout::place_over(cx, scene, &elements);
        self.found.extend(found.into_iter().map(|finding| of_film(finding, &scene.id)));
        Stage { scene, first, frames, film, slots, placed, over, punch: None }
    }

    /// Lets the sound of a clip or scene begin before its picture, or that of the one before go on after it.
    fn lead_sounds(&mut self, stages: &[Stage]) {
        let fps = self.cx.script.fps;
        for (i, stage) in stages.iter().enumerate() {
            let begin = stage.first as f64 / fps;
            let site = Site { output: &self.cx.output.name, scene: &stage.scene.id };
            let own = stage.scene.transition.as_ref().filter(|_| i > 0).map(|how| ("transition".to_string(), how, begin));
            let clips = stage.slots.values().flatten().filter_map(|part| {
                let how = part.clip.transition.as_ref().filter(|_| part.first > 0)?;
                Some((format!("clips/{}/transition", part.clip.id), how, begin + part.first as f64 / fps))
            });
            for (place, how, cut) in own.into_iter().chain(clips) {
                let is_early = match how.kind {
                    TransitionKind::JCut => true,
                    TransitionKind::LCut => false,
                    _ => continue,
                };
                let seconds = how.length.unwrap_or(0.6).clamp(0.0, 30.0).min(if is_early { cut } else { f64::MAX });
                let is_here = |at: f64| (at - cut).abs() < 0.6 / fps;
                let (mut led, mut has_sound) = (0.0f64, false);
                for sound in &mut self.compiled.sounds {
                    let (comes, goes) = (sound.starts && is_here(sound.at), sound.ends && is_here(sound.at + sound.seconds));
                    if comes && is_early {
                        // What the file has before the picture begins.
                        let there = sound.paced.as_ref().map_or(sound.from, |paced| paced.played - paced.pace.played_at(0.0));
                        let lead = seconds.min(there.max(0.0));
                        (sound.at, sound.seconds) = (sound.at - lead, sound.seconds + lead);
                        match &mut sound.paced {
                            Some(paced) => {
                                paced.played -= lead;
                                sound.from = paced.file_at(0.0);
                            }
                            None => sound.from -= lead,
                        }
                        sound.fades.0 = Some(lead.min(0.25).max(0.01));
                        (led, has_sound) = (led.max(lead), true);
                    } else if goes && is_early {
                        sound.fades.1 = Some(seconds);
                    } else if goes {
                        // What the file has after the picture ends. One that cannot be read is told elsewhere.
                        let whole = video::glance(&self.dir.join(&sound.src)).map_or(f64::MAX, |media| media.seconds);
                        let there = sound.paced.as_ref().map_or(whole - sound.from, |paced| paced.pace.played_at(whole) - paced.played);
                        led = led.max(seconds.min(there - sound.seconds));
                        sound.seconds += seconds;
                        sound.fades.1 = Some(seconds);
                        has_sound = true;
                    } else if comes {
                        sound.fades.0 = Some(seconds.min(0.25).max(0.01));
                    }
                }
                let which = if is_early { "new" } else { "old" };
                let told = if !has_sound {
                    let fix = "give the clip or video its own `sound`, or use a plain cut";
                    Some((
                        format!(
                            "the {which} picture has no sound of its own that could be heard {}",
                            if is_early { "before the cut" } else { "after it" }
                        ),
                        fix,
                    ))
                } else if !is_early && led < seconds.min(0.1) {
                    let fix = "let the clip end earlier in its file with `out`, or use a longer file";
                    Some(("the old recording ends with its last picture, so its sound cannot go on".to_string(), fix))
                } else if led < seconds.min(0.1) {
                    let fix = "let the clip begin later in its file with `in`, by at least the `length` of the cut";
                    Some(("the new recording has nothing before its first picture, so its sound cannot come earlier".to_string(), fix))
                } else {
                    None
                };
                if let Some((message, fix)) = told {
                    self.found.push(warning(site.error("cut-without-sound", &place, None, message, fix.into())));
                }
            }
        }
    }

    /// How the scene comes, unless it is a plain cut.
    fn join(&mut self, stage: &Stage) -> Option<Join> {
        let fps = self.cx.script.fps;
        let colors = &self.cx.template.tokens.colors;
        let clips = stage.scene.clips.iter().map(|clip| (format!("clips/{}/transition", clip.id), clip.transition.as_ref()));
        for (place, transition) in clips.chain([("transition".into(), stage.scene.transition.as_ref())]) {
            let Some(mut how) = transition.and_then(|transition| transition.how(&BTreeMap::new())) else { continue };
            let params = passage::params(&how.kind);
            for name in name_colors(&mut how, params, colors) {
                let site = Site { output: &self.cx.output.name, scene: &stage.scene.id };
                self.found.push(site.unknown(&place, None, "colour", &name, colors.keys().map(String::as_str).collect()));
            }
        }
        let join = Join::of(stage.scene.transition.as_ref(), fps, colors)?;
        let seconds = stage.frames as f64 / fps;
        if join.seconds > seconds {
            let site = Site { output: &self.cx.output.name, scene: &stage.scene.id };
            let message = format!("the transition lasts {} s, but the scene only {} s", rounded(join.seconds), rounded(seconds));
            self.found.push(site.error(
                "out-of-range",
                "transition",
                None,
                message,
                "make the transition shorter, or the scene longer".into(),
            ));
            return Some(Join { seconds, ..join });
        }
        Some(join)
    }

    /// `shared` are the elements that a morph brings into this scene, and those that it takes to the next one.
    fn scene(&mut self, stage: &Stage<'a>, before: Option<&Stage<'a>>, join: Option<Join>, shared: [&[String]; 2]) {
        let fps = self.cx.script.fps;
        let Stage { scene, first, frames, slots, .. } = stage;
        let (begin, end) = (*first as f64 / fps, *frames as f64 / fps);
        let site = Site { output: &self.cx.output.name, scene: &scene.id };
        let joined = join.as_ref().map_or(0.0, |join| join.seconds);
        let [came, goes] = shared;

        let pass = Pass { name: "", span: (joined, end), is_drawn: false, came, goes };
        let mut painted = self.paint(stage, pass);
        self.found.append(&mut painted.found);
        if let (Some(before), Some(how)) = (before, scene.transition.as_ref().filter(|how| how.kind == TransitionKind::Match)) {
            self.match_to(before, how, &mut painted.wanted, site);
        }
        self.compiled.moves.push(std::mem::take(&mut painted.moves));
        for heard in std::mem::take(&mut painted.heard) {
            self.compiled.sounds.extend(heard.sound.map(|sound| ClipSound {
                src: heard.src,
                from: heard.from,
                paced: heard.paced,
                at: begin + heard.at,
                seconds: heard.frames as f64 / fps,
                sound,
                starts: heard.starts,
                ends: heard.ends,
                fades: (None, None),
            }));
        }
        let mixed = join.zip(before).map(|(join, before)| self.mixed(stage, before, join, shared));
        let mixed = mixed.map(|nodes| (nodes, (joined * fps).round() as usize));

        if let Some(spoken) = self.cx.spoken.get(&scene.id) {
            let start = begin + self.pads(scene).lead;
            let (from, to) = speech(spoken);
            self.compiled.talk.push((start + from, start + to, scene.id.clone()));
            self.compiled.voices.push(VoiceTime { scene: scene.id.clone(), at: start, spoken: spoken.clone() });
        }
        let time = SceneTime { id: scene.id.clone(), first: *first, frames: *frames };
        self.compiled.scenes.push(time.clone());
        let Painted { mut sides, over, shown, wanted, .. } = painted;
        sides.iter_mut().zip(over).for_each(|(side, more)| side.extend(more));
        self.want(scene, wanted);
        let parts = shown.as_ref().and_then(|shown| slots.get(shown.slot.as_str())).map(Vec::as_slice).unwrap_or_default();
        self.engine_scenes(scene, site, time, mixed, sides, shown.as_ref(), parts);
    }

    /// Hands the last picture of the scene before to the largest video with which this one begins.
    fn match_to(&mut self, before: &Stage<'a>, how: &Transition, wanted: &mut [(bool, Wanted)], site: Site) {
        let fps = self.cx.script.fps;
        let end = before.frames as f64 / fps;
        let pass = Pass { name: ", last", span: (end - 1.0 / fps, end), is_drawn: true, came: &[], goes: &[] };
        let size = |wanted: &Wanted| wanted.rect.w * wanted.rect.h;
        let largest = |a: &Wanted, b: &Wanted| size(a).total_cmp(&size(b));
        let old = self.paint(before, pass).wanted.into_iter().filter(|(is_own, _)| *is_own).map(|(_, old)| old).max_by(largest);
        let new = wanted.iter_mut().filter(|(is_own, new)| *is_own && new.at < 0.5 / fps).map(|(_, new)| new).max_by(|a, b| largest(a, b));
        match (old, new) {
            (Some(old), Some(new)) => {
                let mut last = old.last(fps);
                // The camera of the scene that comes is the last one by now.
                if let Some(moves) = self.compiled.cameras.iter().rev().nth(1) {
                    last.rect = camera::seen(moves, last.rect, end - 1.0 / fps, self.cx.format);
                }
                new.entry.matched = Matched::of(Some(how), last, new.from).map(Arc::new);
            }
            _ => {
                let message = "a match cut needs a video at the end of one scene and at the start of the next".to_string();
                let fix = "use `morph` for texts and graphics, or a plain cut";
                self.found.push(warning(site.error("match-lost", "transition", None, message, fix.into())));
            }
        }
    }

    /// The nodes of the first moments of a scene, during which the one before goes on.
    fn mixed(&mut self, stage: &Stage<'a>, before: &Stage<'a>, join: Join, [came, _]: [&[String]; 2]) -> Vec<Node> {
        let (w, h) = self.cx.format;
        let film = Rect { x: 0.0, y: 0.0, w: w as f32, h: h as f32 };
        let old_end = before.frames as f64 / self.cx.script.fps;
        let is_morph = join.kind == TransitionKind::Morph;
        let new = Pass { name: ", coming", span: (0.0, join.seconds), is_drawn: true, came, goes: &[] };
        let old = Pass { name: ", going", span: (old_end, old_end + join.seconds), is_drawn: true, came: &[], goes: came };
        let mut painted = [(before, old), (stage, new)].map(|(stage, pass)| {
            if is_morph {
                let stage = Stage { placed: units(&stage.placed), over: stage.over.clone(), slots: stage.slots.clone(), ..*stage };
                let painted = self.paint(&stage, pass);
                (stage.placed, painted)
            } else {
                (Vec::new(), self.paint(stage, pass))
            }
        });
        let mut alone = None;
        if let Some(how) = stage.scene.transition.as_ref().filter(|_| join.kind == TransitionKind::Cutout) {
            let new = &mut painted[1].1;
            let wanted: Vec<&Wanted> = new.wanted.iter().map(|(_, wanted)| wanted).collect();
            let site = Site { output: &self.cx.output.name, scene: &stage.scene.id };
            let lost = |message: String| {
                let fix = "give the scene a video or picture in which somebody or something stands out, or use another transition";
                warning(site.error("cutout-lost", "transition", None, message, fix.into()))
            };
            match subject(self.dir, &new.each.concat(), &wanted, how.on.as_ref().unwrap_or(&Subject::Person)) {
                Some(Ok((nodes, more))) => {
                    new.wanted.extend(more.into_iter().map(|wanted| (true, wanted)));
                    alone = Some(nodes);
                }
                Some(Err(e)) => self.found.push(lost(format!("nothing could be cut out of the new picture: {e:#}"))),
                None => self.found.push(lost("a cutout needs a video or picture in the scene that comes".into())),
            }
        }
        for (_, painted) in &mut painted {
            self.want(stage.scene, std::mem::take(&mut painted.wanted));
        }
        let [(old_units, mut old), (new_units, mut new)] = painted;
        old.each.iter_mut().for_each(|nodes| shift(nodes, -old_end));
        let mut nodes = if is_morph {
            join.morph(old_units.into_iter().zip(old.each).collect(), new_units.into_iter().zip(new.each).collect())
        } else if let Some(alone) = alone {
            join.cut_out(old.each.concat(), alone, new.each.concat(), film)
        } else {
            join.mix(old.each.concat(), new.each.concat(), film)
        };
        nodes.extend(std::mem::take(&mut new.over).into_iter().flatten());
        nodes
    }

    fn paint(&mut self, stage: &Stage<'a>, pass: Pass) -> Painted {
        let cx = self.cx;
        let Stage { scene, first, frames, film, slots, placed, over, .. } = stage;
        let fps = cx.script.fps;
        let (begin, end) = (*first as f64 / fps, *frames as f64 / fps);
        let clips = slots.values().flatten().map(|part| (part.clip.id.as_str(), part.first as f64 / fps)).collect();
        let site = Site { output: &cx.output.name, scene: &scene.id };
        let (language, spoken, lead) = (cx.output.language.as_str(), cx.spoken.get(&scene.id), self.pads(scene).lead);
        let moments = Moments { site, language, scene, spoken, lead, end, fps, clips };
        let transition = scene.transition.as_ref().filter(|_| *first > 0);
        let (moves, unknown) = camera::moves(&scene.camera, stage.punch, placed, cx.format);
        if !pass.is_drawn {
            for name in unknown {
                let known = placed.iter().map(|element| element.id.as_str()).collect();
                self.found.push(site.unknown("camera", None, "element", &name, known));
            }
            self.compiled.cameras.push(moves.clone());
        }
        let mut painter = Painter::new(self.dir, cx, &moments, slots, &mut self.files, pass);
        painter.is_small = matches!(self.grade, Grade::Small | Grade::Hdr);
        painter.is_moved = !moves.is_empty() || transition.is_some_and(|how| how.kind == TransitionKind::Match);
        painter.has_cover = covers(placed) || covers(over);
        painter.motion_blur = cx.script.motion_blur;
        painter.held = placed.iter().filter_map(|element| element.element.pin.as_ref()?.clip.clone()).collect();
        if !pass.is_drawn {
            self.found.extend(pin_faults(site, slots, placed, over));
        }
        let mut sides = Sides::default();
        let mut each = Vec::new();
        let filmed = |nodes: Vec<Node>| camera::under(&moves, nodes, cx.format, cx.script.motion_blur);
        // What lies next to each other moves as one. What is said is read best where it always is.
        let mut together = Sides::default();
        for element in placed {
            let nodes = painter.paint(std::slice::from_ref(element));
            let is_still = shows_captions(element);
            if pass.is_drawn {
                let [under, _] = nodes;
                each.push(if is_still { under } else { filmed(under) });
                continue;
            }
            for (side, nodes) in nodes.into_iter().enumerate() {
                if is_still {
                    sides[side].extend(filmed(std::mem::take(&mut together[side])));
                    sides[side].extend(nodes);
                } else {
                    together[side].extend(nodes);
                }
            }
        }
        sides.iter_mut().zip(together).for_each(|(side, nodes)| side.extend(filmed(nodes)));
        let (own_found, own_moves, own_wanted) = (painter.found.len(), painter.moves.len(), painter.wanted.len());
        painter.lay_pins(0..own_wanted, &mut sides.iter_mut().chain(&mut each).collect::<Vec<_>>());
        let mut over = painter.paint_over(over, (-begin, film - begin));
        painter.lay_pins(own_wanted..painter.wanted.len(), &mut over.iter_mut().collect::<Vec<_>>());
        let Painter { shown, mut found, mut moves, mut wanted, heard, .. } = painter;
        let of_the_film = found.split_off(own_found);
        found.extend(of_the_film.into_iter().map(|finding| of_film(finding, &scene.id)));
        let over_moves = moves.split_off(own_moves);
        let is_own = |i: usize| i < own_wanted;
        let wanted = wanted.drain(..).enumerate().map(|(i, wanted)| (is_own(i), wanted)).collect();
        Painted { sides, each, over, shown, found, moves: [moves, over_moves], wanted, heard }
    }

    /// Orders the videos of the nodes. `true` marks those of the scene, `false` those of the film.
    fn want(&mut self, scene: &Scene, wanted: Vec<(bool, Wanted)>) {
        for (is_own, wanted) in wanted {
            let path = match &wanted.clip {
                Some(clip) => format!("script/scenes/{}/clips/{clip}", scene.id),
                None if is_own => format!("script/scenes/{}/elements/{}", scene.id, wanted.element),
                None => format!("script/elements/{}", wanted.element),
            };
            self.compiled.clips.push(ClipJob {
                index: self.compiled.film.scenes.len(),
                node: Some(wanted.key),
                is_loose: wanted.is_loose,
                is_held: wanted.is_held,
                path,
                scene: scene.id.clone(),
                clip: wanted.clip.unwrap_or_default(),
                element: wanted.element,
                src: wanted.src,
                from: wanted.from,
                frames: wanted.frames,
                x: 0,
                y: 0,
                w: wanted.size.0,
                h: wanted.size.1,
                focus: wanted.focus,
                steer: wanted.steer,
                paced: wanted.paced,
                rect: wanted.rect,
                entry: wanted.entry,
                cutout: wanted.cutout,
                is_matte: wanted.is_matte,
                scale: Vec::new(),
                sound: wanted.sound,
                look: self.look(wanted.look),
                grade: self.grade,
            });
        }
    }

    /// The colours of a video: its own or the film's, unless they change nothing.
    fn look(&self, own: Option<Look>) -> Option<Look> {
        own.or(self.cx.script.look).filter(|look| !look.is_none())
    }

    fn pads(&self, scene: &Scene) -> Pads {
        let film = self.cx.script.voice;
        scene.voice.as_ref().map_or(film, |voice| Pads { lead: voice.lead.unwrap_or(film.lead), tail: voice.tail.unwrap_or(film.tail) })
    }

    /// The length of the scene in frames, at least one.
    fn frames(&mut self, scene: &Scene) -> usize {
        let (pads, site) = (self.pads(scene), Site { output: &self.cx.output.name, scene: &scene.id });
        let seconds = match scene.length {
            Length::Seconds(seconds) => seconds,
            Length::Voice => {
                if scene.voice.is_none() {
                    let message = "the length is \"voice\", but the scene has no voice";
                    let fix = "add a `voice`, or give the length in seconds";
                    self.found.push(site.error("invalid-value", "length", None, message.into(), fix.into()));
                }
                pads.lead + self.cx.spoken.get(&scene.id).map_or(GUESS, |spoken| spoken.seconds) + pads.tail
            }
        };
        let frames = frame_at(seconds, self.cx.script.fps);
        if frames == 0 {
            let message = format!("the scene lasts {seconds} s, which is no frame at all");
            self.found.push(site.error("scene-too-short", "length", None, message, "make it longer".into()));
        }
        frames.max(1)
    }

    /// The clips of each slot, one after the other. Each boundary is rounded once, so the parts add up to the scene.
    fn slots(&mut self, scene: &'a Scene, site: Site, frames: usize) -> BTreeMap<&'a str, Vec<Part<'a>>> {
        let fps = self.cx.script.fps;
        let length = frames as f64 / fps;
        let mut ends: BTreeMap<&str, f64> = BTreeMap::new();
        let mut slots: BTreeMap<&str, Vec<Part>> = BTreeMap::new();
        for (i, clip) in scene.clips.iter().enumerate() {
            let start = ends.get(clip.slot.as_str()).copied().unwrap_or_default();
            let speed = Speed::used(&clip.speed);
            let stop = clip.out.map_or(length.max(start), |out| start + pace::takes(speed, clip.r#in, out).max(0.0));
            if clip.out.is_none() && scene.clips[i + 1..].iter().any(|later| later.slot == clip.slot) {
                let message = format!("the clip \"{}\" has no `out`, so it leaves no time for the next one in its slot", clip.id);
                let place = format!("clips/{}", clip.id);
                self.found.push(site.error("invalid-value", &place, Some(&clip.slot), message, "add `out`, or put this clip last".into()));
            }
            ends.insert(&clip.slot, stop);
            let [first, end] = [start, stop].map(|seconds| frame_at(seconds, fps).min(frames));
            slots.entry(&clip.slot).or_default().push(Part { clip, start, stop, first, end });
        }
        slots
    }

    /// Finds clips for a slot that the scene does not have. A hidden one is there, but shows nothing.
    fn check_slots(&mut self, scene: &Scene, site: Site) {
        let Some(layout) = self.cx.template.layouts.get(&scene.layout) else { return };
        let mut known = Vec::new();
        for element in layout.elements.iter().chain(scene.elements.iter().map(|extra| &extra.element)) {
            element.walk(&mut |e| known.extend((e.kind == Kind::Clip).then_some(e.id.as_str())));
        }
        for clip in scene.clips.iter().filter(|clip| !known.contains(&clip.slot.as_str())) {
            self.found.push(site.unknown(&format!("clips/{}", clip.id), None, "clip element", &clip.slot, known.clone()));
        }
    }

    /// One engine scene for the transition, if there is one, and then one per clip, or one for all if there is none. The time
    /// runs on from one to the next.
    #[allow(clippy::too_many_arguments)]
    fn engine_scenes(
        &mut self,
        scene: &Scene,
        site: Site,
        time: SceneTime,
        mixed: Option<(Vec<Node>, usize)>,
        [under, over]: Sides,
        shown: Option<&Shown>,
        parts: &[Part],
    ) {
        let fps = self.cx.script.fps;
        let joined = mixed.as_ref().map_or(0, |(_, frames)| *frames);
        for part in parts.iter().filter(|part| part.end > part.first) {
            let Clip { src, r#in, sound, .. } = part.clip;
            let at = part.first as f64 / fps;
            self.compiled.sounds.extend(sound.map(|sound| ClipSound {
                src: src.clone(),
                from: r#in + (at - part.start).max(0.0),
                paced: None,
                at: time.first.saturating_add(part.first) as f64 / fps,
                seconds: (part.end - part.first) as f64 / fps,
                sound,
                starts: true,
                ends: true,
                fades: (None, None),
            }));
        }
        let mut pieces: Vec<(usize, usize, Option<&Part>)> = Vec::new();
        let seen = parts.iter().filter(|part| part.end > part.first.max(joined));
        pieces.extend(seen.map(|part| (part.first.max(joined), part.end, Some(part))));
        let filled = pieces.last().map_or(joined, |(_, end, _)| *end);
        if let (Some(shown), Some(last), true) = (shown, parts.last(), filled < time.frames) {
            let short = time.frames as f64 / fps - last.stop;
            let message = format!("after the clip \"{}\" the last {} s of the scene have no picture", last.clip.id, rounded(short));
            let fix = "give a clip a later `out`, leave it out on the last clip, or make the scene shorter";
            let finding = site.error("clip-too-short", &format!("clips/{}", last.clip.id), Some(&shown.element), message, fix.into());
            self.found.push(Finding { time: Some(rounded(last.stop)), ..finding });
        }
        if filled < time.frames {
            pieces.push((filled, time.frames, None));
        }

        let taken: BTreeSet<&str> = self.cx.script.scenes.iter().map(|scene| scene.id.as_str()).collect();
        let numbered = (2..).map(|n| format!("{}-{n}", scene.id)).filter(|id| !taken.contains(id.as_str()));
        let mut ids = std::iter::once(scene.id.clone()).chain(numbered);
        if let Some((nodes, frames)) = mixed {
            self.compiled.film.scenes.push(model::Scene {
                id: ids.next().expect("there is always a next number"),
                first: time.first,
                frames,
                phase: 0.0,
                under: nodes,
                video: None,
                over: Vec::new(),
            });
        }
        for (from, to, part) in pieces {
            let phase = from as f64 / fps;
            if let (Some(part), Some(shown)) = (part, shown) {
                let Clip { id, src, r#in, focus, sound, look, .. } = part.clip;
                let source = r#in + (phase - part.start).max(0.0);
                self.compiled.clips.push(ClipJob {
                    index: self.compiled.film.scenes.len(),
                    node: None,
                    is_loose: false,
                    is_held: false,
                    path: format!("script/scenes/{}/clips/{id}", scene.id),
                    scene: scene.id.clone(),
                    clip: id.clone(),
                    element: shown.element.clone(),
                    src: src.clone(),
                    from: source,
                    frames: to - from,
                    x: shown.x,
                    y: shown.y,
                    w: shown.w,
                    h: shown.h,
                    // One that is steered is no plain one.
                    focus: focus.point(),
                    steer: None,
                    paced: None,
                    rect: Rect { x: shown.x as f32, y: shown.y as f32, w: shown.w as f32, h: shown.h as f32 },
                    entry: Entry::default(),
                    cutout: None,
                    is_matte: false,
                    scale: scale_between(shown, phase, (to - 1) as f64 / fps, fps),
                    sound: *sound,
                    look: self.look(*look),
                    grade: self.grade,
                });
            }
            self.compiled.film.scenes.push(model::Scene {
                id: ids.next().expect("there is always a next number"),
                first: time.first.saturating_add(from),
                frames: to - from,
                phase,
                under: under.clone(),
                video: None,
                over: over.clone(),
            });
        }
    }
}

/// What is pinned to something that is no video, or that is somewhere else.
fn pin_faults(site: Site, slots: &BTreeMap<&str, Vec<Part>>, placed: &[Placed], over: &[Placed]) -> Vec<Finding> {
    fn all<'p>(placed: &'p [Placed], into: &mut Vec<&'p Placed>) {
        for one in placed {
            into.push(one);
            all(&one.children, into);
        }
    }
    let mut found = Vec::new();
    for (list, is_film) in [(placed, false), (over, true)] {
        let mut known = Vec::new();
        all(list, &mut known);
        for one in list {
            let Some(pin) = &one.element.pin else { continue };
            let place = format!("elements/{}", one.id);
            let mut note = |finding: Finding| found.push(if is_film { of_film(finding, site.scene) } else { finding });
            if let (Some(_), true) = (&pin.clip, is_film) {
                let message = "an element of the film cannot be pinned to a clip, which belongs to a scene".into();
                note(site.error("kind-mismatch", &place, Some(&one.id), message, "put it into the `elements` of the scene".into()));
            } else if let Some(clip) = &pin.clip {
                let clips: Vec<&str> = slots.values().flatten().map(|part| part.clip.id.as_str()).collect();
                if !clips.contains(&clip.as_str()) {
                    note(site.unknown(&place, Some(&one.id), "clip", clip, clips));
                }
            } else if let Some(video) = &pin.video {
                let target = known.iter().find(|other| other.id == *video);
                let videos = known.iter().filter(|other| other.element.kind == Kind::Video).map(|other| other.id.as_str()).collect();
                match target {
                    // One that is hidden, or in another variant, is not here.
                    None => note(super::review::warning(site.unknown(&place, Some(&one.id), "video", video, videos))),
                    Some(target) if target.element.kind != Kind::Video || target.id == one.id => {
                        let message = format!("\"{video}\" is no video on which something could lie");
                        let fix = "name an element of the kind `video`, or a clip as `clip`";
                        note(site.error("kind-mismatch", &place, Some(&one.id), message, fix.into()));
                    }
                    Some(_) => {}
                }
            }
        }
    }
    found
}

/// A finding about an element of the film, which was made as if the scene had it.
fn of_film(finding: Finding, scene: &str) -> Finding {
    let moved = |text: &str| text.replacen(&format!("script/scenes/{scene}/elements/"), "script/elements/", 1);
    Finding { path: moved(&finding.path), message: moved(&finding.message), scene: None, ..finding }
}

/// From the first to the last spoken character. A voice without word times is all speech.
fn speech(spoken: &Spoken) -> (f64, f64) {
    let is_said = |c: char| !c.is_whitespace();
    let said = || spoken.text.chars().enumerate().filter(|(_, c)| is_said(*c)).map(|(i, _)| i);
    match (said().next(), said().last()) {
        (Some(first), Some(last)) => (spoken.starts[first], spoken.ends[last]),
        _ => (0.0, spoken.seconds),
    }
}

/// The scale from the frame at `start` to the one at `last`, with times that count from `start`.
fn scale_between(shown: &Shown, start: f64, last: f64, fps: f64) -> Vec<Tween> {
    if shown.tweens.iter().any(|tween| tween.prop == Prop::Scale && tween.again.is_some()) {
        // What repeats is written down frame by frame, because the clip is prepared without knowing about repeats.
        let bare = Node::new(model::Shape::Group { children: Vec::new() }, [0.0; 4]);
        let all = Node { base: model::State { scale: shown.scale, ..Default::default() }, tweens: shown.tweens.clone(), ..bare };
        let frames = ((last - start) * fps).round() as usize;
        let through: Vec<f32> = (0..=frames).map(|n| all.at(start + n as f64 / fps).scale).collect();
        let (from, to) = (through[0], through[frames]);
        return vec![Tween { prop: Prop::Scale, from, to, at: 0.0, dur: last - start, ease: Ease::None, through, again: None }];
    }
    let mut before = shown.scale;
    let mut tweens = Vec::new();
    for tween in shown.tweens.iter().filter(|tween| tween.prop == Prop::Scale && tween.at <= last) {
        if tween.at + tween.dur <= start {
            before = tween.to;
        } else {
            tweens.push(Tween { at: tween.at - start, ..tween.clone() });
        }
    }
    if before != 1.0 && tweens.first().is_none_or(|tween| tween.at > 0.0) {
        tweens.insert(
            0,
            Tween { prop: Prop::Scale, from: before, to: before, at: 0.0, dur: 0.0, ease: Ease::None, through: Vec::new(), again: None },
        );
    }
    tweens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_written_with_three_digits_means_its_frame() {
        for fps in [24.0, 25.0, 30.0, 30000.0 / 1001.0, 60.0] {
            for n in 0..200 {
                let seconds = n as f64 / fps;
                for digits in [1e3, 1e4, 1e9] {
                    assert_eq!(frame_at((seconds * digits).round() / digits, fps), n, "{n} at {fps}");
                }
            }
        }
        assert_eq!(frame_at(0.47, 30.0), 15);
    }
}
