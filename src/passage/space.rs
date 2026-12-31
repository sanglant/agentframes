//! The pictures or the camera move: through a point, along a strip or around an axis.
#![allow(deprecated)] // gradient_shader

use skia_safe::{
    color_filters, gradient_shader, image_filters, BlurStyle, Canvas, ClipOp, Color, Color4f, FilterMode, Image, MaskFilter, Matrix,
};
use skia_safe::{MipmapMode, Paint, Path, PathOp, Point, Rect, SamplingOptions, TileMode};

use multiversion::multiversion;

use super::light::covered;
use super::{corner, end, hill, painted, rest, seen, shader_of, shrunk, size, smooth, way, Spec, Stretched, DIRECTIONS};
use crate::effects::rows::{self, each_row, line, readable, taken, written, Beyond, Bytes, Points};
use crate::effects::{choice, color, number, paint, Given, Param};

pub const ZOOM: Spec = Spec {
    name: "zoom",
    about: "The camera rushes through a point of the old picture into the new one.",
    length: 0.6,
    params: &[
        number("x", [0.5, 0.0, 1.0], "", "the point it goes through, as a share of the width"),
        number("y", [0.5, 0.0, 1.0], "", "the point it goes through, as a share of the height"),
        choice("direction", &["in", "out"], "into the picture or away from it"),
        number("scale", [3.0, 1.0, 20.0], "×", "how large a picture gets on the way"),
        number("blur", [0.5, 0.0, 1.0], "", "how much the speed blurs"),
    ],
    run: |before, after, share, field, given| {
        rest(before, after, share).or_else(|| {
            let middle = field.at(given.n("x"), given.n("y"));
            let depth = given.n("scale").ln() * if given.is("direction", "in") { 1.0 } else { -1.0 };
            let changed = smooth(0.3, 0.7, share);
            let size = [before.width(), before.height()];
            let scales = [(depth * share).exp(), (depth * (share - 1.0)).exp()];
            let old = if changed < 1.0 { Some(halved(before, scales[0])?) } else { None };
            let new = if changed > 0.0 { Some(halved(after, scales[1])?) } else { None };
            let mut old = old.as_ref().and_then(|image| Scaled::new(image, size, middle, scales[0], Beyond::Mirror));
            let mut new = new.as_ref().and_then(|image| Scaled::new(image, size, middle, scales[1], Beyond::Mirror));
            let mut above = Points::row(size[0]);
            let sharp = written(size, false, |y, row| match (&mut old, &mut new) {
                (Some(old), Some(new)) => {
                    old.row(y, row);
                    new.row(y, &mut above);
                    covered(row, &above, changed);
                }
                (Some(only), None) | (None, Some(only)) => only.row(y, row),
                (None, None) => {}
            })?;
            let reach = given.n("blur") * hill(share) * depth.abs() * 0.8;
            if reach * corner(before, middle) < field.k {
                return Some(sharp);
            }
            let mut soft = shrunk(&sharp, (4.0 * field.k).max(1.0))?;
            let small = [soft.width(), soft.height()];
            let there = [0, 1].map(|i| middle[i] * small[i] as f32 / size[i] as f32);
            for part in [125.0, 25.0, 5.0] {
                let scales = [-2.0, -1.0, 0.0, 1.0, 2.0].map(|i: f32| (-i * reach / part).exp());
                let mut reads = Vec::new();
                for scale in scales {
                    reads.push(Scaled::new(&soft, small, there, scale, Beyond::Edge)?);
                }
                let mut one = Points::row(small[0]);
                let next = written(small, false, |y, row| {
                    row.fill(Points::default());
                    for read in &mut reads {
                        read.row(y, &mut one);
                        added(row, &one, 0.2);
                    }
                })?;
                soft = next;
            }
            let mut soft = Stretched::new(&soft, size)?;
            let columns = line(size[0]).iter().enumerate().map(|(x, _)| (x as f32 + 0.5 - middle[0]).powi(2)).collect::<Vec<_>>();
            each_row(&sharp, false, |y, row| {
                soft.row(y, &mut above);
                softened(row, &above, &columns, (y as f32 + 0.5 - middle[1]).powi(2), reach / field.k);
            })
        })
    },
};

