//! Motion between the frames of a video, in small grey pictures: the way of the camera, and the way of one thing.
//!
//! - Middles of pixels are whole numbers, so the first pixel lies at 0, 0. A picture of half the size keeps every second pixel,
//!   so a place in it is just half the place.
//! - `camera` takes good points from the whole picture, finds each of them in the next frame (Lucas-Kanade) and looks for the
//!   one move that most of them made. If the points that are left made another move together and lie around these, they are the
//!   background. What is blurred or soft is found in the smaller copies.
//! - A `Tracker` cuts its thing into blocks of 8 x 8 cells, coarse and fine, and lays all of them over the new frame at once. It
//!   compares with a look at the thing from an early frame, never with the frame before, so errors do not add up. A block
//!   that does not fit (something in front, or background in a corner of the box) does not count.
//! - Sums are kept in lanes and added in a fixed order, so all processors get the same numbers.

use std::sync::Arc;

use multiversion::multiversion;

/// A picture in grey, row after row.
#[derive(Clone, Debug, Default)]
pub struct Grey {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

/// A move with a turn and a change of size: (px, py) goes to (a*px - b*py + x, b*px + a*py + y).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shift {
    pub a: f32,
    pub b: f32,
    pub x: f32,
    pub y: f32,
}

impl Default for Shift {
    fn default() -> Shift {
        Shift::IDENTITY
    }
}

impl Shift {
    pub const IDENTITY: Shift = Shift { a: 1.0, b: 0.0, x: 0.0, y: 0.0 };

    /// This move first, `next` after it.
    pub fn then(self, next: Shift) -> Shift {
        Exact::from(self).then(Exact::from(next)).into()
    }

    /// The way back. A move that makes everything a point has none and gives `IDENTITY`.
    pub fn inverse(self) -> Shift {
        Exact::from(self).inverse().map_or(Shift::IDENTITY, Shift::from)
    }

    pub fn apply(self, [px, py]: [f32; 2]) -> [f32; 2] {
        let [x, y] = Exact::from(self).apply([px as f64, py as f64]);
        [x as f32, y as f32]
    }

    pub fn scale(self) -> f32 {
        Exact::from(self).scale() as f32
    }

    /// In radians, clockwise on the screen.
    pub fn angle(self) -> f32 {
        (self.b as f64).atan2(self.a as f64) as f32
    }
}

/// The same as a `Shift`, for the work inside.
#[derive(Clone, Copy, Debug)]
struct Exact {
    a: f64,
    b: f64,
    x: f64,
    y: f64,
}

impl From<Shift> for Exact {
    fn from(s: Shift) -> Exact {
        Exact { a: s.a as f64, b: s.b as f64, x: s.x as f64, y: s.y as f64 }
    }
}

impl From<Exact> for Shift {
    fn from(s: Exact) -> Shift {
        Shift { a: s.a as f32, b: s.b as f32, x: s.x as f32, y: s.y as f32 }
    }
}

impl Exact {
    const IDENTITY: Exact = Exact { a: 1.0, b: 0.0, x: 0.0, y: 0.0 };

    fn by(x: f64, y: f64) -> Exact {
        Exact { x, y, ..Exact::IDENTITY }
    }

    fn then(self, next: Exact) -> Exact {
        let [x, y] = next.apply([self.x, self.y]);
        Exact { a: next.a * self.a - next.b * self.b, b: next.b * self.a + next.a * self.b, x, y }
    }

    fn inverse(self) -> Option<Exact> {
        let size = self.a * self.a + self.b * self.b;
        let (a, b) = (self.a / size, -self.b / size);
        let back = Exact { a, b, x: b * self.y - a * self.x, y: -b * self.x - a * self.y };
        (size > 1e-12 && back.is_finite()).then_some(back)
    }

    #[inline(always)]
    fn apply(self, [px, py]: [f64; 2]) -> [f64; 2] {
        [self.a * px - self.b * py + self.x, self.b * px + self.a * py + self.y]
    }

    fn scale(self) -> f64 {
        (self.a * self.a + self.b * self.b).sqrt()
    }

    fn is_finite(self) -> bool {
        self.a.is_finite() && self.b.is_finite() && self.x.is_finite() && self.y.is_finite()
    }
}

/// How far each level goes on beyond its edges, with the values of the edge.
const PAD: usize = 24;
const LEVELS: usize = 7;
/// Levels hold 16 steps for each step of grey, so that nothing is lost by softening.
pub(super) const STEP: f32 = 16.0;

#[derive(Debug)]
pub(super) struct Level {
    w: usize,
    h: usize,
    long: usize,
    px: Vec<i16>,
}

/// A frame, softened a little, and smaller and smaller copies of it. Copies of this share the pixels.
#[derive(Clone, Debug)]
pub struct Pyramid {
    levels: Arc<Vec<Level>>,
}

impl Pyramid {
    /// Pixels that are missing in `grey` are black.
    pub fn new(grey: &Grey) -> Pyramid {
        let (w, h) = (grey.w.max(1), grey.h.max(1));
        let is_whole = grey.w > 0 && grey.h > 0 && grey.w.checked_mul(grey.h).is_some_and(|all| grey.px.len() >= all);
        let mut filled = Vec::new();
        if !is_whole {
            filled = grey.px.clone();
            filled.resize(w * h, 0);
        }
        let mut first = Level::new(w, h);
        soften(if is_whole { &grey.px } else { &filled }, &mut first);
        let mut levels = vec![first];
        while let Some(last) = levels.last().filter(|last| levels.len() < LEVELS && last.w.min(last.h) > 16) {
            let mut next = Level::new(last.w.div_ceil(2), last.h.div_ceil(2));
            halve(last, &mut next);
            levels.push(next);
        }
        Pyramid { levels: Arc::new(levels) }
    }

    pub(super) fn size(&self) -> [usize; 2] {
        [self.levels[0].w, self.levels[0].h]
    }

    /// The level whose pixels come nearest to `step` pixels of the frame, and how many of these one of its pixels is.
    pub(super) fn level_for(&self, step: f64) -> (&Level, f64) {
        let (mut at, mut size) = (0, 1.0);
        while at + 1 < self.levels.len() && step > size * std::f64::consts::SQRT_2 {
            (at, size) = (at + 1, size * 2.0);
        }
        (&self.levels[at], size)
    }
}

impl Level {
    fn new(w: usize, h: usize) -> Level {
        let long = w + 2 * PAD;
        Level { w, h, long, px: vec![0; long * (h + 2 * PAD)] }
    }

    /// The row with its edges. `y` counts from the first one above the picture.
    #[inline(always)]
    fn row(&self, y: usize) -> &[i16] {
        &self.px[y * self.long..][..self.long]
    }

    fn fill_edges(&mut self) {
        let (w, h, long) = (self.w, self.h, self.long);
        for row in self.px.chunks_exact_mut(long).skip(PAD).take(h) {
            let (first, last) = (row[PAD], row[PAD + w - 1]);
            row[..PAD].fill(first);
            row[PAD + w..].fill(last);
        }
        for y in 0..PAD {
            self.px.copy_within(PAD * long..(PAD + 1) * long, y * long);
            self.px.copy_within((PAD + h - 1) * long..(PAD + h) * long, (PAD + h + y) * long);
        }
    }

    /// Whether a place lies in the picture.
    #[inline(always)]
    pub(super) fn has(&self, [x, y]: [f64; 2]) -> bool {
        x >= 0.0 && y >= 0.0 && x <= (self.w - 1) as f64 && y <= (self.h - 1) as f64
    }

