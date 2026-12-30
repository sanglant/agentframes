//! Pictures that are calculated row by row. Skia interprets a shader on the processor, so a loop like these takes about a tenth of
//! its time. All colours are multiplied by their opacity and go from 0 to 1.
//!
//! - `each_row` changes a picture, `each_pair` lets the row of a picture read that of another one of the same size, and
//!   `written` makes a picture of any size, whose row still holds the one before. `dither` hides the steps between 256 levels,
//!   for what changes slowly.
//! - What happens to a row belongs in a function of its own with `#[multiversion(…)]` that calls `Points::change` or one of its
//!   sisters: only there the loop is compiled for wide registers. What it calls needs `#[inline(always)]`, and `.map` of an array
//!   inside the loop can be left out of it, which costs ten times as much. `sin`, `exp` or `powf` of the standard library would
//!   keep it slow; those at the end of this file do not. A slice that is read by its place is slow too, so `change_with` hands over the
//!   numbers of lines, which have to come from `line` to be long enough.
//! - `Reader` takes the points of its rows, which have to come in their order, from other places of a `readable` picture; `moved`
//!   does so for a whole picture. `places` gets the number of a row and changes x and y of its points, which are their own at
//!   first. As in a shader, the middle of the first point is 0.5. Where the places of neighbours lie further apart than one
//!   point, the mean of up to 4 x 4 reads is taken.
//! - `Coarse` holds numbers that change slowly, worked out for few points and read in between: `first` is the point of the picture
//!   on which the first of them lies, `step` the way to the next one.
//! - `softened` spreads such numbers by a bell curve. Beyond the edges lies 0, or with `around` the other side.

use multiversion::multiversion;
use skia_safe::{surfaces, AlphaType, ColorType, Image, ImageInfo, Surface};

pub(crate) const LANES: usize = 16;

pub(crate) fn line(width: i32) -> Vec<f32> {
    vec![0.0; (width as usize).next_multiple_of(LANES)]
}

#[derive(Clone, Default)]
pub(crate) struct Points {
    pub(crate) r: [f32; LANES],
    pub(crate) g: [f32; LANES],
    pub(crate) b: [f32; LANES],
    pub(crate) a: [f32; LANES],
}

impl Points {
    pub(crate) fn row(width: i32) -> Vec<Points> {
        vec![Points::default(); (width as usize).div_ceil(LANES)]
    }

    #[inline(always)]
    fn at(&self, i: usize) -> [f32; 4] {
        [self.r[i], self.g[i], self.b[i], self.a[i]]
    }

    #[inline(always)]
    fn put(&mut self, i: usize, color: [f32; 4]) {
        [self.r[i], self.g[i], self.b[i], self.a[i]] = color;
    }

    #[inline(always)]
    pub(crate) fn change(row: &mut [Points], mut work: impl FnMut([f32; 4]) -> [f32; 4]) {
        for points in row {
            for i in 0..LANES {
                points.put(i, work(points.at(i)));
            }
        }
    }

    #[inline(always)]
    pub(crate) fn change_with<T: Copy, const N: usize>(
        row: &mut [Points],
        lines: [&[T]; N],
        mut work: impl FnMut([f32; 4], [T; N]) -> [f32; 4],
    ) {
        for (block, points) in row.iter_mut().enumerate() {
            let lines = blocks(lines, block);
            for i in 0..LANES {
                points.put(i, work(points.at(i), lines.map(|line| line[i])));
            }
        }
    }

    #[inline(always)]
    pub(crate) fn change_pair<T: Copy, const N: usize>(
        row: &mut [Points],
        other: &[Points],
        lines: [&[T]; N],
        mut work: impl FnMut([f32; 4], [f32; 4], [T; N]) -> [f32; 4],
    ) {
        for (block, (points, other)) in row.iter_mut().zip(other).enumerate() {
            let lines = blocks(lines, block);
            for i in 0..LANES {
                points.put(i, work(points.at(i), other.at(i), lines.map(|line| line[i])));
            }
        }
    }
}

#[inline(always)]
fn blocks<T, const N: usize>(lines: [&[T]; N], block: usize) -> [&[T; LANES]; N] {
    lines.map(|line| line[block * LANES..].first_chunk().expect("a line is as long as the row"))
}