pub const WHIP: Spec = Spec {
    name: "whip",
    about: "The camera swings over to the new picture so fast that everything smears.",
    length: 0.5,
    params: &[
        choice("direction", DIRECTIONS, "where the pictures move to"),
        number("blur", [0.5, 0.0, 1.0], "", "how much the speed blurs"),
    ],
    run: |before, after, share, field, given| {
        // Between both lies one more picture: the mirrored old one, which turns into the mirrored new one.
        const STRIP: &str = "
            uniform shader before;
            uniform shader after;
            uniform float2 along;
            uniform float2 stretch;
            uniform float2 margin;
            uniform float far;
            uniform float start;
            uniform float side;
            half4 main(float2 p) {
                float2 at = p * stretch - margin - along * far;
                float passed = (start - dot(at, along)) / side;
                at += along * side * (passed - 1 + abs(mod(passed, 2) - 1));
                return mix(before.eval(at), after.eval(at), smoothstep(1, 2, passed));
            }";
        const JOINED: &str = "
            uniform shader sharp;
            uniform shader soft;
            uniform float blurred;
            half4 main(float2 p) {
                return mix(sharp.eval(p), soft.eval(p), blurred);
            }";
        rest(before, after, share).or_else(|| {
            let ([w, h], along) = (size(before), way(given));
            let across = w * along[0] + h * along[1];
            let long = across.abs();
            // What an ease goes too far would be a fifth of the picture.
            let gone = share.clamp(0.0, 1.0) + (share - share.clamp(0.0, 1.0)) / 4.0;
            let strip = |to: [f32; 2], stretch: [f32; 2], margin: [f32; 2]| {
                let uniforms: [(&str, &[f32]); 6] = [
                    ("along", &along),
                    ("stretch", &stretch),
                    ("margin", &margin),
                    ("far", &[gone * 2.0 * long]),
                    ("start", &[across.max(0.0)]),
                    ("side", &[long]),
                ];
                painted(to, shader_of(&[("before", &seen(before)?), ("after", &seen(after)?)], STRIP, &uniforms)?)
            };
            let blur = given.n("blur") * hill(share) * long * 0.6;
            let blurred = smooth(1.0, 10.0, blur / field.k);
            let sharp = if blurred < 1.0 { strip([w, h], [1.0; 2], [0.0; 2])? } else { before.clone() };
            if blurred == 0.0 {
                return Some(sharp);
            }
            // Along the way there is nothing sharp left, so a squeezed picture is enough.
            let squeeze = (blur / 24.0).clamp(1.0, 16.0);
            let of = |along: f32, blurred: f32, other: f32| if along == 0.0 { other } else { blurred };
            let stretch = along.map(|x| of(x, squeeze, 1.0));
            let margin = along.map(|x| of(x, blur * 1.2, 0.0));
            let narrow = strip([(w + 2.0 * margin[0]) / stretch[0], (h + 2.0 * margin[1]) / stretch[1]], stretch, margin)?;
            let sigma = along.map(|x| of(x, blur / squeeze / 3.5, 0.0));
            let mut smear = Paint::default();
            smear.set_image_filter(image_filters::blur((sigma[0], sigma[1]), TileMode::Clamp, None, None));
            let soft = paint(&narrow, |canvas| {
                canvas.draw_image(&narrow, (0, 0), Some(&smear));
            })?;
            let mut place = Matrix::translate((-margin[0], -margin[1]));
            place.pre_scale((stretch[0], stretch[1]), None);
            let soft = seen(&soft)?.with_local_matrix(&place);
            if blurred >= 1.0 {
                return painted([w, h], soft);
            }
            painted([w, h], shader_of(&[("sharp", &seen(&sharp)?), ("soft", &soft)], JOINED, &[("blurred", &[blurred])])?)
        })
    },
};

