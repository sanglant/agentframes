//! A signal that breaks: what a bad cable does to a picture.

use multiversion::multiversion;
use skia_safe::canvas::SrcRectConstraint;
use skia_safe::{Color4f, Image, Paint, Rect};

use super::color::luma;
use super::motion::{held, inside, joined};
use super::noise::chance;
use super::rows::{line, readable, shrunk, taken, written, Beyond, Bytes, Points};
use super::{choice, color, number, paint, Field, Given, Section, Spec};

pub const EFFECTS: &[Spec] = &[Spec {
    name: "glitch",
    section: Section::Motion,
    about: "The signal breaks: slices jump aside, colours split and squares hang, again and again.",
    params: &[
        number("strength", [0.8, 0.0, 1.0], "", "how much of it breaks; take it from 0 up and back to 0 for a short moment"),
        number("shift", [70.0, 0.0, 1000.0], "px", "how far a slice jumps aside at most"),
        number("slice", [44.0, 2.0, 600.0], "px", "how high a slice is"),
        number("split", [18.0, 0.0, 300.0], "px", "how far red and blue move apart"),
        number("blocks", [0.5, 0.0, 1.0], "", "how many squares hang"),
        number("tint", [0.35, 0.0, 1.0], "", "how many slices take on one of the two colours"),
        color("first_color", "#19f0ff", "of slices and squares"),
        color("second_color", "#ff1f9e", "of slices and squares"),
        number("lines", [0.2, 0.0, 1.0], "", "how dark the lines of the screen are"),
        number("rate", [15.0, 0.5, 60.0], "", "how many times a second it jumps"),
        number("seed", [0.0, 0.0, 10000.0], "", "another number breaks other places"),
        choice("edge", &["free", "kept"], "it leaves its outline, or stays inside of it, as for a video that fills the film"),
    ],
    reach: |given, _| {
        if given.is("edge", "kept") || given.n("strength") == 0.0 {
            0.0
        } else {
            given.n("shift") + given.n("split") + 1.0
        }
    },
    moves: |given| given.n("strength") > 0.0,
    run: glitch,
}];

/// How far above and below the element there are slices, in pixels of the film.
const ROOM: f32 = 1200.0;

/// Numbers from 0 to 1 that are the same for the same jump, in whatever size the film is drawn.
struct Dice {
    step: u32,
    seed: u32,
    thrown: u32,
}

impl Dice {
    fn roll(&mut self) -> f32 {
        self.thrown += 1;
        (chance(self.step, self.thrown, self.seed) >> 8) as f32 / (1 << 24) as f32
    }

    /// From -1 to 1, and seldom far from 0.
    fn swing(&mut self) -> f32 {
        self.roll() - self.roll()
    }
}

struct Slice {
    /// Where it ends, in pixels of the film below the upper edge of the element.
    bottom: f32,
    shift: f32,
    /// 0 for its own colours, 1 and 2 for the two others.
    tint: usize,
}

fn glitch(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    let strength = given.n("strength");
    if strength <= 0.0 {
        return Some(image.clone());
    }
    let step = (field.t * f64::from(given.n("rate")) + 1e-3).floor() as i64 as u32;
    let mut dice = Dice { step, seed: given.n("seed").round() as u32, thrown: 0 };
    let (k, own) = (field.k, field.own);
    let split = given.n("split") * strength * (0.5 + 0.5 * dice.roll()) * if dice.roll() < 0.5 { -1.0 } else { 1.0 };
    let (mut slices, mut bottom) = (Vec::new(), -ROOM);
    while bottom < own.height() / k + ROOM {
        bottom += given.n("slice") * (0.25 + 1.5 * dice.roll());
        let (jumps, far) = (dice.roll() < 0.25 + 0.45 * strength, dice.swing() * given.n("shift") * strength);
        let (is_tinted, which) = (dice.roll() < given.n("tint") * strength, 1 + usize::from(dice.roll() < 0.5));
        slices.push(Slice { bottom, shift: if jumps { far } else { 0.0 }, tint: if is_tinted { which } else { 0 } });
    }
    let image = readable(image)?;
    let (from, limits, is_kept) = (Bytes::of(&image)?, inside(field, &image), given.is("edge", "kept"));
    let beyond = if is_kept { Beyond::Edge } else { Beyond::Nothing };
    let colors = [given.rgba("first_color"), given.rgba("second_color")];
    let mut places = [line(image.width()), line(image.width())];
    let mut others = [Points::row(image.width()), Points::row(image.width())];
    let broken = written([image.width(), image.height()], false, |y, row| {
        let down = (y as f32 + 0.5 - own.top) / k;
        let slice = &slices[slices.partition_point(|slice| slice.bottom <= down).min(slices.len() - 1)];
        let [red, blue] = &mut others;
        for (to, apart) in [(&mut red[..], -split), (&mut *row, 0.0), (&mut blue[..], split)] {
            beside(&mut places, y, (slice.shift + apart) * k);
            if is_kept {
                held(&mut places, y, &limits);
            }
            taken(to, &from, beyond, [&places[0], &places[1]]);
        }
        joined(row, red, blue);
        if slice.tint > 0 {
            tinted(row, colors[slice.tint - 1], colors[2 - slice.tint]);
        }
        let dark = given.n("lines") * strength * covered((y as f32 - own.top) / k, (y as f32 + 1.0 - own.top) / k);
        if dark > 0.0 {
            darkened(row, 1.0 - dark);
        }
    })?;
    squares(&image, &broken, field, given, &mut dice)
}

