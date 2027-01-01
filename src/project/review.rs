//! All checks of a film: what the compiler finds, and what would render but is probably not meant.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::Value;
use skia_safe::Color;

use super::accept::loose_ends;
use super::check::{merged, rounded, Finding, Severity, Site};
use super::compile::{Compiled, Moves, Staggered};
use super::cutout::Cutout;
use super::format::{Cue, Kind, Role, Rules, Scene, Script, Template};
use super::layout::{Placed, Rect};
use super::pace::{self, Speed};
use super::refs::{Index, Kind as Name, Readers};
use super::variant::{Names, Output};
use super::{about, film, library, media, skills, sound, standing, subtitles, voice, Project};
use crate::color;
use crate::model::{Fill, Prop, State, Tween};

/// Text of this size and above needs less contrast.
const LARGE: f32 = 40.0;

/// Errors first, then in the order of the scenes. A finding that several outputs share names them all.
pub fn check(p: &Project, outputs: &[Output]) -> Vec<Finding> {
    checked(p, outputs, true)
}

/// Without looking for faces and things in videos, which takes seconds the first time.
pub fn check_quickly(p: &Project, outputs: &[Output]) -> Vec<Finding> {
    checked(p, outputs, false)
}

fn checked(p: &Project, outputs: &[Output], is_whole: bool) -> Vec<Finding> {
    let mut found: Vec<Finding> = Vec::new();
    for output in outputs {
        let (compiled, mut own) = film::compiled(p, output);
        if let (Some(compiled), Ok((script, template))) = (compiled, p.typed(output)) {
            own.extend(media::inspect(&p.dir, &compiled, script.fps, is_whole));
            own.extend(sound::inspect(p, &script, &compiled));
            own.extend(scenes(&script, &template, &compiled, output));
            own.extend(pace(&script, &template.rules, &compiled));
            own.extend(late(&script, &compiled, output));
            own.extend(too_often(p, &script));
            let format = script.formats.iter().find(|format| format.name == output.format);
            own.extend(format.into_iter().flat_map(|format| standing::covered(&compiled, format, &script.scenes, &output.name)));
        }
        found.extend(own.into_iter().map(|finding| named(finding, output)));
    }
    let (gaps, strays) = loose_ends(p);
    // The compiler tells the same about layouts in use, with the scene that shows it.
    let told: BTreeSet<String> = found.iter().filter(|f| f.code == "unknown-reference").map(|f| claim(&f.message)).collect();
    let is_asked = |finding: &Finding| finding.outputs.is_empty() || outputs.iter().any(|o| finding.outputs.contains(&o.name));
    found.extend(gaps.into_iter().filter(|gap| is_asked(gap) && !told.contains(&claim(&gap.message))));
    found.extend(strays.into_iter().filter(is_asked).map(|stray| Finding {
        code: "override-unused",
        severity: Severity::Warning,
        fix: Some("remove the override, or correct the id".into()),
        ..stray
    }));
    found.extend(unused_fields(p));
    found.extend(other_cases(p));
    found.extend(unknown_skills(p));

    let mut found = merged(found);
    let order: Vec<&str> = p.script["scenes"].as_array().into_iter().flatten().filter_map(|scene| scene["id"].as_str()).collect();
    let place = |finding: &Finding| finding.scene.as_ref().and_then(|scene| order.iter().position(|id| id == scene));
    found.sort_by_key(|finding| (finding.severity != Severity::Error, place(finding)));
    found
}

fn named(finding: Finding, output: &Output) -> Finding {
    let outputs = if finding.outputs.is_empty() { vec![output.name.clone()] } else { finding.outputs };
    Finding { outputs, ..finding }
}

/// The part of a message such as `there is no font "x"` that says which name is missing.
fn claim(message: &str) -> String {
    let from = message.find("there is no").unwrap_or_default();
    message[from..].split_inclusive('"').take(2).collect()
}

