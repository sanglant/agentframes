//! The way of a flat surface through a video, such as a billboard, a screen or a page: where its four corners are in every frame.
//!
//! - A look keeps the surface as it was in one frame, cut into blocks of 8 x 8 cells, coarse and fine, and a little of what lies
//!   around it: the edges of an empty board are all that can be seen of it. A new frame is compared with a look and never with the
//!   frame before, so errors do not add up.
//! - All blocks are laid over the frame at once and moved in perspective until they fit (Gauss-Newton with the slopes of the look). A
//!   block that does not fit, because something stands before it or glare lies on it, does not count.
//! - The `Tracker` of a thing goes ahead: it finds the surface after a jerk or behind something, but knows no perspective.
//! - A surface that comes much closer shows more than the first look has. Then the present frame gives a new one.

use multiversion::multiversion;

use super::motion::{solve, Pyramid, Tracker, STEP};
use crate::plane::{area, is_flat, sides, Quad, Sheet};

const SIDE: usize = 8;
const CELLS: usize = SIDE * SIDE;
/// About how many cells the finest layer has at most.
const MOST: f64 = 22_000.0;
/// Cells around the surface that belong to a look.
const AROUND: f64 = 3.0;
/// What noise adds to the squares of a block, so that empty blocks do not count for much.
const NOISE: f64 = 1.5 * 1.5 * (STEP * STEP) as f64 * CELLS as f64;
/// How far a surface may be off from where it is thought to be, for the parts of a move about which the picture says nothing: in
/// halves of its width and height, and for the perspective.
const LOOSE: [f64; 2] = [0.2, 0.03];
const TOGETHER: f64 = 10.0;
const LOOKS: usize = 10;
/// From here on a surface is believed to be there, and to be there again.
const SEEN: f64 = 0.45;
const FOUND: f64 = 0.55;
/// How alike the best parts of it have to be.
const ALIKE: f64 = 0.88;
/// From here on the first look is good enough.
const GOOD: f64 = 0.62;

#[derive(Clone, Copy, Debug)]
pub struct Seen {
    /// In pixels of the frame. The middles of pixels are whole numbers.
    pub corners: Quad,
    /// How much of the surface that is in the picture looks as it did, from 0 to 1.
    pub sure: f64,
    pub is_lost: bool,
}

/// Places on the surface run from -1 to 1 in both directions.
struct Block {
    first: [f64; 2],
    px: [f32; CELLS],
    right: [f32; CELLS],
    down: [f32; CELLS],
    power: f64,
    /// What each cell says about a move, times itself.
    normal: Box<[[f64; 8]; 8]>,
    pull: [f64; 8],
    is_seen: bool,
}

struct Layer {
    /// Size of a cell on the surface.
    step: [f64; 2],
    blocks: Vec<Block>,
}

struct Look {
    /// From coarse to fine.
    layers: Vec<Layer>,
    /// Pixels of its frame for the whole surface, as the side of a square.
    size: f64,
}

#[derive(Clone, Copy, Debug)]
struct Fit {
    /// From the surface to the frame.
    place: Sheet,
    sure: f64,
    /// How alike the best third of the blocks is. Where something stands before the surface, this stays high.
    best: f64,
}

/// How a block lies on a frame.
#[derive(Clone, Copy, Default)]
struct Sums {
    power: f64,
    both: f64,
    pull: [f64; 8],
    is_seen: bool,
}

pub struct Surface {
    looks: Vec<Look>,
    now: usize,
    place: Sheet,
    before: Sheet,
    guide: Tracker,
    guided: super::motion::Shift,
    lost_for: usize,
}

const AROUND_MIDDLE: Quad = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];

fn to_square() -> Sheet {
    Sheet([[0.5, 0.0, 0.5], [0.0, 0.5, 0.5], [0.0, 0.0, 1.0]])
}

fn corners_of(place: &Sheet) -> Option<Quad> {
    let mut corners = [[0.0; 2]; 4];
    for (corner, own) in corners.iter_mut().zip(AROUND_MIDDLE) {
        *corner = place.at(own)?;
    }
    Some(corners)
}

