//! Pictures and films from a project: compiles one output, prepares its clips and sound, and hands it to the engine.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use anyhow::{anyhow, bail, ensure, Context, Result};
use skia_safe::{
    images, surfaces, AlphaType, Color, ColorType, Data, EncodedImageFormat, Font, FontMgr, Image, ImageInfo, Paint, Rect, SamplingOptions,
};

use super::check::Finding;
use super::compile::{self, Compiled, Grade};
use super::kept::Last;
use super::review::{self, has_errors};
use super::variant::{self, Output};
use super::{media, ready, sound, surround, Project};
use crate::draw::load_image;
use crate::model::{AudioClip, Film};
use crate::render::{self, RenderOptions, RenderReport};
use crate::system;
use crate::video::Encoder;

/// Seconds. A longer film is most likely a slip.
pub(super) const LONGEST: f64 = 6.0 * 3600.0;
/// The widest part of a picture that is drawn for a screen.
const SCREEN: usize = 3840;
/// Up to this width a picture looks the same from the small copies.
const GLANCE: usize = 320;
const CACHE: &str = ".agentframes/cache";
/// Unused files of the cache go after this time, and the oldest ones when all are larger than `LARGEST`.
const UNUSED: Duration = Duration::from_secs(30 * 24 * 3600);
const LARGEST: u64 = 5 << 30;
/// The font of the labels on a contact sheet, and of a new project.
pub const JOST: &[u8] = include_bytes!("../../tests/fixtures/fonts/Jost-VariableFont_wght.ttf");

/// Why there is no film: what is wrong with the project.
#[derive(Debug)]
pub struct Refused(pub Vec<Finding>);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0.iter().map(|finding| finding.message.as_str()).collect::<Vec<_>>().join("\n"))
    }
}

impl std::error::Error for Refused {}

pub(super) fn refused(found: Vec<Finding>) -> anyhow::Error {
    Refused(found.into_iter().filter(|finding| has_errors(std::slice::from_ref(finding))).collect()).into()
}

/// The output of this name, or the only one, or the first.
pub fn output(p: &Project, name: Option<&str>) -> Result<Output> {
    let outputs = variant::outputs(&p.script)?;
    let Some(name) = name else { return Ok(outputs[0].clone()) };
    let known: Vec<&str> = outputs.iter().map(|output| output.name.as_str()).collect();
    let found = outputs.iter().find(|output| output.name == name);
    found.cloned().with_context(|| format!("there is no output \"{name}\"; the project has {}", known.join(", ")))
}

/// The film without its clips and sound, unless it is too long to be meant.
pub fn compiled(p: &Project, output: &Output) -> (Option<Arc<Compiled>>, Vec<Finding>) {
    type Made = (Option<Arc<Compiled>>, Vec<Finding>);
    static COMPILED: Last<Made> = Last::new(4);
    let made = COMPILED.get(p, format!("{} {}", p.revision(), output.name), || {
        // Before, or a file that changes meanwhile would not be noticed.
        let stamps = ready::named(p);
        let (made, found) = compiled_as(p, output, Grade::Full);
        // With an error a file may be missing, and nobody would see that it has come.
        let is_whole = made.is_some() && !has_errors(&found);
        ((made.map(Arc::new), found), is_whole.then_some(stamps))
    });
    (*made).clone()
}

pub(super) fn compiled_as(p: &Project, output: &Output, grade: Grade) -> (Option<Compiled>, Vec<Finding>) {
    let (compiled, mut found) = compile::compile_as(p, output, grade);
    let Some(film) = compiled else { return (None, found) };
    let seconds = film.scenes.iter().map(|scene| scene.frames as f64).sum::<f64>() / film.film.fps;
    if seconds <= LONGEST {
        return (Some(film), found);
    }
    let longest = film.scenes.iter().max_by_key(|scene| scene.frames).expect("a long film has scenes");
    let path = format!("script/scenes/{}/length", longest.id);
    let message = format!("{path}: the film lasts {seconds:.0} s, more than the {LONGEST:.0} s allowed");
    let finding = Finding::error("out-of-range", &path, message, Some("make the scene shorter".into()));
    found.push(Finding { outputs: vec![output.name.clone()], ..finding });
    (None, found)
}

/// Writes the picture at this time. It also shows a film with errors, as far as it can.
pub fn frame(p: &Project, output: &Output, seconds: f64, png: &Path) -> Result<()> {
    let (film, at) = scene_at(p, output, seconds)?;
    render::still(&film, &p.dir, at, png)
}

