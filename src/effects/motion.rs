//! Effects that shake, flash or beat by themselves.

use std::f32::consts::TAU;

use multiversion::multiversion;
use skia_safe::{surfaces, Image};

use super::noise::chance;
use super::rows::{self, each_row, line, readable, taken, written, Beyond, Bytes, Points, Taker, Way};
use super::{choice, color, none, number, switch, Field, Given, Param, Section, Spec, WHOLE};

const EDGE: Param =
    choice("edge", &["free", "kept"], "it leaves its outline, or stays inside of it, as for a photo or a video that fills the film");
const SEED: Param = number("seed", [0.0, 0.0, 10000.0], "", "another number gives another movement");

pub const EFFECTS: &[Spec] = &[
    Spec {
        name: "duplicate-trail",
        section: Section::Motion,
        about: "Leaves copies behind that fade away, as an echo of the picture.",
        params: &[
            number("count", [5.0, 1.0, 20.0], WHOLE, "how many copies"),
            number("distance", [22.0, 0.0, 400.0], "px", "from one copy to the next"),
            number("angle", [225.0, -100000.0, 100000.0], "°", "where they lie: 0 is up, 90 to the right"),
            number("fade", [0.65, 0.0, 1.0], "", "how much of a copy is left in the next one"),
            number("tint", [0.0, 0.0, 1.0], "", "how much they take on the colour"),
            color("color", "#ff2e88", "of the copies, as far as `tint` says"),
        ],
        reach: |given, _| given.n("count").round() * given.n("distance") + 1.0,
        moves: super::never,
        run: duplicate_trail,
    },
    Spec {
        name: "light-sweep",
        section: Section::Motion,
        about: "A shine runs over the picture again and again, as over polished metal.",
        params: &[
            number("every", [3.0, 0.0, 600.0], "s", "from one shine to the next; 0 lets it run only once"),
            number("time", [0.9, 0.05, 60.0], "s", "how long it is on its way"),
            number("start", [0.0, -600.0, 3600.0], "s", "when the first one begins, counted from the start of the scene"),
            number("angle", [110.0, -100000.0, 100000.0], "°", "where it runs to: 90 is to the right, 180 down"),
            number("width", [140.0, 1.0, 4000.0], "px", "of the shine"),
            number("strength", [0.8, 0.0, 1.0], "", "how bright it is"),
            color("color", "#ffffff", "of the shine"),
        ],
        reach: none,
        moves: |given| given.n("strength") > 0.0,
        run: light_sweep,
    },
    Spec {
        name: "pulse",
        section: Section::Motion,
        about: "Jumps larger on every beat of the music and settles again.",
        params: &[
            number("bpm", [120.0, 10.0, 600.0], "", "beats a minute; `listen` measures them as `tempo`"),
            number("offset", [0.0, -3600.0, 3600.0], "s", "when the first beat is, counted from the start of the scene"),
            number("amount", [0.1, 0.0, 3.0], "", "how much larger it is on the beat; 0.1 is a tenth"),
            number("every", [1.0, 1.0, 64.0], WHOLE, "2 jumps only on every second beat, 4 once a bar"),
            number("settle", [0.6, 0.05, 1.0], "", "how long it takes to settle, as a share of the time to the next jump"),
            switch("crop", false, "cuts off what leaves its box"),
        ],
        reach: |given, [w, h]| if given.on("crop") { 0.0 } else { given.n("amount") * w.max(h) / 2.0 + 1.0 },
        moves: |given| given.n("amount") > 0.0,
        run: pulse,
    },
    Spec {
        name: "rgb-shake",
        section: Section::Motion,
        about: "Red, green and blue jump apart in jolts and come together again.",
        params: &[
            number("amount", [18.0, 0.0, 300.0], "px", "how far the colours jump apart"),
            number("rate", [6.0, 0.5, 60.0], "", "jolts a second"),
            number("calm", [0.25, 0.0, 1.0], "", "how many of the jolts are left out, so that they come less evenly"),
            SEED,
            EDGE,
        ],
        reach: |given, _| if given.is("edge", "kept") { 0.0 } else { given.n("amount") * 1.4 + 1.0 },
        moves: |given| given.n("amount") > 0.0,
        run: rgb_shake,
    },
    Spec {
        name: "shake",
        section: Section::Motion,
        about: "Shakes as a camera does that is held by hand, or by a hard beat.",
        params: &[
            number("strength", [16.0, 0.0, 500.0], "px", "how far it moves; animate it down to 0 for one blow"),
            number("speed", [7.0, 0.0, 60.0], "", "swings a second: 1 is a calm hand, 7 a quake"),
            number("turn", [0.8, 0.0, 45.0], "°", "how far it turns"),
            SEED,
            choice(
                "edge",
                &["free", "kept"],
                "it moves as a whole, or is enlarged so that its edges stay out of sight, as for a photo or a video that fills the film",
            ),
        ],
        reach: |given, [w, h]| {
            if given.is("edge", "kept") {
                0.0
            } else {
                given.n("strength") + given.n("turn").to_radians() * w.hypot(h) / 2.0 + 1.0
            }
        },
        moves: |given| given.n("speed") > 0.0 && (given.n("strength") > 0.0 || given.n("turn") > 0.0),
        run: shake,
    },
    Spec {
        name: "strobe",
        section: Section::Motion,
        about: "Flashes at an even rate, as the light in a club.",
        params: &[
            number("rate", [3.0, 0.1, 60.0], "", "flashes a second; more than 3 over the whole film can harm people with epilepsy"),
            number("offset", [0.0, -3600.0, 3600.0], "s", "when the first one is, counted from the start of the scene"),
            number("lit", [0.3, 0.0, 1.0], "", "how long a flash lasts, as a share of the time to the next one"),
            choice(
                "mode",
                &["color", "invert", "see-through"],
                "a flash of a colour, of the opposite colours, or the picture is gone for it",
            ),
            color("color", "#ffffff", "of the flash; black makes the picture blink"),
            number("amount", [1.0, 0.0, 1.0], "", "how much of it"),
        ],
        reach: none,
        moves: |given| given.n("amount") > 0.0,
        run: strobe,
    },
];

