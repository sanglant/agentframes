//! Effects that show the picture as an old device does: a video tape, a film projector, a tube.

use multiversion::multiversion;
use skia_safe::{BlendMode, Color4f, Image, Paint, PathBuilder, Point};

use super::color::luma;
use super::motion::{held, inside, swing};
use super::noise::{chance, tile, Tile, SPREAD};
use super::rows::{exp, line, readable, shrunk, taken, written, Beyond, Bytes, Points, Slider, Stretched, Way, LANES};
use super::{choice, none, number, paint, Field, Given, Section, Spec};

pub const EFFECTS: &[Spec] = &[
    Spec {
        name: "crt",
        section: Section::Style,
        about: "Shows the picture on the curved glass of an old tube, in lines and coloured points.",
        params: &[
            number("curve", [0.25, 0.0, 1.0], "", "how much the glass bends the picture"),
            number("lines", [0.45, 0.0, 1.0], "", "how dark it is between the lines"),
            number("size", [4.0, 1.0, 60.0], "px", "from one line to the next"),
            number("points", [0.3, 0.0, 1.0], "", "how clearly each point falls into red, green and blue"),
            number("roll", [0.12, 0.0, 1.0], "", "how bright the band is that runs down the picture; 0 lets nothing move"),
        ],
        reach: none,
        moves: |given| given.n("roll") > 0.0,
        run: crt,
    },
    Spec {
        name: "old-film",
        section: Section::Style,
        about: "Plays the picture as a worn silent film: brown, scratched, dusty and flickering.",
        params: &[
            number("age", [0.85, 0.0, 1.0], "", "how much of the colour has turned to brown"),
            number("scratches", [0.5, 0.0, 1.0], "", "how many scratches run down"),
            number("dust", [0.5, 0.0, 1.0], "", "how much dust and hair lies on it"),
            number("flicker", [0.4, 0.0, 1.0], "", "how uneven the light is"),
            number("jump", [5.0, 0.0, 100.0], "px", "how far the picture jumps in the projector"),
            number("grain", [0.3, 0.0, 1.0], "", "how strong the grain is"),
            number("rate", [16.0, 1.0, 60.0], "", "pictures a second of the old film"),
            number("seed", [0.0, 0.0, 10000.0], "", "another number gives other scratches"),
        ],
        reach: none,
        moves: |_| true,
        run: old_film,
    },
    Spec {
        name: "vhs",
        section: Section::Style,
        about: "Plays the picture from a worn video tape, with running colours, noise and torn lines.",
        params: &[
            number("bleed", [20.0, 0.0, 200.0], "px", "how far the colours run"),
            number("wobble", [3.0, 0.0, 100.0], "px", "how far the lines sway to the side"),
            number("tear", [0.5, 0.0, 1.0], "", "how much the band breaks that wanders over the picture, and the lines at the bottom"),
            number("noise", [0.5, 0.0, 1.0], "", "how much it snows"),
            number("fade", [0.45, 0.0, 1.0], "", "how much black and colour have faded"),
            number("seed", [0.0, 0.0, 10000.0], "", "another number gives another tape"),
            choice("edge", &["kept", "free"], "lines sway inside of the outline, or leave it"),
        ],
        reach: |given, _| if given.is("edge", "kept") { 0.0 } else { given.n("wobble") + 60.0 * given.n("tear") + 2.0 },
        moves: |_| true,
        run: vhs,
    },
];

/// From 0 to below 1.
fn share_of(n: u32) -> f32 {
    (n >> 8) as f32 / (1 << 24) as f32
}