/// The side of a square that is as large as the surface in the picture.
fn size_of(place: &Sheet) -> Option<f64> {
    let corners = corners_of(place)?;
    is_flat(&corners).then(|| (area(&corners) / 2.0).sqrt())
}

impl Surface {
    /// `None` if the corners are none of a flat surface, or too small to see anything on it.
    pub fn new(first: &Pyramid, corners: Quad) -> Option<Surface> {
        if !is_flat(&corners) || (area(&corners) / 2.0).sqrt() < 6.0 {
            return None;
        }
        let place = to_square().then(Sheet::onto(corners)?);
        let side = |axis: usize, pick: fn(f64, f64) -> f64| corners.iter().map(|corner| corner[axis]).reduce(pick).unwrap_or_default();
        let (left, top) = (side(0, f64::min), side(1, f64::min));
        let (wide, high) = (side(0, f64::max) - left, side(1, f64::max) - top);
        let guide = Tracker::new(first, [left + 0.5, top + 0.5, wide, high].map(|n| n as f32));
        let looks = vec![Look::new(first, &place)?];
        Some(Surface { looks, now: 0, place, before: place, guide, guided: Default::default(), lost_for: 0 })
    }

    /// The frames have to come in their order, without the first one.
    pub fn next(&mut self, frame: &Pyramid) -> Seen {
        let guided = self.guide.next(frame);
        let step = self.guided.inverse().then(guided.place);
        self.guided = guided.place;
        let mut starts = vec![self.place];
        if self.lost_for == 0 {
            // As it moved until now.
            starts.extend(self.before.inverse().map(|back| back.then(self.place)).map(|step| self.place.then(step)));
        }
        if !guided.is_lost {
            let of = |shift: super::motion::Shift| {
                let [a, b, x, y] = [shift.a, shift.b, shift.x, shift.y].map(f64::from);
                Sheet([[a, -b, x], [b, a, y], [0.0, 0.0, 1.0]])
            };
            starts.push(self.place.then(of(step)));
        }
        let found = self.found(frame, &starts);
        self.before = self.place;
        match found {
            Some(fit) => {
                self.place = fit.place;
                if self.lost_for > 0 {
                    self.before = fit.place;
                }
                self.lost_for = 0;
                self.keep(frame, fit);
            }
            None => self.lost_for += 1,
        }
        let corners = corners_of(&self.place).unwrap_or(AROUND_MIDDLE);
        Seen { corners, sure: found.map_or(0.0, |fit| fit.sure), is_lost: found.is_none() }
    }

    fn found(&mut self, frame: &Pyramid, starts: &[Sheet]) -> Option<Fit> {
        let look = &self.looks[self.now];
        let coarse = &look.layers[0];
        let start = starts
            .iter()
            .filter(|place| size_of(place).is_some())
            .filter_map(|place| coarse.settle(frame, *place, 8))
            .max_by(|a, b| a.sure.total_cmp(&b.sure))?;
        let mut fit = start;
        for layer in &look.layers[1..] {
            fit = layer.settle(frame, fit.place, 8).filter(|next| next.sure > 0.5 * fit.sure)?;
        }
        // The first look has no errors of its own.
        if self.now > 0 {
            let first = &self.looks[0].layers;
            let last = first[first.len().saturating_sub(2)..].iter().try_fold(fit, |fit, layer| layer.settle(frame, fit.place, 6));
            if let Some(last) = last.filter(|last| last.sure > GOOD && last.sure > 0.9 * fit.sure) {
                (fit, self.now) = (last, 0);
            }
        }
        let size = size_of(&fit.place)?;
        let growth = size / size_of(&self.place)?;
        // After a while without it, it may be anywhere, but then it has to be clearer.
        let (least, most) = if self.lost_for == 0 { (SEEN, 1.35) } else { (FOUND, 1.5 + 0.05 * self.lost_for as f64) };
        // What is mostly hidden does not jump as well: then something else was taken for it.
        let far = |start: &Sheet| {
            let (from, to) = (corners_of(start)?, corners_of(&fit.place)?);
            from.iter().zip(to).map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1])).reduce(f64::max)
        };
        let jump = starts.iter().take(2).filter_map(far).fold(f64::INFINITY, f64::min) / size;
        let is_wild = self.lost_for == 0 && fit.sure < GOOD && jump > 0.08;
        (fit.sure >= least && fit.best > ALIKE && !is_wild && size > 4.0 && growth < most && growth > 1.0 / most).then_some(fit)
    }

    /// Takes a new look if the present one has become much smaller or larger than what is seen. Never of one that is partly hidden, or
    /// it would go along with what hides it.
    fn keep(&mut self, frame: &Pyramid, fit: Fit) {
        let Some(size) = size_of(&fit.place) else { return };
        let is_far = |look: &Look| (size / look.size).max(look.size / size) > 1.4;
        let nearest = |a: &usize, b: &usize| {
            let far = |i: &usize| (size / self.looks[*i].size).ln().abs();
            far(a).total_cmp(&far(b))
        };
        if !is_far(&self.looks[self.now]) || fit.sure < GOOD {
            return;
        }
        let other = (0..self.looks.len()).min_by(nearest).unwrap_or(0);
        if !is_far(&self.looks[other]) {
            self.now = other;
        } else if self.looks.len() < LOOKS {
            if let Some(look) = Look::new(frame, &fit.place) {
                self.looks.push(look);
                self.now = self.looks.len() - 1;
            }
        }
    }
}

