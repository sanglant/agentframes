use std::collections::{BTreeMap, HashSet};
use std::ops::Range;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use anyhow::{bail, ensure, Context, Result};

use skia_safe::{Image, Rect};

use crate::draw::{Assets, Shared, LARGEST};
use crate::frame::{self, hdr, SceneRenderer};
use crate::model::{self, Film, Font, Scene};
use crate::project::media::part_of;
use crate::system;
use crate::video::{self, Encoder};

pub use crate::validate::validate;

pub struct RenderOptions {
    pub encoder: String,
    pub scale: usize,
    pub jobs: Option<usize>,
    pub threads: Option<usize>,
    /// Longest chunk in frames.
    pub chunk: Option<usize>,
    pub cache: Option<PathBuf>,
}

pub struct RenderReport {
    pub frames: usize,
    pub seconds: f64,
    pub scenes: Vec<SceneReport>,
}

pub struct SceneReport {
    pub id: String,
    pub frames: usize,
    pub chunks: usize,
    /// Chunks that had to be drawn. The others came from the cache or from an identical scene.
    pub drawn: usize,
    /// Nothing was drawn: every chunk came from the cache or from an identical scene.
    pub cached: bool,
    /// Seconds taken by the slowest chunk.
    pub longest: f64,
    /// Painted pixels as a percentage of all pixels.
    pub repainted: f64,
}

/// The film and the folder its paths start from.
pub fn load(path: &Path) -> Result<(Film, PathBuf)> {
    let text = std::fs::read_to_string(path).with_context(|| path.display().to_string())?;
    let film: Film = serde_json::from_str(&text).with_context(|| path.display().to_string())?;
    let base = folder(path)?;
    Ok((film, base))
}

fn folder(file: &Path) -> Result<PathBuf> {
    let full = system::full(file).with_context(|| file.display().to_string())?;
    Ok(full.parent().context("a file has a folder")?.to_path_buf())
}

