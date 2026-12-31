//! An edge runs over the picture, and the new one is seen behind it.
#![allow(deprecated)] // gradient_shader

use skia_safe::{
    gradient_shader, shaders, BlendMode, BlurStyle, Color, MaskFilter, Matrix, Paint, Path, PathBuilder, Point, Rect, TileMode,
};

use multiversion::multiversion;

use super::bend::spotted;
use super::{coarse, corner, end, noises, seen, size, Spec, X, Y};
use crate::effects::rows::{self, each_pair, exp, Points};
use crate::effects::{choice, color, number, paint, switch, Given};

pub const IRIS: Spec = Spec {
    name: "iris",
    about: "A circle or another shape opens on the new picture.",
    length: 0.7,
    params: &[
        choice("shape", &["circle", "rectangle", "diamond", "hexagon", "star", "heart"], "of the opening"),
        X,
        Y,
        number("angle", [0.0, -360.0, 360.0], "°", "how far the shape is turned"),
        number("feather", [2.0, 0.0, 200.0], "px", "how soft its edge is"),
        switch("closes", false, "the old picture shrinks away in the shape instead"),
    ],
    run: |before, after, share, field, given| {
        end(before, after, share).or_else(|| {
            let (inside, around, share) = if given.on("closes") { (before, after, 1.0 - share) } else { (after, before, share) };
            let ([w, h], middle, soft) = (size(before), field.at(given.n("x"), given.n("y")), given.n("feather") * field.k);
            let shape = outline(given, w / h).with_transform(&Matrix::rotate_deg(given.n("angle")));
            let reach = covering(&shape, middle, [w, h], soft * 0.6 + 1.0);
            let mut place = Matrix::translate((middle[0], middle[1]));
            place.pre_scale((share * reach, share * reach), None);
            let mut opening = Paint::default();
            opening.set_anti_alias(true).set_shader(seen(inside)?);
            if soft > 1.0 {
                opening.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, soft / 4.0, false));
            }
            paint(before, |canvas| {
                canvas.draw_image(around, (0, 0), None).draw_path(&shape.with_transform(&place), &opening);
            })
        })
    },
};

/// How many times larger the shape has to be around `middle` to cover the picture, and `out` more on every side.
pub(super) fn covering(shape: &Path, middle: [f32; 2], [w, h]: [f32; 2], out: f32) -> f32 {
    let rim = |i: i32| {
        let on = (i % 32) as f32 / 32.0;
        let (x, y) = ((w + 2.0 * out) * on - out, (h + 2.0 * out) * on - out);
        let at = [(x, -out), (w + out, y), (w - x, h + out), (-out, h - y)][i as usize / 32];
        Point::new(at.0 - middle[0], at.1 - middle[1])
    };
    let mut reach = middle[0].max(w - middle[0]).hypot(middle[1].max(h - middle[1])) / 2.0;
    while !(0..128).all(|i| shape.contains(rim(i) * (1.0 / reach))) {
        reach *= 1.02;
    }
    reach
}

/// The shape around 0, with a size of about 1.
pub(super) fn outline(given: &Given, aspect: f32) -> Path {
    let corners = |count: u32, inner: f32| {
        let point = |i: u32| {
            let (sin, cos) = (i as f32 * std::f32::consts::PI / count as f32).sin_cos();
            let far = if i.is_multiple_of(2) { 1.0 } else { inner };
            Point::new(sin * far, -cos * far)
        };
        Path::polygon(&(0..count * 2).map(point).collect::<Vec<_>>(), true, None, None)
    };
    match () {
        _ if given.is("shape", "rectangle") => Path::rect(Rect::new(-aspect, -1.0, aspect, 1.0), None),
        _ if given.is("shape", "diamond") => corners(4, std::f32::consts::FRAC_1_SQRT_2),
        _ if given.is("shape", "square") => Path::rect(Rect::new(-0.88, -0.88, 0.88, 0.88), None),
        // Its middle is that of the area, which is what an eye takes for the middle.
        _ if given.is("shape", "triangle") => corners(3, 0.5).with_transform(&Matrix::scale((1.15, 1.15))),
        _ if given.is("shape", "burst") => corners(14, 0.78),
        _ if given.is("shape", "hexagon") => corners(6, 0.75_f32.sqrt()),
        _ if given.is("shape", "star") => corners(5, 0.46),
        _ if given.is("shape", "heart") => {
            const HEART: &str = "M0 -.55 C.2 -.98 1 -.98 1 -.3 C1 .25 .4 .6 0 1 C-.4 .6 -1 .25 -1 -.3 C-1 -.98 -.2 -.98 0 -.55Z";
            Path::from_svg(HEART).expect("a path")
        }
        _ => Path::circle((0.0, 0.0), 1.0, None),
    }
}