impl Look {
    fn new(frame: &Pyramid, place: &Sheet) -> Option<Look> {
        let corners = corners_of(place)?;
        let [top, low, left, right] = sides(&corners);
        let (wide, high) = ((top + low) / 2.0, (left + right) / 2.0);
        let mut step = (wide * high / MOST).sqrt().max(1.0);
        let mut layers = Vec::new();
        while layers.is_empty() || wide.min(high) / step >= 14.0 && layers.len() < 4 {
            layers.push(Layer::new(frame, place, [2.0 * step / wide.max(1.0), 2.0 * step / high.max(1.0)]));
            step *= 2.0;
        }
        layers.reverse();
        Some(Look { layers, size: size_of(place)? })
    }
}

impl Layer {
    fn new(frame: &Pyramid, place: &Sheet, step: [f64; 2]) -> Layer {
        let count = step.map(|step| ((2.0 / step + 2.0 * AROUND) / SIDE as f64).round().max(1.0) as usize);
        let first = [0, 1].map(|axis| -((count[axis] * SIDE) as f64 - 1.0) / 2.0 * step[axis]);
        let long = |axis: usize| SIDE as f64 * step[axis];
        let spots = (0..count[1]).flat_map(|row| (0..count[0]).map(move |col| [col as f64, row as f64]));
        let blocks = spots.map(|[col, row]| Block::new(frame, place, [first[0] + col * long(0), first[1] + row * long(1)], step)).collect();
        Layer { step, blocks }
    }