fn scenes(script: &Script, template: &Template, compiled: &Compiled, output: &Output) -> Vec<Finding> {
    let mut found = Vec::new();
    for (((scene, time), placed), over) in script.scenes.iter().zip(&compiled.scenes).zip(&compiled.placed).zip(&compiled.over) {
        let site = Site { output: &output.name, scene: &scene.id };
        if let Some(layout) = template.layouts.get(&scene.layout).filter(|layout| !layout.formats.contains(&output.format)) {
            let message =
                format!("the layout \"{}\" is arranged for {}, not for {}", scene.layout, layout.formats.join(", "), output.format);
            let fix = format!("arrange it and add \"{}\" to its `formats`", output.format);
            found.push(site.error("format-missing", "layout", None, message, fix));
        }
        numbers(scene, site, &mut found);
        if let Some(voice) = compiled.voices.iter().find(|voice| voice.scene == scene.id) {
            let spoken_until = voice.at + voice.spoken.seconds - time.first as f64 / script.fps;
            let seconds = time.frames as f64 / script.fps;
            // The last frame is rounded up, never down.
            if seconds < spoken_until - 1e-6 {
                let message = format!("the scene lasts {} s, but its voice ends at {} s", rounded(seconds), rounded(spoken_until));
                let fix = "use \"voice\" as the length, or more seconds";
                let finding = site.error("length-below-voice", "length", None, message, fix.into());
                // The length of a planned voice is only a guess, which must not stop a film.
                found.push(if voice.spoken.audio.is_none() { warning(finding) } else { finding });
            }
            let own = scene.voice.as_ref().expect("a voice was read");
            if voice.spoken.audio.is_none() {
                let message = "there is no audio yet; the length is a guess from `text`".into();
                found.push(warning(site.error("voice-missing", "voice", None, message, "make the audio and set `src`".into())));
            }
            let has_captions = |placed: &[Placed]| placed.iter().any(shows_captions);
            let has_phrases = scene.cues.values().any(|cue| matches!(cue, Cue::Phrase { .. }));
            if voice.spoken.is_guessed && (has_phrases || has_captions(placed) || has_captions(over)) {
                let message = "the audio has no word times, so captions and spoken cues come only near their words".into();
                let fix = "add `timings`, a JSON list of [start, end, \"word\"], or use an ElevenLabs file";
                found.push(warning(site.error("timings-missing", "voice", None, message, fix.into())));
            }
            if voice::outdated(own, &voice.spoken) {
                let message = "the audio says something else than `text`".into();
                let fix = "make the audio again, or correct `text`";
                found.push(warning(site.error("voice-outdated", "voice", None, message, fix.into())));
            }
            if own.captions.as_ref().is_some_and(|lines| !lines.is_empty() && voice::hand_captions(&voice.spoken, lines).1) {
                let message = "the captions written by hand do not fit the audio".into();
                let fix = "correct `captions`, or remove them to have them made from the audio";
                found.push(warning(site.error("captions-outdated", "voice/captions", None, message, fix.into())));
            }
        }
        let film = Rect { x: 0.0, y: 0.0, w: compiled.film.width as f32, h: compiled.film.height as f32 };
        outside(placed, film, site, &mut found);
        contrast(placed, template, site, &mut found);
    }
    found
}

