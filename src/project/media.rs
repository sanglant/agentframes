//! Turns each clip into what the engine takes: the box's size, the film's rate and BT.709, made once and kept.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::thread::JoinHandle;

use anyhow::{ensure, Context, Result};
use skia_safe::{images, surfaces, AlphaType, ColorType, CubicResampler, Data, ImageInfo, SamplingOptions};

use super::camera::Punch;
use super::check::{rounded, Finding, Severity};
use super::compile::{ClipJob, Compiled, Grade, Paced};
use super::cutout::{Cutout, Subject};
use super::focus::{On, Steer};
use super::format::Look;
use super::library;
use super::nodes::Matched;
use super::pace::Frames;
use super::pin;
use super::steer::{self, Move, Pose, Seen};
use crate::model::{Mark, Node, Pin, Raw, Reel, Shape, Tween, VideoLayer, View};
use crate::system;
use crate::video::{self, Matrix, Media};
use crate::vision;

pub(super) const CLIPS: &str = ".agentframes/cache/clips";
/// Goes into every key: raise it when the same job would give other pixels.
const RECIPE: u32 = 2;
pub(super) const AT_ONCE: usize = 4;
/// From this zoom on, a source finer than its box is worth a working copy of twice the size.
const CLOSE: f32 = 1.25;
/// Formats that name no place for a time: ffmpeg's seek can land frames after the wanted one.
const WITHOUT_INDEX: [&str; 5] = ["mpegts", "mpeg", "mpegvideo", "h264", "hevc"];
/// What ffmpeg says when a seek lands inside an open group of frames, although the pictures shown are right.
const HARMLESS: [&str; 3] = ["mmco: unref short failure", "co located POCs unavailable", "Last message repeated"];
const SCALER: &str = "flags=lanczos+accurate_rnd+full_chroma_int";
/// Seconds of a video that are converted at a time. Longer pieces are made again less often when a clip is trimmed, but of a short clip
/// from a long recording most of the work would be for nothing.
const PIECE: f64 = 5.0;
/// Pieces were this long once. Those that are there are taken, so that nobody's clips are converted again.
const LONG_PIECE: f64 = 20.0;
/// The longest side that a converted video keeps.
const WIDEST: f64 = 2560.0;
/// For pictures one can see through, which H.264 cannot hold.
const CLEAR: [&str; 9] = ["-an", "-c:v", "ffv1", "-g", "1", "-colorspace", "bt709", "-color_range", "tv"];
const ENCODING: [&str; 19] = [
    "-an",
    "-c:v",
    "libx264",
    "-preset",
    "veryfast",
    "-crf",
    "12",
    "-g",
    "30",
    "-pix_fmt",
    "yuv420p",
    "-color_range",
    "tv",
    "-colorspace",
    "bt709",
    "-color_primaries",
    "bt709",
    "-color_trc",
    "bt709",
];

/// The shorter side of a small copy, which the editor plays: a camera's file is several times as much work to read.
const SMALL: usize = 540;
/// Goes after `ENCODING`, for a copy that is made and read fast.
const LIGHT: [&str; 8] = ["-preset", "ultrafast", "-tune", "fastdecode", "-crf", "20", "-g", "10"];

