//! Grain, noise and what darkens the edges.

use super::color::luma;
use super::rows::{each_row, line, moved, power, smooth, softened, Beyond, Coarse, Points, LANES};
use super::{choice, color, never, none, number, switch, Field, Given, Section, Spec};
use multiversion::multiversion;
use skia_safe::Image;
use std::sync::{Arc, Mutex};

pub const EFFECTS: &[Spec] = &[
    Spec {
        name: "fractal-noise",
        section: Section::Noise,
        about: "Lays clouds of two colours over the picture, inside of its shape, that keep changing.",
        params: &[
            choice("shape", &["clouds", "billows", "ridges"], "soft clouds, round ones as of smoke, or bright veins"),
            color("dark_color", "#101a3c", "of the dark parts; a see-through one lets the picture show, for fog"),
            color("light_color", "#8fd3ff", "of the bright parts"),
            number("size", [320.0, 4.0, 8000.0], "px", "of the largest clouds"),
            number("detail", [5.0, 1.0, 8.0], "", "how many finer clouds lie on the large ones"),
            number("contrast", [1.1, 0.0, 10.0], "×", "how far dark and bright parts are apart"),
            number("brightness", [0.0, -1.0, 1.0], "", "more of the bright colour, or less below 0"),
            number("speed", [0.25, 0.0, 20.0], "", "how fast it changes; 0 stands still"),
            number("evolution", [0.0, -100000.0, 100000.0], "", "another state of the clouds; animate it instead of `speed`"),
            number("x", [0.0, -100000.0, 100000.0], "px", "moves the clouds to the right; animate it for wind"),
            number("y", [0.0, -100000.0, 100000.0], "px", "moves them down"),
            number("amount", [1.0, 0.0, 1.0], "", "how much of it"),
            number("seed", [0.0, 0.0, 10000.0], "", "another number gives other clouds"),
        ],
        reach: none,
        moves: |given| given.n("speed") > 0.0,
        run: fractal_noise,
    },
    Spec {
        name: "grain",
        section: Section::Noise,
        about: "Lays the grain of film over the picture, new in every frame.",
        params: &[
            number("amount", [0.25, 0.0, 1.0], "", "how strong"),
            number("size", [1.6, 0.5, 20.0], "px", "of a grain"),
            number("colored", [0.0, 0.0, 1.0], "", "how much the grains of red, green and blue differ"),
            switch("still", false, "keeps the same grain in every frame"),
            number("seed", [0.0, 0.0, 10000.0], "", "another number gives another grain"),
        ],
        reach: none,
        moves: |given| !given.on("still"),
        run: grain,
    },
    Spec {
        name: "noise-displacement",
        section: Section::Noise,
        about: "Pushes the points of the picture around, as heat, water or a hand-drawn line does.",
        params: &[
            number("amplitude", [20.0, 0.0, 500.0], "px", "how far a point moves at most"),
            number("size", [160.0, 4.0, 8000.0], "px", "of the largest bends"),
            number("detail", [2.0, 1.0, 6.0], "", "how many finer bends lie on the large ones"),
            number("speed", [0.4, 0.0, 20.0], "", "how fast it changes; 0 stands still"),
            number("evolution", [0.0, -100000.0, 100000.0], "", "another state of the bends; animate it instead of `speed`"),
            switch("pin", false, "holds the edges of the element in place"),
            number("seed", [0.0, 0.0, 10000.0], "", "another number gives other bends"),
        ],
        reach: |given, _| given.n("amplitude"),
        moves: |given| given.n("speed") > 0.0,
        run: noise_displacement,
    },
    Spec {
        name: "vignette",
        section: Section::Noise,
        about: "Darkens the edges, or makes them see-through.",
        params: &[
            number("amount", [0.5, 0.0, 1.0], "", "how dark"),
            number("radius", [0.65, 0.0, 2.0], "", "where it begins, as a share of the way to the corner"),
            number("feather", [0.35, 0.01, 2.0], "", "how softly it begins"),
            number("roundness", [1.0, 0.0, 2.0], "", "0 follows the edges as a rectangle, 1 is an ellipse, 2 a circle"),
            choice("mode", &["color", "see-through"], "whether the edges take on the colour or disappear"),
            color("color", "#000000", "of the edges"),
        ],
        reach: none,
        moves: never,
        run: vignette,
    },
    Spec {
        name: "white-noise",
        section: Section::Noise,
        about: "Lays the snow of a television without a signal over the picture.",
        params: &[
            number("amount", [0.5, 0.0, 1.0], "", "how much of it"),
            number("size", [2.0, 1.0, 400.0], "px", "of a point"),
            number("colored", [0.0, 0.0, 1.0], "", "how much red, green and blue differ"),
            switch("still", false, "keeps the same noise in every frame"),
            number("seed", [0.0, 0.0, 10000.0], "", "another number gives another noise"),
        ],
        reach: none,
        moves: |given| !given.on("still"),
        run: white_noise,
    },
];