/// Chance from -1 to 1 for a whole number.
fn any(step: i64, seed: f32, of: u32) -> f32 {
    (chance(step as u32, seed as u32, of) >> 8) as f32 / (1 << 23) as f32 - 1.0
}

/// A calm way from chance to chance, never beyond -1 and 1.
pub(crate) fn swing(at: f64, seed: f32, of: u32) -> f32 {
    let smooth = |at: f64, of: u32| {
        let (step, share) = (at.floor(), (at - at.floor()) as f32);
        let (now, next) = (any(step as i64, seed, of), any(step as i64 + 1, seed, of));
        now + (next - now) * share * share * (3.0 - 2.0 * share)
    };
    (smooth(at, of) + 0.45 * smooth(at * 2.3 + 0.37, of + 50)) / 1.45
}

/// Whole points that lie in the box of the element. What is read from beyond comes from its edge.
pub(super) fn inside(field: &Field, image: &Image) -> [[f32; 2]; 2] {
    let ends = |from: f32, to: f32, size: i32| {
        let from = (from - 0.01).ceil().clamp(0.0, size as f32 - 1.0) + 0.5;
        [from, ((to + 0.01).floor() - 0.5).clamp(from, size as f32 - 0.5)]
    };
    [ends(field.own.left, field.own.right, image.width()), ends(field.own.top, field.own.bottom, image.height())]
}