/// Why a clip cannot be prepared, as a finding tells it.
#[derive(Debug)]
struct Fault {
    code: &'static str,
    message: String,
    fix: String,
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Fault {}

fn fault(code: &'static str, message: String, fix: &str) -> anyhow::Error {
    Fault { code, message, fix: fix.into() }.into()
}

fn too_short(job: &ClipJob, missing: f64) -> anyhow::Error {
    let (frames, from) = (job.frames, rounded(job.from));
    let message = format!("\"{}\" is too short for {frames} frames from {from} s: {} s are missing", job.src, rounded(missing));
    fault("clip-too-short", message, "start earlier with `in`, make the scene shorter, or use a longer file")
}

/// What a job gave: the layer, and what a finding may have to tell about its source.
struct Made {
    layer: VideoLayer,
    /// How many frames it shows. A loose one may have fewer than asked for, or none.
    frames: usize,
    /// Sound channels of the source.
    channels: u32,
    /// What ffmpeg complained about while it made the layer all the same.
    trouble: Option<String>,
    /// Its background was taken away, and nothing was left.
    is_bare: bool,
    /// The whole video with its light, if this was cut out of an HDR clip.
    light: Option<VideoLayer>,
}

/// A layer the engine accepts that shows the job's part of the clip. Paths start at the project folder `dir`.
pub fn prepare(dir: &Path, job: &ClipJob, fps: f64) -> Result<VideoLayer> {
    Ok(one(dir, job, fps)?.layer)
}

/// The layers in the order of the jobs, or the first error.
pub fn prepare_all(dir: &Path, jobs: &[ClipJob], fps: f64) -> Result<Vec<VideoLayer>> {
    each(jobs, |job| one(dir, job, fps)).into_iter().map(|made| Ok(made?.layer)).collect()
}

/// What is wrong with the clips, without converting any. Like those of `fill`, the findings name no output. Whether what a video
/// should follow can be found in it is only known after looking into it.
pub fn inspect(dir: &Path, compiled: &Compiled, fps: f64, looks_into: bool) -> Vec<Finding> {
    let seen = each(&compiled.clips, |job| {
        let Examined { path, media, .. } = examine(dir, job, fps)?;
        let steer = job.steer.as_ref().filter(|_| looks_into);
        let steered = steer.map(|steer| views(dir, &path, &media, steer, fps, (media.w, media.h), 1.0).map(|made| made.1));
        let mut missed: Vec<Finding> = steered.transpose()?.unwrap_or_default().into_iter().map(|message| lost(job, message)).collect();
        let matched = job.entry.matched.as_ref().filter(|_| looks_into);
        let met = matched.map(|matched| met(dir, job, matched, (media.w, media.h), fps));
        missed.extend(met.and_then(Result::err).map(|e| unmatched(job, &e)));
        Ok((media.channels, missed))
    });
    let mut found = Vec::new();
    for (job, seen) in compiled.clips.iter().zip(seen) {
        let (seen, missed) = seen.map_or_else(|e| (Err(e), Vec::new()), |(channels, missed)| (Ok((channels, None)), missed));
        found.extend(findings(job, seen));
        found.extend(missed);
    }
    if looks_into {
        let mut pins = Vec::new();
        let nodes = compiled.film.scenes.iter().flat_map(|scene| scene.under.iter().chain(&scene.over));
        nodes.for_each(|node| {
            node.each_pin(&mut |reel, pin| {
                let job = compiled.clips.iter().find(|job| job.node.as_ref() == Some(&reel.src));
                // A scene with several clips has all its nodes more than once.
                let is_new = |(_, known, other): &(_, &Reel, &Pin)| known.src != reel.src || other.mark != pin.mark;
                if let Some(job) = job.filter(|_| pins.iter().all(is_new)) {
                    pins.push((job, reel, pin));
                }
            })
        });
        let laid = |(job, reel, pin): &(&ClipJob, &Reel, &Pin)| laid(dir, job, reel.at, job.frames, pin, fps).map(|laid| laid.missed);
        for ((job, _, pin), missed) in pins.iter().zip(each(&pins, laid)) {
            found.extend(missed.unwrap_or_else(|e| Some(format!("{e:#}"))).and_then(|message| unpinned(job, pin, message)));
        }
    }
    once(found)
}

/// Puts every clip into its engine scene. A clip that cannot be shown gives a finding, which names no output.
pub fn fill(dir: &Path, compiled: &mut Compiled, fps: f64) -> Vec<Finding> {
    let made = each(&compiled.clips, |job| one(dir, job, fps));
    let mut found = Vec::new();
    let mut reels: HashMap<&str, (Made, &ClipJob)> = HashMap::new();
    for (job, made) in compiled.clips.iter().zip(made) {
        let told = made.map(|mut made| {
            let told = (made.channels, made.trouble.take());
            found.extend(made.is_bare.then(|| bare(job)));
            match &job.node {
                Some(node) => drop(reels.insert(node, (made, job))),
                None => compiled.film.scenes[job.index].video = Some(made.layer),
            }
            told
        });
        found.extend(findings(job, told));
    }
    let mut unseen = Vec::new();
    let mut put = |node: &mut Node| {
        let Shape::Video(reel) = &node.shape else { return };
        let Some((made, job)) = reels.get(reel.src.as_str()) else { return node.pins.clear() };
        for pin in &mut node.pins {
            let missed = match laid(dir, job, reel.at, made.frames, pin, fps) {
                Ok(Laid { area, spots, missed }) => {
                    (pin.area, pin.spots) = (area, spots);
                    missed
                }
                Err(e) => Some(format!("{e:#}")),
            };
            found.extend(missed.and_then(|message| unpinned(job, pin, message)));
            pin.mark = None;
        }
    };
    for scene in &mut compiled.film.scenes {
        Node::each_video(&mut scene.under, &mut put);
        Node::each_video(&mut scene.over, &mut put);
    }
    let mut show = |reel: &mut Reel, area: (f32, f32)| {
        let Some((Made { layer, frames, light, .. }, job)) = reels.get(reel.src.as_str()).filter(|(made, _)| made.frames > 0) else {
            return false;
        };
        let size = (layer.w, layer.h);
        let (seconds, crop) = (if job.is_held { reel.seconds } else { *frames as f64 / fps }, Some(window(size, area, job.focus)));
        let plays = job.is_held.then_some(*frames);
        let steered = job.steer.as_ref().map(|steer| {
            let path = dir.join(&job.src);
            let media = video::probe(&path)?;
            let (views, missed) = self::views(dir, &path, &media, steer, fps, size, f64::from(area.0) / f64::from(area.1))?;
            // The frames of the clip from the one on that shows first here.
            let count = (seconds * fps).ceil() as usize + 1;
            let begin = frame_at(steer.span.0, fps) as f64;
            let Some(paced) = &job.paced else {
                let skipped = (frame_at(job.from, fps) as f64 - begin).max(0.0) as usize;
                let shown = views.iter().skip(skipped.min(views.len().saturating_sub(1))).take(count);
                return anyhow::Ok((shown.copied().collect(), missed));
            };
            let view = |n: usize| view_between(&views, shown_at(paced, &media, n, fps) * fps - begin);
            Ok(((0..count).map(view).collect(), missed))
        });
        let (views, missed) = steered.transpose().map_or_else(|e| (Vec::new(), vec![format!("{e:#}")]), Option::unwrap_or_default);
        unseen.extend(missed.into_iter().map(|message| lost(job, message)));
        let views = if job.entry.punch.is_none() && job.entry.matched.is_none() {
            views
        } else {
            let count = (seconds * fps).ceil() as usize + 1;
            let still = crop.map_or(View { x: 0.0, y: 0.0, w: 1.0, h: 1.0, turn: 0.0 }, |(x, y, w, h)| View {
                x: x + w / 2.0,
                y: y + h / 2.0,
                w,
                h,
                turn: 0.0,
            });
            let own = |n: usize| views.get(n).or(views.last()).copied().unwrap_or(still);
            let matched = job.entry.matched.as_ref().and_then(|matched| match met(dir, job, matched, size, fps) {
                Ok(view) => Some((view, matched)),
                Err(e) => {
                    unseen.push(unmatched(job, &e));
                    None
                }
            });
            let view = |n: usize| {
                let since = job.entry.since + n as f64 / fps;
                let mut view = own(n);
                if let Some((met, how)) = &matched {
                    let share = if how.length > 0.0 { (since / how.length).min(1.0) } else { 1.0 };
                    view = between(met, &view, how.ease.apply(share as f32));
                }
                job.entry.punch.map_or(view, |punch| closer(view, &punch, since))
            };
            (0..count).map(view).collect()
        };
        let of = |layer: &VideoLayer, views: Vec<View>, light: Option<Box<Reel>>| Reel {
            src: layer.src.clone(),
            at: reel.at,
            seconds,
            size,
            first: layer.first,
            crop,
            matrix: layer.matrix,
            plays,
            views,
            look: job.look.filter(|_| layer.matrix.is_hdr()).map(engine_look),
            light,
            raw: layer.raw.clone(),
        };
        let light = light.as_ref().map(|light| Box::new(of(light, views.clone(), None)));
        *reel = of(layer, views, light);
        true
    };
    for scene in &mut compiled.film.scenes {
        Node::retain_reels(&mut scene.under, &mut show);
        Node::retain_reels(&mut scene.over, &mut show);
    }
    found.extend(unseen);
    once(found)
}

/// The rate at which a file is read that plays at another speed. Phones record 29.8 frames a second, and not evenly. Such a file
/// is taken in the film's own rate: otherwise new pictures would be made between its frames even where it plays as it was
/// recorded, and what is pinned to it, which is measured in that rate, would be a part of a frame off.
fn own_rate(media: &Media, fps: f64) -> f64 {
    if media.fps <= 0.0 || (media.fps / fps - 1.0).abs() < 0.03 {
        fps
    } else {
        media.fps.clamp(1.0, 240.0)
    }
}

/// The second of the file from which the picture comes that is seen in this frame of a clip with a speed.
fn shown_at(paced: &Paced, media: &Media, n: usize, fps: f64) -> f64 {
    let second = paced.pace.file_at((frame_at(paced.played, fps) + n) as f64 / fps);
    if paced.speed.frames == Frames::Sharp {
        let rate = own_rate(media, fps);
        (second * rate + 1e-3).floor() / rate
    } else {
        second
    }
}

/// What a video shows at a second of its file, in pixels of its picture. What a cut does to it does not count.
fn seen_at(dir: &Path, job: &ClipJob, path: &Path, media: &Media, second: f64, size: (usize, usize), fps: f64) -> Result<View> {
    let area = (job.rect.w, job.rect.h);
    if let Some(steer) = &job.steer {
        let (views, _) = views(dir, path, media, steer, fps, size, f64::from(area.0) / f64::from(area.1))?;
        return Ok(view_between(&views, second * fps - frame_at(steer.span.0, fps) as f64));
    }
    let (x, y, w, h) = window(size, area, job.focus);
    Ok(View { x: x + w / 2.0, y: y + h / 2.0, w, h, turn: 0.0 })
}

/// Where something that is pinned lies: the box that covers the surface, where that is in every frame, and what was not found.
struct Laid {
    area: [f32; 4],
    spots: Vec<Option<[[f32; 2]; 4]>>,
    missed: Option<String>,
}

/// `at` is the second of the scene at which the clip shows its first of `frames` pictures.
fn laid(dir: &Path, job: &ClipJob, at: f64, frames: usize, pin: &Pin, fps: f64) -> Result<Laid> {
    let mark = pin.mark.as_ref().context("nobody has marked the surface")?;
    let path = dir.join(&job.src);
    let media = video::probe(&path)?;
    let hash = content_hash(&dir.join(CLIPS), &path).with_context(|| path.display().to_string())?;
    let end = frame_at(end_of(&media), fps).max(1);
    let marked = frame_at(mark.at, fps);
    ensure!(marked < end, "`at` of the pin is {} s, but the file ends at {} s", mark.at, rounded(end_of(&media)));
    let last = (end - 1) as f64;
    // In frames of the file at the film's rate.
    let place = |n: usize| match &job.paced {
        Some(paced) => shown_at(paced, &media, n, fps) * fps,
        None => (frame_at(job.from, fps) + n) as f64,
    };
    let places: Vec<f64> = (0..frames.max(1)).map(|n| place(n).clamp(0.0, last)).collect();
    let first = places.iter().copied().fold(last, f64::min) as usize;
    let count = places.iter().copied().fold(0.0, f64::max) as usize + 2 - first;
    let stretch = vision::Stretch { dir, file: &path, media: &media, hash: &hash, fps, first, count };
    let picture = (media.w as f64 * media.sar, media.h as f64);
    let shown = match mark.corners {
        Some(corners) => pin::shown(&vision::surface(&stretch, corners, marked)?, fps),
        None => {
            let size = (picture.0.round() as usize, media.h);
            let corners = pin::hung(pin.area, job.rect, &seen_at(dir, job, &path, &media, mark.at, size, fps)?, size);
            pin::carried(&corners, &vision::room(&stretch, marked, mark.by)?, picture.0 / picture.1)
        }
    };
    ensure!(!shown.is_empty(), "no picture could be read from {} s on", first as f64 / fps);
    let spot = |place: &f64| {
        let n = (*place as usize - first).min(shown.len() - 1);
        let (one, next, share) = (shown[n]?, shown[(n + 1).min(shown.len() - 1)], place.fract());
        let mix = |c: usize, i: usize| (one[c][i] + (next.map_or(one[c][i], |next| next[c][i]) - one[c][i]) * share) as f32;
        Some(std::array::from_fn(|c| std::array::from_fn(|i| mix(c, i))))
    };
    let spots: Vec<Option<[[f32; 2]; 4]>> = places.iter().map(spot).collect();
    // Only the time in which it shows counts.
    let is_wanted = |n: &usize| !crate::draw::bounds(&pin.node, at + *n as f64 / fps, &Default::default()).is_empty();
    let gone: Vec<usize> = (0..spots.len()).filter(|n| spots[*n].is_none()).filter(is_wanted).collect();
    let missed = gone.first().zip(gone.last()).map(|(from, to)| {
        let [from, to] = [from, to].map(|n| rounded((places[*n] / fps * 10.0).round() / 10.0));
        let seconds = rounded((gone.len() as f64 / fps * 10.0).round() / 10.0);
        let what = if mark.corners.is_some() { "surface is not seen" } else { "background cannot be followed" };
        format!("the {what} for {seconds} s between {from} s and {to} s of \"{}\", so nothing shows there", job.src)
    });
    Ok(Laid { area: pin::area(mark, pin.area, picture), spots, missed })
}

fn unpinned(job: &ClipJob, pin: &Pin, message: String) -> Option<Finding> {
    let Mark { path, element, corners, .. } = pin.mark.as_ref()?;
    let fix = match corners {
        Some(_) => "mark the corners at a moment in which the whole surface is seen and sharp, or show the element only while it is, with `from` and `to`",
        None => "give the pin a part of the background with clear edges as `by`, and an `at` in the same shot, or show the element only in this shot",
    };
    let scene = path.starts_with("script/scenes/").then(|| job.scene.clone());
    let finding = Finding::error("surface-lost", path, format!("{path}: {message}"), Some(fix.into()));
    Some(Finding { severity: Severity::Warning, scene, element: Some(element.clone()), ..finding })
}

/// Several parts of a clip can say the same.
pub(super) fn once(found: Vec<Finding>) -> Vec<Finding> {
    let mut all: Vec<Finding> = Vec::new();
    for finding in found {
        if !all.iter().any(|known| (&known.path, known.code, &known.message) == (&finding.path, finding.code, &finding.message)) {
            all.push(finding);
        }
    }
    all
}

/// The view between those of two frames.
fn view_between(views: &[View], at: f64) -> View {
    let at = at.clamp(0.0, views.len().saturating_sub(1) as f64);
    between(&views[at as usize], &views[(at as usize + 1).min(views.len() - 1)], at.fract() as f32)
}

fn between(a: &View, b: &View, share: f32) -> View {
    let mix = |a: f32, b: f32| a + (b - a) * share;
    View { x: mix(a.x, b.x), y: mix(a.y, b.y), w: mix(a.w, b.w), h: mix(a.h, b.h), turn: mix(a.turn, b.turn) }
}

/// A smaller part of a view, around a point that stays where it is.
fn closer(view: View, punch: &Punch, since: f64) -> View {
    let [scale, x, y] = punch.at(since);
    let share = 1.0 / scale;
    let (dx, dy) = (-x * share * view.w, -y * share * view.h);
    let (sin, cos) = view.turn.to_radians().sin_cos();
    View { x: view.x + dx * cos - dy * sin, y: view.y + dx * sin + dy * cos, w: view.w * share, h: view.h * share, ..view }
}

/// The view of the new video in which its thing is where that of the old one was in the film, in the same size.
fn met(dir: &Path, job: &ClipJob, matched: &Matched, size: (usize, usize), fps: f64) -> Result<View> {
    let Matched { old, boxes, second, .. } = matched;
    let path = dir.join(&old.src);
    let media = video::probe(&path)?;
    // The old video in its own pixels.
    let own = ((media.w as f64 * media.sar).round() as usize, media.h);
    let area = (old.rect.w, old.rect.h);
    let seen = match &old.steer {
        Some(steer) => {
            let (views, _) = views(dir, &path, &media, steer, fps, own, f64::from(area.0) / f64::from(area.1))?;
            view_between(&views, old.second * fps - frame_at(steer.span.0, fps) as f64)
        }
        None => {
            let (x, y, w, h) = window(own, area, old.focus);
            View { x: x + w / 2.0, y: y + h / 2.0, w, h, turn: 0.0 }
        }
    };
    let seen = old.punch.map_or(seen, |(punch, since)| closer(seen, &punch, since));
    let thing =
        subject(&path, &media, old.second, boxes.0, own, Some(&seen)).context("no face was found in the last picture before the cut")?;
    let new_path = dir.join(&job.src);
    let new_media = video::probe(&new_path)?;
    let new =
        subject(&new_path, &new_media, *second, boxes.1, size, None).context("no face was found in the first picture after the cut")?;
    // Where the old one was in the film.
    let (sin, cos) = (-seen.turn).to_radians().sin_cos();
    let (dx, dy) = (thing.0 - seen.x, thing.1 - seen.y);
    let k = old.rect.w / seen.w;
    let (x, y) = (old.rect.x + old.rect.w / 2.0 + (dx * cos - dy * sin) * k, old.rect.y + old.rect.h / 2.0 + (dx * sin + dy * cos) * k);
    // Pixels of the film for one of the new video.
    let k = thing.2 * k / new.2.max(1.0);
    let rect = job.rect;
    let (w, h) = (rect.w / k, rect.h / k);
    let view = View { x: new.0 - (x - rect.x - rect.w / 2.0) / k, y: new.1 - (y - rect.y - rect.h / 2.0) / k, w, h, turn: 0.0 };
    Ok(steer::inside(view, (new.0, new.1), size))
}

/// The middle and the height of the thing in a box, or of the largest face that shows, in pixels.
fn subject(
    path: &Path,
    media: &Media,
    second: f64,
    area: Option<[f64; 4]>,
    size: (usize, usize),
    seen: Option<&View>,
) -> Option<(f32, f32, f32)> {
    let (w, h) = (size.0 as f64, size.1 as f64);
    let of = |[x, y, wide, high]: [f64; 4]| (((x + wide / 2.0) * w) as f32, ((y + high / 2.0) * h) as f32, (high * h) as f32);
    if let Some(area) = area {
        return Some(of(area));
    }
    let faces = vision::faces_at(path, media, second.max(0.0)).ok()?;
    let is_seen =
        |(x, y, _): &(f32, f32, f32)| seen.is_none_or(|view| (x - view.x).abs() < view.w / 2.0 && (y - view.y).abs() < view.h / 2.0);
    faces.into_iter().map(|[x, y, w, h, _]| of([x, y, w, h])).filter(is_seen).max_by(|a, b| a.2.total_cmp(&b.2))
}

fn frame_at(seconds: f64, fps: f64) -> usize {
    (seconds * fps).round().max(0.0) as usize
}

/// A clip that is shown, but not as its focus asks.
fn lost(job: &ClipJob, message: String) -> Finding {
    let place = &job.path;
    let fix = "see with `look` what is there at that second; mark the thing with a `box` at a moment where it is clear, or give this focus `from` and `to`";
    let scene = place.starts_with("script/scenes/").then(|| job.scene.clone());
    let finding = Finding::error("focus-lost", place, format!("{place}: {message}"), Some(fix.into()));
    Finding { severity: Severity::Warning, scene, element: Some(job.element.clone()), ..finding }
}

fn bare(job: &ClipJob) -> Finding {
    let who = if job.cutout.as_ref().is_some_and(|cutout| cutout.on == Subject::Person) { "nobody" } else { "nothing" };
    let message = format!("{who} was found in \"{}\" that stands out from its background, so the cutout is empty", job.src);
    Finding { code: "cutout-lost", fix: Some(EMPTY.into()), ..lost(job, message) }
}

/// What to do about a cutout without anything in it.
pub(super) const EMPTY: &str = "see with `look` what is there, and draw a `box` tightly around the thing at a moment where it is clear";

fn unmatched(job: &ClipJob, e: &anyhow::Error) -> Finding {
    let fix = "mark the thing in both recordings with the boxes `old` and `new`; `look` shows a frame with a scale";
    Finding { code: "match-lost", fix: Some(fix.into()), ..lost(job, format!("{e:#}, so this is a plain cut")) }
}

/// The part of a video that shows in each of its frames, from the start of the clip on, and what could not be followed.
fn views(
    dir: &Path,
    path: &Path,
    media: &Media,
    steer: &Steer,
    fps: f64,
    size: (usize, usize),
    aspect: f64,
) -> Result<(Arc<Vec<View>>, Vec<String>)> {
    type Known = HashMap<String, (Arc<Vec<View>>, Vec<String>)>;
    static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Mutex::default);
    let hash = content_hash(&dir.join(CLIPS), path).with_context(|| path.display().to_string())?;
    let key = format!("{hash} {fps} {size:?} {aspect} {}", serde_json::to_string(steer)?);
    if let Some(known) = KNOWN.lock().unwrap().get(&key) {
        return Ok(known.clone());
    }
    let first = frame_at(steer.span.0, fps);
    let count = frame_at(steer.span.1.min(end_of(media)), fps).saturating_sub(first).max(1);
    let stretch = vision::Stretch { dir, file: path, media, hash: &hash, fps, first, count };
    let last = frame_at(end_of(media), fps).saturating_sub(1);
    let mut whats = Vec::new();
    for shot in &steer.shots {
        whats.extend(match shot.on {
            On::Face(moment) => Some(vision::What::Face(moment.map(|(x, y, at)| (x, y, frame_at(at, fps).min(last))))),
            On::Thing(area, at) => Some(vision::What::Thing(area, frame_at(at, fps).min(last))),
            On::Area(_) | On::Point(..) => None,
        });
    }
    let needs_camera = steer.steady.is_some() || !whats.is_empty();
    let (camera, places) =
        if needs_camera { vision::look(&stretch, &whats)? } else { (vec![Some([1.0, 0.0, 0.0, 0.0]); count], Vec::new()) };