/// The limits of the template on cuts and effects, and what YouTube asks of chapters.
fn pace(script: &Script, rules: &Rules, compiled: &Compiled) -> Vec<Finding> {
    let mut found = Vec::new();
    let mut note = |code, path: String, message: String, fix: &str| {
        found.push(warning(Finding::error(code, &path, format!("{path}: {message}"), Some(fix.into()))));
    };
    let film = compiled.scenes.last().map_or(0.0, |last| (last.first + last.frames) as f64 / script.fps);
    // A cut is where a scene or a clip begins.
    let mut cuts: Vec<(f64, String)> = Vec::new();
    for (scene, time) in script.scenes.iter().zip(&compiled.scenes) {
        let begin = time.first as f64 / script.fps;
        let end = begin + time.frames as f64 / script.fps;
        cuts.push((begin, format!("script/scenes/{}", scene.id)));
        let mut starts: BTreeMap<&str, f64> = BTreeMap::new();
        for clip in &scene.clips {
            let at = starts.get(clip.slot.as_str()).copied();
            if let Some(at) = at.filter(|at| *at < end) {
                cuts.push((at, format!("script/scenes/{}/clips/{}", scene.id, clip.id)));
            }
            starts.insert(
                &clip.slot,
                at.unwrap_or(begin) + clip.out.map_or(f64::MAX, |out| pace::takes(Speed::used(&clip.speed), clip.r#in, out)),
            );
        }
    }
    cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (i, (from, path)) in cuts.iter().enumerate() {
        let to = cuts.get(i + 1).map_or(film, |next| next.0);
        let shot = to - from;
        let spoken: f64 = compiled.talk.iter().map(|(a, b, _)| (b.min(to) - a.max(*from)).max(0.0)).sum();
        let most = if spoken * 2.0 >= shot { rules.max_speech_shot.or(rules.max_shot) } else { rules.max_shot };
        if let Some(most) = most.filter(|most| shot > most + 1e-6) {
            let message = format!("nothing is cut for {:.1} s, longer than the {most} s of the template's `rules`", shot);
            note("shot-too-long", path.clone(), message, "cut to something else, or shorten it");
        }
        // The last shot may be as short as its sound.
        if let Some(least) = rules.min_shot.filter(|least| shot < least - 1e-6 && i + 1 < cuts.len()) {
            let message = format!("it shows for {:.2} s, shorter than the {least} s of the template's `rules`", shot);
            note("shot-too-short", path.clone(), message, "show it longer, or leave it out");
        }
    }
    let effects = script.audio.iter().filter(|track| track.role == Role::Effect).count();
    if let Some(most) = rules.effects_per_minute.filter(|most| film > 0.0 && effects as f64 * 60.0 / film.max(60.0) > *most) {
        let message = format!("{effects} effects in {film:.0} s are more than the {most} a minute of the template's `rules`");
        note("too-many-effects", "script/audio".into(), message, "keep the effects that carry something");
    }
    let chapters = subtitles::chapters(script, compiled);
    let is_short = || {
        chapters.windows(2).any(|pair| pair[1].0 - pair[0].0 < subtitles::CHAPTER)
            || film - chapters[chapters.len() - 1].0 < subtitles::CHAPTER
    };
    if !chapters.is_empty() && (chapters[0].0 > 0.0 || chapters.len() < subtitles::CHAPTERS || is_short()) {
        let message = "YouTube will not show these chapters".into();
        note("chapters-unusable", "script/scenes".into(), message, "start one with the first scene, and have at least 3 of 10 s or more");
    }
    found
}

/// Parts that are still on their way when the element goes. A longer translation has more letters than the first text.
fn late(script: &Script, compiled: &Compiled, output: &Output) -> Vec<Finding> {
    let mut found = Vec::new();
    let film = compiled.placed.iter().zip(&compiled.over).zip(&compiled.moves);
    for ((scene, time), ((placed, over), [moves, over_moves])) in script.scenes.iter().zip(&compiled.scenes).zip(film) {
        let site = Site { output: &output.name, scene: &scene.id };
        let (begin, seconds) = (time.first as f64 / script.fps, time.frames as f64 / script.fps);
        let mut told = Tardy::default();
        parts(placed, &mut moves.iter(), (f64::INFINITY, f64::INFINITY), &mut told);
        found.extend(told.0.into_values().map(|(id, part)| {
            let (message, fix) = part.told(0.0);
            let finding = site.error("stagger-too-long", &format!("elements/{id}/motion/{}", part.entry), Some(id), message, fix);
            // The last picture in which it can be seen that some are missing.
            warning(Finding { time: Some(rounded((part.limit() - 1.0 / script.fps).max(0.0))), ..finding })
        }));
        // An element of the film is told in the scene in which its first part starts.
        let mut told = Tardy::default();
        parts(over, &mut over_moves.iter(), (f64::INFINITY, f64::INFINITY), &mut told);
        let is_here = |part: &Part| part.start >= -1e-6 && part.start < seconds - 1e-6;
        found.extend(told.0.into_values().filter(|(_, part)| is_here(part)).map(|(id, part)| {
            let (message, fix) = part.told(begin);
            let path = format!("script/elements/{id}/motion/{}", part.entry);
            let finding = Finding::error("stagger-too-long", &path, format!("{path}: {message}"), Some(fix));
            warning(Finding { element: Some(id.into()), ..finding })
        }));
    }
    found
}

/// The last part of a staggered entrance, in seconds of the scene.
struct Part<'a> {
    entry: &'a str,
    count: usize,
    /// What the parts are called.
    name: &'a str,
    start: f64,
    arrives: f64,
    gone: f64,
    leaves: f64,
    /// The largest `each` with which it arrives in time.
    fits: f64,
}

/// By element and entry the part that misses most, with the id of its element. The texts of captions share both.
#[derive(Default)]
struct Tardy<'a>(BTreeMap<(&'a str, &'a str), (&'a str, Part<'a>)>);

impl Part<'_> {
    fn limit(&self) -> f64 {
        self.gone.min(self.leaves)
    }

    /// The message and the fix, with times that count from `begin` seconds earlier.
    fn told(&self, begin: f64) -> (String, String) {
        let Part { count, name, arrives, gone, leaves, fits, .. } = self;
        let (end, longer) = if leaves < gone { ("it begins to leave", "let it leave later") } else { ("it is gone", "show it longer") };
        let (arrives, limit) = (rounded(begin + arrives), rounded(begin + self.limit()));
        let message = format!("the last of {count} {name} arrives at {arrives} s, but {end} at {limit} s");
        let fix = if *fits >= 0.001 {
            format!("use `each` {fits} or less, or {longer}")
        } else {
            format!("let each part arrive sooner, or {longer}")
        };
        (message, fix)
    }
}