/// Brings the places of the row `y` back into the box. What sticks out of the box itself stays where it is.
pub(super) fn held(places: &mut [Vec<f32>; 2], y: usize, limits: &[[f32; 2]; 2]) {
    let own = |at: f32, [from, to]: [f32; 2]| at >= from && at <= to;
    let down = y as f32 + 0.5;
    let [first, last] = limits[0].map(|x| x as usize);
    let is_in = own(down, limits[1]);
    if is_in {
        places.iter_mut().zip(limits).for_each(|(line, limits)| clamped(line, *limits));
    }
    let long = places[0].len();
    let outside = if is_in { [0..first, last + 1..long] } else { [0..long, 0..0] };
    for x in outside.into_iter().flatten() {
        (places[0][x], places[1][x]) = (x as f32 + 0.5, down);
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn clamped(places: &mut [f32], [from, to]: [f32; 2]) {
    for place in places {
        *place = place.max(from).min(to);
    }
}

fn shake(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    let (strength, turn) = (given.n("strength") * field.k, given.n("turn").to_radians());
    let (at, seed) = (field.t * f64::from(given.n("speed")), given.n("seed"));
    let by = [swing(at, seed, 1) * strength, swing(at, seed, 2) * strength];
    let angle = swing(at * 0.8, seed, 3) * turn;
    let mut scale = 1.0;
    if given.is("edge", "kept") {
        // Large enough for the farthest it can go, so that the size stays the same.
        let (w, h) = (field.own.width() / 2.0, field.own.height() / 2.0);
        let (sin, cos) = turn.sin_cos();
        let needs = |a: f32, b: f32| ((a + strength) * cos + (b + strength) * sin) / a.max(1.0);
        scale = needs(w, h).max(needs(h, w));
    }
    let way = Way::new(field.at(0.5, 0.5), angle, [scale; 2], by);
    taken_from(image, &way, |_, _| ())
}

/// The picture as it is after moving.
fn taken_from(image: &Image, way: &Way, mut work: impl FnMut(usize, &mut [Points])) -> Option<Image> {
    let image = readable(image)?;
    let mut from = Taker::new(&image, Beyond::Nothing, image.width())?;
    written([image.width(), image.height()], false, |y, row| {
        from.row(y, way, row);
        work(y, row);
    })
}

fn pulse(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    // It rises just before the beat, so that it is largest on the beat itself.
    const RISE: f64 = 0.05;
    let long = 60.0 / f64::from(given.n("bpm")) * f64::from(given.n("every").round().max(1.0));
    let since = (field.t - f64::from(given.n("offset")) + 1e-6).rem_euclid(long);
    let falling = (1.0 - since / (long * f64::from(given.n("settle")))).max(0.0) as f32;
    let rising = (1.0 - (long - since) / RISE.min(long / 4.0)).max(0.0) as f32;
    let high = (falling * falling * falling).max(rising * rising * (3.0 - 2.0 * rising)) * given.n("amount");
    if high <= 0.0 {
        return Some(image.clone());
    }
    let way = Way::new(field.at(0.5, 0.5), 0.0, [1.0 + high; 2], [0.0; 2]);
    let own = field.own.round();
    let crop = given.on("crop");
    taken_from(image, &way, |y, row| {
        if crop {
            cropped(row, y as i32 >= own.top && (y as i32) < own.bottom, [own.left as f32, own.right as f32]);
        }
    })
}

fn cropped(row: &mut [Points], is_in: bool, [left, right]: [f32; 2]) {
    for (block, points) in row.iter_mut().enumerate() {
        let first = (block * rows::LANES) as f32;
        if !is_in || first < left || first + rows::LANES as f32 > right {
            let at = |i: usize| first + i as f32 + 0.5;
            for i in (0..rows::LANES).filter(|i| !is_in || at(*i) < left || at(*i) > right) {
                (points.r[i], points.g[i], points.b[i], points.a[i]) = (0.0, 0.0, 0.0, 0.0);
            }
        }
    }
}

fn rgb_shake(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    let at = field.t * f64::from(given.n("rate")) + 1e-4;
    let (step, seed) = (at.floor() as i64, given.n("seed"));
    let is_calm = (any(step, seed, 11) + 1.0) / 2.0 < given.n("calm") && step != 0;
    let left = 1.0 - (at - at.floor()) as f32;
    let far = given.n("amount") * field.k * (0.7 + 0.3 * any(step, seed, 12)) * left * left;
    if is_calm || far < 0.05 {
        return Some(image.clone());
    }
    // Mostly to the side, and every jolt has a way of its own.
    let (sin, cos) = (any(step, seed, 13) * 0.6 + if any(step, seed, 14) < 0.0 { TAU / 2.0 } else { 0.0 }).sin_cos();
    let ways = [[cos * far, sin * far], [-sin * far * 0.25, cos * far * 0.25], [-cos * far, -sin * far]];
    let image = readable(image)?;
    let (from, limits) = (Bytes::of(&image)?, inside(field, &image));
    let is_kept = given.is("edge", "kept");
    let beyond = if is_kept { Beyond::Edge } else { Beyond::Nothing };
    let mut places = [line(image.width()), line(image.width())];
    let mut others = [Points::row(image.width()), Points::row(image.width())];
    written([image.width(), image.height()], false, |y, row| {
        let [red, blue] = &mut others;
        for (to, [dx, dy]) in [&mut *red, &mut *row, &mut *blue].into_iter().zip(ways) {
            Way::new([0.0; 2], 0.0, [1.0; 2], [dx, dy]).places(y, places.each_mut().map(|line| line.as_mut_slice()));
            if is_kept {
                held(&mut places, y, &limits);
            }
            taken(to, &from, beyond, [&places[0], &places[1]]);
        }
        joined(row, red, blue);
    })
}

/// Red and blue of two other rows. The opacity is that of whichever covers the point.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
pub(crate) fn joined(row: &mut [Points], red: &[Points], blue: &[Points]) {
    for ((own, red), blue) in row.iter_mut().zip(red).zip(blue) {
        let mut opacity = own.a;
        for i in 0..rows::LANES {
            opacity[i] = opacity[i].max(red.a[i]).max(blue.a[i]);
        }
        (own.r, own.b, own.a) = (red.r, blue.b, opacity);
    }
}

fn strobe(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    let at = (field.t - f64::from(given.n("offset"))) * f64::from(given.n("rate")) + 1e-4;
    let amount = given.n("amount");
    if (at - at.floor()) as f32 >= given.n("lit") || amount == 0.0 {
        return Some(image.clone());
    }
    let [r, g, b, a] = given.rgba("color");
    match () {
        _ if given.is("mode", "invert") => each_row(image, false, |_, row| flashed(row, [1.0; 3], [-1.0, 0.0], amount)),
        _ if given.is("mode", "see-through") => each_row(image, false, |_, row| flashed(row, [0.0; 3], [0.0, 1.0], amount)),
        _ => each_row(image, false, |_, row| flashed(row, [r, g, b], [0.0, 0.0], amount * a)),
    }
}

/// `color` with `own` times the picture, and `lost` of the opacity taken away.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn flashed(row: &mut [Points], [red, green, blue]: [f32; 3], [own, lost]: [f32; 2], amount: f32) {
    Points::change(row, |[r, g, b, a]| {
        let one = |c: f32, color: f32| c + (color * a + own * c - c) * amount;
        [one(r, red), one(g, green), one(b, blue), a * (1.0 - lost * amount)]
    });
}

fn light_sweep(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    let (every, time) = (f64::from(given.n("every")), f64::from(given.n("time")));
    let mut since = field.t - f64::from(given.n("start"));
    if every > 0.0 && since > 0.0 {
        since = since.rem_euclid(every);
    }
    let share = (since / time) as f32;
    if !(0.0..=1.0).contains(&share) {
        return Some(image.clone());
    }
    let (sin, cos) = given.n("angle").to_radians().sin_cos();
    let along = [sin, -cos];
    let (w, h) = (field.own.width() / 2.0, field.own.height() / 2.0);
    let wide = given.n("width") * field.k;
    let far = along[0].abs() * w + along[1].abs() * h + wide;
    let middle = field.at(0.5, 0.5);
    let to = middle[0] * along[0] + middle[1] * along[1] + far * (2.0 * share - 1.0);
    let ([r, g, b, a], strength) = (given.rgba("color"), given.n("strength"));
    each_row(image, true, |y, row| {
        shone(row, [along[0] / wide, (along[1] * (y as f32 + 0.5) - to) / wide], [r, g, b, a * strength]);
    })
}

/// A bright line in a soft band, laid over what is there.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn shone(row: &mut [Points], [step, first]: [f32; 2], [red, green, blue, strength]: [f32; 4]) {
    for (block, points) in row.iter_mut().enumerate() {
        let from = (block * rows::LANES) as f32 * step + first;
        let to = from + rows::LANES as f32 * step;
        if from.min(to) > 1.0 || from.max(to) < -1.0 {
            continue;
        }
        let mut lights = [0.0; rows::LANES];
        for i in 0..rows::LANES {
            let off = from + (i as i32 as f32 + 0.5) * step;
            // Nothing is left of it at its ends. A second, thin line follows the first one.
            let soft = (1.0 - off * off).max(0.0);
            let (soft, hard) = (soft * soft * soft, 1.0 / (1.0 + off * off * 60.0));
            let second = 1.0 / (1.0 + (off + 0.42) * (off + 0.42) * 900.0);
            lights[i] = (soft * (0.5 + 0.5 * hard + 0.35 * second)).min(1.0) * strength;
        }
        Points::change_with(std::slice::from_mut(points), [&lights], |[r, g, b, a], [light]| {
            let one = |c: f32, color: f32| c + (color * a - c * color) * light;
            [one(r, red), one(g, green), one(b, blue), a]
        });
    }
}

