//! What is seen in a video: how its camera moves, and where a face, another thing or a flat surface is. Each stretch of a file is looked at once,
//! small and in the film's rate, and what was found is kept.

pub mod cut;
pub mod face;
pub mod flow;
mod fresh;
pub mod matte;
pub mod motion;
mod room;
pub mod surface;

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Stdio};
use std::sync::{Arc, LazyLock, Mutex};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::hdr;
use crate::live::Kept;
use crate::plane::Quad;
use crate::system;
use crate::video::{self, Matrix, Media};
use face::{Face, Finder, Picture};
use motion::{Grey, Pyramid, Shift, Tracker};

/// Goes into every key: raise it when the same video would give another answer.
const RECIPE: u32 = 3;
const FOLDER: &str = ".agentframes/cache/vision";
/// The longest side at which movement is measured. Faces are looked for at half of it, and at all of it where there is none.
const SIDE: usize = 960;
/// Stretches begin and end at multiples of these seconds, so that a clip can be trimmed without looking again.
const STEP: f64 = 5.0;
/// Frames that are held in memory together.
const TOGETHER: usize = 48;
/// How often faces are looked for in a second. Between that they are followed.
const LOOKS: f64 = 10.0;
/// How sure a finder has to be of a face.
const SURE: f32 = 0.6;

/// A round thing such as a cup can look a little like a face. One that is so much less sure than the surest one is none.
const DOUBT: f32 = 0.15;

/// From here on a move of the camera is believed.
const TRUST: f32 = 0.4;

/// Mean levels by which the pictures on both sides of a cut differ at least.
const CUT: u32 = 6;

/// What to look for.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// The face that is seen most, or the one nearest to a point, in shares of the picture, at a frame.
    Face(Option<(f64, f64, usize)>),
    /// What is in this area, in shares of the picture, at a frame.
    Thing([f64; 4], usize),
}

/// The part of a video that is looked at. Frames count from the start of the file in the film's rate.
#[derive(Clone)]
pub struct Stretch<'a> {
    pub dir: &'a Path,
    pub file: &'a Path,
    pub media: &'a Media,
    /// Content of the file, for the key.
    pub hash: &'a str,
    pub fps: f64,
    pub first: usize,
    pub count: usize,
}

/// Where a thing is, in shares of the picture's height, so that they are the same at every size.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub x: f64,
    pub y: f64,
    pub h: f64,
    pub turn: f64,
    pub is_seen: bool,
}

/// A move from one frame to the next, with its way in shares of the picture's height.
pub type Step = Option<[f64; 4]>;

/// The move of the camera to every frame from the one before, and the places of every thing.
pub fn look(at: &Stretch, whats: &[What]) -> Result<(Vec<Step>, Vec<Vec<Place>>)> {
    let end = at.first + at.count;
    let per = (STEP * at.fps).round().max(1.0) as usize;
    let span = |first: usize, end: usize| (first / per * per, end.div_ceil(per) * per);
    let own = span(at.first, end);
    let camera: Arc<Vec<Step>> = kept(at, own, "camera", || camera(at, own))?;
    let mut all = Vec::new();
    for what in whats {
        // A thing can be shown at a moment that the clip leaves out.
        let moment = match what {
            What::Face(moment) => moment.map(|(.., n)| n),
            What::Thing(_, n) => Some(*n),
        };
        let wide = moment.map_or(own, |n| {
            let (first, end) = span(n, n + 1);
            (first.min(own.0), end.max(own.1))
        });
        let camera = if wide == own { camera.clone() } else { kept(at, wide, "camera", || self::camera(at, wide))? };
        let places: Arc<Vec<Place>> = kept(at, wide, &format!("{what:?}"), || match what {
            What::Face(moment) => faces(at, wide, &camera, *moment),
            What::Thing(area, n) => thing(at, wide, *area, *n),
        })?;
        all.push(cut_out(&places, at.first - wide.0, at.count));
    }
    let mut steps = cut_out(&camera, at.first - own.0, at.count);
    if let Some(first) = steps.first_mut() {
        *first = None;
    }
    Ok((steps, all))
}

/// Without what the file does not have. The last frame stands in for one that is missing.
fn cut_out<T: Copy>(all: &[T], first: usize, count: usize) -> Vec<T> {
    (first..first + count).filter_map(|n| all.get(n).or(all.last()).copied()).collect()
}

