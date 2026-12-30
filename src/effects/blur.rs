//! Blurs, shadows and glows.

use multiversion::multiversion;
use skia_safe::{image_filters, Color4f, Image, Paint, TileMode};

use super::distort::towards;
use super::transform::{lay, Points};
use super::{choice, color, never, number, paint, switch, Field, Given, Param, Section, Spec};

const EDGE: Param = choice("edge", &["soft", "kept"], "the outline gets soft too, or stays as it is, as for a photo that fills the film");
const LIGHT_EDGE: Param = choice("edge", &["free", "kept"], "light leaves the outline, or stays inside of it, as for a photo");

const LEAST_SIGMA: f32 = 1.4;

fn beyond(given: &Given, share: f32) -> f32 {
    let [dx, dy] = towards(given.n("angle"));
    let length = given.n("length") * share;
    if length == 0.0 {
        0.0
    } else {
        length * dx.abs().max(dy.abs()) + 2.0
    }
}

fn halo(given: &Given, _: [f32; 2]) -> f32 {
    if given.is("edge", "kept") || given.n("amount") == 0.0 {
        0.0
    } else {
        given.n("amount").max(LEAST_SIGMA) * 3.0 + 1.0
    }
}

pub const EFFECTS: &[Spec] = &[
    Spec {
        name: "blur",
        section: Section::Blur,
        about: "Makes everything soft.",
        params: &[number("amount", [12.0, 0.0, 200.0], "px", "how soft"), EDGE],
        reach: |given, _| if given.is("edge", "kept") { 0.0 } else { given.n("amount") * 3.0 },
        moves: never,
        run: |image, field, given| {
            let sigma = given.n("amount") * field.k;
            if sigma == 0.0 {
                return Some(image.clone());
            }
            if given.is("edge", "kept") {
                return graded(image, field, given, |_, _| 1.0);
            }
            let mut soft = Paint::default();
            soft.set_image_filter(image_filters::blur((sigma, sigma), TileMode::Decal, None, None));
            paint(image, |canvas| {
                canvas.draw_image(image, (0, 0), Some(&soft));
            })
        },
    },
    Spec {
        name: "lens-blur",
        section: Section::Blur,
        about: "Blurs as a lens out of focus does: bright points become discs.",
        params: &[
            number("radius", [16.0, 0.0, 150.0], "px", "of the disc that a point becomes"),
            number("blades", [0.0, 0.0, 12.0], "", "corners of the disc, 3 or more; 0 makes it round"),
            number("angle", [0.0, -100000.0, 100000.0], "°", "turns a disc with corners"),
            number("highlights", [8.0, 0.0, 50.0], "×", "how much more bright points count than others, so that their discs shine"),
            number("threshold", [0.75, 0.0, 1.0], "", "how bright a point must be for that"),
            EDGE,
        ],
        reach: |given, _| if given.is("edge", "kept") || given.n("radius") == 0.0 { 0.0 } else { given.n("radius") + 5.0 },
        moves: never,
        run: |image, field, given| {
            let radius = given.n("radius") * field.k;
            if radius == 0.0 {
                return Some(image.clone());
            }
            let points = Points::of(image)?;
            let lens = Lens::new(radius, given);
            lens.blurred(&points, given.n("highlights"), given.n("threshold"), given.is("edge", "kept")).image()
        },
    },
    Spec {
        name: "linear-blur",
        section: Section::Blur,
        about: "Goes from sharp to soft along a direction.",
        params: &[
            number("amount", [24.0, 0.0, 200.0], "px", "how soft it gets"),
            number("angle", [180.0, -100000.0, 100000.0], "°", "where it gets soft: 180 is down, 90 to the right"),
            number("start", [0.3, -1.0, 2.0], "", "where it begins, as a share of the way through the box"),
            number("end", [1.0, -1.0, 2.0], "", "where it is as soft as it gets"),
            EDGE,
        ],
        reach: halo,
        moves: never,
        run: |image, field, given| {
            let [dx, dy] = towards(given.n("angle"));
            let [x0, y0] = field.at(0.5, 0.5);
            let long = dx.abs() * field.own.width() + dy.abs() * field.own.height();
            let (start, end) = (given.n("start"), given.n("end"));
            let way = if (end - start).abs() < 1e-3 { 1e-3 } else { end - start };
            graded(image, field, given, |x, y| ramp((((x - x0) * dx + (y - y0) * dy) / long + 0.5 - start) / way))
        },
    },
    Spec {
        name: "radial-blur",
        section: Section::Blur,
        about: "Stays sharp inside an ellipse and gets soft around it.",
        params: &[
            number("amount", [24.0, 0.0, 200.0], "px", "how soft it gets"),
            number("x", [0.5, -1.0, 2.0], "", "the middle of what stays sharp, as a share of the width"),
            number("y", [0.5, -1.0, 2.0], "", "the middle of what stays sharp, as a share of the height"),
            number("w", [0.4, 0.0, 4.0], "", "how wide the sharp part is, as a share of the width"),
            number("h", [0.4, 0.0, 4.0], "", "how high the sharp part is, as a share of the height"),
            number("feather", [0.8, 0.0, 10.0], "", "how slowly it gets soft, as a share of the size of the sharp part"),
            EDGE,
        ],
        reach: halo,
        moves: never,
        run: |image, field, given| {
            let [x0, y0] = field.at(given.n("x"), given.n("y"));
            let (w, h) = (given.n("w") * field.own.width() / 2.0, given.n("h") * field.own.height() / 2.0);
            let least = w.min(h);
            if least == 0.0 {
                return graded(image, field, given, |_, _| 1.0);
            }
            let feather = given.n("feather").max(1.0 / least);
            graded(image, field, given, |x, y| ramp((((x - x0) / w).hypot((y - y0) / h) - 1.0) / feather))
        },
    },
    Spec {
        name: "region-blur",
        section: Section::Blur,
        about: "Blurs what lies inside of a box, as frosted glass does.",
        params: &[
            number("amount", [24.0, 0.0, 200.0], "px", "how soft"),
            number("x", [0.25, -1.0, 2.0], "", "the left edge of the box, as a share of the width"),
            number("y", [0.25, -1.0, 2.0], "", "the upper edge of the box, as a share of the height"),
            number("w", [0.5, 0.0, 4.0], "", "how wide the box is, as a share of the width"),
            number("h", [0.5, 0.0, 4.0], "", "how high the box is, as a share of the height"),
            number("radius", [24.0, 0.0, 2000.0], "px", "of its corners"),
            number("feather", [0.0, 0.0, 1000.0], "px", "how softly it begins, from its edge inward"),
            EDGE,
        ],
        reach: halo,
        moves: never,
        run: |image, field, given| {
            let [left, top] = field.at(given.n("x"), given.n("y"));
            let (w, h) = (given.n("w") * field.own.width() / 2.0, given.n("h") * field.own.height() / 2.0);
            let radius = (given.n("radius") * field.k).min(w).min(h);
            let feather = (given.n("feather") * field.k).max(1.0);
            let (x0, y0) = (left + w, top + h);
            graded(image, field, given, |x, y| {
                let (x, y) = ((x - x0).abs() - w + radius, (y - y0).abs() - h + radius);
                let inside = radius - x.max(0.0).hypot(y.max(0.0)) - x.max(y).min(0.0);
                if feather == 1.0 {
                    (inside + 0.5).clamp(0.0, 1.0)
                } else {
                    ramp(inside / feather)
                }
            })
        },
    },
    Spec {
        name: "zoom-blur",
        section: Section::Blur,
        about: "Streaks away from a point, as if the camera rushed towards it.",
        params: &[
            number("amount", [0.2, 0.0, 1.0], "", "how long the streaks are, as a share of the way to the point"),
            number("x", [0.5, -1.0, 2.0], "", "the point, as a share of the width"),
            number("y", [0.5, -1.0, 2.0], "", "the point, as a share of the height"),
            EDGE,
        ],
        reach: |given, [w, h]| {
            if given.is("edge", "kept") {
                return 0.0;
            }
            let (x, y) = (given.n("x"), given.n("y"));
            let far = (x.max(1.0 - x) * w).max(y.max(1.0 - y) * h);
            far * ((given.n("amount") / 2.0).exp() - 1.0) + f32::from(given.n("amount") > 0.0) * 2.0
        },
        moves: never,
        run: |image, field, given| {
            let amount = given.n("amount");
            if amount == 0.0 {
                return Some(image.clone());
            }
            let [x0, y0] = field.at(given.n("x"), given.n("y"));
            let (w, h) = (image.width() as f32, image.height() as f32);
            let far = x0.abs().max((w - x0).abs()).hypot(y0.abs().max((h - y0).abs()));
            let steps = (amount * far / 1.3).ceil().max(1.0);
            let wide = steps.sqrt().ceil();
            let fine = (steps / wide).ceil();
            let first = swept(&Points::of(image)?, [x0, y0], amount / wide, fine as usize);
            let second = swept(&first, [x0, y0], amount * (1.0 - 1.0 / wide), wide as usize);
            if given.is("edge", "kept") {
                outlined(image, second)
            } else {
                second.image()
            }
        },
    },
    Spec {
        name: "directional-blur",
        section: Section::Blur,
        about: "Smears everything along a direction, as fast movement does.",
        params: &[
            number("length", [60.0, 0.0, 2000.0], "px", "how far a point is smeared"),
            number("angle", [90.0, -100000.0, 100000.0], "°", "the direction: 90 is level, 0 upright"),
            EDGE,
        ],
        reach: |given, _| if given.is("edge", "kept") { 0.0 } else { beyond(given, 0.5) },
        moves: never,
        run: |image, field, given| {
            let length = given.n("length") * field.k;
            if length == 0.0 {
                return Some(image.clone());
            }
            let points = Points::of(image)?;
            let slant = Slant::new(points.w, points.h, given.n("angle"));
            let mut rows = slant.pushed(&points.all);
            let is_kept = given.is("edge", "kept");
            average(rows.as_flattened_mut(), slant.wide * 4, length * slant.rows / 2.0, is_kept);
            let mut blurred = Points::empty(points.w, points.h);
            slant.back(&rows, &mut blurred.all);
            blurred.all.iter_mut().for_each(|[b, g, r, a]| (*b, *g, *r) = ((*b).min(*a), (*g).min(*a), (*r).min(*a)));
            if is_kept {
                outlined(image, blurred)
            } else {
                blurred.image()
            }
        },
    },
    Spec {
        name: "drop-shadow",
        section: Section::Blur,
        about: "Casts a soft shadow of whatever is not see-through.",
        params: &[
            number("x", [0.0, -2000.0, 2000.0], "px", "how far to the right it falls"),
            number("y", [14.0, -2000.0, 2000.0], "px", "how far down it falls"),
            number("blur", [28.0, 0.0, 400.0], "px", "how soft it is"),
            color("color", "#00000080", "of the shadow, with its strength as the opacity"),
        ],
        reach: |given, _| given.n("x").abs().max(given.n("y").abs()) + given.n("blur") * 1.5,
        moves: never,
        run: |image, field, given| {
            let sigma = given.n("blur") * field.k / 2.0;
            let away = (given.n("x") * field.k, given.n("y") * field.k);
            let mut cast = Paint::default();
            cast.set_image_filter(image_filters::drop_shadow(away, (sigma, sigma), Color4f::from(given.color("color")), None, None, None));
            paint(image, |canvas| {
                canvas.draw_image(image, (0, 0), Some(&cast));
            })
        },
    },
    Spec {
        name: "long-shadow",
        section: Section::Blur,
        about: "Casts a long shadow with hard edges, as in flat design.",
        params: &[
            number("length", [140.0, 0.0, 4000.0], "px", "how long it is"),
            number("angle", [135.0, -100000.0, 100000.0], "°", "where it falls: 135 is down to the right"),
            color("color", "#00000055", "of the shadow, with its strength as the opacity"),
            number("fade", [0.0, 0.0, 1.0], "", "how much weaker it gets towards its end"),
        ],
        reach: |given, _| beyond(given, 1.0),
        moves: never,
        run: |image, field, given| {
            let length = given.n("length") * field.k;
            if length == 0.0 {
                return Some(image.clone());
            }
            let mut points = Points::of(image)?;
            let opacity: Vec<[u8; 1]> = points.all.iter().map(|point| [point[3]]).collect();
            let slant = Slant::new(points.w, points.h, given.n("angle"));
            let mut rows = slant.pushed(&opacity);
            slant.stretch(rows.as_flattened_mut(), length * slant.rows, given.n("fade"));
            let mut dark = vec![[0]; opacity.len()];
            slant.back(&rows, &mut dark);
            let cast = given.rgba("color");
            for (point, [dark]) in points.all.iter_mut().zip(dark).filter(|(point, [dark])| *dark > 0 && point[3] < 255) {
                let front = point.map(f32::from);
                *point = tinted(cast, f32::from(dark) / 255.0);
                lay(point, front);
            }
            points.image()
        },
    },
    Spec {
        name: "glow",
        section: Section::Blur,
        about: "Lets bright parts shine over their surroundings.",
        params: &[
            number("strength", [1.0, 0.0, 10.0], "×", "how bright the glow is"),
            number("radius", [60.0, 1.0, 600.0], "px", "how far it spreads"),
            number("threshold", [0.7, 0.0, 1.0], "", "how bright a point must be to glow; 0 lets everything glow"),
            number("tint", [0.0, 0.0, 1.0], "", "how much of `color` the glow takes instead of the colours of the picture"),
            color("color", "#ffffff", "of the glow, as far as `tint` says"),
            LIGHT_EDGE,
        ],
        reach: |given, _| {
            if given.n("strength") == 0.0 || given.is("edge", "kept") {
                0.0
            } else {
                given.n("radius") * (1.6 + 0.1 * given.n("strength").sqrt())
            }
        },
        moves: never,
        run: |image, field, given| {
            if given.n("strength") == 0.0 {
                return Some(image.clone());
            }
            let mut points = Points::of(image)?;
            let threshold = given.n("threshold");
            // Light adds up in squares: with them a small lamp glows as it should.
            let light = |i: usize| bright(points.all[i], threshold).map(|v| v * v);
            let sigma = (given.n("radius") * field.k * GLOW_SPREAD).max(LEAST_SIGMA);
            let levels = softened(points.w, points.h, light, &[(sigma / 4.0).max(LEAST_SIGMA), (sigma / 2.0).max(LEAST_SIGMA), sigma]);
            let mut glow = Soft::nothing(&levels[0]);
            for (soft, share) in levels.iter().zip([0.2, 0.3, 0.5]) {
                glow.lay(soft, share);
            }
            let strength = given.n("strength") * 1.2;
            glow.all.iter_mut().for_each(|light| *light = faded(light.map(|v| v.sqrt() * strength)));
            let mut row = Vec::new();
            let w = points.w;
            for (y, line) in points.all.chunks_exact_mut(w).enumerate() {
                glow.row(y as f32, glow.scale, &mut row);
                for (x, point) in line.iter_mut().enumerate() {
                    screen(point, of_row(&row, x as f32, glow.scale), given);
                }
            }
            points.image()
        },
    },
    Spec {
        name: "outline",
        section: Section::Blur,
        about: "Draws a line around whatever is not see-through.",
        params: &[number("width", [6.0, 0.0, 100.0], "px", "of the line"), color("color", "#ffffff", "of the line")],
        reach: |given, _| given.n("width") + f32::from(given.n("width") > 0.0),
        moves: never,
        run: |image, field, given| {
            let width = given.n("width") * field.k;
            if width == 0.0 {
                return Some(image.clone());
            }
            let mut points = Points::of(image)?;
            let grown = grown(&points, width);
            let line = given.rgba("color");
            for (point, grown) in points.all.iter_mut().zip(grown) {
                let room = grown.saturating_sub(point[3]);
                if room > 0 {
                    let beside = tinted(line, f32::from(room) / 255.0);
                    (0..4).for_each(|c| point[c] = point[c].saturating_add(beside[c]));
                }
            }
            points.image()
        },
    },
    Spec {
        name: "light-trail",
        section: Section::Blur,
        about: "Draws streaks of light out of bright parts.",
        params: &[
            number("strength", [1.0, 0.0, 10.0], "×", "how bright the streaks are"),
            number("length", [260.0, 1.0, 4000.0], "px", "how long they are"),
            number("angle", [90.0, -100000.0, 100000.0], "°", "where they go: 90 is to the right, 0 up"),
            switch("both", false, "they go the opposite way too"),
            number("threshold", [0.6, 0.0, 1.0], "", "how bright a point must be; 0 lets everything shine"),
            number("tint", [0.0, 0.0, 1.0], "", "how much of `color` they take instead of the colours of the picture"),
            color("color", "#ffffff", "of the streaks, as far as `tint` says"),
            LIGHT_EDGE,
        ],
        reach: |given, _| if given.n("strength") == 0.0 || given.is("edge", "kept") { 0.0 } else { beyond(given, 1.0) },
        moves: never,
        run: |image, field, given| {
            if given.n("strength") == 0.0 {
                return Some(image.clone());
            }
            let mut points = Points::of(image)?;
            let slant = Slant::new(points.w, points.h, given.n("angle"));
            let threshold = given.n("threshold");
            let lamps: Vec<[u8; 4]> = points.all.iter().map(|point| bright(*point, threshold).map(|v| (v + 0.5) as u8)).collect();
            let rows = slant.pushed(&lamps);
            let rows = rows.as_flattened();
            let share = given.n("strength").powi(2) / (22.0 * field.k * slant.rows);
            let long = given.n("length") * field.k * slant.rows;
            let wide = slant.wide * 4;
            let mut streaks = vec![[0; 4]; slant.wide * slant.h];
            let shown = streaks.as_flattened_mut();
            if given.on("both") {
                let mut light = vec![0.0; rows.len()];
                trail(rows, wide, long, share, !slant.is_down, |y, line| light[y * wide..][..wide].copy_from_slice(line));
                trail(rows, wide, long, share, slant.is_down, |y, line| {
                    let light = &mut light[y * wide..][..wide];
                    add(light, line, 1.0);
                    settled(light, &mut shown[y * wide..][..wide]);
                });
            } else {
                trail(rows, wide, long, share, slant.is_down, |y, line| settled(line, &mut shown[y * wide..][..wide]));
            }
            let mut light = Points::empty(points.w, points.h);
            slant.back(&streaks, &mut light.all);
            for (point, light) in points.all.iter_mut().zip(&light.all).filter(|(_, light)| light[3] > 0) {
                screen(point, light.map(f32::from), given);
            }
            points.image()
        },
    },
];

