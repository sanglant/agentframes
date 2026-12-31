//! The pictures spin, stretch, shake or rush by, and the change is hidden in the movement.

use std::f32::consts::PI;

use multiversion::multiversion;
use skia_safe::{Color4f, Image, Paint, RRect, Rect};

use super::space::{added, softened};
use super::{corner, end, hill, rest, size, smooth, way, Spec, DIRECTIONS};
use crate::effects::motion::{joined, swing};
use crate::effects::rows::{each_row, line, mixed, readable, shrunk, written, Beyond, Bytes, Points, Stretched, Taker, Way};
use crate::effects::{choice, color, number, paint, switch, Given, WHOLE};

/// Both pictures read from somewhere else, the new one over the old one by `changed`.
fn moved(before: &Image, after: &Image, changed: f32, mut place: impl FnMut(bool, usize, &mut [Vec<f32>; 2])) -> Option<Image> {
    let size = [before.width(), before.height()];
    let (old, new) = (readable(before)?, readable(after)?);
    let mut old = Taker::new(&old, Beyond::Mirror, size[0])?;
    let mut new = Taker::new(&new, Beyond::Mirror, size[0])?;
    let mut above = Points::row(size[0]);
    written(size, false, |y, row| {
        if changed < 1.0 {
            place(false, y, &mut old.places);
            old.read(row);
        }
        if changed >= 1.0 {
            place(true, y, &mut new.places);
            new.read(row);
        } else if changed > 0.0 {
            place(true, y, &mut new.places);
            new.read(&mut above);
            mixed(row, &above, changed);
        }
    })
}

pub const SPIN: Spec = Spec {
    name: "spin",
    about: "Both pictures spin around the middle so fast that one blurs into the other.",
    length: 0.7,
    params: &[
        number("turn", [180.0, 10.0, 1440.0], "°", "how far they spin"),
        switch("clockwise", true, "the way they spin"),
        number("zoom", [1.35, 1.0, 5.0], "×", "how much larger they get on the way, which keeps their corners out of sight"),
        number("blur", [0.6, 0.0, 1.0], "", "how much the speed blurs"),
    ],
    run: |before, after, share, field, given| {
        rest(before, after, share).or_else(|| {
            let turn = given.n("turn").to_radians() * if given.on("clockwise") { 1.0 } else { -1.0 };
            let middle = field.at(0.5, 0.5);
            let scale = given.n("zoom").powf(hill(share));
            let ways = [turn * share, turn * (share - 1.0)].map(|angle| Way::new(middle, angle, [scale; 2], [0.0; 2]));
            let sharp = moved(before, after, smooth(0.35, 0.65, share), |is_new, y, [xs, ys]| {
                ways[usize::from(is_new)].places(y, [xs, ys]);
            })?;
            // The angle that a picture passes while one frame is seen.
            let reach = given.n("blur") * hill(share).powi(2) * (turn.abs() * 0.22).min(0.9);
            if reach * corner(before, middle) < field.k {
                return Some(sharp);
            }
            let size = [before.width(), before.height()];
            let mut soft = readable(&shrunk(&sharp, (4.0 * field.k).max(1.0))?)?;
            let small = [soft.width(), soft.height()];
            let there = [0, 1].map(|i| middle[i] * small[i] as f32 / size[i] as f32);
            for part in [125.0, 25.0, 5.0] {
                let ways = [-2.0, -1.0, 0.0, 1.0, 2.0].map(|i: f32| Way::new(there, i * reach / part, [1.0; 2], [0.0; 2]));
                let mut from = Taker::new(&soft, Beyond::Edge, small[0])?;
                let mut one = Points::row(small[0]);
                let next = written(small, false, |y, row| {
                    row.fill(Points::default());
                    for way in &ways {
                        from.row(y, way, &mut one);
                        added(row, &one, 0.2);
                    }
                })?;
                soft = next;
            }
            let mut soft = Stretched::new(&soft, size)?;
            let mut above = Points::row(size[0]);
            let columns = line(size[0]).iter().enumerate().map(|(x, _)| (x as f32 + 0.5 - middle[0]).powi(2)).collect::<Vec<_>>();
            each_row(&sharp, false, |y, row| {
                soft.row(y, &mut above);
                softened(row, &above, &columns, (y as f32 + 0.5 - middle[1]).powi(2), reach / field.k);
            })
        })
    },
};