    let high = size.1 as f64;
    let step = |[a, b, x, y]: [f64; 4]| Move { a, b, x: x * high, y: y * high };
    let camera: Vec<Option<Move>> = camera.into_iter().enumerate().map(|(n, move_)| move_.map(step).filter(|_| n > 0)).collect();
    let mut places = places.into_iter();
    let (mut things, mut missed) = (Vec::new(), Vec::new());
    for shot in &steer.shots {
        if matches!(shot.on, On::Area(_) | On::Point(..)) {
            things.push(Vec::new());
            continue;
        }
        let poses: Vec<Pose> = places
            .next()
            .unwrap_or_default()
            .into_iter()
            .map(|place| Pose { x: place.x * high, y: place.y * high, h: place.h * high, turn: place.turn, is_seen: place.is_seen })
            .collect();
        // Only the time in which it is wanted counts.
        let second = |n: usize| steer.span.0 + n as f64 / fps;
        let is_wanted = |n: &usize| shot.from.is_none_or(|from| second(*n) >= from) && shot.to.is_none_or(|to| second(*n) < to);
        let gone: Vec<usize> = (0..poses.len()).filter(is_wanted).filter(|n| !poses[*n].is_seen).collect();
        let name = if matches!(shot.on, On::Face(_)) { "face" } else { "thing to focus on" };
        let all = (0..poses.len()).filter(is_wanted).count();
        if all > 0 && gone.len() == all {
            missed.push(format!("no {name} was found, so the middle shows"));
        } else if gone.len() as f64 / fps > 0.7 {
            let (from, to) = (second(gone[0]), second(gone[gone.len() - 1]));
            let sum = gone.len() as f64 / fps;
            missed.push(format!("the {name} is not seen for {sum:.1} s between {from:.1} s and {to:.1} s of the file"));
        }
        things.push(poses);
    }
    let made = (Arc::new(steer::views(steer, &Seen { camera, things }, size, aspect, fps)), missed);
    let mut known = KNOWN.lock().unwrap();
    if known.len() >= 200 {
        known.clear();
    }
    known.insert(key, made.clone());
    Ok(made)
}

/// The largest part of a picture with the shape of the box, as near to the focus as its edges allow.
fn window((w, h): (usize, usize), area: (f32, f32), focus: (f32, f32)) -> (f32, f32, f32, f32) {
    let (w, h) = (w as f32, h as f32);
    let share = (w / area.0).min(h / area.1);
    let (wide, high) = (area.0 * share, area.1 * share);
    let from = |focus: f32, all: f32, part: f32| (focus * all - part / 2.0).clamp(0.0, (all - part).max(0.0));
    (from(focus.0, w, wide), from(focus.1, h, high), wide, high)
}

/// What ffmpeg has said about the videos that a render has read itself. It is written down, because what comes from the cache the next
/// time is not read again.
pub(super) fn complaints(dir: &Path, compiled: &Compiled) -> Vec<Finding> {
    let mut found = Vec::new();
    for job in compiled.clips.iter().filter(|job| matches!(job.grade, Grade::Direct | Grade::Hdr)) {
        let path = dir.join(&job.src);
        let clips = dir.join(CLIPS);
        let Ok(hash) = content_hash(&clips, &path) else { continue };
        let log = clips.join("hashes").join(format!("{hash}.said"));
        if let Some(said) = video::said(&path).filter(|said| trouble(said).is_some()) {
            let _ = save(&log, &said);
        }
        let told = std::fs::read_to_string(&log).ok().and_then(|said| trouble(&said));
        found.extend(told.into_iter().flat_map(|trouble| findings(job, Ok((2, Some(trouble))))));
    }
    found
}

/// What the sound channels of a job's source, ffmpeg's complaints or the failure mean for the film.
fn findings(job: &ClipJob, made: Result<(u32, Option<String>)>) -> Vec<Finding> {
    let place = &job.path;
    let mut found = Vec::new();
    let mut note = |code, severity, message: String, fix: &str| {
        let finding = Finding::error(code, place, format!("{place}: {message}"), Some(fix.into()));
        let scene = place.starts_with("script/scenes/").then(|| job.scene.clone());
        found.push(Finding { severity, scene, element: Some(job.element.clone()), ..finding });
    };
    match made {
        Ok((channels, trouble)) => {
            if job.sound.is_some() && channels == 0 {
                let message = format!("`sound` is set, but \"{}\" has no sound", job.src);
                note("clip-without-sound", Severity::Error, message, "remove `sound`, or use a file with sound");
            }
            if let Some(trouble) = trouble {
                let message = format!("\"{}\" may be damaged, and some frames may look broken: {trouble}", job.src);
                let fix = "look at the clip in the film, and use an intact copy of the file if it looks broken";
                note("clip-damaged", Severity::Warning, message, fix);
            }
        }
        Err(e) => match e.downcast_ref::<Fault>() {
            Some(fault) => note(fault.code, Severity::Error, fault.message.clone(), &fault.fix),
            None => {
                note("unsupported", Severity::Error, format!("{e:#}"), "check that ffmpeg can read the file, or convert it to H.264 in MP4")
            }
        },
    }
    found
}

/// Does the work for every job, a few at a time.
pub(super) fn each<J: Sync, T: Send + Sync>(jobs: &[J], work: impl Fn(&J) -> Result<T> + Sync) -> Vec<Result<T>> {
    let next = AtomicUsize::new(0);
    let made: Vec<OnceLock<Result<T>>> = jobs.iter().map(|_| OnceLock::new()).collect();
    std::thread::scope(|scope| {
        for _ in 0..AT_ONCE.min(jobs.len()) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(job) = jobs.get(i) else { break };
                let _ = made[i].set(work(job));
            });
        }
    });
    made.into_iter().map(|made| made.into_inner().expect("every job ran")).collect()
}

/// A source that can be shown as the job asks.
struct Examined {
    path: PathBuf,
    media: Media,
    /// The scale of every frame, if the clip has any motion.
    scales: Option<Vec<f32>>,
    /// How many of the frames asked for there are.
    frames: usize,
}

fn examine(dir: &Path, job: &ClipJob, fps: f64) -> Result<Examined> {
    let path = dir.join(&job.src);
    let src = &job.src;
    if !path.is_file() {
        return Err(fault("missing-file", format!("there is no file \"{src}\""), &library::missing(src)));
    }
    let media = video::probe(&path).with_context(|| format!("\"{src}\" cannot be read"))?;
    let refused = |why: &str, fix: &str| Err(fault("unsupported", format!("\"{src}\" {why}"), fix));
    if media.w == 0 || media.h == 0 {
        return refused("has no picture", "use a video file");
    }
    if media.format == "image2" || media.format.ends_with("_pipe") || media.frames <= 1 {
        return refused("is a picture, and a clip cannot be one yet", "show it with an image element, or make a video of it");
    }
    if media.alpha && job.node.is_none() {
        return refused("has transparency, which this clip element cannot show", "use an element of the kind video for it");
    }
    if WITHOUT_INDEX.contains(&media.format.as_str()) {
        return refused(&format!("is in the format {}, where frames cannot be found exactly", media.format), "convert it to MP4");
    }
    if job.from.is_nan() || job.from < 0.0 {
        return Err(fault("out-of-range", format!("\"{src}\" cannot start at {} s", job.from), "set `in` to 0 or later"));
    }
    // The end of the clip is rounded up to a whole frame, so less than one may be missing.
    let left = job.paced.as_ref().map_or(end_of(&media) - job.from, |paced| paced.pace.played_at(end_of(&media)) - paced.played);
    let missing = job.frames as f64 / fps - left;
    if missing > 1.0 / fps - 1e-6 {
        if job.is_loose || job.is_held {
            let frames = (left * fps + 1e-6).max(0.0) as usize;
            return Ok(Examined { path, media, scales: None, frames });
        }
        return Err(too_short(job, missing));
    }
    let scales: Vec<f32> = (0..job.frames).map(|n| scale_at(&job.scale, n as f64 / fps)).collect();
    if let Some(scale) = scales.iter().find(|&&scale| scale.is_nan() || scale < 1.0 - 1e-4) {
        let message = format!("the scale of the clip goes down to {scale}, which would leave an empty border");
        return Err(fault("out-of-range", message, "keep the scale at 1 or above"));
    }
    let zoomed = scales.iter().any(|&scale| scale > 1.0 + 1e-4);
    Ok(Examined { path, media, scales: zoomed.then_some(scales), frames: job.frames })
}