/// The film with only the scene of this time, ready to be drawn, and the time in it.
fn scene_at(p: &Project, output: &Output, seconds: f64) -> Result<(Film, f64)> {
    let (compiled, found) = compiled(p, output);
    let Some(mut compiled) = compiled.map(Arc::unwrap_or_clone) else { return Err(refused(found)) };
    let fps = compiled.film.fps;
    let frames = compiled.film.scenes.iter().map(|scene| scene.frames).sum::<usize>();
    let end = frames as f64 / fps;
    let n = (seconds * fps).round();
    // Its very end shows the last frame.
    let n = if n == frames as f64 { n - 1.0 } else { n };
    let shown = compiled.film.scenes.iter().position(|s| n >= s.first as f64 && n < (s.first + s.frames) as f64);
    let Some(i) = shown.filter(|_| seconds >= 0.0) else { bail!("{seconds} s is outside the film, which lasts {end:.2} s") };

    // Only this scene, so that a picture does not wait for the clips of the others.
    let scene = compiled.film.scenes.swap_remove(i);
    let at = (n - scene.first as f64) / fps;
    compiled.film.scenes = vec![crate::model::Scene { first: 0, ..scene }];
    // Its videos among the elements belong to the first engine scene of their scene.
    let mut keys = std::collections::HashSet::new();
    let scene = &compiled.film.scenes[0];
    let t = scene.phase + at;
    scene.under.iter().chain(&scene.over).for_each(|node| {
        node.reels(&mut |reel| {
            keys.extend(reel.shows(t).then(|| reel.src.clone()));
        })
    });
    compiled.clips.retain(|job| job.node.as_ref().map_or(job.index == i, |node| keys.contains(node)));
    compiled.clips.iter_mut().for_each(|job| job.index = 0);
    media::fill(&p.dir, &mut compiled, fps);
    Ok((compiled.film, at))
}

/// The picture at this time as a JPEG, or this part of it, with its longer side at most this long: small enough to send.
pub fn picture(p: &Project, output: &Output, seconds: f64, longest: usize, part: Option<[f64; 4]>) -> Result<Vec<u8>> {
    let (film, at) = scene_at(p, output, seconds)?;
    let (w, h) = (film.width, film.height);
    let yuv = render::shot(&film, &p.dir, at)?;
    let info = ImageInfo::new((w as i32, h as i32), ColorType::BGRA8888, AlphaType::Opaque, None);
    let pixels = Data::new_copy(&to_rgb(&yuv, w, h));
    let image = images::raster_from_data(&info, pixels, w * 4).context("the picture cannot be drawn")?;
    let own = part_of(&image, part)?;
    // A small part is enlarged a little, and no more: there is nothing else to see in it.
    let share = (longest as f32 / own.width().max(own.height())).min(if part.is_some() { 2.0 } else { 1.0 });
    drawn(&image, own, share)
}

/// Like `picture`, but drawn at once in this width, for somebody who works on the film and waits for it. Of an `area` (x, y, w, h in
/// pixels of the film) it can be sharper than the film.
pub fn quick(p: &Project, output: &Output, seconds: f64, width: usize, area: Option<[f32; 4]>, is_clear: bool) -> Result<Vec<u8>> {
    let area = area.map(|[x, y, w, h]| Rect::from_xywh(x, y, w, h));
    // Of a part somebody looks at the details.
    let grade = if area.is_some() {
        Grade::Full
    } else if width <= GLANCE {
        Grade::Small
    } else {
        Grade::FullIfMade
    };
    if width > GLANCE {
        ready::look_at(p, seconds, false);
    }
    let image = ready::draw(p, output, seconds, grade, |film, at| {
        let most = if area.is_some() { SCREEN } else { film.width };
        render::quick(film, &p.dir, at, width.clamp(16, most), area, is_clear)
    })?;
    written(&image, is_clear)
}

/// Like `quick`, while the film plays: from the small copies in any width, because large ones take too long to read.
pub fn playing(p: &Project, output: &Output, seconds: f64, width: usize) -> Result<Vec<u8>> {
    ready::look_at(p, seconds, true);
    let image = ready::draw(p, output, seconds, Grade::Small, |film, at| {
        render::quick(film, &p.dir, at, width.clamp(16, film.width), None, false)
    })?;
    written(&image, false)
}

/// Makes the small copies of all videos, so that nobody waits for one while the film plays.
pub fn copies(p: &Project, output: &Output) -> Result<()> {
    ready::make_copies(p, output)
}

fn written(image: &Image, is_clear: bool) -> Result<Vec<u8>> {
    let data = if is_clear { png(image) } else { image.encode(None, EncodedImageFormat::JPEG, 90) };
    let data = data.context("the picture cannot be written")?;
    Ok(data.as_bytes().to_vec())
}

/// As a PNG that is made fast rather than small.
fn png(image: &Image) -> Option<Data> {
    let pixels = image.peek_pixels()?;
    let mut options = skia_safe::png_encoder::Options::default();
    options.z_lib_level = 1;
    let mut bytes = Vec::new();
    skia_safe::png_encoder::encode(&pixels, &mut bytes, &options).then(|| Data::new_copy(&bytes))
}