/// From memory, from the cache of the project, or made now. Two that ask for the same wait for one answer.
fn kept<T>(at: &Stretch, (first, end): (usize, usize), what: &str, make: impl FnOnce() -> Result<Vec<T>>) -> Result<Arc<Vec<T>>>
where
    T: Serialize + for<'de> Deserialize<'de> + Send + Sync + 'static,
{
    type Slot = Arc<Mutex<Option<Arc<dyn std::any::Any + Send + Sync>>>>;
    static KNOWN: LazyLock<Mutex<HashMap<PathBuf, Slot>>> = LazyLock::new(Mutex::default);
    let key = format!("{RECIPE} {} {} {first} {end} {what}", at.hash, at.fps);
    let file = at.dir.join(FOLDER).join(format!("{}.json", &blake3::hash(key.as_bytes()).to_hex()[..32]));
    let slot = KNOWN.lock().unwrap().entry(file.clone()).or_default().clone();
    let mut slot = slot.lock().unwrap_or_else(|broken| broken.into_inner());
    if let Some(known) = slot.clone().and_then(|known| known.downcast::<Vec<T>>().ok()) {
        return Ok(known);
    }
    let read = std::fs::read(&file).ok().and_then(|text| serde_json::from_slice::<Vec<T>>(&text).ok());
    let found = match read {
        Some(found) => {
            system::touch(&file);
            found
        }
        None => {
            let found = make()?;
            let folder = file.parent().context("a file has a folder")?;
            std::fs::create_dir_all(folder).with_context(|| folder.display().to_string())?;
            let part = crate::project::media::part_of(&file, "");
            // Without it the video is looked at again next time.
            let _ = std::fs::write(&part, serde_json::to_vec(&found)?).and_then(|()| system::settle(&part, &file));
            found
        }
    };
    let found = Arc::new(found);
    *slot = Some(found.clone());
    Ok(found)
}

// ---------- Frames

/// How the values of an HDR clip are read, and what is still to be done to its colours. `None` for every other.
type Light = Option<(Matrix, Option<hdr::Look>)>;

struct Frames {
    child: Child,
    pipe: ChildStdout,
    size: (usize, usize),
    light: Light,
}

/// The size at which a video is looked at.
fn small(media: &Media) -> (usize, usize) {
    let (w, h) = (media.w as f64 * media.sar, media.h as f64);
    let share = (SIDE as f64 / w.max(h)).min(1.0);
    let even = |side: f64| ((side * share / 2.0).round() as usize).max(1) * 2;
    (even(w), even(h))
}

impl Frames {
    fn open(at: &Stretch, first: usize, count: usize) -> Result<Frames> {
        Frames::opened(at, first, count, None)
    }

    /// Of an HDR clip with its `light` as an SDR film shows it, and else as the file has it.
    fn opened(at: &Stretch, first: usize, count: usize, light: Light) -> Result<Frames> {
        let size = small(at.media);
        let mut c = video::ffmpeg();
        c.args(crate::project::media::reading(at.media));
        c.args(["-noaccurate_seek", "-ss", &format!("{:.6}", first as f64 / at.fps), "-i"]).arg(video::literal(at.file));
        let rate = crate::project::media::rate(at.fps);
        let (before, place) = crate::project::media::colours_of(at.media);
        let filters = match light {
            Some(_) => crate::project::media::bright(at.media, size, at.fps)?,
            None => format!("{rate},{before}scale={}:{}:flags=area{place},format=bgr24", size.0, size.1),
        };
        c.args(["-map", "0:V:0", "-frames:v", &count.to_string(), "-vf", &filters, "-f", "rawvideo", "-"]);
        let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().context("ffmpeg")?;
        let pipe = child.stdout.take().context("no pipe from ffmpeg")?;
        system::widen(&pipe);
        Ok(Frames { child, pipe, size, light })
    }

    /// The frames of a video that was prepared for the film, as they are shown.
    fn prepared(
        file: &Path,
        size: (usize, usize),
        (matrix, look): (Matrix, Option<hdr::Look>),
        fps: f64,
        first: usize,
        count: usize,
    ) -> Result<Frames> {
        let mut c = video::ffmpeg();
        if first > 0 {
            // A quarter frame early, so rounding never skips the wanted frame.
            c.arg("-ss").arg(format!("{:.6}", (first as f64 - 0.25) / fps));
        }
        let format = video::glance(file)?.pix_fmt;
        let filter = if matrix.is_hdr() { video::to_light(&format) } else { video::to_rgb(matrix, &format, "bgr24") };
        c.arg("-i").arg(file).args(["-frames:v", &count.to_string(), "-vf", &filter, "-f", "rawvideo", "-"]);
        let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().context("ffmpeg")?;
        let pipe = child.stdout.take().context("no pipe from ffmpeg")?;
        system::widen(&pipe);
        Ok(Frames { child, pipe, size, light: matrix.is_hdr().then_some((matrix, look)) })
    }

    /// Up to so many frames; fewer at the end of the file.
    fn some(&mut self, most: usize) -> Vec<Colour> {
        let (w, h) = self.size;
        let mut all = Vec::new();
        while all.len() < most {
            let mut bgr = vec![0; w * h * if self.light.is_some() { 6 } else { 3 }];
            if self.pipe.read_exact(&mut bgr).is_err() {
                break;
            }
            if let Some((matrix, look)) = self.light {
                let Some(picture) = hdr::picture(&bgr, self.size, matrix, look) else { break };
                let Some(pixels) = picture.peek_pixels() else { break };
                bgr = pixels.bytes().unwrap_or_default().chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
            }
            all.push(Colour { w, h, bgr });
        }
        all
    }
}