pub const CLOCK: Spec = Spec {
    name: "clock",
    about: "A hand sweeps around and leaves the new picture behind it.",
    length: 0.8,
    params: &[
        X,
        Y,
        number("start", [0.0, -360.0, 360.0], "°", "where the hand starts; 0 is at the top"),
        number("hands", [1.0, 1.0, 24.0], "", "how many hands share the way"),
        number("feather", [0.0, 0.0, 180.0], "°", "how soft the edge of a hand is"),
        switch("clockwise", true, "the way it turns"),
    ],
    run: |before, after, share, field, given| {
        end(before, after, share).or_else(|| {
            let (middle, hands) = (field.at(given.n("x"), given.n("y")), given.n("hands").round());
            let part = 360.0 / hands;
            let soft = (given.n("feather") / part).min(1.0);
            let to = share * (1.0 + soft);
            let mut place = Matrix::translate((middle[0], middle[1]));
            place.pre_rotate(given.n("start") - 90.0, None);
            place.pre_scale((1.0, if given.on("clockwise") { 1.0 } else { -1.0 }), None);
            let mut new = seen(after)?;
            if soft > 0.0 {
                let (colors, at) = ramp(to, soft);
                let around = gradient_shader::sweep((0, 0), &colors[..], &at[..], TileMode::Repeat, (0.0, part), None, &place)?;
                new = shaders::blend(BlendMode::DstIn, new, around);
            }
            let far = corner(before, middle) + 2.0;
            let mut swept = PathBuilder::new();
            for hand in 0..hands as i32 {
                let round = Rect::new(-far, -far, far, far);
                swept.move_to((0, 0)).arc_to(round, hand as f32 * part, to.min(1.0) * part, false).close();
            }
            let mut brush = Paint::default();
            brush.set_anti_alias(true).set_shader(new);
            paint(before, |canvas| {
                canvas.draw_image(before, (0, 0), None);
                if to < 1.0 {
                    canvas.draw_path(&swept.detach_and_transform(&place), &brush);
                } else {
                    canvas.draw_paint(&brush);
                }
            })
        })
    },
};

/// A gradient over 0 to 1 that is open up to `to - soft` and closed from `to` on.
fn ramp(to: f32, soft: f32) -> ([Color; 4], [f32; 4]) {
    let at = [0.0, (to - soft).clamp(0.0, 1.0), to.clamp(0.0, 1.0), 1.0];
    (at.map(|at| Color::from_argb((((to - at) / soft).clamp(0.0, 1.0) * 255.0).round() as u8, 0, 0, 0)), at)
}

pub const BLINDS: Spec = Spec {
    name: "blinds",
    about: "Slats open one after the other, as in a window blind.",
    length: 0.8,
    params: &[
        number("count", [10.0, 1.0, 100.0], "", "how many slats"),
        number("angle", [90.0, -360.0, 360.0], "°", "where they open to; 0 is to the right, 90 is down"),
        number("stagger", [0.6, 0.0, 4.0], "", "how much later the last one opens, in lengths of one opening"),
        number("feather", [0.0, 0.0, 400.0], "px", "how soft the edges are"),
    ],
    run: |before, after, share, field, given| {
        end(before, after, share).or_else(|| {
            let (count, stagger) = (given.n("count").round(), given.n("stagger"));
            let turned = Matrix::rotate_deg(given.n("angle"));
            let still = turned.invert()?;
            let all = still.map_rect(Rect::from_iwh(before.width(), before.height())).0;
            let wide = all.width() / count;
            let soft = given.n("feather") * field.k / wide;
            let mut brush = Paint::default();
            brush.set_anti_alias(true);
            let new = seen(after)?.with_local_matrix(&still);
            let slats = (0..count as i32).map(|i| {
                let own = share * (1.0 + stagger) - stagger * i as f32 / (count - 1.0).max(1.0);
                (all.left + i as f32 * wide, own.clamp(0.0, 1.0) * (1.0 + soft))
            });
            paint(before, |canvas| {
                canvas.draw_image(before, (0, 0), None).concat(&turned);
                let mut last = 0.0;
                for (left, to) in slats.filter(|(_, to)| *to > 0.0) {
                    let mut shader = new.clone();
                    if soft > 0.0 {
                        let (colors, at) = ramp(to, soft);
                        let line = ((left, 0.0), (left + wide, 0.0));
                        let across = gradient_shader::linear(line, &colors[..], &at[..], TileMode::Clamp, None, None);
                        shader = shaders::blend(BlendMode::DstIn, shader, across.expect("a line with a length"));
                    }
                    // Two open slats overlap a little, or the old picture would shine through where they meet.
                    let start = if last >= 1.0 + soft { left - 1.0 } else { left };
                    canvas.draw_rect(Rect::new(start, all.top, left + wide * to.min(1.0), all.bottom), brush.set_shader(shader));
                    last = to;
                }
            })
        })
    },
};