/// Calculates with whole numbers only, so that every processor gives the same noise.
#[inline(always)]
pub(super) fn chance(x: u32, y: u32, z: u32) -> u32 {
    let mut n = x.wrapping_mul(0x9e37_79b1) ^ y.wrapping_mul(0x85eb_ca77) ^ z.wrapping_mul(0xc2b2_ae3d);
    n = (n ^ (n >> 15)).wrapping_mul(0x2c1b_3c6d);
    n = (n ^ (n >> 12)).wrapping_mul(0x297a_2d39);
    n ^ (n >> 15)
}

fn moment(field: &Field, given: &Given) -> u32 {
    chance(if given.on("still") { 0 } else { field.frame + 1 }, given.n("seed") as u32, 7)
}

pub(super) const SPREAD: f32 = 36.0;

pub(super) struct Tile {
    pub(super) side: usize,
    pub(super) channels: [Vec<i8>; 3],
}

pub(super) fn tile(sigma: u32) -> Arc<Tile> {
    static KNOWN: Mutex<Vec<(u32, Arc<Tile>)>> = Mutex::new(Vec::new());
    let mut known = KNOWN.lock().unwrap_or_else(|broken| broken.into_inner());
    if let Some((_, tile)) = known.iter().find(|(of, _)| *of == sigma) {
        return tile.clone();
    }
    // Large spots can be told apart, so one would see them come again in a small tile.
    let side = if sigma < 250 { 1024 } else { 2048 };
    let channel = |channel: u32| {
        let bell = |i: usize| {
            let dice = |z: u32| chance((i % side) as u32, (i / side) as u32, channel + z).to_le_bytes().map(u32::from).iter().sum::<u32>();
            (dice(11) + dice(64)) as f32 - 1020.0
        };
        let grains = softened(&(0..side * side).map(bell).collect::<Vec<_>>(), side, sigma as f32 / 100.0, true);
        let size = (grains.iter().map(|x| x * x).sum::<f32>() / grains.len() as f32).sqrt();
        let row = |row: &[f32]| (0..side + LANES).map(|x| (row[x % side] / size * SPREAD).round() as i8).collect::<Vec<_>>();
        grains.chunks_exact(side).flat_map(row).collect()
    };
    let tile = Arc::new(Tile { side, channels: [channel(0), channel(1), channel(2)] });
    if known.len() == 8 {
        known.remove(0);
    }
    known.push((sigma, tile.clone()));
    tile
}