fn duplicate_trail(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    let (sin, cos) = given.n("angle").to_radians().sin_cos();
    let far = given.n("distance") * field.k;
    let ([r, g, b, _], tint) = (given.rgba("color"), given.n("tint"));
    let copy = if tint > 0.0 { each_row(image, false, |_, row| flashed(row, [r, g, b], [0.0, 0.0], tint))? } else { image.clone() };
    let mut surface = surfaces::raster_n32_premul((image.width(), image.height()))?;
    let canvas = surface.canvas();
    let mut paint = skia_safe::Paint::default();
    for i in (1..=given.n("count").round() as i32).rev() {
        let opacity = given.n("fade").powi(i);
        if opacity > 0.002 {
            let at = ((sin * far * i as f32).round(), (-cos * far * i as f32).round());
            canvas.draw_image(&copy, at, Some(paint.set_alpha_f(opacity)));
        }
    }
    canvas.draw_image(image, (0, 0), None);
    Some(surface.image_snapshot())
}

#[cfg(test)]
mod tests {
    use skia_safe::{Color, Color4f, Paint, Rect};

    use super::super::named;
    use super::*;

    const SIZE: (i32, i32) = (160, 90);
    const OWN: Rect = Rect { left: 40.0, top: 20.0, right: 120.0, bottom: 70.0 };