pub fn checked(film: &Film, base: &Path) -> Result<()> {
    let problems = validate(film, base);
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

/// An output must not be one of the files the film reads, under this or another name.
fn keeps_sources(film: &Film, base: &Path, out: &Path) -> Result<()> {
    let file = system::identity;
    let Some(target) = file(out) else { return Ok(()) };
    if let Some(source) = model::sources(film).into_iter().find(|s| file(&base.join(s)) == Some(target)) {
        bail!("{} would overwrite `{source}`, which the film uses", out.display());
    }
    Ok(())
}

/// The folder for chunks. A temporary one goes away with this, however the render ends.
struct Work {
    dir: PathBuf,
    temporary: bool,
}

impl Work {
    fn new(cache: Option<&Path>) -> Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = || format!("agentframes-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = cache.map_or_else(|| std::env::temp_dir().join(name()), Path::to_path_buf);
        std::fs::create_dir_all(&dir).with_context(|| dir.display().to_string())?;
        Ok(Work { dir, temporary: cache.is_none() })
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        if self.temporary {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

struct Chunk {
    scene: usize,
    frames: Range<usize>,
    file: PathBuf,
}

/// The first failure of any thread; the others stop when they see it.
#[derive(Default)]
struct Failure {
    stop: AtomicBool,
    first: Mutex<Option<anyhow::Error>>,
}

impl Failure {
    /// Keeps the error or the panic of `work`.
    fn watch(&self, work: impl FnOnce() -> Result<()>) {
        let panicked = |p: Box<dyn std::any::Any + Send>| {
            let text = p.downcast_ref::<&str>().map(ToString::to_string).or_else(|| p.downcast_ref::<String>().cloned());
            Err(anyhow::anyhow!("a render thread panicked: {}", text.unwrap_or_default()))
        };
        if let Err(e) = catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(panicked) {
            self.first.lock().unwrap().get_or_insert(e);
            self.stop.store(true, Ordering::Relaxed);
        }
    }

    fn happened(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

pub fn render(film: &Film, base: &Path, out: &Path, o: &RenderOptions) -> Result<RenderReport> {
    render_telling(film, base, out, o, &|_| ())
}

/// How many pieces are made at the same time. Each one of an HDR film in 4K takes about 2 GB, more than twice as much as others.
fn jobs_for(encoder: &Encoder, film: &Film, scale: usize, cores: usize) -> usize {
    let is_large = film.width * film.height * scale * scale > 2560 * 1440;
    let most = if !encoder.is_hdr() {
        cores * 3 / 4
    } else if is_large {
        (cores / 2).min(4)
    } else {
        cores / 2
    };
    most.max(1)
}

/// Renders like `render`, and tells every time how many more frames are done.
pub fn render_telling(film: &Film, base: &Path, out: &Path, o: &RenderOptions, done: &(dyn Fn(usize) + Sync)) -> Result<RenderReport> {
    let begin = Instant::now();
    ensure!(o.scale > 0 && o.jobs != Some(0) && o.threads != Some(0) && o.chunk != Some(0), "scale, jobs, threads and chunk start at 1");
    let encoder = Encoder::parse(&o.encoder)?;
    checked(film, base)?;
    let flat;
    let film = if encoder.is_hdr() {
        flat = hdr::flat(film)?;
        &flat
    } else {
        film
    };
    let scale = o.scale;
    let fits = |side: usize| side.checked_mul(scale).is_some_and(|s| s <= LARGEST as usize);
    ensure!(fits(film.width) && fits(film.height), "at --scale {scale} the picture is larger than {LARGEST} pixels on a side");
    keeps_sources(film, base, out)?;
    // Three chunks for four hardware threads, each encoding on two: measured fastest on 16 threads.
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let (jobs, threads, longest) =
        (o.jobs.unwrap_or(jobs_for(&encoder, film, scale, cores)), o.threads.unwrap_or(2), o.chunk.unwrap_or(100));
    let work = Work::new(o.cache.as_deref())?;

    let digests = model::asset_digests(film, base, o.cache.as_deref())?;
    let encoding = format!("{} x{scale} t{threads}", encoder.id());
    let mut chunks = Vec::new();
    for (i, scene) in film.scenes.iter().enumerate() {
        // A scene without a recording animates the whole picture and costs more per frame.
        let parts = scene.frames.div_ceil(if scene.video.is_some() { longest } else { (longest / 2).max(1) });
        for p in 0..parts {
            let frames = scene.frames * p / parts..scene.frames * (p + 1) / parts;
            let key = model::part_key(film, scene, &frames, &digests, &encoding);
            let file = work.dir.join(format!("{key}-{}-{}.mp4", frames.start, frames.end));
            chunks.push(Chunk { scene: i, frames, file });
        }
    }
    // Identical scenes share a file, which one chunk draws for all of them.
    let mut files = HashSet::new();
    let mut order: Vec<usize> = (0..chunks.len()).filter(|&c| files.insert(chunks[c].file.clone())).collect();
    // Scenes without a recording animate the whole picture and take longest, so they go first.
    order.sort_by_key(|&c| film.scenes[chunks[c].scene].video.is_some());
    done(chunks.iter().map(|chunk| chunk.frames.len()).sum::<usize>() - order.iter().map(|&c| chunks[c].frames.len()).sum::<usize>());
    let shared = Shared::default();
    let next = AtomicUsize::new(0);
    let log = Mutex::new(Vec::new());
    let failure = Failure::default();
    let audio = work.dir.join(format!("audio-{}.m4a", model::audio_key(film, &digests)));

    let draw = |chunk: &Chunk, part: &Path| -> Result<u64> {
        let scene = &film.scenes[chunk.scene];
        let mut sink = encoder.open(part, film.width * scale, film.height * scale, film.fps, threads)?;
        if encoder.is_hdr() {
            let mut renderer = hdr::HdrRenderer::new(film, scene, base, scale, &shared)?;
            for f in chunk.frames.clone() {
                ensure!(!failure.happened(), "stopped");
                renderer.advance(f)?;
                sink.write(renderer.pixels())?;
                done(1);
            }
            sink.finish()?;
            return Ok(renderer.painted_px);
        }
        let mut renderer = SceneRenderer::new(film, scene, base, scale, chunk.frames.clone(), &shared)?;
        for f in chunk.frames.clone() {
            ensure!(!failure.happened(), "stopped");
            renderer.advance(f)?;
            sink.write(renderer.pixels())?;
            done(1);
        }
        sink.finish()?;
        Ok(renderer.painted_px)
    };
    let produce = |chunk: &Chunk| -> Result<()> {
        let started = Instant::now();
        let hit = chunk.file.exists();
        let mut painted = 0;
        if !hit {
            let part = part_of(&chunk.file, ".mp4");
            painted = draw(chunk, &part).inspect_err(|_| drop(std::fs::remove_file(&part)))?;
            system::settle(&part, &chunk.file).with_context(|| format!("saving {}", chunk.file.display()))?;
        } else {
            system::touch(&chunk.file);
            done(chunk.frames.len());
        }
        log.lock().unwrap().push((chunk.scene, hit, painted, started.elapsed().as_secs_f64()));
        Ok(())
    };
    std::thread::scope(|scope| {
        scope.spawn(|| {
            if !audio.exists() {
                failure.watch(|| video::mix_audio(film, base, &audio));
            } else {
                system::touch(&audio);
            }
        });
        for _ in 0..jobs.min(order.len()) {
            scope.spawn(|| {
                while !failure.happened() {
                    let Some(&c) = order.get(next.fetch_add(1, Ordering::Relaxed)) else { break };
                    failure.watch(|| produce(&chunks[c]));
                }
            });
        }
    });
    if let Some(e) = failure.first.into_inner().unwrap() {
        return Err(e);
    }
    let segments: Vec<PathBuf> = chunks.iter().map(|c| c.file.clone()).collect();
    video::concat(&segments, &audio, out)?;

    let log = log.into_inner().unwrap();
    let full = (film.width * film.height * scale * scale) as f64;
    let report = |(i, s): (usize, &Scene)| {
        let parts: Vec<_> = log.iter().filter(|l| l.0 == i).collect();
        SceneReport {
            id: s.id.clone(),
            frames: s.frames,
            chunks: chunks.iter().filter(|c| c.scene == i).count(),
            drawn: parts.iter().filter(|l| !l.1).count(),
            cached: parts.iter().all(|l| l.1),
            longest: parts.iter().map(|l| l.3).fold(0.0, f64::max),
            repainted: 100.0 * parts.iter().map(|l| l.2).sum::<u64>() as f64 / (full * s.frames as f64),
        }
    };
    let scenes = film.scenes.iter().enumerate().map(report).collect();
    drop(work);
    Ok(RenderReport { frames: film.scenes.iter().map(|s| s.frames).sum(), seconds: begin.elapsed().as_secs_f64(), scenes })
}

/// One frame of the film as a PNG.
pub fn still(film: &Film, base: &Path, seconds: f64, png: &Path) -> Result<()> {
    keeps_sources(film, base, png)?;
    video::write_png(&shot(film, base, seconds)?, png, film.width, film.height)
}

/// The pixels of one frame in BT.709 4:2:0.
pub fn shot(film: &Film, base: &Path, seconds: f64) -> Result<Vec<u8>> {
    checked(film, base)?;
    let n = (seconds * film.fps).round();
    let found = film.scenes.iter().find(|s| n >= s.first as f64 && n < (s.first + s.frames) as f64);
    let (Some(scene), true) = (found, seconds >= 0.0) else {
        let end = film.scenes.iter().map(|s| s.first + s.frames).max().unwrap_or(0) as f64 / film.fps;
        bail!("time {seconds} s is outside the film (0 to {end} s)");
    };
    let i = n as usize - scene.first;
    let shared = Shared::live();
    let mut renderer = SceneRenderer::new(film, scene, base, 1, i..i + 1, &shared)?;
    renderer.advance(i)?;
    Ok(renderer.pixels().to_vec())
}

/// The picture at this time in a size of its own, for looking at while somebody works. It is drawn in RGB at once, so it differs from
/// the film by the rounding of its colours.
pub fn quick(film: &Film, base: &Path, seconds: f64, width: usize, area: Option<Rect>, is_clear: bool) -> Result<Image> {
    let n = (seconds * film.fps).round();
    let found = film.scenes.iter().find(|s| n >= s.first as f64 && n < (s.first + s.frames) as f64);
    let scene = found.with_context(|| format!("time {seconds} s is outside the film"))?;
    let i = n as usize - scene.first;
    let shared = Shared::live();
    let assets = Assets::new(base, &film.fonts, film.fps, &shared)?;
    let whole = Rect::from_wh(film.width as f32, film.height as f32);
    let area = area.map_or(Some(whole), |area| {
        let mut seen = area;
        (seen.intersect(whole) && seen.width() >= 1.0 && seen.height() >= 1.0).then_some(seen)
    });
    frame::quick(film, scene, base, i, width, area.context("the area lies outside the picture")?, is_clear, &assets)
}

/// Text widths for the exporter, so layout needs no browser either. `fonts` is a JSON file with a `fonts` map.
pub fn measure(fonts: &Path, items: &str) -> Result<Vec<f32>> {
    #[derive(serde::Deserialize)]
    struct Fonts {
        fonts: BTreeMap<String, Font>,
    }
    #[derive(serde::Deserialize)]
    struct Item {
        font: String,
        size: f32,
        #[serde(default)]
        ls: f32,
        text: String,
    }
    let text = std::fs::read_to_string(fonts).with_context(|| fonts.display().to_string())?;
    let map = serde_json::from_str::<Fonts>(&text).with_context(|| fonts.display().to_string())?.fonts;
    let items: Vec<Item> = serde_json::from_str(items).context("the list of texts")?;
    let base = folder(fonts)?;
    let shared = Shared::default();
    let assets = Assets::new(&base, &map, 1.0, &shared)?;
    let width = |i: &Item| {
        ensure!(map.contains_key(&i.font), "font `{}` is not listed in `fonts`", i.font);
        Ok(assets.text_width(&i.font, i.size, i.ls, &i.text))
    };
    items.iter().map(width).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panic_stops_the_other_workers() {
        let failure = Failure::default();
        failure.watch(|| panic!("surface {}", 7));
        assert!(failure.happened());
        let error = failure.first.into_inner().unwrap().expect("kept").to_string();
        assert!(error.contains("surface 7"), "{error}");
    }
}