    /// The value between four pixels. A place far outside gets the edge.
    #[inline(always)]
    pub(super) fn at(&self, x: f32, y: f32) -> f32 {
        let x = (x + PAD as f32).max(0.0).min((self.w + 2 * PAD - 2) as f32);
        let y = (y + PAD as f32).max(0.0).min((self.h + 2 * PAD - 2) as f32);
        let (left, top) = (x as usize, y as usize);
        let (fx, fy) = (x - left as f32, y - top as f32);
        let at = top * self.long + left;
        let [a, b] = [self.px[at] as f32, self.px[at + 1] as f32];
        let [c, d] = [self.px[at + self.long] as f32, self.px[at + self.long + 1] as f32];
        let (above, below) = (a + (b - a) * fx, c + (d - c) * fx);
        above + (below - above) * fy
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn soften(from: &[u8], to: &mut Level) {
    let (w, h, long) = (to.w, to.h, to.long);
    let mut sums = vec![0i16; w + 2];
    for y in 0..h {
        let above = &from[y.saturating_sub(1) * w..][..w];
        let here = &from[y * w..][..w];
        let below = &from[(y + 1).min(h - 1) * w..][..w];
        for (((sum, a), b), c) in sums[1..].iter_mut().zip(above).zip(here).zip(below) {
            *sum = *a as i16 + 2 * *b as i16 + *c as i16;
        }
        (sums[0], sums[w + 1]) = (sums[1], sums[w]);
        let row = &mut to.px[(y + PAD) * long + PAD..][..w];
        for (((to, a), b), c) in row.iter_mut().zip(&sums).zip(&sums[1..]).zip(&sums[2..]) {
            *to = *a + 2 * *b + *c;
        }
    }
    to.fill_edges();
}

/// Weights 1 4 6 4 1 in both directions, and every second pixel of that.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn halve(from: &Level, to: &mut Level) {
    let (w, long) = (to.w, to.long);
    let mut sums = vec![0u16; from.long];
    let mut wide = vec![0u16; from.long];
    for y in 0..to.h {
        let row = |i: usize| from.row(2 * y + PAD - 2 + i);
        for ((((sum, a), b), c), (d, e)) in sums.iter_mut().zip(row(0)).zip(row(1)).zip(row(2)).zip(row(3).iter().zip(row(4))) {
            *sum = *a as u16 + *e as u16 + 4 * (*b as u16 + *d as u16) + 6 * *c as u16;
        }
        let part = |i: usize| &sums[PAD - 2 + i..];
        for ((((to, a), b), c), (d, e)) in wide[..2 * w].iter_mut().zip(part(0)).zip(part(1)).zip(part(2)).zip(part(3).iter().zip(part(4)))
        {
            *to = ((*a as u32 + *e as u32 + 4 * (*b as u32 + *d as u32) + 6 * *c as u32 + 128) >> 8) as u16;
        }
        for (to, pair) in to.px[(y + PAD) * long + PAD..][..w].iter_mut().zip(wide.as_chunks::<2>().0) {
            *to = pair[0] as i16;
        }
    }
    to.fill_edges();
}

// ---------------------------------------------------------------- the camera

const WIDE: usize = 16;
const AREA: f32 = (WIDE * WIDE) as f32;
/// How many points lie along the longer side.
const ALONG: usize = 24;
/// The weaker of the two slopes that a point needs, in steps of grey for a pixel, squared.
const SLOPE: f32 = 1.0;
/// The same for a point in a soft background, which is looked for in a smaller copy with less noise.
const SOFT: f32 = 0.1;

/// A place that can be found again.
#[derive(Clone, Copy, Debug)]
struct Point {
    at: [f32; 2],
    /// The finest level at which there is something to see.
    finest: usize,
}

/// The pixels around a point, without their mean, and their slopes.
struct Window {
    px: [[f32; WIDE]; WIDE],
    right: [[f32; WIDE]; WIDE],
    down: [[f32; WIDE]; WIDE],
    /// The sum of the squares of `px`, and the slopes times each other and times `px`.
    power: f32,
    xx: f32,
    xy: f32,
    yy: f32,
    px_x: f32,
    px_y: f32,
}

#[derive(Clone, Copy, Debug)]
struct Pair {
    from: [f64; 2],
    to: [f64; 2],
    /// How well the place is known in each direction (xx, xy, yy), at most 1: on an edge only across it.
    known: [f64; 3],
    /// Less than 1 for a point that was found in a small copy only.
    exact: f64,
}

/// The move of the background from one frame to the next, and how sure it is, from 0 to 1. A thing before an empty wall is taken for
/// the background, but with little certainty. Where there is nothing to go by (a cut, a black or empty frame), it is `IDENTITY`
/// with 0.
pub fn camera(before: &Pyramid, after: &Pyramid) -> (Shift, f32) {
    const NOTHING: (Shift, f32) = (Shift::IDENTITY, 0.0);
    if before.size() != after.size() {
        return NOTHING;
    }
    let starts = wide_moves(before, after);
    // What is blurred by a fast move, or has soft shades only, is seen better in the smaller copies.
    let mut best = None;
    for finest in 0..before.levels.len().min(4) {
        let found = camera_at(before, after, &starts, finest);
        if let Some((shift, sure)) = found.filter(|found| best.is_none_or(|best: (Exact, f64)| found.1 > best.1)) {
            best = Some((shift, sure));
            if sure > 0.5 {
                break;
            }
        }
    }
    let Some((found, sure)) = best else { return NOTHING };
    let [w, h] = before.size();
    // A picture that stands still has no move at all, rather than a ten thousandth of a pixel.
    let is_still = [[0.0, 0.0], [w as f64, h as f64]].into_iter().all(|[x, y]| {
        let [to_x, to_y] = found.apply([x, y]);
        (to_x - x).abs().max((to_y - y).abs()) < 1e-4
    });
    (if is_still { Shift::IDENTITY } else { found.into() }, sure as f32)
}

/// The move as the levels from the smallest copy to `finest` show it.
fn camera_at(before: &Pyramid, after: &Pyramid, starts: &[[f32; 2]], finest: usize) -> Option<(Exact, f64)> {
    let mut points = good_points(before, finest, SLOPE, 1.0, 0.001);
    let sharp = points.len();
    if finest == 0 && before.levels.len() > 2 {
        // Behind something sharp there is often a background out of focus. Without points there, the camera would seem to move
        // with the thing in front.
        let [w, h] = before.size();
        let near = w.max(h) as f32 / ALONG as f32 * 0.9;
        for soft in good_points(before, 2, SOFT, 0.5, 0.001) {
            if points[..sharp].iter().all(|point| (point.at[0] - soft.at[0]).abs().max((point.at[1] - soft.at[1]).abs()) > near) {
                points.push(soft);
            }
        }
    }
    if points.len() < 6 {
        return None;
    }
    let mut pairs = Vec::with_capacity(points.len());
    let gone = follow(before, after, &points, starts, &mut pairs);
    let [w, h] = before.size();
    // Large soft shades have to say the same all over the picture, or they are only one thing in front of nothing.
    let is_wide = |i: usize, size: usize| {
        let (low, high) = pairs.iter().fold((f64::MAX, f64::MIN), |ends, pair| (ends.0.min(pair.from[i]), ends.1.max(pair.from[i])));
        finest == 0 || high - low > size as f64 * 0.5
    };
    if pairs.len() < 6 || !is_wide(0, w) || !is_wide(1, h) {
        return None;
    }
    let mut most = points.len() - gone;
    let mut common = common_move(&pairs, w.max(h) as f64, (1 << finest) as f64)?;
    if finest == 0 {
        if let Some((back, rest)) = behind(&pairs, &common, w.max(h) as f64) {
            (common, most) = (back, rest);
        }
    }
    let Common { shift: found, near, tight } = common;
    let share = near as f64 / most as f64;
    let sure = ((share - 0.15) / 0.35).clamp(0.0, 1.0) * (near as f64 / 16.0).min(1.0);
    // Points in one place only may lie on a thing before an empty wall.
    let own: Vec<Pair> = pairs.iter().filter(|pair| off(pair, found) < tight).copied().collect();
    let wide = (spread(&own) / ((w * h) as f64 / 12.0 * 0.25)).clamp(0.05, 1.0);
    // Soft shades can also come from the encoder, so they have to agree well.
    let least = if finest > 0 || sharp < 16 { 0.45 } else { 0.0 };
    (near >= 6 && sure > least && found.is_finite()).then_some((found, sure * wide))
}

/// The move of what hangs still in the room, from one frame to another that may be much later, and how sure it is. Only clear
/// corners and edges count: in the smooth parts of a dark recording the encoder leaves noise that stands still while the camera
/// moves. `area` (x, y, width and height in `before`) leaves out everything else, such as a person who fills the picture.
pub(super) fn background(before: &Pyramid, after: &Pyramid, area: Option<[f64; 4]>) -> (Shift, f32) {
    const NOTHING: (Shift, f32) = (Shift::IDENTITY, 0.0);
    let is_in = |point: &Point| {
        area.is_none_or(|[x, y, w, h]| {
            let [px, py] = point.at.map(f64::from);
            px >= x && py >= y && px <= x + w && py <= y + h
        })
    };
    let points: Vec<Point> = good_points(before, 0, SLOPE, 1.0, 0.02).into_iter().filter(is_in).collect();
    if points.len() < 8 {
        return NOTHING;
    }
    let mut pairs = Vec::with_capacity(points.len());
    let gone = follow(before, after, &points, &wide_moves(before, after), &mut pairs);
    if pairs.len() < 8 {
        return NOTHING;
    }
    let [w, h] = before.size();
    let long = w.max(h) as f64;
    let Some(mut common) = common_move(&pairs, long, 1.0) else { return NOTHING };
    let mut most = points.len() - gone;
    if let Some((back, rest)) = area.is_none().then(|| behind(&pairs, &common, long)).flatten() {
        (common, most) = (back, rest);
    }
    let Common { shift, near, .. } = common;
    let sure = ((near as f64 / most as f64 - 0.15) / 0.35).clamp(0.0, 1.0) * (near as f64 / 16.0).min(1.0);
    if near < 8 || !shift.is_finite() || !(0.5..2.0).contains(&shift.scale()) {
        return NOTHING;
    }
    (shift.into(), sure as f32)
}

/// Corners and spots, at most one in each field of a grid (Shi-Tomasi). `share` of the clearest one is what each needs at least.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn good_points(frame: &Pyramid, finest: usize, slope: f32, edges: f32, share: f32) -> Vec<Point> {
    const AROUND: usize = 3;
    let at = finest.max(usize::from(frame.levels.len() > 2));
    let level = &frame.levels[at];
    let (w, h) = (level.w, level.h);
    let field = w.max(h).div_ceil(ALONG).max(6);
    let (cols, rows) = (w.div_ceil(field), h.div_ceil(field));
    let mut best = vec![(0.0f32, 0usize, 0usize); cols * rows];

    // Slopes of the rows around the one that is looked at, and their sums, all as whole numbers.
    let wide = w + 2 * AROUND;
    let tall = 2 * AROUND + 1;
    let mut kept = vec![[0i32; 3]; 0];
    kept.resize(wide * tall, [0; 3]);
    let mut sums = vec![[0i32; 3]; wide];
    let mut row_of = |y: usize, sums: &mut [[i32; 3]]| {
        let y_in = y + PAD - AROUND;
        let (above, here, below) = (level.row(y_in - 1), level.row(y_in), level.row(y_in + 1));
        let start = PAD - AROUND;
        let (left, right) = (&here[start - 1..][..wide], &here[start + 1..][..wide]);
        let (above, below) = (&above[start..][..wide], &below[start..][..wide]);
        let old = &mut kept[y % tall * wide..][..wide];
        for x in 0..wide {
            let dx = (right[x] as i32 - left[x] as i32) >> 1;
            let dy = (below[x] as i32 - above[x] as i32) >> 1;
            let new = [dx * dx, dx * dy, dy * dy];
            for i in 0..3 {
                sums[x][i] += new[i] - old[x][i];
            }
            old[x] = new;
        }
    };
    for y in 0..2 * AROUND {
        row_of(y, &mut sums);
    }
    let mut strength = vec![0.0f32; w];
    let edge = if w.min(h) >= 64 { 5 } else { 0 };
    for y in 0..h {
        row_of(y + 2 * AROUND, &mut sums);
        if y < edge || y + edge >= h {
            continue;
        }
        for (x, strength) in strength.iter_mut().enumerate() {
            let near: &[[i32; 3]; 2 * AROUND + 1] = sums[x..].first_chunk().expect("sums go on beyond the row");
            let mut all = [0i32; 3];
            for one in near {
                for i in 0..3 {
                    all[i] += one[i];
                }
            }
            let [xx, xy, yy] = all.map(|sum| sum as f32);
            let half = (xx - yy) * 0.5;
            *strength = (xx + yy) * 0.5 - (half * half + xy * xy).sqrt() * edges;
        }
        let best = &mut best[y / field * cols..][..cols];
        for x in edge..w.saturating_sub(edge) {
            if strength[x] > best[x / field].0 {
                best[x / field] = (strength[x], x, y);
            }
        }
    }
    let top = best.iter().fold(0.0f32, |top, point| top.max(point.0));
    let least = (slope * STEP * STEP * (tall * tall) as f32).max(top * share);
    let (size, between) = ((1 << at) as f32, (1 << finest) as f32 * 0.5);
    // Between the pixels of the finest level, where the middle of a window of 16 lies.
    let place = |x: usize, y: usize| [x as f32 * size + between, y as f32 * size + between];
    best.iter().filter(|best| best.0 >= least).map(|&(_, x, y)| Point { at: place(x, y), finest }).collect()
}

/// Moves of the whole picture that may be the right one, from very small copies: none, and the best three.
fn wide_moves(before: &Pyramid, after: &Pyramid) -> Vec<[f32; 2]> {
    let mut moves = vec![[0.0, 0.0]];
    let at = before.levels.iter().position(|level| level.w.max(level.h) <= 80).unwrap_or(before.levels.len() - 1);
    let (one, other) = (&before.levels[at], &after.levels[at]);
    let (w, h) = (one.w, one.h);
    if w.max(h) > 160 || w.min(h) < 8 {
        return moves;
    }
    let (one, other) = (without_shade(one), without_shade(other));
    let (far_x, far_y) = ((w / 3) as i32, (h / 3) as i32);
    let across = (2 * far_x + 1) as usize;
    let mut scores = Vec::with_capacity(across * (2 * far_y + 1) as usize);
    for y in -far_y..=far_y {
        for x in -far_x..=far_x {
            scores.push(alike(&one, &other, w, h, x, y));
        }
    }
    let size = (1 << at) as f32;
    let mut first = 0.0;
    for n in 0..3 {
        let (i, score) = scores.iter().enumerate().fold((0, 0.0), |top, (i, &score)| if score > top.1 { (i, score) } else { top });
        if score < 0.2 {
            break;
        }
        if n == 0 {
            first = score;
        } else if n == 1 && score > 0.8 * first {
            // The picture repeats itself, and the steps between these places may be too long to see all of them.
            for (x, y) in [(1.0, 0.0), (0.7, 0.7), (0.0, 1.0), (-0.7, 0.7), (-1.0, 0.0), (-0.7, -0.7), (0.0, -1.0), (0.7, -0.7)] {
                moves.push([x * size, y * size]);
            }
        }
        let (x, y) = ((i % across) as i32, (i / across) as i32);
        if (x, y) != (far_x, far_y) {
            moves.push([(x - far_x) as f32 * size, (y - far_y) as f32 * size]);
        }
        for (i, score) in scores.iter_mut().enumerate() {
            if (i % across) as i32 - x <= 1 && x - (i % across) as i32 <= 1 && ((i / across) as i32 - y).abs() <= 1 {
                *score = 0.0;
            }
        }
    }
    moves
}

/// The level less the mean of 5 x 5 pixels, so that brightness does not count.
fn without_shade(level: &Level) -> Vec<f32> {
    let mut out = Vec::with_capacity(level.w * level.h);
    for y in PAD..PAD + level.h {
        for x in PAD..PAD + level.w {
            let sum: i32 = (y - 2..=y + 2).map(|y| level.row(y)[x - 2..=x + 2].iter().map(|&v| v as i32).sum::<i32>()).sum();
            out.push((level.row(y)[x] as i32 * 25 - sum) as f32 / 25.0);
        }
    }
    out
}