    fn picture() -> Image {
        let mut surface = surfaces::raster_n32_premul(SIZE).unwrap();
        surface.canvas().clear(Color::TRANSPARENT).draw_rect(OWN, &Paint::new(Color4f::new(1.0, 0.5, 0.0, 1.0), None));
        surface.image_snapshot()
    }

    /// Blue, green, red and opacity of every point.
    fn drawn(name: &str, given: &Given, t: f64) -> Vec<[u8; 4]> {
        let field = Field { k: 1.0, own: OWN, t, frame: (t * 240.0) as u32 };
        let done = readable(&(named(name).unwrap().run)(&picture(), &field, given).unwrap()).unwrap();
        let from = Bytes::of(&done).unwrap();
        (0..SIZE.1 as usize).flat_map(|y| from.row(y).as_chunks::<4>().0.to_vec()).collect()
    }

    fn usual(name: &str) -> Given {
        Given::usual(named(name).unwrap().params)
    }

    fn covered(points: &[[u8; 4]]) -> usize {
        points.iter().filter(|point| point[3] > 127).count()
    }

    #[test]
    fn a_pulse_is_largest_on_the_beat() {
        let given = usual("pulse").with("bpm", 120.0).with("offset", 0.2).with("amount", 0.2);
        let size = |t: f64| covered(&drawn("pulse", &given, t));
        assert_eq!((size(0.2), size(0.7), size(1.2)), (96 * 60, 96 * 60, 96 * 60));
        assert!(size(0.3) < size(0.2) && size(0.65) == 80 * 50 && size(0.68) > size(0.65), "{} {}", size(0.3), size(0.68));
        let every = given.clone().with("every", 2.0);
        assert_eq!(covered(&drawn("pulse", &every, 0.7)), 80 * 50);
        assert_eq!(covered(&drawn("pulse", &given.with("crop", 1.0), 0.2)), 80 * 50);
    }