fn empty([width, height]: [i32; 2]) -> Option<Surface> {
    surfaces::raster(&ImageInfo::new((width, height), ColorType::BGRA8888, AlphaType::Premul, None), None, None)
}

pub(crate) fn written(size: [i32; 2], dither: bool, mut work: impl FnMut(usize, &mut [Points])) -> Option<Image> {
    let mut surface = empty(size)?;
    let mut to = surface.peek_pixels()?;
    let (long, wide) = (to.row_bytes(), size[0] as usize * 4);
    let bytes = to.bytes_mut()?;
    let mut row = Points::row(size[0]);
    let mut rounds = line(size[0]);
    for y in 0..size[1] as usize {
        work(y, &mut row);
        if dither {
            interleaved_gradient_noise(&mut rounds, y);
        }
        join(&row, &rounds, &mut bytes[y * long..][..wide]);
    }
    Some(surface.image_snapshot())
}

pub(crate) fn each_row(image: &Image, dither: bool, mut work: impl FnMut(usize, &mut [Points])) -> Option<Image> {
    let image = readable(image)?;
    let from = Bytes::of(&image)?;
    written([from.width, from.height], dither, |y, row| {
        split(from.row(y), row);
        work(y, row);
    })
}

pub(crate) fn each_pair(
    image: &Image,
    other: &Image,
    dither: bool,
    mut work: impl FnMut(usize, &mut [Points], &[Points]),
) -> Option<Image> {
    let (image, other) = (readable(image)?, readable(other)?);
    let (from, beside) = (Bytes::of(&image)?, Bytes::of(&other)?);
    let mut second = Points::row(beside.width);
    written([from.width, from.height], dither, |y, row| {
        split(from.row(y), row);
        split(beside.row(y), &mut second);
        work(y, row, &second);
    })
}

pub(crate) fn readable(image: &Image) -> Option<Image> {
    if image.peek_pixels().is_some_and(|pixels| pixels.color_type() == ColorType::BGRA8888) {
        return Some(image.clone());
    }
    let mut surface = empty([image.width(), image.height()])?;
    surface.canvas().draw_image(image, (0, 0), None);
    Some(surface.image_snapshot())
}

#[derive(Clone, Copy)]
pub(crate) struct Bytes<'a> {
    bytes: &'a [u8],
    long: usize,
    pub(crate) width: i32,
    pub(crate) height: i32,
}

impl<'a> Bytes<'a> {
    pub(crate) fn of(image: &'a Image) -> Option<Bytes<'a>> {
        let pixels = image.peek_pixels()?;
        let is_known = pixels.color_type() == ColorType::BGRA8888;
        is_known.then_some(Bytes { bytes: pixels.bytes()?, long: pixels.row_bytes(), width: image.width(), height: image.height() })
    }

    pub(crate) fn row(&self, y: usize) -> &'a [u8] {
        &self.bytes[y * self.long..][..self.width as usize * 4]
    }

    fn point(&self, x: i32, y: i32) -> u32 {
        if !(0..self.width).contains(&x) || !(0..self.height).contains(&y) {
            return 0;
        }
        let point = self.bytes[y as usize * self.long + x as usize * 4..].first_chunk();
        point.map_or(0, |point| u32::from_le_bytes(*point))
    }
}

/// Rounds a number from 0 to 8 million. `as` also checks for numbers that do not fit, which keeps a loop from being fast.
#[inline(always)]
pub(crate) fn whole(x: f32) -> u32 {
    (x + 8_388_608.0).to_bits() & 0x7f_ffff
}

