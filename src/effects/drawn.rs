//! Effects that draw the picture anew: in dots, lines, few colours or mirrored pieces.

use std::f32::consts::{PI, TAU};

use multiversion::multiversion;
use skia_safe::{surfaces, BlendMode, Image, Paint, Path, Point};

use super::color::luma;
use super::motion::inside;
use super::noise::chance;
use super::rows::{
    self, angle, cos, each_row, line, nearby, readable, shrunk, sin, smooth, spread_light, steepness, taken, written, Around, Beyond,
    Bytes, Points, Stretched, LANES,
};
use super::{choice, color, never, none, number, switch, Field, Given, Section, Spec, WHOLE};

pub const EFFECTS: &[Spec] = &[
    Spec {
        name: "cartoon",
        section: Section::Style,
        about: "Turns the picture into a drawing: flat, strong colours with dark lines around them.",
        params: &[
            number("levels", [5.0, 2.0, 32.0], WHOLE, "how many steps there are from dark to light"),
            number("smooth", [6.0, 0.0, 60.0], "px", "details smaller than this become one colour"),
            number("lines", [0.85, 0.0, 1.0], "", "how dark the lines are"),
            number("width", [2.5, 1.0, 30.0], "px", "of the lines"),
            number("saturation", [1.35, 0.0, 4.0], "×", "how strong the colours are"),
            color("line_color", "#15121c", "of the lines"),
        ],
        reach: none,
        moves: never,
        run: cartoon,
    },
    Spec {
        name: "edges",
        section: Section::Style,
        about: "Draws glowing lines where the picture changes, as neon tubes.",
        params: &[
            color("color", "#38f0ff", "of the lines, as far as `tint` says"),
            number("tint", [0.85, 0.0, 1.0], "", "0 leaves the lines the colours of the picture"),
            number("width", [2.5, 1.0, 40.0], "px", "of a line"),
            number("strength", [2.4, 0.0, 10.0], "×", "more shows weaker edges too"),
            number("glow", [18.0, 0.0, 200.0], "px", "how far the lines shine"),
            number("picture", [0.12, 0.0, 1.0], "", "how much of the picture is left between the lines"),
            switch("ground", true, "keeps the picture's shape as a dark ground; without it only the lines are left"),
        ],
        reach: |given, _| given.n("width") + given.n("glow") * 2.0,
        moves: never,
        run: edges,
    },
    Spec {
        name: "halftone",
        section: Section::Style,
        about: "Prints the picture in dots, as a comic or an old newspaper.",
        params: &[
            number("size", [12.0, 2.0, 400.0], "px", "from one dot to the next"),
            number("angle", [30.0, -100000.0, 100000.0], "°", "how the rows of dots are turned"),
            choice("ink", &["print", "one"], "cyan, magenta and yellow over each other, or one ink"),
            color("dark_color", "#17131f", "of the ink with `one`"),
            color("light_color", "#fbf4e4", "of the paper"),
            number("contrast", [1.2, 0.0, 5.0], "×", "how far the largest and the smallest dots are apart"),
        ],
        reach: none,
        moves: never,
        run: halftone,
    },
    Spec {
        name: "kaleidoscope",
        section: Section::Style,
        about: "Mirrors a piece of the picture around a point, again and again, while it turns.",
        params: &[
            number("pieces", [8.0, 2.0, 48.0], WHOLE, "how many mirrored pairs of pieces there are around the middle"),
            number("spin", [12.0, -720.0, 720.0], "°", "how far the piece turns through the picture in a second; 0 stands still"),
            number("angle", [0.0, -100000.0, 100000.0], "°", "where the piece is taken from"),
            number("x", [0.4, 0.0, 1.0], "", "the point that comes to the middle, as a share of the width"),
            number("y", [0.45, 0.0, 1.0], "", "the point that comes to the middle, as a share of the height"),
            number("zoom", [1.0, 0.1, 10.0], "×", "how large the piece is shown"),
        ],
        reach: none,
        moves: |given| given.n("spin") != 0.0,
        run: kaleidoscope,
    },
    Spec {
        name: "pixelate",
        section: Section::Style,
        about: "Shows the picture in large squares or dots, as an old game or a wall of lamps.",
        params: &[
            number("size", [16.0, 1.0, 1000.0], "px", "from one square to the next"),
            choice("shape", &["square", "round"], "squares, or round dots as on a wall of lamps"),
            number("gap", [0.0, 0.0, 0.9], "", "how much is left free between them, as a share of the size"),
        ],
        reach: none,
        moves: never,
        run: pixelate,
    },
    Spec {
        name: "posterize",
        section: Section::Style,
        about: "Leaves only a few steps of each colour, as on a screen-printed poster.",
        params: &[
            number("levels", [4.0, 2.0, 64.0], WHOLE, "how many steps are left"),
            choice("by", &["channels", "light"], "red, green and blue each have steps, or only light and dark, so that the colours stay"),
            number("amount", [1.0, 0.0, 1.0], "", "how much of it"),
        ],
        reach: none,
        moves: never,
        run: |image, _, given| {
            let steps = given.n("levels").round() - 1.0;
            let is_light = given.is("by", "light");
            each_row(image, false, |_, row| {
                if is_light {
                    stepped(row, steps, given.n("amount"))
                } else {
                    posterized(row, steps, given.n("amount"))
                }
            })
        },
    },
    Spec {
        name: "sharpen",
        section: Section::Style,
        about: "Makes fine detail stand out more clearly.",
        params: &[
            number("amount", [0.8, 0.0, 10.0], "×", "how much; too much draws bright seams"),
            number("radius", [1.0, 0.5, 8.0], "px", "how fine the detail is"),
            number("threshold", [0.01, 0.0, 0.5], "", "leaves smaller differences alone, such as the grain of a dark video"),
        ],
        reach: none,
        moves: never,
        run: |image, field, given| {
            let image = readable(image)?;
            let far = (given.n("radius") * field.k).round().max(1.0) as usize;
            let mut around = Around::new(&image, far, [[0.2126, 0.7152, 0.0722, 0.0], [0.0, 0.0, 0.0, 1.0]])?;
            let mut means = [line(image.width()), line(image.width())];
            each_row(&image, false, |y, row| {
                let planes = around.row(y);
                means.iter_mut().zip(planes).for_each(|(mean, rows)| nearby(rows, far, mean));
                sharpened(row, [&means[0], &means[1]], given.n("amount"), given.n("threshold"));
            })
        },
    },
    Spec {
        name: "sparkle",
        section: Section::Style,
        about: "Bright points become stars that twinkle, as on jewellery or water.",
        params: &[
            number("amount", [0.6, 0.0, 1.0], "", "how many of the bright points shine"),
            number("threshold", [0.7, 0.0, 1.0], "", "how bright a point must be"),
            number("size", [90.0, 4.0, 1000.0], "px", "of the largest stars, from tip to tip"),
            number("points", [4.0, 2.0, 12.0], WHOLE, "rays of a star"),
            number("angle", [0.0, -100000.0, 100000.0], "°", "turns the stars"),
            number("speed", [0.8, 0.0, 20.0], "", "how often a star lights up in a second; 0 stands still"),
            color("color", "#fff6e0", "of the stars"),
            number("seed", [0.0, 0.0, 10000.0], "", "another number lets other points shine"),
        ],
        reach: |given, _| given.n("size") / 2.0 + 1.0,
        moves: |given| given.n("speed") > 0.0 && given.n("amount") > 0.0,
        run: sparkle,
    },
];