impl Drop for Frames {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Bytes that the grey frames of all stretches may take together, and those of one.
const REMEMBERED: usize = 384 << 20;
const LONGEST: usize = 288 << 20;

/// The frames of a stretch in grey, unless they are too many to stay in memory. Reading them takes most of the time, so somebody who
/// corrects a mark does not wait for that again.
fn remembered(at: &Stretch, (first, end): (usize, usize)) -> Result<Option<Arc<Vec<Grey>>>> {
    static KNOWN: Kept<Arc<Vec<Grey>>> = Kept::new(REMEMBERED);
    let (w, h) = small(at.media);
    let bytes = w * h * (end - first);
    if bytes > LONGEST {
        return Ok(None);
    }
    let read = || {
        let mut frames = Frames::open(at, first, end - first)?;
        let mut all = Vec::new();
        loop {
            let some = frames.some(TOGETHER);
            if some.is_empty() {
                return Ok((Arc::new(all), bytes));
            }
            all.extend(at_once(&some, Colour::grey));
        }
    };
    KNOWN.get(at.file, &format!("{} {first} {end}", at.fps), read).map(Some)
}

/// Grey frames one after the other, from a program that reads the file or from memory.
enum Greys {
    Read(Frames),
    Known(Arc<Vec<Grey>>, std::ops::Range<usize>),
}

impl Greys {
    /// `known` begins with the frame `from`.
    fn open(at: &Stretch, known: Option<&(Arc<Vec<Grey>>, usize)>, first: usize, count: usize) -> Result<Greys> {
        Ok(match known {
            Some((all, from)) => Greys::Known(all.clone(), first - from..(first + count - from).min(all.len())),
            None => Greys::Read(Frames::open(at, first, count)?),
        })
    }

    /// The pyramids of up to so many frames, each with a few of its pixels.
    fn some(&mut self, most: usize) -> Vec<(Pyramid, Vec<u8>)> {
        let of = |grey: &Grey| (Pyramid::new(grey), grey.px.iter().step_by(37).copied().collect());
        match self {
            Greys::Read(frames) => at_once(&frames.some(most), |frame| of(&frame.grey())),
            Greys::Known(all, left) => {
                let next = left.start.min(left.end)..(left.start + most).min(left.end);
                left.start = next.end;
                at_once(&all[next], of)
            }
        }
    }
}

struct Colour {
    w: usize,
    h: usize,
    bgr: Vec<u8>,
}

impl Colour {
    fn grey(&self) -> Grey {
        let light = |p: &[u8]| ((u32::from(p[0]) * 29 + u32::from(p[1]) * 150 + u32::from(p[2]) * 77 + 128) >> 8) as u8;
        Grey { w: self.w, h: self.h, px: self.bgr.chunks_exact(3).map(light).collect() }
    }

    fn half(&self) -> Colour {
        let (w, h) = (self.w / 2, self.h / 2);
        let mut bgr = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            let (above, below) = (&self.bgr[y * 2 * self.w * 3..], &self.bgr[(y * 2 + 1) * self.w * 3..]);
            for x in 0..w {
                for c in 0..3 {
                    let i = x * 6 + c;
                    let sum = u32::from(above[i]) + u32::from(above[i + 3]) + u32::from(below[i]) + u32::from(below[i + 3]);
                    bgr.push(((sum + 2) / 4) as u8);
                }
            }
        }
        Colour { w, h, bgr }
    }
}

/// The work for every item on all cores, in the order of the items.
pub(crate) fn at_once<J: Sync, T: Send>(jobs: &[J], work: impl Fn(&J) -> T + Sync) -> Vec<T> {
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get()).min(jobs.len().max(1));
    let per = jobs.len().div_ceil(cores).max(1);
    std::thread::scope(|scope| {
        let threads: Vec<_> = jobs.chunks(per).map(|some| scope.spawn(|| some.iter().map(&work).collect::<Vec<T>>())).collect();
        threads.into_iter().flat_map(|thread| thread.join().expect("looking does not panic")).collect()
    })
}

// ---------- The camera

fn camera(at: &Stretch, (first, end): (usize, usize)) -> Result<Vec<Step>> {
    camera_in(at, Greys::open(at, None, first, end - first)?, first)
}

fn camera_in(at: &Stretch, mut frames: Greys, first: usize) -> Result<Vec<Step>> {
    let high = small(at.media).1 as f64;
    let mut steps: Vec<Step> = Vec::new();
    let mut last: Option<(Pyramid, Vec<u8>)> = None;
    loop {
        let mut pyramids = frames.some(TOGETHER);
        if pyramids.is_empty() {
            break;
        }
        let pairs: Vec<(Option<&(Pyramid, Vec<u8>)>, &(Pyramid, Vec<u8>))> =
            (0..pyramids.len()).map(|n| (if n == 0 { last.as_ref() } else { pyramids.get(n - 1) }, &pyramids[n])).collect();
        steps.extend(at_once(&pairs, |(before, after)| {
            let before = (*before)?;
            let (shift, sure) = motion::camera(&before.0, &after.0);
            if sure >= TRUST {
                return Some(step(shift, high));
            }
            // A black or empty picture that goes on is no cut, and a thing before an empty wall says nothing about the camera.
            let apart: u32 = before.1.iter().zip(&after.1).map(|(a, b)| u32::from(a.abs_diff(*b))).sum();
            (sure > 0.0 || apart < CUT * after.1.len() as u32).then(|| step(Shift::IDENTITY, high))
        }));
        last = pyramids.pop();
    }
    ensure!(!steps.is_empty(), "no picture could be read from {} s on", first as f64 / at.fps);
    Ok(steps)
}

