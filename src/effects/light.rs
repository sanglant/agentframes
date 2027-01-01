//! What effects do to the light of an HDR clip (see `crate::hdr`): a picture in which a middle level adds nothing.

use multiversion::multiversion;
use skia_safe::Image;

use super::rows::{each_pair, each_row, readable, Bytes, Points, LANES};
use super::{Section, Spec};
use crate::hdr::NONE;

const ZERO: f32 = NONE as f32 / 255.0;
/// The brightest light times this is still far from the brightest level after `flash` has multiplied it.
const LOW: f32 = 0.35;

/// What becomes of the light under an effect.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Under {
    /// The effect runs on it too: it moves or spreads what is there.
    Moved,
    /// It stays where it is, and gets darker where the picture does.
    Dimmed,
    /// The same, and it loses its colour where the picture gets another one.
    Grey,
}

pub(crate) fn under(spec: &Spec) -> Under {
    let is = |names: &[&str]| names.contains(&spec.name);
    match spec.section {
        Section::Blur if !is(&["drop-shadow", "long-shadow", "glow", "outline", "light-trail"]) => Under::Moved,
        Section::Transform => Under::Moved,
        Section::Distort if !is(&["sphere", "cylinder", "page-turn"]) => Under::Moved,
        Section::Color if !is(&["brightness", "contrast", "exposure", "levels", "shadows-highlights"]) => Under::Grey,
        _ if is(&["duplicate-trail", "pulse", "rgb-shake", "shake", "noise-displacement", "kaleidoscope", "pixelate"]) => Under::Moved,
        _ => Under::Dimmed,
    }
}

