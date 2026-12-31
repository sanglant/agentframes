//! Several recordings of the same place: what is seen at some moments of each, where people are in it, and how the camera of one
//! stands to that of another.

use std::path::Path;
use std::process::Stdio;

use anyhow::{ensure, Context, Result};

use super::cut::CUTTER;
use super::motion::{self, Grey, Pyramid, Shift};
use super::{at_once, found, small, Colour, Frames, FINDER, TRUST};
use crate::system;
use crate::video::{self, Media};

/// The most moments at which people are looked for, which takes most of the time. In a short take it is every one of a few.
const LOOKS: std::ops::RangeInclusive<usize> = 6..=16;
/// From here on a pixel belongs to a person.
const STAYS: u8 = 110;
/// How far apart two answers may be, in pixels, to be about the same place.
const AGREE: f64 = 0.8;

/// Moments of a recording, small.
pub struct Take {
    frames: Vec<Colour>,
    /// The moments at which people were looked for, and where they are.
    people: Vec<(usize, Vec<u8>)>,
    /// How far down a cutout of a person reaches in each of these, below every face: about their hips.
    hips: Vec<Vec<[f32; 2]>>,
}

/// How the picture of one recording lies on that of another.
pub struct Apart {
    /// From the pixels of the second one to those of the first.
    pub shift: Shift,
    /// 0 to 1.
    pub sure: f32,
}

impl Take {
    /// `count` moments, `step` seconds apart, from this second of the file on.
    pub fn watch(file: &Path, media: &Media, from: f64, step: f64, count: usize) -> Result<Take> {
        let mut frames = Frames::sparse(file, media, from, step, count)?.some(count);
        ensure!(!frames.is_empty(), "the file has no picture at {from:.2} s");
        // At the end of a file the last frame stays.
        while frames.len() < count {
            let last = &frames[frames.len() - 1];
            let last = Colour { w: last.w, h: last.h, bgr: last.bgr.clone() };
            frames.push(last);
        }
        let looks = (count / 3).clamp(*LOOKS.start(), *LOOKS.end()).min(count);
        let moments: Vec<usize> = (0..looks).map(|i| (i * 2 + 1) * count / (2 * looks)).collect();
        let masks = at_once(&moments, |m| people(&frames[*m]));
        let (masks, hips): (Vec<_>, Vec<_>) = masks.into_iter().unzip();
        Ok(Take { people: moments.into_iter().zip(masks).collect(), hips, frames })
    }

    /// Looks for people at every moment, for a seam that moves with them.
    pub fn look_everywhere(&mut self) {
        let left: Vec<usize> = (0..self.frames.len()).filter(|m| self.people.iter().all(|(moment, _)| moment != m)).collect();
        let masks = at_once(&left, |m| people(&self.frames[*m]));
        let known = std::mem::take(&mut self.people).into_iter().zip(std::mem::take(&mut self.hips));
        let mut all: Vec<_> = known.chain(left.into_iter().zip(masks).map(|(m, (mask, hips))| ((m, mask), hips))).collect();
        all.sort_by_key(|((moment, _), _)| *moment);
        (self.people, self.hips) = all.into_iter().unzip();
    }

    pub fn size(&self) -> (usize, usize) {
        (self.frames[0].w, self.frames[0].h)
    }

    pub fn looks(&self) -> usize {
        self.people.len()
    }

    /// The moment of a look.
    pub fn moment(&self, look: usize) -> usize {
        self.people[look].0
    }

    /// The places at which a cutout of a person ends in a look.
    pub fn hips(&self, look: usize) -> &[[f32; 2]] {
        &self.hips[look]
    }

    /// The look that is nearest to a moment.
    pub fn look_at(&self, moment: usize) -> usize {
        (0..self.people.len()).min_by_key(|look| self.people[*look].0.abs_diff(moment)).unwrap_or_default()
    }