fn step(shift: Shift, high: f64) -> [f64; 4] {
    [shift.a.into(), shift.b.into(), f64::from(shift.x) / high, f64::from(shift.y) / high]
}

// ---------- A thing

fn thing(at: &Stretch, (first, end): (usize, usize), area: [f64; 4], n: usize) -> Result<Vec<Place>> {
    let (w, h) = small(at.media);
    let (w, h) = (w as f64, h as f64);
    let area = [area[0] * w, area[1] * h, area[2] * w, area[3] * h].map(|side| side as f32);
    // The first pixel lies at 0, so the middle of a box is half a pixel before that of its edges.
    let middle = (area[0] + area[2] / 2.0 - 0.5, area[1] + area[3] / 2.0 - 0.5);
    let place = |shift: Shift, is_seen: bool| {
        let [x, y] = shift.apply([middle.0, middle.1]);
        Place {
            x: (f64::from(x) + 0.5) / h,
            y: (f64::from(y) + 0.5) / h,
            h: f64::from(area[3] * shift.scale()) / h,
            turn: shift.angle().into(),
            is_seen,
        }
    };
    let mut frames = Frames::open(at, n, end - n)?;
    let mut some = frames.some(TOGETHER);
    ensure!(!some.is_empty(), "the file has no picture at {} s", n as f64 / at.fps);
    let look = Pyramid::new(&some[0].grey());
    let mut tracker = Tracker::new(&look, area);
    let mut after = Vec::new();
    while !some.is_empty() {
        for pyramid in at_once(&some, |frame| Pyramid::new(&frame.grey())) {
            let seen = tracker.next(&pyramid);
            after.push(place(seen.place, !seen.is_lost));
        }
        some = frames.some(TOGETHER);
    }
    // Backwards a piece at a time, because a video can only be read forwards.
    let mut tracker = Tracker::new(&look, area);
    let mut before = Vec::new();
    let mut to = n;
    while to > first {
        let from = to.saturating_sub(TOGETHER).max(first);
        let some = Frames::open(at, from, to - from)?.some(to - from);
        for pyramid in at_once(&some, |frame| Pyramid::new(&frame.grey())).iter().rev() {
            let seen = tracker.next(pyramid);
            before.push(place(seen.place, !seen.is_lost));
        }
        to = from;
    }
    before.reverse();
    before.extend(after);
    Ok(before)
}

// ---------- The background

/// The move of the background from frame `n` to every frame, with its way in shares of the picture's height. None where nobody can
/// know, as on the other side of a cut. `area` (x, y, width and height, in shares of frame `n`) is the part of it to go by.
pub fn room(at: &Stretch, n: usize, area: Option<[f64; 4]>) -> Result<Vec<Step>> {
    let end = at.first + at.count;
    let per = (STEP * at.fps).round().max(1.0) as usize;
    let (first, end) = (at.first.min(n) / per * per, end.max(n + 1).div_ceil(per) * per);
    let found = kept(at, (first, end), &format!("room 1 {n} {area:?}"), || {
        let known = remembered(at, (first, end))?.map(|all| (all, first));
        let pictures = |range: std::ops::Range<usize>| -> Result<Vec<Pyramid>> {
            let some = Greys::open(at, known.as_ref(), first + range.start, range.len())?.some(range.len());
            ensure!(!some.is_empty() || range.start > n - first, "the file has no picture at {} s", (first + range.start) as f64 / at.fps);
            Ok(some.into_iter().map(|(pyramid, _)| pyramid).collect())
        };
        let (w, h) = small(at.media);
        let (w, h) = (w as f64, h as f64);
        let area = area.map(|[x, y, wide, tall]| [x * w, y * h, wide * w, tall * h]);
        let moves = room::room(end - first, n - first, area, TOGETHER, pictures, |pairs, work| at_once(pairs, work))?;
        Ok(moves.into_iter().map(|move_| move_.map(|[a, b, x, y]| [a, b, x / h, y / h])).collect())
    })?;
    Ok(cut_out(&found, at.first - first, at.count))
}

// ---------- A flat surface

/// Where the corners of a surface are, in shares of the picture's width and height. None where nobody can know.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub corners: Option<Quad>,
    /// Whether it was seen there, or is only thought to be there.
    pub is_seen: bool,
}

/// Where the surface with these corners at frame `n` is in every frame, and how the camera moved to it from the one before.
pub fn surface(at: &Stretch, corners: Quad, n: usize) -> Result<Vec<Spot>> {
    let end = at.first + at.count;
    let per = (STEP * at.fps).round().max(1.0) as usize;
    let (first, end) = (at.first.min(n) / per * per, end.max(n + 1).div_ceil(per) * per);
    // Only read if one of the two is not known yet.
    let known = || anyhow::Ok(remembered(at, (first, end))?.map(|all| (all, first)));
    let camera: Arc<Vec<Step>> =
        kept(at, (first, end), "camera", || camera_in(at, Greys::open(at, known()?.as_ref(), first, end - first)?, first))?;
    let spots = kept(at, (first, end), &format!("surface 1 {corners:?} {n}"), || {
        let mut spots = followed(at, known()?.as_ref(), (first, end), corners, n)?;
        let (w, h) = small(at.media);
        bridge(&mut spots, &camera, w as f64 / h as f64);
        Ok(spots)
    })?;
    Ok(cut_out(&spots, at.first - first, at.count))
}

