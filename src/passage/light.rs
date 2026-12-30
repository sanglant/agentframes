//! Light, colour or the lens hides the moment in which the pictures change.

use multiversion::multiversion;
use skia_safe::{Color, Color4f, Image, Paint};

use super::{coarse, end, noises, shrunk, size, smooth, Spec, Stretched};
use crate::effects::rows::{add, each_pair, each_row, line, readable, written, Bytes, Points, LANES};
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
            let soft = readable(&soft)?;
            let mut soft = Stretched::new(&soft, [before.width(), before.height()])?;
            if discs.len() > 1 {
                return written([before.width(), before.height()], false, |y, row| soft.row(y, row));
            }
            // The small picture is not sharp enough for a small blur, so the large one shows through it.
            let amount = smooth(0.0, shrink * 1.5, radius);
            let mut above = Points::row(before.width());
            each_row(sides[0].0, false, |y, row| {
                soft.row(y, &mut above);
                covered(row, &above, amount);
            })
        })
    },
};

/// The picture through a lens that is not in focus: every point becomes a disc.
fn unfocused(image: &Image, radius: f32, bright: f32) -> Option<Image> {
    let count = if radius < 4.5 { 22 } else { 40 };
    let room = radius.ceil() as usize + 2;
    let (width, height) = (image.width() as usize, image.height() as usize);
    let wide = (width + 2 * room).next_multiple_of(LANES);
    let source = readable(image)?;
    let source = Bytes::of(&source)?;
    // Red, green, blue and opacity on their own, with the edges going on around them.
    let mut planes = [(); 4].map(|_| vec![0.0; wide * (height + 2 * room)]);
    for y in 0..height + 2 * room {
        let from = source.row(y.saturating_sub(room).min(height - 1)).as_chunks::<4>().0;
        for x in 0..wide {
            let [b, g, r, a] = from[x.saturating_sub(room).min(width - 1)].map(|part| part as f32 / 255.0);
            let light = 0.3 * r + 0.59 * g + 0.11 * b;
            // Bright points count for more than white, so that they still stand out when they are spread.
            let gain = 1.0 + bright * 2.0 * light.powi(4);
            [planes[0][y * wide + x], planes[1][y * wide + x], planes[2][y * wide + x], planes[3][y * wide + x]] =
                [r * gain, g * gain, b * gain, a];
        }
    }
    let mut lines = [(); 4].map(|_| line(image.width()));
    written([image.width(), image.height()], false, |y, row| {
        for (plane, line) in planes.iter().zip(&mut lines) {
            line.fill(0.0);
            for i in 0..count {
                let ((sin, cos), far) = ((i as f32 * 2.399_963).sin_cos(), ((i as f32 + 0.5) / count as f32).sqrt());
                let (x, y) = ((room as f32) + radius * cos * far, (y + room) as f32 + radius * sin * far);
                let (right, down) = (x - x.floor(), y - y.floor());
                let at = y as usize * wide + x as usize;
                for (at, share) in [(at, 1.0 - down), (at + wide, down)] {
                    add(line, &plane[at..at + width], share * (1.0 - right) / count as f32);
                    add(line, &plane[at + 1..at + 1 + width], share * right / count as f32);
                }
            }
        }
        colored(row, [&lines[0], &lines[1], &lines[2], &lines[3]]);
    })
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn colored(row: &mut [Points], lines: [&[f32]; 4]) {
    Points::change_with(row, lines, |_, color| color);
}

/// A picture with this much opacity over the row.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
pub(super) fn covered(row: &mut [Points], above: &[Points], amount: f32) {
    Points::change_pair(row, above, [] as [&[f32]; 0], |now, above, _| {
        let left = 1.0 - above[3] * amount;
        let one = |now: f32, above: f32| now * left + above * amount;
        [one(now[0], above[0]), one(now[1], above[1]), one(now[2], above[2]), one(now[3], above[3])]
    });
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
        end(before, after, share).or_else(|| {
            let peak = given.n("peak");
            let (image, power) = if share < peak { (before, share / peak) } else { (after, (1.0 - share) / (1.0 - peak)) };
            let power = power * power;
            let color = given.rgba("color");
            let soft = shrunk(&shrunk(image, size(image)[0] / 60.0)?, 2.0)?;
            let light =
                Flash { color, gain: 1.0 + 1.6 * power, glow: given.n("glow") * power * 2.0, full: smooth(0.25, 1.0, power) * color[3] };
            let soft = readable(&soft)?;
            let mut soft = Stretched::new(&soft, [image.width(), image.height()])?;
            let mut halo = Points::row(image.width());
            each_row(image, false, |y, row| {
                soft.row(y, &mut halo);
                flashed(row, &halo, &light);
            })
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
            let mut light = coarse(before, half / 80.0, LIGHT, &uniforms)?;
            each_pair(before, after, false, |y, row, new| leaked(row, new, light.row(y)))
        })
    },
};

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn leaked(row: &mut [Points], new: &[Points], lines: [&[f32]; 4]) {
    Points::change_pair(row, new, lines, |old, new, [r, g, b, changed]| {
        let a = (old[3] + (new[3] - old[3]) * changed).max(r);
        let one = |old: f32, new: f32, light: f32| {
            let c = old + (new - old) * changed;
            c + light * (1.0 - c)
        };
        [one(old[0], new[0], r), one(old[1], new[1], g), one(old[2], new[2], b), a]
    });
}

struct Flash {
    color: [f32; 4],
    gain: f32,
    glow: f32,
    full: f32,
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn flashed(row: &mut [Points], halo: &[Points], light: &Flash) {
    let [red, green, blue, _] = light.color;
    Points::change_pair(row, halo, [] as [&[f32]; 0], |now, halo, _| {
        let now_a = now[3];
        let one = |now: f32, halo: f32, color: f32| {
            let c = (now * light.gain + halo * halo * color * light.glow).min(now_a);
            c + (color - c) * light.full
        };
        let a = now[3] + (1.0 - now[3]) * light.full;
        [one(now[0], halo[0], red), one(now[1], halo[1], green), one(now[2], halo[2], blue), a]
    });
}