/// `gone` and `leaves` are when the elements around these are gone, and when they begin to fade.
fn parts<'a>(placed: &'a [Placed], moves: &mut std::slice::Iter<'a, Moves>, (gone, leaves): (f64, f64), told: &mut Tardy<'a>) {
    for element in placed {
        let Some(own) = moves.next() else { return };
        let shown = element.item.map_or(own.window.1, |(_, to)| to.min(own.window.1));
        let (gone, leaves) = (gone.min(shown), leaves.min(leaving(&own.tweens).unwrap_or(f64::INFINITY)));
        let entries = element.element.motion.iter().filter(|entry| entry.stagger.is_some());
        for (entry, stagger) in entries.zip(&own.staggered).filter(|(_, stagger)| stagger.spread > 0.0) {
            let Some((start, first)) = arriving(&stagger.tweens) else { continue };
            let leaves = own.staggered.iter().filter_map(|other| hides(other, stagger)).fold(leaves, f64::min);
            let steps = stagger.spread / stagger.each;
            let fits = (((gone.min(leaves) - first) / steps + 1e-9) * 1000.0).floor() / 1000.0;
            let name = stagger.by.unwrap_or("children");
            let part = Part { entry: &entry.id, count: stagger.count, name, start, arrives: first + stagger.spread, gone, leaves, fits };
            // Nobody sees the last hundredth of a second of an ease.
            if part.arrives <= part.limit() + 0.01 {
                continue;
            }
            let key = (element.element.id.as_str(), entry.id.as_str());
            if told.0.get(&key).is_none_or(|(_, known)| part.fits < known.fits) {
                told.0.insert(key, (&element.id, part));
            }
        }
        parts(&element.children, moves, (gone, leaves), told);
    }
}

/// When the first part starts and when it is at rest, if it comes from somewhere else.
fn arriving(tweens: &[Tween]) -> Option<(f64, f64)> {
    let props: BTreeSet<Prop> = tweens.iter().map(|tween| tween.prop).collect();
    let arrives = props.into_iter().filter_map(|prop| {
        let own: Vec<&Tween> = tweens.iter().filter(|tween| tween.prop == prop).collect();
        let calm = *State::default().of(prop);
        // A size has no rest that is known here, but what grows from nothing was not there before.
        let is_there = |n: f32| if matches!(prop, Prop::W | Prop::H) { n > 0.0 } else { n == calm };
        let end = own.iter().find(|tween| is_there(tween.to)).filter(|_| !is_there(own[0].from))?;
        Some((own[0].at, end.at + end.dur))
    });
    arrives.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
}