/// How well `other`, moved back by x and y, fits on `one`, from -1 to 1.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn alike(one: &[f32], other: &[f32], w: usize, h: usize, x: i32, y: i32) -> f32 {
    let (left, top) = ((-x).max(0) as usize, (-y).max(0) as usize);
    let (wide, tall) = (w - x.unsigned_abs() as usize, h - y.unsigned_abs() as usize);
    let (mut both, mut first, mut second) = ([0.0f32; WIDE], [0.0f32; WIDE], [0.0f32; WIDE]);
    for row in top..top + tall {
        let a = &one[row * w + left..][..wide];
        let b = &other[(row as i32 + y) as usize * w + (left as i32 + x) as usize..][..wide];
        for (a, b) in a.as_chunks::<WIDE>().0.iter().zip(b.as_chunks::<WIDE>().0) {
            for i in 0..WIDE {
                both[i] += a[i] * b[i];
                first[i] += a[i] * a[i];
                second[i] += b[i] * b[i];
            }
        }
        for (a, b) in a.as_chunks::<WIDE>().1.iter().zip(b.as_chunks::<WIDE>().1) {
            both[0] += a * b;
            first[0] += a * a;
            second[0] += b * b;
        }
    }
    let power = (total(&first) * total(&second)).sqrt();
    // A step of grey for each pixel, so that noise alone does not look like a picture.
    total(&both) / (power + STEP * STEP * (wide * tall) as f32)
}

#[inline(always)]
fn total<const N: usize>(lanes: &[f32; N]) -> f32 {
    let mut sum = 0.0;
    for lane in lanes {
        sum += lane;
    }
    sum
}

/// `TALL` rows of `N` values between the pixels, the first one at x, y.
#[inline(always)]
fn cut<const N: usize, const TALL: usize>(level: &Level, x: f32, y: f32) -> [[f32; N]; TALL] {
    let x = (x + PAD as f32).max(0.0).min((level.w + 2 * PAD - N - 1) as f32);
    let y = (y + PAD as f32).max(0.0).min((level.h + 2 * PAD - TALL - 1) as f32);
    let (left, top) = (x as usize, y as usize);
    let (fx, fy) = (x - left as f32, y - top as f32);
    let mix = [(1.0 - fx) * (1.0 - fy), fx * (1.0 - fy), (1.0 - fx) * fy, fx * fy];
    let mut out = [[0.0; N]; TALL];
    let line = |y: usize, x: usize| -> &[i16; N] { level.row(y)[x..].first_chunk().expect("kept inside") };
    for (i, out) in out.iter_mut().enumerate() {
        let (a, b) = (line(top + i, left), line(top + i, left + 1));
        let (c, d) = (line(top + i + 1, left), line(top + i + 1, left + 1));
        for i in 0..N {
            out[i] = a[i] as f32 * mix[0] + b[i] as f32 * mix[1] + c[i] as f32 * mix[2] + d[i] as f32 * mix[3];
        }
    }
    out
}

/// As `cut`, but softer, with 4 x 4 pixels for each value (a cubic B-spline). The mean of two pixels is softer in the middle
/// between them than close to one, which draws places towards the middle by up to a hundredth of a pixel, and over the frames
/// of a slow move that adds up. This curve is equally soft everywhere.
#[inline(always)]
fn cut_well<const N: usize, const TALL: usize>(level: &Level, x: f32, y: f32) -> [[f32; N]; TALL] {
    let x = (x + PAD as f32).max(1.0).min((level.w + 2 * PAD - N - 2) as f32);
    let y = (y + PAD as f32).max(1.0).min((level.h + 2 * PAD - TALL - 2) as f32);
    let (left, top) = (x as usize - 1, y as usize - 1);
    let curve = |t: f32| {
        let (square, cube) = (t * t, t * t * t);
        let back = 1.0 - t;
        let ends = [back * back * back / 6.0, cube / 6.0];
        [ends[0], 2.0 / 3.0 - square + 0.5 * cube, 1.0 / 6.0 + 0.5 * (t + square - cube), ends[1]]
    };
    let (wide, tall) = (curve(x - 1.0 - left as f32), curve(y - 1.0 - top as f32));
    let across = |y: usize| -> [f32; N] {
        let part = |i: usize| -> &[i16; N] { level.row(y)[left + i..].first_chunk().expect("kept inside") };
        let (a, b, c, d) = (part(0), part(1), part(2), part(3));
        let mut out = [0.0; N];
        for i in 0..N {
            out[i] = a[i] as f32 * wide[0] + b[i] as f32 * wide[1] + c[i] as f32 * wide[2] + d[i] as f32 * wide[3];
        }
        out
    };
    let mut rows = [[0.0; N], across(top), across(top + 1), across(top + 2)];
    let mut out = [[0.0; N]; TALL];
    for (y, out) in out.iter_mut().enumerate() {
        rows = [rows[1], rows[2], rows[3], across(top + 3 + y)];
        for i in 0..N {
            out[i] = rows[0][i] * tall[0] + rows[1][i] * tall[1] + rows[2][i] * tall[2] + rows[3][i] * tall[3];
        }
    }
    out
}

impl Window {
    #[inline(always)]
    fn around<const WELL: bool>(level: &Level, x: f32, y: f32) -> Window {
        const MORE: usize = WIDE + 2;
        let half = WIDE as f32 / 2.0 + 0.5;
        let wide: [[f32; MORE]; MORE] = if WELL { cut_well(level, x - half, y - half) } else { cut(level, x - half, y - half) };
        let mut window = Window {
            px: [[0.0; WIDE]; WIDE],
            right: [[0.0; WIDE]; WIDE],
            down: [[0.0; WIDE]; WIDE],
            power: 0.0,
            xx: 0.0,
            xy: 0.0,
            yy: 0.0,
            px_x: 0.0,
            px_y: 0.0,
        };
        let (mut mean, mut mean_x, mut mean_y) = ([0.0; WIDE], [0.0; WIDE], [0.0; WIDE]);
        for y in 0..WIDE {
            for x in 0..WIDE {
                let px = wide[y + 1][x + 1];
                let right = (wide[y + 1][x + 2] - wide[y + 1][x]) * 0.5;
                let down = (wide[y + 2][x + 1] - wide[y][x + 1]) * 0.5;
                (window.px[y][x], window.right[y][x], window.down[y][x]) = (px, right, down);
                mean[x] += px;
                mean_x[x] += right;
                mean_y[x] += down;
            }
        }
        let (mean, mean_x, mean_y) = (total(&mean) / AREA, total(&mean_x) / AREA, total(&mean_y) / AREA);
        let mut sums = [[0.0; WIDE]; 6];
        for y in 0..WIDE {
            for x in 0..WIDE {
                let (px, right, down) = (window.px[y][x] - mean, window.right[y][x] - mean_x, window.down[y][x] - mean_y);
                (window.px[y][x], window.right[y][x], window.down[y][x]) = (px, right, down);
                sums[0][x] += px * px;
                sums[1][x] += right * right;
                sums[2][x] += right * down;
                sums[3][x] += down * down;
                sums[4][x] += px * right;
                sums[5][x] += px * down;
            }
        }
        [window.power, window.xx, window.xy, window.yy, window.px_x, window.px_y] = sums.map(|lanes| total(&lanes));
        window
    }

    /// How alike the window is to the pixels around x, y, from -1 to 1, and the step that makes them fit better.
    #[inline(always)]
    fn compare<const WELL: bool>(&self, level: &Level, x: f32, y: f32) -> (f32, [f32; 2]) {
        let half = WIDE as f32 / 2.0 - 0.5;
        let other: [[f32; WIDE]; WIDE] = if WELL { cut_well(level, x - half, y - half) } else { cut(level, x - half, y - half) };
        let near = other[WIDE / 2][WIDE / 2];
        let mut sums = [[0.0; WIDE]; 5];
        for y in 0..WIDE {
            for x in 0..WIDE {
                let px = other[y][x] - near;
                sums[0][x] += px;
                sums[1][x] += px * px;
                sums[2][x] += px * self.px[y][x];
                sums[3][x] += px * self.right[y][x];
                sums[4][x] += px * self.down[y][x];
            }
        }
        let [sum, squares, both, right, down] = sums.map(|lanes| total(&lanes));
        let power = (squares - sum * sum / AREA).max(0.0);
        let alike = both / ((power * self.power).sqrt() + STEP);
        let gain = (both / (self.power + STEP)).clamp(0.5, 2.0);
        let (right, down) = (right / gain - self.px_x, down / gain - self.px_y);
        // The small part added keeps an edge without a corner from sliding along itself.
        let more = (self.xx + self.yy) * 1e-3 + 1e-3;
        let (xx, yy) = (self.xx + more, self.yy + more);
        let size = xx * yy - self.xy * self.xy;
        (alike, [(self.xy * down - yy * right) / size, (self.xy * right - xx * down) / size])
    }

    #[inline(always)]
    fn settle<const WELL: bool>(&self, level: &Level, [mut x, mut y]: [f32; 2], turns: usize) -> [f32; 2] {
        for _ in 0..turns {
            let (_, [right, down]) = self.compare::<WELL>(level, x, y);
            let (right, down) = (right.clamp(-3.0, 3.0), down.clamp(-3.0, 3.0));
            (x, y) = (x + right, y + down);
            if right * right + down * down < 1e-4 {
                break;
            }
        }
        [x, y]
    }
}

/// Finds the points of `before` in `after`. `starts` are moves to try. Gives back how many have left the picture.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn follow(before: &Pyramid, after: &Pyramid, points: &[Point], starts: &[[f32; 2]], pairs: &mut Vec<Pair>) -> usize {
    let mut gone = 0;
    let top = (before.levels.len() - 1).min(3);
    let (w, h) = (before.levels[0].w as f32 - 1.0, before.levels[0].h as f32 - 1.0);
    for &Point { at: [x, y], finest } in points {
        let size = (1 << top) as f32;
        let window = Window::around::<false>(&before.levels[top], x / size, y / size);
        let ends = starts.iter().map(|start| {
            let to = window.settle::<false>(&after.levels[top], [(x + start[0]) / size, (y + start[1]) / size], 6);
            let (alike, _) = window.compare::<false>(&after.levels[top], to[0], to[1]);
            let to = [to[0] * size, to[1] * size];
            (alike, (to[0] - x).hypot(to[1] - y), to)
        });
        let mut to = nearest(ends).unwrap_or([x, y]);
        for at in (finest..top).rev() {
            let size = (1 << at) as f32;
            let window = Window::around::<false>(&before.levels[at], x / size, y / size);
            let found = window.settle::<false>(&after.levels[at], [to[0] / size, to[1] / size], 6);
            to = [found[0] * size, found[1] * size];
        }
        if !(to[0] >= 0.0 && to[1] >= 0.0 && to[0] <= w && to[1] <= h) {
            gone += 1;
            continue;
        }
        let size = (1 << finest) as f32;
        let (one, other) = (&before.levels[finest], &after.levels[finest]);
        let from = [x / size, y / size];
        let window = Window::around::<true>(one, from[0], from[1]);
        let found = window.settle::<true>(other, [to[0] / size, to[1] / size], 4);
        if window.compare::<true>(other, found[0], found[1]).0 < 0.6 {
            continue;
        }
        // The way back has to end where it began.
        let back = Window::around::<false>(other, found[0], found[1]).settle::<false>(one, from, 4);
        if (back[0] - from[0]).powi(2) + (back[1] - from[1]).powi(2) > 0.25 {
            continue;
        }
        to = [found[0] * size, found[1] * size];
        let [xx, xy, yy] = [window.xx, window.xy, window.yy].map(|value| value as f64);
        let most = (xx + yy) * 0.5 + ((xx - yy) * (xx - yy) * 0.25 + xy * xy).sqrt() + 1e-3;
        pairs.push(Pair {
            from: [x as f64, y as f64],
            to: [to[0] as f64, to[1] as f64],
            known: [xx, xy, yy].map(|value| value / most),
            exact: 1.0 / size as f64,
        });
    }
    gone
}

/// What fits best, or something nearer that fits nearly as well: tiles and lines of text look the same some steps farther. Each
/// one says how alike it is, from -1 to 1, and how far away.
fn nearest<T>(all: impl Iterator<Item = (f32, f32, T)>) -> Option<T> {
    let all: Vec<_> = all.collect();
    let best = all.iter().fold(f32::MIN, |best, one| best.max(one.0));
    all.into_iter().filter(|one| one.0 >= best - 0.05).min_by(|a, b| a.1.total_cmp(&b.1)).map(|one| one.2)
}

/// Always the same numbers, so that the same film always gets the same result.
struct Dice(u64);

impl Dice {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 33) % end.max(1) as u64) as usize
    }
}