/// BT.709 4:2:0 of limited range as BGRA.
fn to_rgb(yuv: &[u8], w: usize, h: usize) -> Vec<u8> {
    let (luma, chroma) = yuv.split_at(w * h);
    let (us, vs) = chroma.split_at(w * h / 4);
    let mut pixels = vec![255; w * h * 4];
    for (y, row) in pixels.chunks_exact_mut(w * 4).enumerate() {
        for (x, pixel) in row.chunks_exact_mut(4).enumerate() {
            let c = y / 2 * (w / 2) + x / 2;
            let light = (i32::from(luma[y * w + x]) - 16) * 76309;
            let (u, v) = (i32::from(us[c]) - 128, i32::from(vs[c]) - 128);
            let colour = |sum: i32| ((light + sum + 32768) >> 16).clamp(0, 255) as u8;
            (pixel[0], pixel[1], pixel[2]) = (colour(138438 * u), colour(-13975 * u - 34925 * v), colour(117489 * v));
        }
    }
    pixels
}

/// A part of a picture as x, y, width and height in shares of it, or the whole.
fn shares(part: Option<[f64; 4]>) -> Result<[f32; 4]> {
    let [x, y, w, h] = part.unwrap_or([0.0, 0.0, 1.0, 1.0]);
    let is_inside = x >= 0.0 && y >= 0.0 && w >= 0.001 && h >= 0.001 && x + w <= 1.0 + 1e-6 && y + h <= 1.0 + 1e-6;
    ensure!(is_inside, "the area is [x, y, w, h] in shares of the picture's width and height, and has to lie inside of it");
    Ok([x, y, w, h].map(|n| n as f32))
}

fn part_of(image: &Image, part: Option<[f64; 4]>) -> Result<Rect> {
    let ([x, y, w, h], wide, high) = (shares(part)?, image.width() as f32, image.height() as f32);
    Ok(Rect::from_xywh(x * wide, y * high, w * wide, h * high))
}

/// A part of a picture as a JPEG, this many times as large.
fn drawn(image: &Image, own: Rect, share: f32) -> Result<Vec<u8>> {
    let size = ((own.width() * share).round().max(1.0) as i32, (own.height() * share).round().max(1.0) as i32);
    let mut surface = surfaces::raster_n32_premul(size).context("the picture is too large")?;
    let smooth = SamplingOptions::new(skia_safe::FilterMode::Linear, skia_safe::MipmapMode::Linear);
    let area = Rect::from_wh(size.0 as f32, size.1 as f32);
    let own = (&own, skia_safe::canvas::SrcRectConstraint::Strict);
    surface.canvas().draw_image_rect_with_sampling_options(image, Some(own), area, smooth, &Paint::default());
    let data = surface.image_snapshot().encode(None, EncodedImageFormat::JPEG, 88).context("the picture cannot be written")?;
    Ok(data.as_bytes().to_vec())
}

