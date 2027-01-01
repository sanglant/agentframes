//! What the editor's picture needs of a film, kept from one frame to the next: laying out the whole film and checking a
//! scene take far longer than drawing one frame of it. A new revision or a changed file makes both again.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use serde_json::Value;

use super::compile::{ClipJob, Compiled, Grade};
use super::film::{compiled, compiled_as, refused};
use super::kept::{is_same, stamp, Stamp};
use super::library;
use super::review::has_errors;
use super::variant::Output;
use super::{media, Project};
use crate::model::{Film, Scene};
use crate::render;

/// Films that are kept: the one that plays, and a few other outputs or drafts.
const MOST: usize = 4;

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
    /// Whether its videos are the small copies.
    is_small: bool,
    /// Every file that the project names, as it was when the film was laid out.
    stamps: Vec<(PathBuf, Stamp)>,
    film: Film,
    clips: Vec<ClipJob>,
    shots: Mutex<HashMap<Which, Arc<Shot>>>,
}

static KEPT: Mutex<Vec<Arc<Ready>>> = Mutex::new(Vec::new());

/// Every text of the project that is the name of a file there.
pub(super) fn named(p: &Project) -> Vec<(PathBuf, Stamp)> {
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
    texts
        .into_iter()
        .filter_map(|text| library::path(&p.dir, text).ok())
        .filter_map(|path| stamp(&path).map(|found| (path, Some(found))))
        .collect()
}

fn film_of(p: &Project, output: &Output, is_small: bool) -> Result<Arc<Ready>> {
    let revision = p.revision();
    // Held while the film is laid out, so that frames asked for at once do not each do it.
    let mut kept = KEPT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let is_it = |r: &Arc<Ready>| r.dir == p.dir && r.revision == revision && r.output == output.name && r.is_small == is_small;
    let found = kept.iter().position(is_it);
    if let Some(i) = found {
        let ready = kept.remove(i);
        if is_same(&ready.stamps) {
            kept.push(ready.clone());
            return Ok(ready);
        }
    }
    let stamps = named(p);
    let (made, found) = if is_small {
        compiled_as(p, output, Grade::Small)
    } else {
        let (made, found) = compiled(p, output);
        (made.map(Arc::unwrap_or_clone), found)
    };
    let Some(made) = made else { return Err(refused(found)) };
    let (dir, output) = (p.dir.clone(), output.name.clone());
    let ready = Arc::new(Ready { dir, revision, output, is_small, stamps, film: made.film, clips: made.clips, shots: Mutex::default() });
    if kept.len() >= MOST {
        kept.remove(0);
    }
    kept.push(ready.clone());
    Ok(ready)
}

/// The film with only this scene, its clips converted.
fn prepare(p: &Project, ready: &Ready, (i, keys): &Which, grade: Grade) -> Result<(Arc<Shot>, bool)> {
    let fps = ready.film.fps;
    let scene = Scene { first: 0, ..ready.film.scenes[*i].clone() };
    let film = Film { scenes: vec![scene], audio: Vec::new(), fonts: ready.film.fonts.clone(), ..ready.film };
    let mut clips: Vec<ClipJob> =
        ready.clips.iter().filter(|job| job.node.as_ref().map_or(job.index == *i, |node| keys.contains(node))).cloned().collect();
    clips.iter_mut().for_each(|job| (job.index, job.grade) = (0, grade));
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

/// The scene at this frame of the film with its clips and checked, and the time in it. Last whether all clips are there.
fn shot_at(p: &Project, ready: &Ready, i: usize, n: f64, grade: Grade) -> Result<(Arc<Shot>, f64, bool)> {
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
        return Ok((shot, at, true));
    }
    let (shot, is_whole) = prepare(p, ready, &which, grade)?;
    // A clip that could not be converted is tried again with the next picture.
    if is_whole {
        ready.shots.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(which, shot.clone());
    }
    Ok((shot, at, is_whole))
}

/// Where somebody looks at a film, and when they last played it.
#[derive(Clone, Copy)]
struct Watched {
    second: f64,
    played: Option<Instant>,
    /// Counts those who make copies for this film: only the newest goes on.
    makers: u64,
}

static WATCHED: LazyLock<Mutex<HashMap<PathBuf, Watched>>> = LazyLock::new(Mutex::default);

fn watched<T>(dir: &Path, change: impl FnOnce(&mut Watched) -> T) -> T {
    let mut all = WATCHED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    change(all.entry(dir.to_path_buf()).or_insert(Watched { second: 0.0, played: None, makers: 0 }))
}