/// A move that many pairs agree on.
struct Common {
    shift: Exact,
    /// How many do.
    near: usize,
    /// By how much `off` can say that one agrees exactly.
    tight: f64,
}

/// The move that most pairs agree on. `step` is the width of a pixel of the copy where they were found.
fn common_move(pairs: &[Pair], long: f64, step: f64) -> Option<Common> {
    const TRIES: usize = 250;
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    let mut best = (f64::MAX, Exact::IDENTITY);
    let mut consider = |shift: Exact, tight: f64| {
        let cost = cost(pairs, shift, tight, best.0);
        if cost < best.0 {
            best = (cost, shift);
        }
    };
    let first = 0.4 * step.sqrt();
    consider(Exact::IDENTITY, first);
    let apart = (long / 10.0).powi(2);
    for i in 0..TRIES {
        let one = pairs[dice.below(pairs.len())];
        if i % 8 == 0 {
            consider(Exact::by(one.to[0] - one.from[0], one.to[1] - one.from[1]), first);
            continue;
        }
        let other = pairs[dice.below(pairs.len())];
        let (x, y) = (other.from[0] - one.from[0], other.from[1] - one.from[1]);
        let (to_x, to_y) = (other.to[0] - one.to[0], other.to[1] - one.to[1]);
        let size = x * x + y * y;
        if size < apart {
            continue;
        }
        let (a, b) = ((x * to_x + y * to_y) / size, (x * to_y - y * to_x) / size);
        if !(0.25..4.0).contains(&(a * a + b * b)) {
            continue;
        }
        consider(Exact { a, b, x: one.to[0] - a * one.from[0] + b * one.from[1], y: one.to[1] - b * one.from[0] - a * one.from[1] }, first);
    }
    let (_, mut shift) = best;
    let mut tight = 1.5 * first;
    for _ in 0..8 {
        shift = weighted(pairs, |pair| {
            let far = off(pair, shift) / (tight * tight);
            1.0 / ((1.0 + far) * (1.0 + far))
        })?;
        // How far the better half is off says how exact the points are.
        let mut offs: Vec<f64> = pairs.iter().map(|pair| off(pair, shift)).collect();
        offs.sort_unstable_by(f64::total_cmp);
        tight = (offs[offs.len() * 3 / 10].sqrt() * 2.5).clamp(0.08, 0.8 * step.sqrt());
    }
    let near = (tight * 3.0).max(1.5 * first).powi(2);
    Some(Common { shift, near: pairs.iter().filter(|pair| off(pair, shift) < near).count(), tight: (tight * 3.0).powi(2) })
}

/// The move of what lies behind the thing that `front` belongs to, and how many pairs were left for it. A background shows on all
/// sides of what is in front of it, so it is known by that, also where the thing in front has more points. In a recording of a
/// screen, the same holds for the page that scrolls and what stands around it.
fn behind(pairs: &[Pair], front: &Common, long: f64) -> Option<(Common, usize)> {
    let rest: Vec<Pair> = pairs.iter().filter(|pair| off(pair, front.shift) >= front.tight).copied().collect();
    if rest.len() < 12 {
        return None;
    }
    let back = common_move(&rest, long, 1.0)?;
    // Where the two moves are nearly the same, many points agree with both.
    let of = |own: &Common, other: &Common| -> Vec<Pair> {
        let is_own = |pair: &&Pair| off(pair, own.shift) < own.tight.min(off(pair, other.shift));
        pairs.iter().filter(is_own).copied().collect()
    };
    let (near, own) = (of(front, &back), of(&back, front));
    // Points that have not moved at all are hardly ever a thing in front of a camera that moves.
    let still = own.iter().filter(|pair| (pair.to[0] - pair.from[0]).hypot(pair.to[1] - pair.from[1]) < 0.02).count();
    let wider = if still * 10 > own.len() * 8 { 1.0 } else { 1.4 };
    let is_behind = own.len() >= 12 && own.len() * 4 > near.len() && spread(&own) > wider * spread(&near);
    is_behind.then_some((back, rest.len()))
}

/// How much of the picture some points lie in, as a product of how far they are from their middle on both ways.
fn spread(pairs: &[Pair]) -> f64 {
    let count = pairs.len().max(1) as f64;
    let along = |i: usize| {
        let middle = pairs.iter().map(|pair| pair.from[i]).sum::<f64>() / count;
        (pairs.iter().map(|pair| (pair.from[i] - middle).powi(2)).sum::<f64>() / count).sqrt()
    };
    along(0) * along(1)
}

fn off(pair: &Pair, shift: Exact) -> f64 {
    let [x, y] = shift.apply(pair.from);
    let (x, y) = (x - pair.to[0], y - pair.to[1]);
    let [xx, xy, yy] = pair.known;
    (xx * x * x + 2.0 * xy * x * y + yy * y * y).max(0.0)
}

fn cost(pairs: &[Pair], shift: Exact, tight: f64, most: f64) -> f64 {
    let mut cost = 0.0;
    for pairs in pairs.chunks(32) {
        for pair in pairs {
            let far = off(pair, shift);
            cost += far / (far + tight * tight);
        }
        if cost >= most {
            break;
        }
    }
    cost
}

fn weighted(pairs: &[Pair], weight: impl Fn(&Pair) -> f64) -> Option<Exact> {
    let weights: Vec<f64> = pairs.iter().map(|pair| pair.exact * weight(pair)).collect();
    let all: f64 = weights.iter().sum();
    if all.is_nan() || all < 1e-9 {
        return None;
    }
    let mut middle = [0.0; 2];
    for (pair, weight) in pairs.iter().zip(&weights) {
        middle[0] += pair.from[0] * weight / all;
        middle[1] += pair.from[1] * weight / all;
    }
    // In numbers near 1, so that none of the four gets lost beside the others.
    let long = pairs.iter().fold(1.0f64, |long, pair| long.max((pair.from[0] - middle[0]).abs()).max((pair.from[1] - middle[1]).abs()));
    let mut equations = Equations::default();
    for (pair, weight) in pairs.iter().zip(&weights) {
        let from = [(pair.from[0] - middle[0]) / long, (pair.from[1] - middle[1]) / long];
        let [xx, xy, yy] = pair.known.map(|value| value * weight);
        let (x, y) = (pair.to[0] - pair.from[0], pair.to[1] - pair.from[1]);
        equations.add(from, [xx, xy, yy], [xx * x + xy * y, xy * x + yy * y]);
    }
    let [x, y, s, r] = equations.solve(1e-9 * all)?;
    let (a, b) = (1.0 + s / long, r / long);
    let [x, y] = [x + middle[0], y + middle[1]];
    let shift = Exact { a, b, x: x - a * middle[0] + b * middle[1], y: y - b * middle[0] - a * middle[1] };
    shift.is_finite().then_some(shift)
}

/// For the move (u + s x - r y, v + s y + r x) that fits best in many places x, y.
#[derive(Default)]
struct Equations {
    matrix: [[f64; 4]; 4],
    pull: [f64; 4],
}

impl Equations {
    /// `known` says how much each direction counts (xx, xy, yy), and `pull` is that times the move seen here.
    #[inline(always)]
    fn add(&mut self, [x, y]: [f64; 2], [xx, xy, yy]: [f64; 3], [right, down]: [f64; 2]) {
        let (s_x, s_y) = (xx * x + xy * y, xy * x + yy * y);
        let (r_x, r_y) = (xy * x - xx * y, yy * x - xy * y);
        let upper =
            [[xx, xy, s_x, r_x], [0.0, yy, s_y, r_y], [0.0, 0.0, x * s_x + y * s_y, x * r_x + y * r_y], [0.0, 0.0, 0.0, x * r_y - y * r_x]];
        let pull = [right, down, x * right + y * down, x * down - y * right];
        for i in 0..4 {
            for j in i..4 {
                self.matrix[i][j] += upper[i][j];
            }
            self.pull[i] += pull[i];
        }
    }

    /// `more` keeps at zero what nothing is known about.
    fn solve(mut self, more: f64) -> Option<[f64; 4]> {
        for (i, row) in self.matrix.iter_mut().enumerate() {
            row[i] += more;
        }
        solve(self.matrix, self.pull)
    }
}

// ---------------------------------------------------------------- one thing

const SIDE: usize = 8;
const CELLS: usize = SIDE * SIDE;
/// About how many blocks lie on the thing in the finest layer.
const BLOCKS: f64 = 300.0;
/// Looks at the thing that are kept, the first one among them.
const LOOKS: usize = 8;
/// What noise adds to the squares of a block, so that empty blocks do not count for much.
const NOISE: f32 = 1.5 * 1.5 * STEP * STEP * CELLS as f32;

/// Where the thing is in one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    /// From the first frame to this one: the thing's box is the first box moved by it.
    pub place: Shift,
    /// How much of the thing is seen as it was, from 0 to 1.
    pub sure: f32,
    pub is_lost: bool,
}

/// Blocks spread over the box, whose cells are `step` pixels of the first frame wide.
#[derive(Clone, Debug)]
struct Layer {
    step: f64,
    /// Middles of the blocks, in cells from the middle of the box.
    spots: Vec<[f32; 2]>,
    /// How well each block has moved along with the thing lately, from 0 to 1.
    trust: Vec<f32>,
    /// The mean square by which each cell was off so far.
    offs: Vec<Cells>,
}

type Cells = [[f32; SIDE]; SIDE];

/// One block of a look, as a `Window` but smaller, and with a weight for each cell.
#[derive(Clone, Debug)]
struct Block {
    /// Values and slopes as they were read.
    read: [Cells; 3],
    weight: Cells,
    all: f32,
    /// Values and slopes without their means, times the weight.
    px: Cells,
    right: Cells,
    down: Cells,
    power: f32,
    xx: f32,
    xy: f32,
    yy: f32,
    px_x: f32,
    px_y: f32,
    is_seen: bool,
}

/// The whole thing in at most 16 x 16 cells, to search for it.
#[derive(Clone, Debug)]
struct Small {
    cols: usize,
    rows: usize,
    px: Vec<[f32; WIDE]>,
    weight: Vec<[f32; WIDE]>,
    power: f32,
}

/// The thing as it was in one frame.
#[derive(Clone, Debug)]
struct Look {
    /// One for each layer.
    blocks: Vec<Vec<Block>>,
    small: Small,
    used: usize,
}

/// What a comparison of one block gives.
#[derive(Clone, Copy, Default, Debug)]
struct Sums {
    power: f32,
    both: f32,
    right: f32,
    down: f32,
    is_seen: bool,
}

/// How a look lies on a frame.
#[derive(Clone, Copy, Debug)]
struct Fit {
    /// From the middle of the box to the frame.
    place: Exact,
    sure: f32,
    /// How alike the best quarter of the blocks is. Where something covers the thing, this stays high.
    best: f32,
}

/// Follows one thing through a video.
#[derive(Clone, Debug)]
pub struct Tracker {
    middle: [f64; 2],
    size: [f64; 2],
    layers: Vec<Layer>,
    small_step: f64,
    looks: Vec<Look>,
    now: usize,
    place: Exact,
    /// Pixels for each frame.
    speed: [f64; 2],
    usual: f32,
    frame: usize,
    /// How many frames `offs` of the layers knows.
    learned: usize,
    lost_for: usize,
    /// Where the search through the whole picture goes on.
    turn: usize,
}

impl Tracker {
    /// `area` is the box of the thing: x, y, width and height in pixels, so its middle is the place x + width / 2 - 0.5.
    pub fn new(first: &Pyramid, area: [f32; 4]) -> Tracker {
        let [w, h] = first.size().map(|size| size as f64);
        let [x, y, wide, tall] = area.map(|value| if value.is_finite() { (value as f64).clamp(-1e5, 1e5) } else { 0.0 });
        let size = [wide.clamp(4.0, 4.0 * w.max(4.0)), tall.clamp(4.0, 4.0 * h.max(4.0))];
        let middle = [x + size[0] / 2.0 - 0.5, y + size[1] / 2.0 - 0.5];
        let mut tracker = Tracker {
            middle,
            size,
            layers: layers(size),
            small_step: (size[0].max(size[1]) / WIDE as f64).max(0.75),
            looks: Vec::new(),
            now: 0,
            place: Exact::by(middle[0], middle[1]),
            speed: [0.0; 2],
            usual: 0.9,
            frame: 0,
            learned: 0,
            lost_for: 0,
            turn: 0,
        };
        let look = tracker.look(first, tracker.place);
        tracker.looks.push(look);
        tracker
    }