/// The light after an effect that leaves it where it is: as much darker as the picture got, and with `is_grey` without its colour as far
/// as the picture has another one. An effect that changes nothing leaves it alone.
pub(crate) fn followed(light: &Image, before: &Image, after: &Image, is_grey: bool) -> Option<Image> {
    let (before, after) = (readable(before)?, readable(after)?);
    let (before, after) = (Bytes::of(&before)?, Bytes::of(&after)?);
    let (mut was, mut now) = (Points::row(light.width()), Points::row(light.width()));
    each_row(light, false, |y, row| {
        before.points(y, &mut was);
        after.points(y, &mut now);
        follow(row, &was, &now, if is_grey { 4.0 } else { 0.0 });
    })
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn follow(row: &mut [Points], was: &[Points], now: &[Points], grey: f32) {
    for ((p, was), now) in row.iter_mut().zip(was).zip(now) {
        for i in 0..LANES {
            let plain = |p: &Points| [p.r[i], p.g[i], p.b[i]].map(|v| v / p.a[i].max(1e-3));
            let top = |[r, g, b]: [f32; 3]| r.max(g).max(b).max(1.0 / 255.0);
            let (old, new) = (plain(was), plain(now));
            let share = (top(new) / top(old)).min(1.0);
            let off = |k: usize| (new[k] / top(new) - old[k] / top(old)).abs();
            let grey = (off(0).max(off(1)).max(off(2)) * grey).min(1.0);
            let (a, over) = (now.a[i], 1.0 / p.a[i].max(1e-3));
            let rest = [p.r[i] * over - ZERO, p.g[i] * over - ZERO, p.b[i] * over - ZERO];
            let mean = (0.2627 * rest[0] + 0.678 * rest[1] + 0.0593 * rest[2]).max(0.0);
            // Where there was nothing, there is no light either.
            let share = if p.a[i] < 1e-3 { 0.0 } else { share };
            let level = |rest: f32| ((ZERO + (rest + (mean - rest) * grey) * share) * a).clamp(0.0, a);
            (p.r[i], p.g[i], p.b[i], p.a[i]) = (level(rest[0]), level(rest[1]), level(rest[2]), a);
        }
    }
}

/// The same shape without any light.
pub(crate) fn unlit(image: &Image) -> Option<Image> {
    each_row(image, false, |_, row| Points::change(row, |[_, _, _, a]| [ZERO * a, ZERO * a, ZERO * a, a]))
}

/// The same with less of everything, so that a transition that makes the picture brighter has room for that.
pub(crate) fn lowered(image: &Image) -> Option<Image> {
    each_row(image, false, |_, row| Points::change(row, |[r, g, b, a]| [r * LOW, g * LOW, b * LOW, a]))
}

/// What is more in the one than in the other, which was made in the same way without light: so what an effect or a transition paints by
/// itself does not count. `is_low` says that both were made of lowered pictures.
pub(crate) fn apart(lit: &Image, plain: &Image, is_low: bool) -> Option<Image> {
    let by = if is_low { 1.0 / LOW } else { 1.0 };
    each_pair(lit, plain, false, |_, row, plain| {
        Points::change_pair(row, plain, [] as [&[f32]; 0], |[r, g, b, a], [pr, pg, pb, _], _| {
            let level = |own: f32, plain: f32| (ZERO * a + (own - plain) * by).clamp(0.0, a);
            [level(r, pr), level(g, pg), level(b, pb), a]
        })
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;

    use serde_json::{json, Value};
    use skia_safe::{surfaces, AlphaType, ColorType, IRect, ImageInfo};

    use super::*;
    use crate::draw::{draw, Assets, Shared};
    use crate::hdr;
    use crate::model::Node;
    use crate::video::Matrix;

    const W: usize = 192;
    const H: usize = 64;

    /// A clip of these colours in HLG, drawn with the changes in `more`: its picture, its light, and both together as light and colours
    /// in 10 bits.
    struct Shown {
        picture: Vec<u8>,
        light: Vec<u8>,
        out: Vec<u8>,
    }

    fn shown(colour: &dyn Fn(usize, usize) -> [f64; 3], make: &dyn Fn(Value) -> Value) -> Shown {
        let code = |c: usize, [r, g, b]: [f64; 3]| {
            let y = 0.2627 * r + 0.678 * g + 0.0593 * b;
            ([64.0 + 876.0 * y, 512.0 + 896.0 * (b - y) / 1.8814, 512.0 + 896.0 * (r - y) / 1.4746][c].round() as u16).to_le_bytes()
        };
        let frame: Vec<u8> = (0..3).flat_map(|c| (0..W * H).flat_map(move |i| code(c, colour(i % W, i / W)))).collect();
        let shared = Shared::default();
        let assets = Assets::new(Path::new("."), &BTreeMap::new(), 30.0, &shared).unwrap();
        let [picture, rest] = hdr::split(&frame, (W, H), Matrix::Hlg, None).unwrap();
        assets.reels.borrow_mut().insert("v 0@0".into(), picture);
        assets.rests.borrow_mut().insert("v 0@0".into(), rest);
        let video = json!({ "kind": "video", "src": "v", "at": 0, "seconds": 9, "size": [W, H], "x": 0, "y": 0, "w": W, "h": H });
        let nodes: Vec<Node> = match make(video) {
            Value::Array(all) => all.into_iter().map(|node| serde_json::from_value(node).unwrap()).collect(),
            node => vec![serde_json::from_value(node).unwrap()],
        };
        let painted = |is_light: bool| {
            let info = ImageInfo::new((W as i32, H as i32), ColorType::BGRA8888, AlphaType::Premul, None);
            let mut pixels = vec![0; W * H * 4];
            let mut surface = surfaces::wrap_pixels(&info, &mut pixels, W * 4, None).unwrap();
            assets.light.set(is_light);
            nodes.iter().for_each(|node| draw(surface.canvas(), &assets, node, 0.9));
            assets.light.set(false);
            drop(surface);
            pixels
        };
        let (picture, light) = (painted(false), painted(true));
        let mut out = vec![0; W * H * 3];
        hdr::join(&picture, Some(&light), &mut out, W, H, IRect::from_wh(W as i32, H as i32));
        Shown { picture, light, out }
    }

    impl Shown {
        /// The mean of 8 by 8 pixels.
        fn at(&self, x: usize, y: usize) -> [f64; 3] {
            let of = |from: usize, wide: usize, x: usize, y: usize| {
                let i = from + (y * wide + x) * 2;
                f64::from(u16::from_le_bytes([self.out[i], self.out[i + 1]]))
            };
            let mean = |from: usize, wide: usize, (x, y): (usize, usize), side: usize| {
                let all = (0..side * side).map(|i| of(from, wide, x + i % side, y + i / side));
                all.sum::<f64>() / (side * side) as f64
            };
            [mean(0, W, (x, y), 8), mean(W * H * 2, W / 2, (x / 2, y / 2), 4), mean(W * H * 5 / 2, W / 2, (x / 2, y / 2), 4)]
        }
    }

    /// Greys up to the brightest, a sunset, the red of P3, dim red and green, and a sky.
    const COLOURS: [[f64; 3]; 8] =
        [[0.3; 3], [0.75; 3], [1.0; 3], [1.0, 0.75, 0.4], [0.743, 0.22, 0.02], [0.35, 0.1, 0.01], [0.16, 0.4, 0.05], [0.3, 0.55, 0.85]];

    fn patches(x: usize, _: usize) -> [f64; 3] {
        COLOURS[x / (W / 8)]
    }

    #[test]
    fn an_effect_that_changes_nothing_leaves_the_light() {
        let plain = shown(&patches, &|node| node);
        let with = |effects: Value| {
            shown(&patches, &|mut node| {
                node["effects"] = effects.clone();
                node
            })
        };
        let nothing = [
            json!([{ "kind": "saturation", "values": { "amount": 1 } }]),
            json!([{ "kind": "color-correction" }]),
            json!([{ "kind": "sharpen", "values": { "amount": 0 } }]),
            json!([{ "kind": "grain", "values": { "amount": 0 } }]),
            json!([{ "kind": "vignette", "values": { "amount": 0 } }]),
            json!([{ "kind": "saturation", "values": { "amount": 1 } }, { "kind": "grain", "values": { "amount": 0 } }]),
        ];
        for effects in nothing {
            let own = with(effects.clone());
            for i in 0..8 {
                let (a, b) = (own.at(i * 24 + 8, 28), plain.at(i * 24 + 8, 28));
                assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 2.0), "{effects}, colour {i}: {a:.0?}, not {b:.0?}");
            }
        }
        // And one that takes all colour away leaves none in the light either.
        let blend = |mode: &str| {
            let mode = mode.to_string();
            shown(
                &patches,
                &move |node| json!([node, { "kind": "rect", "fill": "#808080", "blend": mode, "x": 0, "y": 0, "w": W, "h": H }]),
            )
        };
        for (what, own) in
            [("grayscale", with(json!([{ "kind": "saturation", "values": { "amount": 0 } }]))), ("a grey layer", blend("saturation"))]
        {
            for i in 0..8 {
                let [_, u, v] = own.at(i * 24 + 8, 28);
                assert!((u - 512.0).abs() <= 6.0 && (v - 512.0).abs() <= 6.0, "{what}, colour {i}: {u:.0} {v:.0}");
            }
        }
        // What is made black is black.
        for mode in ["hard-light", "multiply"] {
            let own = shown(
                &patches,
                &|node| json!([node, { "kind": "rect", "fill": "#000000", "blend": mode, "x": 0, "y": 0, "w": W, "h": H }]),
            );
            for i in 0..8 {
                let all = own.at(i * 24 + 8, 28);
                assert!(all.iter().zip([64.0, 512.0, 512.0]).all(|(a, b)| (a - b).abs() <= 5.0), "{mode}, colour {i}: {all:.0?}");
            }
        }
    }

    #[test]
    fn a_flash_burns_the_brightest_parts_out() {
        let at = |share: f64| {
            let made = shown(&patches, &|node| {
                let after = json!({ "kind": "rect", "fill": "#203040", "x": 0, "y": 0, "w": W, "h": H });
                json!({ "kind": "passage", "how": { "kind": "flash" }, "before": [node], "after": [after], "x": 0, "y": 0, "w": W, "h": H, "base": { "drawn": share } })
            });
            made.at(2 * 24 + 8, 28)[0]
        };
        let (begin, soon, later) = (at(0.0), at(0.1), at(0.15));
        assert!((begin - 940.0).abs() < 5.0 && soon > begin - 3.0 && later > begin - 3.0, "{begin} {soon} {later}");
    }

    /// A small light on a dark ground goes where its picture goes.
    #[test]
    fn the_light_moves_with_the_picture() {
        let spot = |x: usize, y: usize| if (x as i32 - 70).pow(2) + (y as i32 - 24).pow(2) < 49 { [1.0; 3] } else { [0.15; 3] };
        let middle = |pixels: &[u8], of: &dyn Fn(&[u8]) -> f64| {
            let most = pixels.chunks_exact(4).map(of).fold(0.0, f64::max);
            let (mut sum, mut at) = (0.0, [0.0; 2]);
            for (i, p) in pixels.chunks_exact(4).enumerate().filter(|(_, p)| of(p) > most * 0.7) {
                let share = of(p);
                (sum, at) = (sum + share, [at[0] + share * (i % W) as f64, at[1] + share * (i / W) as f64]);
            }
            (most, at.map(|at| at / sum))
        };
        let mut moved = 0;
        for spec in crate::effects::all().filter(|spec| under(spec) == Under::Moved) {
            let own = shown(&spot, &|mut node| {
                node["effects"] = json!([{ "kind": spec.name }]);
                node
            });
            let (bright, at) = middle(&own.picture, &|p| f64::from(p[1]));
            let (light, its) = middle(&own.light, &|p| (f64::from(p[1]) - f64::from(NONE) * f64::from(p[3]) / 255.0).max(0.0));
            if bright < 120.0 || light < 5.0 {
                continue;
            }
            let off = (at[0] - its[0]).hypot(at[1] - its[1]);
            assert!(off < 4.0, "{}: the picture is at {at:.0?}, its light at {its:.0?}", spec.name);
            moved += usize::from((at[0] - 70.0).hypot(at[1] - 24.0) > 6.0);
        }
        assert!(moved >= 4, "only {moved} effects moved it");
    }
}