fn one(dir: &Path, job: &ClipJob, fps: f64) -> Result<Made> {
    let Examined { path, media, scales, frames } = examine(dir, job, fps)?;
    if job.node.is_some() {
        let made = reel(dir, &path, &media, job, frames, fps)?;
        let Some(cutout) = job.cutout.as_ref().filter(|_| made.frames > 0) else { return Ok(made) };
        let [colour, matte, first] = cut_out(dir, &path, &media, job, cutout, &made, fps)?;
        let is_bare = nothing_left(&dir.join(&matte)).is_file();
        let src = if job.is_matte { matte } else { colour };
        let first = made.layer.first - first.parse::<usize>().unwrap_or_default();
        let light = Some(made.layer.clone()).filter(|layer| layer.matrix.is_hdr() && !job.is_matte);
        return Ok(Made { layer: VideoLayer { src, first, matrix: Matrix::Bt709, ..made.layer }, is_bare, light, ..made });
    }
    let layer = |src: String, first, matrix| VideoLayer { src, first, x: job.x, y: job.y, w: job.w, h: job.h, matrix, raw: None };
    if scales.is_none() && is_ready(&media, job, fps) {
        let layer = layer(job.src.clone(), (job.from * fps).round() as usize, media.matrix);
        return Ok(Made { layer, frames, channels: media.channels, trouble: None, is_bare: false, light: None });
    }
    if job.grade == Grade::Direct && scales.is_none() && !media.alpha {
        let raw = Some(Box::new(raw(dir, &path, &media, job, fps)?));
        let layer = VideoLayer { raw, ..layer(job.src.clone(), 0, Matrix::Bt709) };
        return Ok(Made { layer, frames, channels: media.channels, trouble: None, is_bare: false, light: None });
    }
    let (made, trouble) = convert(dir, &path, &media, job, fps, scales.as_ref())?;
    Ok(Made { layer: layer(made, 0, Matrix::Bt709), frames, channels: media.channels, trouble, is_bare: false, light: None })
}

/// A video for `Shape::Video`. It is converted in long pieces and in its own shape, so that cutting, moving and resizing it
/// costs nothing. The layer tells the file, its size and its first frame.
fn reel(dir: &Path, path: &Path, media: &Media, job: &ClipJob, frames: usize, fps: f64) -> Result<Made> {
    // The file may be over where it should go on: then its last frame stands in.
    let last = ClipJob { from: (end_of(media) - 1.0 / fps).max(0.0), paced: None, ..job.clone() };
    let (job, frames) = if job.is_held && frames == 0 { (&last, 1) } else { (job, frames) };
    let shown = (media.w as f64 * media.sar, media.h as f64);
    let share = (WIDEST / shown.0.max(shown.1)).min(1.0);
    let less = SMALL as f64 / (shown.0.min(shown.1) * share);
    // A cutout takes much longer than the video, so it is made only once, from the large copy.
    let is_small = job.cutout.is_none() && less <= 0.75;
    let (share, grade) = match job.grade {
        Grade::Small if is_small => (share * less, Grade::Small),
        // As it is, it is small enough.
        Grade::Small => (share, Grade::Full),
        grade => (share, grade),
    };
    let even = |side: f64| ((side * share / 2.0).round() as usize).max(1) * 2;
    let size = (even(shown.0), even(shown.1));
    let layer = |src: String, first, matrix| VideoLayer { src, first, x: 0, y: 0, w: size.0, h: size.1, matrix, raw: None };
    let whole = ClipJob { w: size.0, h: size.1, frames, focus: (0.5, 0.5), scale: Vec::new(), grade, ..job.clone() };
    let light = light_of(media, grade);
    let matrix = light.unwrap_or(Matrix::Bt709);
    if let Some(paced) = job.paced.as_ref().filter(|_| frames > 0) {
        let first = frame_at(paced.played, fps);
        let (made, trouble) = retimed(dir, path, media, &whole, paced, first + frames, fps)?;
        return Ok(Made { layer: layer(made, first, matrix), frames, channels: media.channels, trouble, is_bare: false, light: None });
    }
    if frames == 0 || !media.alpha && is_ready(media, &whole, fps) {
        let layer = layer(job.src.clone(), (job.from * fps).round() as usize, media.matrix);
        return Ok(Made { layer, frames, channels: media.channels, trouble: None, is_bare: false, light: None });
    }
    // A cutout is made from the frames of a copy.
    if matches!(grade, Grade::Direct | Grade::Hdr) && !media.alpha && job.cutout.is_none() {
        let whole = ClipJob { from: (job.from * fps).round() / fps, ..whole };
        let raw = Some(Box::new(raw(dir, path, media, &whole, fps)?));
        let layer = VideoLayer { raw, ..layer(job.src.clone(), 0, matrix) };
        return Ok(Made { layer, frames, channels: media.channels, trouble: None, is_bare: false, light: None });
    }
    // On a frame that counts from the start of the file, as those do in which `vision` looks for things.
    let in_pieces = |piece: f64, grade: Grade| {
        let begin = ((job.from / piece).floor() * piece * fps).round() / fps;
        let end = ((job.from + frames as f64 / fps) / piece - 1e-9).ceil() * piece;
        let first = ((job.from - begin) * fps).round() as usize;
        let there = ((end.min(end_of(media)) - begin) * fps + 1e-6) as usize;
        let whole = ClipJob { from: begin, frames: there.max(first + frames), grade, ..whole.clone() };
        convert(dir, path, media, &whole, fps, None).map(|(made, trouble)| (made, first, trouble))
    };
    let known = if grade == Grade::Small || light.is_some() { None } else { in_pieces(LONG_PIECE, Grade::FullIfMade).ok() };
    let (made, first, trouble) = known.map_or_else(|| in_pieces(PIECE, grade), Ok)?;
    Ok(Made { layer: layer(made, first, matrix), frames, channels: media.channels, trouble, is_bare: false, light: None })
}

/// The frames that a job shows, without their background: the file with the picture, that with what stays, and the frame of the
/// prepared video with which both begin.
fn cut_out(dir: &Path, path: &Path, media: &Media, job: &ClipJob, cutout: &Cutout, made: &Made, fps: f64) -> Result<[String; 3]> {
    let (layer, size) = (&made.layer, (made.layer.w, made.layer.h));
    let whole = dir.join(&layer.src);
    let there = video::probe(&whole)?.frames;
    // In steps, so that a clip can be trimmed without cutting it out again.
    let step = (5.0 * fps).round().max(1.0) as usize;
    let first = layer.first / step * step;
    let end = ((layer.first + made.frames).div_ceil(step) * step).min(there).max(layer.first + 1);
    let clips = dir.join(CLIPS);
    // A length of the film in pixels of the video, which covers its box.
    let grow = cutout.grow * (size.0 as f64 / f64::from(job.rect.w.max(1.0))).min(size.1 as f64 / f64::from(job.rect.h.max(1.0)));
    // The second of the source that a frame of the prepared video shows.
    let second = |n: usize| match &job.paced {
        Some(paced) => paced.pace.file_at(n as f64 / fps),
        None => job.from + (n as f64 - layer.first as f64) / fps,
    };
    let source = content_hash(&clips, path).with_context(|| format!("\"{}\" cannot be read", job.src))?;
    let prepared = if layer.src == job.src { source.clone() } else { layer.src.clone() };
    // The copy of an HDR clip has no look yet.
    let look = job.look.filter(|_| layer.matrix.is_hdr()).map(engine_look);
    let what = format!("cut 6 {prepared} {first} {end} {grow:.2} {}", serde_json::to_string(cutout)?);
    let what = what + &look.map_or(String::new(), |look| format!(" {look:?}"));
    let hash = blake3::hash(what.as_bytes()).to_hex()[..32].to_string();
    let files = ["cut", "matte"].map(|kind| clips.join(format!("{hash}-{kind}.mp4")));
    let names = ["cut", "matte"].map(|kind| format!("{CLIPS}/{hash}-{kind}.mp4"));
    let turn = maker(&files[0]);
    let _turn = turn.lock().unwrap_or_else(|broken| broken.into_inner());
    if !files.iter().all(|file| video::probe(file).is_ok_and(|made| made.frames == end - first)) {
        let part = vision::cut::Part { file: &whole, size, matrix: layer.matrix, look, fps, first, count: end - first, grow };
        let last = frame_at(end_of(media), fps).saturating_sub(1);
        let (from, to) = (frame_at(second(first), fps), frame_at(second(end), fps).min(last));
        let count = (to + 1 - from.min(to)).max(1);
        let stretch = vision::Stretch { dir, file: path, media, hash: &source, fps, first: from, count };
        let what = match cutout.on {
            Subject::Person => Some(vision::What::Face(None)),
            Subject::Thing(area, at) => Some(vision::What::Thing(area, frame_at(at, fps).min(last))),
            Subject::New(..) => None,
        };
        let (_, mut places) = what.map_or_else(|| Ok(Default::default()), |what| vision::look(&stretch, &[what]))?;
        let places = places.pop().unwrap_or_default();
        // Without a face the whole picture is searched for people, which is less sure.
        let has_places = matches!(cutout.on, Subject::Thing(..)) || places.iter().any(|place| place.is_seen);
        let (high, wide) = (media.h as f64, media.w as f64 * media.sar);
        let area = |n: usize| {
            let place = places.get(frame_at(second(first + n), fps).saturating_sub(from)).or(places.last())?;
            let (x, y, h) = (place.x * high, place.y * high, place.h * high);
            let [left, top, w, h] = match cutout.on {
                // As wide for its height as the one that was drawn.
                Subject::Thing([_, _, w, own], _) => {
                    let w = h * (w * wide) / (own * high);
                    [x - w / 2.0, y - h / 2.0, w, h]
                }
                // From the hair to the hips, as far as the picture goes. The network takes the lower corners of the box for a part
                // of the person: they are the shoulders if these are seen, and beside a face alone they would be the background.
                _ => {
                    let (top, low) = ((y - 1.3 * h).max(0.0), (y + 4.0 * h).min(high));
                    let wide = (1.2 + 2.2 * (((low - y) / h - 1.0) / 1.5).clamp(0.0, 1.0)) * h;
                    [x - wide / 2.0, top, wide, low - top]
                }
            };
            // Somebody who turns away for a moment is still there.
            let is_there = place.is_seen || matches!(cutout.on, Subject::Person);
            is_there.then_some([left / wide, top / high, w / wide, h / high])
        };
        let parts = files.each_ref().map(|file| part_of(file, ".mp4"));
        let ways = match cutout.on {
            Subject::New(since, _) => vision::room(&stretch, frame_at(since, fps).min(last), None)?,
            _ => Vec::new(),
        };
        let way = |n: usize| ways.get(frame_at(second(first + n), fps).saturating_sub(from)).or(ways.last()).copied().flatten();
        let keep = match cutout.on {
            Subject::New(since, area) => {
                vision::cut::Keep::New(vision::cut::old(&stretch, frame_at(since, fps).min(last), &part)?, area, &way)
            }
            _ if has_places => vision::cut::Keep::Thing(&area),
            _ => vision::cut::Keep::People,
        };
        let made = vision::cut::video(&part, &keep, [&parts[0], &parts[1]]).with_context(|| format!("cutting out of \"{}\"", job.src));
        let kept = made.and_then(|has_any| {
            if !has_any {
                save(&nothing_left(&files[1]), "")?;
            }
            Ok(parts.iter().zip(&files).try_for_each(|(part, file)| system::settle(part, file))?)
        });
        kept.inspect_err(|_| parts.iter().for_each(|part| drop(std::fs::remove_file(part))))?;
    }
    files.iter().for_each(|file| system::touch(file));
    let [colour, matte] = names;
    Ok([colour, matte, first.to_string()])
}