fn is_now(played: Option<Instant>) -> bool {
    played.is_some_and(|played| played.elapsed() < PLAYS)
}

/// Lets a film that plays go first, for a while.
pub(super) fn give_way(dir: &Path) {
    let begin = Instant::now();
    while is_now(watched(dir, |watched| watched.played)) && begin.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(150));
    }
}

/// Remembers where somebody looks at the film. Small pictures of scenes do not count: nobody is there.
pub(super) fn look_at(p: &Project, seconds: f64, is_playing: bool) {
    watched(&p.dir, |watched| (watched.second, watched.played) = (seconds, is_playing.then(Instant::now)));
}

/// A film plays as long as its frames are asked for. Then copies are made only for what comes in the next seconds: they take the
/// whole computer, and the picture would stand still.
const PLAYS: Duration = Duration::from_millis(1500);
const SOON: f64 = 25.0;
/// Seconds that a clip which began before somebody's place may still last.
const LASTS: f64 = 12.0;

/// Makes the small copies of all videos of the film, one after the other and nearest to where somebody is first: whoever works in the
/// third hour of a film would otherwise wait until the first two are done. What cannot be converted is told by `check`.
pub(super) fn make_copies(p: &Project, output: &Output) -> Result<()> {
    let own = watched(&p.dir, |watched| {
        watched.makers += 1;
        watched.makers
    });
    let ready = film_of(p, output, true)?;
    let fps = ready.film.fps;
    // When each video first shows, by the name that the scenes have for it.
    let mut begins: HashMap<&str, f64> = HashMap::new();
    for scene in &ready.film.scenes {
        let begin = scene.first as f64 / fps - scene.phase;
        for node in scene.under.iter().chain(&scene.over) {
            node.reels(&mut |reel| {
                begins.entry(reel.src.as_str()).or_insert(begin + reel.at);
            });
        }
    }
    let begin = |job: &ClipJob| {
        let scene = || ready.film.scenes.get(job.index).map_or(0.0, |scene| scene.first as f64 / fps);
        job.node.as_deref().and_then(|node| begins.get(node).copied()).unwrap_or_else(scene)
    };
    let mut left: Vec<(f64, &ClipJob)> = ready.clips.iter().map(|job| (begin(job), job)).collect();
    while !left.is_empty() {
        let Watched { second, played, makers } = watched(&p.dir, |watched| *watched);
        if makers != own {
            break;
        }
        // First what comes, then what has been, the nearest of each before the others.
        let wait = |from: f64| if from >= second - LASTS { (from - second).max(0.0) } else { 1e6 + second - from };
        let (next, soon) = (0..left.len()).map(|i| (i, wait(left[i].0))).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or_default();
        if is_now(played) && soon > SOON {
            std::thread::sleep(Duration::from_millis(150));
            continue;
        }
        drop(media::prepare(&p.dir, left.swap_remove(next).1, fps));
    }
    Ok(())
}

/// The scene at this time of the film, as `shot_at` tells.
fn found(p: &Project, output: &Output, seconds: f64, grade: Grade) -> Result<(Arc<Shot>, f64, bool)> {
    let ready = film_of(p, output, grade == Grade::Small)?;
    let fps = ready.film.fps;
    let frames = ready.film.scenes.iter().map(|scene| scene.frames).sum::<usize>();
    let n = (seconds * fps).round();
    // Its very end shows the last frame.
    let n = if n == frames as f64 { n - 1.0 } else { n };
    let shown = ready.film.scenes.iter().position(|s| n >= s.first as f64 && n < (s.first + s.frames) as f64);
    let Some(i) = shown.filter(|_| seconds >= 0.0) else {
        bail!("{seconds} s is outside the film, which lasts {:.2} s", frames as f64 / fps)
    };
    shot_at(p, &ready, i, n, grade)
}

/// The scene at this time, ready to be drawn and checked already, and the time in it.
pub(super) fn draw<T>(p: &Project, output: &Output, seconds: f64, grade: Grade, draw: impl FnOnce(&Film, f64) -> Result<T>) -> Result<T> {
    let (mut shot, mut at, is_whole) = found(p, output, seconds, grade)?;
    if grade == Grade::FullIfMade && !is_whole {
        (shot, at, _) = found(p, output, seconds, Grade::Small)?;
    }
    draw(&shot.film, at)
}