pub const STRETCH: Spec = Spec {
    name: "stretch",
    about: "The old picture is pulled out like rubber, and the new one snaps back into shape.",
    length: 0.8,
    params: &[
        choice("direction", DIRECTIONS, "where it is pulled to"),
        number("amount", [5.0, 1.0, 30.0], "×", "how far the edge is stretched"),
        number("bounce", [0.5, 0.0, 1.0], "", "how much the new picture swings before it rests"),
        number("squeeze", [0.2, 0.0, 1.0], "", "how much thinner it gets on the way, as rubber does"),
    ],
    run: |before, after, share, _, given| {
        end(before, after, share).or_else(|| {
            let (sides, [dx, dy]) = (size(before), way(given));
            let (along, across) = if dx != 0.0 { (0, 1) } else { (1, 0) };
            let is_forward = dx + dy > 0.0;
            let x = (share * 2.0 - 1.0).clamp(0.0, 1.0);
            let swing = (1.0 - x) * (1.0 - x) * (1.0 - given.n("bounce") * (1.0 - (2.5 * PI * x).cos()));
            let more = given.n("amount") - 1.0;
            let pulls = [1.0 + more * (share * 2.0).min(1.0).powi(2), (1.0 + more * swing).max(0.4)];
            // The old picture hangs on the side from where it is pulled, the new one on the other.
            let from = |at: f32, pull: f32, is_new: bool| {
                let long = sides[along];
                let from_start = is_forward != is_new;
                let on = if from_start { at / long } else { 1.0 - at / long };
                let on = (1.0 - (1.0 - on).max(0.0).powf(pull)) / pull;
                (if from_start { on } else { 1.0 - on }) * long
            };
            let thin = 1.0 + given.n("squeeze") * hill(share);
            let level = |at: f32| (at - sides[across] / 2.0) * thin + sides[across] / 2.0;
            let columns = [false, true].map(|is_new| {
                let place =
                    |x: usize| if along == 0 { from(x as f32 + 0.5, pulls[usize::from(is_new)], is_new) } else { level(x as f32 + 0.5) };
                (0..line(before.width()).len()).map(place).collect::<Vec<f32>>()
            });
            moved(before, after, smooth(0.42, 0.58, share), |is_new, y, [xs, ys]| {
                xs.copy_from_slice(&columns[usize::from(is_new)]);
                let y = y as f32 + 0.5;
                ys.fill(if along == 0 { level(y) } else { from(y, pulls[usize::from(is_new)], is_new) });
            })
        })
    },
};

pub const SHAKE: Spec = Spec {
    name: "shake",
    about: "A hard shake that throws the colours apart hides the cut.",
    length: 0.5,
    params: &[
        number("strength", [90.0, 0.0, 1000.0], "px", "how far the picture is thrown"),
        number("speed", [14.0, 1.0, 60.0], "", "swings a second"),
        number("split", [34.0, 0.0, 400.0], "px", "how far red and blue fly apart"),
        number("turn", [3.0, 0.0, 45.0], "°", "how far the picture turns"),
        number("seed", [0.0, 0.0, 1000.0], "", "another number shakes another way"),
    ],
    run: |before, after, share, field, given| {
        end(before, after, share).or_else(|| {
            let (seed, middle) = (given.n("seed"), field.at(0.5, 0.5));
            let power = hill(share).powf(1.4);
            let (far, split) = (given.n("strength") * field.k * power, given.n("split") * field.k * power);
            let at = field.t * f64::from(given.n("speed"));
            let there = |i: u32, late: f64| 1.6 * swing(at - late, seed, 60 + i);
            let turn = swing(at * 0.7, seed, 62) * given.n("turn").to_radians() * power;
            let (sin, cos) = (there(3, 0.0) * PI).sin_cos();
            let is_apart = split >= 0.5;
            // Red runs ahead and blue comes late, each a little beside the others.
            let ways = [(-0.12, 1.0), (0.0, 0.0), (0.12, -1.0)].map(|(late, side)| {
                let by = [there(0, late) * far + cos * split * side, there(1, late) * far * 0.8 + sin * split * side];
                Way::new(middle, turn, [1.0 + 0.06 * power; 2], by)
            });
            let image = readable(if share < 0.5 { before } else { after })?;
            let mut from = Taker::new(&image, Beyond::Mirror, image.width())?;
            let mut others = [Points::row(image.width()), Points::row(image.width())];
            written([image.width(), image.height()], false, |y, row| {
                from.row(y, &ways[1], row);
                if is_apart {
                    let [red, blue] = &mut others;
                    from.row(y, &ways[0], red);
                    from.row(y, &ways[2], blue);
                    joined(row, red, blue);
                }
            })
        })
    },
};