/// When something begins to fade or to shrink that is hidden in the end.
fn leaving(tweens: &[Tween]) -> Option<f64> {
    let hiding = [Prop::Opacity, Prop::Scale, Prop::ScaleX, Prop::ScaleY].into_iter().filter_map(|prop| {
        let own: Vec<&Tween> = tweens.iter().filter(|tween| tween.prop == prop).collect();
        own.last().filter(|tween| tween.to <= 0.0 && tween.again.is_none())?;
        let way = own.iter().rev().take_while(|tween| tween.from > tween.to && tween.again.is_none());
        way.last().map(|tween| tween.at)
    });
    hiding.reduce(f64::min)
}

/// When an exit begins to hide the part that arrives last. Between other orders of the parts nothing sure can be said.
fn hides(exit: &Staggered, entrance: &Staggered) -> Option<f64> {
    let first = leaving(&exit.tweens)?;
    match (entrance.from, exit.from) {
        ("start", "end") | ("end", "start") => Some(first),
        (one, other) if one == other && (one != "random" || exit.count == entrance.count) => Some(first + exit.spread),
        _ => None,
    }
}

pub fn shows_captions(placed: &Placed) -> bool {
    placed.element.kind == Kind::Captions || placed.children.iter().any(shows_captions)
}

pub(super) fn warning(finding: Finding) -> Finding {
    Finding { severity: Severity::Warning, ..finding }
}

/// Numbers that can be read, but make no sense.
fn numbers(scene: &Scene, site: Site, found: &mut Vec<Finding>) {
    let mut note = |place: String, message: String, fix: &str| {
        found.push(site.error("out-of-range", &place, None, message, fix.into()));
    };
    for clip in &scene.clips {
        let place = format!("clips/{}", clip.id);
        if clip.out.is_some_and(|out| out <= clip.r#in) {
            note(place.clone(), "`out` is not after `in`".into(), "set `out` to a later time, or remove it");
        }
        clip.focus.faults().into_iter().for_each(|(message, fix)| note(place.clone(), message, fix));
        clip.speed.iter().flat_map(Speed::faults).for_each(|(message, fix)| note(place.clone(), message, fix));
        clip.cutout.iter().flat_map(Cutout::faults).for_each(|(message, fix)| note(place.clone(), message, fix));
    }
    for (i, view) in scene.camera.iter().enumerate() {
        view.faults().into_iter().for_each(|(message, fix)| note(format!("camera/{i}"), message, fix));
        if i > 0 && view.at < scene.camera[i - 1].at {
            note(format!("camera/{i}"), "the camera's entries are not in the order of their times".into(), "sort them by `at`");
        }
    }
    let pads = scene.voice.iter().flat_map(|voice| [("lead", voice.lead), ("tail", voice.tail)]);
    for (name, seconds) in pads.filter_map(|(name, seconds)| Some((name, seconds?))).filter(|(_, seconds)| *seconds < 0.0) {
        note(format!("voice/{name}"), format!("`{name}` is {seconds} s"), "use 0 or more");
    }
}

/// Text that reaches out of the picture, and anything else that lies wholly outside. Judged without motion, so at rest.
fn outside(placed: &[Placed], film: Rect, site: Site, found: &mut Vec<Finding>) {
    // What is pinned lies on its surface, wherever it stands itself.
    for element in placed.iter().filter(|element| element.element.pin.is_none()) {
        let rect = element.rect;
        let is_drawn = !matches!(element.element.kind, Kind::Group | Kind::Repeat | Kind::Captions);
        let is_gone = rect.x >= film.w || rect.y >= film.h || rect.x + rect.w <= 0.0 || rect.y + rect.h <= 0.0;
        let is_cut = |r: &Rect| r.x < -0.5 || r.y < -0.5 || r.x + r.w > film.w + 0.5 || r.y + r.h > film.h + 0.5;
        let lines: Vec<Rect> = element.lines.iter().map(|line| Rect { x: line.x, y: line.y, w: line.w, h: line.h }).collect();
        if lines.iter().any(is_cut) || is_drawn && is_gone && lines.is_empty() && element.element.kind != Kind::Text {
            let what = if lines.is_empty() { "the element lies outside the picture" } else { "the text reaches out of the picture" };
            let message = format!("{what}: x {:.0}, y {:.0}, w {:.0}, h {:.0}", rect.x, rect.y, rect.w, rect.h);
            let place = format!("elements/{}", element.id);
            found.push(warning(site.error("off-picture", &place, Some(&element.id), message, "move it into the picture".into())));
        }
        outside(&element.children, film, site, found);
    }
}