/// The file that says of one with a cutout that nothing was left.
pub(super) fn nothing_left(file: &Path) -> PathBuf {
    file.with_extension("none")
}

/// The path of a picture without its background, made now unless it is there.
pub(super) fn cut_picture(dir: &Path, src: &str, cutout: &Cutout) -> Result<String> {
    let hash = content_hash(&dir.join(CLIPS), &dir.join(src)).with_context(|| format!("\"{src}\" cannot be read"))?;
    let what = format!("cut 3 {hash} {}", serde_json::to_string(cutout)?);
    let name = format!("{CLIPS}/{}.png", &blake3::hash(what.as_bytes()).to_hex()[..32]);
    let file = dir.join(&name);
    if file.is_file() {
        system::touch(&file);
        return Ok(name);
    }
    let image = crate::draw::load_image(dir, src)?;
    let (w, h) = (image.width() as usize, image.height() as usize);
    let info = |kind| ImageInfo::new((w as i32, h as i32), ColorType::BGRA8888, kind, None);
    let mut pixels = vec![0u8; w * h * 4];
    let is_read = image.read_pixels(&info(AlphaType::Unpremul), &mut pixels, w * 4, (0, 0), skia_safe::image::CachingHint::Disallow);
    ensure!(is_read, "\"{src}\" cannot be read");
    let bgr: Vec<u8> = pixels.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    let picture = vision::matte::Picture { w, h, bgr: &bgr };
    let area = match cutout.on {
        Subject::New(..) => anyhow::bail!("a picture has no moment before, so nothing in it is new; draw a `box` around the thing"),
        Subject::Person => None,
        Subject::Thing([x, y, wide, high], _) => Some([x * w as f64, y * h as f64, wide * w as f64, high * h as f64].map(|v| v as f32)),
    };
    let mut matte = vision::cut::matte(&picture, area);
    vision::cut::grown(&mut matte, w, h, cutout.grow);
    std::fs::create_dir_all(dir.join(CLIPS))?;
    if vision::cut::is_bare(&matte) {
        save(&nothing_left(&file), "")?;
    }
    let clean = vision::matte::cleaned(&picture, &matte);
    for ((p, own), stays) in pixels.chunks_exact_mut(4).zip(clean.chunks_exact(3)).zip(&matte) {
        p[..3].copy_from_slice(own);
        p[3] = (u16::from(p[3]) * u16::from(*stays) / 255) as u8;
    }
    let cut = images::raster_from_data(&info(AlphaType::Unpremul), Data::new_copy(&pixels), w * 4).context("the picture cannot be made")?;
    let png = cut.encode(None, skia_safe::EncodedImageFormat::PNG, None).context("the picture cannot be written")?;
    let part = part_of(&file, ".png");
    std::fs::write(&part, png.as_bytes()).and_then(|()| system::settle(&part, &file)).with_context(|| file.display().to_string())?;
    Ok(name)
}

/// A video at other speeds, in the film's rate and from the frames of the source, so that one of 120 a second is slow without
/// repeating any. All of a clip is prepared together, and every part of it that shows reads the same file.
fn retimed(
    dir: &Path,
    path: &Path,
    media: &Media,
    whole: &ClipJob,
    paced: &Paced,
    least: usize,
    fps: f64,
) -> Result<(String, Option<String>)> {
    let Paced { speed, pace, .. } = paced;
    let (w, h) = (whole.w, whole.h);
    let there = ((pace.played_at(end_of(media)) * fps + 1e-6).max(0.0) as usize).max(1);
    // In steps, so that a clip can be made a little longer without preparing it again.
    let step = (PIECE * fps).round().max(1.0) as usize;
    let count = (frame_at(paced.whole, fps).max(least)).div_ceil(step).saturating_mul(step).min(there).max(least);
    let rate = own_rate(media, fps);
    let is_flowing = speed.frames == Frames::Flow && rate * speed.slowest() < fps * 0.99;
    let (mut filters, encoding, kind) = match media.alpha {
        true => (clear(media, (w, h), rate), &CLEAR[..], ".mkv"),
        false => (copied(media, (w, h), whole.grade, rate)?, &ENCODING[..], ".mp4"),
    };
    let light_of = light_of(media, whole.grade);
    if let Some(look) = whole.look.as_ref().filter(|_| light_of.is_none()) {
        filters += &format!(",{}", coloured(look));
    }
    if is_flowing && media.alpha {
        return Err(fault("unsupported", "a see-through video cannot get new frames".into(), "use `\"frames\": \"blend\"`"));
    }
    let clips = dir.join(CLIPS);
    let hash = content_hash(&clips, path).with_context(|| format!("\"{}\" cannot be read", whole.src))?;
    let start = pace.file_at(0.0);
    let (light, small) = lighter(whole, media);
    let what = format!("paced 4 {RECIPE} {hash} {start} {count} {w}x{h} {fps} {rate} {} {filters}{small}", serde_json::to_string(speed)?);
    let name = format!("{}{kind}", &blake3::hash(what.as_bytes()).to_hex()[..32]);
    let (file, log) = (clips.join(&name), clips.join(&name).with_extension("log"));
    let turn = maker(&file);
    let _turn = turn.lock().unwrap_or_else(|broken| broken.into_inner());
    if video::probe(&file).is_ok_and(|made| (made.w, made.h, made.frames) == (w, h, count)) {
        system::touch(&file);
        system::touch(&log);
        return Ok((format!("{CLIPS}/{name}"), trouble(&std::fs::read_to_string(&log).unwrap_or_default())));
    }
    ensure!(whole.grade != Grade::FullIfMade, "\"{}\" is not prepared yet", whole.src);
    std::fs::create_dir_all(&clips).with_context(|| clips.display().to_string())?;
    // On a frame of the source.
    let first = (start * rate + 1e-3).floor().max(0.0) / rate;
    let mut input = video::ffmpeg();
    input.args(reading(media));
    input.args(["-noaccurate_seek", "-ss", &format!("{first:.6}"), "-i"]).arg(video::literal(path));
    let raw = if media.alpha { "yuva420p" } else { "yuv420p" };
    input.args(["-map", "0:V:0", "-vf", &filters, "-pix_fmt", raw, "-f", "rawvideo", "-"]);
    let mut encode = video::ffmpeg();
    encode.args(["-f", "rawvideo", "-pix_fmt", raw, "-s", &format!("{w}x{h}"), "-r", &fps.to_string()]);
    let tags = video::tags(light_of.unwrap_or_default());
    encode.args(tags).args(["-i", "-"]).args(encoding).args(light).args(light_of.map(video::tags).into_iter().flatten());
    let part = part_of(&file, kind);
    encode.arg(video::literal(&part));
    let size = w * h * if media.alpha { 5 } else { 3 } / 2;
    let places: Vec<f64> = (0..=count).map(|n| ((pace.file_at(n as f64 / fps) - first) * rate).max(0.0)).collect();
    let made = match is_flowing {
        true => flowing(input, encode, (w, h), &places),
        false => picked(input, encode, size, &places, speed.frames),
    };
    let made = made.with_context(|| format!("preparing \"{}\"", whole.src));
    let kept = made.and_then(|said| {
        match said.is_empty() {
            true => drop(std::fs::remove_file(&log)),
            false => save(&log, &said)?,
        }
        system::settle(&part, &file).with_context(|| format!("saving {}", file.display()))
    });
    kept.inspect_err(|_| drop(std::fs::remove_file(&part)))?;
    Ok((format!("{CLIPS}/{name}"), trouble(&std::fs::read_to_string(&log).unwrap_or_default())))
}

/// Writes a frame for every place in the source, which counts its frames: the one that shows there, or the mean of those between this
/// place and the next one. The last frame of the source stands in for all after it.
fn picked(mut input: Command, mut encode: Command, size: usize, places: &[f64], frames: Frames) -> Result<String> {
    let is_mean = frames != Frames::Sharp;
    input.stdin(Stdio::null()).stdout(Stdio::piped());
    let mut decoder = Piped::start(input)?;
    encode.stdin(Stdio::piped());
    let mut encoder = Piped::start(encode)?;
    let mut source = decoder.child.stdout.take().context("no pipe from ffmpeg")?;
    let mut sink = encoder.child.stdin.take().context("no pipe to ffmpeg")?;
    system::widen(&source);
    system::widen(&sink);
    // The two frames read last, and the number of the later one.
    let (mut before, mut now, mut at) = (vec![0u8; size], vec![0u8; size], 0);
    if source.read_exact(&mut now).is_err() {
        drop((source, sink));
        decoder.finish()?;
        return Err(anyhow::anyhow!("the file has no picture there"));
    }
    before.copy_from_slice(&now);
    let mut is_over = false;
    let (mut sums, mut out) = (vec![0u32; if is_mean { size } else { 0 }], vec![0u8; size]);
    let mut sent = Ok(());
    for two in places.windows(2) {
        // Goes on to a frame, unless there is none; `before` is then the one next to it.
        let mut read = |to: usize, before: &mut Vec<u8>, now: &mut Vec<u8>| {
            while at < to && !is_over {
                std::mem::swap(before, now);
                if source.read_exact(now).is_err() {
                    now.copy_from_slice(before);
                    is_over = true;
                }
                at += 1;
            }
        };
        let (from, to) = (two[0] + 1e-3, two[1] + 1e-3);
        let frame = from as usize;
        let shown: &[u8] = if !is_mean {
            read(frame, &mut before, &mut now);
            &now
        } else if to - from > 1.01 {
            // It plays fast: all that passes.
            sums.fill(0);
            // One that only begins where the next picture does belongs to that.
            let last = ((two[1] - 1e-3).ceil() as usize).saturating_sub(1).max(frame);
            for n in frame..=last {
                read(n, &mut before, &mut now);
                sums.iter_mut().zip(&now).for_each(|(sum, v)| *sum += u32::from(*v));
            }
            let count = (last - frame + 1) as u32;
            out.iter_mut().zip(&sums).for_each(|(o, sum)| *o = ((sum + count / 2) / count) as u8);
            &out
        } else {
            read(frame + 1, &mut before, &mut now);
            // The next frame may have been read already for the picture before this one.
            let share = ((from - (at.max(1) - 1) as f64).clamp(0.0, 1.0) * 256.0).round() as u32;
            out.iter_mut().zip(before.iter().zip(&now)).for_each(|(o, (a, b))| {
                *o = ((u32::from(*a) * (256 - share) + u32::from(*b) * share + 128) >> 8) as u8;
            });
            &out
        };
        sent = sink.write_all(shown);
        if sent.is_err() {
            break;
        }
    }
    drop((source, sink));
    if sent.is_err() {
        return encoder.finish().and(sent.map(|()| String::new()).context("ffmpeg stopped reading"));
    }
    // One that was left before its end complains about that, and is judged by what it gave.
    let _ = decoder.child.kill();
    let messages = if is_over { decoder.finish().unwrap_or_default() } else { String::new() };
    Ok([messages, encoder.finish()?].join("\n").trim().into())
}