pub const COVER: Spec = Spec {
    name: "cover",
    about: "The new picture slides over the old one and throws a shadow on it.",
    length: 0.6,
    params: &[
        choice("direction", DIRECTIONS, "where the new picture moves to"),
        number("drag", [0.25, 0.0, 1.0], "", "how far the old picture moves along, as a share of the way"),
        number("dim", [0.35, 0.0, 1.0], "", "how dark the old picture gets"),
        number("shadow", [0.5, 0.0, 1.0], "", "how dark the shadow is"),
        number("spread", [140.0, 0.0, 1000.0], "px", "how far the shadow reaches"),
    ],
    run: |before, after, share, field, given| {
        end(before, after, share).or_else(|| {
            let ([w, h], [dx, dy]) = (size(before), way(given));
            let at = |far: f32| ((dx * w * far).round(), (dy * h * far).round());
            let new = Point::from(at(share - 1.0));
            paint(before, |canvas| {
                canvas.draw_image(before, at(share * given.n("drag")), None);
                canvas.draw_color(Color::from_argb((given.n("dim") * share * 255.0) as u8, 0, 0, 0), None);
                let (dark, spread) = (given.n("shadow") * smooth(0.0, 0.15, share), given.n("spread") * field.k);
                // The edge that goes first, and what lies ahead of it.
                let edge = Point::new(new.x + w * (dx + 1.0) / 2.0, new.y + h * (dy + 1.0) / 2.0);
                let shades = [1.0, 0.56, 0.25, 0.06, 0.0].map(|a| Color::from_argb((dark * a * 255.0) as u8, 0, 0, 0));
                let mut shadow = Paint::default();
                let line = (edge, edge + Point::new(dx * spread, dy * spread));
                shadow.set_dither(true).set_shader(gradient_shader::linear(line, &shades[..], None, TileMode::Decal, None, None));
                canvas.draw_paint(&shadow).draw_image(after, new, None);
            })
        })
    },
};

const PERSPECTIVE: Param = number("perspective", [0.5, 0.05, 1.0], "", "how strongly what is near looks larger");
const SHADE: Param = number("shade", [0.55, 0.0, 1.0], "", "how dark a side gets when it turns away");
const GROUND: Param = color("color", "#000000", "of the ground behind");

/// A side of a card or a cube, turned by `angle` around an axis that lies `behind` it. `away` moves everything back.
struct Side<'a> {
    image: &'a Image,
    angle: f32,
    behind: f32,
    away: f32,
}

impl Side<'_> {
    fn draw(&self, canvas: &Canvas, given: &Given) {
        let ([w, h], [dx, dy]) = (size(self.image), way(given));
        let eye = (w * dx + h * dy).abs() / given.n("perspective");
        let (sin, cos) = (self.angle * (dx + dy)).sin_cos();
        let (slip, depth) = (eye * self.behind * sin, eye + self.away + self.behind * (1.0 - cos));
        let turned = if dx != 0.0 {
            Matrix::new_all(eye * cos, 0.0, slip, 0.0, eye, 0.0, sin, 0.0, depth)
        } else {
            Matrix::new_all(eye, 0.0, 0.0, 0.0, eye * cos, slip, 0.0, sin, depth)
        };
        let mut all = Matrix::translate((w / 2.0, h / 2.0));
        all.pre_concat(&turned).pre_translate((-w / 2.0, -h / 2.0));
        let light = ((1.0 - given.n("shade") * (1.0 - cos.abs())) * 255.0).round() as u8;
        let smooth = SamplingOptions::new(FilterMode::Linear, MipmapMode::Linear);
        let mut paint = Paint::default();
        paint.set_anti_alias(true).set_shader(self.image.to_shader((TileMode::Clamp, TileMode::Clamp), smooth, None));
        paint.set_color_filter(color_filters::lighting(Color::from_rgb(light, light, light), Color::BLACK));
        canvas.save();
        canvas.concat(&all).draw_rect(Rect::from_wh(w, h), &paint);
        canvas.restore();
    }
}