/// A frame of a file with the shares of its width and height at the edges and lines at every tenth, and with these areas marked, so
/// that somebody who cannot point can write down where something is. Of a `part` (x, y, width and height, in shares) it shows only
/// that, as large, with lines at finer steps.
pub fn measured(picture: &[u8], areas: &[[f64; 4]], part: Option<[f64; 4]>) -> Result<Vec<u8>> {
    let image = Image::from_encoded(Data::new_copy(picture)).context("the picture cannot be read")?;
    let own = part_of(&image, part)?;
    let [left, top, wide, high] = shares(part)?;
    // As wide or as high as the whole one, whichever comes first.
    let k = (image.width() as f32 / own.width()).min(image.height() as f32 / own.height());
    let (w, h) = ((own.width() * k).round().max(1.0), (own.height() * k).round().max(1.0));
    let mut surface = surfaces::raster_n32_premul((w as i32, h as i32)).context("the picture is too large")?;
    let canvas = surface.canvas();
    if part.is_some() {
        let smooth = SamplingOptions::from(skia_safe::CubicResampler::catmull_rom());
        let whole = Rect::from_wh(w, h);
        canvas.draw_image_rect_with_sampling_options(
            image,
            Some((&own, skia_safe::canvas::SrcRectConstraint::Fast)),
            whole,
            smooth,
            &Paint::default(),
        );
    } else {
        canvas.draw_image(image, (0, 0), None);
    }
    let face = FontMgr::new().new_from_data(Data::new_copy(JOST), None).context("the font of the labels")?;
    let font = Font::new(face, 15.0);
    let paint = |color: Color, width: f32| {
        let mut paint = Paint::default();
        paint.set_color(color).set_anti_alias(true).set_stroke_width(width);
        paint
    };
    let write = |canvas: &skia_safe::Canvas, text: &str, x: f32, y: f32| {
        canvas.draw_rect(Rect::from_xywh(x, y, font.measure_str(text, None).0 + 6.0, 18.0), &paint(Color::from_argb(190, 0, 0, 0), 1.0));
        canvas.draw_str(text, (x + 3.0, y + 14.0), &font, &paint(Color::WHITE, 1.0));
    };
    // The finest round step that leaves at most ten lines.
    let steps = |wide: f32| {
        let step = [0.0001, 0.0002, 0.0005, 0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1].into_iter().find(|step| wide / step <= 10.01);
        step.unwrap_or(0.1f32)
    };
    let lines = |first: f32, wide: f32| {
        let step = steps(wide);
        (1..10000)
            .map(move |n| n as f32 * step)
            .skip_while(move |at| *at <= first + step * 0.05)
            .take_while(move |at| *at < first + wide - step * 0.05)
    };
    let label = |at: f32| {
        let text = format!("{at:.4}");
        text.trim_start_matches('0').trim_end_matches('0').to_string()
    };
    for (is_down, first, long) in [(false, left, wide), (true, top, high)] {
        for at in lines(first, long) {
            let line = paint(Color::from_argb(if (at - 0.5).abs() < 1e-5 { 150 } else { 80 }, 255, 255, 255), 1.0);
            let place = (at - first) / long * if is_down { h } else { w };
            let ends = if is_down { ((0.0, place), (w, place)) } else { ((place, 0.0), (place, h)) };
            canvas.draw_line(ends.0, ends.1, &line);
        }
        for at in lines(first, long) {
            let place = (at - first) / long * if is_down { h } else { w };
            let (x, y) = if is_down { (0.0, place + 2.0) } else { (place + 2.0, 0.0) };
            write(canvas, &label(at), x, y);
        }
    }
    for (n, [x, y, across, down]) in areas.iter().enumerate() {
        let [x, y, across, down] =
            [(*x as f32 - left) / wide * w, (*y as f32 - top) / high * h, *across as f32 / wide * w, *down as f32 / high * h];
        let mut edge = paint(Color::from_rgb(255, 196, 0), 3.0);
        edge.set_style(skia_safe::PaintStyle::Stroke);
        canvas.draw_rect(Rect::from_xywh(x, y, across, down), &edge);
        write(canvas, &format!("face {}", n + 1), x, y);
    }
    let data = surface.image_snapshot().encode(None, EncodedImageFormat::JPEG, 88).context("the picture cannot be written")?;
    Ok(data.as_bytes().to_vec())
}

/// The font and the paint of what is written below pictures.
fn labels(size: f32) -> Result<(Font, Paint)> {
    let face = FontMgr::new().new_from_data(Data::new_copy(JOST), None).context("the font of the labels")?;
    let mut white = Paint::default();
    white.set_color(Color::WHITE).set_anti_alias(true);
    Ok((Font::new(face, size), white))
}

/// Longer side and number of pixels up to which models see a picture as it is; they make a larger one smaller, and it costs more.
const SEEN: (f32, f32) = (1568.0, 1_150_000.0);
/// As many moments fit into one picture and can still be told apart.
pub const MOMENTS: usize = 64;
/// As many are drawn at once; each may need an ffmpeg of its own.
const AT_ONCE: usize = 4;

