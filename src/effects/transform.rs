//! Effects that show the picture again, moved, larger or many times, and the reader that they share with those that bend it.

use std::cell::OnceCell;

use multiversion::multiversion;
use skia_safe::{images, AlphaType, ColorType, Data, FilterMode, IRect, Image, ImageInfo, Rect, SamplingOptions};

use super::{choice, never, none, number, paint, switch, Field, Given, Section, Spec};

/// Each point is blue, green, red and opacity, the colours multiplied by it.
pub(super) struct Points {
    pub w: usize,
    pub h: usize,
    pub all: Vec<[u8; 4]>,
}

impl Points {
    pub fn empty(w: usize, h: usize) -> Points {
        Points { w, h, all: vec![[0; 4]; w * h] }
    }

    pub fn of(image: &Image) -> Option<Points> {
        Points::part(image, IRect::from_wh(image.width(), image.height()))
    }

    pub fn part(image: &Image, area: IRect) -> Option<Points> {
        let (w, h) = (usize::try_from(area.width()).ok()?, usize::try_from(area.height()).ok()?);
        let mut points = Points::empty(w, h);
        let bytes = points.all.as_flattened_mut();
        image.read_pixels(&info(w, h), bytes, w * 4, (area.left, area.top), skia_safe::image::CachingHint::Allow).then_some(points)
    }

    pub fn image(&self) -> Option<Image> {
        images::raster_from_data(&info(self.w, self.h), Data::new_copy(self.all.as_flattened()), self.w * 4)
    }
}