    pub fn is_person(&self, look: usize, x: f32, y: f32) -> bool {
        let (w, h) = self.size();
        let (x, y) = (x.round(), y.round());
        x >= 0.0 && y >= 0.0 && x < w as f32 && y < h as f32 && self.people[look].1[y as usize * w + x as usize] >= STAYS
    }

    /// The mean colour of an area of `wide` pixels around a place, as blue, green and red; `None` outside of the picture.
    pub fn colour(&self, moment: usize, x: f32, y: f32, wide: f32) -> Option<[f32; 3]> {
        let frame = &self.frames[moment];
        let (w, h) = (frame.w as f32, frame.h as f32);
        if !(x >= -0.5 && y >= -0.5 && x <= w - 0.5 && y <= h - 0.5) {
            return None;
        }
        let points = (wide.ceil() as usize).clamp(1, 8);
        let mut sum = [0.0; 3];
        for i in 0..points * points {
            let off = |n: usize| ((n as f32 + 0.5) / points as f32 - 0.5) * wide;
            let (x, y) = ((x + off(i % points)).clamp(0.0, w - 1.0), (y + off(i / points)).clamp(0.0, h - 1.0));
            let (left, top) = ((x as usize).min(frame.w.max(2) - 2), (y as usize).min(frame.h.max(2) - 2));
            let (fx, fy) = (x - left as f32, y - top as f32);
            for (c, sum) in sum.iter_mut().enumerate() {
                let at = |x: usize, y: usize| f32::from(frame.bgr[(y * frame.w + x) * 3 + c]);
                let row = |y: usize| at(left, y) + (at(left + 1, y) - at(left, y)) * fx;
                *sum += row(top) + (row(top + 1) - row(top)) * fy;
            }
        }
        Some(sum.map(|sum| sum / (points * points) as f32))
    }

    /// Without the people, whose places are filled from what is around them: nothing there can be taken for the background.
    fn empty(&self, look: usize) -> Grey {
        let (moment, mask) = &self.people[look];
        filled(self.frames[*moment].grey(), mask)
    }

    /// How far the camera moves in it: the longest way of a corner of the picture between two moments, in pixels, and between which.
    pub fn sway(&self) -> (f64, usize, usize) {
        let pyramids = at_once(&(0..self.looks()).collect::<Vec<_>>(), |look| Pyramid::new(&self.empty(*look)));
        let mut most = (0.0, 0, 0);
        for look in 1..pyramids.len() {
            let (shift, sure) = motion::camera(&pyramids[0], &pyramids[look]);
            let way = far(shift, Shift::IDENTITY, self.size());
            if sure >= TRUST && way > most.0 {
                most = (way, self.moment(0), self.moment(look));
            }
        }
        most
    }
}

/// How the second recording lies on the first, from several pairs of moments: the surest answer, and the mean of those that agree
/// with it. `None` where no pair has anything in common.
pub fn apart(first: &Take, second: &Take) -> Option<Apart> {
    let (a, b) = (first.size(), second.size());
    let size = (a.0.max(b.0), a.1.max(b.1));
    let ready = |take: &Take| {
        let looks: Vec<usize> = (0..take.looks()).collect();
        at_once(&looks, |look| evened(take.empty(*look), size))
    };
    let (olds, news) = (ready(first), ready(second));
    let looks = olds.len().min(news.len());
    let pairs: Vec<(usize, usize)> = (0..looks).flat_map(|i| [(i, i), (i, (i + looks / 2) % looks)]).collect();
    let answers = at_once(&pairs, |(i, j)| motion::camera(&news[*j], &olds[*i]));
    let (best, sure) = answers.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1)).filter(|(_, sure)| *sure > 0.0)?;
    let near: Vec<&(Shift, f32)> = answers.iter().filter(|(shift, sure)| *sure >= TRUST && far(*shift, best, size) < AGREE).collect();
    let all: f32 = near.iter().map(|(_, sure)| sure).sum();
    let mean = |part: fn(&Shift) -> f32| near.iter().map(|(shift, sure)| part(shift) * sure).sum::<f32>() / all;
    let shift = if near.is_empty() { best } else { Shift { a: mean(|s| s.a), b: mean(|s| s.b), x: mean(|s| s.x), y: mean(|s| s.y) } };
    Some(Apart { shift, sure })
}