/// Several moments in one picture, in the order of reading, each with its words below it. `shot` makes the JPEG of one that is so many
/// pixels wide, and `shape` is the height of all over their width.
fn moments(words: &[String], shape: f32, most: f32, shot: &(dyn Fn(usize, usize) -> Result<Vec<u8>> + Sync)) -> Result<Vec<u8>> {
    let count = words.len();
    ensure!((1..=MOMENTS).contains(&count), "one picture shows 1 to {MOMENTS} moments, not {count}; take fewer, or a longer `every`");
    let (gap, label) = (6.0f32, 20.0f32);
    let rows = |across: usize| count.div_ceil(across) as f32;
    // As wide as it can be with so many beside each other.
    let width = |across: usize| {
        let (columns, rows) = (across as f32, rows(across));
        let mut w = most.min((SEEN.0 - gap) / columns - gap).min(((SEEN.0 - gap) / rows - gap - label) / shape);
        while w > 16.0 && (columns * (w + gap) + gap) * (rows * (w * shape + label + gap) + gap) > SEEN.1 {
            w -= 1.0;
        }
        w.floor()
    };
    let across = (1..=count).max_by(|a, b| width(*a).total_cmp(&width(*b))).unwrap_or(1);
    let w = width(across).max(16.0);
    let h = (w * shape).round();
    let size = ((across as f32 * (w + gap) + gap) as i32, (rows(across) * (h + label + gap) + gap) as i32);
    let mut surface = surfaces::raster_n32_premul(size).context("the picture is too large")?;
    let canvas = surface.canvas();
    canvas.clear(Color::from_rgb(24, 26, 31));
    let (font, white) = labels(14.0)?;

    let next = std::sync::atomic::AtomicUsize::new(0);
    let made = std::sync::Mutex::new(vec![None; count]);
    std::thread::scope(|scope| {
        for _ in 0..AT_ONCE.min(count) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if i >= count {
                    break;
                }
                let picture = shot(i, w as usize).map_err(|e| format!("{e:#}"));
                let is_bad = picture.is_err();
                made.lock().unwrap_or_else(|poisoned| poisoned.into_inner())[i] = Some(picture);
                if is_bad {
                    next.store(count, std::sync::atomic::Ordering::Relaxed);
                }
            });
        }
    });
    let made = made.into_inner().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(Err(e)) = made.iter().flatten().find(|picture| picture.is_err()) {
        bail!("{e}");
    }
    for (i, (picture, words)) in made.into_iter().zip(words).enumerate() {
        let picture = picture.and_then(Result::ok).context("a moment was not drawn")?;
        let image = Image::from_encoded(Data::new_copy(&picture)).context("the picture cannot be read")?;
        let (x, y) = (gap + (i % across) as f32 * (w + gap), gap + (i / across) as f32 * (h + label + gap));
        let smooth = SamplingOptions::new(skia_safe::FilterMode::Linear, skia_safe::MipmapMode::Linear);
        canvas.draw_image_rect_with_sampling_options(image, None, Rect::from_xywh(x, y, w, h), smooth, &Paint::default());
        // A narrow picture has room for the time only.
        let words = if font.measure_str(words, None).0 <= w { words } else { words.split("  ").next().unwrap_or(words) };
        canvas.draw_str(words, (x + 1.0, y + h + 15.0), &font, &white);
    }
    let data = surface.image_snapshot().encode(None, EncodedImageFormat::JPEG, 88).context("the picture cannot be written")?;
    Ok(data.as_bytes().to_vec())
}

/// Several moments of a film in one picture, or the middle of every scene, drawn as the editor does it. Each tells its second, frame
/// and scene.
pub fn film_moments(p: &Project, output: &Output, times: Option<&[f64]>, part: Option<[f64; 4]>) -> Result<Vec<u8>> {
    let (made, found) = compiled(p, output);
    let Some(made) = made else { return Err(refused(found)) };
    let (fps, w, h) = (made.film.fps, made.film.width as f32, made.film.height as f32);
    let middles = || made.scenes.iter().map(|scene| (scene.first + scene.frames / 2) as f64 / fps).collect();
    let times = times.map_or_else(middles, <[f64]>::to_vec);
    let end = made.scenes.last().map_or(0, |last| last.first + last.frames) as f64 / fps;
    if let Some(time) = times.iter().find(|time| !(0.0..=end + 1e-6).contains(*time)) {
        bail!("{time} s is outside the film, which lasts {end:.2} s");
    }
    let words: Vec<String> = times
        .iter()
        .map(|time| {
            // Its very end shows the last frame.
            let n = ((time * fps).round() as usize).min(((end * fps).round() as usize).saturating_sub(1));
            let scene = made.scenes.iter().rev().find(|scene| n >= scene.first).map_or("", |scene| &scene.id);
            format!("{time:.2} s  #{n}  {scene}")
        })
        .collect();
    let [x, y, wide, high] = shares(part)?;
    let area = part.map(|_| [x * w, y * h, wide * w, high * h]);
    moments(&words, high * h / (wide * w), wide * w * if part.is_some() { 2.0 } else { 1.0 }, &|i, width| {
        quick(p, output, times[i], width, area, false)
    })
}

/// Several moments of a video file in one picture, each with its second and frame.
pub fn file_moments(path: &Path, times: &[f64], part: Option<[f64; 4]>) -> Result<Vec<u8>> {
    let media = crate::video::glance(path)?;
    let clock = crate::video::Clock::of(path, &media)?;
    let end = media.seconds.max(clock.end);
    if let Some(time) = times.iter().find(|time| !(0.0..=end + 1e-3).contains(*time)) {
        bail!("{time} s is outside the file, which lasts {end:.2} s");
    }
    let frames: Vec<usize> = times.iter().map(|time| clock.frame(*time)).collect();
    let words: Vec<String> = times.iter().zip(&frames).map(|(time, n)| format!("{time:.3} s  #{n}")).collect();
    let (w, h) = ((media.w as f64 * media.sar) as f32, media.h as f32);
    let [_, _, wide, high] = shares(part)?;
    moments(&words, high * h / (wide * w), wide * w * if part.is_some() { 2.0 } else { 1.0 }, &|i, width| {
        let picture = super::files::thumb(path, clock.seek(frames[i]), if part.is_some() { 1920 } else { width.next_multiple_of(2) })?;
        let Some(part) = part else { return Ok(picture) };
        let image = Image::from_encoded(Data::new_copy(&picture)).context("the picture cannot be read")?;
        let own = part_of(&image, Some(part))?;
        drawn(&image, own, width as f32 / own.width())
    })
}

