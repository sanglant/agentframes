//! Light, colour or the lens hides the moment in which the pictures change.

use std::sync::LazyLock;

use skia_safe::{Color, Color4f, Image, Paint};

use super::{coarse, end, mixed, noises, painted, seen, shader_of, shrunk, size, smooth, stretched, Spec};
use crate::effects::{color, number, paint};

pub const BLUR: Spec = Spec {
    name: "blur",
    about: "The old picture goes out of focus, and the new one comes into it.",
    length: 0.8,
    params: &[
        number("radius", [40.0, 0.0, 300.0], "px", "how far a point spreads in the middle of the way"),
        number("bright", [0.5, 0.0, 1.0], "", "how much bright points shine out, as through a lens"),
    ],
    run: |before, after, share, field, given| {
        end(before, after, share).or_else(|| {
            let most = given.n("radius") * field.k;
            let changed = smooth(0.35, 0.65, share);
            // Each side has its own way to the blur, which is largest where they change.
            let sides = [(before, smooth(0.0, 0.65, share), 1.0), (after, smooth(1.0, 0.35, share), changed)];
            let sides = if changed <= 0.0 { &sides[..1] } else { &sides[usize::from(changed >= 1.0)..] };
            let radius = sides.iter().map(|side| side.1 * most).fold(0.0, f32::max);
            // Small enough for few points to fill the disc, large enough for it to stay round.
            let shrink = (radius / 6.0).max(4.0 * field.k);
            let mut discs = Vec::new();
            for (image, way, alpha) in sides {
                discs.push((unfocused(&shrunk(image, shrink)?, way * most / shrink, given.n("bright"))?, alpha));
            }
            let soft = paint(&discs[0].0, |canvas| {
                for (disc, alpha) in &discs {
                    canvas.draw_image(disc, (0, 0), Some(Paint::default().set_alpha_f(if discs.len() > 1 { **alpha } else { 1.0 })));
                }
            })?;
            let soft = stretched(&soft, size(before))?;
            paint(before, |canvas| {
                // The small picture is not sharp enough for a small blur, so the large one shows through it.
                let amount = if discs.len() > 1 { 1.0 } else { smooth(0.0, shrink * 1.5, radius) };
                canvas.draw_image(sides[0].0, (0, 0), None);
                canvas.draw_paint(Paint::default().set_shader(soft).set_alpha_f(amount));
            })
        })
    },
};

/// The picture through a lens that is not in focus: every point becomes a disc.
fn unfocused(image: &Image, radius: f32, bright: f32) -> Option<Image> {
    const LIGHTS: &str = "
        uniform shader image;
        half4 main(float2 p) {
            half4 c = image.eval(p);
            float light = dot(c.rgb, half3(0.3, 0.59, 0.11));
            light *= light;
            return c * light * light;
        }";
    // Bright points count for more than white, so that they still stand out when they are spread. The points are written out,
    // because a loop takes more than twice the time.
    fn disc(count: usize) -> String {
        let point = |i: usize| {
            let ((sin, cos), far) = ((i as f32 * 2.399_963).sin_cos(), ((i as f32 + 0.5) / count as f32).sqrt());
            format!("at = p + radius * float2({:.5}, {:.5}); sum += image.eval(at); more += lights.eval(at);\n", cos * far, sin * far)
        };
        let points: String = (0..count).map(point).collect();
        let head = "uniform shader image; uniform shader lights; uniform float radius; uniform float bright;";
        let start = "float2 at; float4 sum = float4(0); float4 more = float4(0);";
        let end = format!("sum /= {count}; return half4(min(sum.rgb + more.rgb * bright / {count}, sum.a), sum.a);");
        format!("{head} half4 main(float2 p) {{ {start}\n{points}{end} }}")
    }
    static SMALL: LazyLock<String> = LazyLock::new(|| disc(22));
    static LARGE: LazyLock<String> = LazyLock::new(|| disc(40));
    let picture = seen(image)?;
    let lights = seen(&painted(size(image), shader_of(&[("image", &picture)], LIGHTS, &[])?)?)?;
    let source = if radius < 4.5 { &SMALL } else { &LARGE };
    let uniforms: [(&str, &[f32]); 2] = [("radius", &[radius]), ("bright", &[bright * 2.0])];
    painted(size(image), shader_of(&[("image", &picture), ("lights", &lights)], source, &uniforms)?)
}