pub const FILM_ROLL: Spec = Spec {
    name: "film-roll",
    about: "The frames of a strip of film rush by, and the new picture is the last one.",
    length: 1.1,
    params: &[
        choice("direction", &["up", "down"], "where the strip runs to"),
        number("frames", [4.0, 1.0, 30.0], WHOLE, "how many frames go by"),
        number("scale", [0.74, 0.2, 1.0], "×", "how large a frame of the strip is; at 1 the camera stays and no holes are seen"),
        number("blur", [0.5, 0.0, 1.0], "", "how much the speed blurs"),
        color("film_color", "#100d0c", "of the strip"),
        color("hole_color", "#efe6d2", "of the light in its holes"),
    ],
    run: |before, after, share, _, given| {
        end(before, after, share).or_else(|| {
            let ([_, h], frames) = (size(before), given.n("frames").round());
            let small = given.n("scale").powf(smooth(0.0, 0.22, share) * smooth(1.0, 0.78, share));
            // A whole number of points, so that a frame is the same one wherever it lies.
            let pitch = (h * small * 1.07).round().max(1.0);
            let on = ((share - 0.06) / 0.88).clamp(0.0, 1.0);
            let gone = on * on * (3.0 - 2.0 * on) * frames;
            // How far it runs in the time in which one frame of the film is seen.
            let speed = 6.0 * on * (1.0 - on) * frames * pitch;
            let long = ((given.n("blur") * speed * 0.05).min(pitch * 0.45)).round() as i32 | 1;
            let old = frame(before, small, pitch, given)?;
            let new = frame(after, small, pitch, given)?;
            let (old, new) = (Bytes::of(&old)?, Bytes::of(&new)?);
            let side = if given.is("direction", "up") { 1.0 } else { -1.0 };
            let first = (gone * pitch * side - (h - pitch) / 2.0).round() as i32;
            // Between the first and the last frame of the way both take turns.
            let strip = |y: i32, row: &mut [Points]| {
                let frame = y.div_euclid(pitch as i32);
                let number = frame * side as i32;
                let is_new = if number <= 0 { false } else { number >= frames as i32 || number % 2 == 1 };
                (if is_new { &new } else { &old }).points(y.rem_euclid(pitch as i32) as usize, row);
            };
            if long < 3 {
                return written([before.width(), before.height()], false, |y, row| strip(first + y as i32, row));
            }
            // The mean of the rows that go by, of which one enters and one leaves for each row of the picture.
            let mut sums = Points::row(before.width());
            let mut one = Points::row(before.width());
            for y in 0..long {
                strip(first - long / 2 - 1 + y, &mut one);
                added(&mut sums, &one, 1.0);
            }
            written([before.width(), before.height()], false, |y, row| {
                strip(first + y as i32 + long / 2, &mut one);
                added(&mut sums, &one, 1.0);
                strip(first + y as i32 - long / 2 - 1, &mut one);
                added(&mut sums, &one, -1.0);
                shared(row, &sums, 1.0 / long as f32);
            })
        })
    },
};

/// One frame of the strip with its holes, as wide as the picture.
fn frame(image: &Image, scale: f32, pitch: f32, given: &Given) -> Option<Image> {
    let ([w, h], image) = (size(image), readable(image)?);
    let mut from = Taker::new(&image, Beyond::Nothing, image.width())?;
    let way = Way::new([w / 2.0, h / 2.0], 0.0, [scale; 2], [0.0, (pitch - h) / 2.0]);
    let ground = given.rgba("film_color");
    let frame = written([image.width(), pitch as i32], false, |y, row| {
        from.row(y, &way, row);
        below(row, ground);
    })?;
    // The camera sees the strip as large as the frame, so its holes leave at the sides when it comes near.
    let step = scale / given.n("scale");
    let margin = (1.0 - given.n("scale")) / 2.0 * w * step;
    let away = (w - w * scale) / 2.0 - margin / 2.0;
    let (wide, high) = (margin * 0.36, pitch / 6.0 * 0.52);
    if wide < 1.0 || away + wide < 0.0 {
        return Some(frame);
    }
    let mut light = Paint::new(Color4f::from(given.color("hole_color")), None);
    light.set_anti_alias(true);
    let holes = paint(&frame, |canvas| {
        canvas.draw_image(&frame, (0, 0), None);
        for i in 0..6 {
            let y = pitch * (i as f32 + 0.5) / 6.0;
            for x in [away, w - away] {
                let hole = Rect::from_xywh(x - wide / 2.0, y - high / 2.0, wide, high);
                canvas.draw_rrect(RRect::new_rect_xy(hole, wide * 0.2, wide * 0.2), &light);
            }
        }
    })?;
    readable(&holes)
}

/// The colour of the strip where the frame ends.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn below(row: &mut [Points], [red, green, blue, opacity]: [f32; 4]) {
    Points::change(row, |[r, g, b, a]| {
        let left = (1.0 - a) * opacity;
        [r + red * left, g + green * left, b + blue * left, a + left]
    });
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn shared(row: &mut [Points], sums: &[Points], share: f32) {
    Points::change_pair(row, sums, [] as [&[f32]; 0], |_, sum, _| [sum[0] * share, sum[1] * share, sum[2] * share, sum[3] * share]);
}