/// A box that may be the background of a text. Without a colour nobody knows how the text looks on it.
struct Ground {
    rect: Rect,
    color: Option<Color>,
}

fn contrast(placed: &[Placed], template: &Template, site: Site, found: &mut Vec<Finding>) {
    let mut grounds = Vec::new();
    let mut told = BTreeSet::new();
    look(placed, true, &mut grounds, &mut |element, grounds| {
        let style = element.element.style.as_ref().and_then(|name| template.tokens.text.get(name));
        let Some(style) = style else { return };
        for line in &element.lines {
            let area = Rect { x: line.x, y: line.y, w: line.w, h: line.h };
            let Some(ground) = grounds.iter().rev().find(|ground| touches(ground.rect, area)) else { return };
            let Some(below) = ground.color.filter(|_| holds(ground.rect, area)) else { return };
            for span in &line.spans {
                let Some(own) = solid(&span.color) else { continue };
                let ratio = ratio(own, below);
                let wanted = if style.size >= LARGE { 3.0 } else { 4.5 };
                if ratio < wanted && told.insert(element.element.id.clone()) {
                    let hex = |c: Color| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
                    let message = format!("the contrast of {} on {} is {ratio:.1}, below {wanted}", hex(own), hex(below));
                    let place = format!("elements/{}", element.id);
                    let fix = "use a darker or lighter colour for the text or its background";
                    found.push(warning(site.error("low-contrast", &place, Some(&element.id), message, fix.into())));
                }
            }
        }
    });
}

/// Goes through the elements from the bottom up and calls `text` with what lies below each text.
fn look<'a>(placed: &'a [Placed], is_still: bool, grounds: &mut Vec<Ground>, text: &mut dyn FnMut(&'a Placed, &[Ground])) {
    for element in placed {
        let own = &element.element;
        // On a surface in a video nobody knows what lies below.
        let mut nothing = Vec::new();
        let grounds = if own.pin.is_some() { &mut nothing } else { &mut *grounds };
        let is_still = is_still && own.motion.is_empty() && own.opacity.is_none_or(|n| n >= 1.0) && element.item.is_none();
        match own.kind {
            Kind::Text => text(element, grounds),
            Kind::Group | Kind::Repeat | Kind::Captions => {}
            Kind::Rect if own.fill.is_none() => {}
            Kind::Rect => {
                // The text of a caption comes and goes together with the box around it.
                let color = own.fill.as_ref().and_then(solid).filter(|_| is_still || element.item.is_some());
                grounds.push(Ground { rect: element.rect, color });
            }
            _ => grounds.push(Ground { rect: element.rect, color: None }),
        }
        look(&element.children, is_still, grounds, text);
    }
}

fn solid(fill: &Fill) -> Option<Color> {
    match fill {
        Fill::Solid(hex) => color::parse(hex).ok().filter(|color| color.a() == 255),
        Fill::Linear { .. } => None,
    }
}