fn grain(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    let sigma = (given.n("size") * field.k / 2.355 * 20.0).round() * 5.0;
    let Tile { side, channels } = &*tile(sigma.max(5.0) as u32);
    let any = moment(field, given) as usize;
    let (across, down) = (any % side, (any >> 16) % side);
    let (strength, colored) = (given.n("amount") * 0.16 / SPREAD, given.n("colored"));
    each_row(image, false, |y, row| {
        let start = (y + down) % side * (side + LANES);
        let lines = channels.each_ref().map(|channel| &channel[start..start + side + LANES]);
        grained(row, lines, across, strength, colored);
    })
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn grained(row: &mut [Points], lines: [&[i8]; 3], across: usize, strength: f32, colored: f32) {
    for (block, points) in row.iter_mut().enumerate() {
        let from = (across + block * LANES) % (lines[0].len() - LANES);
        Points::change_with(std::slice::from_mut(points), lines.map(|line| &line[from..]), |[r, g, b, a], [red, green, blue]| {
            let light = luma([r, g, b]);
            let seen = strength * (0.15 * a + 3.4 * light * (1.0 - light / a.max(0.001)));
            let all = green as f32;
            let one = |own: i8| (all + (own as f32 - all) * colored) * seen;
            [r + one(red), g + one(green), b + one(blue), a]
        });
    }
}

fn white_noise(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    let size = (given.n("size") * field.k).max(1.0);
    let [left, top] = field.at(0.0, 0.0);
    let columns: Vec<u32> = (0..image.width() as usize + LANES).map(|x| ((x as f32 + 0.5 - left) / size).floor() as i32 as u32).collect();
    let any = moment(field, given);
    let (amount, colored) = (given.n("amount"), given.n("colored"));
    each_row(image, false, |y, row| {
        snowed(row, &columns, ((y as f32 + 0.5 - top) / size).floor() as i32 as u32, any, amount, colored);
    })
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn snowed(row: &mut [Points], columns: &[u32], y: u32, any: u32, amount: f32, colored: f32) {
    Points::change_with(row, [columns], |[r, g, b, a], [x]| {
        let any = chance(x, y, any);
        let snow = |shift: u32| (any >> shift & 255) as i32 as f32 * (1.0 / 255.0);
        let all = snow(8);
        let one = |now: f32, own: f32| now + ((all + (own - all) * colored) * a - now) * amount;
        [one(r, snow(16)), one(g, all), one(b, snow(24)), a]
    });
}

struct Edges {
    columns: Vec<f32>,
    bend: f32,
    from: f32,
    to: f32,
    amount: f32,
    color: [f32; 4],
    is_clear: bool,
}

fn vignette(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    let round = given.n("roundness");
    let half = [field.own.width() / 2.0, field.own.height() / 2.0];
    let circle = half[0].hypot(half[1]) / 2f32.sqrt();
    let half = half.map(|side| (side + (circle - side) * (round - 1.0).max(0.0)).max(0.5));
    let middle = field.at(0.5, 0.5);
    let bend = 2.0 / round.clamp(0.05, 1.0);
    let away = |x: usize, i: usize| ((x as f32 + 0.5 - middle[i]).abs() / half[i]).powf(bend);
    let edges = Edges {
        columns: (0..image.width() as usize + LANES).map(|x| away(x, 0)).collect(),
        bend,
        from: given.n("radius"),
        to: given.n("radius") + given.n("feather"),
        amount: given.n("amount"),
        color: given.rgba("color"),
        is_clear: given.is("mode", "see-through"),
    };
    each_row(image, true, |y, row| edged(row, away(y, 1), &edges))
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn edged(row: &mut [Points], away: f32, edges: &Edges) {
    let [red, green, blue, opacity] = edges.color;
    Points::change_with(row, [&edges.columns], |[r, g, b, a], [column]| {
        let far = power((column + away) / 2.0, 1.0 / edges.bend);
        let dark = smooth(edges.from, edges.to, far) * edges.amount;
        let (lost, share) = (1.0 - dark, dark * opacity);
        let one = |now: f32, color: f32| if edges.is_clear { now * lost } else { now + (color * a - now) * share };
        [one(r, red), one(g, green), one(b, blue), if edges.is_clear { a * lost } else { a }]
    });
}

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Clouds,
    Billows,
    Ridges,
}

struct Clouds {
    cell: f32,
    octaves: i32,
    corner: [f32; 2],
    depth: f32,
    shape: Shape,
}

impl Clouds {
    fn drawn(&self, image: &Image, seed: u32) -> Coarse {
        let octaves = (0..self.octaves).filter(|octave| self.cell / 2f32.powi(*octave) >= 2.0).count().max(1) as i32;
        let step = (self.cell / 2f32.powi(octaves - 1) / 6.0).clamp(1.0, 16.0) as usize;
        let [across, down] = [image.width(), image.height()].map(|side| side as usize / step + 2);
        let mut sum = vec![0.0; across * down];
        let mut share = (0.75 / (1.0 - 0.25f32.powi(self.octaves))).sqrt();
        let (mut cell, mut depth) = (self.cell, self.depth);
        for octave in 0..octaves {
            let seed = chance(seed, octave as u32, 101);
            let own = |i: u32| (chance(seed, i, 103) >> 16) as f32 / 256.0;
            let from = [own(0) + (0.5 - self.corner[0]) / cell, own(1) + (0.5 - self.corner[1]) / cell];
            add_noise(&mut sum, across, from, step as f32 / cell, depth + own(2), seed, share, self.shape);
            (cell, share, depth) = (cell / 2.0, share / 2.0, depth * 1.6);
        }
        Coarse::new(sum, across, step as f32, 0.0, image.width() as usize)
    }
}

/// Between two lattice points of a row only `x` changes, so the lattice is asked once for each and the inner loop stays fast.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
#[allow(clippy::too_many_arguments)]
fn add_noise(sum: &mut [f32], width: usize, from: [f32; 2], step: f32, depth: f32, seed: u32, share: f32, shape: Shape) {
    let ease = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let split = |x: f32| (x.floor() as i32 as u32, x - x.floor());
    let columns: Vec<(u32, f32)> = (0..width).map(|x| split(from[0] + x as f32 * step)).collect();
    let first = columns[0].0;
    let along: Vec<f32> = columns.iter().map(|column| column.1).collect();
    let eased: Vec<f32> = along.iter().map(|x| ease(*x)).collect();
    let mut ends: Vec<usize> = (1..width).filter(|x| columns[*x].0 != columns[*x - 1].0).collect();
    ends.push(width);
    let (z, w) = split(depth);
    let mut lattice = vec![[0.0f32; 2]; (columns[width - 1].0 - first) as usize + 2];
    let mut row = vec![0.0f32; width];
    for (y, sums) in sum.chunks_exact_mut(width).enumerate() {
        let (y, v) = split(from[1] + y as f32 * step);
        for (x, column) in lattice.iter_mut().enumerate() {
            *column = [0.0; 2];
            for (dy, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (v, w) = (v - dy as f32, w - dz as f32);
                let weight = ease(1.0 - v.abs()) * ease(1.0 - w.abs());
                let any = chance(first.wrapping_add(x as u32), y.wrapping_add(dy), z.wrapping_add(dz) ^ seed);
                let sign = |bit: u32| if any >> bit & 1 == 0 { 1.0 } else { -1.0 };
                let [gx, gy, gz] = match (any >> 8) % 3 {
                    0 => [sign(0), sign(1), 0.0],
                    1 => [sign(0), 0.0, sign(1)],
                    _ => [0.0, sign(0), sign(1)],
                };
                column[0] += weight * (gy * v + gz * w);
                column[1] += weight * gx;
            }
        }
        let mut start = 0;
        for (i, end) in ends.iter().enumerate() {
            let ([a, b], [c, d]) = (lattice[i], lattice[i + 1]);
            for ((to, x), t) in row[start..*end].iter_mut().zip(&along[start..*end]).zip(&eased[start..*end]) {
                let left = a + b * x;
                *to = left + t * (c - d + d * x - left);
            }
            start = *end;
        }
        match shape {
            Shape::Clouds => sums.iter_mut().zip(&row).for_each(|(sum, n)| *sum += share * n),
            Shape::Billows => sums.iter_mut().zip(&row).for_each(|(sum, n)| *sum += share * (n.abs() - 0.21) * 2.0),
            Shape::Ridges => sums.iter_mut().zip(&row).for_each(|(sum, n)| *sum += share * ((1.0 - 2.0 * n.abs()).max(0.0).powi(2) - 0.42)),
        }
    }
}

fn depth(field: &Field, given: &Given) -> f32 {
    given.n("evolution") + given.n("speed") * field.t as f32
}

fn fractal_noise(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    let corner = field.at(0.0, 0.0);
    let clouds = Clouds {
        cell: given.n("size") * field.k,
        octaves: given.n("detail").round() as i32,
        corner: [corner[0] + given.n("x") * field.k, corner[1] + given.n("y") * field.k],
        depth: depth(field, given),
        shape: match () {
            _ if given.is("shape", "clouds") => Shape::Clouds,
            _ if given.is("shape", "billows") => Shape::Billows,
            _ => Shape::Ridges,
        },
    };
    let mut drawn = clouds.drawn(image, given.n("seed") as u32);
    let mut line = vec![0.0; image.width() as usize + LANES];
    let multiplied = |[r, g, b, a]: [f32; 4]| [r * a, g * a, b * a, a].map(|x| x * given.n("amount"));
    let inks = [multiplied(given.rgba("dark_color")), multiplied(given.rgba("light_color"))];
    let (contrast, middle) = (given.n("contrast"), 0.5 + given.n("brightness"));
    each_row(image, true, |y, row| {
        drawn.row(y, &mut line);
        clouded(row, &line, contrast, middle, &inks);
    })
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn clouded(row: &mut [Points], line: &[f32], contrast: f32, middle: f32, inks: &[[f32; 4]; 2]) {
    let [dark, light] = inks;
    Points::change_with(row, [line], |[r, g, b, a], [n]| {
        let share = (middle + n * contrast).clamp(0.0, 1.0);
        let ink: [f32; 4] = std::array::from_fn(|i| dark[i] + (light[i] - dark[i]) * share);
        let left = 1.0 - ink[3];
        [r * left + ink[0] * a, g * left + ink[1] * a, b * left + ink[2] * a, a]
    });
}

fn noise_displacement(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    let bends = Clouds {
        cell: given.n("size") * field.k,
        octaves: given.n("detail").round() as i32,
        corner: field.at(0.0, 0.0),
        depth: depth(field, given),
        shape: Shape::Clouds,
    };
    let seed = given.n("seed") as u32;
    let mut ways = [bends.drawn(image, seed), bends.drawn(image, seed ^ 0x5bd1_e995)];
    let mut lines = [line(image.width()), line(image.width())];
    let far = given.n("amplitude") * field.k;
    let (own, pin) = (field.own, given.on("pin"));
    let held = |x: usize, from: f32, to: f32| {
        let near = (x as f32 + 0.5 - from).min(to - x as f32 - 0.5) / (far * 2.0).max(1.0);
        if pin {
            near.clamp(0.0, 1.0)
        } else {
            1.0
        }
    };
    let columns: Vec<f32> = (0..lines[0].len()).map(|x| held(x, own.left, own.right)).collect();
    moved(image, Beyond::Nothing, |y, xs, ys| {
        let far = far * held(y, own.top, own.bottom);
        for ((places, way), line) in [xs, ys].into_iter().zip(&mut ways).zip(&mut lines) {
            way.row(y, line);
            push(places, line, &columns, far);
        }
    })
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn push(places: &mut [f32], line: &[f32], held: &[f32], far: f32) {
    for ((place, n), held) in places.iter_mut().zip(line).zip(held) {
        *place += 2.2 * n / (1.0 + 4.84 * n * n).sqrt() * far * held;
    }
}

#[cfg(test)]
mod tests {
    use skia_safe::{surfaces, Color, Color4f, Paint, Rect};

    use super::super::named;
    use super::super::rows::readable;
    use super::*;

    fn picture(k: f32) -> Image {
        let mut surface = surfaces::raster_n32_premul(((160.0 * k) as i32, (90.0 * k) as i32)).unwrap();
        let canvas = surface.canvas();
        canvas.scale((k, k)).clear(Color::TRANSPARENT);
        canvas.draw_rect(Rect::from_xywh(20.0, 10.0, 120.0, 70.0), &Paint::new(Color4f::new(0.5, 0.5, 0.5, 1.0), None));
        surface.image_snapshot()
    }

    fn field(k: f32, frame: u32) -> Field {
        Field { k, own: Rect::from_xywh(20.0 * k, 10.0 * k, 120.0 * k, 70.0 * k), t: frame as f64 / 30.0, frame }
    }

    fn drawn(name: &str, given: &Given, k: f32, frame: u32) -> Vec<u8> {
        let done = (named(name).unwrap().run)(&picture(k), &field(k, frame), given).unwrap();
        readable(&done).unwrap().peek_pixels().unwrap().bytes().unwrap().to_vec()
    }

    fn usual(name: &str) -> Given {
        Given::usual(named(name).unwrap().params)
    }

    #[test]
    fn noise_moves_from_frame_to_frame_and_repeats_with_every_render() {
        for (name, still) in [
            ("grain", ("still", 1.0)),
            ("white-noise", ("still", 1.0)),
            ("fractal-noise", ("speed", 0.0)),
            ("noise-displacement", ("speed", 0.0)),
        ] {
            let (spec, given) = (named(name).unwrap(), usual(name));
            assert_eq!(drawn(name, &given, 1.0, 3), drawn(name, &given, 1.0, 3), "{name}");
            assert_ne!(drawn(name, &given, 1.0, 3), drawn(name, &given, 1.0, 4), "{name}");
            assert!((spec.moves)(&given), "{name}");
            let given = given.with(still.0, still.1);
            assert_eq!(drawn(name, &given, 1.0, 3), drawn(name, &given, 1.0, 4), "{name}");
            assert!(!(spec.moves)(&given), "{name}");
            assert_ne!(drawn(name, &given, 1.0, 3), drawn(name, &given.with("seed", 5.0), 1.0, 3), "{name}");
        }
    }

    #[test]
    fn grain_keeps_the_brightness() {
        let bytes = drawn("grain", &usual("grain"), 1.0, 3);
        let inside: Vec<f64> = bytes.chunks_exact(4).filter(|point| point[3] == 255).map(|point| point[1] as f64).collect();
        let mean = inside.iter().sum::<f64>() / inside.len() as f64;
        let spread = (inside.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / inside.len() as f64).sqrt();
        assert!((mean - 128.0).abs() < 1.0 && (7.0..13.0).contains(&spread), "{mean} {spread}");
        assert!(bytes.chunks_exact(4).all(|point| point[3] != 0 || point[..3] == [0; 3]));
    }

    #[test]
    fn a_film_looks_the_same_in_4k() {
        for (name, given) in [
            ("vignette", usual("vignette")),
            ("vignette", usual("vignette").with("roundness", 0.3).with_word("mode", "see-through")),
            ("fractal-noise", usual("fractal-noise").with("detail", 3.0)),
            ("noise-displacement", usual("noise-displacement")),
            ("white-noise", usual("white-noise")),
        ] {
            let (small, large) = (drawn(name, &given, 1.0, 3), drawn(name, &given, 2.0, 3));
            let mut off = 0.0;
            for (i, now) in small.iter().enumerate() {
                let (x, y, channel) = (i / 4 % 160, i / 640, i % 4);
                let at = |dx: usize, dy: usize| large[((y * 2 + dy) * 320 + x * 2 + dx) * 4 + channel] as f64;
                off += ((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)) / 4.0 - *now as f64).abs();
            }
            off /= small.len() as f64;
            assert!(off < 1.0, "{name}: {off}");
        }
    }

    #[test]
    fn a_displacement_stays_within_its_reach() {
        assert_eq!(
            drawn("noise-displacement", &usual("noise-displacement").with("amplitude", 0.0), 1.0, 3),
            drawn("grain", &usual("grain").with("amount", 0.0), 1.0, 3)
        );
        let given = usual("noise-displacement").with("amplitude", 6.0).with("size", 30.0);
        for (i, point) in drawn("noise-displacement", &given, 1.0, 3).chunks_exact(4).enumerate() {
            let (x, y) = (i % 160, i / 160);
            let is_near = (13..147).contains(&x) && (3..87).contains(&y);
            assert!(is_near || point == [0; 4], "{x} {y}: {point:?}");
        }
        let pinned = drawn("noise-displacement", &given.with("pin", 1.0), 1.0, 3);
        assert!(pinned.chunks_exact(4).enumerate().all(|(i, point)| {
            let (x, y) = (i % 160, i / 160);
            (point[3] > 0) == ((20..140).contains(&x) && (10..80).contains(&y))
        }));
    }

    #[test]
    fn a_vignette_leaves_the_middle_alone() {
        let point = |bytes: &[u8], x: usize, y: usize| <[u8; 4]>::try_from(&bytes[(y * 160 + x) * 4..][..4]).unwrap();
        let dark = drawn("vignette", &usual("vignette").with("amount", 1.0), 1.0, 0);
        assert_eq!(point(&dark, 80, 45), [128, 128, 128, 255]);
        assert!(point(&dark, 20, 10)[0] < 5 && point(&dark, 20, 10)[3] == 255);
        let clear = drawn("vignette", &usual("vignette").with("amount", 1.0).with_word("mode", "see-through"), 1.0, 0);
        assert!(point(&clear, 20, 10)[3] < 5 && point(&clear, 80, 45) == [128, 128, 128, 255]);
    }
}
