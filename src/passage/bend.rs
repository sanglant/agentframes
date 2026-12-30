//! The points of the pictures leave their places while they change.

use skia_safe::canvas::SrcRectConstraint;
use skia_safe::{FilterMode, Image, Matrix, MipmapMode, Paint, Rect, SamplingOptions, TileMode};

use multiversion::multiversion;

use super::{coarse, corner, end, hill, noises, painted, pinned, rest, size, smooth, Both, Dice, Spec, X, Y};
use crate::effects::rows::{self, cos, each_row, line, sin, taken, Beyond, Points, LANES};
use crate::effects::{number, paint};

pub const RIPPLE: Spec = Spec {
    name: "ripple",
    about: "Waves run out from a point and leave the new picture behind them.",
    length: 1.2,
    params: &[
        X,
        Y,
        number("amplitude", [26.0, 0.0, 300.0], "px", "how far a wave moves the picture"),
        number("wave", [150.0, 10.0, 2000.0], "px", "from one wave to the next"),
        number("count", [3.0, 1.0, 20.0], "", "how many waves"),
        number("light", [0.4, 0.0, 1.0], "", "how much the waves shine"),
    ],
    run: |before, after, share, field, given| {
        // Where a point comes from, how far the picture has changed there, and how the light falls on the wave.
        const WAVES: &str = concat!(
            pinned!(),
            "
            uniform float2 middle;
            uniform float front;
            uniform float amplitude;
            uniform float wave;
            uniform float count;
            uniform float light;
            half4 main(float2 p) {
                float2 q = p - middle;
                float r = max(length(q), 0.001);
                float behind = (front - r) / wave;
                float high = smoothstep(0, 0.5, behind) * (1 - smoothstep(0.3 * count, count, behind)) * smoothstep(0, wave * 0.6, r);
                float swing = sin(behind * 6.2831853) * high;
                float slope = cos(behind * 6.2831853) * high;
                float shine = slope * dot(q / r, float2(-0.6, -0.8)) * light;
                return half4(q / r * swing * amplitude * pinned(p, amplitude * 1.5 + 1), shine, smoothstep(0.1, 0.75, behind));
            }"
        );
        end(before, after, share).or_else(|| {
            let middle = field.at(given.n("x"), given.n("y"));
            let (wave, count) = (given.n("wave") * field.k, given.n("count").round());
            let uniforms: [(&str, &[f32]); 7] = [
                ("size", &size(before)),
                ("middle", &middle),
                ("front", &[share * (corner(before, middle) + wave * count)]),
                ("amplitude", &[given.n("amplitude") * field.k]),
                ("wave", &[wave]),
                ("count", &[count]),
                ("light", &[given.n("light")]),
            ];
            let mut waves = coarse(before, wave / 36.0, WAVES, &uniforms)?;
            let mut places = [line(before.width()), line(before.width())];
            Both::joined(before, after, |y, row, both| {
                let [right, down, shine, changed] = waves.row(y);
                shifted(&mut places, y, [right, down], -1.0);
                let places = [places[0].as_slice(), &places[1]];
                taken(row, &both.old, Beyond::Edge, places);
                taken(&mut both.second, &both.new, Beyond::Edge, places);
                shining(row, &both.second, [shine, changed]);
            })
        })
    },
};

pub const SWIRL: Spec = Spec {
    name: "swirl",
    about: "The old picture is stirred around a point, and the new one comes out of it.",
    length: 0.9,
    params: &[
        X,
        Y,
        number("angle", [320.0, -1440.0, 1440.0], "°", "how far the middle has turned when the pictures change"),
        number("radius", [1.0, 0.05, 2.0], "", "how much of the picture turns, as a share of the way to the farthest corner"),
    ],
    run: |before, after, share, field, given| {
        rest(before, after, share).or_else(|| {
            let middle = field.at(given.n("x"), given.n("y"));
            // Four times as far when the way is done, so that half of the way is the angle itself.
            let angles = [-share, 1.0 - share].map(|way| given.n("angle").to_radians() * 4.0 * way * way.abs());
            let radius = corner(before, middle) * given.n("radius");
            let mut places = [line(before.width()), line(before.width())];
            let changed = smooth(0.38, 0.62, share);
            Both::joined(before, after, |y, row, both| {
                if changed < 1.0 {
                    turned(&mut places, y, middle, radius, angles[0]);
                    taken(row, &both.old, Beyond::Mirror, [&places[0], &places[1]]);
                }
                if changed > 0.0 {
                    turned(&mut places, y, middle, radius, angles[1]);
                    taken(&mut both.second, &both.new, Beyond::Mirror, [&places[0], &places[1]]);
                    faded(row, &both.second, changed);
                }
            })
        })
    },
};