pub const FLASH: Spec = Spec {
    name: "flash",
    about: "A flash of light burns the old picture out, and the new one appears in it.",
    length: 0.5,
    params: &[
        color("color", "#ffffff", "of the light"),
        number("peak", [0.35, 0.05, 0.95], "", "where on the way it is brightest"),
        number("glow", [0.6, 0.0, 1.0], "", "how much bright parts shine out"),
    ],
    run: |before, after, share, _, given| {
        const SOURCE: &str = "
            uniform shader image;
            uniform shader soft;
            uniform float4 color;
            uniform float gain;
            uniform float glow;
            uniform float full;
            half4 main(float2 p) {
                half4 c = image.eval(p);
                half4 halo = soft.eval(p);
                c.rgb = min(c.rgb * gain + halo.rgb * halo.rgb * color.rgb * glow, c.a);
                return mix(c, half4(color.rgb, 1), full);
            }";
        end(before, after, share).or_else(|| {
            let peak = given.n("peak");
            let (image, power) = if share < peak { (before, share / peak) } else { (after, (1.0 - share) / (1.0 - peak)) };
            let power = power * power;
            let color = given.rgba("color");
            let soft = shrunk(&shrunk(image, size(image)[0] / 60.0)?, 2.0)?;
            let uniforms: [(&str, &[f32]); 4] = [
                ("color", &color),
                ("gain", &[1.0 + 1.6 * power]),
                ("glow", &[given.n("glow") * power * 2.0]),
                ("full", &[smooth(0.25, 1.0, power) * color[3]]),
            ];
            let both = [("image", &seen(image)?), ("soft", &stretched(&soft, size(image))?)];
            painted(size(image), shader_of(&both, SOURCE, &uniforms)?)
        })
    },
};

pub const DIP: Spec = Spec {
    name: "dip",
    about: "The old picture fades into a colour, and the new one out of it.",
    length: 0.8,
    params: &[
        color("color", "#000000", "between the pictures"),
        number("hold", [0.1, 0.0, 0.9], "", "how long only the colour is seen, as a share of the way"),
    ],
    run: |before, after, share, _, given| {
        end(before, after, share).or_else(|| {
            let image = if share < 0.5 { before } else { after };
            let full = (share.min(1.0 - share) * 2.0 / (1.0 - given.n("hold"))).min(1.0);
            let Color4f { r, g, b, a } = given.color("color").into();
            paint(image, |canvas| {
                canvas.clear(Color::TRANSPARENT).draw_image(image, (0, 0), None);
                canvas.draw_paint(&Paint::new(Color4f::new(r, g, b, a * full), None));
            })
        })
    },
};

pub const LIGHT_LEAK: Spec = Spec {
    name: "light-leak",
    about: "Warm light falls into the camera and runs over the cut.",
    length: 1.2,
    params: &[
        color("color", "#ff6420", "of the light at its edge"),
        color("core_color", "#ffe0a0", "of the light where it is strongest"),
        number("angle", [20.0, -360.0, 360.0], "°", "where it runs to; 0 is to the right, 90 is down"),
        number("strength", [1.0, 0.0, 2.0], "", "how bright it is"),
        number("seed", [0.0, 0.0, 1000.0], "", "another number is another light"),
    ],
    run: |before, after, share, _, given| {
        const LIGHT: &str = concat!(
            noises!(),
            "
            uniform float2 middle;
            uniform float2 along;
            uniform float share;
            uniform float strength;
            uniform float seed;
            uniform float4 color;
            uniform float4 core_color;
            float band(float far) {
                return exp(-far * far);
            }
            half4 main(float2 p) {
                float2 q = float2(dot(p - middle, along), dot(p - middle, float2(-along.y, along.x)));
                float3 n = cells(float2(q.x * 0.9 - share * 0.8, q.y * 1.3) + seed * 7.31);
                float3 m = cells(float2(q.x * 2.1 + share * 1.1, q.y * 0.7) + seed * 3.77 + 90);
                float at = share * 4.4 - 2.2;
                float x = q.x + (n.x - 0.5) * 1.3 + (m.x - 0.5) * 0.35;
                float light = band((x - at) / 0.62) * (0.7 + 0.5 * m.y);
                light += band((x - at * 1.35 - 0.35) / 0.3) * 0.5 * n.y;
                light += band((x - at * 0.75 + 0.25) / 0.9) * 0.35 * n.z;
                light *= strength;
                float3 lit = color.rgb * light * 1.15 + core_color.rgb * light * light * light * 0.7;
                return half4(1 - exp(-lit * lit * 0.9 - lit), smoothstep(-0.45, 0.45, at - x));
            }"
        );
        const SOURCE: &str = "
            uniform shader before;
            uniform shader after;
            uniform shader coarse;
            half4 main(float2 p) {
                half4 light = coarse.eval(p);
                half4 c = mix(before.eval(p), after.eval(p), light.a);
                float a = max(c.a, light.r);
                return half4(min(c.rgb + light.rgb * (1 - c.rgb), a), a);
            }";
        end(before, after, share).or_else(|| {
            let ([w, h], (sin, cos)) = (size(before), given.n("angle").to_radians().sin_cos());
            let half = (w * cos).abs().max((h * sin).abs()).max(h) / 2.0;
            let uniforms: [(&str, &[f32]); 7] = [
                ("middle", &[w / 2.0, h / 2.0]),
                ("along", &[cos / half, sin / half]),
                ("share", &[share]),
                ("strength", &[given.n("strength") * smooth(0.0, 0.12, share) * smooth(1.0, 0.88, share)]),
                ("seed", &[given.n("seed")]),
                ("color", &given.rgba("color")),
                ("core_color", &given.rgba("core_color")),
            ];
            mixed(before, after, coarse(before, half / 80.0, LIGHT, &uniforms), SOURCE, &[])
        })
    },
};
