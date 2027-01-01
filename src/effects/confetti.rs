//! Paper that flies and falls.

use std::f32::consts::{PI, TAU};

use skia_safe::{surfaces, BlurStyle, Color4f, Image, MaskFilter, Paint, PathBuilder, Point};

use super::noise::chance;
use super::{choice, color, none, number, Field, Given, Section, Spec, WHOLE};

pub const EFFECTS: &[Spec] = &[Spec {
    name: "confetti",
    section: Section::Motion,
    about: "Throws pieces of paper over the element, which fly and fall, as from a party popper.",
    params: &[
        choice("from", &["sides", "bottom", "middle", "top"], "two poppers beside the picture, one below it, one in it, or it rains"),
        number("start", [0.0, -600.0, 3600.0], "s", "when it goes off, counted from the start of the scene"),
        number("count", [320.0, 1.0, 3000.0], WHOLE, "how many pieces"),
        number("size", [16.0, 2.0, 300.0], "px", "of a piece; some are smaller, and some closer and larger"),
        number("power", [1.0, 0.1, 5.0], "×", "how hard they are thrown; 1 reaches the upper edge"),
        number("spread", [38.0, 0.0, 180.0], "°", "how far they fly apart"),
        number("fall", [0.3, 0.02, 3.0], "", "how fast they sink, as a share of the element's height in a second"),
        number("time", [0.15, 0.0, 600.0], "s", "how long they keep coming"),
        color("first_color", "#ffd83d", "of the most pieces"),
        color("second_color", "#ffffff", "of some pieces"),
        color("third_color", "#19e3ff", "of some pieces"),
        color("fourth_color", "#ff2e92", "of some pieces"),
        number("seed", [0.0, 0.0, 10000.0], "", "another number throws them another way"),
    ],
    reach: none,
    moves: |_| true,
    run: confetti,
}];

/// How much faster the air slows a piece down, in a second.
const AIR: f32 = 2.1;
/// Seconds for which the shutter is open, and the pictures of a fast piece in that time.
const OPEN: f32 = 1.0 / 60.0;
const PICTURES: usize = 5;

fn confetti(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    let now = (field.t - f64::from(given.n("start"))) as f32;
    let (k, own) = (field.k, field.own);
    let (w, h) = (own.width() / k, own.height() / k);
    if now < 0.0 || w < 1.0 || h < 1.0 {
        return Some(image.clone());
    }
    let inks = ["first_color", "second_color", "third_color", "fourth_color"].map(|name| given.rgba(name));
    let (seed, size, power) = (given.n("seed").round() as u32, given.n("size"), given.n("power"));
    let (spread, fall) = (given.n("spread").to_radians(), given.n("fall") * h);
    let mut surface = surfaces::raster_n32_premul((image.width(), image.height()))?;
    let canvas = surface.canvas();
    canvas.draw_image(image, (0, 0), None);
    canvas.clip_rect(own, None, None);
    let count = given.n("count").round() as u32;
    for i in 0..count {
        let one = |of: u32| (chance(i, of, seed) >> 8) as f32 / (1 << 24) as f32;
        let t = now - one(0) * one(0).sqrt() * given.n("time");
        if t < 0.0 {
            continue;
        }
        // A few come close to the camera, and lie over all others because they are the last.
        let depth = if i * 7 >= count * 6 { 2.0 } else { 0.7 + 0.5 * one(1) };
        // Thrown this high, the air stops it after `high`.
        let high = h * power * (0.35 + 0.75 * one(2)) * if depth > 1.5 { 1.1 } else { 1.0 };
        let lean = (one(3) - one(4)) * spread;
        let (from, angle, high) = match given.word("from") {
            "bottom" => ([w * 0.5, h * 1.03], lean, high),
            "middle" => ([w * 0.5, h * 0.5], (one(3) - 0.5) * TAU, high * 0.55),
            "top" => ([w * (one(3) * 1.1 - 0.05), -h * (0.04 + 0.1 * one(4))], PI, h * 0.04),
            _ => {
                let side = if i % 2 == 0 { 1.0 } else { -1.0 };
                ([w * 0.5 - side * (w * 0.5 + 20.0), h * (0.62 + 0.16 * one(5))], side * 0.42 + lean * 0.6, high)
            }
        };
        let (phase, swing, turn, flip) = (one(6) * TAU, 10.0 + 26.0 * one(7), (one(8) - 0.5) * 16.0, 5.0 + 10.0 * one(9));
        let at = |t: f32| {
            let flown = (1.0 - (-AIR * t).exp()) * high;
            let sunk = fall * (0.7 + 0.6 * one(10)) * (t - (1.0 - (-AIR * t).exp()) / AIR);
            let away = swing * (phase + t * (2.0 + 3.0 * one(11))).sin() * t.min(1.0);
            [from[0] + angle.sin() * flown + away, from[1] - angle.cos() * flown + sunk]
        };
        let [x, y] = at(t);
        let side = size * depth * (0.65 + 0.7 * one(12));
        if x < -side * 2.0 || x > w + side * 2.0 || y < -side * 2.0 || y > h + side * 2.0 {
            continue;
        }
        let [before_x, before_y] = at((t - OPEN).max(0.0));
        let pictures = if (x - before_x).hypot(y - before_y) > side * 0.3 { PICTURES } else { 1 };
        let which = [0, 0, 1, 2, 3, 0, 1, 2][((one(13) * 8.0) as usize).min(7)];
        for n in 0..pictures {
            let t = (t - OPEN * n as f32 / PICTURES as f32).max(0.0);
            let [x, y] = at(t);
            let face = (phase + flip * t).cos();
            // Its light changes as it turns, and it glints when it faces the light.
            let light = 0.55 + 0.45 * face.abs() + if face > 0.94 { 0.35 } else { 0.0 };
            let [r, g, b, a] = inks[which];
            let mut paint = Paint::new(Color4f::new(r * light, g * light, b * light, a / (pictures as f32).powf(0.75)), None);
            paint.set_anti_alias(true);
            if depth > 1.5 {
                paint.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, side * 0.07 * k, None));
            }
            let (sin, cos) = (phase * 3.0 + turn * t).sin_cos();
            let (wide, tall) = (side * (0.35 + 0.35 * one(14)), side * 0.5 * face.abs().max(0.12));
            let corner = |a: f32, b: f32| {
                Point::new(own.left + (x + a * wide * cos - b * tall * sin) * k, own.top + (y + a * wide * sin + b * tall * cos) * k)
            };
            let mut path = PathBuilder::new();
            path.move_to(corner(-1.0, -1.0)).line_to(corner(1.0, -1.0)).line_to(corner(1.0, 1.0)).line_to(corner(-1.0, 1.0)).close();
            canvas.draw_path(&path.detach(), &paint);
        }
    }
    Some(surface.image_snapshot())
}