const GLOW_SPREAD: f32 = 0.36;

fn ramp(share: f32) -> f32 {
    let share = share.clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

fn tinted([r, g, b, a]: [f32; 4], share: f32) -> [u8; 4] {
    let a = a * share * 255.0;
    [b * a, g * a, r * a, a].map(|v| (v + 0.5) as u8)
}

fn outlined(image: &Image, mut blurred: Points) -> Option<Image> {
    for (point, before) in blurred.all.iter_mut().zip(&Points::of(image)?.all) {
        *point = kept(point.map(f32::from), before[3]);
    }
    blurred.image()
}

fn kept(color: [f32; 4], opacity: u8) -> [u8; 4] {
    let own = f32::from(opacity);
    let k = if color[3] > 0.0 { own / color[3] } else { 0.0 };
    let [b, g, r] = [color[0], color[1], color[2]].map(|v| ((v * k).min(own) + 0.5) as u8);
    [b, g, r, opacity]
}

fn bright(point: [u8; 4], threshold: f32) -> [f32; 4] {
    let color = point.map(f32::from);
    let [b, g, r, a] = color;
    match (0.0722 * b + 0.7152 * g + 0.2126 * r - (threshold - 0.2) * a) / (0.2 * a) {
        share if share >= 1.0 => color,
        share if share > 0.0 => color.map(|v| v * ramp(share)),
        _ => [0.0; 4],
    }
}

fn faded(light: [f32; 4]) -> [f32; 4] {
    let strength = light[3] / 255.0;
    let k = (1.0 + strength / 2.0) / (1.0 + strength + strength * strength / 2.0);
    light.map(|v| v * k)
}

fn screen(point: &mut [u8; 4], light: [f32; 4], given: &Given) {
    if light[3] < 0.25 {
        return;
    }
    let mut light = light.map(|v| v.min(light[3]));
    let tint = given.n("tint");
    if tint > 0.0 {
        let ([r, g, b, a], strength) = (given.rgba("color"), light[3]);
        for (v, own) in light.iter_mut().zip([b * a, g * a, r * a, a]) {
            *v += (own * strength - *v) * tint;
        }
    }
    let new = std::array::from_fn(|c| {
        let old = f32::from(point[c]);
        old + light[c] * (1.0 - old / 255.0)
    });
    *point = if given.is("edge", "kept") { kept(new, point[3]) } else { new.map(|v| (v + 0.5) as u8) };
}

fn swept(points: &Points, middle: [f32; 2], amount: f32, count: usize) -> Points {
    let (w, h) = (points.w, points.h);
    let places = |n: usize, middle: f32, i: usize| -> Vec<(usize, f32)> {
        let scale = (((i as f32 + 0.5) / count as f32 - 0.5) * amount).exp();
        let place = |v: usize| {
            let at = (middle + (v as f32 + 0.5 - middle) * scale + 0.5).clamp(0.0, n as f32 + 0.999);
            (at as usize, at.fract())
        };
        (0..n).map(place).collect()
    };
    let columns: Vec<_> = (0..count).map(|i| places(w, middle[0], i)).collect();
    let rows: Vec<_> = (0..count).map(|i| places(h, middle[1], i)).collect();
    let mut new = Points::empty(w, h);
    let mut line = vec![[0.0; 4]; w + 3];
    let mut sums = vec![[0.0; 4]; w];
    for (y, to) in new.all.chunks_exact_mut(w).enumerate() {
        sums.fill([0.0; 4]);
        for (columns, rows) in columns.iter().zip(&rows) {
            let (top, share) = rows[y];
            line.fill([0.0; 4]);
            for (from, share) in [(top, 1.0 - share), (top + 1, share)] {
                if let Some(from) = from.checked_sub(1).filter(|from| *from < h) {
                    add_bytes(line[1..=w].as_flattened_mut(), points.all[from * w..][..w].as_flattened(), share);
                }
            }
            sweep(&mut sums, &line, columns);
        }
        let part = 1.0 / count as f32;
        to.iter_mut().zip(&sums).for_each(|(to, sum)| *to = sum.map(|v| (v * part + 0.5) as u8));
    }
    new
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn add_bytes(to: &mut [f32], from: &[u8], share: f32) {
    for (to, from) in to.iter_mut().zip(from) {
        *to += f32::from(*from) * share;
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn sweep(sums: &mut [[f32; 4]], line: &[[f32; 4]], places: &[(usize, f32)]) {
    for (sum, (at, share)) in sums.iter_mut().zip(places) {
        let pair = &line[*at..][..2];
        for c in 0..4 {
            sum[c] += pair[0][c] + (pair[1][c] - pair[0][c]) * share;
        }
    }
}

struct Soft {
    w: usize,
    h: usize,
    scale: f32,
    all: Vec<[f32; 4]>,
}

fn softened(w: usize, h: usize, at: impl Fn(usize) -> [f32; 4], sigmas: &[f32]) -> Vec<Soft> {
    let mut levels: Vec<Soft> = Vec::with_capacity(sigmas.len());
    let mut variance = 0.25;
    let mut soft = halved(w, h, at);
    for sigma in sigmas {
        while soft.scale * 2.0 * LEAST_SIGMA <= *sigma {
            variance += soft.scale * soft.scale / 4.0;
            let scale = soft.scale * 2.0;
            soft = Soft { scale, ..halved(soft.w, soft.h, |i| soft.all[i]) };
        }
        let point = soft.scale * soft.scale;
        let missing = (sigma * sigma - point / 6.0 - variance).max(0.0);
        soft.spread(missing / point);
        variance += missing;
        levels.push(Soft { all: soft.all.clone(), ..soft });
    }
    levels
}

fn halved(w: usize, h: usize, at: impl Fn(usize) -> [f32; 4]) -> Soft {
    let (wide, high) = (w.div_ceil(2), h.div_ceil(2));
    let mut all = vec![[0.0; 4]; wide * high];
    for (y, row) in all.chunks_exact_mut(wide).enumerate() {
        for from in [2 * y, 2 * y + 1].into_iter().filter(|y| *y < h) {
            for x in 0..w {
                let (to, part) = (&mut row[x / 2], at(from * w + x));
                (0..4).for_each(|c| to[c] += part[c] * 0.25);
            }
        }
    }
    Soft { w: wide, h: high, scale: 2.0, all }
}

impl Soft {
    fn spread(&mut self, variance: f32) {
        if variance < 1e-3 {
            return;
        }
        let radius = (variance.sqrt() * 3.0).ceil() as usize;
        let mut shares: Vec<f32> = (0..=2 * radius).map(|i| (-(i as f32 - radius as f32).powi(2) / (2.0 * variance)).exp()).collect();
        let sum: f32 = shares.iter().sum();
        shares.iter_mut().for_each(|share| *share /= sum);
        let mut line = vec![0.0; (self.w + 2 * radius) * 4];
        for row in self.all.chunks_exact_mut(self.w) {
            line[radius * 4..][..self.w * 4].copy_from_slice(row.as_flattened());
            row.fill([0.0; 4]);
            for (i, share) in shares.iter().enumerate() {
                add(row.as_flattened_mut(), &line[i * 4..], *share);
            }
        }
        let before = std::mem::take(&mut self.all);
        self.all = vec![[0.0; 4]; self.w * self.h];
        for (y, row) in self.all.chunks_exact_mut(self.w).enumerate() {
            for (i, share) in shares.iter().enumerate() {
                if let Some(from) = (y + i).checked_sub(radius).filter(|from| *from < self.h) {
                    add(row.as_flattened_mut(), before[from * self.w..][..self.w].as_flattened(), *share);
                }
            }
        }
    }

    fn nothing(like: &Soft) -> Soft {
        Soft { all: vec![[0.0; 4]; like.w * like.h], ..*like }
    }

    fn lay(&mut self, other: &Soft, share: f32) {
        let scale = other.scale / self.scale;
        let mut row = Vec::new();
        for (y, line) in self.all.chunks_exact_mut(self.w).enumerate() {
            other.row(y as f32, scale, &mut row);
            for (x, to) in line.iter_mut().enumerate() {
                let color = of_row(&row, x as f32, scale);
                (0..4).for_each(|c| to[c] += color[c] * share);
            }
        }
    }

    fn row(&self, y: f32, scale: f32, row: &mut Vec<[f32; 4]>) {
        let at = (y + 0.5) / scale + 0.5;
        let share = at.fract();
        row.clear();
        row.resize(self.w + 2, [0.0; 4]);
        for (from, share) in [(at as usize, 1.0 - share), (at as usize + 1, share)] {
            if let Some(from) = from.checked_sub(1).filter(|from| *from < self.h) {
                add(row[1..=self.w].as_flattened_mut(), self.all[from * self.w..][..self.w].as_flattened(), share);
            }
        }
    }
}

fn of_row(row: &[[f32; 4]], x: f32, scale: f32) -> [f32; 4] {
    let at = (x + 0.5) / scale + 0.5;
    let (whole, share) = (at as usize, at - (at as usize) as f32);
    let [a, b] = [row[whole], row[whole + 1]];
    std::array::from_fn(|c| a[c] + (b[c] - a[c]) * share)
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn add(to: &mut [f32], from: &[f32], share: f32) {
    for (to, from) in to.iter_mut().zip(from) {
        *to += from * share;
    }
}

fn graded(image: &Image, field: &Field, given: &Given, strength: impl Fn(f32, f32) -> f32) -> Option<Image> {
    let sigma = given.n("amount") * field.k;
    if sigma == 0.0 {
        return Some(image.clone());
    }
    let is_kept = given.is("edge", "kept");
    let mut points = Points::of(image)?;
    let mut sigmas: Vec<f32> =
        std::iter::successors(Some(LEAST_SIGMA), |sigma| Some(sigma * 2.0)).take_while(|level| *level < sigma).collect();
    sigmas.push(sigma.max(LEAST_SIGMA));
    let levels = softened(points.w, points.h, |i| points.all[i].map(f32::from), &sigmas);
    let mut rows = vec![Vec::new(); levels.len()];
    let w = points.w;
    for (y, line) in points.all.chunks_exact_mut(w).enumerate() {
        for (level, row) in levels.iter().zip(&mut rows) {
            level.row(y as f32, level.scale, row);
        }
        for (x, point) in line.iter_mut().enumerate() {
            let sigma = strength(x as f32 + 0.5, y as f32 + 0.5) * sigma;
            if sigma <= 0.0 {
                continue;
            }
            let read = |i: usize| of_row(&rows[i], x as f32, levels[i].scale);
            let next = sigmas.iter().position(|level| sigma <= *level).unwrap_or(sigmas.len() - 1);
            let (below, least) = if next == 0 { (point.map(f32::from), 0.0) } else { (read(next - 1), sigmas[next - 1].powi(2)) };
            let above = read(next);
            let share = ((sigma * sigma - least) / (sigmas[next].powi(2) - least)).min(1.0);
            let mixed: [f32; 4] = std::array::from_fn(|c| below[c] + (above[c] - below[c]) * share);
            *point = if is_kept { kept(mixed, point[3]) } else { mixed.map(|v| (v + 0.5) as u8) };
        }
    }
    points.image()
}

struct Lens {
    scale: usize,
    spans: Vec<(i32, f32, f32)>,
    area: f32,
    reach: usize,
}

impl Lens {
    fn new(radius: f32, given: &Given) -> Lens {
        const LARGEST_RADIUS: f32 = 9.0;
        let scale = (radius / LARGEST_RADIUS).ceil().max(1.0) as usize;
        let radius = radius / scale as f32;
        let blades = given.n("blades").round() as usize;
        let angle = given.n("angle").to_radians();
        let lines = (10.0 / radius).ceil().clamp(1.0, 8.0) as i32;
        let reach = radius.ceil() as i32;
        let mut spans = Vec::new();
        for i in -(reach + 1) * lines..(reach + 1) * lines {
            let y = (i as f32 + 0.5) / lines as f32 - 0.5;
            let (left, right) = if blades < 3 {
                let half = (radius * radius - y * y).max(0.0).sqrt();
                (-half, half)
            } else {
                cut(y, radius, blades, angle)
            };
            if right - left > 0.01 {
                spans.push((i.div_euclid(lines), left, right));
            }
        }
        let area = spans.iter().map(|(_, left, right)| right - left).sum::<f32>();
        Lens { scale, spans, area: area.max(1e-3), reach: reach as usize + 2 }
    }

    fn blurred(&self, points: &Points, highlights: f32, threshold: f32, is_kept: bool) -> Points {
        let scale = self.scale;
        let (w, h) = (points.w.div_ceil(scale), points.h.div_ceil(scale));
        // Bright points count more than others, so a small lamp becomes a bright disc while an even area keeps its colour.
        let mut small = vec![[0.0f32; 5]; w * h];
        for (y, row) in points.all.chunks_exact(points.w).enumerate() {
            let line = &mut small[y / scale * w..][..w];
            for (x, point) in row.iter().enumerate().filter(|(_, point)| point[3] > 0) {
                let [b, g, r, a] = point.map(|v| f32::from(v) / 255.0);
                let [b, g, r] = [b / a, g / a, r / a];
                let more = highlights * ramp((0.0722 * b + 0.7152 * g + 0.2126 * r - threshold) / (1.001 - threshold));
                let k = (1.0 + more) * a;
                for (to, v) in line[x / scale].iter_mut().zip([b * b * k, g * g * k, r * r * k, k, a]) {
                    *to += v;
                }
            }
        }
        let reach = self.reach;
        let long = w + 2 * reach + 2;
        let mut sums = vec![[0.0f32; 5]; long * h];
        for (sums, row) in sums.chunks_exact_mut(long).zip(small.chunks_exact(w)) {
            let mut sum = [0.0f32; 5];
            for (i, to) in sums.iter_mut().enumerate() {
                *to = sum;
                if let Some(point) = i.checked_sub(reach).and_then(|x| row.get(x)) {
                    (0..5).for_each(|c| sum[c] += point[c]);
                }
            }
        }
        let opaque = 255.0 / (self.area * (scale * scale) as f32);
        let mut line = vec![[0.0f32; 5]; w];
        let mut blurred = Vec::with_capacity(w * h);
        for y in 0..h {
            line.fill([0.0; 5]);
            for (dy, left, right) in &self.spans {
                let Some(from) = y.checked_add_signed(*dy as isize).filter(|from| *from < h) else { continue };
                let sums = sums[from * long..][..long].as_flattened();
                let at = |x: f32| {
                    let x = x + reach as f32 + 0.5;
                    (&sums[x as usize * 5..], x.fract())
                };
                between(line.as_flattened_mut(), at(*left), at(*right), 5);
            }
            blurred.extend(line.iter().map(|[b, g, r, counts, a]| {
                let a = (a * opaque).clamp(0.0, 255.0);
                let k = 1.0 / counts.max(1e-6);
                let [b, g, r] = [b, g, r].map(|v| (v * k).clamp(0.0, 1.0).sqrt() * a);
                [b, g, r, a]
            }));
        }
        let soft = Soft { w, h, scale: scale as f32, all: blurred };
        let mut new = Points::empty(points.w, points.h);
        let mut row = Vec::new();
        for (y, line) in new.all.chunks_exact_mut(points.w).enumerate() {
            soft.row(y as f32, soft.scale, &mut row);
            for (x, point) in line.iter_mut().enumerate() {
                let color = of_row(&row, x as f32, soft.scale);
                *point = if is_kept { kept(color, points.all[y * points.w + x][3]) } else { color.map(|v| (v + 0.5) as u8) };
            }
        }
        new
    }
}

fn cut(y: f32, radius: f32, blades: usize, angle: f32) -> (f32, f32) {
    let corner = |i: usize| {
        let (sin, cos) = (angle + i as f32 * std::f32::consts::TAU / blades as f32).sin_cos();
        [-radius * sin, radius * cos]
    };
    let (mut left, mut right) = (f32::MAX, f32::MIN);
    for i in 0..blades {
        let ([ax, ay], [bx, by]) = (corner(i), corner(i + 1));
        if (ay <= y) != (by <= y) {
            let x = ax + (bx - ax) * (y - ay) / (by - ay);
            (left, right) = (left.min(x), right.max(x));
        }
    }
    (left, right)
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn between(to: &mut [f32], (left, from): (&[f32], f32), (right, until): (&[f32], f32), wide: usize) {
    let n = to.len();
    let (a, b, c, d) = (&left[..n], &left[wide..][..n], &right[..n], &right[wide..][..n]);
    for i in 0..n {
        let before = a[i] + (b[i] - a[i]) * from;
        let after = c[i] + (d[i] - c[i]) * until;
        to[i] += after - before;
    }
}

/// Rows pushed sideways until a direction stands upright, so that whatever runs along it is exact and fast at any length.
struct Slant {
    w: usize,
    h: usize,
    is_turned: bool,
    is_down: bool,
    slope: f32,
    rows: f32,
    wide: usize,
}

impl Slant {
    fn new(w: usize, h: usize, angle: f32) -> Slant {
        let [dx, dy] = towards(angle);
        let is_turned = dx.abs() > dy.abs();
        let (w, h, aside, along) = if is_turned { (h, w, dy, dx) } else { (w, h, dx, dy) };
        let slope = aside / along;
        let wide = w + (slope.abs() * (h - 1) as f32).ceil() as usize + 1;
        Slant { w, h, is_turned, is_down: along > 0.0, slope, rows: along.abs(), wide }
    }

    fn start(&self, y: usize) -> f32 {
        (self.slope * (self.h - 1) as f32).max(0.0) - self.slope * y as f32
    }

    fn pushed<const N: usize>(&self, points: &[[u8; N]]) -> Vec<[u8; N]> {
        let turned = self.is_turned.then(|| turned(points, self.h, self.w));
        let points = turned.as_deref().unwrap_or(points);
        let mut rows = vec![[0; N]; self.wide * self.h];
        let mut line = vec![[0; N]; self.wide + 4];
        for (y, to) in rows.chunks_exact_mut(self.wide).enumerate() {
            let start = self.start(y);
            let whole = start.floor();
            line.fill([0; N]);
            line[whole as usize + 2..][..self.w].copy_from_slice(&points[y * self.w..][..self.w]);
            shifted(to.as_flattened_mut(), line.as_flattened(), N, start - whole);
        }
        rows
    }

    fn back<const N: usize>(&self, rows: &[[u8; N]], points: &mut [[u8; N]]) {
        let mut upright = vec![[0; N]; self.w * self.h];
        let mut line = vec![[0; N]; self.wide + 6];
        for (y, to) in upright.chunks_exact_mut(self.w).enumerate() {
            let start = self.start(y);
            let whole = start.ceil();
            line[2..][..self.wide].copy_from_slice(&rows[y * self.wide..][..self.wide]);
            shifted(to.as_flattened_mut(), line[whole as usize..].as_flattened(), N, whole - start);
        }
        if self.is_turned {
            points.copy_from_slice(&turned(&upright, self.w, self.h))
        } else {
            points.copy_from_slice(&upright)
        }
    }

    fn stretch(&self, rows: &mut [u8], long: f32, fade: f32) {
        let (wide, h) = (self.wide, self.h);
        let first: Vec<u16> = rows.iter().map(|v| u16::from(*v) << 8).collect();
        let mut far = first.clone();
        let loss = |rows: usize| (65280.0 * fade * rows as f32 / long).min(65280.0) as u16;
        let row = |y: usize| if self.is_down { y } else { h - 1 - y };
        let step = |far: &mut [u16], by: usize| {
            for y in (by..h).rev() {
                let (to, from) = (row(y) * wide, row(y - by) * wide);
                let (to, from) = if to > from {
                    let (before, after) = far.split_at_mut(to);
                    (&mut after[..wide], &before[from..][..wide])
                } else {
                    let (before, after) = far.split_at_mut(from);
                    (&mut before[to..][..wide], &after[..wide])
                };
                highest(to, from, loss(by));
            }
        };
        let (count, rest) = (long as usize, long.fract());
        let mut done = 1;
        while done < count {
            let by = done.min(count - done);
            step(&mut far, by);
            done += by;
        }
        for y in 0..h {
            let to = &mut far[row(y) * wide..][..wide];
            if let Some(from) = y.checked_sub(done) {
                let last = &first[row(from) * wide..][..wide];
                let rest = rest * (1.0 - fade);
                to.iter_mut().zip(last).for_each(|(to, v)| *to = (*to).max((f32::from(*v) * rest) as u16));
            }
            rows[row(y) * wide..][..wide].iter_mut().zip(to).for_each(|(to, v)| *to = (*v >> 8) as u8);
        }
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn highest(to: &mut [u16], from: &[u16], loss: u16) {
    for (to, from) in to.iter_mut().zip(from) {
        *to = (*to).max(from.saturating_sub(loss));
    }
}

fn turned<const N: usize>(points: &[[u8; N]], w: usize, h: usize) -> Vec<[u8; N]> {
    const SIDE: usize = 16;
    let mut new = vec![[0; N]; points.len()];
    for top in (0..h).step_by(SIDE) {
        for left in (0..w).step_by(SIDE) {
            for y in top..(top + SIDE).min(h) {
                let from = &points[y * w..][..w];
                for x in left..(left + SIDE).min(w) {
                    new[x * h + y] = from[x];
                }
            }
        }
    }
    new
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn shifted(to: &mut [u8], line: &[u8], n: usize, by: f32) {
    let len = to.len();
    if by == 0.0 {
        return to.copy_from_slice(&line[2 * n..][..len]);
    }
    let [a, b, c, d] = super::transform::cubic(1.0 - by);
    let (p, q, r, s) = (&line[..len], &line[n..][..len], &line[2 * n..][..len], &line[3 * n..][..len]);
    for i in 0..len {
        let v = f32::from(p[i]) * a + f32::from(q[i]) * b + f32::from(r[i]) * c + f32::from(s[i]) * d;
        to[i] = (v + 0.5) as u8;
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn average(rows: &mut [u8], wide: usize, half: f32, is_opaque: bool) {
    let h = rows.len() / wide;
    let half = half.max(0.5) - 0.5;
    let (whole, rest) = (half as usize, half.fract());
    let part = 1.0 / (2.0 * half + 1.0);
    let before = rows.to_vec();
    let none = vec![0; wide];
    let row = |y: Option<usize>| y.filter(|y| *y < h).map_or(&none[..], |y| &before[y * wide..][..wide]);
    let (mut sums, mut means) = (vec![0u32; wide], vec![0f32; wide]);
    for y in 0..whole.min(h) {
        sums.iter_mut().zip(row(Some(y))).for_each(|(sum, v)| *sum += u32::from(*v));
    }
    for (y, to) in rows.chunks_exact_mut(wide).enumerate() {
        let (enters, leaves) = (row(Some(y + whole)), row(y.checked_sub(whole + 1)));
        let after = row(Some(y + whole + 1));
        for i in 0..wide {
            sums[i] = sums[i] + u32::from(enters[i]) - u32::from(leaves[i]);
            let ends = f32::from(u16::from(leaves[i]) + u16::from(after[i]));
            means[i] = (sums[i] as f32 + ends * rest) * part;
        }
        if is_opaque {
            for point in means.chunks_exact_mut(4).filter(|point| point[3] > 0.0) {
                let k = 255.0 / point[3];
                point.iter_mut().for_each(|v| *v *= k);
            }
        }
        for (to, mean) in to.iter_mut().zip(&means) {
            *to = (mean + 0.5) as u8;
        }
    }
}

fn trail(rows: &[u8], wide: usize, long: f32, share: f32, is_down: bool, mut each: impl FnMut(usize, &[f32])) {
    const FALLOFF: f32 = 7.0;
    let h = rows.len() / wide;
    let count = long.ceil().max(1.0) as usize;
    let (keeps, last) = ((-FALLOFF / long).exp(), (-FALLOFF * count as f32 / long).exp());
    let none = vec![0; wide];
    let row = |y: usize| if is_down { y } else { h - 1 - y };
    let (mut falling, mut even, mut line) = (vec![0.0; wide], vec![0.0; wide], vec![0.0; wide]);
    for y in 0..h {
        let enters = &rows[row(y) * wide..][..wide];
        let leaves = y.checked_sub(count).map_or(&none[..], |y| &rows[row(y) * wide..][..wide]);
        fall([enters, leaves], [&mut falling, &mut even, &mut line], [keeps, last, share / (1.0 - last)]);
        each(row(y), &line);
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn fall([enters, leaves]: [&[u8]; 2], [falling, even, line]: [&mut [f32]; 3], [keeps, last, part]: [f32; 3]) {
    let n = line.len();
    let (enters, leaves, falling, even) = (&enters[..n], &leaves[..n], &mut falling[..n], &mut even[..n]);
    for i in 0..n {
        let (new, old) = (f32::from(enters[i]), f32::from(leaves[i]));
        let (new, old) = (new * new, old * old);
        falling[i] = falling[i] * keeps + new - old * last;
        even[i] += new - old;
        line[i] = (falling[i] - even[i] * last).max(0.0) * part;
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn settled(light: &[f32], to: &mut [u8]) {
    for (to, light) in to.chunks_exact_mut(4).zip(light.chunks_exact(4)) {
        let color = faded([light[0].sqrt(), light[1].sqrt(), light[2].sqrt(), light[3].sqrt()]);
        for c in 0..4 {
            to[c] = (color[c] + 0.5) as u8;
        }
    }
}

fn grown(points: &Points, width: f32) -> Vec<u8> {
    let (w, h) = (points.w, points.h);
    let discs = [1.0, 0.75, 0.5, 0.25].map(|share| (width + 1.0 - share, share));
    let reach = width as usize + 1;
    let pad = reach + 1;
    let wide = w + 2 * pad;
    let mut tables = vec![vec![0u8; wide * h]];
    for (y, row) in tables[0].chunks_exact_mut(wide).enumerate() {
        row[pad..][..w].iter_mut().zip(&points.all[y * w..]).for_each(|(to, point)| *to = point[3]);
    }
    while 1 << tables.len() <= 2 * reach + 1 {
        let (by, mut next) = (1 << (tables.len() - 1), tables[tables.len() - 1].clone());
        for (to, from) in next.chunks_exact_mut(wide).zip(tables[tables.len() - 1].chunks_exact(wide)) {
            higher(&mut to[..wide - by], &from[by..], &from[by..]);
        }
        tables.push(next);
    }
    let mut new = vec![0; w * h];
    let mut found = vec![vec![0; w]; discs.len()];
    for (y, to) in new.chunks_exact_mut(w).enumerate() {
        for ((radius, share), found) in discs.iter().zip(&mut found) {
            found.fill(0);
            for from in y.saturating_sub(reach)..=(y + reach).min(h - 1) {
                let left = radius * radius - (from as f32 - y as f32).powi(2);
                if left < 0.0 {
                    continue;
                }
                let half = left.sqrt() as usize;
                let table = (2 * half + 1).ilog2() as usize;
                let row = &tables[table][from * wide..][..wide];
                higher(found, &row[pad - half..][..w], &row[pad + half + 1 - (1 << table)..][..w]);
            }
            let share = (share * 256.0) as u16;
            to.iter_mut().zip(&*found).for_each(|(to, v)| *to = (*to).max(((u16::from(*v) * share) >> 8) as u8));
        }
    }
    new
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn higher(to: &mut [u8], a: &[u8], b: &[u8]) {
    for ((to, a), b) in to.iter_mut().zip(a).zip(b) {
        *to = (*to).max(*a).max(*b);
    }
}

#[cfg(test)]
mod tests {
    use super::super::transform::tests::{bytes, given, layer, reaches, stays};
    use super::*;
    use skia_safe::Color;

    #[test]
    fn nothing_leaves_the_reach() {
        for what in [
            "blur",
            "lens-blur",
            "lens-blur radius=2",
            "lens-blur radius=60 blades=3 angle=20",
            "linear-blur start=-1 end=0",
            "linear-blur amount=0.5 start=-1 end=0",
            "radial-blur amount=50",
            "region-blur x=-1 y=-1 w=3 h=3",
            "zoom-blur",
            "zoom-blur amount=1 x=0 y=0.2",
            "directional-blur",
            "directional-blur angle=33",
            "drop-shadow",
            "drop-shadow x=-60 y=5 blur=2",
            "long-shadow",
            "long-shadow angle=250 length=33.5 fade=0.5",
            "glow",
            "glow strength=10",
            "glow radius=4",
            "outline",
            "outline width=0.4",
            "outline width=50.5",
            "light-trail length=90",
            "light-trail length=90 angle=33 strength=10 both=true",
        ] {
            reaches(what);
        }
        for name in
            ["blur", "lens-blur", "linear-blur", "radial-blur", "region-blur", "zoom-blur", "directional-blur", "glow", "light-trail"]
        {
            reaches(&format!("{name} edge=kept"));
        }
    }

    #[test]
    fn at_rest_nothing_changes() {
        for what in [
            "blur amount=0",
            "lens-blur radius=0",
            "linear-blur amount=0",
            "radial-blur amount=0",
            "region-blur amount=0",
            "region-blur w=0 h=0",
            "zoom-blur amount=0",
            "directional-blur length=0",
            "long-shadow length=0",
            "glow strength=0",
            "outline width=0",
            "light-trail strength=0",
        ] {
            stays(what);
        }
    }

    #[test]
    fn a_blur_that_keeps_the_outline_keeps_an_even_colour() {
        let (image, field) = layer(1.0, 0.0, Color::from_rgb(230, 180, 40));
        for name in ["blur", "lens-blur", "linear-blur", "radial-blur", "region-blur", "zoom-blur", "directional-blur"] {
            let (spec, given) = given(&format!("{name} edge=kept"));
            let done = (spec.run)(&image, &field, &given).unwrap();
            let off = bytes(&done).iter().zip(bytes(&image)).map(|(a, b)| a.abs_diff(b)).max().unwrap();
            assert!(off <= 4, "{name} is off by {off}");
        }
    }

    #[test]
    fn levels_are_as_soft_as_they_say() {
        let (w, h) = (512, 512);
        for sigma in [1.5, 2.6, 7.0, 23.0] {
            let sigmas = [LEAST_SIGMA, sigma];
            for (soft, sigma) in softened(w, h, |i| if i == 256 * w + 256 { [1e6; 4] } else { [0.0; 4] }, &sigmas).iter().zip(sigmas) {
                let (mut sum, mut spread) = (0.0, 0.0);
                let mut row = Vec::new();
                for y in 0..h {
                    soft.row(y as f32, soft.scale, &mut row);
                    for x in 0..w {
                        let v = of_row(&row, x as f32, soft.scale)[0];
                        (sum, spread) = (sum + v, spread + v * (x as f32 - 256.0).powi(2));
                    }
                }
                let found = (spread / sum).sqrt();
                assert!((found / sigma - 1.0).abs() < 0.1, "{found} instead of {sigma}");
            }
        }
    }

    #[test]
    fn a_point_out_of_focus_becomes_the_shape_of_the_lens() {
        let mut points = Points::empty(80, 80);
        points.all.fill([0, 0, 0, 255]);
        points.all[40 * 80 + 40] = [255; 4];
        let (_, given) = given("lens-blur blades=3 highlights=0 radius=20");
        let done = Lens::new(20.0, &given).blurred(&points, 50.0, 0.5, false);
        let lit = |rows: std::ops::Range<usize>| done.all[rows.start * 80..rows.end * 80].iter().filter(|point| point[0] > 20).count();
        assert!(lit(22..30) > 20 && lit(41..49) > lit(22..30) * 2, "{} {}", lit(22..30), lit(41..49));
    }
}
