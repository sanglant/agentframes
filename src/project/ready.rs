//! What the editor's picture needs of a film, kept from one frame to the next: laying out the whole film and checking a
//! scene take far longer than drawing one frame of it. A new revision or a changed file makes both again.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use anyhow::{bail, Result};
use serde_json::Value;

use super::compile::{ClipJob, Compiled};
use super::film::{compiled, refused};
use super::review::has_errors;
use super::variant::Output;
use super::{media, Project};
use crate::model::{Film, Scene};
use crate::render;

/// Films that are kept: the one that plays, and a few other outputs or drafts.
const MOST: usize = 4;

/// Size and time of change, or nothing for a name that is no file.
type Stamp = Option<(u64, SystemTime)>;

fn stamp(path: &Path) -> Stamp {
    let data = std::fs::metadata(path).ok().filter(std::fs::Metadata::is_file)?;
    Some((data.len(), data.modified().ok()?))
}

/// A scene with its clips converted, and checked: ready to be drawn.
struct Shot {
    film: Film,
    /// The files that the scene reads, many of them in the cache, which may be cleared.
    stamps: Vec<(PathBuf, Stamp)>,
}

/// A scene's position and the videos among its elements that show.
type Which = (usize, BTreeSet<String>);

struct Ready {
    dir: PathBuf,
    revision: String,
    output: String,
    /// Every file that the project names, as it was when the film was laid out.
    stamps: Vec<(PathBuf, Stamp)>,
    film: Film,
    clips: Vec<ClipJob>,
    shots: Mutex<HashMap<Which, Arc<Shot>>>,
}

static KEPT: Mutex<Vec<Arc<Ready>>> = Mutex::new(Vec::new());

fn is_same(stamps: &[(PathBuf, Stamp)]) -> bool {
    stamps.iter().all(|(path, old)| stamp(path) == *old)
}

/// Every text of the project that is the name of a file there.
fn named(p: &Project) -> Vec<(PathBuf, Stamp)> {
    fn walk<'a>(value: &'a Value, texts: &mut BTreeSet<&'a str>) {
        match value {
            Value::String(text) => drop(texts.insert(text)),
            Value::Array(items) => items.iter().for_each(|item| walk(item, texts)),
            Value::Object(entries) => entries.values().for_each(|item| walk(item, texts)),
            _ => {}
        }
    }
    let mut texts = BTreeSet::new();
    walk(&p.script, &mut texts);
    walk(&p.template, &mut texts);
    texts.into_iter().map(|text| p.dir.join(text)).filter_map(|path| stamp(&path).map(|found| (path, Some(found)))).collect()
}

fn film_of(p: &Project, output: &Output) -> Result<Arc<Ready>> {
    let revision = p.revision();
    // Held while the film is laid out, so that frames asked for at once do not each do it.
    let mut kept = KEPT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let found = kept.iter().position(|r| r.dir == p.dir && r.revision == revision && r.output == output.name);
    if let Some(i) = found {
        let ready = kept.remove(i);
        if is_same(&ready.stamps) {
            kept.push(ready.clone());
            return Ok(ready);
        }
    }
    let stamps = named(p);
    let (made, found) = compiled(p, output);
    let Some(made) = made else { return Err(refused(found)) };
    let (dir, output) = (p.dir.clone(), output.name.clone());
    let ready = Arc::new(Ready { dir, revision, output, stamps, film: made.film, clips: made.clips, shots: Mutex::default() });
    if kept.len() >= MOST {
        kept.remove(0);
    }
    kept.push(ready.clone());
    Ok(ready)
}

/// The film with only this scene, its clips converted.
fn prepare(p: &Project, ready: &Ready, (i, keys): &Which) -> Result<(Arc<Shot>, bool)> {
    let fps = ready.film.fps;
    let scene = Scene { first: 0, ..ready.film.scenes[*i].clone() };
    let film = Film { scenes: vec![scene], audio: Vec::new(), fonts: ready.film.fonts.clone(), ..ready.film };
    let mut clips: Vec<ClipJob> =
        ready.clips.iter().filter(|job| job.node.as_ref().map_or(job.index == *i, |node| keys.contains(node))).cloned().collect();
    clips.iter_mut().for_each(|job| job.index = 0);
    let mut only = Compiled {
        film,
        clips,
        scenes: Vec::new(),
        talk: Vec::new(),
        voices: Vec::new(),
        placed: Vec::new(),
        over: Vec::new(),
        moves: Vec::new(),
        sounds: Vec::new(),
        cameras: Vec::new(),
    };
    let is_whole = !has_errors(&media::fill(&p.dir, &mut only, fps));
    render::checked(&only.film, &p.dir)?;
    let stamps = crate::model::sources(&only.film).into_iter().map(|src| p.dir.join(src)).map(|path| (path.clone(), stamp(&path)));
    let stamps = stamps.collect();
    Ok((Arc::new(Shot { film: only.film, stamps }), is_whole))
}

/// The scene at this frame of the film with its clips and checked, and the time in it.
fn shot_at(p: &Project, ready: &Ready, i: usize, n: f64) -> Result<(Arc<Shot>, f64)> {
    let scene = &ready.film.scenes[i];
    let at = (n - scene.first as f64) / ready.film.fps;
    let t = scene.phase + at;
    let mut keys = BTreeSet::new();
    scene.under.iter().chain(&scene.over).for_each(|node| {
        node.reels(&mut |reel| {
            keys.extend(reel.shows(t).then(|| reel.src.clone()));
        })
    });
    let which = (i, keys);
    let known = ready.shots.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(&which).cloned();
    if let Some(shot) = known.filter(|shot| is_same(&shot.stamps)) {
        return Ok((shot, at));
    }
    let (shot, is_whole) = prepare(p, ready, &which)?;
    // A clip that could not be converted is tried again with the next picture.
    if is_whole {
        ready.shots.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(which, shot.clone());
    }
    Ok((shot, at))
}

/// The scene at this time, ready to be drawn and checked already, and the time in it.
pub(super) fn draw<T>(p: &Project, output: &Output, seconds: f64, draw: impl FnOnce(&Film, f64) -> Result<T>) -> Result<T> {
    let ready = film_of(p, output)?;
    let fps = ready.film.fps;
    let frames = ready.film.scenes.iter().map(|scene| scene.frames).sum::<usize>();
    let n = (seconds * fps).round();
    // Its very end shows the last frame.
    let n = if n == frames as f64 { n - 1.0 } else { n };
    let shown = ready.film.scenes.iter().position(|s| n >= s.first as f64 && n < (s.first + s.frames) as f64);
    let Some(i) = shown.filter(|_| seconds >= 0.0) else {
        bail!("{seconds} s is outside the film, which lasts {:.2} s", frames as f64 / fps)
    };
    let (shot, at) = shot_at(p, &ready, i, n)?;
    draw(&shot.film, at)
}
