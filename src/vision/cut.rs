//! Takes the background out of videos and pictures: a second video says how much of every pixel stays.

use std::io::Write;
use std::path::Path;
use std::process::Stdio;

use anyhow::{ensure, Context, Result};

use super::matte::{calmed, cleaned, refined, Cutter, Picture};
use super::{at_once, Colour, Frames};
use crate::system;
use crate::video::{self, Matrix};

/// Frames that are held in memory together, and the longest side at which a thing is looked for.
const TOGETHER: usize = 12;
const SIDE: usize = 1300;

thread_local! {
    pub(super) static CUTTER: std::cell::RefCell<Cutter> = std::cell::RefCell::new(Cutter::new());
}

/// Which frames of a prepared video, and what they are.
pub struct Part<'a> {
    pub file: &'a Path,
    pub size: (usize, usize),
    pub matrix: Matrix,
    pub fps: f64,
    pub first: usize,
    pub count: usize,
    /// Pixels of the video by which the edge goes outwards.
    pub grow: f64,
}

/// Writes the part twice: with clean edges, and as light where something stays. `area` tells where the thing is in a frame, in
/// shares of the picture, or `None` where it is not seen; without `area` people stay. Returns whether anything did.
pub fn video(part: &Part, area: Option<&(dyn Fn(usize) -> Option<[f64; 4]> + Sync)>, to: [&Path; 2]) -> Result<bool> {
    let (w, h) = part.size;
    let mut frames = Frames::prepared(part.file, part.size, part.matrix, part.fps, part.first, part.count)?;
    let open = |out: &Path, format: &str| -> Result<std::process::Child> {
        let mut c = video::ffmpeg();
        c.args(["-f", "rawvideo", "-pix_fmt", format, "-s", &format!("{w}x{h}"), "-r", &part.fps.to_string(), "-i", "-"]);
        c.args(["-vf", "scale=out_color_matrix=bt709:out_range=tv:flags=accurate_rnd+full_chroma_int,format=yuv420p"]);
        c.args(["-an", "-c:v", "libx264", "-preset", "veryfast", "-crf", "12", "-g", "30", "-color_range", "tv", "-colorspace", "bt709"]);
        c.args(["-color_primaries", "bt709", "-color_trc", "bt709"]).arg(video::literal(out));
        c.stdin(Stdio::piped()).spawn().context("ffmpeg")
    };
    let mut encoders = [open(to[0], "bgr24")?, open(to[1], "gray")?];
    let mut sinks = Vec::new();
    for encoder in &mut encoders {
        let sink = encoder.stdin.take().context("no pipe to ffmpeg")?;
        system::widen(&sink);
        sinks.push(sink);
    }
    let mut last: Option<(Colour, Vec<u8>)> = None;
    let (mut n, mut has_any) = (0, false);
    let written = loop {
        let some = frames.some(TOGETHER);
        if some.is_empty() {
            break Ok(());
        }
        let jobs: Vec<(usize, &Colour)> = some.iter().enumerate().map(|(i, frame)| (n + i, frame)).collect();
        let mut looked = at_once(&jobs, |(n, frame)| {
            let small = frame.at_most(SIDE);
            let matte = match area.map(|area| area(*n)) {
                Some(None) => vec![0; small.w * small.h],
                Some(Some([x, y, w, h])) => {
                    let (sw, sh) = (small.w as f64, small.h as f64);
                    cut(&small, Some([x * sw, y * sh, w * sw, h * sh].map(|v| v as f32)))
                }
                None => cut(&small, None),
            };
            (small, matte)
        });
        for i in 0..looked.len() {
            let (before, rest) = looked.split_at_mut(i);
            let (now, matte) = &mut rest[0];
            if let Some((picture, old)) =
                before.last().map(|(picture, old)| (picture, old)).or(last.as_ref().map(|(picture, old)| (picture, old)))
            {
                calmed(matte, old, &now.picture(), &picture.picture());
            }
        }
        let pairs: Vec<(&Colour, &(Colour, Vec<u8>))> = some.iter().zip(&looked).collect();
        let made = at_once(&pairs, |(frame, (small, matte))| {
            let mut whole = refined(matte, (small.w, small.h), &frame.picture());
            grown(&mut whole, frame.w, frame.h, part.grow);
            (cleaned(&frame.picture(), &whole), whole)
        });
        has_any |= made.iter().any(|(_, matte)| !is_bare(matte));
        let sent = made.iter().try_for_each(|(colour, matte)| sinks[0].write_all(colour).and_then(|()| sinks[1].write_all(matte)));
        if let Err(e) = sent {
            break Err(e);
        }
        n += some.len();
        last = looked.pop();
    };
    drop(sinks);
    for mut encoder in encoders {
        ensure!(encoder.wait()?.success(), "ffmpeg could not write the cutout");
    }
    written.context("ffmpeg stopped reading")?;
    ensure!(n > 0, "the video has no picture there");
    Ok(has_any)
}

/// Whether nothing is left that anybody would see.
pub fn is_bare(matte: &[u8]) -> bool {
    matte.iter().filter(|stays| **stays >= 128).count() <= matte.len() / 2000
}

fn cut(small: &Colour, area: Option<[f32; 4]>) -> Vec<u8> {
    CUTTER.with_borrow_mut(|cutter| cutter.cut(&small.picture(), area))
}

/// How much of every pixel of a picture belongs to the people in it, or to the thing in an area given in pixels.
pub fn matte(picture: &Picture, area: Option<[f32; 4]>) -> Vec<u8> {
    let whole = Colour { w: picture.w, h: picture.h, bgr: picture.bgr.to_vec() };
    let small = whole.at_most(SIDE);
    let share = small.w as f32 / whole.w.max(1) as f32;
    let matte = cut(&small, area.map(|area| area.map(|side| side * share)));
    refined(&matte, (small.w, small.h), picture)
}

/// Moves the edge of a matte outwards, or inwards below 0, by up to so many pixels: the largest or smallest value around.
pub fn grown(matte: &mut [u8], w: usize, h: usize, by: f64) {
    let far = by.abs().round() as usize;
    if far == 0 || w == 0 || h == 0 {
        return;
    }
    let best = |a: u8, b: u8| if by > 0.0 { a.max(b) } else { a.min(b) };
    let row = |from: &[u8], n: usize| (n.saturating_sub(far)..(n + far + 1).min(from.len())).fold(from[n], |v, i| best(v, from[i]));
    for line in matte.chunks_exact_mut(w) {
        let old = line.to_vec();
        line.iter_mut().enumerate().for_each(|(x, v)| *v = row(&old, x));
    }
    let mut old = vec![0; h];
    for x in 0..w {
        old.iter_mut().enumerate().for_each(|(y, v)| *v = matte[y * w + x]);
        (0..h).for_each(|y| matte[y * w + x] = row(&old, y));
    }
}

impl Colour {
    pub(super) fn picture(&self) -> Picture<'_> {
        Picture { w: self.w, h: self.h, bgr: &self.bgr }
    }

    /// Halved until no side is longer than this.
    fn at_most(&self, side: usize) -> Colour {
        let mut now = Colour { w: self.w, h: self.h, bgr: self.bgr.clone() };
        while now.w.max(now.h) > side && now.w > 1 && now.h > 1 {
            now = now.half();
        }
        now
    }
}