    /// The frames have to come in their order, without the first one.
    pub fn next(&mut self, frame: &Pyramid) -> Seen {
        self.frame += 1;
        let found = if self.lost_for == 0 { self.go_on(frame) } else { self.find_again(frame) };
        let sure = found.map_or(0.0, |found| found.sure.clamp(0.0, 1.0));
        match found {
            Some(found) => self.keep(frame, found),
            None => self.go_blind(frame),
        }
        Seen { place: self.shift(), sure, is_lost: self.lost_for > 0 }
    }

    /// The place as a move of the whole first frame.
    fn shift(&self) -> Shift {
        let whole = Exact::by(-self.middle[0], -self.middle[1]).then(self.place);
        if whole.is_finite() {
            whole.into()
        } else {
            Shift::IDENTITY
        }
    }

    fn look(&self, frame: &Pyramid, place: Exact) -> Look {
        let blocks = self.layers.iter().map(|layer| {
            let view = View::new(frame, place, layer.step);
            layer.spots.iter().map(|&spot| Block::new(&view, spot)).collect()
        });
        Look { blocks: blocks.collect(), small: Small::new(frame, place, self.size, self.small_step), used: self.frame }
    }

    /// Lays a look on the frame, from the layer `from` to `to`. The place of `start` may be a cell of the coarsest layer off.
    fn fit(&self, look: usize, frame: &Pyramid, start: Exact, layers: std::ops::Range<usize>) -> Fit {
        let mut fit = Fit { place: start, sure: 0.0, best: 0.0 };
        let last = self.layers.len() - 1;
        for i in layers {
            fit = settle(&self.layers[i], &self.looks[look].blocks[i], frame, fit.place, if i == last { 7 } else { 9 });
        }
        fit
    }

    fn go_on(&mut self, frame: &Pyramid) -> Option<Fit> {
        let guess = Exact { x: self.place.x + self.speed[0], y: self.place.y + self.speed[1], ..self.place };
        let far = (frame.size()[0].max(frame.size()[1]) as f64 * 0.05).max(self.size[0].max(self.size[1]) * self.place.scale() * 0.5);
        let mut starts = vec![guess];
        starts.extend(self.search_near(self.now, frame, guess, far, 0.15));
        let start = self.best_start(self.now, frame, &starts, guess)?;
        let end = self.layers.len();
        let mut found = self.fit(self.now, frame, start.place, 1.min(end - 1)..end);
        // The older the look, the fewer errors went into it, so the oldest one that fits is taken.
        for look in 0..self.now {
            if look > 0 && look % 3 != self.frame % 3 {
                continue;
            }
            let from = if found.sure > 0.4 { found.place } else { start.place };
            let other = self.fit(look, frame, from, end.saturating_sub(2)..end);
            let is_near = (other.place.x - from.x).hypot(other.place.y - from.y) < 0.2 * self.width(from);
            if is_near && other.best > 0.85 && other.sure > 0.9 * found.sure {
                (found, self.now) = (other, look);
                break;
            }
        }
        if found.sure < 0.3f32.max(0.5 * self.usual) || !self.is_possible(frame, found.place) {
            return None;
        }
        let jump = (found.place.x - guess.x).hypot(found.place.y - guess.y) / self.width(guess);
        let growth = found.place.scale() / guess.scale();
        let is_wild = jump > 0.35 || !(0.8..1.25).contains(&growth);
        (found.sure > 0.6 || !is_wild).then_some(found)
    }

    fn width(&self, place: Exact) -> f64 {
        (self.size[0].min(self.size[1]) * place.scale()).max(1.0)
    }

    /// The best of the starts, as the coarsest layer sees them, or one nearer to `around` that is hardly worse.
    fn best_start(&self, look: usize, frame: &Pyramid, starts: &[Exact], around: Exact) -> Option<Fit> {
        nearest(starts.iter().map(|&start| {
            let fit = self.fit(look, frame, start, 0..1);
            (fit.sure, (fit.place.x - around.x).hypot(fit.place.y - around.y) as f32, fit)
        }))
    }

    fn is_possible(&self, frame: &Pyramid, place: Exact) -> bool {
        let [w, h] = frame.size().map(|size| size as f64);
        let inside = place.x > 0.0 && place.y > 0.0 && place.x < w - 1.0 && place.y < h - 1.0;
        place.is_finite() && inside && (0.08..12.0).contains(&place.scale())
    }

    fn keep(&mut self, frame: &Pyramid, found: Fit) {
        let was_lost = self.lost_for > 0;
        let step = [found.place.x - self.place.x, found.place.y - self.place.y];
        if was_lost {
            self.speed = [0.0; 2];
        } else if found.sure > 0.6 * self.usual {
            for (speed, step) in self.speed.iter_mut().zip(step) {
                *speed += 0.5 * (step - *speed);
            }
        }
        (self.place, self.lost_for) = (found.place, 0);
        self.usual += 0.05 * (found.sure - self.usual);
        self.looks[self.now].used = self.frame;
        self.learn(frame, found);
        // All blocks fit worse: the thing itself looks different now, it is not just covered.
        if found.best < 0.86 && found.sure > 0.5 && !was_lost {
            let mut look = self.look(frame, self.place);
            for (blocks, known) in look.blocks.iter_mut().zip(&self.looks[self.now].blocks) {
                for (block, known) in blocks.iter_mut().zip(known) {
                    block.weight = known.weight;
                    block.sum_up();
                }
            }
            if self.looks.len() >= LOOKS {
                let oldest = (1..self.looks.len()).filter(|&i| i != self.now).min_by_key(|&i| self.looks[i].used);
                self.looks.remove(oldest.unwrap_or(1));
            }
            self.looks.push(look);
            self.now = self.looks.len() - 1;
        }
    }

    /// Finds out which blocks and cells go along with the thing.
    fn learn(&mut self, frame: &Pyramid, found: Fit) {
        // While something passes in front, nothing is learned about single cells.
        let is_clear = found.best > 0.8 && found.sure > 0.75 * self.usual;
        self.learned += usize::from(is_clear);
        let share = 1.0 / self.learned.clamp(1, 40) as f32;
        for (at, layer) in self.layers.iter_mut().enumerate() {
            let blocks = &self.looks[self.now].blocks[at];
            let view = View::new(frame, self.place, layer.step);
            let mut sums = vec![Sums::default(); blocks.len()];
            compare(&view, &layer.spots, blocks, &mut sums);
            let gain = gain(blocks, &sums, &layer.trust);
            for ((trust, block), sums) in layer.trust.iter_mut().zip(blocks).zip(&sums) {
                if block.is_seen && sums.is_seen {
                    let fits = if difference(block, sums, gain) < 0.6 { 1.0 } else { 0.1 };
                    *trust += 0.06 * (fits - *trust);
                }
            }
            if is_clear {
                learn_cells(&view, &layer.spots, blocks, gain, share, &mut layer.offs);
            }
        }
        if is_clear && (self.learned == 4 || self.learned.is_multiple_of(10)) {
            for (at, layer) in self.layers.iter().enumerate() {
                let mut all: Vec<f32> = layer.offs.iter().flatten().flatten().copied().collect();
                let half = all.len() / 2;
                let normal = *all.select_nth_unstable_by(half, f32::total_cmp).1;
                for look in &mut self.looks {
                    look.blocks[at].iter_mut().zip(&layer.offs).for_each(|(block, offs)| block.weigh_by(offs, normal));
                }
            }
        }
    }

    fn go_blind(&mut self, frame: &Pyramid) {
        self.lost_for += 1;
        if self.lost_for > 20 {
            return;
        }
        let [w, h] = frame.size().map(|size| size as f64);
        self.place.x = (self.place.x + self.speed[0]).clamp(0.0, w - 1.0);
        self.place.y = (self.place.y + self.speed[1]).clamp(0.0, h - 1.0);
        self.speed = self.speed.map(|speed| speed * 0.95);
    }

    fn find_again(&mut self, frame: &Pyramid) -> Option<Fit> {
        let end = self.layers.len();
        let looks = if self.now == 0 { vec![0] } else { vec![self.now, 0] };
        // Something that looks the same but is too far away for the time that has passed is another thing.
        let wide = self.size[0].max(self.size[1]) * self.place.scale();
        let far = (wide * (0.3 + 0.03 * self.lost_for as f64)).max(20.0).min(1.5 * wide.max(20.0));
        let place = self.place;
        let is_near = |fit: &Fit| (fit.place.x - place.x).hypot(fit.place.y - place.y) <= far;
        for look in looks {
            let starts = self.search_near(look, frame, self.place, far, 0.0);
            let Some(start) = self.best_start(look, frame, &starts, place) else { continue };
            let fit = self.fit(look, frame, start.place, 1.min(end - 1)..end);
            if fit.sure > 0.55 && fit.best > 0.75 && is_near(&fit) && self.is_possible(frame, fit.place) {
                self.now = look;
                return Some(fit);
            }
        }
        if self.lost_for < 20 {
            return None;
        }
        let look = if self.lost_for.is_multiple_of(2) { self.now } else { 0 };
        let starts = self.search_all(look, frame);
        let start = self.best_start(look, frame, &starts, place)?;
        let fit = self.fit(look, frame, start.place, 1.min(end - 1)..end);
        let is_found = fit.sure > 0.65 && fit.best > 0.8 && self.is_possible(frame, fit.place);
        is_found.then(|| {
            self.now = look;
            fit
        })
    }

    /// Places near `around` where the small copy of a look fits best. `calm` is how much the farthest place loses.
    fn search_near(&self, look: usize, frame: &Pyramid, around: Exact, far: f64, calm: f32) -> Vec<Exact> {
        let small = &self.looks[look].small;
        let step = self.small_step * around.scale();
        let reach = ((far / step).ceil() as usize).clamp(2, 20);
        let (wide, tall) = (small.cols + 2 * reach, small.rows + 2 * reach);
        let view = View::new(frame, around, self.small_step);
        let canvas = view.canvas([-0.5 * (wide as f32 - 1.0), -0.5 * (tall as f32 - 1.0)], wide, tall);
        let mut scores = vec![0.0; (2 * reach + 1) * (2 * reach + 1)];
        slide(small, &canvas, wide + WIDE, 2 * reach + 1, &mut scores);
        let spots = peaks(&mut scores, 2 * reach + 1, 4, |x, y| {
            let far = (x as f32 - reach as f32).powi(2) + (y as f32 - reach as f32).powi(2);
            calm * far / (reach * reach) as f32
        });
        spots.into_iter().map(|[x, y]| self.moved(around, [x as f64 - reach as f64, y as f64 - reach as f64])).collect()
    }

    /// `around`, moved by cells of the small copy.
    fn moved(&self, around: Exact, [x, y]: [f64; 2]) -> Exact {
        let [x, y] = around.apply([x * self.small_step, y * self.small_step]);
        Exact { x, y, ..around }
    }

    /// Searches the next part of the whole picture, in one of three sizes.
    fn search_all(&mut self, look: usize, frame: &Pyramid) -> Vec<Exact> {
        const PLACES: usize = 16_000;
        let [w, h] = frame.size().map(|size| size as f64);
        let size = [1.0, 0.8, 1.25][self.turn / 64 % 3];
        let around = Exact { a: self.place.a * size, b: self.place.b * size, x: (w - 1.0) / 2.0, y: (h - 1.0) / 2.0 };
        let step = self.small_step * around.scale();
        let small = &self.looks[look].small;
        // Enough cells for the picture also when the thing is turned.
        let (cos, sin) = ((around.a / around.scale()).abs(), (around.b / around.scale()).abs());
        let across = (((w * cos + h * sin) / step).ceil() as usize).clamp(1, 2000);
        let down = (((w * sin + h * cos) / step).ceil() as usize).clamp(1, 2000);
        let rows = (PLACES / across).clamp(1, down);
        let parts = down.div_ceil(rows).min(64);
        let part = (self.turn % 64) % parts;
        self.turn = if part + 1 >= parts { (self.turn / 64 + 1) % 3 * 64 } else { self.turn + 1 };
        let first = part * rows;
        let (wide, tall) = (small.cols + across - 1, small.rows + rows - 1);
        let corner = [-0.5 * (wide as f32 - 1.0), first as f32 - 0.5 * ((small.rows + down) as f32 - 2.0)];
        let canvas = View::new(frame, around, self.small_step).canvas(corner, wide, tall);
        let mut scores = vec![0.0; across * rows];
        slide(small, &canvas, wide + WIDE, across, &mut scores);
        let spots = peaks(&mut scores, across, 3, |_, _| 0.0);
        let middle = [(across as f64 - 1.0) / 2.0, (down as f64 - 1.0) / 2.0];
        spots.into_iter().map(|[x, y]| self.moved(around, [x as f64 - middle[0], (y + first) as f64 - middle[1]])).collect()
    }
}