fn followed(
    at: &Stretch,
    known: Option<&(Arc<Vec<Grey>>, usize)>,
    (first, end): (usize, usize),
    corners: Quad,
    n: usize,
) -> Result<Vec<Spot>> {
    let (w, h) = small(at.media);
    let size = [w as f64, h as f64];
    // The first pixel lies at 0, so what is told from the edge is half a pixel more.
    let own = corners.map(|corner| [0, 1].map(|i| corner[i] * size[i] - 0.5));
    let spot = |seen: surface::Seen| Spot {
        corners: Some(seen.corners.map(|corner| [0, 1].map(|i| (corner[i] + 0.5) / size[i]))),
        is_seen: !seen.is_lost,
    };
    let mut frames = Greys::open(at, known, n, end - n)?;
    let mut some = frames.some(TOGETHER);
    ensure!(!some.is_empty(), "the file has no picture at {} s", n as f64 / at.fps);
    let look = some[0].0.clone();
    let start = || surface::Surface::new(&look, own).context("the corners of the surface lie on a line, or are too close to each other");
    let (mut forwards, mut backwards) = (start()?, start()?);
    let (mut after, mut before) = (Vec::new(), Vec::new());
    let mut is_marked = true;
    while !some.is_empty() {
        for (pyramid, _) in &some {
            if std::mem::take(&mut is_marked) {
                after.push(Spot { corners: Some(corners), is_seen: true });
            } else {
                after.push(spot(forwards.next(pyramid)));
            }
        }
        some = frames.some(TOGETHER);
    }
    // Backwards a piece at a time, as for a thing.
    let mut to = n;
    while to > first {
        let from = to.saturating_sub(TOGETHER).max(first);
        let some = Greys::open(at, known, from, to - from)?.some(to - from);
        for (pyramid, _) in some.iter().rev() {
            before.push(spot(backwards.next(pyramid)));
        }
        to = from;
    }
    before.reverse();
    before.extend(after);
    Ok(before)
}

/// Where a surface is that is not seen for a while: it goes along with the camera from where it was seen last, and to where it is seen
/// next. `aspect` is the width of the picture over its height.
fn bridge(spots: &mut [Spot], camera: &[Step], aspect: f64) {
    let is_cut = |n: usize| camera.get(n).is_none_or(Option::is_none);
    let along = |corners: Quad, [a, b, x, y]: [f64; 4]| {
        corners.map(|[cx, cy]| {
            let cx = cx * aspect;
            [(a * cx - b * cy + x) / aspect, b * cx + a * cy + y]
        })
    };
    let back = |[a, b, x, y]: [f64; 4]| {
        let size = (a * a + b * b).max(1e-9);
        let (a, b) = (a / size, -b / size);
        [a, b, b * y - a * x, -b * x - a * y]
    };
    let mut n = 0;
    while n < spots.len() {
        if spots[n].is_seen {
            n += 1;
            continue;
        }
        let end = (n..spots.len()).find(|i| spots[*i].is_seen).unwrap_or(spots.len());
        let (mut ahead, mut behind): (Vec<Option<Quad>>, Vec<Option<Quad>>) = (vec![None; end - n], vec![None; end - n]);
        let mut last = n.checked_sub(1).and_then(|i| spots[i].corners);
        for i in n..end {
            last = last.filter(|_| !is_cut(i)).zip(camera.get(i).copied().flatten()).map(|(corners, step)| along(corners, step));
            ahead[i - n] = last;
        }
        let mut next = spots.get(end).and_then(|spot| spot.corners);
        for i in (n..end).rev() {
            next =
                next.filter(|_| !is_cut(i + 1)).zip(camera.get(i + 1).copied().flatten()).map(|(corners, step)| along(corners, back(step)));
            behind[i - n] = next;
        }
        for i in n..end {
            let share = (i - n + 1) as f64 / (end - n + 1) as f64;
            spots[i].corners = match (ahead[i - n], behind[i - n]) {
                (Some(a), Some(b)) => Some(std::array::from_fn(|c| [0, 1].map(|k| a[c][k] + (b[c][k] - a[c][k]) * share))),
                (one, other) => one.or(other),
            };
        }
        n = end;
    }
}

// ---------- Faces

/// A face as it moves through a shot of the recording: frames and what was found there.
struct Walk {
    seen: Vec<(usize, Face)>,
}

impl Walk {
    fn first(&self) -> usize {
        self.seen[0].0
    }

    fn last(&self) -> usize {
        self.seen[self.seen.len() - 1].0
    }

    /// How much of it is seen: large and long counts.
    fn weight(&self) -> f32 {
        self.seen.iter().map(|(_, face)| face.score * face.h).sum()
    }