    /// Moves the surface until the blocks fit. `None` if hardly anything of it is in the picture.
    fn settle(&self, frame: &Pyramid, start: Sheet, turns: usize) -> Option<Fit> {
        let long = size_of(&start)? / 2.0 * (self.step[0] * self.step[1]).sqrt();
        let (mut place, mut gone) = (start, [0.0; 8]);
        let mut sums = vec![Sums::default(); self.blocks.len()];
        let (mut worth, mut offs, mut order) = (Vec::new(), Vec::new(), Vec::new());
        for turn in 0..=turns {
            measure(frame, &self.blocks, self.step, &place, long, &mut sums);
            let own = |(block, sums): (&Block, &Sums)| if sums.is_seen { block.power / (block.power + NOISE) } else { 0.0 };
            worth.clear();
            worth.extend(self.blocks.iter().zip(&sums).map(own));
            let there: f64 = worth.iter().sum();
            let all: f64 = self.blocks.iter().filter(|block| block.is_seen).map(|block| block.power / (block.power + NOISE)).sum();
            if there < 0.12 * all || there <= 0.0 {
                return None;
            }
            let gain = gain(&self.blocks, &sums, &offs);
            offs.clear();
            offs.extend(self.blocks.iter().zip(&sums).map(|(block, sums)| {
                let off = block.power + gain * gain * sums.power - 2.0 * gain * sums.both;
                off.max(0.0) / (block.power + gain * gain * sums.power + NOISE)
            }));
            let sure = worth.iter().zip(&offs).map(|(worth, off)| worth * (1.0 - 1.6 * off).max(0.0)).sum::<f64>() / there;
            // What is off as much as the better part of it may still come to fit. More than half can be hidden.
            order.clear();
            order.extend(offs.iter().zip(&worth).filter(|(_, worth)| **worth > 0.2).map(|(off, _)| *off));
            order.sort_by(f64::total_cmp);
            let best = 1.0 - order[..order.len().div_ceil(3)].iter().sum::<f64>() / order.len().div_ceil(3).max(1) as f64;
            let fit = Fit { place, sure, best };
            if turn == turns {
                return Some(fit);
            }
            let usual = order.get(order.len() * 3 / 10).copied().unwrap_or(1.0).clamp(0.05, 0.6) * 1.8;
            let (mut matrix, mut pull, mut trust, mut rest) = ([[0.0; 8]; 8], [0.0; 8], 0.0, 0.0);
            for ((block, sums), off) in self.blocks.iter().zip(&sums).zip(&offs).filter(|((_, sums), _)| sums.is_seen) {
                let weight = 1.0 / (1.0 + (off / usual).powi(4));
                trust += weight;
                rest += weight * off * (block.power + gain * gain * sums.power + NOISE);
                for i in 0..8 {
                    for (to, own) in matrix[i][i..].iter_mut().zip(&block.normal[i][i..]) {
                        *to += weight * own;
                    }
                    pull[i] += weight * (gain * sums.pull[i] - block.pull[i]);
                }
            }
            // What of a cell is not explained says how little one can be trusted. Those next to each other are wrong together.
            let doubt = TOGETHER * (NOISE + rest / trust.max(1e-9)) / CELLS as f64;
            for i in 0..8 {
                let hold = doubt / LOOSE[usize::from(i > 5)].powi(2);
                matrix[i][i] += hold;
                pull[i] -= hold * gone[i];
            }
            let Some(step) = solve(matrix, pull) else { return Some(fit) };
            let step = step.map(|n| if n.is_finite() { n.clamp(-0.3, 0.3) } else { 0.0 });
            let [a, b, c, d, e, f, g, h] = step;
            let moved = Sheet([[1.0 + a, b, c], [d, 1.0 + e, f], [g, h, 1.0]]).inverse().map(|back| back.then(place));
            let Some(moved) = moved.filter(|moved| size_of(moved).is_some()) else { return Some(Fit { sure: 0.0, ..fit }) };
            gone.iter_mut().zip(step).for_each(|(gone, step)| *gone += step);
            place = moved;
            // A hundredth of a cell.
            if step.iter().all(|n| n.abs() < 0.01 * self.step[0].min(self.step[1])) {
                return Some(Fit { place, ..fit });
            }
        }
        None
    }
}

/// How much stronger the contrast of the frame is than that of the look, by the blocks that fit.
fn gain(blocks: &[Block], sums: &[Sums], offs: &[f64]) -> f64 {
    let (mut own, mut other) = (0.0, 0.0);
    for (i, (block, sums)) in blocks.iter().zip(sums).enumerate().filter(|(_, (_, sums))| sums.is_seen) {
        let trust = offs.get(i).map_or(1.0, |off| 1.0 / (1.0 + (off / 0.3).powi(4)));
        own += trust * block.power;
        other += trust * sums.power;
    }
    ((own + NOISE) / (other + NOISE)).sqrt().clamp(0.3, 3.0)
}