fn touches(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

fn holds(a: Rect, b: Rect) -> bool {
    a.x <= b.x + 0.5 && a.y <= b.y + 0.5 && a.x + a.w >= b.x + b.w - 0.5 && a.y + a.h >= b.y + b.h - 0.5
}

/// The contrast ratio of WCAG.
fn ratio(a: Color, b: Color) -> f64 {
    let light = |c: Color| {
        let part = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(c.r()) + 0.7152 * part(c.g()) + 0.0722 * part(c.b())
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Sounds that a film has more often than their description allows.
fn too_often(p: &Project, script: &Script) -> Vec<Finding> {
    let mut times: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let files = script.audio.iter().filter(|track| track.synth.is_none());
    files.for_each(|track| times.entry(&track.src).or_default().push(&track.id));
    times.retain(|_, ids| ids.len() > 1);
    let tell = |(src, ids): (&str, Vec<&str>)| {
        let most = about::of(&p.dir.join(src))?.most.filter(|most| ids.len() > *most)?;
        let path = format!("script/audio/{}", ids[most]);
        let message = format!("{path}: \"{src}\" is used {} times, and its description allows {most}", ids.len());
        Some(warning(Finding::error("sound-too-often", &path, message, Some("take another sound, or leave it out".into()))))
    };
    times.into_iter().filter_map(tell).collect()
}

/// Names of the library that Windows takes for the file although large and small letters differ. Other systems do not find it.
fn other_cases(p: &Project) -> Vec<Finding> {
    fn walk(value: &Value, path: String, found: &mut Vec<Finding>) {
        match value {
            Value::String(text) => {
                let Some(name) = library::name(text).filter(|name| library::fault(name).is_none()) else { return };
                if !library::path(Path::new(""), text).is_ok_and(|file| file.is_file()) {
                    return;
                }
                if let Some(real) = library::other_case(name) {
                    let message =
                        format!("{path}: \"{text}\" is called \"{}\", and other computers will not find it", library::named(&real));
                    found.push(warning(Finding::error("name-case", &path, message, Some(format!("write \"{}\"", library::named(&real))))));
                }
            }
            Value::Array(items) => items.iter().enumerate().for_each(|(i, item)| {
                let step = item["id"].as_str().or(item["element"]["id"].as_str()).map_or_else(|| i.to_string(), String::from);
                walk(item, format!("{path}/{step}"), found);
            }),
            Value::Object(map) => map.iter().for_each(|(key, item)| walk(item, format!("{path}/{key}"), found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    walk(&p.script, "script".into(), &mut found);
    walk(&p.template, "template".into(), &mut found);
    found
}

fn unknown_skills(p: &Project) -> Vec<Finding> {
    let chosen = p.script["agent"]["skills"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>();
    if chosen.is_empty() {
        return Vec::new();
    }
    let known = skills::list(&p.dir);
    let lost = chosen.into_iter().filter(|name| !known.iter().any(|skill| skill.name == *name));
    let tell = |name| {
        let path = "script/agent/skills";
        let fix = format!("put its folder into {} or into `skills` of the film, or take the name away", skills::folder().display());
        warning(Finding::error("skill-missing", path, format!("{path}: there is no skill \"{name}\" here"), Some(fix)))
    };
    lost.map(tell).collect()
}

fn unused_fields(p: &Project) -> Vec<Finding> {
    let names = Names::of(&p.script).unwrap_or_default();
    let index = Index::of(p, &names);
    let mut found = Vec::new();
    for scene in &index.scenes {
        let reads = |readers: &Readers| match readers {
            Readers::Scene(id) => *id == scene.id,
            Readers::Layouts(layouts) => layouts.iter().any(|layout| scene.layouts.contains(layout)),
            Readers::Every => true,
            Readers::Rows => false,
        };
        let is_read = |field: &String| index.refs.iter().any(|r| r.kind == Name::Field && r.name == *field && reads(&r.readers));
        for field in scene.fields.iter().collect::<BTreeSet<_>>().into_iter().filter(|field| !is_read(field)) {
            let path = format!("script/scenes/{}/fields/{field}", scene.id);
            let message = format!("{path}: no element shows this field");
            let fix = "remove it, or show it with an element";
            found.push(warning(Finding::error("field-unused", &path, message, Some(fix.into()))));
        }
    }
    found
}

/// Whether the findings stop a render.
pub fn has_errors(found: &[Finding]) -> bool {
    found.iter().any(|finding| finding.severity == Severity::Error)
}