/// From coarse to fine, each with blocks half as wide as the one before.
fn layers([wide, tall]: [f64; 2]) -> Vec<Layer> {
    let mut step = (wide * tall / (CELLS as f64 * BLOCKS)).sqrt().max(1.0);
    // A small or a narrow thing also needs some blocks next to each other.
    step = step.min(wide.min(tall) / (6.0 * SIDE as f64)).max(0.5);
    let mut layers = Vec::new();
    loop {
        let count = |size: f64| ((size / step / SIDE as f64).round() as usize).clamp(1, 48);
        let (cols, rows) = (count(wide), count(tall));
        let spread = |i: usize, count: usize, size: f64| {
            let room = (size / step / count as f64).max(1.0);
            ((i as f64 + 0.5 - count as f64 / 2.0) * room) as f32
        };
        let spots: Vec<[f32; 2]> =
            (0..rows).flat_map(|y| (0..cols).map(move |x| (x, y))).map(|(x, y)| [spread(x, cols, wide), spread(y, rows, tall)]).collect();
        let (trust, offs) = (vec![1.0; spots.len()], vec![[[0.0; SIDE]; SIDE]; spots.len()]);
        layers.push(Layer { step, spots, trust, offs });
        if cols.min(rows) < 6 || layers.len() >= 4 {
            break;
        }
        step *= 2.0;
    }
    layers.reverse();
    layers
}

/// The best places in a grid of scores, at most `count` of them, not next to each other.
fn peaks(scores: &mut [f32], across: usize, count: usize, loss: impl Fn(usize, usize) -> f32) -> Vec<[usize; 2]> {
    let mut found = Vec::new();
    for (i, score) in scores.iter_mut().enumerate() {
        *score -= loss(i % across, i / across);
    }
    for _ in 0..count {
        let (at, score) = scores.iter().enumerate().fold((0, 0.25), |top, (i, &score)| if score > top.1 { (i, score) } else { top });
        if score <= 0.25 {
            break;
        }
        let (x, y) = (at % across, at / across);
        found.push([x, y]);
        for near_y in y.saturating_sub(2)..=y + 2 {
            for near_x in x.saturating_sub(2)..=(x + 2).min(across - 1) {
                if let Some(score) = scores.get_mut(near_y * across + near_x) {
                    *score = -1.0;
                }
            }
        }
    }
    found
}

/// A frame as the thing sees it: cells from the middle of the box are pixels of a level.
struct View<'a> {
    level: &'a Level,
    a: f32,
    b: f32,
    x: f32,
    y: f32,
}

impl View<'_> {
    fn new(frame: &Pyramid, place: Exact, step: f64) -> View<'_> {
        let (level, size) = frame.level_for(step * place.scale());
        let (a, b) = ((place.a * step / size) as f32, (place.b * step / size) as f32);
        View { level, a, b, x: (place.x / size) as f32, y: (place.y / size) as f32 }
    }

    #[inline(always)]
    fn place(&self, x: f32, y: f32) -> [f32; 2] {
        [self.a * x - self.b * y + self.x, self.b * x + self.a * y + self.y]
    }

    /// Whether a square of `N` cells around a spot lies in the picture.
    #[inline(always)]
    fn has<const N: usize>(&self, [x, y]: [f32; 2]) -> bool {
        let half = (self.a.abs() + self.b.abs()) * (N as f32 - 1.0) * 0.5;
        let [x, y] = self.place(x, y);
        // One pixel over the edge is not worth losing a block.
        x - half >= -1.0 && y - half >= -1.0 && x + half <= self.level.w as f32 && y + half <= self.level.h as f32
    }

    /// `N` x `N` cells around a spot that the picture has.
    #[inline(always)]
    fn cells<const N: usize>(&self, [x, y]: [f32; 2]) -> [[f32; N]; N] {
        let half = (N as f32 - 1.0) * 0.5;
        let [x, y] = self.place(x - half, y - half);
        let (x, y) = (x + PAD as f32, y + PAD as f32);
        let long = self.level.long;
        let mut out = [[0.0; N]; N];
        for (row, out) in out.iter_mut().enumerate() {
            let (mut at, mut fx, mut fy) = ([0i32; N], [0.0f32; N], [0.0f32; N]);
            for i in 0..N {
                let px = x + self.a * i as f32 - self.b * row as f32;
                let py = y + self.b * i as f32 + self.a * row as f32;
                let (left, top) = (px as i32, py as i32);
                (fx[i], fy[i]) = (px - left as f32, py - top as f32);
                at[i] = top * long as i32 + left;
            }
            let mut four = [[0.0f32; N]; 4];
            for i in 0..N {
                let at = at[i] as usize;
                if let (Some(above), Some(below)) = (self.level.px.get(at..at + 2), self.level.px.get(at + long..at + long + 2)) {
                    four[0][i] = above[0] as f32;
                    four[1][i] = above[1] as f32;
                    four[2][i] = below[0] as f32;
                    four[3][i] = below[1] as f32;
                }
            }
            for i in 0..N {
                let above = four[0][i] + (four[1][i] - four[0][i]) * fx[i];
                let below = four[2][i] + (four[3][i] - four[2][i]) * fx[i];
                out[i] = above + (below - above) * fy[i];
            }
        }
        out
    }

    /// `wide` x `tall` cells from `corner` on, each row with 16 empty ones behind it.
    fn canvas(&self, corner: [f32; 2], wide: usize, tall: usize) -> Vec<f32> {
        let mut out = vec![0.0; (wide + WIDE) * tall];
        fill_canvas(self, corner, wide, &mut out);
        out
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn fill_canvas(view: &View, corner: [f32; 2], wide: usize, out: &mut [f32]) {
    for (y, row) in out.chunks_exact_mut(wide + WIDE).enumerate() {
        for (x, out) in row[..wide].iter_mut().enumerate() {
            let [x, y] = view.place(corner[0] + x as f32, corner[1] + y as f32);
            *out = view.level.at(x, y);
        }
    }
}

impl Small {
    fn new(frame: &Pyramid, place: Exact, size: [f64; 2], step: f64) -> Small {
        let count = |size: f64| ((size / step).round() as usize).clamp(3, WIDE);
        let (cols, rows) = (count(size[0]), count(size[1]));
        let view = View::new(frame, place, step);
        let half = [(cols as f32 - 1.0) * 0.5, (rows as f32 - 1.0) * 0.5];
        let cells = view.canvas([-half[0], -half[1]], cols, rows);
        let (mut px, mut weight) = (vec![[0.0; WIDE]; rows], vec![[0.0; WIDE]; rows]);
        let mut all = 0.0;
        for (y, weight) in weight.iter_mut().enumerate() {
            for (x, weight) in weight[..cols].iter_mut().enumerate() {
                // The corners of a box are often background.
                let far = ((x as f32 - half[0]) / (half[0] + 0.5)).powi(2) + ((y as f32 - half[1]) / (half[1] + 0.5)).powi(2);
                *weight = (1.3 - far).clamp(0.05, 1.0);
                all += *weight;
            }
        }
        let mut mean = 0.0;
        for y in 0..rows {
            for x in 0..cols {
                weight[y][x] /= all;
                mean += weight[y][x] * cells[y * (cols + WIDE) + x];
            }
        }
        let mut power = 0.0;
        for y in 0..rows {
            for x in 0..cols {
                let value = cells[y * (cols + WIDE) + x] - mean;
                power += weight[y][x] * value * value;
                px[y][x] = weight[y][x] * value;
            }
        }
        Small { cols, rows, px, weight, power }
    }
}

/// How alike the small copy is to each place of a canvas, whose rows are `long`. `across` places lie in a row.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn slide(small: &Small, canvas: &[f32], long: usize, across: usize, scores: &mut [f32]) {
    for (y, scores) in scores.chunks_exact_mut(across).enumerate() {
        for (x, score) in scores.iter_mut().enumerate() {
            let (mut both, mut sum, mut squares) = ([0.0f32; WIDE], [0.0f32; WIDE], [0.0f32; WIDE]);
            for (row, (px, weight)) in small.px.iter().zip(&small.weight).enumerate() {
                let Some(cells) = canvas[(y + row) * long + x..].first_chunk::<WIDE>() else { continue };
                for i in 0..WIDE {
                    let weighted = weight[i] * cells[i];
                    both[i] += px[i] * cells[i];
                    sum[i] += weighted;
                    squares[i] += weighted * cells[i];
                }
            }
            let sum = total(&sum);
            let power = (total(&squares) - sum * sum).max(0.0);
            // One step of grey as noise.
            *score = total(&both) / ((power + STEP * STEP) * (small.power + STEP * STEP)).sqrt();
        }
    }
}

impl Block {
    fn new(view: &View, spot: [f32; 2]) -> Block {
        const NONE: Cells = [[0.0; SIDE]; SIDE];
        let mut block = Block {
            read: [NONE; 3],
            weight: [[1.0; SIDE]; SIDE],
            all: CELLS as f32,
            px: NONE,
            right: NONE,
            down: NONE,
            power: 0.0,
            xx: 0.0,
            xy: 0.0,
            yy: 0.0,
            px_x: 0.0,
            px_y: 0.0,
            is_seen: view.has::<SIDE>(spot),
        };
        if block.is_seen {
            let wide: [[f32; SIDE + 2]; SIDE + 2] = view.cells(spot);
            for y in 0..SIDE {
                for x in 0..SIDE {
                    block.read[0][y][x] = wide[y + 1][x + 1];
                    block.read[1][y][x] = (wide[y + 1][x + 2] - wide[y + 1][x]) * 0.5;
                    block.read[2][y][x] = (wide[y + 2][x + 1] - wide[y][x + 1]) * 0.5;
                }
            }
            block.sum_up();
        }
        block
    }

    /// Cells that are off by much more than is `normal`, and than their slopes explain, count for little.
    fn weigh_by(&mut self, offs: &Cells, normal: f32) {
        for y in 0..SIDE {
            for x in 0..SIDE {
                let slopes = self.read[1][y][x].powi(2) + self.read[2][y][x].powi(2);
                let ratio = offs[y][x] / (4.0 * normal + 0.1 * slopes + 4.0 * STEP * STEP);
                self.weight[y][x] = (1.0 / (1.0 + ratio * ratio)).max(0.02);
            }
        }
        self.sum_up();
    }

    fn sum_up(&mut self) {
        let mut mean = [0.0; 3];
        self.all = 0.0;
        for y in 0..SIDE {
            for x in 0..SIDE {
                self.all += self.weight[y][x];
                for (mean, read) in mean.iter_mut().zip(&self.read) {
                    *mean += self.weight[y][x] * read[y][x];
                }
            }
        }
        let mean = mean.map(|sum| sum / self.all);
        let mut sums = [0.0; 6];
        for y in 0..SIDE {
            for x in 0..SIDE {
                let weight = self.weight[y][x];
                let [px, right, down] = [0, 1, 2].map(|i| self.read[i][y][x] - mean[i]);
                (self.px[y][x], self.right[y][x], self.down[y][x]) = (weight * px, weight * right, weight * down);
                let products = [px * px, right * right, right * down, down * down, px * right, px * down];
                sums.iter_mut().zip(products).for_each(|(sum, product)| *sum += weight * product);
            }
        }
        [self.power, self.xx, self.xy, self.yy, self.px_x, self.px_y] = sums;
    }
}