impl Block {
    fn new(frame: &Pyramid, place: &Sheet, first: [f64; 2], step: [f64; 2]) -> Block {
        const WIDE: usize = SIDE + 2;
        let long = size_of(place).unwrap_or(1.0) / 2.0 * (step[0] * step[1]).sqrt();
        let (level, size) = frame.level_for(long);
        let mut read = [0.0f32; WIDE * WIDE];
        let mut is_seen = true;
        for (i, to) in read.iter_mut().enumerate() {
            let (col, row) = ((i % WIDE) as f64 - 1.0, (i / WIDE) as f64 - 1.0);
            let at = place.at([first[0] + col * step[0], first[1] + row * step[1]]);
            let Some([x, y]) = at.map(|at| at.map(|n| n / size)).filter(|at| level.has(*at)) else {
                is_seen = false;
                continue;
            };
            *to = level.at(x as f32, y as f32);
        }
        let (mut px, mut right, mut down) = ([0.0; CELLS], [0.0; CELLS], [0.0; CELLS]);
        let mut normal = Box::new([[0.0; 8]; 8]);
        if !is_seen {
            return Block { first, px, right, down, power: 0.0, normal, pull: [0.0; 8], is_seen };
        }
        let mut sums = [0.0f64; 8];
        for i in 0..CELLS {
            let at = (i / SIDE + 1) * WIDE + i % SIDE + 1;
            px[i] = read[at];
            right[i] = (read[at + 1] - read[at - 1]) / (2.0 * step[0]) as f32;
            down[i] = (read[at + WIDE] - read[at - WIDE]) / (2.0 * step[1]) as f32;
            let (x, y) = (first[0] + (i % SIDE) as f64 * step[0], first[1] + (i / SIDE) as f64 * step[1]);
            let (r, d) = (f64::from(right[i]), f64::from(down[i]));
            let along = r * x + d * y;
            let own = [r * x, r * y, r, d * x, d * y, d, -along * x, -along * y];
            for a in 0..8 {
                sums[a] += own[a];
                for b in a..8 {
                    normal[a][b] += own[a] * own[b];
                }
            }
        }
        // Without the part that only makes the block lighter or darker.
        for a in 0..8 {
            for b in a..8 {
                normal[a][b] -= sums[a] * sums[b] / CELLS as f64;
            }
        }
        let mean = px.iter().sum::<f32>() / CELLS as f32;
        px.iter_mut().for_each(|n| *n -= mean);
        let power = px.iter().map(|n| f64::from(*n) * f64::from(*n)).sum();
        let block = Block { first, px, right, down, power, normal, pull: [0.0; 8], is_seen };
        Block { pull: pulled(&block, step, &px), ..block }
    }
}

/// Lays every block on the frame. `long` is about how many pixels one of its cells is there.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn measure(frame: &Pyramid, blocks: &[Block], step: [f64; 2], place: &Sheet, long: f64, out: &mut [Sums]) {
    let (level, size) = frame.level_for(long);
    let [across, down, depth] = place.0;
    for (block, out) in blocks.iter().zip(out) {
        *out = Sums::default();
        if !block.is_seen {
            continue;
        }
        let far = SIDE as f64 - 1.0;
        let corner = |x: f64, y: f64| place.at([block.first[0] + x * far * step[0], block.first[1] + y * far * step[1]]);
        let is_there = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]
            .into_iter()
            .all(|(x, y)| corner(x, y).is_some_and(|at| level.has(at.map(|n| n / size))));
        if !is_there {
            continue;
        }
        let mut px = [0.0f32; CELLS];
        for (row, px) in px.as_chunks_mut::<SIDE>().0.iter_mut().enumerate() {
            let y = block.first[1] + row as f64 * step[1];
            let first = [across, down, depth].map(|[a, b, c]| a * block.first[0] + b * y + c);
            let more = [across[0], down[0], depth[0]].map(|a| a * step[0]);
            for (col, px) in px.iter_mut().enumerate() {
                let n = col as f64;
                let deep = 1.0 / ((first[2] + more[2] * n) * size);
                *px = level.at(((first[0] + more[0] * n) * deep) as f32, ((first[1] + more[1] * n) * deep) as f32);
            }
        }
        let mean = px.iter().sum::<f32>() / CELLS as f32;
        px.iter_mut().for_each(|n| *n -= mean);
        let (mut power, mut both) = ([0.0f32; SIDE], [0.0f32; SIDE]);
        for (own, other) in block.px.as_chunks::<SIDE>().0.iter().zip(px.as_chunks::<SIDE>().0) {
            for i in 0..SIDE {
                power[i] += other[i] * other[i];
                both[i] += own[i] * other[i];
            }
        }
        let [power, both] = [power, both].map(|lanes| lanes.iter().sum::<f32>().into());
        *out = Sums { power, both, pull: pulled(block, step, &px), is_seen: true };
    }
}