/// The longest way between two places of a corner.
pub fn far(a: Shift, b: Shift, (w, h): (usize, usize)) -> f64 {
    let corners = [(0.0, 0.0), (w as f32, 0.0), (0.0, h as f32), (w as f32, h as f32)];
    let ways = corners.map(|(x, y)| {
        let (a, b) = (a.apply([x, y]), b.apply([x, y]));
        f64::from(a[0] - b[0]).hypot(f64::from(a[1] - b[1]))
    });
    ways.into_iter().fold(0.0, f64::max)
}

/// With the same mean and the same contrast in every recording, on a canvas of this size.
fn evened(grey: Grey, (w, h): (usize, usize)) -> Pyramid {
    let count = grey.px.len().max(1) as f32;
    let mean = grey.px.iter().map(|px| f32::from(*px)).sum::<f32>() / count;
    let spread = (grey.px.iter().map(|px| (f32::from(*px) - mean).powi(2)).sum::<f32>() / count).sqrt();
    let gain = (45.0 / spread.max(1.0)).min(4.0);
    let level: Vec<u8> = (0..=255u8).map(|px| ((f32::from(px) - mean) * gain + 128.0).round().clamp(0.0, 255.0) as u8).collect();
    let row = |y: usize| (0..w).map(move |x| (x.min(grey.w - 1), y.min(grey.h - 1)));
    let px = (0..h).flat_map(row).map(|(x, y)| level[usize::from(grey.px[y * grey.w + x])]).collect();
    Pyramid::new(&Grey { w, h, px })
}

/// The people in a picture: all that the small network finds, and around every face what the large one does. With them comes where
/// that ends below each face.
fn people(frame: &Colour) -> (Vec<u8>, Vec<[f32; 2]>) {
    let mut hips = Vec::new();
    let picture = frame.picture();
    let mut all = CUTTER.with_borrow_mut(|cutter| cutter.cut(&picture, None));
    let faces = FINDER.with_borrow_mut(|finder| found(finder, frame));
    let (w, h) = (frame.w as f32, frame.h as f32);
    for face in &faces {
        let (x, y) = (face.x + face.w / 2.0, face.y + face.h / 2.0);
        // From the hair to the hips, as `media::cut_out` draws it.
        let (top, low) = ((y - 1.3 * face.h).max(0.0), (y + 4.0 * face.h).min(h));
        hips.push([x, low]);
        let wide = (1.2 + 2.2 * (((low - y) / face.h - 1.0) / 1.5).clamp(0.0, 1.0)) * face.h;
        let area = [(x - wide / 2.0).max(0.0), top, wide.min(w), low - top];
        let own = CUTTER.with_borrow_mut(|cutter| cutter.cut(&picture, Some(area)));
        all.iter_mut().zip(own).for_each(|(all, own)| *all = own.max(*all));
        // The face itself is there, whatever the networks say.
        let (left, right) = (face.x.max(0.0) as usize, ((face.x + face.w).max(0.0) as usize).min(frame.w));
        for y in face.y.max(0.0) as usize..((face.y + face.h).max(0.0) as usize).min(frame.h) {
            all[y * frame.w + left..y * frame.w + right.max(left)].fill(255);
        }
    }
    (all, hips)
}