pub const WARP: Spec = Spec {
    name: "warp",
    about: "The old picture flows apart like a liquid, and the new one runs together.",
    length: 1.0,
    params: &[
        number("amount", [220.0, 0.0, 2000.0], "px", "how far the points flow"),
        number("scale", [420.0, 20.0, 4000.0], "px", "the size of a stream"),
        number("softness", [0.35, 0.0, 1.0], "", "how softly the pictures change"),
    ],
    run: |before, after, share, field, given| {
        const FLOW: &str = concat!(
            noises!(),
            pinned!(),
            "
            uniform float scale;
            uniform float reach;
            half4 main(float2 p) {
                float2 q = p / scale;
                float2 first = cells(q + 11.7).xy - 0.5;
                float3 n = clouds(q + first * 1.6);
                return half4((n.xy - 0.5) * pinned(p, reach), 0, n.z);
            }"
        );
        end(before, after, share).or_else(|| {
            let (amount, scale) = (given.n("amount") * 2.0 * field.k, given.n("scale") * field.k);
            let soft = (given.n("softness") * 2.0).max(4.0 / scale);
            let flow: [(&str, &[f32]); 3] = [("size", &size(before)), ("scale", &[scale]), ("reach", &[amount / 2.0 + 1.0])];
            let flows = [amount * share * share, -amount * (1.0 - share) * (1.0 - share)];
            let to = smooth(0.1, 0.9, share) * (1.0 + soft);
            let mut flow = coarse(before, scale / 40.0, FLOW, &flow)?;
            let mut places = [line(before.width()), line(before.width())];
            Both::joined(before, after, |y, row, both| {
                let [right, down, _, last] = flow.row(y);
                shifted(&mut places, y, [right, down], flows[0]);
                taken(row, &both.old, Beyond::Edge, [&places[0], &places[1]]);
                shifted(&mut places, y, [right, down], flows[1]);
                taken(&mut both.second, &both.new, Beyond::Edge, [&places[0], &places[1]]);
                spotted(row, &both.second, last, to, soft);
            })
        })
    },
};