/// One picture per scene, at its middle, with its id and time.
pub fn sheet(p: &Project, outputs: &[Output], times: Option<&[f64]>, png: &Path) -> Result<()> {
    let mut shown: Vec<(&Output, f64, String)> = Vec::new();
    let mut shape = 0.0f32;
    for output in outputs {
        let (compiled, found) = compiled(p, output);
        let Some(compiled) = compiled else { return Err(refused(found)) };
        let fps = compiled.film.fps;
        shape = shape.max(compiled.film.height as f32 / compiled.film.width as f32);
        let end = |scene: &compile::SceneTime| (scene.first + scene.frames) as f64 / fps;
        let middles = || compiled.scenes.iter().map(|scene| (scene.first + scene.frames / 2) as f64 / fps).collect();
        for time in times.map_or_else(middles, <[f64]>::to_vec) {
            let scene = compiled.scenes.iter().find(|scene| time < end(scene)).or(compiled.scenes.last()).map_or("", |scene| &scene.id);
            let name = if outputs.len() > 1 { format!("{}, {scene}  {time:.1} s", output.name) } else { format!("{scene}  {time:.1} s") };
            shown.push((output, time, name));
        }
    }
    ensure!(!shown.is_empty() && shown.len() <= 64, "a contact sheet shows 1 to 64 pictures, not {}", shown.len());
    let across = times.map_or(shown.len(), <[f64]>::len).clamp(1, 4);
    let (w, gap, label) = (480.0f32, 16.0f32, 40.0f32);
    let h = (w * shape).round();
    let size = |count: usize, side: f32| (count as f32 * (side + gap) + gap) as i32;
    let sheet = (size(across, w), size(shown.len().div_ceil(across), h + label));
    let mut surface = surfaces::raster_n32_premul(sheet).context("the contact sheet is too large")?;
    let canvas = surface.canvas();
    canvas.clear(Color::from_rgb(24, 26, 31));
    let (font, white) = labels(20.0)?;
    let folder = p.dir.join(CACHE).join("frames");
    std::fs::create_dir_all(&folder).with_context(|| folder.display().to_string())?;
    let part = media::part_of(&folder.join("sheet"), ".png");
    for (i, (output, time, name)) in shown.iter().enumerate() {
        frame(p, output, *time, &part)?;
        let picture = load_image(&folder, part.file_name().and_then(|name| name.to_str()).context("a plain name")?)?;
        let (x, y) = (gap + (i % across) as f32 * (w + gap), gap + (i / across) as f32 * (h + label + gap));
        let smooth = SamplingOptions::new(skia_safe::FilterMode::Linear, skia_safe::MipmapMode::Linear);
        // A high picture among wide ones keeps its shape.
        let share = (h / picture.height() as f32).min(w / picture.width() as f32);
        let own = Rect::from_xywh(x, y, picture.width() as f32 * share, picture.height() as f32 * share);
        canvas.draw_image_rect_with_sampling_options(picture, None, own, smooth, &Paint::default());
        canvas.draw_str(name, (x, y + h + 27.0), &font, &white);
    }
    let _ = std::fs::remove_file(&part);
    let data = surface.image_snapshot().encode(None, EncodedImageFormat::PNG, None).context("the picture cannot be written")?;
    std::fs::write(png, data.as_bytes()).with_context(|| png.display().to_string())
}

/// The encoder that makes a film an HDR one.
pub const HDR: &str = "x265";
/// The encoder of what is only looked at in the editor.
pub const PREVIEW: &str = "x264-preview";

pub struct Export {
    pub encoder: String,
    pub scale: usize,
    /// Frames per second instead of the film's. Nothing moves in time; more frames make motion smoother.
    pub fps: Option<f64>,
    /// Name of the file, without its ending. With several outputs, each adds its own name.
    pub name: Option<String>,
    /// Writes a second film beside each, with the same picture and sound for six speakers.
    pub surround: bool,
}

/// What an export has made.
pub struct Exported {
    pub report: RenderReport,
    pub found: Vec<Finding>,
    /// The film with sound for six speakers, if there is one.
    pub surround: Option<PathBuf>,
}