fn info(w: usize, h: usize) -> ImageInfo {
    ImageInfo::new((w as i32, h as i32), ColorType::BGRA8888, AlphaType::Premul, None)
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Around {
    Nothing,
    Again,
    Mirrored,
}

const PAD: usize = 3;

struct Level {
    w: usize,
    h: usize,
    line: usize,
    all: Vec<[u8; 4]>,
}

pub(super) struct Reader {
    around: [Around; 2],
    size: [f32; 2],
    levels: [OnceCell<Level>; 9],
}

impl Level {
    fn new(points: &[[u8; 4]], w: usize, h: usize, around: [Around; 2]) -> Level {
        let line = w + 2 * PAD;
        let mut all = vec![[0; 4]; line * (h + 2 * PAD)];
        for y in 0..h {
            all[(y + PAD) * line + PAD..][..w].copy_from_slice(&points[y * w..][..w]);
        }
        let beyond = |i: usize, n: usize, around: Around| match around {
            Around::Again => (i + n * PAD - PAD) % n,
            _ if i < PAD => (PAD - 1 - i).min(n - 1),
            _ => (2 * n + PAD - 1).saturating_sub(i).min(n - 1),
        };
        if around[0] != Around::Nothing {
            for row in all.chunks_exact_mut(line) {
                for x in (0..PAD).chain(PAD + w..line) {
                    row[x] = row[PAD + beyond(x, w, around[0])];
                }
            }
        }
        if around[1] != Around::Nothing {
            for y in (0..PAD).chain(PAD + h..h + 2 * PAD) {
                let from = (PAD + beyond(y, h, around[1])) * line;
                all.copy_within(from..from + line, y * line);
            }
        }
        Level { w, h, line, all }
    }

    fn half(&self, around: [Around; 2]) -> Level {
        let (w, h) = (self.w.div_ceil(2), self.h.div_ceil(2));
        let mut points = vec![[0; 4]; w * h];
        for (y, row) in points.chunks_exact_mut(w).enumerate() {
            let upper = &self.all[(2 * y + PAD) * self.line + PAD..][..2 * w];
            let lower = &self.all[(2 * y + 1 + PAD) * self.line + PAD..][..2 * w];
            for ((to, a), b) in row.iter_mut().zip(upper.chunks_exact(2)).zip(lower.chunks_exact(2)) {
                for c in 0..4 {
                    to[c] = ((u16::from(a[0][c]) + u16::from(a[1][c]) + u16::from(b[0][c]) + u16::from(b[1][c]) + 2) / 4) as u8;
                }
            }
        }
        Level::new(&points, w, h, around)
    }

    fn split(at: f32, n: usize) -> (usize, f32) {
        let at = at.clamp(-1.499, n as f32 + 1.499) + PAD as f32 - 0.5;
        let whole = at as i32;
        (whole as usize, at - whole as f32)
    }
}

/// `x`, `y`, and how soft to read along both: 0 is a sharp Catmull-Rom, 1 a B-spline, which covers two points for one.
type Place = [f32; 4];

const SHARES: [[f32; 8]; 257] = {
    let mut all = [[0.0; 8]; 257];
    let mut i = 0;
    while i < all.len() {
        let f = i as f32 / 256.0;
        let sharp = cubic(f);
        let (g, f2, f3) = (1.0 - f, f * f, f * f * f);
        let soft = [g * g * g / 6.0, (3.0 * f3 - 6.0 * f2 + 4.0) / 6.0, (3.0 * (f + f2 - f3) + 1.0) / 6.0, f3 / 6.0];
        let mut c = 0;
        while c < 4 {
            (all[i][c], all[i][c + 4]) = (sharp[c], soft[c] - sharp[c]);
            c += 1;
        }
        i += 1;
    }
    all
};

pub(super) const fn cubic(f: f32) -> [f32; 4] {
    let (f2, f3) = (f * f, f * f * f);
    [-0.5 * f3 + f2 - 0.5 * f, 1.5 * f3 - 2.5 * f2 + 1.0, -1.5 * f3 + 2.0 * f2 + 0.5 * f, 0.5 * f3 - 0.5 * f2]
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn read(level: &Level, places: &[Place], colors: &mut [[f32; 4]]) {
    for (color, [x, y, soft_x, soft_y]) in colors.iter_mut().zip(places) {
        let ((left, fx), (top, fy)) = (Level::split(*x, level.w), Level::split(*y, level.h));
        let (across, down) = (&SHARES[(fx * 256.0 + 0.5) as usize & 511], &SHARES[(fy * 256.0 + 0.5) as usize & 511]);
        let mut sum = [0.0; 4];
        for j in 0..4 {
            let row = &level.all[(top + j - 1) * level.line + left - 1..][..4];
            let mut line = [0.0; 4];
            for i in 0..4 {
                let share = across[i] + across[i + 4] * soft_x;
                for c in 0..4 {
                    line[c] += f32::from(row[i][c]) * share;
                }
            }
            let share = down[j] + down[j + 4] * soft_y;
            for c in 0..4 {
                sum[c] += line[c] * share;
            }
        }
        *color = sum;
    }
}

const MOST_READS: f32 = 12.0;

impl Reader {
    pub fn new(points: &Points, around: [Around; 2]) -> Reader {
        let levels: [OnceCell<Level>; 9] = Default::default();
        let _ = levels[0].set(Level::new(&points.all, points.w, points.h, around));
        Reader { around, size: [points.w as f32, points.h as f32], levels }
    }

    fn level(&self, i: usize) -> &Level {
        self.levels[i].get_or_init(|| self.level(i - 1).half(self.around))
    }

    /// All that falls into one new point has to count, or the picture flickers as soon as something moves.
    fn parts(&self, right: [f32; 2], down: [f32; 2]) -> (usize, f32, [f32; 2], [f32; 2]) {
        const POINTS_PER_READ: f32 = 1.7;
        let (short, long) = if squared(right) < squared(down) { (right, down) } else { (down, right) };
        let deepest = (self.size[0].max(self.size[1]).log2() as usize).min(self.levels.len() - 1);
        let level = (length(short).max(length(long) / (MOST_READS * POINTS_PER_READ)).max(1.0).log2() as usize).min(deepest);
        let k = 1.0 / (1 << level) as f32;
        let count = (length(long) * k / POINTS_PER_READ).ceil().clamp(1.0, MOST_READS);
        let step = long.map(|v| v / count);
        (level, count, step, std::array::from_fn(|i| softness((step[i] * step[i] + short[i] * short[i]) * k * k)))
    }

    fn inside(&self, at: [f32; 2]) -> [f32; 2] {
        let fold = |i: usize| match (self.around[i], at[i], self.size[i]) {
            (Around::Nothing, v, _) => v,
            (Around::Again, v, n) => v.rem_euclid(n),
            (Around::Mirrored, v, n) => n - (v.rem_euclid(2.0 * n) - n).abs(),
        };
        [fold(0), fold(1)]
    }

    fn is_empty(&self, at: [f32; 2], widest: f32) -> bool {
        (0..2).any(|i| {
            let beyond = (-at[i]).max(at[i] - self.size[i]) - 2.0;
            self.around[i] == Around::Nothing && beyond > 0.0 && beyond * beyond > widest
        })
    }

    fn way_between(&self, a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|i| match (b[i] - a[i], self.size[i]) {
            (way, n) if self.around[i] == Around::Again => way - n * (way / n).round(),
            (way, _) => way,
        })
    }
}

fn softness(covered: f32) -> f32 {
    if covered <= 1.0 {
        0.0
    } else {
        ((covered.sqrt() - 1.0) * 1.5).min(1.0)
    }
}

fn length(way: [f32; 2]) -> f32 {
    squared(way).sqrt()
}

fn squared([x, y]: [f32; 2]) -> f32 {
    x * x + y * y
}

struct Batch<T> {
    jobs: Vec<(usize, T, usize)>,
    places: Vec<Place>,
}

pub(super) fn warp<T: Copy>(
    onto: &mut Points,
    reader: &Reader,
    from: impl Fn(f32, f32) -> Option<([f32; 2], T)>,
    put: impl Fn(&mut [u8; 4], [f32; 4], T),
) {
    let w = onto.w;
    let ask = |y: usize, row: &mut Vec<Option<([f32; 2], T)>>| {
        row.clear();
        row.extend((0..=w).map(|x| from(x as f32 + 0.5, y as f32 + 0.5)));
    };
    let (mut row, mut next) = (Vec::with_capacity(w + 1), Vec::with_capacity(w + 1));
    let mut batches: Vec<Batch<T>> = (0..reader.levels.len()).map(|_| Batch { jobs: Vec::new(), places: Vec::new() }).collect();
    let mut colors = Vec::new();
    ask(0, &mut next);
    for (y, line) in onto.all.chunks_exact_mut(w).enumerate() {
        std::mem::swap(&mut row, &mut next);
        ask(y + 1, &mut next);
        let mut down = [0.0, 1.0];
        for x in 0..w {
            let Some((at, with)) = row[x] else { continue };
            let to = |other: Option<([f32; 2], T)>| other.map(|(other, _)| reader.way_between(at, other));
            let right =
                to(row[x + 1]).or_else(|| x.checked_sub(1).and_then(|x| to(row[x])).map(|way| way.map(|v| -v))).unwrap_or([1.0, 0.0]);
            down = to(next[x]).unwrap_or(down);
            if reader.is_empty(at, squared(right).max(squared(down))) {
                continue;
            }
            let covered: [f32; 2] = std::array::from_fn(|i| right[i] * right[i] + down[i] * down[i]);
            if covered[0].max(covered[1]) <= 4.0 {
                batches[0].jobs.push((x, with, 1));
                let [x, y] = reader.inside(at);
                batches[0].places.push([x, y, softness(covered[0]), softness(covered[1])]);
                continue;
            }
            let (level, count, step, [soft_x, soft_y]) = reader.parts(right, down);
            let k = 1.0 / (1 << level) as f32;
            batches[level].jobs.push((x, with, count as usize));
            for i in 0..count as usize {
                let way = i as f32 + 0.5 - count / 2.0;
                let [x, y] = reader.inside([at[0] + step[0] * way, at[1] + step[1] * way]);
                batches[level].places.push([x * k, y * k, soft_x, soft_y]);
            }
        }
        for (level, batch) in batches.iter_mut().enumerate().filter(|(_, batch)| !batch.jobs.is_empty()) {
            colors.resize(batch.places.len().max(colors.len()), [0.0; 4]);
            read(reader.level(level), &batch.places, &mut colors);
            let mut rest = &colors[..];
            for (x, with, count) in batch.jobs.drain(..) {
                let (own, others) = rest.split_at(count);
                rest = others;
                let color = if count == 1 { own[0] } else { mean(own) };
                put(&mut line[x], color, with);
            }
            batch.places.clear();
        }
    }
}

/// A new picture of a part of another one that is moved, turned and of another size: the middle of its first point lies at `first` of the
/// old picture, and `right` and `down` lead to the next ones. What lies outside of the old picture is mirrored at its edge.
pub fn window(image: &Image, (w, h): (usize, usize), first: [f32; 2], right: [f32; 2], down: [f32; 2]) -> Option<Image> {
    // Only what is seen of it is read, with room for what one point covers.
    let corner = |x: f32, y: f32| [0, 1].map(|i| first[i] + right[i] * x + down[i] * y);
    let corners = [(0.0, 0.0), (w as f32, 0.0), (0.0, h as f32), (w as f32, h as f32)].map(|(x, y)| corner(x, y));
    let room = 4.0 + 2.0 * length(right).max(length(down));
    let ends = |i: usize, most: i32| {
        let (least, far) = corners.iter().fold((f32::MAX, f32::MIN), |(a, b), corner| (a.min(corner[i]), b.max(corner[i])));
        // Its mirrored parts can come from anywhere.
        let is_inside = least >= 0.0 && far <= most as f32;
        if is_inside {
            ((least - room).floor().max(0.0) as i32, ((far + room).ceil() as i32).min(most))
        } else {
            (0, most)
        }
    };
    let ((left, end), (top, low)) = (ends(0, image.width()), ends(1, image.height()));
    let points = Points::part(image, IRect::new(left, top, end, low))?;
    let first = [first[0] - left as f32, first[1] - top as f32];
    let reader = Reader::new(&points, [Around::Mirrored; 2]);
    let mut new = Points::empty(w, h);
    let put = |to: &mut [u8; 4], color: [f32; 4]| {
        let opacity = color[3].clamp(0.0, 255.0);
        *to = [0, 1, 2, 3].map(|c| (color[c].clamp(0.0, opacity) + 0.5) as u8);
    };
    let covered = [0, 1].map(|i| right[i] * right[i] + down[i] * down[i]);
    if covered[0].max(covered[1]) > 4.0 {
        let at = |x: f32, y: f32| Some(([0, 1].map(|i| first[i] + right[i] * (x - 0.5) + down[i] * (y - 0.5)), ()));
        warp(&mut new, &reader, at, |to, color, ()| put(to, color));
        return new.image();
    }
    let soft = covered.map(softness);
    let (mut places, mut colors) = (vec![[0.0; 4]; w], vec![[0.0; 4]; w]);
    for (y, line) in new.all.chunks_exact_mut(w).enumerate() {
        let start = [0, 1].map(|i| first[i] + down[i] * y as f32);
        for (x, place) in places.iter_mut().enumerate() {
            let [x, y] = reader.inside([start[0] + right[0] * x as f32, start[1] + right[1] * x as f32]);
            *place = [x, y, soft[0], soft[1]];
        }
        read(reader.level(0), &places, &mut colors);
        line.iter_mut().zip(&colors).for_each(|(to, color)| put(to, *color));
    }
    new.image()
}

/// A picture of a part of another one in another size, not turned: point `n` across shows the place `first[0] + n * step[0]` of the old
/// picture, for `n` from `from.0` on, and the same down. One direction is made after the other, which takes a tenth of the time of
/// `window`. What lies outside of the old picture is mirrored at its edge.
pub fn scaled(image: &Image, (w, h): (usize, usize), from: (i32, i32), first: [f64; 2], step: [f64; 2]) -> Option<Image> {
    let size = [image.width(), image.height()];
    if w == 0 || h == 0 || size[0] == 0 || size[1] == 0 {
        return None;
    }
    let across = Taps::new(w, from.0, first[0], step[0], size[0]);
    let down = Taps::new(h, from.1, first[1], step[1], size[1]);
    let ends = |taps: &Taps| (*taps.places.iter().min().unwrap_or(&0), taps.places.iter().max().unwrap_or(&0) + 1);
    let ((left, right), (top, low)) = (ends(&across), ends(&down));
    let points = Points::part(image, IRect::new(left as i32, top as i32, right as i32, low as i32))?;
    let across = Taps { places: across.places.iter().map(|place| place - left).collect(), ..across };
    let mut new = Points::empty(w, h);
    // Rows that are ready across, each with its number, for as many as one new row is made of.
    let mut ready: Vec<(usize, Vec<[f32; 4]>)> = Vec::new();
    let mut spare: Vec<Vec<[f32; 4]>> = Vec::new();
    let mut wide = vec![[0.0; 4]; points.w];
    let mut sum = vec![[0.0; 4]; w];
    for (n, line) in new.all.chunks_exact_mut(w).enumerate() {
        let (rows, weights) = down.of(n);
        let mut i = 0;
        while i < ready.len() {
            if rows.contains(&ready[i].0) {
                i += 1;
            } else {
                spare.push(ready.swap_remove(i).1);
            }
        }
        for row in rows {
            if ready.iter().all(|(known, _)| known != row) {
                let mut made = spare.pop().unwrap_or_else(|| vec![[0.0; 4]; w]);
                widen(&points.all[(row - top) * points.w..][..points.w], &mut wide);
                along(&wide, &across.places, &across.weights, across.count, &mut made);
                ready.push((*row, made));
            }
        }
        sum.fill([0.0; 4]);
        for (row, weight) in rows.iter().zip(weights) {
            let made = ready.iter().find(|(known, _)| known == row).map(|(_, made)| made)?;
            add(&mut sum, made, *weight);
        }
        narrow(&sum, line);
    }
    new.image()
}

/// The old points of which each new one is made, and how much of each.
struct Taps {
    places: Vec<usize>,
    weights: Vec<f32>,
    count: usize,
}

impl Taps {
    fn new(new: usize, from: i32, first: f64, step: f64, old: i32) -> Taps {
        // As in `CubicResampler::catmull_rom`, and over as much more as the picture gets smaller.
        let cubic = |x: f64| match x.abs() {
            x if x < 1.0 => 1.0 + x * x * (1.5 * x - 2.5),
            x if x < 2.0 => 2.0 + x * (-4.0 + x * (2.5 - 0.5 * x)),
            _ => 0.0,
        };
        let wide = step.abs().max(1.0);
        let count = (4.0 * wide).ceil() as usize;
        let (mut places, mut weights) = (Vec::with_capacity(new * count), Vec::with_capacity(new * count));
        let old = i64::from(old);
        for n in 0..new {
            // The middle of the first old point lies at 0.5.
            let middle = first + (f64::from(from) + n as f64) * step - 0.5;
            let begin = (middle - 2.0 * wide).floor() as i64 + 1;
            let own: Vec<f64> = (0..count as i64).map(|i| cubic(((begin + i) as f64 - middle) / wide)).collect();
            let whole: f64 = own.iter().sum();
            weights.extend(own.iter().map(|weight| (weight / whole) as f32));
            places.extend((0..count as i64).map(|i| {
                let place = (begin + i).rem_euclid(2 * old);
                place.min(2 * old - 1 - place) as usize
            }));
        }
        Taps { places, weights, count }
    }

    fn of(&self, n: usize) -> (&[usize], &[f32]) {
        let part = n * self.count..(n + 1) * self.count;
        (&self.places[part.clone()], &self.weights[part])
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn widen(row: &[[u8; 4]], to: &mut [[f32; 4]]) {
    for (to, point) in to.iter_mut().zip(row) {
        *to = point.map(f32::from);
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn along(row: &[[f32; 4]], places: &[usize], weights: &[f32], count: usize, to: &mut [[f32; 4]]) {
    for ((to, places), weights) in to.iter_mut().zip(places.chunks_exact(count)).zip(weights.chunks_exact(count)) {
        let mut sum = [0.0f32; 4];
        for (place, weight) in places.iter().zip(weights) {
            let point = &row[*place];
            for c in 0..4 {
                sum[c] += point[c] * weight;
            }
        }
        *to = sum;
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn add(sum: &mut [[f32; 4]], row: &[[f32; 4]], weight: f32) {
    for (sum, point) in sum.iter_mut().zip(row) {
        for c in 0..4 {
            sum[c] += point[c] * weight;
        }
    }
}

/// No colour is brighter than its opacity allows.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn narrow(row: &[[f32; 4]], to: &mut [[u8; 4]]) {
    for (to, point) in to.iter_mut().zip(row) {
        let opacity = point[3].clamp(0.0, 255.0);
        for c in 0..4 {
            to[c] = (point[c].max(0.0).min(opacity) + 0.5) as u8;
        }
    }
}

fn mean(colors: &[[f32; 4]]) -> [f32; 4] {
    let sum = colors.iter().fold([0.0; 4], |sum: [f32; 4], color| std::array::from_fn(|c| sum[c] + color[c]));
    sum.map(|v| v / colors.len() as f32)
}

fn redraw(onto: &mut Points, reader: &Reader, from: impl Fn(f32, f32) -> Option<[f32; 2]>) {
    let w = onto.w;
    let (mut columns, mut places, mut colors) = (Vec::with_capacity(w), Vec::with_capacity(w), vec![[0.0; 4]; w]);
    for (y, line) in onto.all.chunks_exact_mut(w).enumerate() {
        columns.clear();
        places.clear();
        for x in 0..w {
            if let Some(at) = from(x as f32 + 0.5, y as f32 + 0.5) {
                columns.push(x);
                let [x, y] = reader.inside(at);
                places.push([x, y, 0.0, 0.0]);
            }
        }
        read(reader.level(0), &places, &mut colors);
        for (x, color) in columns.iter().zip(&colors) {
            lay(&mut line[*x], *color);
        }
    }
}

pub(super) fn lay(to: &mut [u8; 4], color: [f32; 4]) {
    let opacity = color[3].clamp(0.0, 255.0);
    let below = 1.0 - opacity / 255.0;
    for c in 0..4 {
        to[c] = (color[c].clamp(0.0, opacity) + f32::from(to[c]) * below + 0.5) as u8;
    }
}

pub(super) fn replace(to: &mut [u8; 4], color: [f32; 4], share: f32) {
    let opacity = color[3].clamp(0.0, 255.0);
    for c in 0..4 {
        let old = f32::from(to[c]);
        to[c] = (old + (color[c].clamp(0.0, opacity) - old) * share + 0.5) as u8;
    }
}

pub(super) fn whole(field: &Field) -> IRect {
    let own = field.own.round();
    IRect::from_xywh(own.left, own.top, own.width().max(1), own.height().max(1))
}

pub(super) fn is_within(area: &IRect, x: f32, y: f32) -> bool {
    x > area.left as f32 && x < area.right as f32 && y > area.top as f32 && y < area.bottom as f32
}

pub const EFFECTS: &[Spec] = &[
    Spec {
        name: "mirror",
        section: Section::Transform,
        about: "Shows one half again, mirrored.",
        params: &[choice("side", &["left", "right", "top", "bottom"], "the half that stays")],
        reach: none,
        moves: never,
        run: |image, field, given| {
            let middle = field.own.center();
            let (w, h) = (image.width() as f32, image.height() as f32);
            let (stays, flip) = match () {
                _ if given.is("side", "left") => (Rect::new(0.0, 0.0, middle.x, h), (-1.0, 1.0)),
                _ if given.is("side", "right") => (Rect::new(middle.x, 0.0, w, h), (-1.0, 1.0)),
                _ if given.is("side", "top") => (Rect::new(0.0, 0.0, w, middle.y), (1.0, -1.0)),
                _ => (Rect::new(0.0, middle.y, w, h), (1.0, -1.0)),
            };
            paint(image, |canvas| {
                let draw = || {
                    canvas.save();
                    canvas.clip_rect(stays, None, false);
                    canvas.draw_image_with_sampling_options(image, (0, 0), SamplingOptions::from(FilterMode::Linear), None);
                    canvas.restore();
                };
                draw();
                canvas.translate(middle).scale(flip).translate(-middle);
                draw();
            })
        },
    },
    Spec {
        name: "scale",
        section: Section::Transform,
        about: "Makes the picture larger or smaller within its box.",
        params: &[
            number("amount", [1.5, 0.0, 20.0], "×", "how large it gets; 1 leaves it as it is"),
            choice("direction", &["both", "horizontal", "vertical"], "which way it grows"),
            number("x", [0.5, 0.0, 1.0], "", "the point that stays, as a share of the width"),
            number("y", [0.5, 0.0, 1.0], "", "the point that stays, as a share of the height"),
            switch("crop", true, "cuts off what leaves the box, as in a zoom into a photo"),
        ],
        reach: |given, [w, h]| {
            let [across, down] = scales(given).map(|scale| scale - 1.0);
            let (x, y) = (given.n("x"), given.n("y"));
            let beyond = (across * w * x.max(1.0 - x)).max(down * h * y.max(1.0 - y));
            if given.on("crop") || beyond <= 0.0 {
                0.0
            } else {
                beyond + given.n("amount") * 2.0
            }
        },
        moves: never,
        run: |image, field, given| {
            let [across, down] = scales(given);
            if across == 1.0 && down == 1.0 {
                return Some(image.clone());
            }
            let points = Points::of(image)?;
            let mut new = Points::empty(points.w, points.h);
            if across > 0.0 && down > 0.0 {
                let [x0, y0] = field.at(given.n("x"), given.n("y"));
                let area = if given.on("crop") { whole(field) } else { IRect::from_wh(image.width(), image.height()) };
                let from = |x: f32, y: f32| is_within(&area, x, y).then(|| ([x0 + (x - x0) / across, y0 + (y - y0) / down], ()));
                warp(&mut new, &Reader::new(&points, [Around::Nothing; 2]), from, |to, color, _| lay(to, color));
            }
            new.image()
        },
    },
    Spec {
        name: "tile",
        section: Section::Transform,
        about: "Repeats the picture side by side in its box.",
        params: &[
            number("across", [3.0, 1.0, 50.0], "", "how often from left to right"),
            number("down", [3.0, 1.0, 50.0], "", "how often from top to bottom"),
            number("gap", [0.0, 0.0, 1000.0], "px", "room between the pictures"),
            switch("mirrored", false, "mirrors every second one, so that no seam is seen"),
        ],
        reach: none,
        moves: never,
        run: |image, field, given| {
            let area = whole(field);
            let count = [given.n("across"), given.n("down")];
            if count == [1.0, 1.0] {
                return Some(image.clone());
            }
            let size = [area.width() as f32, area.height() as f32];
            let gap = given.n("gap") * field.k;
            let cell: [f32; 2] = std::array::from_fn(|i| ((size[i] - (count[i] - 1.0) * gap) / count[i]).max(1.0));
            let own = Points::part(image, area)?;
            let mut small = Points::empty(cell[0].round() as usize, cell[1].round() as usize);
            let [kx, ky] = [size[0] / small.w as f32, size[1] / small.h as f32];
            let shrunk = |x: f32, y: f32| Some(([x * kx, y * ky], ()));
            warp(&mut small, &Reader::new(&own, [Around::Mirrored; 2]), shrunk, |to, color, _| lay(to, color));

            let is_mirrored = given.on("mirrored");
            let around = match () {
                _ if gap > 0.0 => Around::Nothing,
                _ if is_mirrored => Around::Mirrored,
                _ => Around::Again,
            };
            let small_size = [small.w as f32, small.h as f32];
            let within = |v: f32, i: usize| {
                let k = small_size[i] / cell[i];
                if gap == 0.0 {
                    return v * k;
                }
                let turn = ((v + gap / 2.0) / (cell[i] + gap)).floor();
                let v = (v - turn * (cell[i] + gap)) * k;
                if is_mirrored && turn % 2.0 != 0.0 {
                    small_size[i] - v
                } else {
                    v
                }
            };
            let mut new = Points::empty(image.width() as usize, image.height() as usize);
            let from = |x: f32, y: f32| is_within(&area, x, y).then(|| [within(x - area.left as f32, 0), within(y - area.top as f32, 1)]);
            redraw(&mut new, &Reader::new(&small, [around; 2]), from);
            new.image()
        },
    },
    Spec {
        name: "translate",
        section: Section::Transform,
        about: "Moves the picture, also around the edges of its box.",
        params: &[
            number("x", [0.0, -100000.0, 100000.0], "px", "how far to the right"),
            number("y", [0.0, -100000.0, 100000.0], "px", "how far down"),
            number("across", [0.0, -100.0, 100.0], "", "how far to the right, as a share of the width; added to `x`"),
            number("down", [0.0, -100.0, 100.0], "", "how far down, as a share of the height; added to `y`"),
            switch("wrap", false, "what leaves the box on one side comes back on the other"),
        ],
        reach: |given, size| {
            let [x, y] = shift(given, size);
            if given.on("wrap") {
                0.0
            } else {
                x.abs().max(y.abs()).ceil()
            }
        },
        moves: never,
        run: |image, field, given| {
            let [dx, dy] = shift(given, [field.own.width() / field.k, field.own.height() / field.k]).map(|v| v * field.k);
            if dx == 0.0 && dy == 0.0 {
                return Some(image.clone());
            }
            let mut new = Points::empty(image.width() as usize, image.height() as usize);
            if given.on("wrap") {
                let area = whole(field);
                let [left, top] = [area.left as f32 + dx, area.top as f32 + dy];
                let reader = Reader::new(&Points::part(image, area)?, [Around::Again; 2]);
                redraw(&mut new, &reader, |x, y| is_within(&area, x, y).then_some([x - left, y - top]));
            } else {
                redraw(&mut new, &Reader::new(&Points::of(image)?, [Around::Nothing; 2]), |x, y| Some([x - dx, y - dy]));
            }
            new.image()
        },
    },
];

fn scales(given: &Given) -> [f32; 2] {
    let amount = given.n("amount");
    [if given.is("direction", "vertical") { 1.0 } else { amount }, if given.is("direction", "horizontal") { 1.0 } else { amount }]
}

fn shift(given: &Given, [w, h]: [f32; 2]) -> [f32; 2] {
    [given.n("x") + given.n("across") * w, given.n("y") + given.n("down") * h]
}

#[cfg(test)]
pub(super) mod tests {
    use skia_safe::{surfaces, Color};

    use super::super::{named, Takes};
    use super::*;

    pub fn given(what: &str) -> (&'static Spec, Given) {
        let mut parts = what.split(' ');
        let spec = named(parts.next().unwrap()).unwrap_or_else(|| panic!("{what}"));
        let values: Vec<(&str, &str)> = parts.map(|part| part.split_once('=').unwrap()).collect();
        assert!(values.iter().all(|(name, _)| spec.params.iter().any(|param| param.name == *name)), "{what}");
        let find = |name: &str| values.iter().find(|(known, _)| *known == name).map(|(_, value)| *value);
        let given =
            Given::new(spec.params, |name| find(name)?.parse().ok(), |name| find(name), |name| find(name).map(|value| value == "true"));
        (spec, given)
    }

    pub fn layer(k: f32, room: f32, color: Color) -> (Image, Field) {
        let own = Rect::from_xywh(room * k, room * k, 120.0 * k, 80.0 * k);
        let size = ((120.0 + 2.0 * room) * k, (80.0 + 2.0 * room) * k);
        let mut surface = surfaces::raster_n32_premul((size.0 as i32, size.1 as i32)).unwrap();
        surface.canvas().draw_rect(own, skia_safe::Paint::default().set_color(color));
        (surface.image_snapshot(), Field { k, own, t: 0.5, frame: 15 })
    }

    pub fn bytes(image: &Image) -> Vec<u8> {
        Points::of(image).unwrap().all.as_flattened().to_vec()
    }

    pub fn reaches(what: &str) {
        let (spec, given) = given(what);
        let reach = (spec.reach)(&given, [120.0, 80.0]);
        for k in [1.0, 2.0] {
            let room = (reach + 20.0).ceil();
            let (image, field) = layer(k, room, Color::WHITE);
            let done = Points::of(&(spec.run)(&image, &field, &given).unwrap()).unwrap();
            let far = |(i, _): (usize, &[u8; 4])| {
                let (x, y) = ((i % done.w) as f32, (i / done.w) as f32);
                (field.own.left - x).max(x + 1.0 - field.own.right).max(field.own.top - y).max(y + 1.0 - field.own.bottom) / k
            };
            let painted = done.all.iter().enumerate().filter(|(_, point)| point[3] > 0).map(far).fold(0.0, f32::max);
            assert!(painted < reach + 1.0 / k, "{what}, k = {k}: painted {painted} outside of the box, but the reach is {reach}");
        }
    }

    pub fn stays(what: &str) {
        let (spec, given) = given(what);
        let (plain, field) = layer(1.0, 10.0, Color::from_rgb(40, 90, 200));
        let image = paint(&plain, |canvas| {
            canvas.draw_image(&plain, (0, 0), None);
            canvas.draw_circle((50.0, 40.0), 21.3, skia_safe::Paint::default().set_color(Color::YELLOW).set_anti_alias(true));
        });
        let image = image.unwrap();
        let done = (spec.run)(&image, &field, &given).unwrap();
        assert!(bytes(&done) == bytes(&image), "{what} changes the picture");
    }

    fn lines() -> (Image, Field) {
        let mut points = Points::empty(480, 270);
        for (i, point) in points.all.iter_mut().enumerate() {
            *point = if i % 480 % 2 == 0 { [255; 4] } else { [0, 0, 0, 255] };
        }
        (points.image().unwrap(), Field { k: 1.0, own: Rect::from_wh(480.0, 270.0), t: 0.0, frame: 0 })
    }

    #[test]
    fn nothing_leaves_the_reach() {
        for what in [
            "mirror",
            "scale",
            "scale crop=false",
            "scale crop=false amount=4 x=0 y=0.3",
            "scale crop=false direction=vertical amount=2",
            "tile",
            "tile gap=7 across=2.5",
            "translate x=-100.3 across=1",
            "translate y=30.5",
            "translate x=70 wrap=true",
        ] {
            reaches(what);
        }
    }

    #[test]
    fn at_rest_nothing_changes() {
        for what in ["scale amount=1", "tile across=1 down=1 gap=20", "translate", "translate x=10 wrap=true across=-0.0833333333"] {
            stays(what);
        }
    }

    #[test]
    fn no_value_is_too_much_for_a_tiny_picture() {
        let shapes = [Section::Blur, Section::Transform, Section::Distort];
        for spec in super::super::all().filter(|spec| shapes.contains(&spec.section)) {
            for (w, h) in [(1.0, 1.0), (7.0, 3.0)] {
                let image = Points::empty(w as usize, h as usize).image().unwrap();
                let field = Field { k: 1.0, own: Rect::from_xywh(-2.0, -1.5, w + 2.0, h + 4.0), t: 9.0, frame: 270 };
                for param in spec.params {
                    let Takes::Number { least, most, .. } = param.takes else { continue };
                    for value in [least, most] {
                        let given = Given::usual(spec.params).with(param.name, value);
                        let done = (spec.run)(&image, &field, &given);
                        assert!(done.is_some_and(|done| done.dimensions() == image.dimensions()), "{} {} {value}", spec.name, param.name);
                    }
                }
            }
        }
    }

    #[test]
    fn fine_lines_do_not_flicker_when_they_shrink() {
        let (image, field) = lines();
        for amount in [0.62, 0.45, 0.31, 0.2, 0.11] {
            let (spec, given) = given(&format!("scale amount={amount}"));
            let done = Points::of(&(spec.run)(&image, &field, &given).unwrap()).unwrap();
            let middle = &done.all[135 * 480 + 220..][..40];
            let (least, most) = middle.iter().fold((255, 0), |(least, most), point| (point[1].min(least), point[1].max(most)));
            assert!(most - least < 100 && least > 75 && most < 180, "{amount}: from {least} to {most}");
        }
    }

    #[test]
    fn a_translation_by_whole_points_is_exact() {
        let (image, field) = lines();
        let (spec, given) = given("translate x=480 y=-270 wrap=true");
        assert_eq!(bytes(&(spec.run)(&image, &field, &given).unwrap()), bytes(&image));
    }

    #[test]
    fn tiles_have_no_seams() {
        let (image, field) = layer(1.0, 0.0, Color::from_rgb(200, 100, 50));
        for what in ["tile across=3.3 down=2.7", "tile across=3.3 down=2.7 mirrored=true"] {
            let (spec, given) = given(what);
            let done = bytes(&(spec.run)(&image, &field, &given).unwrap());
            assert!(done.iter().zip(bytes(&image)).all(|(a, b)| a.abs_diff(b) <= 1), "{what}");
        }
    }

    #[test]
    fn a_part_in_another_size_is_what_a_window_shows() {
        let (image, _) = layer(1.0, 0.0, Color::from_rgb(200, 100, 50));
        let (wide, high) = (image.width() as f32, image.height() as f32);
        for (step, first) in [([1.0, 1.0], [0.5, 0.5]), ([0.61, 0.61], [20.3, 11.7]), ([1.7, 1.6], [3.0, 5.0])] {
            let size = (((wide / 2.0) / step[0]) as usize, ((high / 2.0) / step[1]) as usize);
            let old = window(&image, size, first, [step[0], 0.0], [0.0, step[1]]).unwrap();
            let new = scaled(&image, size, (0, 0), first.map(f64::from), step.map(f64::from)).unwrap();
            let (old, new) = (bytes(&old), bytes(&new));
            let off = old.iter().zip(&new).map(|(a, b)| f64::from(a.abs_diff(*b)).powi(2)).sum::<f64>() / old.len() as f64;
            assert!(off < 30.0, "{step:?}: {off}");
            // Painted in two parts it is the same.
            let half = (size.0 / 2, size.1);
            let part = scaled(&image, half, (size.0 as i32 - half.0 as i32, 0), first.map(f64::from), step.map(f64::from)).unwrap();
            let rows =
                |all: &[u8], w: usize, from: usize| all.chunks_exact(w * 4).flat_map(|row| row[from * 4..].to_vec()).collect::<Vec<_>>();
            assert_eq!(rows(&new, size.0, size.0 - half.0), bytes(&part));
        }
        let same = scaled(&image, (wide as usize, high as usize), (0, 0), [0.5, 0.5], [1.0, 1.0]).unwrap();
        assert_eq!(bytes(&same), bytes(&image));
    }
}