/// The slopes of the block times these values, for each part of a move.
#[inline(always)]
fn pulled(block: &Block, step: [f64; 2], px: &[f32; CELLS]) -> [f64; 8] {
    let [x0, y0, wide, high] = [block.first[0], block.first[1], step[0], step[1]].map(|n| n as f32);
    let xs: [f32; SIDE] = std::array::from_fn(|col| x0 + col as f32 * wide);
    let mut lanes = [[0.0f32; SIDE]; 8];
    for row in 0..SIDE {
        let y = y0 + row as f32 * high;
        for col in 0..SIDE {
            let (i, x) = (row * SIDE + col, xs[col]);
            let (r, d) = (block.right[i] * px[i], block.down[i] * px[i]);
            let along = r * x + d * y;
            let own = [r * x, r * y, r, d * x, d * y, d, -along * x, -along * y];
            for (lane, own) in lanes.iter_mut().zip(own) {
                lane[col] += own;
            }
        }
    }
    lanes.map(|lane| lane.iter().sum::<f32>().into())
}

#[cfg(test)]
mod tests {
    use super::super::motion::tests::{picture, spots};
    use super::*;

    const W: usize = 640;
    const H: usize = 360;

    /// A board of 2 x 1.2 that hangs in a room, seen by a camera that walks and turns: the corners at a time.
    fn hung(t: f64, closer: f64) -> Quad {
        let (across, down) = (0.5 + 0.55 * (t * 0.8).sin(), 0.25 * (t * 0.6).cos());
        let turn = 0.08 * (t * 1.1).sin();
        [[-1.0, -0.6], [1.0, -0.6], [1.0, 0.6], [-1.0, 0.6]].map(|[x, y]: [f64; 2]| {
            let (x, y) = (x * turn.cos() - y * turn.sin(), x * turn.sin() + y * turn.cos());
            let (x, z) = (x * across.cos(), x * across.sin());
            let (y, z) = (y * down.cos() - z * down.sin(), y * down.sin() + z * down.cos());
            let k = 640.0 / (4.5 * closer.powf(-t / 3.0) + z);
            let shake = |a: f64, b: f64| 3.0 * (t * a).sin() + 2.0 * (t * b).cos();
            [320.0 + 40.0 * (t * 0.7).sin() + shake(17.0, 29.0) + x * k, 180.0 + shake(21.0, 13.0) + y * k]
        })
    }

    /// The board with this on it, a room behind it that moves by itself, and a bar in front with its left edge at `bar`.
    fn filmed(corners: Quad, t: f64, bar: f64, on: impl Fn(f64, f64) -> f64) -> Pyramid {
        let back = Sheet::onto(corners).unwrap().inverse().unwrap();
        picture(W, H, |x, y| {
            if x >= bar && x < bar + 140.0 {
                return spots(3, x - bar, y);
            }
            // Four looks at each pixel, so that the edges are soft as those of a camera.
            let look = |dx: f64, dy: f64| match back.at([x + dx, y + dy]) {
                Some([u, v]) if (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v) => on(u, v),
                _ => 0.6 * spots(1, x + 25.0 * t, y - 9.0 * t),
            };
            [(-0.25, -0.25), (0.25, -0.25), (-0.25, 0.25), (0.25, 0.25)].map(|(dx, dy)| look(dx, dy)).iter().sum::<f64>() / 4.0
        })
    }

    fn off(a: &Quad, b: &Quad) -> f64 {
        (0..4).map(|i| (a[i][0] - b[i][0]).hypot(a[i][1] - b[i][1])).fold(0.0, f64::max)
    }