/// Most frames of the source that are in memory together while new ones are made between them.
const TOGETHER: usize = 24;

/// As `picked`, but where it plays slowly every place gets a frame of its own, made by the movement between its two neighbours.
fn flowing(mut input: Command, mut encode: Command, size: (usize, usize), places: &[f64]) -> Result<String> {
    input.stdin(Stdio::null()).stdout(Stdio::piped());
    let mut decoder = Piped::start(input)?;
    encode.stdin(Stdio::piped());
    let mut encoder = Piped::start(encode)?;
    let mut source = decoder.child.stdout.take().context("no pipe from ffmpeg")?;
    let mut sink = encoder.child.stdin.take().context("no pipe to ffmpeg")?;
    system::widen(&source);
    system::widen(&sink);
    let bytes = size.0 * size.1 * 3 / 2;
    // From which frame on, up to which, and how far from the first to the next one, or `None` for the mean of all of them.
    let part = |two: &[f64]| {
        let (frame, last) = ((two[0] + 1e-3) as usize, ((two[1] - 1e-3).ceil() as usize).saturating_sub(1));
        let share = (two[0] - frame as f64).clamp(0.0, 1.0) as f32;
        if two[1] - two[0] > 1.01 {
            (frame, last.max(frame), None)
        } else if share < 2e-3 {
            (frame, frame, Some(0.0))
        } else {
            (frame, frame + 1, Some(share))
        }
    };
    let parts: Vec<_> = places.windows(2).map(part).collect();
    let most = 2 * std::thread::available_parallelism().map_or(4, |n| n.get());
    let (mut known, mut read, mut is_over): (HashMap<usize, Vec<u8>>, usize, bool) = (HashMap::new(), 0, false);
    let mut ways: HashMap<usize, vision::flow::Way> = HashMap::new();
    let mut rest = &parts[..];
    let mut sent = Ok(());
    while let Some((from, ..)) = rest.first().copied() {
        let count = rest.iter().take(most).take_while(|(_, last, _)| *last < from + TOGETHER).count().max(1);
        let (some, others) = rest.split_at(count);
        rest = others;
        let end = some.iter().map(|(_, last, _)| last + 1).max().unwrap_or(from + 1);
        known.retain(|n, _| *n >= from || *n + 1 == read);
        ways.retain(|n, _| *n >= from);
        while read < end && !is_over {
            let mut frame = vec![0; bytes];
            is_over = source.read_exact(&mut frame).is_err();
            if !is_over {
                known.insert(read, frame);
                read += 1;
            }
        }
        if read == 0 {
            drop((source, sink));
            decoder.finish()?;
            return Err(anyhow::anyhow!("the file has no picture there"));
        }
        // The last frame of the source stands in for all after it.
        let frame = |n: usize| &known[&n.min(read - 1)];
        let mut missing: Vec<usize> =
            some.iter().filter(|(_, last, share)| share.is_some_and(|share| share > 0.0) && *last < read).map(|part| part.0).collect();
        missing.dedup();
        missing.retain(|n| !ways.contains_key(n));
        let found = vision::at_once(&missing, |n| vision::flow::way(frame(*n), frame(n + 1), size));
        ways.extend(missing.into_iter().zip(found));
        let made = vision::at_once(some, |(from, last, share)| match share {
            None => mean((*from..=*last).map(frame), bytes),
            Some(share) => match ways.get(from).filter(|_| *share > 0.0) {
                Some(way) => {
                    let mut out = vec![0; bytes];
                    vision::flow::between(way, frame(*from), frame(from + 1), size, *share, &mut out);
                    out
                }
                None => frame(*from).clone(),
            },
        });
        sent = made.iter().try_for_each(|frame| sink.write_all(frame));
        if sent.is_err() {
            break;
        }
    }
    drop((source, sink));
    if sent.is_err() {
        return encoder.finish().and(sent.map(|()| String::new()).context("ffmpeg stopped reading"));
    }
    let _ = decoder.child.kill();
    let messages = if is_over { decoder.finish().unwrap_or_default() } else { String::new() };
    Ok([messages, encoder.finish()?].join("\n").trim().into())
}

fn mean<'a>(frames: impl Iterator<Item = &'a Vec<u8>>, bytes: usize) -> Vec<u8> {
    let (mut sums, mut count) = (vec![0u32; bytes], 0);
    for frame in frames {
        sums.iter_mut().zip(frame).for_each(|(sum, v)| *sum += u32::from(*v));
        count += 1;
    }
    sums.iter().map(|sum| ((sum + count / 2) / count.max(1)) as u8).collect()
}

fn has_filter(name: &str) -> bool {
    static LISTED: OnceLock<String> = OnceLock::new();
    let listed = LISTED.get_or_init(|| {
        let listed = system::command("ffmpeg").args(["-hide_banner", "-filters"]).output().map(|out| out.stdout).unwrap_or_default();
        String::from_utf8_lossy(&listed).into_owned()
    });
    listed.lines().any(|line| line.split_whitespace().nth(1) == Some(name))
}

fn end_of(media: &Media) -> f64 {
    let length = match media.constant_fps {
        true => media.frames as f64 / media.fps,
        false if media.video_seconds > 0.0 => media.video_seconds,
        false => media.seconds - media.video_start,
    };
    media.video_start + length
}

fn is_hdr(media: &Media) -> bool {
    matches!(media.transfer.as_str(), "smpte2084" | "arib-std-b67")
}

/// Whether the engine can read the job's frames straight from the source.
fn is_ready(media: &Media, job: &ClipJob, fps: f64) -> bool {
    let first = job.from * fps;
    job.look.is_none()
        && (media.w, media.h) == (job.w, job.h)
        && media.constant_fps
        && (media.fps - fps).abs() <= fps * 1e-4
        && media.pix_fmt == "yuv420p"
        && !media.full_range
        && media.rotation == 0
        && media.sar == 1.0
        && matches!(media.color_space.as_str(), "" | "bt709" | "smpte170m" | "bt470bg")
        && media.primaries != "bt2020"
        && !is_hdr(media)
        && media.video_start.abs() * fps < 0.5
        && (first - first.round()).abs() <= 1e-6
        && first.round() as usize + job.frames <= media.frames
}

/// The scale at `t`, read as `model::Node::at` reads it.
fn scale_at(tweens: &[Tween], t: f64) -> f32 {
    tweens.iter().filter(|tween| t >= tween.at).fold(1.0, |_, tween| tween.value(t))
}

/// Whoever wants to make this file locks this first, and then looks whether another one has made it meanwhile.
pub(super) fn maker(file: &Path) -> Arc<Mutex<()>> {
    static MAKING: LazyLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = LazyLock::new(Mutex::default);
    MAKING.lock().unwrap().entry(file.to_path_buf()).or_default().clone()
}

/// What makes the encoding of a small copy another one, and what tells its name from that of a large one.
fn lighter(job: &ClipJob, media: &Media) -> (&'static [&'static str], &'static str) {
    match job.grade {
        // `CLEAR` is another encoder.
        Grade::Small if media.alpha => (&[], " small"),
        Grade::Small => (&LIGHT, " small"),
        _ => (&[], ""),
    }
}