/// A picture whose masked places are filled softly from around them: every level holds the mean of what is known, and what is missing
/// is taken from the next smaller one.
fn filled(grey: Grey, mask: &[u8]) -> Grey {
    let (w, h) = (grey.w, grey.h);
    // A little more than the person, so that no edge of them stays.
    let mut wide = mask.to_vec();
    super::cut::grown(&mut wide, w, h, w.max(h) as f64 / 100.0);
    let known = wide.iter().map(|person| if *person >= STAYS / 2 { 0.0 } else { 1.0 });
    let mut levels: Vec<(usize, usize, Vec<[f32; 2]>)> =
        vec![(w, h, grey.px.iter().zip(known).map(|(px, known)| [f32::from(*px) * known, known]).collect())];
    while let Some((w, h, last)) = levels.last().filter(|(w, h, _)| *w > 1 || *h > 1) {
        let (wide, high) = (w.div_ceil(2), h.div_ceil(2));
        let mut next = vec![[0.0f32; 2]; wide * high];
        for (i, [sum, known]) in last.iter().enumerate() {
            let to = &mut next[i / w / 2 * wide + i % w / 2];
            (to[0], to[1]) = (to[0] + sum, to[1] + known);
        }
        // As a mean of its four points, so that a point which is known counts as one.
        next.iter_mut().for_each(|[sum, known]| {
            let most = known.max(1.0);
            (*sum, *known) = (*sum / most, *known / most);
        });
        levels.push((wide, high, next));
    }
    let (mut wide, _, top) = levels.pop().expect("there is a level");
    let mut below: Vec<f32> = top.iter().map(|[sum, known]| sum / known.max(1e-6)).collect();
    while let Some((w, h, level)) = levels.pop() {
        let high = below.len() / wide;
        let mut own = Vec::with_capacity(w * h);
        for (i, [sum, known]) in level.iter().enumerate() {
            // Between the points of the smaller one, or its squares would be edges.
            let place = |n: usize, most: usize| {
                let at = (n as f32 / 2.0 - 0.25).clamp(0.0, (most - 1) as f32);
                (at as usize, (at as usize + 1).min(most - 1), at.fract())
            };
            let ((left, right, fx), (top, low, fy)) = (place(i % w, wide), place(i / w, high));
            let row = |y: usize| below[y * wide + left] + (below[y * wide + right] - below[y * wide + left]) * fx;
            own.push(sum + (1.0 - known) * (row(top) + (row(low) - row(top)) * fy));
        }
        (wide, below) = (w, own);
    }
    Grey { w, h, px: below.iter().map(|px| px.round().clamp(0.0, 255.0) as u8).collect() }
}

impl Frames {
    /// Frames that are `step` seconds apart, in one pass through the file.
    fn sparse(file: &Path, media: &Media, from: f64, step: f64, count: usize) -> Result<Frames> {
        let size = small(media);
        let mut c = video::ffmpeg();
        c.args(crate::project::media::clear_decoder(media));
        c.args(["-noaccurate_seek", "-ss", &format!("{:.6}", from.max(0.0)), "-i"]).arg(video::literal(file));
        let filters = format!("{},scale={}:{}:flags=area,format=bgr24", crate::project::media::rate(1.0 / step), size.0, size.1);
        c.args(["-map", "0:V:0", "-frames:v", &count.to_string(), "-vf", &filters, "-f", "rawvideo", "-"]);
        let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().context("ffmpeg")?;
        let pipe = child.stdout.take().context("no pipe from ffmpeg")?;
        system::widen(&pipe);
        Ok(Frames { child, pipe, size })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_filled_has_no_edges() {
        let (w, h) = (200, 120);
        let light = |x: usize, y: usize| (60 + x / 2 + y / 4) as u8;
        let mut px: Vec<u8> = (0..w * h).map(|i| light(i % w, i / w)).collect();
        let mut mask = vec![0; w * h];
        for (x, y) in (40..90).flat_map(|x| (30..120).map(move |y| (x, y))) {
            (px[y * w + x], mask[y * w + x]) = (if (x + y) % 7 < 3 { 255 } else { 0 }, 255);
        }
        let done = filled(Grey { w, h, px }, &mask);
        for y in 0..h {
            let row = &done.px[y * w..][..w];
            assert!(row.windows(2).all(|two| two[0].abs_diff(two[1]) <= 6), "row {y}: {row:?}");
            assert!(row[150].abs_diff(light(150, y)) == 0 && row[65].abs_diff(light(65, y)) < 25, "row {y}: {}", row[65]);
        }
    }
}