fn vhs(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    let k = field.k;
    let (bleed, wobble, tear) = (given.n("bleed") * k, given.n("wobble") * k, given.n("tear"));
    let (seed, is_kept) = (given.n("seed"), given.is("edge", "kept"));
    let image = readable(image)?;
    let small = shrunk(&image, (bleed / 2.0).max(1.0))?;
    let from = Bytes::of(&image)?;
    let mut soft = Stretched::new(&small, [image.width(), image.height()])?;
    let [ends, rows] = inside(field, &image);
    let ends = is_kept.then(|| ends.map(|x| x as usize));
    let mut slider = Slider::new(image.width(), wobble + 45.0 * k * tear + bleed);
    let tick = (field.t * 30.0 + 1e-3).floor() as i64;
    let (top, high) = (field.own.top, field.own.height().max(1.0));
    // The band goes up through the picture and is away for a while.
    let band = 1.3 - (field.t * 0.19 + f64::from(seed) * 0.37 + 0.3).rem_euclid(1.0) as f32 * 1.7;
    let mut second = Points::row(image.width());
    let columns: Vec<u32> =
        (0..line(image.width()).len()).map(|x| ((x as f32 + 0.5 - field.own.left) / (5.0 * k).max(1.0)).floor() as i32 as u32).collect();
    let mut shades = vec![0.0; columns.len() + 2 * LANES];
    let look = Tape { ring: (3.0 * k).round().clamp(1.0, LANES as f32) as usize, noise: given.n("noise"), fade: given.n("fade") };
    written([image.width(), image.height()], false, |y, row| {
        let down = (y as f32 + 0.5 - top) / k;
        // A line of the tape is two pixels of the film high.
        let tape = (down / 2.0).floor();
        let on = (y as f32 + 0.5 - top) / high;
        let near = 1.0 - ((on - band) / 0.07).abs();
        let foot = ((on - 0.975) / 0.025).clamp(0.0, 1.0);
        let any = chance(tape as i32 as u32, tick as u32, seed as u32 + 3);
        let calm =
            swing(f64::from(tape) * 0.021 + field.t * 1.7, seed, 21) + 0.35 * swing(f64::from(tape) * 0.31 + field.t * 9.0, seed, 22);
        let broken = near.max(0.0) * (0.4 + 1.1 * share_of(any)) + foot * 1.5;
        let far = calm / 1.35 * wobble + broken * tear * 28.0 * k * if foot > 0.0 { -1.0 } else { 1.0 };
        from.points(y, row);
        soft.row(y, &mut second);
        let middle = y as f32 + 0.5;
        if !is_kept || (middle >= rows[0] && middle <= rows[1]) {
            slider.row(row, far, ends);
            // Colour comes late.
            slider.row(&mut second, far + bleed * 0.45, ends);
        }
        let streaks = near.max(foot).max(0.0) * tear;
        let own = Tape { noise: look.noise * (0.35 + 0.65 * share_of(chance(any, 5, 9))) + streaks * 0.5, ..look };
        let snow = if share_of(chance(any, 1, 2)) < 0.03 * look.noise + 0.35 * streaks { 0.8 } else { 0.08 };
        played(row, &second, &mut shades, &columns, any, snow, &own);
    })
}

#[derive(Clone, Copy)]
struct Tape {
    ring: usize,
    noise: f32,
    fade: f32,
}

/// Light comes from the row and is softened, colour from the soft one.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn played(row: &mut [Points], soft: &[Points], shades: &mut [f32], columns: &[u32], any: u32, snow: f32, tape: &Tape) {
    let far = tape.ring;
    for (points, to) in row.iter().zip(shades[LANES..].as_chunks_mut::<LANES>().0) {
        let mut light = [0.0; LANES];
        for i in 0..LANES {
            light[i] = luma([points.r[i], points.g[i], points.b[i]]);
        }
        *to = light;
    }
    let (first, last, end) = (shades[LANES], shades[shades.len() - LANES - 1], shades.len() - LANES);
    shades[..LANES].fill(first);
    shades[end..].fill(last);
    let (pale, lift) = (1.0 - 0.45 * tape.fade, 0.09 * tape.fade);
    for (block, ((points, soft), columns)) in row.iter_mut().zip(soft).zip(columns.as_chunks::<LANES>().0).enumerate() {
        let at = |far: usize| -> &[f32; LANES] { shades[block * LANES + far..].first_chunk().expect("a block on both sides") };
        let (own, left, right) = (at(LANES), at(LANES - far), at(LANES + far));
        for i in 0..LANES {
            let a = points.a[i];
            let soft_light = luma([soft.r[i], soft.g[i], soft.b[i]]);
            // Softened, with the bright edge that a recorder adds behind a dark one.
            let light = 0.5 * own[i] + 0.25 * (left[i] + right[i]) + 0.35 * (own[i] - left[i]);
            let n = chance(columns[i], any, 77);
            let n = (n >> 24) as i32 as f32 * (1.0 / 255.0);
            // Few points are bright, most are nearly dark.
            let n = n * n * n * n;
            let light = light * (1.0 - lift * 1.4) + lift * a + (n * (0.25 + snow) - 0.04) * tape.noise * a;
            let one = |soft: f32| light + (soft - soft_light) * pale;
            points.r[i] = one(soft.r[i]) + 0.012 * a;
            points.g[i] = one(soft.g[i]);
            points.b[i] = one(soft.b[i]) + 0.02 * a;
        }
    }
}