/// A part file of its own for every writer, so several processes can make the same result.
pub(crate) fn part_of(file: &Path, extension: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    file.with_extension(format!("{}.{}.part{extension}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)))
}

/// Writes a text so that another process never reads half of it.
pub(super) fn save(file: &Path, text: &str) -> Result<()> {
    let part = part_of(file, "");
    std::fs::write(&part, text).and_then(|()| system::rename(&part, file)).with_context(|| file.display().to_string())
}

/// The hash of the file's content, read again only when its size or time of change differ.
pub(crate) fn content_hash(clips: &Path, path: &Path) -> Result<String> {
    let metadata = std::fs::metadata(path)?;
    let (seconds, rest) = system::changed(&metadata)?;
    let stamp = format!("{} {seconds} {rest}\n", metadata.len());
    let folder = clips.join("hashes");
    let memo = folder.join(blake3::hash(path.as_os_str().as_encoded_bytes()).to_hex().as_str());
    let known = std::fs::read_to_string(&memo).ok();
    if let Some(hash) = known.as_deref().and_then(|text| text.strip_prefix(&stamp)) {
        return Ok(hash.into());
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(std::fs::File::open(path)?)?;
    let hash = hasher.finalize().to_hex().to_string();
    std::fs::create_dir_all(&folder).with_context(|| folder.display().to_string())?;
    // Without it the file is read again next time.
    let _ = save(&memo, &format!("{stamp}{hash}"));
    Ok(hash)
}

/// What makes the frames of a job from the file itself, the same as `convert` writes.
fn raw(dir: &Path, path: &Path, media: &Media, job: &ClipJob, fps: f64) -> Result<Raw> {
    let hash = content_hash(&dir.join(CLIPS), path).with_context(|| format!("\"{}\" cannot be read", job.src))?;
    let light = light_of(media, job.grade);
    let mut filters = match light {
        Some(_) => bright(media, (job.w, job.h), fps)?,
        None => filters(media, (job.w, job.h), 1, job.focus, fps)?,
    };
    if let Some(look) = job.look.as_ref().filter(|_| light.is_none()) {
        filters += &format!(",{}", coloured(look));
    }
    // The frames count from where the clip begins, on a frame of the film.
    Ok(Raw { hash, from: job.from, input: reading(media).iter().map(ToString::to_string).collect(), filters })
}

/// The path of the prepared file, made now unless it is there, and what ffmpeg complained about.
fn convert(dir: &Path, path: &Path, media: &Media, job: &ClipJob, fps: f64, scales: Option<&Vec<f32>>) -> Result<(String, Option<String>)> {
    let clips = dir.join(CLIPS);
    let close = scales.is_some_and(|scales| scales.iter().any(|&scale| scale >= CLOSE));
    // A whole number, so that a zoom at rest puts every pixel where the clip without a zoom has it.
    let times = if close && cover(media, (job.w, job.h)) < 1.0 { 2 } else { 1 };
    let light_of = light_of(media, job.grade);
    let mut filters = match light_of {
        Some(_) => copied(media, (job.w, job.h), job.grade, fps)?,
        None => filters(media, (job.w, job.h), times, job.focus, fps)?,
    };
    let (encoding, kind) = if media.alpha { (&CLEAR[..], ".mkv") } else { (&ENCODING[..], ".mp4") };
    if media.alpha {
        filters = clear(media, (job.w, job.h), fps);
    }
    if let Some(look) = job.look.as_ref().filter(|_| light_of.is_none()) {
        filters += &format!(",{}", coloured(look));
    }
    let hash = content_hash(&clips, path).with_context(|| format!("\"{}\" cannot be read", job.src))?;
    let (light, small) = lighter(job, media);
    let what = format!("{RECIPE} {hash} {} {} {}x{} {scales:?} {filters}{small}", job.from, job.frames, job.w, job.h);
    let name = format!("{}{kind}", &blake3::hash(what.as_bytes()).to_hex()[..32]);
    let file = clips.join(&name);
    let frames_in = |file: &Path| {
        let made = video::probe(file).ok().filter(|made| (made.w, made.h) == (job.w, job.h) && made.constant_fps);
        made.map_or(0, |made| made.frames)
    };
    let log = file.with_extension("log");
    let turn = maker(&file);
    let _turn = turn.lock().unwrap_or_else(|broken| broken.into_inner());
    if frames_in(&file) != job.frames {
        ensure!(job.grade != Grade::FullIfMade, "\"{}\" is not prepared yet", job.src);
        std::fs::create_dir_all(&clips).with_context(|| clips.display().to_string())?;
        let part = part_of(&file, kind);
        let mut input = video::ffmpeg();
        input.args(reading(media));
        input.args(["-noaccurate_seek", "-ss", &format!("{:.6}", job.from), "-i"]).arg(video::literal(path));
        input.args(["-map", "0:V:0", "-frames:v", &job.frames.to_string(), "-vf"]);
        let made = match scales {
            None => {
                let tags = light_of.map(video::tags).into_iter().flatten();
                input.arg(filters).args(encoding).args(light).args(tags).arg(video::literal(&part));
                run(input)
            }
            Some(scales) => {
                input.arg(format!("{filters},{}", video::to_rgb(Matrix::Bt709, "yuv420p", "bgra"))).args(["-f", "rawvideo", "-"]);
                zoom(input, &part, times, (job.w, job.h), fps, scales)
            }
        };
        let kept = made.with_context(|| format!("preparing \"{}\"", job.src)).and_then(|said| {
            let frames = frames_in(&part);
            // The file can hold less than it says.
            if frames < job.frames {
                return Err(too_short(job, (job.frames - frames) as f64 / fps));
            }
            // Before the clip, so whoever finds the clip finds its log too.
            match said.is_empty() {
                true => drop(std::fs::remove_file(&log)),
                false => save(&log, &said)?,
            }
            system::settle(&part, &file).with_context(|| format!("saving {}", file.display()))
        });
        kept.inspect_err(|_| drop(std::fs::remove_file(&part)))?;
    } else {
        system::touch(&file);
        system::touch(&log);
    }
    Ok((format!("{CLIPS}/{name}"), trouble(&std::fs::read_to_string(&log).unwrap_or_default())))
}

/// ffmpeg's messages about a clip that it could still convert, without the harmless ones.
fn trouble(said: &str) -> Option<String> {
    let mut lines = said.lines().filter(|line| !HARMLESS.iter().any(|harmless| line.contains(harmless)));
    let first = lines.next()?;
    Some(format!("ffmpeg gave {} messages, the first is \"{}\"", lines.count() + 1, first.trim()))
}

/// How much the source is enlarged to cover the box.
fn cover(media: &Media, (w, h): (usize, usize)) -> f64 {
    (w as f64 / (media.w as f64 * media.sar)).max(h as f64 / media.h as f64)
}

/// Changes the colours in limited-range YUV. The contrast is a curve through black, middle grey and white, so that nothing is cut
/// off, and warmth moves the colours from blue to red.
fn coloured(look: &Look) -> String {
    let Look { contrast, saturation, brightness, warmth } = look;
    let light = format!(
        "st(0,clip((val-16)/219,0,1));st(1,ld(0)*ld(0)*(3-2*ld(0)));16+219*clip(ld(0)+{contrast}*(ld(1)-ld(0))+{}*ld(0)*(1-ld(0)),0,1)",
        brightness * 2.0
    );
    let colour = |shift: f64| format!("clip(128+(val-128)*{saturation}+{shift},16,240)");
    format!("lutyuv=y='{light}':u='{}':v='{}'", colour(-20.0 * warmth), colour(20.0 * warmth))
}

/// The film's rate, each frame holding what a player would show then; the last may be repeated once.
/// The 1000 us are for files that round their times to milliseconds, such as MKV and WebM.
pub(crate) fn rate(fps: f64) -> String {
    format!("settb=AVTB,setpts=PTS-1000,fps=fps={fps}:start_time=0:round=up,tpad=stop=1:stop_mode=clone")
}

/// What ffmpeg has to be told before it opens the file.
pub(crate) fn reading(media: &Media) -> Vec<&'static str> {
    let mut told = Vec::new();
    // Its own decoders for these leave the transparency out.
    let known = [("vp9", "libvpx-vp9"), ("vp8", "libvpx")].into_iter();
    told.extend(known.filter(|(codec, _)| media.alpha && media.codec == *codec).flat_map(|(_, decoder)| ["-c:v", decoder]));
    if turn(media).is_some() {
        told.extend(["-display_rotation", "0"]);
    }
    told
}

/// The filter that turns the picture as its file asks, where ffmpeg would misplace the colours if it did that by itself. It cannot
/// turn a picture with fewer colours beside each other than below, so it converts it first, and new versions go by the place that the
/// file names for them. Those that do not are left alone; they also know no `-display_rotation`.
fn turn(media: &Media) -> Option<&'static str> {
    static GOES_BY_FILE: LazyLock<bool> = LazyLock::new(|| {
        let told =
            system::command("ffmpeg").args(["-hide_banner", "-h", "filter=scale"]).output().map(|out| out.stdout).unwrap_or_default();
        String::from_utf8_lossy(&told).contains("in_chroma_loc")
    });
    let (across, down) = video::shared(&media.pix_fmt);
    let turn = match (media.rotation.rem_euclid(360), media.mirrored) {
        (90, false) => "transpose=cclock",
        (270, false) => "transpose=clock",
        (90, true) => "transpose=clock_flip",
        (270, true) => "transpose=cclock_flip",
        _ => return None,
    };
    (across != down && media.pix_fmt.starts_with("yuv") && *GOES_BY_FILE).then_some(turn)
}

/// Filters to begin with, each with its comma, and where the next `scale` finds the colours. A source of which `scale` would misplace
/// them, wherever it is told that they lie, first gets a colour for every pixel.
pub(crate) fn colours_of(media: &Media) -> (String, String) {
    let (across, down) = video::shared(&media.pix_fmt);
    let turn = turn(media);
    let is_turned = media.rotation.rem_euclid(180) == 90;
    // As they come out of the decoder, or turned by ffmpeg.
    let (w, h) = if turn.is_some() { (media.h, media.w) } else { (media.w, media.h) };
    // One that ffmpeg converts to turn it has all colours by then.
    let is_whole = is_turned && turn.is_none() && across != down;
    let (over, under) = (w % across, h % down);
    if is_whole || !media.pix_fmt.starts_with("yuv") || turn.is_none() && (over, under) == (0, 0) {
        return (String::new(), if is_whole { String::new() } else { video::middle("in", &media.pix_fmt) });
    }
    let mut chain = String::new();
    if (over, under) != (0, 0) {
        // The last colour is for fewer pixels than the others, but `scale` spreads them all alike, so that they come to lie up to a
        // pixel beside the light. `pad` gives it its pixels, and takes those that are there: they get what is beside them.
        let missing = |side: usize, n: usize| side.next_multiple_of(n);
        let share = |over: usize, n: usize| if over > 0 { n } else { 0 };
        chain += &format!("pad={}:{}:0:0,", missing(w, across), missing(h, down));
        chain += &format!("fillborders=right={}:bottom={}:mode=smear,", share(over, across), share(under, down));
    }
    let all = ["420", "422", "440", "411", "410"].iter().fold(media.pix_fmt.clone(), |name, few| name.replacen(few, "444", 1));
    chain += &format!("scale=flags=bicubic{},format={all},", video::middle("in", &media.pix_fmt));
    if (over, under) != (0, 0) {
        chain += &format!("crop={w}:{h}:0:0,");
    }
    chain.extend(turn.map(|turn| format!("{turn},")));
    (chain, String::new())
}

/// The filters for a source with transparency, which is graphics and so not HDR.
fn clear(media: &Media, (w, h): (usize, usize), fps: f64) -> String {
    let from = if media.color_space == "bt709" { "bt709" } else { "bt601" };
    let is_rgb = media.pix_fmt.contains("rgb") || media.pix_fmt.contains("bgr") || media.pix_fmt.starts_with("gbr");
    let matrix = if is_rgb { String::new() } else { format!(":in_color_matrix={from}") };
    let (before, place) = colours_of(media);
    let places = place + &video::middle("out", "yuva420p");
    format!("{},{before}scale={w}:{h}:{SCALER}{matrix}:out_color_matrix=bt709:out_range=tv{places},format=yuva420p", rate(fps))
}

/// The ffmpeg filters from the source to a `w` x `h` box, both sides `times` as large, of limited-range BT.709 in the film's rate.
fn filters(media: &Media, (w, h): (usize, usize), times: usize, focus: (f32, f32), fps: f64) -> Result<String> {
    let (before, place) = colours_of(media);
    let mut chain = vec![rate(fps)];
    chain.extend(before.strip_suffix(',').map(String::from));
    let range = if media.full_range { "pc" } else { "tv" };
    let rgb = ["rgb", "bgr", "gbr", "argb", "abgr", "0rgb", "0bgr", "pal8", "x2rgb"].iter().any(|p| media.pix_fmt.starts_with(p));
    let hdr = is_hdr(media);
    let wide = media.color_space.starts_with("bt2020") || media.primaries == "bt2020";
    if hdr {
        chain.push(tone_map(&media.transfer, media.full_range, can_tone_map())?);
    }

    let shown = media.w as f64 * media.sar;
    let cover = cover(media, (w, h));
    let scaled = (((shown * cover).round() as usize).max(w), ((media.h as f64 * cover).round() as usize).max(h));
    let at = |focus: f32, scaled: usize, boxed: usize| {
        let start = (f64::from(focus) * scaled as f64 - boxed as f64 / 2.0).round();
        (start.max(0.0) as usize).min(scaled - boxed)
    };
    let (x, y) = (at(focus.0, scaled.0, w), at(focus.1, scaled.1, h));
    let convert = match () {
        _ if rgb || hdr => ":out_color_matrix=bt709:out_range=tv".into(),
        _ => format!(":in_range={range}:out_range=tv"),
    };
    let depth = if wide && !hdr { "yuv444p10le" } else { "yuv444p" };
    let [wide_to, high_to, w, h, x, y] = [scaled.0, scaled.1, w, h, x, y].map(|n| n * times);
    // `tone_map` leaves pixels.
    let place = if hdr { String::new() } else { place };
    chain.push(format!("scale={wide_to}:{high_to}:{SCALER}{convert}{place},format={depth},crop={w}:{h}:{x}:{y}:exact=1"));

    // A matrix of `None` is BT.709 already.
    let matrix = match media.color_space.as_str() {
        _ if rgb || hdr => None,
        "" if wide => Some("bt2020nc"),
        "bt2020nc" => Some("bt2020nc"),
        "" | "smpte170m" | "bt470bg" | "gbr" => Some("bt470bg"),
        "smpte240m" => Some("smpte240m"),
        "fcc" => Some("fcc"),
        "bt709" => None,
        other => {
            let message = format!("the colour matrix {other} is not supported");
            return Err(fault("unsupported", message, "convert the clip to bt709"));
        }
    };
    let (primaries, transfer) = if wide && !hdr { ("bt2020", "bt2020-10") } else { ("bt709", "bt709") };
    chain.push(match matrix.or((wide && !hdr).then_some("bt709")) {
        None => format!("scale=flags=bicubic{},format=yuv420p", video::middle("out", "yuv420p")),
        // It takes the mean of the pixels, which is their middle.
        Some(matrix) => format!(
            "colorspace=ispace={matrix}:iprimaries={primaries}:itrc={transfer}:irange=tv:space=bt709:primaries=bt709:trc=bt709:range=tv:format=yuv420p"
        ),
    });
    chain.push(video::TAGGED.into());
    Ok(chain.join(","))
}

/// How the values of this source are to be read for an HDR film, if it has light that such a film can show. One with transparency is
/// taken for graphics.
fn light_of(media: &Media, grade: Grade) -> Option<Matrix> {
    let is_kept = grade == Grade::Hdr && !media.alpha;
    match media.transfer.as_str() {
        "arib-std-b67" if is_kept => Some(Matrix::Hlg),
        "smpte2084" if is_kept => Some(Matrix::Pq),
        _ => None,
    }
}

/// Whether one of the clips holds light that only an HDR film can show.
pub fn has_light(dir: &Path, compiled: &Compiled) -> bool {
    let files: std::collections::BTreeSet<&str> = compiled.clips.iter().map(|job| job.src.as_str()).collect();
    let files: Vec<&str> = files.into_iter().collect();
    each(&files, |src| video::glance(&dir.join(src))).iter().flatten().any(|media| light_of(media, Grade::Hdr).is_some())
}

/// What an HDR film cannot show of its clips, or shows in another way than somebody may expect.
pub fn unlit(dir: &Path, compiled: &Compiled) -> Vec<Finding> {
    let mut found = Vec::new();
    let mut has_any = false;
    for job in compiled.clips.iter().filter(|job| !job.is_matte) {
        let Ok(media) = video::probe(&dir.join(&job.src)) else { continue };
        has_any |= light_of(&media, Grade::Hdr).is_some();
        let is_wide = media.primaries == "bt2020" || media.color_space.starts_with("bt2020");
        let is_open = matches!(media.transfer.as_str(), "" | "bt2020-10" | "bt2020-12");
        let is_unclear = is_open && (is_wide || media.codec == "hevc" && media.pix_fmt.contains("p10"));
        let (code, severity, message, fix) = match media.dolby {
            Some([5, _]) => (
                "unsupported",
                Severity::Error,
                "is Dolby Vision in a form (profile 5) that only its own players can show",
                "export it from the phone or the program it comes from as HLG or HDR10",
            ),
            _ if is_hdr(&media) && media.alpha => (
                "hdr-held",
                Severity::Warning,
                "can be seen through, so its bright parts go only as far as white",
                "nothing has to be done, unless its light matters: then use it without transparency",
            ),
            _ if is_unclear => (
                "hdr-unclear",
                Severity::Warning,
                "does not say whether it is HDR, so it is shown as SDR",
                "if it is HLG: ffmpeg -i in.mp4 -c copy -tag:v hvc1 -bsf:v hevc_metadata=colour_primaries=9:transfer_characteristics=18:matrix_coefficients=9 out.mp4; 16 in place of 18 for PQ",
            ),
            _ => continue,
        };
        let finding = Finding::error(code, &job.path, format!("{}: \"{}\" {message}", job.path, job.src), Some(fix.into()));
        let scene = job.path.starts_with("script/scenes/").then(|| job.scene.clone());
        found.push(Finding { severity, scene, element: Some(job.element.clone()), ..finding });
    }
    if !has_any {
        let message = "script: no clip of this film is HDR, so the HDR film shows nothing more than the usual one".to_string();
        let finding =
            Finding::error("hdr-idle", "script", message, Some("export it without `hdr`, which is faster and plays everywhere".into()));
        found.push(Finding { severity: Severity::Warning, ..finding });
    }
    once(found)
}

/// The filters from an HDR source to a picture of this size that `hdr::split` reads: BT.2020 in limited range with 10 bits, in the
/// film's rate and with a colour for every pixel.
pub(crate) fn bright(media: &Media, (w, h): (usize, usize), fps: f64) -> Result<String> {
    if !matches!(media.color_space.as_str(), "" | "bt2020nc" | "gbr") {
        let message = format!("the colour matrix {} is not supported with HDR", media.color_space);
        return Err(fault("unsupported", message, "convert the clip to HLG with the matrix bt2020nc"));
    }
    let (before, place) = colours_of(media);
    let range = if media.full_range { "pc" } else { "tv" };
    let matrix = format!("in_color_matrix=bt2020:out_color_matrix=bt2020:in_range={range}:out_range=tv");
    Ok(format!("{},{before}scale={w}:{h}:{SCALER}:{matrix}{place},format=yuv444p10le", rate(fps)))
}

/// The filters to a copy of a whole video. That of an HDR clip has 8 bits: the last `scale` spreads what gets lost over the pixels
/// beside each other, which it only does if it leaves the size alone.
fn copied(media: &Media, size: (usize, usize), grade: Grade, fps: f64) -> Result<String> {
    let Some(matrix) = light_of(media, grade) else { return filters(media, size, 1, (0.5, 0.5), fps) };
    let [_, range, _, space, _, primaries, _, transfer] = video::tags(matrix);
    let tags = format!("setparams=range={range}:colorspace={space}:color_primaries={primaries}:color_trc={transfer}");
    Ok(format!("{},scale=flags=bicubic{},format=yuv420p,{tags}", bright(media, size, fps)?, video::middle("out", "yuv420p")))
}

fn engine_look(look: Look) -> crate::hdr::Look {
    [look.contrast, look.saturation, look.brightness, look.warmth].map(|n| n as f32)
}

fn can_tone_map() -> bool {
    has_filter("zscale") && has_filter("tonemap")
}

/// HDR to pixels of BT.709, if this ffmpeg can. As pixels, because colours that BT.709 cannot hold are cut off there: straight to YUV
/// only new versions of zscale do that, and with others they came out darker. The place of the colours is named as in `video::middle`.
fn tone_map(transfer: &str, full_range: bool, possible: bool) -> Result<String> {
    if !possible {
        let message = format!("the clip is HDR ({transfer}), and this ffmpeg cannot tone-map it: it lacks zscale or tonemap");
        return Err(fault("unsupported", message, "convert the clip to SDR BT.709, or install an ffmpeg with zscale (libzimg)"));
    }
    let range = if full_range { "full" } else { "limited" };
    Ok(format!(
        "zscale=tin={transfer}:min=2020_ncl:pin=2020:rin={range}:cin=center:t=linear:npl=100,format=gbrpf32le,zscale=p=709,\
         tonemap=tonemap=hable:desat=0,zscale=t=709:m=gbr:r=full,format=gbrp10le"
    ))
}

/// What ffmpeg said, if it succeeded. A killed one says nothing, so the error tells its status too.
fn said(status: ExitStatus, messages: String) -> Result<String> {
    ensure!(status.success(), "ffmpeg failed ({status}): {messages}");
    Ok(messages)
}

fn run(mut command: Command) -> Result<String> {
    let out = command.stdin(Stdio::null()).output().context("ffmpeg")?;
    said(out.status, String::from_utf8_lossy(&out.stderr).trim().into())
}

/// An ffmpeg at the end of a pipe. Its messages are read all along, so it never waits for someone to take them.
struct Piped {
    child: Child,
    errors: Option<JoinHandle<String>>,
}

impl Piped {
    fn start(mut command: Command) -> Result<Self> {
        let mut child = command.stderr(Stdio::piped()).spawn().context("ffmpeg")?;
        let stderr = child.stderr.take();
        let errors = std::thread::spawn(move || {
            let mut text = Vec::new();
            let _ = stderr.map(|mut stderr| stderr.read_to_end(&mut text));
            String::from_utf8_lossy(&text).trim().to_string()
        });
        Ok(Piped { child, errors: Some(errors) })
    }

    fn finish(mut self) -> Result<String> {
        let status = self.child.wait()?;
        let errors = self.errors.take().and_then(|errors| errors.join().ok()).unwrap_or_default();
        said(status, errors)
    }
}

impl Drop for Piped {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// ffmpeg has no form for every ease, so Skia draws each frame enlarged around the middle of the box.
/// The frames of `input` are `times` as large as the box.
fn zoom(mut input: Command, out: &Path, times: usize, to: (usize, usize), fps: f64, scales: &[f32]) -> Result<String> {
    let from = (to.0 * times, to.1 * times);
    let mut encode = video::ffmpeg();
    encode.args(["-f", "rawvideo", "-pix_fmt", "bgra", "-s", &format!("{}x{}", to.0, to.1), "-r", &fps.to_string(), "-i", "-", "-vf"]);
    encode.arg(video::from_rgb()).args(ENCODING).arg(video::literal(out));

    input.stdin(Stdio::null()).stdout(Stdio::piped());
    let mut decoder = Piped::start(input)?;
    encode.stdin(Stdio::piped());
    let mut encoder = Piped::start(encode)?;
    let mut source = decoder.child.stdout.take().context("no pipe from ffmpeg")?;
    let mut sink = encoder.child.stdin.take().context("no pipe to ffmpeg")?;
    system::widen(&source);
    system::widen(&sink);

    let info = |(w, h): (usize, usize)| ImageInfo::new((w as i32, h as i32), ColorType::BGRA8888, AlphaType::Opaque, None);
    let mut frame = vec![0; from.0 * from.1 * 4];
    let mut pixels = vec![0; to.0 * to.1 * 4];
    let mut sent = Ok(());
    for &scale in scales {
        // A short or failed decoder is judged by its status and by the number of frames in the result.
        if source.read_exact(&mut frame).is_err() {
            break;
        }
        let image = images::raster_from_data(&info(from), Data::new_copy(&frame), from.0 * 4).context("the frame cannot be drawn")?;
        let mut surface = surfaces::wrap_pixels(&info(to), &mut pixels, to.0 * 4, None).context("the frame cannot be drawn")?;
        let canvas = surface.canvas();
        canvas.translate((to.0 as f32 / 2.0, to.1 as f32 / 2.0));
        canvas.scale((scale / times as f32, scale / times as f32));
        canvas.translate((from.0 as f32 / -2.0, from.1 as f32 / -2.0));
        canvas.draw_image_with_sampling_options(&image, (0, 0), SamplingOptions::from(CubicResampler::catmull_rom()), None);
        drop(surface);
        sent = sink.write_all(&pixels);
        if sent.is_err() {
            break;
        }
    }
    drop((source, sink));
    if sent.is_err() {
        return encoder.finish().and(sent.map(|()| String::new()).context("ffmpeg stopped reading"));
    }
    let messages = [decoder.finish()?, encoder.finish()?];
    Ok(messages.join("\n").trim().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdr_needs_the_filters() {
        let chain = tone_map("arib-std-b67", false, true).unwrap();
        assert!(chain.contains("tin=arib-std-b67") && chain.contains("tonemap=tonemap="), "{chain}");
        let error = tone_map("smpte2084", false, false).unwrap_err();
        let fault = error.downcast_ref::<Fault>().unwrap();
        assert_eq!(fault.code, "unsupported");
        assert!(fault.message.contains("HDR") && !fault.fix.is_empty(), "{fault:?}");
    }
}