pub const GLITCH: Spec = Spec {
    name: "glitch",
    about: "The signal breaks: blocks jump and colours split until the new picture stands.",
    length: 0.5,
    params: &[
        number("strength", [0.6, 0.0, 1.0], "", "how much of the picture breaks"),
        number("block", [54.0, 4.0, 600.0], "px", "the height of a block"),
        number("split", [16.0, 0.0, 300.0], "px", "how far red and blue move apart"),
        number("rate", [15.0, 1.0, 60.0], "", "how many times a second it jumps"),
        number("seed", [0.0, 0.0, 1000.0], "", "another number breaks other places"),
    ],
    run: |before, after, share, field, given| {
        end(before, after, share).or_else(|| {
            // Counted in seconds, so that it jumps as often at every number of frames a second.
            let jump = (field.t * f64::from(given.n("rate")) + 1e-3).floor() as i32;
            let mut dice = Dice::new((jump as u32).wrapping_mul(7919).wrapping_add(given.n("seed").round() as u32));
            let ([w, h], block) = (size(before), given.n("block") * field.k);
            let (power, changed) = (smooth(0.0, 0.3, share) * smooth(1.0, 0.7, share), smooth(0.1, 0.9, share));
            let strength = given.n("strength") * power;
            let broken = paint(before, |canvas| {
                let mut top = 0.0;
                while top < h {
                    let size = dice.roll();
                    let tall = (block * (0.15 + 2.6 * size * size)).max(1.0).round();
                    let image = if dice.roll() < changed { after } else { before };
                    let far = (dice.roll() - 0.5) * w * 0.4;
                    let shift = if dice.roll() < strength { far.round() } else { 0.0 };
                    // What leaves on one side comes in on the other.
                    for x in [shift, shift - w * shift.signum()] {
                        let row = Rect::from_xywh(0.0, top, w, tall);
                        canvas.draw_image_rect(image, Some((&row, SrcRectConstraint::Fast)), row.with_offset((x, 0.0)), &Paint::default());
                    }
                    top += tall;
                }
                for _ in 0..(strength * 30.0) as i32 {
                    let image = if dice.roll() < changed { after } else { before };
                    let (wide, tall) = ((block * (0.5 + 3.5 * dice.roll())).ceil(), (block * (0.2 + 0.8 * dice.roll())).ceil());
                    let mut place =
                        || Rect::from_xywh((dice.roll() * w - wide / 2.0).round(), (dice.roll() * h - tall / 2.0).round(), wide, tall);
                    let (from, to) = (place(), place());
                    canvas.draw_image_rect(image, Some((&from, SrcRectConstraint::Fast)), to, &Paint::default());
                }
            })?;
            let mut bands = Vec::new();
            let mut top = 0.0;
            while top < h {
                top += (block * (1.0 + 3.0 * dice.roll())).ceil();
                bands.push((top, (dice.roll() * 1.2 - 0.2) * given.n("split") * field.k * power));
            }
            let thick = (2.0 * field.k).round().max(1.0) as usize;
            let room = (given.n("split") * field.k).ceil() as usize + 2;
            let mut lines = [(); 3].map(|_| vec![0.0; line(before.width()).len() + 2 * room]);
            each_row(&broken, false, |y, row| {
                let far = bands[bands.partition_point(|band| band.0 <= y as f32)].1;
                split(row, &mut lines, w as usize, far, if (y / thick).is_multiple_of(2) { 0.22 * strength } else { 0.0 });
            })
        })
    },
};

pub const PIXELATE: Spec = Spec {
    name: "pixelate",
    about: "The old picture falls into larger and larger squares, and the new one comes out of them.",
    length: 0.8,
    params: &[number("size", [80.0, 2.0, 1000.0], "px", "of the squares in the middle of the way")],
    run: |before, after, share, field, given| {
        end(before, after, share).or_else(|| {
            let square = ((given.n("size").powf(hill(share)) - 1.0) * field.k + 1.0).round();
            let changed = smooth(0.4, 0.6, share);
            let [w, h] = size(before);
            // Counted from the middle, so that the squares grow to all sides alike.
            let first = [w, h].map(|side| (side / 2.0).round() - (side / 2.0 / square).ceil() * square);
            let count = [(w - first[0]) / square, (h - first[1]) / square];
            let mut place = Matrix::translate((first[0], first[1]));
            place.pre_scale((square, square), None);
            let back = place.invert()?;
            let squares = |image: &Image, alpha: f32| {
                let mean = SamplingOptions::new(FilterMode::Linear, MipmapMode::Linear);
                let all = image.with_default_mipmaps()?.to_shader((TileMode::Clamp, TileMode::Clamp), mean, &back)?;
                let small = painted(count, all)?;
                let sharp = SamplingOptions::new(FilterMode::Nearest, MipmapMode::None);
                let mut paint = Paint::default();
                paint.set_shader(small.to_shader((TileMode::Clamp, TileMode::Clamp), sharp, &place)?).set_alpha_f(alpha);
                Some(paint)
            };
            let old = if changed < 1.0 { squares(before, 1.0) } else { None };
            let new = if changed > 0.0 { squares(after, changed) } else { None };
            paint(before, |canvas| {
                for layer in [old, new].iter().flatten() {
                    canvas.draw_paint(layer);
                }
            })
        })
    },
};

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn turned(places: &mut [Vec<f32>; 2], y: usize, middle: [f32; 2], radius: f32, angle: f32) {
    let [xs, ys] = places;
    let down = y as f32 + 0.5 - middle[1];
    for (x, (place_x, place_y)) in xs.iter_mut().zip(ys).enumerate() {
        let right = x as i32 as f32 + 0.5 - middle[0];
        let near = (1.0 - (right * right + down * down).sqrt() / radius).max(0.0);
        let turn = near * near * angle;
        let (sin, cos) = (sin(turn), cos(turn));
        (*place_x, *place_y) = (right * cos - down * sin + middle[0], right * sin + down * cos + middle[1]);
    }
}