    fn sure(&self) -> f32 {
        self.seen.iter().map(|(_, face)| face.score).sum::<f32>() / self.seen.len() as f32
    }

    fn overlaps(&self, other: &Walk) -> bool {
        self.first() <= other.last() && other.first() <= self.last()
    }
}

fn middle(face: &Face) -> (f32, f32) {
    // The marks lie more calmly than the edges of the box.
    let sum = face.marks.iter().fold((0.0, 0.0), |sum, mark| (sum.0 + mark.0, sum.1 + mark.1));
    (sum.0 / 5.0, sum.1 / 5.0)
}

/// How far the eyes are from lying level.
fn tilt(face: &Face) -> f32 {
    let [(ax, ay), (bx, by), ..] = face.marks;
    // Seen from the side the eyes lie over each other, and say nothing.
    if (bx - ax) < face.w * 0.18 {
        return 0.0;
    }
    (by - ay).atan2(bx - ax)
}

/// Faces in a picture, in its pixels.
fn found(finder: &mut Finder, picture: &Colour) -> Vec<Face> {
    let half = picture.half();
    let mut faces = finder.find(&Picture { w: half.w, h: half.h, bgr: &half.bgr }, SURE);
    for face in &mut faces {
        [&mut face.x, &mut face.y, &mut face.w, &mut face.h].into_iter().for_each(|n| *n *= 2.0);
        face.marks.iter_mut().for_each(|mark| *mark = (mark.0 * 2.0, mark.1 * 2.0));
    }
    if faces.is_empty() {
        faces = finder.find(&Picture { w: picture.w, h: picture.h, bgr: &picture.bgr }, SURE);
    }
    faces
}

fn faces(at: &Stretch, (first, end): (usize, usize), camera: &[Step], moment: Option<(f64, f64, usize)>) -> Result<Vec<Place>> {
    let every = (at.fps / LOOKS).round().max(1.0) as usize;
    let is_looked_at =
        |n: usize| n % every == 0 || moment.is_some_and(|(.., at)| at == first + n) || camera.get(n).is_some_and(Option::is_none);
    let mut frames = Frames::open(at, first, end - first)?;
    let (w, h) = (frames.size.0 as f32, frames.size.1 as f32);
    let mut walks: Vec<Walk> = Vec::new();
    let mut n = 0;
    loop {
        let some = frames.some(TOGETHER);
        if some.is_empty() {
            break;
        }
        let looked: Vec<(usize, &Colour)> =
            some.iter().enumerate().map(|(i, frame)| (n + i, frame)).filter(|(n, _)| is_looked_at(*n)).collect();
        let faces = at_once(&looked, |(_, frame)| FINDER.with_borrow_mut(|finder| found(finder, frame)));
        for ((n, _), faces) in looked.iter().zip(faces) {
            join(&mut walks, *n, faces, camera, at.fps);
        }
        n += some.len();
    }
    let chosen = choose(walks, moment.map(|(x, y, at)| (x as f32 * w, y as f32 * h, at.saturating_sub(first))), at.fps);
    let anchors: Vec<(usize, Face)> = chosen.into_iter().flat_map(|walk| walk.seen).collect();
    let links = links(at, (first, end), &anchors, camera)?;
    Ok(fused(n, &anchors, &links, camera, h.into(), at.fps))
}

thread_local! {
    static FINDER: std::cell::RefCell<Finder> = std::cell::RefCell::new(Finder::new());
}

/// Adds the faces of a frame to those that were near before.
fn join(walks: &mut Vec<Walk>, n: usize, mut faces: Vec<Face>, camera: &[Step], fps: f64) {
    let patience = (fps * 0.7).ceil() as usize;
    for walk in walks.iter_mut() {
        let (last, old) = walk.seen.last().expect("a walk has a face");
        let is_near = n > *last && n - last <= patience && !(last + 1..=n).any(|n| camera.get(n).is_some_and(Option::is_none));
        if !is_near {
            continue;
        }
        let (x, y) = middle(old);
        let far = |face: &Face| {
            let (ax, ay) = middle(face);
            (ax - x).hypot(ay - y) / old.h.max(1.0) + (face.h / old.h.max(1.0)).ln().abs()
        };
        let nearest = (0..faces.len()).min_by(|a, b| far(&faces[*a]).total_cmp(&far(&faces[*b])));
        if let Some(i) = nearest.filter(|i| far(&faces[*i]) < 0.9) {
            let face = faces.swap_remove(i);
            walk.seen.push((n, face));
        }
    }
    walks.extend(faces.into_iter().map(|face| Walk { seen: vec![(n, face)] }));
}