/// The method of Jimenez, kept off -0.5 and 0.5 so that whole levels stay what they are.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn interleaved_gradient_noise(rounds: &mut [f32], y: usize) {
    for (x, round) in rounds.iter_mut().enumerate() {
        let at = 0.06711056 * x as i32 as f32 + 0.00583715 * y as f32;
        let uneven = 52.982_918 * (at - at.floor());
        *round = 0.98 * (uneven - uneven.floor() - 0.5);
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn split(from: &[u8], row: &mut [Points]) {
    for (bytes, points) in from.chunks(LANES * 4).zip(row) {
        let mut block = [0; LANES * 4];
        match bytes.first_chunk() {
            Some(whole) => block = *whole,
            None => block[..bytes.len()].copy_from_slice(bytes),
        }
        for (i, point) in block.as_chunks::<4>().0.iter().enumerate() {
            let point = u32::from_le_bytes(*point);
            points.put(i, [part(point, 16), part(point, 8), part(point, 0), part(point, 24)]);
        }
    }
}

#[inline(always)]
fn part(point: u32, shift: u32) -> f32 {
    (point >> shift & 255) as i32 as f32 * (1.0 / 255.0)
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn join(row: &[Points], rounds: &[f32], to: &mut [u8]) {
    for ((points, rounds), bytes) in row.iter().zip(rounds.as_chunks().0).zip(to.chunks_mut(LANES * 4)) {
        let mut opacity = points.a;
        for a in &mut opacity {
            *a = a.clamp(0.0, 1.0);
        }
        let (b, g) = (levels(&points.b, &opacity, rounds), levels(&points.g, &opacity, rounds));
        let (r, a) = (levels(&points.r, &opacity, rounds), levels(&opacity, &opacity, rounds));
        let mut block = [0; LANES * 4];
        for (i, point) in block.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *point = (b[i] | g[i] << 8 | r[i] << 16 | a[i] << 24).to_le_bytes();
        }
        match bytes.first_chunk_mut() {
            Some(whole) => *whole = block,
            None => bytes.copy_from_slice(&block[..bytes.len()]),
        }
    }
}

#[inline(always)]
fn levels(channel: &[f32; LANES], opacity: &[f32; LANES], rounds: &[f32; LANES]) -> [u32; LANES] {
    let mut levels = [0; LANES];
    for i in 0..LANES {
        levels[i] = whole((channel[i].min(opacity[i]) * 255.0 + rounds[i]).max(0.0)) & 255;
    }
    levels
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Beyond {
    Nothing,
    Edge,
    Mirror,
}

pub(crate) struct Reader<'a> {
    from: Bytes<'a>,
    beyond: Beyond,
    now: [Vec<f32>; 2],
    next: [Vec<f32>; 2],
    ready: Option<usize>,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(image: &'a Image, beyond: Beyond, width: i32) -> Option<Reader<'a>> {
        let lines = || [line(width), line(width)];
        Some(Reader { from: Bytes::of(image)?, beyond, now: lines(), next: lines(), ready: None })
    }

    pub(crate) fn row(&mut self, y: usize, row: &mut [Points], mut places: impl FnMut(usize, &mut [f32], &mut [f32])) {
        let mut place = |y: usize, [xs, ys]: &mut [Vec<f32>; 2]| {
            xs.iter_mut().enumerate().for_each(|(x, place)| *place = x as f32 + 0.5);
            ys.fill(y as f32 + 0.5);
            places(y, xs, ys);
        };
        if self.ready != Some(y) {
            place(y, &mut self.next);
        }
        std::mem::swap(&mut self.now, &mut self.next);
        place(y + 1, &mut self.next);
        self.ready = Some(y + 1);
        read(row, &self.from, self.beyond, [&self.now[0], &self.now[1]], [&self.next[0], &self.next[1]]);
    }
}

pub(crate) fn moved(image: &Image, beyond: Beyond, mut places: impl FnMut(usize, &mut [f32], &mut [f32])) -> Option<Image> {
    let image = readable(image)?;
    let mut reader = Reader::new(&image, beyond, image.width())?;
    written([image.width(), image.height()], false, |y, row| reader.row(y, row, &mut places))
}

const PLAIN: f32 = 1.5;
const JUMP: f32 = 24.0;

/// Reads each point once, from places as those of a `Reader`.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
pub(crate) fn taken(row: &mut [Points], from: &Bytes, beyond: Beyond, places: [&[f32]; 2]) {
    for (block, points) in row.iter_mut().enumerate() {
        let [xs, ys] = blocks(places, block);
        read_block(points, from, beyond, xs, ys);
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn read(row: &mut [Points], from: &Bytes, beyond: Beyond, now: [&[f32]; 2], next: [&[f32]; 2]) {
    for (block, points) in row.iter_mut().enumerate() {
        let ([x, y], [x_below, y_below]) = (blocks(now, block), blocks(next, block));
        let (mut across, mut down) = ([ahead(x), ahead(y)], [*x_below, *y_below]);
        let mut is_plain = true;
        for i in 0..LANES {
            (across[0][i], across[1][i]) = (across[0][i] - x[i], across[1][i] - y[i]);
            (down[0][i], down[1][i]) = (down[0][i] - x[i], down[1][i] - y[i]);
            let wide = across[0][i] * across[0][i] + across[1][i] * across[1][i];
            let tall = down[0][i] * down[0][i] + down[1][i] * down[1][i];
            is_plain &= (wide <= PLAIN * PLAIN) & (tall <= PLAIN * PLAIN);
        }
        let (mut wide, mut tall) = (1, 1);
        if !is_plain {
            (wide, tall) = reads(&mut across, &mut down);
        }
        let mut sum = Points::default();
        for part in 0..wide * tall {
            let right = ((part % wide) as f32 + 0.5) / wide as f32 - 0.5;
            let below = ((part / wide) as f32 + 0.5) / tall as f32 - 0.5;
            let (mut xs, mut ys) = ([0.0; LANES], [0.0; LANES]);
            for i in 0..LANES {
                xs[i] = x[i] + across[0][i] * right + down[0][i] * below;
                ys[i] = y[i] + across[1][i] * right + down[1][i] * below;
            }
            read_block(points, from, beyond, &xs, &ys);
            if wide * tall == 1 {
                break;
            }
            let share = 1.0 / (wide * tall) as f32;
            for i in 0..LANES {
                sum.r[i] += points.r[i] * share;
                sum.g[i] += points.g[i] * share;
                sum.b[i] += points.b[i] * share;
                sum.a[i] += points.a[i] * share;
            }
        }
        if wide * tall > 1 {
            points.clone_from(&sum);
        }
    }
}

#[inline(always)]
fn ahead(from: &[f32; LANES]) -> [f32; LANES] {
    let mut ahead = [2.0 * from[LANES - 1] - from[LANES - 2]; LANES];
    ahead[..LANES - 1].copy_from_slice(&from[1..]);
    ahead
}

fn reads(across: &mut [[f32; LANES]; 2], down: &mut [[f32; LANES]; 2]) -> (i32, i32) {
    let (mut wide, mut tall) = (1.0f32, 1.0f32);
    for i in 0..LANES {
        let sides = [across[0][i].hypot(across[1][i]), down[0][i].hypot(down[1][i])];
        // Neighbours that come from quite different places are on both sides of a cut, not on a small picture.
        if sides[0].max(sides[1]) < JUMP {
            (wide, tall) = (wide.max(sides[0]), tall.max(sides[1]));
        } else {
            [across[0][i], across[1][i], down[0][i], down[1][i]] = [0.0; 4];
        }
    }
    let count = |side: f32| (side - PLAIN + 1.0).ceil().clamp(1.0, 4.0) as i32;
    (count(wide), count(tall))
}

#[inline(always)]
fn read_block(points: &mut Points, from: &Bytes, beyond: Beyond, xs: &[f32; LANES], ys: &[f32; LANES]) {
    let (left, right) = places_on(xs, from.width, beyond);
    let (top, down) = places_on(ys, from.height, beyond);
    let (mut is_inside, mut is_outside) = (true, true);
    for i in 0..LANES {
        is_inside &= (left[i] >= 0) & (left[i] < from.width - 1) & (top[i] >= 0) & (top[i] < from.height - 1);
        is_outside &= (left[i] < -1) | (left[i] >= from.width) | (top[i] < -1) | (top[i] >= from.height);
    }
    if is_outside {
        *points = Points::default();
        return;
    }
    let (mut above, mut below) = ([[0u32; LANES]; 2], [[0u32; LANES]; 2]);
    if is_inside {
        for i in 0..LANES {
            let at = top[i] as usize * from.long + left[i] as usize * 4;
            let two = |at: usize| u64::from_le_bytes(*from.bytes[at..].first_chunk().expect("both points are inside"));
            let (upper, lower) = (two(at), two(at + from.long));
            (above[0][i], above[1][i]) = (upper as u32, (upper >> 32) as u32);
            (below[0][i], below[1][i]) = (lower as u32, (lower >> 32) as u32);
        }
    } else {
        for i in 0..LANES {
            (above[0][i], above[1][i]) = (from.point(left[i], top[i]), from.point(left[i] + 1, top[i]));
            (below[0][i], below[1][i]) = (from.point(left[i], top[i] + 1), from.point(left[i] + 1, top[i] + 1));
        }
    }
    for (channel, shift) in [(&mut points.r, 16), (&mut points.g, 8), (&mut points.b, 0), (&mut points.a, 24)] {
        for i in 0..LANES {
            let (a, b) = (part(above[0][i], shift), part(above[1][i], shift));
            let (c, d) = (part(below[0][i], shift), part(below[1][i], shift));
            let (upper, lower) = (a + (b - a) * right[i], c + (d - c) * right[i]);
            channel[i] = upper + (lower - upper) * down[i];
        }
    }
}

#[inline(always)]
fn places_on(at: &[f32; LANES], size: i32, beyond: Beyond) -> ([i32; LANES], [f32; LANES]) {
    let long = size as f32;
    let inside = |at: f32| (at - 0.5).max(0.0).min(long - 1.0);
    match beyond {
        Beyond::Nothing => split_places(at, long + 2.0, |at| (at - 0.5).max(-3.0).min(long + 2.0)),
        Beyond::Edge => split_places(at, long - 2.0, inside),
        Beyond::Mirror => split_places(at, long - 2.0, |at| inside((at - 2.0 * long * (at / (2.0 * long) + 0.5).floor()).abs())),
    }
}

#[inline(always)]
fn split_places(at: &[f32; LANES], last: f32, kept: impl Fn(f32) -> f32) -> ([i32; LANES], [f32; LANES]) {
    let (mut before, mut share) = ([0; LANES], [0.0; LANES]);
    for i in 0..LANES {
        let at = kept(at[i]);
        let first = at.floor().min(last);
        share[i] = at - first;
        before[i] = whole(first + 4.0) as i32 - 4;
    }
    (before, share)
}

pub(crate) struct Coarse {
    numbers: Vec<f32>,
    width: usize,
    cells: Vec<Cell>,
    step: f32,
    first: f32,
    between: Vec<f32>,
}

struct Cell {
    start: usize,
    end: usize,
    before: usize,
    share: f32,
    slope: f32,
}

impl Coarse {
    pub(crate) fn new(numbers: Vec<f32>, width: usize, step: f32, first: f32, points: usize) -> Coarse {
        let last = width as f32 - 1.0;
        let mut cells: Vec<Cell> = Vec::new();
        for x in 0..points.next_multiple_of(LANES) {
            let at = (x as f32 - first) / step;
            let inside = at.clamp(0.0, last);
            let before = inside.floor().min(last - 1.0).max(0.0);
            let (before, share, slope) = (before as usize, inside - before, if at == inside { 1.0 / step } else { 0.0 });
            match cells.last_mut() {
                Some(cell) if (cell.before, cell.slope) == (before, slope) => cell.end = x + 1,
                _ => cells.push(Cell { start: x, end: x + 1, before, share, slope }),
            }
        }
        Coarse { numbers, width, cells, step, first, between: vec![0.0; width + 1] }
    }

    pub(crate) fn row(&mut self, y: usize, to: &mut [f32]) {
        let height = self.numbers.len() / self.width;
        let at = ((y as f32 - self.first) / self.step).clamp(0.0, height as f32 - 1.0);
        let above = at.floor() as usize;
        let below = (above + 1).min(height - 1);
        let line = |y: usize| &self.numbers[y * self.width..][..self.width];
        mean_of(&mut self.between, line(above), line(below), at - at.floor());
        spread(to, &self.between, &self.cells);
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn mean_of(to: &mut [f32], above: &[f32], below: &[f32], share: f32) {
    for ((to, above), below) in to.iter_mut().zip(above).zip(below) {
        *to = above + (below - above) * share;
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn spread(to: &mut [f32], from: &[f32], cells: &[Cell]) {
    let mut ramp = [0.0; LANES];
    for (i, ramp) in ramp.iter_mut().enumerate() {
        *ramp = i as f32;
    }
    for cell in cells {
        let (now, way) = (from[cell.before], from[cell.before + 1] - from[cell.before]);
        for start in (cell.start..cell.end).step_by(LANES) {
            let share = cell.share + (start - cell.start) as f32 * cell.slope;
            // More than the cell is written, because a fixed number is fast; the next cell corrects it.
            if let Some(chunk) = to[start..].first_chunk_mut::<LANES>() {
                for i in 0..LANES {
                    chunk[i] = now + way * (share + ramp[i] * cell.slope);
                }
            } else {
                for (to, i) in to[start..].iter_mut().zip(ramp) {
                    *to = now + way * (share + i * cell.slope);
                }
            }
        }
    }
}

pub(crate) fn softened(numbers: &[f32], width: usize, sigma: f32, around: bool) -> Vec<f32> {
    let (reach, height) = ((sigma * 3.0).ceil() as isize, numbers.len() / width);
    let mut weights: Vec<f32> = (-reach..=reach).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma).max(0.001)).exp()).collect();
    let sum: f32 = weights.iter().sum();
    weights.iter_mut().for_each(|weight| *weight /= sum);
    let place = |at: isize, size: usize| {
        if around {
            Some(at.rem_euclid(size as isize) as usize)
        } else {
            usize::try_from(at).ok().filter(|at| *at < size)
        }
    };
    let mut across = vec![0.0; numbers.len()];
    let mut line = vec![0.0; width + 2 * reach as usize];
    for (from, to) in numbers.chunks_exact(width).zip(across.chunks_exact_mut(width)) {
        line.iter_mut().zip(-reach..).for_each(|(x, at)| *x = place(at, width).map_or(0.0, |at| from[at]));
        weights.iter().enumerate().for_each(|(i, weight)| add(to, &line[i..i + width], *weight));
    }
    let mut down = vec![0.0; numbers.len()];
    for (y, to) in down.chunks_exact_mut(width).enumerate() {
        for (weight, by) in weights.iter().zip(-reach..) {
            if let Some(from) = place(y as isize + by, height) {
                add(to, &across[from * width..][..width], *weight);
            }
        }
    }
    down
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
pub(crate) fn add(to: &mut [f32], from: &[f32], share: f32) {
    to.iter_mut().zip(from).for_each(|(to, from)| *to += from * share);
}

#[inline(always)]
pub(crate) fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline(always)]
pub(crate) fn sin(x: f32) -> f32 {
    use std::f32::consts::TAU;
    let turn = x / TAU - (x / TAU + 0.5).floor();
    let x = (0.25 - (0.25 - turn.abs()).abs()) * TAU;
    let square = x * x;
    let sum = 1.0 - square / 6.0 * (1.0 - square / 20.0 * (1.0 - square / 42.0 * (1.0 - square / 72.0 * (1.0 - square / 110.0))));
    (x * sum).copysign(turn)
}

#[inline(always)]
pub(crate) fn cos(x: f32) -> f32 {
    sin(x + std::f32::consts::FRAC_PI_2)
}

#[inline(always)]
pub(crate) fn exp2(x: f32) -> f32 {
    let x = x.clamp(-126.0, 126.0);
    let whole_part = (x + 0.5).floor();
    let f = (x - whole_part) * std::f32::consts::LN_2;
    let part = 1.0 + f * (1.0 + f / 2.0 * (1.0 + f / 3.0 * (1.0 + f / 4.0 * (1.0 + f / 5.0 * (1.0 + f / 6.0)))));
    part * f32::from_bits((whole(whole_part + 127.0)) << 23)
}

#[inline(always)]
pub(crate) fn exp(x: f32) -> f32 {
    exp2(x * std::f32::consts::LOG2_E)
}

#[inline(always)]
pub(crate) fn power(x: f32, y: f32) -> f32 {
    let bits = x.max(1e-30).to_bits() as i32;
    let whole = (bits - 0x3f35_04f3) >> 23;
    let part = f32::from_bits((bits - (whole << 23)) as u32);
    let t = (part - 1.0) / (part + 1.0);
    let log = whole as f32 + t * (2.885_39 + t * t * (0.961_796_7 + t * t * (0.577_078 + t * t * 0.412_198_6)));
    exp2(log * y)
}

#[cfg(test)]
mod tests {
    use skia_safe::{images, Data};

    use super::*;

    fn picture(size: [i32; 2], color: impl Fn(i32, i32) -> [u8; 4]) -> Image {
        let points = (0..size[1]).flat_map(|y| (0..size[0]).map(move |x| (x, y)));
        let bytes: Vec<u8> = points.flat_map(|(x, y)| color(x, y)).collect();
        let info = ImageInfo::new((size[0], size[1]), ColorType::BGRA8888, AlphaType::Premul, None);
        images::raster_from_data(&info, Data::new_copy(&bytes), size[0] as usize * 4).unwrap()
    }

    fn levels(image: &Image) -> Vec<[u8; 4]> {
        let bytes = Bytes::of(image).unwrap();
        (0..image.height() as usize).flat_map(|y| bytes.row(y).as_chunks::<4>().0.to_vec()).collect()
    }

    fn colorful(size: [i32; 2]) -> Image {
        picture(size, |x, y| [(x * 5) as u8 / 2, (y * 7) as u8 / 2, (x * y) as u8 / 2, 128 + (x * 3 + y) as u8 / 2])
    }

    #[test]
    fn what_stays_in_its_place_stays_as_it_is() {
        for size in [[1, 1], [2, 3], [16, 4], [37, 21]] {
            let image = colorful(size);
            assert_eq!(levels(&each_row(&image, false, |_, _| ()).unwrap()), levels(&image));
            assert_eq!(levels(&each_row(&image, true, |_, _| ()).unwrap()), levels(&image));
            assert_eq!(levels(&each_pair(&image, &image, false, |_, row, other| row.clone_from_slice(other)).unwrap()), levels(&image));
            for beyond in [Beyond::Nothing, Beyond::Edge, Beyond::Mirror] {
                assert_eq!(levels(&moved(&image, beyond, |_, _, _| ()).unwrap()), levels(&image), "{size:?} {beyond:?}");
            }
        }
    }

    #[test]
    fn beyond_the_edges_lies_what_was_asked_for() {
        let image = colorful([37, 21]);
        let own = levels(&image);
        for (beyond, x, y) in [(Beyond::Nothing, None, None), (Beyond::Edge, Some(0), Some(20)), (Beyond::Mirror, Some(19), Some(11))] {
            let done = levels(
                &moved(&image, beyond, |_, xs, ys| {
                    xs.iter_mut().for_each(|x| *x -= 20.0);
                    ys.iter_mut().for_each(|y| *y += 10.0);
                })
                .unwrap(),
            );
            assert_eq!(done[3 * 37 + 25], own[13 * 37 + 5], "{beyond:?}");
            assert_eq!(done[3 * 37], x.map_or([0; 4], |x| own[13 * 37 + x]), "{beyond:?}");
            assert_eq!(done[20 * 37 + 25], y.map_or([0; 4], |y| own[y * 37 + 5]), "{beyond:?}");
        }
        let far = moved(&image, Beyond::Nothing, |_, xs, ys| {
            xs.fill(f32::NAN);
            ys.fill(1e30);
        });
        assert!(levels(&far.unwrap()).iter().all(|point| *point == [0; 4]));
    }

    #[test]
    fn between_points_and_in_the_small_their_mean_is_read() {
        let lines = picture([64, 40], |x, _| if x % 2 == 0 { [255; 4] } else { [0, 0, 0, 255] });
        let half = levels(&moved(&lines, Beyond::Edge, |_, xs, _| xs.iter_mut().for_each(|x| *x += 0.5)).unwrap());
        assert_eq!(half[10 * 64 + 20], [128, 128, 128, 255]);
        for shrink in [2.0, 3.0, 3.7] {
            let small = moved(&lines, Beyond::Nothing, |_, xs, ys| {
                xs.iter_mut().for_each(|x| *x = 32.0 + (*x - 32.0) * shrink);
                ys.iter_mut().for_each(|y| *y = 20.0 + (*y - 20.0) * shrink);
            });
            let small = levels(&small.unwrap());
            assert!(small[20 * 64 + 26..20 * 64 + 38].iter().all(|point| point[0].abs_diff(128) < 45 && point[3] == 255), "{shrink}");
        }
    }

    #[test]
    fn the_fast_functions_are_exact_enough() {
        let near = |fast: f32, exact: f32, what: &str, x: f32, y: f32| {
            assert!((fast - exact).abs() < 3e-6 * exact.abs().max(1.0), "{what}({x}, {y}): {fast}, not {exact}");
        };
        for i in -200..=200 {
            let x = i as f32 * 0.037;
            near(sin(x), x.sin(), "sin", x, 0.0);
            near(cos(x), x.cos(), "cos", x, 0.0);
            near(exp(x), x.exp(), "exp", x, 0.0);
        }
        for x in [1e-6, 0.003, 0.2, 0.5, 0.75, 1.0, 1.7, 4.0] {
            for y in [0.05, 0.3, 0.5, 1.0, 2.2] {
                near(power(x, y), x.powf(y), "power", x, y);
            }
        }
        assert!(power(0.0, 1.0) < 1e-6);
    }
}