pub const DISSOLVE: Spec = Spec {
    name: "dissolve",
    about: "The new picture comes through in irregular spots.",
    length: 0.8,
    params: &[
        number("grain", [140.0, 1.0, 2000.0], "px", "the size of a spot; 2 looks like film grain"),
        number("softness", [0.25, 0.0, 1.0], "", "how soft the spots are; 1 is almost a plain fade"),
    ],
    run: |before, after, share, field, given| {
        const SPOTS: &str = concat!(
            noises!(),
            "
            uniform float grain;
            half4 main(float2 p) {
                return half4(clouds(p / grain).x);
            }"
        );
        const FINE: &str = concat!(
            noises!(),
            "
            uniform float grain;
            half4 main(float2 p) {
                return half4(smoothstep(0.05, 0.95, cells(p / grain).x));
            }"
        );
        end(before, after, share).or_else(|| {
            let grain = given.n("grain") * field.k;
            // An edge of one pixel at least, or the spots would have steps.
            let soft = (given.n("softness") * 2.0).max(2.0 / grain).min(2.0);
            let source = if grain < 16.0 { FINE } else { SPOTS };
            let mut spots = coarse(before, grain / 24.0, source, &[("grain", &[grain])])?;
            let to = share * (1.0 + soft);
            let work = |y: usize, row: &mut [Points], new: &[Points]| spotted(row, new, spots.row(y)[0], to, soft);
            each_pair(before, after, false, work)
        })
    },
};

pub const BURN: Spec = Spec {
    name: "burn",
    about: "A glowing edge burns through the old picture.",
    length: 1.2,
    params: &[
        number("x", [0.5, 0.0, 1.0], "", "where it catches fire, as a share of the width"),
        number("y", [1.0, 0.0, 1.0], "", "where it catches fire, as a share of the height"),
        number("ragged", [0.45, 0.0, 1.0], "", "how irregular the edge is; at 1 it burns everywhere at once"),
        number("grain", [260.0, 10.0, 2000.0], "px", "the size of what is irregular"),
        number("width", [46.0, 1.0, 400.0], "px", "of the edge that glows"),
        color("color", "#ff6a14", "of the glow"),
    ],
    run: |before, after, share, field, given| {
        // How far the fire is still away, in widths of its edge, how black the paper is, how hot the edge, and the light around it.
        const FIRE: &str = concat!(
            noises!(),
            "
            uniform float2 middle;
            uniform float far;
            uniform float ragged;
            uniform float grain;
            uniform float share;
            uniform float width;
            half4 main(float2 p) {
                float3 n = clouds(p / grain);
                float fine = cells(p / grain * 9).y - 0.5;
                float at = mix(length(p - middle) / far, n.x, ragged) + fine * 0.05 * ragged;
                float ahead = (at - share * (1 + 5 * width + 0.05) + width + 0.025) / width;
                float black = smoothstep(2.6 + n.y, 0.6, ahead) * 0.97;
                float warm = exp(-max(ahead, 0) * 0.8) * smoothstep(0, 0.4, ahead) * 0.12;
                return half4(ahead, black, 0.65 + 0.7 * n.z, warm);
            }"
        );
        end(before, after, share).or_else(|| {
            let middle = field.at(given.n("x"), given.n("y"));
            let (far, grain, width) = (corner(before, middle), given.n("grain") * field.k, given.n("width") * field.k);
            let uniforms: [(&str, &[f32]); 6] = [
                ("middle", &middle),
                ("far", &[far]),
                ("ragged", &[given.n("ragged")]),
                ("grain", &[grain]),
                ("share", &[share]),
                ("width", &[width / far]),
            ];
            let mut fire = coarse(before, (grain / 60.0).min(width / 8.0), FIRE, &uniforms)?;
            let color = given.rgba("color");
            each_pair(before, after, false, |y, row, new| burnt(row, new, fire.row(y), color))
        })
    },
};

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn burnt(row: &mut [Points], new: &[Points], lines: [&[f32]; 4], [red, green, blue, _]: [f32; 4]) {
    Points::change_pair(row, new, lines, |old, new, [ahead, black, heat, warm]| {
        let stays = rows::smooth(-0.12, 0.12, ahead);
        let ember = exp(-3.0 * ahead.abs()) * heat;
        let white = ember * ember * ember * ember;
        let glow = ember * 1.5 + warm;
        let a = new[3] + (old[3] - new[3]) * stays;
        let one = |old: f32, new: f32, color: f32, shine: f32| {
            let c = new + (old * (1.0 - black) - new) * stays;
            c + (color * glow + shine * white) * (a - c * 0.6)
        };
        [one(old[0], new[0], red, 0.9), one(old[1], new[1], green, 0.76), one(old[2], new[2], blue, 0.5), a]
    });
}