// ---------- Few colours

/// Goes to the nearest step. The way between two of them is short but not a jump, or their border would have teeth.
#[inline(always)]
fn step(x: f32, steps: f32) -> f32 {
    let at = x * steps;
    let below = at.floor();
    let between = ((at - below - 0.5) * 24.0 + 0.5).max(0.0).min(1.0);
    (below + between) / steps
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn posterized(row: &mut [Points], steps: f32, amount: f32) {
    Points::change(row, |[r, g, b, a]| {
        let part = 1.0 / a.max(0.001);
        let one = |c: f32| c + (step(c * part, steps) * a - c) * amount;
        [one(r), one(g), one(b), a]
    });
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn stepped(row: &mut [Points], steps: f32, amount: f32) {
    Points::change(row, |[r, g, b, a]| {
        let light = luma([r, g, b]);
        let to = step(light / a.max(0.001), steps) * a;
        let gain = 1.0 + ((to + 0.002) / (light + 0.002) - 1.0) * amount;
        [r * gain, g * gain, b * gain, a]
    });
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn sharpened(row: &mut [Points], means: [&[f32]; 2], amount: f32, threshold: f32) {
    Points::change_with(row, means, |[r, g, b, a], [light, opacity]| {
        // Compared with what is there of the picture, so that the outline of a text is no detail.
        let off = luma([r, g, b]) - light * a / opacity.max(0.001);
        let more = (off.abs() - threshold).max(0.0).copysign(off) * amount * 2.0;
        [(r + more).max(0.0), (g + more).max(0.0), (b + more).max(0.0), a]
    });
}

/// Edges are found in light, colour and outline alike.
const EDGES: [f32; 4] = [0.36, 0.42, 0.16, 0.3];

fn cartoon(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    let image = readable(image)?;
    let width = image.width();
    let small = shrunk(&image, (given.n("smooth") * field.k * 0.6).max(1.0))?;
    let mut flat = Stretched::new(&small, [width, image.height()])?;
    let mut other = Points::row(width);
    let far = (given.n("width") * field.k * 0.5).round().max(1.0) as usize;
    let mut around = Around::new(&image, far, [EDGES])?;
    let mut lines = line(width);
    let [r, g, b, a] = given.rgba("line_color");
    let look = Drawn { steps: given.n("levels").round() - 1.0, saturation: given.n("saturation"), ink: [r, g, b, given.n("lines") * a] };
    each_row(&image, false, |y, row| {
        flat.row(y, &mut other);
        steepness(around.row(y)[0], far, &mut lines);
        drawn(row, &other, &lines, &look);
    })
}

struct Drawn {
    steps: f32,
    saturation: f32,
    ink: [f32; 4],
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn drawn(row: &mut [Points], flat: &[Points], lines: &[f32], look: &Drawn) {
    let [red, green, blue, strength] = look.ink;
    Points::change_pair(row, flat, [lines], |own, flat, [edge]| {
        let a = own[3];
        // As much as the soft copy has where a glyph ends.
        let fill = a / flat[3].max(0.02);
        let [r, g, b] = [flat[0] * fill, flat[1] * fill, flat[2] * fill];
        // Small differences go, large ones stay sharp.
        let off = (own[0] - r).abs().max((own[1] - g).abs()).max((own[2] - b).abs());
        let stays = smooth(0.07, 0.2, off);
        let [r, g, b] = [r + (own[0] - r) * stays, g + (own[1] - g) * stays, b + (own[2] - b) * stays];
        let light = luma([r, g, b]);
        // A little brighter than it was: the darkest step would be black.
        let to = step(light / a.max(0.001), look.steps) * 0.9 * a + 0.1 * a;
        let gain = (to * 0.75 + light * 0.25 + 0.002) / (light + 0.002);
        let ink = smooth(0.075, 0.22, edge) * strength;
        let one = |c: f32, ink_color: f32| {
            let c = ((light + (c - light) * look.saturation) * gain).max(0.0).min(a);
            c + (ink_color * a - c) * ink
        };
        [one(r, red), one(g, green), one(b, blue), a]
    });
}

// ---------- Lines

fn edges(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    let image = readable(image)?;
    let size = [image.width(), image.height()];
    let far = (given.n("width") * field.k * 0.5).round().max(1.0) as usize;
    let (tint, strength, color) = (given.n("tint"), given.n("strength"), given.rgba("color"));
    let radius = given.n("glow") * field.k;
    let glow = if radius >= 1.0 {
        // The light of lines that were found in a small copy, where they are as wide as a point of it.
        let small = readable(&shrunk(&image, (radius / 6.0).max(1.0))?)?;
        let mut around = Around::new(&small, 1, [EDGES])?;
        let mut steep = line(small.width());
        let lines = each_row(&small, false, |y, row| {
            steepness(around.row(y)[0], 1, &mut steep);
            traced(row, &steep, color, tint, strength);
        })?;
        Some(spread_light(&lines, 6.0)?)
    } else {
        None
    };
    let mut glow = glow.as_ref().and_then(|glow| Stretched::new(glow, size));
    let mut around = Around::new(&image, far, [EDGES])?;
    let mut steep = line(size[0]);
    let mut shine = Points::row(size[0]);
    let mut own = Points::row(size[0]);
    let ground = [given.n("picture"), if given.on("ground") { 1.0 } else { 0.0 }];
    each_row(&image, true, |y, row| {
        if let Some(glow) = &mut glow {
            glow.row(y, &mut shine);
        }
        steepness(around.row(y)[0], far, &mut steep);
        own.clone_from_slice(row);
        traced(row, &steep, color, tint, strength);
        glowing(row, &shine, &own, ground);
    })
}

/// The lines alone, in their colour.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn traced(row: &mut [Points], steep: &[f32], [red, green, blue, opacity]: [f32; 4], tint: f32, strength: f32) {
    Points::change_with(row, [steep], |[r, g, b, _], [steep]| {
        let line = smooth(0.12, 0.6, steep * strength) * opacity;
        // The colour of the picture at its strongest.
        let most = r.max(g).max(b);
        let part = 1.0 / most.max(0.05);
        let grey = 1.0 - (most * 20.0).min(1.0);
        let one = |c: f32, color: f32| {
            let own = c * part + grey;
            (own + (color - own) * tint) * line
        };
        [one(r, red), one(g, green), one(b, blue), line]
    });
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn glowing(row: &mut [Points], shine: &[Points], own: &[Points], [picture, ground]: [f32; 2]) {
    for ((points, shine), own) in row.iter_mut().zip(shine).zip(own) {
        for i in 0..LANES {
            let line = points.a[i];
            // The middle of a line is so bright that it turns white.
            let white = line * line * 0.35;
            let below = 1.0 - line;
            let a = own.a[i] * ground.max(picture);
            let light = (shine.a[i] * 1.8).min(1.0);
            let one = |line: f32, shine: f32, own: f32| line + white * (1.0 - line) + (shine * 1.8 + own * picture * (1.0 - light)) * below;
            points.r[i] = one(points.r[i], shine.r[i], own.r[i]);
            points.g[i] = one(points.g[i], shine.g[i], own.g[i]);
            points.b[i] = one(points.b[i], shine.b[i], own.b[i]);
            points.a[i] = 1.0 - (1.0 - a) * (1.0 - light) * below;
        }
    }
}

// ---------- Dots and squares

fn halftone(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    let size = (given.n("size") * field.k).max(1.5);
    let small = shrunk(image, (size * 0.55).max(1.0))?;
    let mut soft = Stretched::new(&small, [image.width(), image.height()])?;
    let mut tone = Points::row(image.width());
    let turned = |more: f32| {
        let (sin, cos) = (given.n("angle") + more).to_radians().sin_cos();
        [cos / size, sin / size]
    };
    let middle = field.at(0.5, 0.5);
    let dots = Dots {
        ways: [turned(15.0), turned(45.0), turned(0.0)],
        size,
        contrast: given.n("contrast"),
        ink: given.rgba("dark_color"),
        paper: given.rgba("light_color"),
        middle,
    };
    let is_one = given.is("ink", "one");
    each_row(image, false, |y, row| {
        soft.row(y, &mut tone);
        let down = y as f32 + 0.5 - middle[1];
        if is_one {
            dotted(row, &tone, down, &dots);
        } else {
            printed(row, &tone, down, &dots);
        }
    })
}

struct Dots {
    ways: [[f32; 2]; 3],
    size: f32,
    contrast: f32,
    ink: [f32; 4],
    paper: [f32; 4],
    middle: [f32; 2],
}

/// How much of a point the dot of a grid covers, for a share of ink from 0 to 1.
#[inline(always)]
fn dot(x: f32, y: f32, [cos, sin]: [f32; 2], ink: f32, size: f32) -> f32 {
    let (u, v) = (x * cos + y * sin, y * cos - x * sin);
    let (u, v) = (u - (u + 0.5).floor(), v - (v + 0.5).floor());
    let ink = ink.max(0.0).min(1.0);
    let full = ((ink - 0.7) * (1.0 / 0.3)).max(0.0);
    // Dots that touch have to grow faster to cover as much more.
    let radius = (ink * 0.318_31).sqrt() + 0.19 * full * full - 0.02 * (1.0 - (ink * 12.0).min(1.0));
    ((radius - (u * u + v * v).sqrt()) * size + 0.5).max(0.0).min(1.0)
}

#[inline(always)]
fn harder(ink: f32, contrast: f32) -> f32 {
    (ink - 0.5) * contrast + 0.5
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn dotted(row: &mut [Points], tone: &[Points], y: f32, dots: &Dots) {
    let mut x = line_from(dots.middle[0]);
    for (points, tone) in row.iter_mut().zip(tone) {
        for i in 0..LANES {
            let light = luma([tone.r[i], tone.g[i], tone.b[i]]) / tone.a[i].max(0.001);
            let ink = dot(x[i], y, dots.ways[0], harder(1.0 - light, dots.contrast), dots.size);
            let a = points.a[i];
            let one = |c: usize| (dots.paper[c] * dots.paper[3] * (1.0 - ink * dots.ink[3]) + dots.ink[c] * dots.ink[3] * ink) * a;
            (points.r[i], points.g[i], points.b[i]) = (one(0), one(1), one(2));
            points.a[i] = (1.0 - (1.0 - dots.paper[3]) * (1.0 - ink * dots.ink[3])) * a;
            x[i] += LANES as f32;
        }
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn printed(row: &mut [Points], tone: &[Points], y: f32, dots: &Dots) {
    let mut x = line_from(dots.middle[0]);
    let [red, green, blue, opacity] = dots.paper;
    for (points, tone) in row.iter_mut().zip(tone) {
        for i in 0..LANES {
            let part = 1.0 / tone.a[i].max(0.001);
            let ink = |c: f32, way: [f32; 2]| dot(x[i], y, way, harder(1.0 - c * part, dots.contrast), dots.size) * 0.95;
            let [c, m, l] = [ink(tone.r[i], dots.ways[0]), ink(tone.g[i], dots.ways[1]), ink(tone.b[i], dots.ways[2])];
            let a = points.a[i] * (1.0 - (1.0 - opacity) * (1.0 - c) * (1.0 - m) * (1.0 - l));
            // Printed colours are not clean: each takes a little of the light of the others.
            points.r[i] = red * (1.0 - c) * (1.0 - 0.06 * m) * a;
            points.g[i] = green * (1.0 - m) * (1.0 - 0.18 * c) * (1.0 - 0.05 * l) * a;
            points.b[i] = blue * (1.0 - l) * (1.0 - 0.12 * m) * a;
            points.a[i] = a;
            x[i] += LANES as f32;
        }
    }
}

/// The way from `middle` to each point of the first block of a row.
#[inline(always)]
fn line_from(middle: f32) -> [f32; LANES] {
    let mut x = [0.0; LANES];
    for (i, x) in x.iter_mut().enumerate() {
        *x = i as f32 + 0.5 - middle;
    }
    x
}

fn pixelate(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    let size = (given.n("size") * field.k).max(1.0);
    let image = readable(image)?;
    let from = Bytes::of(&image)?;
    let corner = field.at(0.0, 0.0);
    // The border of each square, and the square of each point.
    let cells = |first: f32, long: i32| {
        let begin = first - (first / size).ceil().max(0.0) * size;
        let count = ((long as f32 - begin) / size).ceil().max(1.0) as i32;
        let ends: Vec<usize> = (1..=count).map(|i| (begin + i as f32 * size).round().clamp(0.0, long as f32) as usize).collect();
        (begin, ends)
    };
    let ((left, columns), (top, lines)) = (cells(corner[0], image.width()), cells(corner[1], image.height()));
    let colors = rows::means(&from, &columns, &lines);
    let is_round = given.is("shape", "round");
    let half = (1.0 - given.n("gap")) * size * 0.5;
    let is_whole = !is_round && given.n("gap") == 0.0;
    // How far each point is from the middle of its square.
    let off = |at: usize, begin: f32| {
        let on = (at as f32 + 0.5 - begin) / size;
        (on - on.floor() - 0.5).abs() * size
    };
    let across: Vec<f32> = (0..line(image.width()).len()).map(|x| off(x, left)).collect();
    let mut plain = Points::row(image.width());
    let mut ready = None;
    written([image.width(), image.height()], false, |y, row| {
        let cell = lines.partition_point(|end| *end <= y).min(lines.len() - 1);
        if ready != Some(cell) {
            let mut x = 0;
            for (color, end) in colors[cell * columns.len()..].iter().zip(&columns) {
                while x < *end {
                    let (points, i) = (&mut plain[x / LANES], x % LANES);
                    [points.r[i], points.g[i], points.b[i], points.a[i]] = *color;
                    x += 1;
                }
            }
            ready = Some(cell);
        }
        row.clone_from_slice(&plain);
        if !is_whole {
            lamps(row, &across, off(y, top), half, is_round);
        }
    })
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn lamps(row: &mut [Points], across: &[f32], down: f32, half: f32, is_round: bool) {
    let round = if is_round { 1.0 } else { 0.0 };
    Points::change_with(row, [across], |[r, g, b, a], [across]| {
        let far = across.max(down) * (1.0 - round) + (across * across + down * down).sqrt() * round;
        let seen = (half - far + 0.5).max(0.0).min(1.0);
        [r * seen, g * seen, b * seen, a * seen]
    });
}

// ---------- Mirrors and stars

struct Pieces {
    middle: [f32; 2],
    from: [f32; 2],
    wide: f32,
    turn: f32,
    scale: f32,
    limits: [[f32; 2]; 2],
}

fn kaleidoscope(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    let image = readable(image)?;
    let own = field.own;
    let turn = f64::from(given.n("angle")) + f64::from(given.n("spin")) * field.t;
    let pieces = Pieces {
        middle: field.at(0.5, 0.5),
        from: field.at(given.n("x"), given.n("y")),
        wide: PI / given.n("pieces").round(),
        turn: turn.rem_euclid(360.0).to_radians() as f32,
        scale: 1.0 / given.n("zoom"),
        limits: inside(field, &image),
    };
    let from = Bytes::of(&image)?;
    let mut places = [line(image.width()), line(image.width())];
    written([image.width(), image.height()], false, |y, row| {
        let down = y as f32 + 0.5;
        if down < own.top || down > own.bottom {
            return row.fill(Points::default());
        }
        folded(&mut places, down, [own.left, own.right], &pieces);
        taken(row, &from, Beyond::Nothing, [&places[0], &places[1]]);
    })
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn folded(places: &mut [Vec<f32>; 2], down: f32, [left, right]: [f32; 2], pieces: &Pieces) {
    let [xs, ys] = places;
    let dy = down - pieces.middle[1];
    // Mirrored at the edges of the box as often as needed.
    let within = |at: f32, [from, to]: [f32; 2]| {
        let long = (to - from).max(1.0);
        let on = (at - from) / (2.0 * long);
        from + (on - (on + 0.5).floor()).abs() * 2.0 * long
    };
    for (x, (to_x, to_y)) in xs.iter_mut().zip(ys).enumerate() {
        let x = x as i32 as f32 + 0.5;
        let dx = x - pieces.middle[0];
        let far = (dx * dx + dy * dy).sqrt() * pieces.scale;
        // Counted from the top, so that the figure stands upright.
        let part = angle(dx, -dy) / (2.0 * pieces.wide);
        let around = (part - (part + 0.5).floor()).abs() * 2.0 * pieces.wide + pieces.turn;
        let is_out = if (x < left) | (x > right) { 1e6 } else { 0.0 };
        *to_x = within(pieces.from[0] + sin(around) * far, pieces.limits[0]) - is_out;
        *to_y = within(pieces.from[1] - cos(around) * far, pieces.limits[1]);
    }
}

/// The parts of a small copy in which a bright point is looked for, in its points.
const FIELD: usize = 11;

fn sparkle(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    let (size, seed) = (given.n("size") * field.k, given.n("seed") as u32);
    // Found in a small copy, so that a film in 4K has its stars in the same places.
    let by = 5.0 * field.k;
    let small = readable(&shrunk(image, by.max(1.0))?)?;
    let from = Bytes::of(&small)?;
    let (w, h) = (small.width() as usize, small.height() as usize);
    let steps = [image.width() as f32 / w as f32, image.height() as f32 / h as f32];
    let lights: Vec<f32> = (0..h)
        .flat_map(|y| from.row(y).as_chunks::<4>().0)
        // Strong colours shine too, although they are darker than white.
        .map(|[b, g, r, _]| (luma([*r, *g, *b].map(f32::from)) + f32::from(*r.max(g).max(b))) / 510.0)
        .collect();
    let (threshold, amount) = (given.n("threshold"), given.n("amount"));
    let [r, g, b, a] = given.rgba("color");
    let star = star(given.n("points").round() as usize, given.n("angle"));
    let mut surface = surfaces::raster_n32_premul((image.width(), image.height()))?;
    let canvas = surface.canvas();
    canvas.draw_image(image, (0, 0), None);
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_blend_mode(BlendMode::Screen);
    for (row, y) in (0..h).step_by(FIELD).enumerate() {
        for (column, x) in (0..w).step_by(FIELD).enumerate() {
            let one = |of: u32| (chance(column as u32, row as u32 + of * 4096, seed) >> 8) as f32 / (1 << 24) as f32;
            if one(1) >= amount {
                continue;
            }
            let (mut best, mut sum, mut count) = ((f32::MIN, 0, 0), 0.0, 0.0);
            for y in y..(y + FIELD).min(h) {
                for x in x..(x + FIELD).min(w) {
                    let light = lights[y * w + x];
                    (sum, count) = (sum + light, count + 1.0);
                    // Chance decides where everything is as bright.
                    let light = light + 0.04 * (chance(x as u32, y as u32, seed + 9) >> 24) as f32 / 255.0;
                    if light > best.0 {
                        best = (light, x, y);
                    }
                }
            }
            let (light, x, y) = best;
            // A sky or a white wall has no points that stand out.
            let stands_out = smooth(0.05, 0.25, light - sum / count);
            let bright = smooth(threshold, (threshold + 0.2).min(1.0), light) * (0.25 + 0.75 * stands_out);
            // Each star has a time of its own, and rests in between.
            let turn =
                TAU * (field.t * f64::from(given.n("speed")) * f64::from(0.6 + 0.8 * one(2)) + f64::from(one(3))).rem_euclid(1.0) as f32;
            let twinkle = if given.n("speed") > 0.0 { smooth(-0.35, 1.0, turn.sin()) } else { 0.4 + 0.6 * one(4) };
            let now = bright * twinkle * (0.45 + 0.55 * one(5));
            if now < 0.04 {
                continue;
            }
            let at = Point::new((x as f32 + 0.5) * steps[0], (y as f32 + 0.5) * steps[1]);
            let half = size / 2.0 * now;
            for (share, scale) in [(0.14, 0.0), (0.95, 1.0)] {
                paint.set_color4f(skia_safe::Color4f::new(r, g, b, a * share * now.sqrt()), None);
                if scale == 0.0 {
                    // The light around it, in steps that are too weak to be told apart.
                    for far in [0.36, 0.26, 0.17, 0.09] {
                        canvas.draw_circle(at, half * far, &paint);
                    }
                } else {
                    let mut place = skia_safe::Matrix::translate((at.x, at.y));
                    place.pre_scale((half, half), None);
                    canvas.draw_path(&star.with_transform(&place), &paint);
                }
            }
        }
    }
    Some(surface.image_snapshot())
}

/// Rays with hollow sides around 0. Every second one is shorter if there are more than four.
fn star(points: usize, turn: f32) -> Path {
    let mut path = skia_safe::PathBuilder::new();
    let at = |i: f32, far: f32| {
        let (sin, cos) = (i / points as f32 * TAU + turn.to_radians()).sin_cos();
        Point::new(sin * far, -cos * far)
    };
    path.move_to(at(0.0, 1.0));
    for i in 0..points {
        let next = i as f32 + 1.0;
        let far = if points > 4 && points % 2 == 0 && i % 2 == 0 { 0.5 } else { 1.0 };
        path.quad_to(at(next - 0.5, 0.03), at(next, far));
    }
    path.close();
    path.detach()
}