pub const FLIP: Spec = Spec {
    name: "flip",
    about: "The picture turns like a card, and the new one is on its back.",
    length: 0.8,
    params: &[
        choice("direction", DIRECTIONS, "where it turns to"),
        PERSPECTIVE,
        number("away", [1.0, 0.0, 4.0], "", "how far it moves back; at 1 the edge that comes near stays in the picture"),
        SHADE,
        GROUND,
    ],
    run: |before, after, share, _, given| {
        rest(before, after, share).or_else(|| {
            let ([w, h], [dx, dy]) = (size(before), way(given));
            let half = std::f32::consts::PI;
            let (image, angle) = if share < 0.5 { (before, share * half) } else { (after, (share - 1.0) * half) };
            let away = given.n("away") * (w * dx + h * dy).abs() / 2.0 * angle.sin().abs();
            let image = &image.with_default_mipmaps()?;
            paint(before, |canvas| {
                canvas.clear(given.color("color"));
                Side { image, angle, behind: 0.0, away }.draw(canvas, given);
            })
        })
    },
};

pub const CUBE: Spec = Spec {
    name: "cube",
    about: "Both pictures are sides of a cube that turns.",
    length: 0.9,
    params: &[
        choice("direction", DIRECTIONS, "where it turns to"),
        PERSPECTIVE,
        number("away", [0.3, 0.0, 4.0], "", "how far it moves back while it turns, in widths of a side"),
        SHADE,
        GROUND,
    ],
    run: |before, after, share, _, given| {
        rest(before, after, share).or_else(|| {
            let ([w, h], [dx, dy]) = (size(before), way(given));
            let side = (w * dx + h * dy).abs();
            let quarter = std::f32::consts::FRAC_PI_2;
            let (sin, cos) = (share * quarter).sin_cos();
            // The edge between both never comes nearer than the sides were.
            let away = side * ((sin.abs() + cos - 1.0).max(0.0) / 2.0 + given.n("away") * hill(share));
            let mut sides = [(before, share * quarter), (after, (share - 1.0) * quarter)];
            if share > 0.5 {
                sides.reverse();
            }
            let [near, far] = sides;
            paint(before, |canvas| {
                canvas.clear(given.color("color"));
                for (image, angle) in [far, near] {
                    Side { image, angle, behind: side / 2.0, away }.draw(canvas, given);
                }
            })
        })
    },
};