/// Squares lie only where the picture is, so that a cut-out hand does not have them all over the film.
fn squares(image: &Image, broken: &Image, field: &Field, given: &Given, dice: &mut Dice) -> Option<Image> {
    let (k, own) = (field.k, field.own);
    let (wide, high) = (own.width() / k, own.height() / k);
    let count = (wide * high / 25_000.0).max(6.0) * given.n("blocks") * given.n("strength");
    if count < 1.0 {
        return Some(broken.clone());
    }
    let small = readable(&shrunk(image, (8.0 * k).max(1.0))?)?;
    let there = Bytes::of(&small)?;
    let steps = [small.width() as f32 / image.width() as f32, small.height() as f32 / image.height() as f32];
    let inks = [given.rgba("first_color"), given.rgba("second_color"), [1.0; 4]];
    paint(broken, |canvas| {
        canvas.draw_image(broken, (0, 0), None);
        if given.is("edge", "kept") {
            canvas.clip_rect(own, None, None);
        }
        for _ in 0..count.min(600.0) as usize {
            let [x, y, w, h] =
                [dice.roll() * wide, dice.roll() * high, 28.0 + 170.0 * dice.roll().powi(2), 5.0 + 34.0 * dice.roll().powi(2)];
            let (is_ink, which, shade, away) = (dice.roll() < 0.5, dice.roll(), 0.75 + 0.25 * dice.roll(), dice.swing());
            let [left, top] = [own.left + x * k, own.top + y * k];
            let at = [(left * steps[0]) as i32, (top * steps[1]) as i32];
            let is_there = at[0] >= 0 && at[0] < there.width && at[1] >= 0 && at[1] < there.height;
            if !is_there || there.row(at[1] as usize)[at[0] as usize * 4 + 3] < 128 {
                continue;
            }
            let to = Rect::from_xywh(left - w * k / 2.0, top - h * k / 2.0, w * k, h * k);
            if is_ink {
                let [r, g, b, a] = inks[((which * 3.0) as usize).min(2)];
                canvas.draw_rect(to, &Paint::new(Color4f::new(r, g, b, a * shade), None));
            } else {
                // A piece of the picture from beside it.
                let piece = to.with_offset((away * 2.0 * given.n("shift") * k, 0.0));
                canvas.draw_image_rect(image, Some((&piece, SrcRectConstraint::Fast)), to, &Paint::default());
            }
        }
    })
}

/// How much of a row lies on the dark lines, which are 2 pixels of the film high and as far apart.
fn covered(from: f32, to: f32) -> f32 {
    let until = |at: f32| (at / 4.0).floor() * 2.0 + (at - (at / 4.0).floor() * 4.0).min(2.0);
    (until(to) - until(from)) / (to - from)
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn beside(places: &mut [Vec<f32>; 2], y: usize, far: f32) {
    let [xs, ys] = places;
    for (x, place) in xs.iter_mut().enumerate() {
        *place = x as i32 as f32 + 0.5 - far;
    }
    ys.fill(y as f32 + 0.5);
}

/// What is light takes the one colour, and what is dark a little of the other one.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn tinted(row: &mut [Points], light: [f32; 4], dark: [f32; 4]) {
    Points::change(row, |[r, g, b, a]| {
        let share = (luma([r, g, b]) / a.max(0.001)).min(1.0);
        let one = |own: f32, light: f32, dark: f32| own * 0.15 + 0.85 * a * (light * share + dark * 0.3 * (1.0 - share));
        [one(r, light[0], dark[0]), one(g, light[1], dark[1]), one(b, light[2], dark[2]), a]
    });
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn darkened(row: &mut [Points], by: f32) {
    Points::change(row, |[r, g, b, a]| [r * by, g * by, b * by, a]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lines_cover_half_of_everything() {
        assert_eq!([covered(0.0, 1.0), covered(1.0, 3.0), covered(2.0, 4.0), covered(-4.0, -2.0)], [1.0, 0.5, 0.0, 1.0]);
        assert!((covered(0.0, 400.0) - 0.5).abs() < 1e-4);
    }

    #[test]
    fn it_jumps_at_its_rate_and_rests_without_strength() {
        let picture = {
            let mut surface = skia_safe::surfaces::raster_n32_premul((200, 120)).unwrap();
            surface.canvas().clear(skia_safe::Color::TRANSPARENT);
            surface.canvas().draw_rect(Rect::from_xywh(60.0, 20.0, 80.0, 80.0), &Paint::new(Color4f::new(1.0, 0.8, 0.6, 1.0), None));
            surface.image_snapshot()
        };
        let drawn = |given: &Given, t: f64| {
            let field = Field { k: 1.0, own: Rect::from_xywh(60.0, 20.0, 80.0, 80.0), t, frame: 0 };
            let done = readable(&glitch(&picture, &field, given).unwrap()).unwrap();
            let bytes = Bytes::of(&done).unwrap();
            (0..120).flat_map(|y| bytes.row(y).to_vec()).collect::<Vec<u8>>()
        };
        let given = Given::usual(EFFECTS[0].params).with("rate", 10.0).with("slice", 12.0);
        assert_eq!(drawn(&given, 0.0), drawn(&given, 0.09));
        assert_ne!(drawn(&given, 0.0), drawn(&given, 0.1));
        assert_ne!(drawn(&given, 0.0), drawn(&given.clone().with("seed", 1.0), 0.0));
        let still = drawn(&given.clone().with("strength", 0.0), 0.0);
        assert_ne!(drawn(&given, 0.0), still);
        // Inside of the outline nothing becomes see-through, and nothing is outside of it.
        let kept = drawn(&given.with_word("edge", "kept"), 0.3);
        assert!(kept.as_chunks::<4>().0.iter().zip(still.as_chunks::<4>().0).all(|(a, b)| a[3] == b[3]));
    }
}