/// Adds to `offs` how far each cell of the frame is from the look.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn learn_cells(view: &View, spots: &[[f32; 2]], blocks: &[Block], gain: f32, share: f32, offs: &mut [Cells]) {
    for ((spot, block), offs) in spots.iter().zip(blocks).zip(offs) {
        if !block.is_seen || !view.has::<SIDE>(*spot) {
            continue;
        }
        let cells: Cells = view.cells(*spot);
        let (mut one, mut other) = (0.0, 0.0);
        for y in 0..SIDE {
            for x in 0..SIDE {
                one += block.weight[y][x] * block.read[0][y][x];
                other += block.weight[y][x] * cells[y][x];
            }
        }
        let (one, other) = (one / block.all, other / block.all);
        for y in 0..SIDE {
            for x in 0..SIDE {
                let off = cells[y][x] - other - gain * (block.read[0][y][x] - one);
                offs[y][x] += share * (off * off - offs[y][x]);
            }
        }
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn compare(view: &View, spots: &[[f32; 2]], blocks: &[Block], out: &mut [Sums]) {
    for ((spot, block), out) in spots.iter().zip(blocks).zip(out) {
        *out = Sums::default();
        if !block.is_seen || !view.has::<SIDE>(*spot) {
            continue;
        }
        let cells: Cells = view.cells(*spot);
        let near = cells[SIDE / 2][SIDE / 2];
        let mut sums = [[0.0f32; SIDE]; 5];
        for y in 0..SIDE {
            for x in 0..SIDE {
                let px = cells[y][x] - near;
                let weighted = block.weight[y][x] * px;
                sums[0][x] += weighted;
                sums[1][x] += weighted * px;
                sums[2][x] += px * block.px[y][x];
                sums[3][x] += px * block.right[y][x];
                sums[4][x] += px * block.down[y][x];
            }
        }
        let [sum, squares, both, right, down] = sums.map(|lanes| total(&lanes));
        *out = Sums { power: (squares - sum * sum / block.all).max(0.0), both, right, down, is_seen: true };
    }
}

/// How much stronger the contrast of the frame is than that of the look.
fn gain(blocks: &[Block], sums: &[Sums], trust: &[f32]) -> f32 {
    let (mut both, mut power) = (0.0, NOISE);
    for ((block, sums), trust) in blocks.iter().zip(sums).zip(trust) {
        if sums.is_seen && sums.both > 0.0 {
            both += trust * sums.both;
            power += trust * block.power;
        }
    }
    (both / power).clamp(0.3, 3.0)
}

/// From 0 for a block that is the same to 1 and more for one that has nothing in common with the look.
#[inline(always)]
fn difference(block: &Block, sums: &Sums, gain: f32) -> f32 {
    let same = gain * gain * block.power;
    (sums.power + same - 2.0 * gain * sums.both).max(0.0) / (sums.power + same + NOISE)
}

/// Moves the place until the blocks fit (Gauss-Newton, with the slopes of the look).
fn settle(layer: &Layer, blocks: &[Block], frame: &Pyramid, start: Exact, turns: usize) -> Fit {
    let mut place = start;
    let mut sums = vec![Sums::default(); blocks.len()];
    let mut differences = vec![0.0f32; blocks.len()];
    let mut order = Vec::with_capacity(blocks.len());
    let reach = layer.spots.iter().fold(SIDE as f64 / 2.0, |far, spot| far.max((spot[0] as f64).hypot(spot[1] as f64)));
    let mut is_done = false;
    for turn in 0..=turns {
        compare(&View::new(frame, place, layer.step), &layer.spots, blocks, &mut sums);
        if turn == turns || is_done {
            break;
        }
        let gain = gain(blocks, &sums, &layer.trust);
        order.clear();
        for ((difference_of, block), sums) in differences.iter_mut().zip(blocks).zip(&sums) {
            *difference_of = if sums.is_seen { difference(block, sums, gain) } else { 1.0 };
            if sums.is_seen && block.power > NOISE {
                order.push(*difference_of);
            }
        }
        // What the better blocks differ by is normal, much more is something else.
        order.sort_unstable_by(f32::total_cmp);
        let normal = order.get(order.len() / 3).copied().unwrap_or(0.5);
        let most = (3.0 * normal).clamp(0.12, 1.0);

        let mut equations = Equations::default();
        for (i, (block, sums)) in blocks.iter().zip(&sums).enumerate() {
            let near = differences[i] / most;
            if !sums.is_seen || near >= 1.0 {
                continue;
            }
            let weight = (layer.trust[i] * (1.0 - near * near) * (1.0 - near * near)) as f64;
            let known = [block.xx, block.xy, block.yy].map(|value| weight * value as f64);
            let pull = [sums.right / gain - block.px_x, sums.down / gain - block.px_y].map(|value| weight * value as f64);
            equations.add(layer.spots[i].map(|value| value as f64 / reach), known, pull);
        }
        // What the picture says nothing about (the turn of a ball) stays as it is.
        let more = (equations.matrix[0][0] + equations.matrix[1][1]) * 2e-3 + 1.0;
        let Some([u, v, s, r]) = equations.solve(more) else { break };
        let (s, r) = ((s / reach).clamp(-0.12, 0.12), (r / reach).clamp(-0.12, 0.12));
        let (u, v) = (u.clamp(-3.0, 3.0) * layer.step, v.clamp(-3.0, 3.0) * layer.step);
        let Some(back) = (Exact { a: 1.0 + s, b: r, x: u, y: v }).inverse() else { break };
        place = back.then(place);
        let size = place.scale();
        if !place.is_finite() || !(0.02..50.0).contains(&size) {
            return Fit { place: start, sure: 0.0, best: 0.0 };
        }
        is_done = u.abs().max(v.abs()) < 0.002 * layer.step && s.abs().max(r.abs()) * reach < 0.002;
    }
    let (sure, best) = judge(layer, blocks, &sums, &mut order);
    Fit { place, sure, best }
}

fn judge(layer: &Layer, blocks: &[Block], sums: &[Sums], order: &mut Vec<f32>) -> (f32, f32) {
    order.clear();
    let (mut good, mut all, mut hidden) = (0.0, 0.0, 0.0);
    for ((block, sums), trust) in blocks.iter().zip(sums).zip(&layer.trust) {
        if !block.is_seen {
            continue;
        }
        let counts = trust * (block.power / (block.power + 4.0 * NOISE)).sqrt() * block.power.sqrt().min(40.0 * STEP);
        if !sums.is_seen {
            hidden += counts;
            continue;
        }
        let alike = sums.both / ((sums.power + 0.25 * NOISE) * (block.power + 0.25 * NOISE)).sqrt();
        good += counts * alike.max(0.0);
        all += counts;
        if block.power > 2.0 * NOISE && *trust > 0.4 {
            order.push(alike);
        }
    }
    // Too little to go by, or most of the thing has left the picture.
    if all <= STEP || hidden > 3.0 * all {
        return (0.0, 0.0);
    }
    order.sort_unstable_by(|a, b| b.total_cmp(a));
    let best = order.get(order.len() / 4).copied().unwrap_or(good / all);
    (good / all, best)
}

/// Solves equations whose matrix is the same on both sides of its diagonal; only the upper half is read.
pub(super) fn solve<const N: usize>(matrix: [[f64; N]; N], right: [f64; N]) -> Option<[f64; N]> {
    let mut low = [[0.0f64; N]; N];
    for row in 0..N {
        for col in 0..=row {
            let sum: f64 = (0..col).map(|i| low[row][i] * low[col][i]).sum();
            let rest = matrix[col][row] - sum;
            if row == col {
                if rest.is_nan() || rest <= 0.0 {
                    return None;
                }
                low[row][row] = rest.sqrt();
            } else {
                low[row][col] = rest / low[col][col];
            }
        }
    }
    let mut out = right;
    for row in 0..N {
        let sum: f64 = (0..row).map(|i| low[row][i] * out[i]).sum();
        out[row] = (out[row] - sum) / low[row][row];
    }
    for row in (0..N).rev() {
        let sum: f64 = (row + 1..N).map(|i| low[i][row] * out[i]).sum();
        out[row] = (out[row] - sum) / low[row][row];
    }
    out.iter().all(|value| value.is_finite()).then_some(out)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Soft spots without an end, always the same for one `kind`: a picture that can be read at any place.
    pub fn spots(kind: u32, x: f64, y: f64) -> f64 {
        let corner = |x: i64, y: i64| {
            let mixed = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77) ^ kind.wrapping_mul(0xc2b2_ae3d);
            let mixed = (mixed ^ (mixed >> 15)).wrapping_mul(0x2c1b_3c6d);
            ((mixed ^ (mixed >> 12)) & 0xffff) as f64 / 65535.0
        };
        let layer = |x: f64, y: f64| {
            let (left, top) = (x.floor(), y.floor());
            let ease = |t: f64| t * t * (3.0 - 2.0 * t);
            let (fx, fy) = (ease(x - left), ease(y - top));
            let row = |y: i64| corner(left as i64, y) * (1.0 - fx) + corner(left as i64 + 1, y) * fx;
            row(top as i64) * (1.0 - fy) + row(top as i64 + 1) * fy
        };
        30.0 + 130.0 * layer(x / 17.0, y / 17.0) + 65.0 * layer(x / 6.0 + 9.5, y / 6.0 + 4.5)
    }

    pub fn picture(w: usize, h: usize, value: impl Fn(f64, f64) -> f64) -> Pyramid {
        let px = (0..w * h).map(|i| value((i % w) as f64, (i / w) as f64).round().clamp(0.0, 255.0) as u8).collect();
        Pyramid::new(&Grey { w, h, px })
    }

    fn turned(scale: f64, angle: f64, x: f64, y: f64) -> Shift {
        Shift { a: (scale * angle.cos()) as f32, b: (scale * angle.sin()) as f32, x: x as f32, y: y as f32 }
    }

    fn moved(w: usize, h: usize, shift: Shift, change: impl Fn(f64) -> f64) -> Pyramid {
        let back = Exact::from(shift).inverse().unwrap();
        picture(w, h, |x, y| {
            let [x, y] = back.apply([x, y]);
            change(spots(1, x, y))
        })
    }

    fn apart(one: [f32; 2], other: [f32; 2]) -> f32 {
        (one[0] - other[0]).hypot(one[1] - other[1])
    }

    const W: usize = 400;
    const H: usize = 240;
    const BOX: [f32; 4] = [150.0, 80.0, 80.0, 80.0];
    const MIDDLE: [f32; 2] = [189.5, 119.5];

    /// A round thing that `place` has moved, on a background that moves by `world`, and a bar in front with its left edge at `bar`.
    fn thing(place: Shift, world: Shift, bar: f64) -> Pyramid {
        let (back, still) = (Exact::from(place).inverse().unwrap(), Exact::from(world).inverse().unwrap());
        picture(W, H, |x, y| {
            if x >= bar && x < bar + 130.0 {
                return spots(3, x - bar, y);
            }
            let [px, py] = back.apply([x, y]);
            if (px - MIDDLE[0] as f64).hypot(py - MIDDLE[1] as f64) < 39.0 {
                return spots(2, px, py);
            }
            let [x, y] = still.apply([x, y]);
            spots(1, x, y)
        })
    }

    #[test]
    fn moves_can_be_joined_and_turned_back() {
        let (one, other) = (turned(1.5, 0.3, 12.0, -7.0), turned(0.7, -1.1, 3.0, 40.0));
        let point = [31.0, -4.5];
        assert!(apart(one.then(other).apply(point), other.apply(one.apply(point))) < 1e-4);
        assert!(apart(one.then(one.inverse()).apply(point), point) < 1e-4);
        assert!((one.scale() - 1.5).abs() < 1e-6 && (one.angle() - 0.3).abs() < 1e-6);
        assert_eq!(Shift { a: 0.0, b: 0.0, x: 5.0, y: 5.0 }.inverse(), Shift::IDENTITY);
        assert_eq!(Shift::IDENTITY.apply(point), point);
    }

    #[test]
    fn the_camera_is_found_also_in_other_light() {
        let before = moved(W, H, Shift::IDENTITY, |v| v);
        for (shift, gain, add) in [
            (turned(1.0, 0.0, 0.3, -0.45), 1.0, 0.0),
            (turned(1.02, 0.02, -6.3, 4.2), 1.0, 0.0),
            (turned(0.99, -0.01, 41.7, -23.4), 1.0, 0.0),
            (turned(1.0, 0.01, 5.5, 3.25), 0.6, 30.0),
        ] {
            let (found, sure) = camera(&before, &moved(W, H, shift, |v| v * gain + add));
            for point in [[200.0, 120.0], [20.0, 20.0]] {
                let off = apart(found.apply(point), shift.apply(point));
                assert!(off < 0.1, "{shift:?} became {found:?}, off by {off}");
            }
            assert!(sure > 0.8, "{shift:?}: {sure}");
        }
        assert_eq!(camera(&before, &before).0, Shift::IDENTITY);
    }

    #[test]
    fn a_slow_move_adds_up() {
        let at = |i: usize| Shift { x: 0.16 * i as f32, y: -0.21 * i as f32, ..Shift::IDENTITY };
        let film: Vec<Pyramid> = (0..25).map(|i| moved(W, H, at(i), |v| v)).collect();
        let whole = film.windows(2).fold(Shift::IDENTITY, |whole, pair| whole.then(camera(&pair[0], &pair[1]).0));
        let off = apart(whole.apply([200.0, 120.0]), at(24).apply([200.0, 120.0]));
        assert!(off < 0.05, "off by {off}");
    }

    #[test]
    fn something_in_front_does_not_move_the_camera() {
        // 38 % of the picture.
        let film = |x: f64, world: Shift| {
            let back = Exact::from(world).inverse().unwrap();
            picture(W, H, |px, py| {
                if (px - 200.0 - x).abs() < 120.0 && (py - 120.0).abs() < 76.0 {
                    return spots(2, px - x, py);
                }
                let [px, py] = back.apply([px, py]);
                spots(1, px, py)
            })
        };
        let world = turned(1.0, 0.004, 1.6, -0.7);
        for x in [0.0, 1.0, 9.0] {
            let (found, sure) = camera(&film(0.0, Shift::IDENTITY), &film(x, world));
            let off = apart(found.apply([200.0, 120.0]), world.apply([200.0, 120.0]));
            assert!(off < 0.1 && sure > 0.3, "{x}: off by {off}, {sure}");
        }
    }

    /// The mean of some moments between two places, as while the shutter is open.
    fn blurred(w: usize, h: usize, from: [f64; 2], to: [f64; 2], value: impl Fn(f64, f64) -> f64) -> Pyramid {
        picture(w, h, |x, y| {
            let at = |i: f64| value(x - from[0] - (to[0] - from[0]) * i, y - from[1] - (to[1] - from[1]) * i);
            (0..10).map(|i| at((i as f64 + 0.5) / 10.0)).sum::<f64>() / 10.0
        })
    }

    #[test]
    fn a_soft_background_counts_more_than_the_sharp_thing_in_front() {
        let film = |x: f64, world: [f64; 2]| {
            picture(W * 2, H * 2, |px, py| {
                if (px - 400.0 - x).abs() < 190.0 && py > 90.0 {
                    return spots(2, px - x, py);
                }
                spots(1, (px - world[0]) / 14.0, (py - world[1]) / 14.0) * 0.8
            })
        };
        for world in [[0.0, 0.0], [1.6, -0.9]] {
            let (found, sure) = camera(&film(0.0, [0.0; 2]), &film(-2.5, world));
            let off = apart(found.apply([400.0, 240.0]), [400.0 + world[0] as f32, 240.0 + world[1] as f32]);
            assert!(off < 0.3 && sure > 0.3, "{world:?}: off by {off}, {sure}");
        }
    }

    #[test]
    fn a_page_that_scrolls_does_not_move_the_camera() {
        let film = |y: f64| {
            picture(W * 2, H * 2, |px, py| if px > 220.0 && py > 60.0 && py < 460.0 { spots(2, px, py + y) } else { spots(1, px, py) })
        };
        for y in [3.0, 7.0, 40.0] {
            let (found, sure) = camera(&film(0.0), &film(y));
            assert!(apart(found.apply([400.0, 240.0]), [400.0, 240.0]) < 0.05 && sure > 0.0, "{y}: {found:?}, {sure}");
        }
    }

    #[test]
    fn a_wall_of_tiles_is_not_mistaken_for_its_neighbours() {
        let tiles = |x: f64, y: f64| {
            let gap = |v: f64| (3.0 - (v.rem_euclid(40.0) - 20.0).abs()).clamp(0.0, 1.0);
            spots(4, x, y) * 0.05 + 80.0 + 120.0 * gap(x).max(gap(y))
        };
        let at = |i: usize| [9.0 * (i as f64 * 1.3).sin(), 11.0 * (i as f64 * 0.9).cos()];
        let film: Vec<Pyramid> = (0..12).map(|i| picture(W, H, |x, y| tiles(x - at(i)[0], y - at(i)[1]))).collect();
        let mut tracker = Tracker::new(&film[0], [155.0, 75.0, 90.0, 90.0]);
        for i in 1..film.len() {
            let way = |from: usize| [(at(i)[0] - at(from)[0]) as f32, (at(i)[1] - at(from)[1]) as f32];
            let (found, _) = camera(&film[i - 1], &film[i]);
            assert!(apart(found.apply([0.0, 0.0]), way(i - 1)) < 0.2, "{i}: {found:?} for {:?}", way(i - 1));
            let seen = tracker.next(&film[i]);
            let off = apart(seen.place.apply(MIDDLE), [MIDDLE[0] + way(0)[0], MIDDLE[1] + way(0)[1]]);
            assert!(!seen.is_lost && off < 0.2, "{i}: {seen:?}, off by {off}");
        }
    }

    #[test]
    fn a_shaken_camera_is_found_in_blurred_frames() {
        let ways = [[0.0, 0.0], [26.0, 9.0], [2.0, -14.0], [-20.0, 12.0]];
        let fine = |x: f64, y: f64| 0.5 * spots(1, x, y) + 0.5 * spots(6, x * 2.5, y * 2.5);
        for ends in ways.windows(3) {
            // The shutter is open for half of the way.
            let middle = |a: [f64; 2], b: [f64; 2]| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            let film = |from: [f64; 2], to: [f64; 2]| blurred(W, H, middle(from, to), to, fine);
            let (found, sure) = camera(&film(ends[0], ends[1]), &film(ends[1], ends[2]));
            let place = |from: [f64; 2], to: [f64; 2]| middle(middle(from, to), to);
            let (one, other) = (place(ends[0], ends[1]), place(ends[1], ends[2]));
            let way = [(other[0] - one[0]) as f32, (other[1] - one[1]) as f32];
            let off = apart(found.apply([200.0, 120.0]), [200.0 + way[0], 120.0 + way[1]]);
            assert!(off < 1.0 && sure > 0.3, "{way:?}: {found:?}, off by {off}, {sure}");
        }
    }

    #[test]
    fn nothing_to_go_by_gives_no_move() {
        let nothing = (Shift::IDENTITY, 0.0);
        let one = moved(W, H, Shift::IDENTITY, |v| v);
        let (cut, black) = (picture(W, H, |x, y| spots(7, x, y)), picture(W, H, |_, _| 0.0));
        for (before, after) in [(&one, &cut), (&one, &black), (&black, &one), (&black, &black)] {
            assert_eq!(camera(before, after), nothing);
        }
        assert_eq!(camera(&one, &picture(H, W, |x, y| spots(1, x, y))), nothing);
    }

    #[test]
    fn a_thing_is_followed_without_drift() {
        let still = Shift::IDENTITY;
        let mut tracker = Tracker::new(&thing(still, still, 1e4), BOX);
        for i in 1..=60 {
            let t = i as f64;
            let (scale, angle) = (1.0 + 0.4 * (t * 0.07).sin(), 0.4 * (t * 0.05).sin());
            let middle = Exact::by(-MIDDLE[0] as f64, -MIDDLE[1] as f64);
            let to = Exact::by(MIDDLE[0] as f64 + 60.0 * (t * 0.09).sin(), MIDDLE[1] as f64 + 25.0 * (t * 0.13).sin());
            let place = Shift::from(middle.then(Exact::from(turned(scale, angle, 0.0, 0.0))).then(to));
            let seen = tracker.next(&thing(place, turned(1.0, 0.0, -1.3 * t, 0.4 * t), 1e4));
            let off = apart(seen.place.apply(MIDDLE), place.apply(MIDDLE));
            assert!(!seen.is_lost && seen.sure > 0.6 && off < 0.3, "{i}: {seen:?}, off by {off}");
            assert!((seen.place.scale() / place.scale() - 1.0).abs() < 0.01, "{i}: {} for {}", seen.place.scale(), place.scale());
            assert!((seen.place.angle() - place.angle()).abs() < 0.006, "{i}: {} for {}", seen.place.angle(), place.angle());
        }
    }

    #[test]
    fn a_covered_thing_is_found_again() {
        let still = Shift::IDENTITY;
        let mut tracker = Tracker::new(&thing(still, still, 1e4), BOX);
        let mut lost = 0;
        for i in 1..=45 {
            let place = Shift { x: 1.5 * i as f32, ..still };
            // The bar comes from the right and covers everything for some frames.
            let bar = 500.0 - 22.0 * i as f64 + if (16..30).contains(&i) { 22.0 * (i as f64 - 16.0) } else { 0.0 };
            let bar = if i >= 30 { bar - 60.0 } else { bar };
            let seen = tracker.next(&thing(place, still, bar));
            lost += usize::from(seen.is_lost);
            if !(12..34).contains(&i) {
                let off = apart(seen.place.apply(MIDDLE), place.apply(MIDDLE));
                assert!(!seen.is_lost && off < 0.4, "{i}: {seen:?}, off by {off}");
            }
        }
        assert!(lost >= 8, "lost in {lost} frames");
    }

    #[test]
    fn a_thing_that_is_gone_is_not_seen() {
        let still = Shift::IDENTITY;
        let mut tracker = Tracker::new(&thing(still, still, 1e4), BOX);
        let empty = picture(W, H, |x, y| spots(5, x, y));
        for _ in 0..40 {
            let seen = tracker.next(&empty);
            assert!(seen.is_lost && seen.sure < 0.5, "{seen:?}");
        }
        let place = Shift { x: -90.0, y: 30.0, ..still };
        let found = (0..12).map(|_| tracker.next(&thing(place, still, 1e4))).find(|seen| !seen.is_lost);
        assert!(found.is_some_and(|seen| apart(seen.place.apply(MIDDLE), place.apply(MIDDLE)) < 0.3), "{found:?}");
    }

    #[test]
    fn any_size_and_any_numbers_are_taken() {
        let sizes = [[0, 0], [1, 1], [1, 90], [2, 3], [90, 1], [17, 16], [33, 40], [64, 65], [300, 9]];
        let odd = [0.0, -50.0, 3.0, 1e9, -1e9, f32::NAN, f32::INFINITY, f32::MIN_POSITIVE];
        for [w, h] in sizes {
            let frames: Vec<Pyramid> = (0..3).map(|i| picture(w, h, |x, y| spots(i / 2, x + i as f64, y))).collect();
            let (shift, sure) = camera(&frames[0], &frames[1]);
            assert!(Exact::from(shift).is_finite() && (0.0..=1.0).contains(&sure));
            for i in 0..odd.len() {
                let area = [odd[i], odd[(i + 1) % 8], odd[(i * 3 + 2) % 8], odd[(i * 5 + 3) % 8]];
                for area in [area, [0.0, 0.0, w as f32, h as f32]] {
                    let mut tracker = Tracker::new(&frames[0], area);
                    for frame in frames.iter().chain([&picture(40, 30, |x, y| spots(1, x, y))]) {
                        let seen = tracker.next(frame);
                        assert!(Exact::from(seen.place).is_finite() && (0.0..=1.0).contains(&seen.sure), "{w}x{h} {area:?}: {seen:?}");
                    }
                }
            }
        }
        // Fewer pixels than the size says.
        let short = Pyramid::new(&Grey { w: 40, h: 40, px: vec![9; 70] });
        assert_eq!(camera(&short, &short), (Shift::IDENTITY, 0.0));
    }
}