pub const PAGE: Spec = Spec {
    name: "page",
    about: "The old picture curls away like the page of a book.",
    length: 1.0,
    params: &[
        choice("corner", &["bottom-right", "bottom-left", "top-right", "top-left"], "where it is lifted"),
        number("radius", [110.0, 5.0, 1000.0], "px", "of the curl"),
        number("shadow", [0.5, 0.0, 1.0], "", "how dark the shadows are"),
        color("color", "#f2eee6", "of the back of the page"),
    ],
    run: |before, after, share, field, given| {
        // The inside of the roll, which is seen where the page has ended above it. Close to its rim much paper falls on one pixel.
        const INSIDE: &str = "
            uniform shader sheet;
            uniform float radius;
            half4 at(float2 p) {
                float on = clamp(p.x / radius, 0, 1);
                half4 c = sheet.eval(float2(asin(on) * radius + min(p.x, 0), p.y));
                return half4(c.rgb * (0.45 + 0.55 * sqrt(1 - on * on)), c.a);
            }
            half4 main(float2 p) {
                float2 a = float2(0.125, 0);
                float2 b = float2(0.375, 0);
                return (at(p - b) + at(p - a) + at(p + a) + at(p + b)) / 4;
            }";
        // The back of the page on the roll and beside it.
        const BACK: &str = "
            uniform shader sheet;
            uniform float radius;
            uniform float4 color;
            half4 at(float2 p) {
                float on = clamp(p.x / radius, 0, 1);
                half4 c = sheet.eval(float2((3.14159265 - asin(on)) * radius - min(p.x, 0), p.y));
                float far = (p.x / radius - 0.3) * 2.2;
                float light = 0.42 + 0.5 * sqrt(1 - on * on);
                c.rgb = min(mix(color.rgb * c.a, c.rgb, 0.12) * light + 0.12 * exp(-far * far) * c.a, c.a);
                return c;
            }
            half4 main(float2 p) {
                float2 a = float2(0.125, 0);
                float2 b = float2(0.375, 0);
                return (at(p - b) + at(p - a) + at(p + a) + at(p + b)) / 4;
            }";
        end(before, after, share).or_else(|| {
            let [w, h] = size(before);
            // Pulled at the corner first, then more and more to the side.
            let (sin, cos) = (38.0 - 24.0 * share).to_radians().sin_cos();
            let is_at = |a: &str, b: &str| if given.is("corner", a) || given.is("corner", b) { 1.0 } else { -1.0 };
            let along = [cos * is_at("bottom-right", "top-right"), sin * is_at("bottom-right", "bottom-left")];
            let ends = [(w * along[0]).min(0.0) + (h * along[1]).min(0.0), (w * along[0]).max(0.0) + (h * along[1]).max(0.0)];
            let (radius, shadow) = (given.n("radius") * field.k, given.n("shadow") * smooth(1.0, 0.9, share));
            let fold = ends[1] + (ends[0] - radius * 1.8 - ends[1]) * share;
            // From here on `x` runs across the fold. Paper lies flat below 0, then on a roll, and above both on its way back.
            let place = Matrix::new_all(along[0], -along[1], along[0] * fold, along[1], along[0], along[1] * fold, 0.0, 0.0, 1.0);
            let still = place.invert()?;
            let over = Matrix::new_all(-1.0, 0.0, std::f32::consts::PI * radius, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0);
            let sheet = Path::rect(Rect::from_wh(w, h), None).with_transform(&still);
            let far = w + h;
            let picture = seen(before)?.with_local_matrix(&still);
            let alone = before.to_shader((TileMode::Decal, TileMode::Decal), super::linear(), &still)?;
            let Color4f { r, g, b, .. } = given.color("color").into();
            let inside = shader_of(&[("sheet", &alone)], INSIDE, &[("radius", &[radius])])?;
            let back = shader_of(&[("sheet", &alone)], BACK, &[("radius", &[radius]), ("color", &[r, g, b, 1.0])])?;
            let dark = |alpha: f32, sigma: f32| {
                let mut paint = Paint::new(Color4f::new(0.0, 0.0, 0.0, alpha), None);
                paint.set_anti_alias(true).set_mask_filter(MaskFilter::blur(BlurStyle::Normal, sigma, false));
                paint
            };
            // What the roll covers of the ground.
            let below = sheet.with_transform(&Matrix::translate((radius * (1.0 - std::f32::consts::FRAC_PI_2), 0.0)));
            let below = below.op(&Path::rect(Rect::new(-far * 2.0, -far * 2.0, radius, far * 2.0), None), PathOp::Intersect);
            paint(before, |canvas| {
                canvas.draw_image(after, (0, 0), None).concat(&place);
                if let Some(below) = below {
                    canvas.draw_path(&below, &dark(shadow, radius * 0.6));
                }
                let left_of = |x: f32| Rect::new(-far * 2.0, -far * 2.0, x, far * 2.0);
                let mut paper = Paint::default();
                canvas.draw_rect(left_of(0.0), paper.set_anti_alias(true).set_shader(picture));
                canvas.draw_rect(Rect::new(-1.0, -far, radius, far), Paint::default().set_anti_alias(true).set_shader(inside));
                canvas.save();
                canvas.clip_rect(left_of(radius), ClipOp::Intersect, true);
                canvas.draw_path(&sheet.with_transform(&over), &dark(shadow, radius * 0.5));
                canvas.restore();
                canvas.save();
                canvas.clip_rect(left_of(0.0), ClipOp::Intersect, true).concat(&over);
                canvas.draw_path(&sheet, Paint::new(Color4f::new(r, g, b, 1.0), None).set_anti_alias(true));
                canvas.draw_path(&sheet, paper.set_alpha_f(0.12));
                // As bright as the roll where that ends, then a little darker.
                let line = (((std::f32::consts::PI + 1.0) * radius, 0.0), ((std::f32::consts::PI + 6.0) * radius, 0.0));
                let shades = [20, 44].map(|dark| Color::from_argb(dark, 0, 0, 0));
                let mut fade = Paint::default();
                fade.set_anti_alias(true).set_shader(gradient_shader::linear(line, &shades[..], None, TileMode::Clamp, None, None));
                canvas.draw_path(&sheet, &fade).restore();
                canvas.draw_rect(Rect::new(-radius, -far, radius, far), Paint::default().set_anti_alias(true).set_shader(back));
            })
        })
    },
};

