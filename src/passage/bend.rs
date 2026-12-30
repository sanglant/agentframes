//! The points of the pictures leave their places while they change.

use skia_safe::canvas::SrcRectConstraint;
use skia_safe::{FilterMode, Image, Matrix, MipmapMode, Paint, Rect, SamplingOptions, TileMode};

use super::{coarse, corner, end, hill, mixed, noises, painted, pinned, rest, seen, shader_of, size, smooth, Dice, Spec, X, Y};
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
        const SOURCE: &str = "
            uniform shader before;
            uniform shader after;
            uniform shader coarse;
            half4 main(float2 p) {
                float4 wave = coarse.eval(p);
                float2 at = p - wave.xy;
                half4 c = mix(before.eval(at), after.eval(at), wave.a);
                float glint = max(wave.z, 0);
                c.rgb = min(c.rgb * (1 + 0.45 * wave.z) + glint * glint * glint * 1.4 * c.a, c.a);
                return c;
            }";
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
            mixed(before, after, coarse(before, wave / 36.0, WAVES, &uniforms), SOURCE, &[])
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
        // Where a point of the old and of the new picture comes from.
        const TURNED: &str = "
            uniform float2 middle;
            uniform float radius;
            uniform float2 angles;
            half4 main(float2 p) {
                float2 q = p - middle;
                float near = max(1 - length(q) / radius, 0);
                float2 turn = near * near * angles;
                float2 s = sin(turn);
                float2 c = cos(turn);
                return half4(q.x * c - q.y * s, q.x * s + q.y * c).xzyw + middle.xyxy;
            }";
        const SOURCE: &str = "
            uniform shader before;
            uniform shader after;
            uniform shader coarse;
            uniform float2 size;
            uniform float changed;
            half4 main(float2 p) {
                float4 at = size.xyxy - abs(abs(coarse.eval(p)) - size.xyxy);
                half4 c = half4(0);
                if (changed < 1) {
                    c = before.eval(at.xy) * (1 - changed);
                }
                if (changed > 0) {
                    c += after.eval(at.zw) * changed;
                }
                return c;
            }";
        rest(before, after, share).or_else(|| {
            let middle = field.at(given.n("x"), given.n("y"));
            // Four times as far when the way is done, so that half of the way is the angle itself.
            let angles = [-share, 1.0 - share].map(|way| given.n("angle").to_radians() * 4.0 * way * way.abs());
            let radius = corner(before, middle) * given.n("radius");
            let uniforms: [(&str, &[f32]); 3] = [("middle", &middle), ("radius", &[radius]), ("angles", &angles)];
            let turned = coarse(before, 3.0 * field.k, TURNED, &uniforms);
            mixed(before, after, turned, SOURCE, &[("size", &size(before)), ("changed", &[smooth(0.38, 0.62, share)])])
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
        const SOURCE: &str = "
            uniform shader before;
            uniform shader after;
            uniform shader coarse;
            uniform float2 flows;
            uniform float to;
            uniform float soft;
            half4 main(float2 p) {
                float4 flow = coarse.eval(p);
                half4 old = before.eval(p + flow.xy * flows.x);
                half4 new = after.eval(p - flow.xy * flows.y);
                return mix(old, new, smoothstep(0, 1, (to - flow.a) / soft));
            }";
        end(before, after, share).or_else(|| {
            let (amount, scale) = (given.n("amount") * 2.0 * field.k, given.n("scale") * field.k);
            let soft = (given.n("softness") * 2.0).max(4.0 / scale);
            let flow: [(&str, &[f32]); 3] = [("size", &size(before)), ("scale", &[scale]), ("reach", &[amount / 2.0 + 1.0])];
            let uniforms: [(&str, &[f32]); 3] = [
                ("flows", &[amount * share * share, amount * (1.0 - share) * (1.0 - share)]),
                ("to", &[smooth(0.1, 0.9, share) * (1.0 + soft)]),
                ("soft", &[soft]),
            ];
            mixed(before, after, coarse(before, scale / 40.0, FLOW, &flow), SOURCE, &uniforms)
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
        const SPLIT: &str = "
            uniform shader image;
            uniform float2 far;
            half4 main(float2 p) {
                half4 c = image.eval(p);
                half4 red = image.eval(p - far);
                half4 blue = image.eval(p + far);
                return half4(red.r, c.g, blue.b, max(c.a, max(red.a, blue.a)));
            }";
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
            let image = seen(&broken)?;
            let mut bands = Vec::new();
            let mut top = 0.0;
            while top < h {
                let tall = (block * (1.0 + 3.0 * dice.roll())).ceil();
                let far = [(dice.roll() * 1.2 - 0.2) * given.n("split") * field.k * power, 0.0];
                bands.push((Rect::from_xywh(0.0, top, w, tall), shader_of(&[("image", &image)], SPLIT, &[("far", &far)])?));
                top += tall;
            }
            paint(before, |canvas| {
                for (band, shader) in bands {
                    canvas.draw_rect(band, Paint::default().set_shader(shader));
                }
                let line = (2.0 * field.k).round().max(1.0);
                let mut dark = Paint::default();
                dark.set_alpha_f(0.22 * strength);
                for i in 0..(h / line / 2.0).ceil() as i32 {
                    canvas.draw_rect(Rect::from_xywh(0.0, i as f32 * line * 2.0, w, line), &dark);
                }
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