/// The face that is meant, and where it is not there the next best one that does not show together with it.
fn choose(mut walks: Vec<Walk>, moment: Option<(f32, f32, usize)>, fps: f64) -> Vec<Walk> {
    let surest = walks.iter().filter(|walk| walk.seen.len() > 2).map(Walk::sure).fold(0.0, f32::max);
    if moment.is_none() {
        walks.retain(|walk| walk.sure() >= surest - DOUBT);
    }
    walks.sort_by(|a, b| b.weight().total_cmp(&a.weight()));
    let mut chosen: Vec<Walk> = Vec::new();
    if let Some((x, y, at)) = moment {
        let far = |walk: &Walk| {
            let (n, face) = walk.seen.iter().min_by_key(|(n, _)| n.abs_diff(at)).expect("a walk has a face");
            let (ax, ay) = (face.x + face.w / 2.0, face.y + face.h / 2.0);
            (ax - x).hypot(ay - y) + n.abs_diff(at) as f32 / fps as f32 * 200.0
        };
        if let Some(i) = (0..walks.len()).min_by(|a, b| far(&walks[*a]).total_cmp(&far(&walks[*b]))) {
            chosen.push(walks.remove(i));
        }
    }
    for walk in walks {
        // A face for one moment is rather a mistake.
        let is_long = walk.seen.len() > 2 || chosen.is_empty();
        if is_long && !chosen.iter().any(|other| other.overlaps(&walk)) {
            chosen.push(walk);
        }
    }
    chosen.sort_by_key(Walk::first);
    chosen
}

/// How the face moves from one frame to the next, by its points: the middle, the logarithm of the size, and the turn.
fn links(at: &Stretch, (first, end): (usize, usize), anchors: &[(usize, Face)], camera: &[Step]) -> Result<Vec<Option<[f64; 4]>>> {
    let mut links = vec![None; end - first];
    let Some((begin, _)) = anchors.first() else { return Ok(links) };
    let mut frames = Frames::open(at, first + begin, end - first - begin)?;
    let mut n = *begin;
    let mut following: Option<(Tracker, (f32, f32), [f64; 4])> = None;
    let mut next = anchors.iter().peekable();
    loop {
        let some = frames.some(TOGETHER);
        if some.is_empty() {
            return Ok(links);
        }
        for pyramid in at_once(&some, |frame| Pyramid::new(&frame.grey())) {
            let mut anchor = None;
            while let Some((_, face)) = next.next_if(|(at, _)| *at <= n) {
                anchor = Some(face);
            }
            if camera.get(n).is_some_and(Option::is_none) {
                following = None;
            }
            if let Some((tracker, middle, last)) = &mut following {
                let seen = tracker.next(&pyramid);
                let [x, y] = seen.place.apply([middle.0, middle.1]);
                let now = [x.into(), y.into(), f64::from(seen.place.scale().max(1e-6)).ln(), seen.place.angle().into()];
                // A face that was found somewhere else means that something else was followed.
                let is_right = anchor.is_none_or(|face| {
                    let (ax, ay) = self::middle(face);
                    (ax - x).hypot(ay - y) < face.h * 0.35
                });
                if seen.is_lost || !is_right {
                    following = None;
                } else {
                    links[n] = Some(std::array::from_fn(|i| now[i] - last[i]));
                    *last = now;
                }
            }
            if let Some(face) = anchor.filter(|_| following.is_none()) {
                let (x, y) = self::middle(face);
                let tracker = Tracker::new(&pyramid, [face.x, face.y, face.w, face.h]);
                following = Some((tracker, (x, y), [x.into(), y.into(), 0.0, 0.0]));
            }
            n += 1;
        }
    }
}

/// The way that agrees best with where the face was found and with how it moved between: what is found shakes but does not drift, and
/// what is followed drifts but does not shake.
fn fused(count: usize, anchors: &[(usize, Face)], links: &[Option<[f64; 4]>], camera: &[Step], high: f64, fps: f64) -> Vec<Place> {
    let mut places = vec![Place { x: 0.0, y: 0.0, h: 0.0, turn: 0.0, is_seen: false }; count];
    if anchors.is_empty() {
        return places;
    }
    let size = anchors.iter().map(|(_, face)| f64::from(face.h)).sum::<f64>() / anchors.len() as f64;
    let mut cuts: Vec<usize> = (1..count).filter(|n| camera.get(*n).is_some_and(Option::is_none)).collect();
    cuts.insert(0, 0);
    cuts.push(count);
    let mut last: Option<[f64; 4]> = None;
    for ends in cuts.windows(2) {
        let (first, end) = (ends[0], ends[1]);
        let own: Vec<(usize, [f64; 4])> = anchors
            .iter()
            .filter(|(n, _)| (first..end).contains(n))
            .map(|(n, face)| {
                let (x, y) = middle(face);
                (n - first, [x.into(), y.into(), f64::from(face.h.max(1.0)).ln(), tilt(face).into()])
            })
            .collect();
        let ways: Vec<Vec<f64>> = (0..4)
            .map(|i| {
                // How far off a found face usually is, and a step of a followed one; without a step it may go anywhere slowly.
                let (off, slip, gap) = [
                    (0.03 * size, 0.0006 * size, 0.05 * size),
                    (0.03 * size, 0.0006 * size, 0.05 * size),
                    (0.05, 0.0008, 0.02),
                    (0.05, 0.0008, 0.02),
                ][i];
                let found: Vec<(usize, f64)> = own.iter().map(|(n, all)| (*n, all[i])).collect();
                let steps: Vec<(f64, f64)> =
                    (first + 1..end).map(|n| links[n].map_or((0.0, 1.0 / (gap * gap)), |link| (link[i], 1.0 / (slip * slip)))).collect();
                best_way(end - first, &found, 1.0 / (off * off), &steps)
            })
            .collect();
        let patience = (fps * 0.4).ceil() as usize;
        for n in first..end {
            let i = n - first;
            let is_seen = links[n].is_some() || own.iter().any(|(at, _)| at.abs_diff(i) <= patience);
            // A shot without the face waits where it was before.
            let way = if own.is_empty() { last } else { Some(std::array::from_fn(|k| ways[k][i])) };
            let Some([x, y, h, turn]) = way else { continue };
            places[n] = Place { x: x / high, y: y / high, h: h.exp() / high, turn, is_seen };
            last = way;
        }
    }
    places
}