    #[test]
    fn a_board_is_followed_in_perspective() {
        for (closer, most) in [(1.0, 0.5), (1.6, 1.0)] {
            let on = |u: f64, v: f64| spots(2, u * 260.0, v * 156.0);
            let mut surface = Surface::new(&filmed(hung(0.0, closer), 0.0, 1e4, on), hung(0.0, closer)).unwrap();
            let mut worst: f64 = 0.0;
            for n in 1..100 {
                let t = n as f64 / 30.0;
                let seen = surface.next(&filmed(hung(t, closer), t, 1e4, on));
                assert!(!seen.is_lost, "{closer}: lost in frame {n}");
                worst = worst.max(off(&seen.corners, &hung(t, closer)));
            }
            assert!(worst < most, "{closer}: {worst}");
        }
    }

    #[test]
    fn an_empty_board_is_known_by_its_edges() {
        let on = |_: f64, _: f64| 235.0;
        let mut surface = Surface::new(&filmed(hung(0.0, 1.0), 0.0, 1e4, on), hung(0.0, 1.0)).unwrap();
        let mut worst: f64 = 0.0;
        for n in 1..100 {
            let t = n as f64 / 30.0;
            let seen = surface.next(&filmed(hung(t, 1.0), t, 1e4, on));
            assert!(!seen.is_lost, "lost in frame {n}");
            worst = worst.max(off(&seen.corners, &hung(t, 1.0)));
        }
        assert!(worst < 0.8, "{worst}");
    }

    #[test]
    fn light_may_change_and_somebody_may_pass() {
        let (mut lost, mut worst) = (0, 0.0f64);
        let start = 0.2;
        let on = |u: f64, v: f64| spots(2, u * 260.0, v * 156.0);
        let mut surface = Surface::new(&filmed(hung(start, 1.0), start, 1e4, on), hung(start, 1.0)).unwrap();
        for n in 1..90 {
            let t = start + n as f64 / 30.0;
            let light = 1.0 - 0.4 * (n as f64 / 90.0);
            let seen = surface.next(&filmed(hung(t, 1.0), t, n as f64 * 11.0 - 140.0, |u, v| on(u, v) * light));
            if seen.is_lost {
                lost += 1;
            } else {
                worst = worst.max(off(&seen.corners, &hung(t, 1.0)));
            }
            assert!(n < 80 || !seen.is_lost, "it is there again in frame {n}");
        }
        assert!(lost < 18 && worst < 1.2, "lost {lost}, off by {worst}");
    }

    #[test]
    fn what_is_gone_is_not_seen() {
        let on = |u: f64, v: f64| spots(2, u * 260.0, v * 156.0);
        let mut surface = Surface::new(&filmed(hung(0.0, 1.0), 0.0, 1e4, on), hung(0.0, 1.0)).unwrap();
        let empty = picture(W, H, |_, _| 90.0);
        let other = picture(W, H, |x, y| spots(5, x, y));
        for n in 0..40 {
            assert!(surface.next(if n % 2 == 0 { &empty } else { &other }).is_lost, "frame {n}");
        }
        assert!(!surface.next(&filmed(hung(0.1, 1.0), 0.1, 1e4, on)).is_lost, "it is back");
    }

    #[test]
    fn any_corners_are_taken() {
        let frame = picture(W, H, |x, y| spots(1, x, y));
        for wrong in [[[0.0; 2]; 4], [[f64::NAN; 2]; 4], [[0.0, 0.0], [0.0, 50.0], [50.0, 50.0], [50.0, 0.0]]] {
            assert!(Surface::new(&frame, wrong).is_none());
        }
        let beside = [[-80.0, -40.0], [200.0, -20.0], [180.0, 160.0], [-90.0, 150.0]];
        let mut surface = Surface::new(&frame, beside).unwrap();
        let seen = surface.next(&frame);
        assert!(!seen.is_lost && off(&seen.corners, &beside) < 0.1, "a part of it is enough: {seen:?}");
    }
}
