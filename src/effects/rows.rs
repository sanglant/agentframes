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
//! - `Taker` reads each point once from the `Way` of a picture that is moved, turned or enlarged, which is faster but not for
//!   pictures that get much smaller; `shrunk` makes those, and `Stretched` reads them again at the size they had.
//! - `Slider` moves each row to the side by a way of its own, which is faster still.
//! - `Around` gives sums of the colours for the points beside, above and below each one, for `steepness` (edges) and `nearby`.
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

    pub(crate) fn points(&self, y: usize, row: &mut [Points]) {
        split(self.row(y), row);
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
pub(crate) fn split(from: &[u8], row: &mut [Points]) {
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

/// Every point read once from its place in the picture.
pub(crate) fn resized(image: &Image, to: [i32; 2]) -> Option<Image> {
    let image = readable(image)?;
    let mut from = Stretched::new(&image, to)?;
    written(to, false, |y, row| from.row(y, row))
}

/// A picture that is read row by row as if it had another size.
pub(crate) struct Stretched<'a> {
    from: Bytes<'a>,
    places: [Vec<f32>; 2],
    step: f32,
    /// Two rows of the picture in their new width, and which ones, for a picture that gets higher: most rows then lie between the
    /// same two as the one before.
    wide: [Vec<Points>; 2],
    ready: [i32; 2],
}

impl<'a> Stretched<'a> {
    pub(crate) fn new(image: &'a Image, to: [i32; 2]) -> Option<Stretched<'a>> {
        let steps = [image.width() as f32 / to[0] as f32, image.height() as f32 / to[1] as f32];
        let mut places = [line(to[0]), line(to[0])];
        places[0].iter_mut().enumerate().for_each(|(x, place)| *place = (x as f32 + 0.5) * steps[0]);
        let wide = [(); 2].map(|_| if steps[1] < 0.8 { Points::row(to[0]) } else { Vec::new() });
        Some(Stretched { from: Bytes::of(image)?, places, step: steps[1], wide, ready: [-1; 2] })
    }

    pub(crate) fn row(&mut self, y: usize, row: &mut [Points]) {
        let at = (y as f32 + 0.5) * self.step;
        if self.wide[0].is_empty() {
            return self.widened(at, row);
        }
        let at = (at - 0.5).clamp(0.0, self.from.height as f32 - 1.0);
        let above = at.floor() as i32;
        let below = (above + 1).min(self.from.height - 1);
        if self.ready[1] == above {
            self.wide.swap(0, 1);
            self.ready.swap(0, 1);
        }
        for (i, which) in [above, below].into_iter().enumerate() {
            if self.ready[i] != which {
                let mut wide = std::mem::take(&mut self.wide[i]);
                self.widened(which as f32 + 0.5, &mut wide);
                (self.wide[i], self.ready[i]) = (wide, which);
            }
        }
        between(row, [&self.wide[0], &self.wide[1]], at - above as f32);
    }

    fn widened(&mut self, y: f32, row: &mut [Points]) {
        self.places[1].fill(y);
        taken(row, &self.from, Beyond::Edge, [&self.places[0], &self.places[1]]);
    }
}

#[inline(always)]
fn on_the_way(from: &[f32; LANES], to: &[f32; LANES], share: f32) -> [f32; LANES] {
    let mut now = [0.0; LANES];
    for i in 0..LANES {
        now[i] = from[i] + (to[i] - from[i]) * share;
    }
    now
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn between(row: &mut [Points], [above, below]: [&[Points]; 2], share: f32) {
    for ((to, above), below) in row.iter_mut().zip(above).zip(below) {
        to.r = on_the_way(&above.r, &below.r, share);
        to.g = on_the_way(&above.g, &below.g, share);
        to.b = on_the_way(&above.b, &below.b, share);
        to.a = on_the_way(&above.a, &below.a, share);
    }
}

/// Rows that are moved to the side, each by a way of its own.
pub(crate) struct Slider {
    /// The colours and the opacity of a row, with room on both sides for as far as it can go.
    parts: [Vec<f32>; 4],
    room: usize,
}

impl Slider {
    pub(crate) fn new(width: i32, farthest: f32) -> Slider {
        let room = farthest.ceil().max(0.0) as usize + 2;
        Slider { parts: [(); 4].map(|_| vec![0.0; line(width).len() + 2 * room]), room }
    }

    /// Moves the row to the right by `far`. With `ends`, the first and the last point of what moves, their colours go on beyond
    /// them and everything outside of them stays; otherwise nothing comes in.
    pub(crate) fn row(&mut self, row: &mut [Points], far: f32, ends: Option<[usize; 2]>) {
        let room = self.room;
        apart(row, self.parts.each_mut().map(|part| &mut part[room..]));
        let far = far.clamp(1.5 - room as f32, room as f32 - 1.5);
        let long = row.len() * LANES;
        let mut outside = Vec::new();
        if let Some([first, last]) = ends {
            outside = (0..first).chain(last + 1..long).map(|x| (x, row[x / LANES].at(x % LANES))).collect();
            for part in &mut self.parts {
                let (left, right) = (part[room + first], part[room + last]);
                part[..room + first].fill(left);
                part[room + last + 1..].fill(right);
            }
        } else {
            for part in &mut self.parts {
                part[..room].fill(0.0);
                part[room + long..].fill(0.0);
            }
        }
        let from = (room as f32 - far).floor();
        slid(row, self.parts.each_ref().map(|part| &part[from as usize..]), room as f32 - far - from);
        for (x, color) in outside {
            row[x / LANES].put(x % LANES, color);
        }
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn apart(row: &[Points], [r, g, b, a]: [&mut [f32]; 4]) {
    let parts = r.as_chunks_mut().0.iter_mut().zip(g.as_chunks_mut().0).zip(b.as_chunks_mut().0).zip(a.as_chunks_mut().0);
    for (points, (((r, g), b), a)) in row.iter().zip(parts) {
        (*r, *g, *b, *a) = (points.r, points.g, points.b, points.a);
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn slid(row: &mut [Points], [r, g, b, a]: [&[f32]; 4], share: f32) {
    for (block, points) in row.iter_mut().enumerate() {
        let at = block * LANES;
        let one = |part: &[f32]| {
            let both = part[at..].first_chunk::<{ LANES + 1 }>().expect("there is room on both sides");
            let (now, next) = (both.first_chunk().expect("the first ones"), both.last_chunk().expect("the last ones"));
            on_the_way(now, next, share)
        };
        points.r = one(r);
        points.g = one(g);
        points.b = one(b);
        points.a = one(a);
    }
}

/// A copy that is `by` times smaller. Every step halves at most, so that no point is left out.
pub(crate) fn shrunk(image: &Image, by: f32) -> Option<Image> {
    let to = [image.width(), image.height()].map(|side| (side as f32 / by).ceil().max(1.0) as i32);
    let mut now = image.clone();
    while [now.width(), now.height()] != to {
        let next = [to[0].max((now.width() + 1) / 2), to[1].max((now.height() + 1) / 2)];
        now = resized(&now, next)?;
    }
    Some(now)
}

/// The mean colours of cells, row by row, whose columns and rows end at these points.
pub(crate) fn means(from: &Bytes, columns: &[usize], lines: &[usize]) -> Vec<[f32; 4]> {
    let mut all = Vec::with_capacity(columns.len() * lines.len());
    let mut sums = vec![[0u32; 4]; columns.len()];
    let mut top = 0;
    for bottom in lines {
        sums.fill([0; 4]);
        (top..*bottom).for_each(|y| summed(&mut sums, from.row(y), columns));
        let mut left = 0;
        for ([b, g, r, a], right) in sums.iter().zip(columns) {
            let part = 1.0 / (((right - left) * (bottom - top)).max(1) as f32 * 255.0);
            all.push([r, g, b, a].map(|sum| *sum as f32 * part));
            left = *right;
        }
        top = *bottom;
    }
    all
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn summed(sums: &mut [[u32; 4]], row: &[u8], columns: &[usize]) {
    let mut left = 0;
    for (sum, right) in sums.iter_mut().zip(columns) {
        for point in row[left * 4..right * 4].as_chunks::<4>().0 {
            for c in 0..4 {
                sum[c] += u32::from(point[c]);
            }
        }
        left = *right;
    }
}

/// Light that spreads by about `radius`, made from smaller and smaller copies. It comes smaller than the picture.
pub(crate) fn spread_light(image: &Image, radius: f32) -> Option<Image> {
    let mut copies = vec![shrunk(image, (radius / 6.0).max(1.0))?];
    for i in 0..3 {
        copies.push(shrunk(&copies[i], 2.0)?);
    }
    let mut all = copies.pop()?;
    while let Some(finer) = copies.pop() {
        let mut coarser = Stretched::new(&all, [finer.width(), finer.height()])?;
        let mut other = Points::row(finer.width());
        let next = each_row(&finer, false, |y, row| {
            coarser.row(y, &mut other);
            mixed(row, &other, 0.6);
        })?;
        all = next;
    }
    Some(all)
}

/// `share` of the other row.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
pub(crate) fn mixed(row: &mut [Points], other: &[Points], share: f32) {
    Points::change_pair(row, other, [] as [&[f32]; 0], |a, b, _| {
        [a[0] + (b[0] - a[0]) * share, a[1] + (b[1] - a[1]) * share, a[2] + (b[2] - a[2]) * share, a[3] + (b[3] - a[3]) * share]
    });
}

/// Where the points of a picture that is moved, turned or of another size come from: `x = right[0] * x + down[0] * y + first[0]`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Way {
    first: [f32; 2],
    right: [f32; 2],
    down: [f32; 2],
}

impl Way {
    /// For a picture that is turned by `angle` (radians) and enlarged around `middle`, and then moved by `by`.
    pub(crate) fn new(middle: [f32; 2], angle: f32, scale: [f32; 2], by: [f32; 2]) -> Way {
        let (sin, cos) = angle.sin_cos();
        let (right, down) = ([cos / scale[0], -sin / scale[1]], [sin / scale[0], cos / scale[1]]);
        let from = [middle[0] + by[0], middle[1] + by[1]];
        Way { first: [0, 1].map(|i| middle[i] - right[i] * from[0] - down[i] * from[1]), right, down }
    }

    /// The places for the row `y`.
    pub(crate) fn places(&self, y: usize, [xs, ys]: [&mut [f32]; 2]) {
        let y = y as f32 + 0.5;
        ramp(xs, self.first[0] + self.down[0] * y, self.right[0]);
        ramp(ys, self.first[1] + self.down[1] * y, self.right[1]);
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn ramp(places: &mut [f32], first: f32, step: f32) {
    for (x, place) in places.iter_mut().enumerate() {
        *place = first + (x as i32 as f32 + 0.5) * step;
    }
}

/// A picture that is read from other places row by row, each point once.
pub(crate) struct Taker<'a> {
    from: Bytes<'a>,
    beyond: Beyond,
    pub(crate) places: [Vec<f32>; 2],
}

impl<'a> Taker<'a> {
    pub(crate) fn new(image: &'a Image, beyond: Beyond, width: i32) -> Option<Taker<'a>> {
        Some(Taker { from: Bytes::of(image)?, beyond, places: [line(width), line(width)] })
    }

    pub(crate) fn row(&mut self, y: usize, way: &Way, row: &mut [Points]) {
        let [xs, ys] = &mut self.places;
        way.places(y, [xs, ys]);
        self.read(row);
    }

    /// Only the blocks `part` of the row, for a picture of which little is seen.
    pub(crate) fn part(&mut self, y: usize, way: &Way, row: &mut [Points], part: std::ops::Range<usize>) {
        let [xs, ys] = &mut self.places;
        way.places(y, [xs, ys]);
        let from = part.start * LANES;
        taken(&mut row[part], &self.from, self.beyond, [&self.places[0][from..], &self.places[1][from..]]);
    }

    /// From the `places` as they are.
    pub(crate) fn read(&self, row: &mut [Points]) {
        taken(row, &self.from, self.beyond, [&self.places[0], &self.places[1]]);
    }
}

/// `N` sums of the colours and the opacity, for the points around each point: those `far` to the left, right, above and below.
pub(crate) struct Around<'a, const N: usize> {
    from: Bytes<'a>,
    far: usize,
    weights: [[f32; 4]; N],
    /// The last `2 * far + 1` rows, each longer by `far` on both sides.
    rows: Vec<[Vec<f32>; N]>,
    ready: usize,
    points: Vec<Points>,
}

impl<'a, const N: usize> Around<'a, N> {
    pub(crate) fn new(image: &'a Image, far: usize, weights: [[f32; 4]; N]) -> Option<Around<'a, N>> {
        let from = Bytes::of(image)?;
        let row = || [(); N].map(|_| vec![0.0; line(from.width).len() + 2 * far]);
        let rows = (0..2 * far + 1).map(|_| row()).collect();
        Some(Around { from, far, weights, rows, ready: 0, points: Points::row(from.width) })
    }

    /// The rows above, at and below `y`, which has to come in its order. The point `x` is at `x + far`.
    pub(crate) fn row(&mut self, y: usize) -> [[&[f32]; 3]; N] {
        let last = self.from.height as usize - 1;
        let count = self.rows.len();
        while self.ready <= (y + self.far).min(last) {
            split(self.from.row(self.ready), &mut self.points);
            for (to, weights) in self.rows[self.ready % count].iter_mut().zip(&self.weights) {
                weigh(&self.points, *weights, &mut to[self.far..]);
                let (first, end) = (to[self.far], to[self.far + self.from.width as usize - 1]);
                to[..self.far].fill(first);
                to[self.far + self.from.width as usize..].fill(end);
            }
            self.ready += 1;
        }
        let rows = [y.saturating_sub(self.far), y, (y + self.far).min(last)];
        std::array::from_fn(|i| rows.map(|y| self.rows[y % count][i].as_slice()))
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn weigh(row: &[Points], [r, g, b, a]: [f32; 4], to: &mut [f32]) {
    for (points, to) in row.iter().zip(to.as_chunks_mut::<LANES>().0) {
        let mut sums = [0.0; LANES];
        for i in 0..LANES {
            sums[i] = points.r[i] * r + points.g[i] * g + points.b[i] * b + points.a[i] * a;
        }
        *to = sums;
    }
}

/// How steeply the numbers rise or fall at each point, from rows of `Around`: 1 for an edge from 0 to 1.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
pub(crate) fn steepness([above, own, below]: [&[f32]; 3], far: usize, to: &mut [f32]) {
    let long = to.len();
    let (a0, a1, a2) = (&above[..long], &above[far..][..long], &above[2 * far..][..long]);
    let (b0, b2) = (&own[..long], &own[2 * far..][..long]);
    let (c0, c1, c2) = (&below[..long], &below[far..][..long], &below[2 * far..][..long]);
    for x in 0..long {
        let across = a2[x] + 2.0 * b2[x] + c2[x] - a0[x] - 2.0 * b0[x] - c0[x];
        let down = c0[x] + 2.0 * c1[x] + c2[x] - a0[x] - 2.0 * a1[x] - a2[x];
        to[x] = (across * across + down * down).sqrt() * 0.25;
    }
}

/// The mean of each point with those around it, which count less the farther they are.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
pub(crate) fn nearby([above, own, below]: [&[f32]; 3], far: usize, to: &mut [f32]) {
    let long = to.len();
    let (a0, a1, a2) = (&above[..long], &above[far..][..long], &above[2 * far..][..long]);
    let (b0, b1, b2) = (&own[..long], &own[far..][..long], &own[2 * far..][..long]);
    let (c0, c1, c2) = (&below[..long], &below[far..][..long], &below[2 * far..][..long]);
    for x in 0..long {
        to[x] = (a0[x] + a2[x] + c0[x] + c2[x] + 2.0 * (a1[x] + b0[x] + b2[x] + c1[x]) + 4.0 * b1[x]) * 0.0625;
    }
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

/// The angle of a point as `atan2` gives it.
#[inline(always)]
pub(crate) fn angle(y: f32, x: f32) -> f32 {
    use std::f32::consts::{FRAC_PI_2, PI};
    let (long, short) = (x.abs().max(y.abs()), x.abs().min(y.abs()));
    let t = short / long.max(1e-30);
    let s = t * t;
    let sum = 0.999_995_6 + s * (-0.332_994_6 + s * (0.195_635_93 + s * (-0.121_239_07 + s * (0.057_477_314 - s * 0.013_480_47))));
    let near = t * sum;
    let quarter = if y.abs() > x.abs() { FRAC_PI_2 - near } else { near };
    (if x < 0.0 { PI - quarter } else { quarter }).copysign(y)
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
    fn means_and_neighbours_are_what_they_are_called() {
        let image = colorful([37, 21]);
        let from = Bytes::of(&image).unwrap();
        let means = means(&from, &[10, 37], &[4, 21]);
        let plain = |x: std::ops::Range<usize>, y: std::ops::Range<usize>, channel: usize| {
            let all: Vec<f32> =
                y.flat_map(|y| x.clone().map(move |x| (x, y))).map(|(x, y)| f32::from(from.row(y)[x * 4 + channel]) / 255.0).collect();
            all.iter().sum::<f32>() / all.len() as f32
        };
        assert!((means[0][2] - plain(0..10, 0..4, 0)).abs() < 1e-4 && (means[3][0] - plain(10..37, 4..21, 2)).abs() < 1e-4);

        // An edge that runs down between two columns, two points wide on both sides.
        let half = picture([37, 21], |x, _| if x < 20 { [0, 0, 0, 255] } else { [255; 4] });
        let mut around = Around::new(&half, 2, [[1.0, 0.0, 0.0, 0.0]]).unwrap();
        let mut steep = line(37);
        for y in 0..21 {
            steepness(around.row(y)[0], 2, &mut steep);
            let found: Vec<usize> = (0..37).filter(|x| steep[*x] > 0.5).collect();
            assert_eq!(found, [18, 19, 20, 21], "{y}");
        }
    }

    #[test]
    fn rows_slide_and_small_pictures_grow_as_if_each_point_was_read() {
        let image = colorful([37, 21]);
        let from = Bytes::of(&image).unwrap();
        for far in [-4.3, 0.0, 0.5, 7.0] {
            let slid = |ends: Option<[usize; 2]>| {
                let mut slider = Slider::new(37, 8.0);
                written([37, 21], false, |y, row| {
                    from.points(y, row);
                    slider.row(row, far, ends);
                })
            };
            for (beyond, ends) in [(Beyond::Nothing, None), (Beyond::Edge, Some([0, 36]))] {
                let read = moved(&image, beyond, |_, xs, _| xs.iter_mut().for_each(|x| *x -= far)).unwrap();
                let is_near = |a: &[u8; 4], b: &[u8; 4]| a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 1);
                assert!(levels(&slid(ends).unwrap()).iter().zip(&levels(&read)).all(|(a, b)| is_near(a, b)), "{far} {beyond:?}");
            }
            let kept = levels(&slid(Some([10, 20])).unwrap());
            assert!((0..37).filter(|x| !(10..=20).contains(x)).all(|x| kept[37 * 3 + x] == levels(&image)[37 * 3 + x]), "{far}");
        }
        for to in [[80, 50], [30, 27], [111, 64]] {
            let mut fast = Stretched::new(&image, to).unwrap();
            assert!(!fast.wide[0].is_empty());
            let mut exact = Stretched { wide: [Vec::new(), Vec::new()], ..Stretched::new(&image, to).unwrap() };
            let one = levels(&written(to, false, |y, row| fast.row(y, row)).unwrap());
            let other = levels(&written(to, false, |y, row| exact.row(y, row)).unwrap());
            assert!(one.iter().zip(&other).all(|(a, b)| a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 1)), "{to:?}");
        }
    }

    #[test]
    fn a_way_leads_back_to_where_a_point_was() {
        let way = Way::new([10.0, 20.0], 0.7, [2.0, 2.0], [3.0, -4.0]);
        let (mut xs, mut ys) = (line(64), line(64));
        // What was 5 to the right of the middle is now 10 away from it, turned, and moved.
        let now = [10.0 + 3.0 + 10.0 * 0.7f32.cos(), 20.0 - 4.0 + 10.0 * 0.7f32.sin()];
        way.places(now[1] as usize, [&mut xs, &mut ys]);
        let off = [now[0] - (now[0].floor() + 0.5), now[1] - (now[1].floor() + 0.5)];
        let (x, y) = (xs[now[0] as usize], ys[now[0] as usize]);
        assert!((x - 15.0).hypot(y - 20.0) < off[0].hypot(off[1]) / 2.0 + 1e-3, "{x} {y}");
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
        for i in -100..100 {
            let (y, x) = (i as f32 * 0.07).sin_cos();
            assert!((angle(y * 3.0, x * 3.0) - (y * 3.0).atan2(x * 3.0)).abs() < 3e-5, "angle({y}, {x})");
        }
    }
}