/// The values that are nearest to those that were found at some places, and whose steps are nearest to those that are known: least
/// squares, solved along the chain. What is far off is trusted less in a second round.
fn best_way(count: usize, found: &[(usize, f64)], trust: f64, steps: &[(f64, f64)]) -> Vec<f64> {
    let mut way = vec![0.0; count];
    if found.is_empty() {
        return way;
    }
    let mut trusts = vec![trust; found.len()];
    for _ in 0..3 {
        let (mut main, mut side, mut right) = (vec![1e-12; count], vec![0.0; count], vec![0.0; count]);
        for ((n, value), trust) in found.iter().zip(&trusts) {
            main[*n] += trust;
            right[*n] += trust * value;
        }
        for (n, (step, weight)) in steps.iter().enumerate() {
            main[n] += weight;
            main[n + 1] += weight;
            side[n] -= weight;
            right[n] -= weight * step;
            right[n + 1] += weight * step;
        }
        for n in 1..count {
            let share = side[n - 1] / main[n - 1];
            main[n] -= share * side[n - 1];
            right[n] -= share * right[n - 1];
        }
        way[count - 1] = right[count - 1] / main[count - 1];
        for n in (0..count - 1).rev() {
            way[n] = (right[n] - side[n] * way[n + 1]) / main[n];
        }
        for ((n, value), own) in found.iter().zip(&mut trusts) {
            let off = (way[*n] - value).abs() * trust.sqrt();
            *own = trust / (off / 1.5).max(1.0);
        }
    }
    way
}

/// The faces at one moment, in shares of the picture: x, y, width and height, and how sure it is.
pub fn faces_at(file: &Path, media: &Media, seconds: f64) -> Result<Vec<[f64; 5]>> {
    static KNOWN: Kept<Arc<Vec<[f64; 5]>>> = Kept::new(1 << 20);
    let look = || {
        let at = Stretch { dir: file, file, media, hash: "", fps: 1000.0, first: (seconds * 1000.0).round().max(0.0) as usize, count: 1 };
        let some = Frames::open(&at, at.first, 1)?.some(1);
        let picture = some.first().with_context(|| format!("there is no picture at {seconds} s"))?;
        let (w, h) = (picture.w as f64, picture.h as f64);
        let faces = FINDER.with_borrow_mut(|finder| found(finder, picture));
        let shares = |face: Face| {
            let (left, top) = (f64::from(face.x).clamp(0.0, w), f64::from(face.y).clamp(0.0, h));
            let (right, low) = (f64::from(face.x + face.w).clamp(0.0, w), f64::from(face.y + face.h).clamp(0.0, h));
            [left / w, top / h, (right - left) / w, (low - top) / h, face.score.into()].map(|n| (n * 10000.0).round() / 10000.0)
        };
        let surest = faces.iter().map(|face| face.score).fold(0.0, f32::max);
        let faces: Vec<_> = faces.into_iter().filter(|face| face.score >= surest - DOUBT).map(shares).collect();
        let size = 64 + faces.len() * 40;
        Ok((Arc::new(faces), size))
    };
    KNOWN.get(file, &format!("{seconds:.3}"), look).map(|faces| faces.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_surface_out_of_sight_goes_along_with_the_camera() {
        let square = |x: f64, y: f64| Some([[x, y], [x + 0.1, y], [x + 0.1, y + 0.2], [x, y + 0.2]]);
        let hidden = Spot { corners: square(0.9, 0.9), is_seen: false };
        let mut spots = vec![hidden; 12];
        // It moves by a hundredth of the width and by two of the height with every frame, and is seen in the frames 2, 3 and 7.
        let place = |n: usize| square(0.2 + 0.01 * n as f64, 0.1 + 0.02 * n as f64);
        [2, 3, 7].into_iter().for_each(|n| spots[n] = Spot { corners: place(n), is_seen: true });
        let mut camera: Vec<Step> = vec![Some([1.0, 0.0, 0.02, 0.02]); 12];
        camera[10] = None;
        bridge(&mut spots, &camera, 2.0);
        for n in 0..10 {
            let (own, wanted) = (spots[n].corners.unwrap(), place(n).unwrap());
            assert!(own.iter().flatten().zip(wanted.iter().flatten()).all(|(a, b)| (a - b).abs() < 1e-9), "{n}: {own:?}");
        }
        assert!(spots[10].corners.is_none() && spots[11].corners.is_none(), "after a cut nobody knows");
    }
}