/// The picture at the nearest half, quarter … of its size to be read from where it is shown smaller.
fn halved(image: &Image, scale: f32) -> Option<Image> {
    let halves = (-scale.log2()).round().max(0.0) as i32;
    let size = [image.width(), image.height()].map(|side| (side >> halves).max(1));
    if halves == 0 {
        return readable(image);
    }
    let sampling = SamplingOptions::new(FilterMode::Linear, MipmapMode::Nearest);
    let image = image.with_default_mipmaps()?;
    let to = Rect::from_wh(size[0] as f32, size[1] as f32);
    let mut surface = skia_safe::surfaces::raster_n32_premul((size[0], size[1]))?;
    surface.canvas().draw_image_rect_with_sampling_options(image, None, to, sampling, &Paint::default());
    readable(&surface.image_snapshot())
}

/// A picture of the size `to`, enlarged from `middle`. `image` may be a smaller copy of it.
struct Scaled<'a> {
    from: Bytes<'a>,
    beyond: Beyond,
    places: [Vec<f32>; 2],
    first: f32,
    step: f32,
}

impl<'a> Scaled<'a> {
    fn new(image: &'a Image, to: [i32; 2], middle: [f32; 2], scale: f32, beyond: Beyond) -> Option<Scaled<'a>> {
        let small = [image.width() as f32 / to[0] as f32, image.height() as f32 / to[1] as f32];
        let mut places = [line(to[0]), line(to[0])];
        for (x, place) in places[0].iter_mut().enumerate() {
            *place = ((x as f32 + 0.5 - middle[0]) / scale + middle[0]) * small[0];
        }
        let step = small[1] / scale;
        Some(Scaled { from: Bytes::of(image)?, beyond, places, first: middle[1] * small[1] + (0.5 - middle[1]) * step, step })
    }

    fn row(&mut self, y: usize, row: &mut [Points]) {
        self.places[1].fill(self.first + y as f32 * self.step);
        taken(row, &self.from, self.beyond, [&self.places[0], &self.places[1]]);
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
pub(super) fn added(row: &mut [Points], more: &[Points], share: f32) {
    Points::change_pair(row, more, [] as [&[f32]; 0], |now, more, _| {
        [now[0] + more[0] * share, now[1] + more[1] * share, now[2] + more[2] * share, now[3] + more[3] * share]
    });
}

/// The blurred picture where the speed is high, which it is far from the middle.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
pub(super) fn softened(row: &mut [Points], soft: &[Points], columns: &[f32], down: f32, reach: f32) {
    Points::change_pair(row, soft, [columns], |sharp, soft, [right]| {
        let share = rows::smooth(2.0, 14.0, (right + down).sqrt() * reach);
        let one = |sharp: f32, soft: f32| sharp + (soft - sharp) * share;
        [one(sharp[0], soft[0]), one(sharp[1], soft[1]), one(sharp[2], soft[2]), one(sharp[3], soft[3])]
    });
}