impl Export {
    /// The encoder for what was asked. That an encoder makes HDR is all that tells an HDR film from others.
    pub fn encoder(asked: Option<&str>, is_hdr: bool) -> Result<String> {
        let Some(asked) = asked else { return Ok(if is_hdr { HDR } else { "x264-quick" }.into()) };
        ensure!(!is_hdr || Encoder::parse(asked)?.is_hdr(), "HDR has an encoder of its own; leave out the encoder {asked}");
        Ok(asked.into())
    }

    pub fn is_hdr(&self) -> bool {
        Encoder::parse(&self.encoder).is_ok_and(|encoder| encoder.is_hdr())
    }
}

impl Default for Export {
    fn default() -> Self {
        Export { encoder: "x264-quick".into(), scale: 1, fps: None, name: None, surround: false }
    }
}

/// Renders one output, unless something is wrong with it, and tells how many more frames are done. Returns the warnings too.
pub fn export(
    p: &Project,
    output: &Output,
    out: &Path,
    how: &Export,
    done: &(dyn Fn(usize) + Sync),
) -> Result<(RenderReport, Vec<Finding>)> {
    exported(p, output, out, how, done).map(|made| (made.report, made.found))
}

/// The same, with all that was made.
pub fn exported(p: &Project, output: &Output, out: &Path, how: &Export, done: &(dyn Fn(usize) + Sync)) -> Result<Exported> {
    // Before clips and sounds are prepared for nothing.
    let (encoder, is_hdr) = (Encoder::parse(&how.encoder)?, how.is_hdr());
    ensure!(!is_hdr || encoder.works(), "HDR needs an ffmpeg with libx265 for 10 bits; install a full build of ffmpeg");
    let mut found = super::review::check(p, std::slice::from_ref(output));
    if has_errors(&found) {
        return Err(refused(found));
    }
    let compiled = if is_hdr { compiled_as(p, output, Grade::Hdr).0 } else { compiled(p, output).0.map(Arc::unwrap_or_clone) };
    let mut compiled = compiled.ok_or_else(|| anyhow!("the film changed while it was read"))?;
    if is_hdr {
        found.extend(media::unlit(&p.dir, &compiled));
        if has_errors(&found) {
            return Err(refused(found));
        }
    }
    let (script, _) = p.typed(output).map_err(refused)?;
    // The preview is rendered again and again, and what it prepares shows in the editor.
    if how.encoder != PREVIEW {
        compiled.clips.iter_mut().filter(|job| job.grade == Grade::Full).for_each(|job| job.grade = Grade::Direct);
    }
    let mut later = media::fill(&p.dir, &mut compiled, script.fps);
    let (mix, more) = sound::mix(p, &script, &compiled)?;
    later.extend(more);
    if has_errors(&later) {
        return Err(refused(later));
    }
    found.extend(later);
    // That it cannot be made is no reason to have no film.
    let failed = |e: anyhow::Error| {
        let message = format!("script: the film with 5.1 sound could not be made: {e:#}");
        let fix = "the film with stereo sound is there; export again when this is mended";
        review::warning(Finding::error("surround-failed", "script", message, Some(fix.into())))
    };
    let mut around = None;
    if how.surround && how.encoder != PREVIEW {
        match sound::surround(p, &script, &compiled) {
            Ok((made, more)) => {
                around = made;
                found.extend(more);
            }
            Err(e) => found.push(failed(e)),
        }
    }
    // The checks before have looked at the same files.
    let found = media::once(found);
    compiled.film.audio = mix.into_iter().map(|src| AudioClip { src, at: 0.0 }).collect();
    if let Some(folder) = out.parent() {
        std::fs::create_dir_all(folder).with_context(|| folder.display().to_string())?;
    }
    let cache = p.dir.join(CACHE).join("render");
    // The old film stays until the new one is whole.
    let part = media::part_of(out, ".mp4");
    let options =
        RenderOptions { encoder: how.encoder.clone(), scale: how.scale, jobs: None, threads: None, chunk: None, cache: Some(cache) };
    let (report, track) = std::thread::scope(|scope| {
        let track = around.map(|mut around| scope.spawn(move || around.make()));
        let report = render::render_telling(&compiled.film, &p.dir, &part, &options, done)
            .and_then(|report| system::rename(&part, out).with_context(|| out.display().to_string()).map(|()| report))
            .inspect_err(|_| drop(std::fs::remove_file(&part)));
        (report, track.map(|track| track.join().unwrap_or_else(|_| Err(anyhow!("the program failed at it")))))
    });
    let report = report?;
    let mut found = media::once(found.into_iter().chain(media::complaints(&p.dir, &compiled)).collect());
    let joined = track.map(|track| track.and_then(|(sound, loud)| Ok((surround::join(out, &sound)?, loud))));
    let surround = match joined {
        Some(Ok((film, loud))) => {
            found.extend(sound::heard_around(&script, loud));
            Some(film)
        }
        Some(Err(e)) => {
            found.push(failed(e));
            None
        }
        None => None,
    };
    sweep(&p.dir.join(CACHE));
    Ok(Exported { report, found, surround })
}