fn old_film(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    let (k, seed) = (field.k, given.n("seed") as u32);
    let tick = (field.t * f64::from(given.n("rate")) + 1e-3).floor() as i64 as u32;
    let any = |of: u32| share_of(chance(tick, seed, 200 + of));
    let image = readable(image)?;
    let from = Bytes::of(&image)?;
    let limits = inside(field, &image);
    // Now and then it jumps far, otherwise it only trembles.
    let far = given.n("jump") * k * if any(0) < 0.12 { 1.0 } else { 0.22 };
    let by = [(any(1) - 0.5) * far * 0.8, (any(2) - 0.5) * 2.0 * far];
    let mut places = [line(image.width()), line(image.width())];
    let way = Way::new([0.0; 2], 0.0, [1.0; 2], by);
    let Tile { side, channels } = &*tile(((1.8 * k / 2.355 * 20.0).round() * 5.0).max(5.0) as u32);
    let (across, down) = ((any(3) * *side as f32) as usize, (any(4) * *side as f32) as usize);
    let light = 1.0 + (any(5) - 0.6) * 0.5 * given.n("flicker");
    let look = [given.n("age"), light, given.n("grain") * 0.13 / SPREAD, 0.0];
    // One side is darker than the other, and which one changes slowly.
    let lean = swing(f64::from(tick) * 0.3, given.n("seed"), 31) * 0.25 * given.n("flicker") / image.width() as f32;
    let aged = written([image.width(), image.height()], false, |y, row| {
        way.places(y, places.each_mut().map(|line| line.as_mut_slice()));
        held(&mut places, y, &limits);
        taken(row, &from, Beyond::Edge, [&places[0], &places[1]]);
        let start = (y + down) % side * (side + LANES);
        aged(row, &channels[1][start..start + side + LANES], across, look, lean);
    })?;
    let (own, seconds) = (field.own, field.t);
    let ink = |light: f32, opacity: f32| {
        let mut paint = Paint::new(Color4f::new(light, light * 0.96, light * 0.88, opacity), None);
        paint.set_anti_alias(true).set_blend_mode(BlendMode::SrcATop);
        paint
    };
    let amounts = [given.n("scratches"), given.n("dust")];
    // As many for a small element as fit into it.
    let room = (own.width() * own.height() / (k * k) / (1920.0 * 1080.0)).sqrt().clamp(0.15, 2.0);
    paint(&aged, |canvas| {
        canvas.draw_image(&aged, (0, 0), None);
        for i in 0..(amounts[0] * 9.0 * room).ceil() as u32 {
            // A scratch stays for a while, wanders a little, and another one follows somewhere else.
            let long = 0.35 + 1.4 * share_of(chance(i, seed, 300));
            let turn = (seconds / f64::from(long)).floor() as i64 as u32;
            let one = |of: u32| share_of(chance(turn.wrapping_mul(31).wrapping_add(i), seed, 310 + of));
            if one(0) > 0.25 + 0.5 * amounts[0] {
                continue;
            }
            let x = own.left
                + own.width() * (one(1) + 0.012 * swing(f64::from(tick) * 0.35, i as f32, 320 + i))
                + (any(10 + i) - 0.5) * 2.0 * k;
            let (mut from, mut to) = (own.top - 2.0, own.bottom + 2.0);
            if one(2) < 0.35 {
                (from, to) = (own.top + own.height() * any(30 + i) * 0.7, own.top + own.height() * (0.3 + 0.7 * any(50 + i)));
            }
            let mut paint = if one(3) < 0.7 { ink(1.0, 0.18 + 0.3 * one(4)) } else { ink(0.05, 0.2 + 0.3 * one(4)) };
            paint.set_stroke_width((0.8 + 1.4 * one(5) * one(5)) * k);
            canvas.draw_line((x, from), (x + (one(6) - 0.5) * 8.0 * k, to), &paint);
        }
        for i in 0..(amounts[1] * 40.0 * room).round() as u32 {
            let one = |of: u32| share_of(chance(tick, seed.wrapping_add(i * 97), 400 + of));
            let at = Point::new(own.left + own.width() * one(0), own.top + own.height() * one(1));
            let paint = &mut if one(2) < 0.6 { ink(0.04, 0.45 + 0.4 * one(3)) } else { ink(1.0, 0.4 + 0.4 * one(3)) };
            let mut shape = PathBuilder::new();
            if one(4) < 0.1 {
                // A hair.
                let end = |of: u32| Point::new((one(of) - 0.5) * 90.0 * k, (one(of + 1) - 0.5) * 90.0 * k);
                shape.move_to(at).cubic_to(at + end(5), at + end(7), at + end(9));
                paint.set_style(skia_safe::PaintStyle::Stroke).set_stroke_width(1.3 * k);
            } else {
                let size = (1.2 + 7.0 * one(5) * one(5) * one(5)) * k;
                for j in 0..7 {
                    let (sin, cos) = (j as f32 / 7.0 * std::f32::consts::TAU).sin_cos();
                    let far = size * (0.5 + one(10 + j));
                    let point = at + Point::new(cos * far, sin * far);
                    if j == 0 {
                        shape.move_to(point)
                    } else {
                        shape.line_to(point)
                    };
                }
                shape.close();
            }
            canvas.draw_path(&shape.detach(), paint);
        }
    })
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn aged(row: &mut [Points], grains: &[i8], across: usize, [age, light, strength, _]: [f32; 4], lean: f32) {
    let middle = (row.len() * LANES / 2) as f32;
    for (block, points) in row.iter_mut().enumerate() {
        let from = (across + block * LANES) % (grains.len() - LANES);
        let gain = light + lean * ((block * LANES) as f32 - middle);
        Points::change_with(std::slice::from_mut(points), [&grains[from..]], |[r, g, b, a], [grain]| {
            let all = luma([r, g, b]);
            // Harder than the picture was, and never quite black or white.
            let hard = all + (all * all * (3.0 * a - 2.0 * all) - all) * 0.7 * age * a;
            let tone = (hard * 0.9 + 0.045 * a) * gain + grain as f32 * strength * a;
            let one = |c: f32, brown: f32| c * gain + grain as f32 * strength * a * (1.0 - age) + (tone * brown - c * gain) * age;
            [one(r, 1.1), one(g, 0.94), one(b, 0.72), a]
        });
    }
}

struct Tube {
    middle: [f32; 2],
    half: [f32; 2],
    curve: [f32; 2],
    fit: [f32; 2],
}

fn crt(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    let image = readable(image)?;
    let from = Bytes::of(&image)?;
    let (own, limits) = (field.own, inside(field, &image));
    let half = [own.width() / 2.0, own.height() / 2.0];
    let bend = given.n("curve") * 0.32;
    // Alike to all sides, whatever the shape of the box.
    let least = half[0].min(half[1]) / half[0].max(half[1]).max(1.0);
    let curve = if half[0] > half[1] { [bend * least, bend] } else { [bend, bend * least] };
    let tube = Tube { middle: field.at(0.5, 0.5), half, curve, fit: curve.map(|curve| 1.0 / (1.0 + curve * 0.35)) };
    let size = given.n("size") * field.k;
    // What a pixel covers smooths a fine pattern away, instead of showing another, coarser one.
    let seen = |of: f32| if of < 1.02 { 0.0 } else { (std::f32::consts::PI / of).sin() / (std::f32::consts::PI / of) };
    let (dark, points) = (given.n("lines") * seen(size), given.n("points") * seen(size));
    // Bright enough again for what the pattern takes away, and as bright where it is too fine to be seen.
    let left = |of: &str, seen: f32| (1.0 - given.n(of) / 2.0) / (1.0 - seen / 2.0);
    let bright = (1.0 + 0.62 * given.n("lines")) * left("lines", dark) * (1.0 + 0.35 * given.n("points")) * left("points", points);
    let roll = given.n("roll");
    let band = (field.t * 0.16).rem_euclid(1.0) as f32 * 1.6 - 0.3;
    let mut places = [line(image.width()), line(image.width())];
    let mut inner = line(image.width());
    // How much light of each colour the points of a column let through.
    let through = [0.0, 1.0, 2.0].map(|third: f32| {
        let at = |x: usize| ((x as f32 + 0.5 - own.left) / size - third / 3.0) * std::f32::consts::TAU;
        (0..inner.len()).map(|x| 1.0 - points * (0.5 - 0.5 * at(x).sin())).collect::<Vec<f32>>()
    });
    written([image.width(), image.height()], false, |y, row| {
        let down = y as f32 + 0.5;
        glass(&mut places, &mut inner, down, &tube);
        held(&mut places, y, &limits);
        taken(row, &from, Beyond::Edge, [&places[0], &places[1]]);
        let on = (down - own.top) / own.height().max(1.0);
        let line = 1.0 - dark * (0.5 + 0.5 * ((down - own.top) / size * std::f32::consts::TAU).cos());
        let gain = line * bright * (1.0 + roll * exp(-(on - band).powi(2) * 45.0));
        lit(row, [&through[0], &through[1], &through[2], &inner], gain);
    })
}

/// Where the points come from behind the glass, and how much of each lies on it.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn glass(places: &mut [Vec<f32>; 2], inner: &mut [f32], down: f32, tube: &Tube) {
    let [xs, ys] = places;
    let v = (down - tube.middle[1]) / tube.half[1];
    for (x, ((to_x, to_y), inner)) in xs.iter_mut().zip(ys).zip(inner).enumerate() {
        let u = (x as i32 as f32 + 0.5 - tube.middle[0]) / tube.half[0];
        let x = u * tube.fit[0] * (1.0 + tube.curve[0] * v * v);
        let y = v * tube.fit[1] * (1.0 + tube.curve[1] * u * u);
        // The corners are round, and it gets darker towards the rim.
        let near = [(1.0 - x.abs()) * tube.half[0], (1.0 - y.abs()) * tube.half[1]];
        let round = 0.09 * tube.half[1].min(tube.half[0]);
        let (a, b) = ((round - near[0]).max(0.0), (round - near[1]).max(0.0));
        let rim = round - (a * a + b * b).sqrt();
        let bent = (tube.curve[0] + tube.curve[1]).min(0.05) * 20.0;
        let shade = 1.0 - 0.28 * bent * (x * x * y * y + 0.35 * (x * x + y * y) * 0.5);
        *inner = 1.0 + ((rim + 0.5).max(0.0).min(1.0) * shade - 1.0) * bent;
        *to_x = tube.middle[0] + x * tube.half[0];
        *to_y = tube.middle[1] + y * tube.half[1];
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn lit(row: &mut [Points], lines: [&[f32]; 4], gain: f32) {
    Points::change_with(row, lines, |[r, g, b, a], [red, green, blue, inner]| {
        let light = gain * inner;
        // Bright parts get brighter without being cut off.
        let one = |c: f32, own: f32| {
            let c = c * light * own;
            c + 0.12 * c * (a - c).max(0.0)
        };
        [one(r, red), one(g, green), one(b, blue), a]
    });
}