/// The places of a row, each moved by `far` times its way to the right and down.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn shifted(places: &mut [Vec<f32>; 2], y: usize, [right, down]: [&[f32]; 2], far: f32) {
    let [xs, ys] = places;
    for (x, (place, way)) in xs.iter_mut().zip(right).enumerate() {
        *place = x as i32 as f32 + 0.5 + way * far;
    }
    for (place, way) in ys.iter_mut().zip(down) {
        *place = y as f32 + 0.5 + way * far;
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn shining(row: &mut [Points], new: &[Points], lines: [&[f32]; 2]) {
    Points::change_pair(row, new, lines, |old, new, [shine, changed]| {
        let glint = shine.max(0.0);
        let (gain, more) = (1.0 + 0.45 * shine, glint * glint * glint * 1.4);
        let a = old[3] + (new[3] - old[3]) * changed;
        let one = |old: f32, new: f32| (old + (new - old) * changed) * gain + more * a;
        [one(old[0], new[0]), one(old[1], new[1]), one(old[2], new[2]), a]
    });
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn faded(row: &mut [Points], new: &[Points], changed: f32) {
    Points::change_pair(row, new, [] as [&[f32]; 0], |old, new, _| mix(old, new, changed));
}

/// The new picture where `to` has gone past the number of a point.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
pub(super) fn spotted(row: &mut [Points], new: &[Points], line: &[f32], to: f32, soft: f32) {
    Points::change_pair(row, new, [line], |old, new, [at]| mix(old, new, rows::smooth(0.0, 1.0, (to - at) / soft)));
}

#[inline(always)]
fn mix(a: [f32; 4], b: [f32; 4], share: f32) -> [f32; 4] {
    [a[0] + (b[0] - a[0]) * share, a[1] + (b[1] - a[1]) * share, a[2] + (b[2] - a[2]) * share, a[3] + (b[3] - a[3]) * share]
}

/// Red comes from the left by `far` and blue from the right, and `dark` lies over all of it.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn split(row: &mut [Points], [red, blue, opacity]: &mut [Vec<f32>; 3], width: usize, far: f32, dark: f32) {
    let edge = (red.len() - row.len() * LANES) / 2;
    for (block, points) in row.iter().enumerate() {
        let at = edge + block * LANES;
        red[at..at + LANES].copy_from_slice(&points.r);
        blue[at..at + LANES].copy_from_slice(&points.b);
        opacity[at..at + LANES].copy_from_slice(&points.a);
    }
    for line in [&mut *red, blue, opacity] {
        let (first, last) = (line[edge], line[edge + width - 1]);
        line[..edge].fill(first);
        line[edge + width..].fill(last);
    }
    let (left, right) = (-far - (-far).floor(), far - far.floor());
    let [from_left, from_right] = [-far, far].map(|far| (edge as i32 + far.floor() as i32) as usize);
    let lines = [
        &red[from_left..],
        &red[from_left + 1..],
        &blue[from_right..],
        &blue[from_right + 1..],
        &opacity[from_left..],
        &opacity[from_left + 1..],
        &opacity[from_right..],
        &opacity[from_right + 1..],
    ];
    Points::change_with(row, lines, |[_, g, _, a], [r0, r1, b0, b1, a0, a1, a2, a3]| {
        let a = a.max(a0 + (a1 - a0) * left).max(a2 + (a3 - a2) * right);
        let light = 1.0 - dark;
        [(r0 + (r1 - r0) * left) * light, g * light, (b0 + (b1 - b0) * right) * light, dark + a * light]
    });
}