/// Renders a short part of the film, from its first frame at or after `from`, so that it can be judged at once. What is wrong
/// elsewhere does not matter, and what is wrong in it shows. Returns the seconds it really covers.
pub fn part(p: &Project, output: &Output, (from, to): (f64, f64), out: &Path) -> Result<(f64, f64)> {
    let (compiled, found) = compiled(p, output);
    let Some(mut compiled) = compiled.map(Arc::unwrap_or_clone) else { return Err(refused(found)) };
    let (script, _) = p.typed(output).map_err(refused)?;
    let fps = compiled.film.fps;
    let all = compiled.film.scenes.iter().map(|scene| scene.frames).sum::<usize>();
    let first = ((from * fps).round().max(0.0) as usize).min(all.saturating_sub(1));
    let end = ((to * fps).round().max(0.0) as usize).clamp(first + 1, all.max(first + 1));
    let (mix, _) = sound::mixed(p, &script, &compiled)?;

    let seen: Vec<bool> = compiled.film.scenes.iter().map(|scene| scene.first < end && scene.first + scene.frames > first).collect();
    let mut keys = std::collections::HashSet::new();
    for scene in compiled.film.scenes.iter().zip(&seen).filter(|(_, seen)| **seen).map(|(scene, _)| scene) {
        let time = |n: usize| scene.phase + (n as f64 - scene.first as f64) / fps;
        let (start, stop) = (time(first.max(scene.first)), time(end.min(scene.first + scene.frames)));
        scene.under.iter().chain(&scene.over).for_each(|node| {
            node.reels(&mut |reel| {
                keys.extend((reel.at < stop && reel.at + reel.seconds > start).then(|| reel.src.clone()));
            })
        });
    }
    compiled.clips.retain(|job| job.node.as_ref().map_or(seen[job.index], |node| keys.contains(node)));
    media::fill(&p.dir, &mut compiled, fps);

    let mut film = compiled.film;
    film.scenes.retain_mut(|scene| {
        let (a, b) = (first.max(scene.first), end.min(scene.first + scene.frames));
        if b <= a {
            return false;
        }
        let skipped = a - scene.first;
        scene.phase += skipped as f64 / fps;
        scene.video.iter_mut().for_each(|video| video.first += skipped);
        (scene.first, scene.frames) = (a - first, b - a);
        true
    });
    let folder = out.parent().context("a file has a folder")?;
    std::fs::create_dir_all(folder).with_context(|| folder.display().to_string())?;
    let (start, seconds) = (first as f64 / fps, (end - first) as f64 / fps);
    let wav = media::part_of(out, ".wav");
    if let Some((_, mix)) = mix {
        sound::cut(&p.dir, &mix, (start, seconds), &wav)?;
        let src = wav.strip_prefix(&p.dir).ok().and_then(Path::to_str).context("the cache lies in the project")?;
        film.audio = vec![AudioClip { src: src.into(), at: 0.0 }];
    }
    let part = media::part_of(out, ".mp4");
    let cache = Some(p.dir.join(CACHE).join("render"));
    let options = RenderOptions { encoder: PREVIEW.into(), scale: 1, jobs: None, threads: None, chunk: Some(15), cache };
    let done = render::render(&film, &p.dir, &part, &options)
        .and_then(|_| system::rename(&part, out).with_context(|| out.display().to_string()))
        .inspect_err(|_| drop(std::fs::remove_file(&part)));
    let _ = std::fs::remove_file(&wav);
    done.map(|()| (start, start + seconds))
}

/// Deletes what the cache does not need. Everything in it can be made again, so a failure does not matter.
fn sweep(cache: &Path) {
    let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    let mut folders = vec![cache.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let Ok(metadata) = entry.metadata() else { continue };
            if metadata.is_dir() {
                folders.push(entry.path());
            } else if let Ok(changed) = metadata.modified() {
                let used = metadata.accessed().map_or(changed, |read| read.max(changed));
                files.push((used, metadata.len(), entry.path()));
            }
        }
    }
    files.sort();
    let mut size: u64 = files.iter().map(|(_, size, _)| size).sum();
    let now = SystemTime::now();
    for (used, length, file) in files {
        if size <= LARGEST && now.duration_since(used).is_ok_and(|age| age < UNUSED) {
            break;
        }
        // Another process may be writing a film from what was used a moment ago.
        if now.duration_since(used).is_ok_and(|age| age > Duration::from_secs(3600)) && std::fs::remove_file(&file).is_ok() {
            size -= length;
        }
    }
}