    #[test]
    fn a_strobe_is_lit_for_its_share_of_the_time() {
        let given = usual("strobe").with("rate", 2.0).with("lit", 0.5);
        let at = |t: f64| drawn("strobe", &given, t)[45 * 160 + 80];
        assert_eq!([at(0.0), at(0.2), at(0.3), at(0.5)], [[255; 4], [255; 4], [0, 128, 255, 255], [255; 4]]);
        assert_eq!(drawn("strobe", &given, 0.0)[0], [0; 4]);
        assert_eq!(drawn("strobe", &given.with_word("mode", "see-through"), 0.0)[45 * 160 + 80], [0; 4]);
    }

    #[test]
    fn what_is_kept_shows_no_edge() {
        for name in ["shake", "rgb-shake", "vhs", "old-film"] {
            let mut given = usual(name);
            if name != "old-film" {
                given = given.with_word("edge", "kept");
            }
            for t in [0.0, 0.17, 0.41, 0.83] {
                for (i, point) in drawn(name, &given, t).iter().enumerate() {
                    let (x, y) = ((i % 160) as f32, (i / 160) as f32);
                    let is_own = x >= OWN.left && x < OWN.right && y >= OWN.top && y < OWN.bottom;
                    assert!(!is_own || point[3] == 255, "{name} at {t}: {x} {y} is {point:?}");
                }
            }
        }
    }

    #[test]
    fn a_shake_stays_within_its_reach_and_stands_still_without_speed() {
        let given = usual("shake").with("strength", 10.0).with("turn", 0.0);
        let left = (0..40).map(|i| drawn("shake", &given, f64::from(i) * 0.031));
        for points in left {
            assert!(points
                .iter()
                .enumerate()
                .all(|(i, point)| point[3] == 0 || ((29..131).contains(&(i % 160)) && (9..81).contains(&(i / 160)))));
        }
        assert_ne!(drawn("shake", &given, 0.1), drawn("shake", &given, 0.2));
        assert_eq!(drawn("shake", &given, 0.1), drawn("shake", &given, 0.1));
        let still = given.with("speed", 0.0);
        assert_eq!(drawn("shake", &still, 0.1), drawn("shake", &still, 0.7));
    }

    #[test]
    fn a_shine_comes_again_or_only_once() {
        let given = usual("light-sweep").with("every", 2.0).with("time", 1.0).with("width", 30.0);
        let plain = drawn("shake", &usual("shake").with("strength", 0.0).with("turn", 0.0), 0.0);
        let is_lit = |given: &Given, t: f64| drawn("light-sweep", given, t) != plain;
        assert!(is_lit(&given, 0.5) && !is_lit(&given, 1.5) && is_lit(&given, 2.5));
        let once = given.with("every", 0.0);
        assert!(is_lit(&once, 0.5) && !is_lit(&once, 2.5));
        // It lies only on what is there.
        assert!(drawn("light-sweep", &once, 0.5).iter().zip(&plain).all(|(lit, plain)| lit[3] == plain[3]));
    }
}
