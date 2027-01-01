//! The colours of an HDR film. Everything is drawn in the colours of an SDR film, and only the finished picture becomes HLG: white is
//! 75% of it (203 of 1000 nits), so graphics and SDR clips look as they do in the SDR film. What an HDR clip shows beyond that, above
//! white or in colours that BT.709 does not have, is a second picture, its light: the difference to the finished SDR picture in HLG,
//! with a middle level for no difference. Whatever is painted over, faded, moved or blurred in both comes out right when they are added.

use std::sync::LazyLock;

use multiversion::multiversion;
use skia_safe::{IRect, Image};

use crate::effects::rows::{self, Bytes, Points, LANES};
use crate::video::Matrix;

/// The level of a light picture that adds nothing, and how many levels stand for all of HLG: every colour of BT.2020 fits in between.
pub const NONE: u8 = 153;
pub const GAIN: f32 = 278.0;

/// White of an SDR film, where 1 is the brightest that HLG can show.
const WHITE: f32 = 0.203;

/// Contrast, saturation, brightness and warmth, as `media::coloured` takes them.
pub type Look = [f32; 4];

type Rgb = [f32; 3];

/// Those of `rows` divide more often, and their last digit is in every film that is there already.
#[inline(always)]
fn log2(x: f32) -> f32 {
    let bits = x.to_bits() as i32;
    let whole = (bits - 0x3f35_04f3) >> 23;
    let part = f32::from_bits((bits - (whole << 23)) as u32);
    let t = (part - 1.0) / (part + 1.0);
    let square = t * t;
    whole as f32 + t * (2.885_39 + square * (0.961_798_8 + square * (0.5769 + square * 0.4342)))
}

#[inline(always)]
fn exp2(x: f32) -> f32 {
    let x = x.max(-126.0);
    // The nearest whole number stands in the last digits of this sum.
    let sum = x + 12_582_912.0;
    let rest = x - (sum - 12_582_912.0);
    let part = 1.0 + rest * (0.693_147_2 + rest * (0.240_226_5 + rest * (0.055_504_11 + rest * (0.009_618_129 + rest * 0.001_333_355_8))));
    f32::from_bits((part.to_bits() as i32).wrapping_add((sum.to_bits() as i32).wrapping_shl(23)) as u32)
}

/// For numbers above 0.
#[inline(always)]
fn power(x: f32, y: f32) -> f32 {
    exp2(log2(x) * y)
}

#[inline(always)]
fn brightness([r, g, b]: Rgb) -> f32 {
    0.2627 * r + 0.678 * g + 0.0593 * b
}

/// Light as the camera sees it to the code of HLG, and back.
#[inline(always)]
fn coded(light: f32) -> f32 {
    let bright = 0.178_832_77 * std::f32::consts::LN_2 * log2((12.0 * light - 0.284_668_92).max(0.1)) + 0.559_910_7;
    let dark = (3.0 * light).sqrt();
    if light > 1.0 / 12.0 {
        bright
    } else {
        dark
    }
}

#[inline(always)]
fn decoded(code: f32) -> f32 {
    let code = code.max(0.0);
    let bright = (exp2((code - 0.559_910_7) * (std::f32::consts::LOG2_E / 0.178_832_77)) + 0.284_668_92) * (1.0 / 12.0);
    let dark = code * code * (1.0 / 3.0);
    if code > 0.5 {
        bright
    } else {
        dark
    }
}

/// Light of a screen in BT.2020 to HLG: the step by brightness that a screen of 1000 nits makes is taken back.
#[inline(always)]
fn of_screen([r, g, b]: Rgb) -> Rgb {
    let back = power(brightness([r, g, b]).max(1e-9), -1.0 / 6.0);
    [coded(r * back), coded(g * back), coded(b * back)]
}

/// From the colours of an SDR film to HLG.
#[inline(always)]
pub(crate) fn hlg([r, g, b]: Rgb) -> Rgb {
    of_light([lit(r), lit(g), lit(b)])
}

/// The light of a level from 0 to 1, where 1 is the brightest of HLG.
#[inline(always)]
fn lit(level: f32) -> f32 {
    power(level.max(1e-4), 2.4) * WHITE
}

/// The same for the 256 levels of a picture, in half of the time.
static LIT: LazyLock<[f32; 256]> = LazyLock::new(|| std::array::from_fn(|i| lit(i as f32 / 255.0)));

#[inline(always)]
fn of_levels([r, g, b]: Rgb, lit: &[f32; 256]) -> Rgb {
    let of = |level: f32| lit[(rows::whole(level * 255.0) & 255) as usize];
    of_light([of(r), of(g), of(b)])
}

#[inline(always)]
fn of_light([r, g, b]: Rgb) -> Rgb {
    of_screen([
        0.627_404 * r + 0.329_283 * g + 0.043_313 * b,
        0.069_097 * r + 0.919_541 * g + 0.011_362 * b,
        0.016_391 * r + 0.088_013 * g + 0.895_596 * b,
    ])
}

/// The way back, with all cut off that an SDR film cannot show.
#[inline(always)]
pub(crate) fn sdr([r, g, b]: Rgb) -> Rgb {
    let (r, g, b) = (decoded(r), decoded(g), decoded(b));
    let k = power(brightness([r, g, b]).max(1e-9), 0.2) / WHITE;
    let level = |light: f32| power((light * k).max(1e-9).min(1.0), 1.0 / 2.4);
    [
        level(1.660_491 * r - 0.587_641 * g - 0.072_85 * b),
        level(-0.124_55 * r + 1.132_9 * g - 0.008_349 * b),
        level(-0.018_151 * r - 0.100_579 * g + 1.118_73 * b),
    ]
}

/// PQ, which says how bright a screen is, to HLG. What is above 1000 nits is cut off.
#[inline(always)]
fn from_pq([r, g, b]: Rgb) -> Rgb {
    let light = |code: f32| {
        let p = power(code.max(1e-4).min(1.0), 1.0 / 78.84375);
        (10.0 * power((p - 0.835_937_5).max(1e-9) / (18.851_563 - 18.6875 * p), 1.0 / 0.159_301_76)).min(1.0)
    };
    of_screen([light(r), light(g), light(b)])
}

/// The same as `media::coloured`, but between 0 and 1.
#[inline(always)]
fn coloured([r, g, b]: Rgb, [contrast, saturation, shine, warmth]: Look) -> Rgb {
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let (u, v) = ((b - y) / 1.8556, (r - y) / 1.5748);
    let curve = y * y * (3.0 - 2.0 * y);
    let y = (y + contrast * (curve - y) + 2.0 * shine * y * (1.0 - y)).clamp(0.0, 1.0);
    let warm = warmth * 20.0 / 224.0;
    let (u, v) = ((u * saturation - warm).clamp(-0.5, 0.5), (v * saturation + warm).clamp(-0.5, 0.5));
    let level = |x: f32| x.clamp(0.0, 1.0);
    [level(y + 1.5748 * v), level(y - 0.187_324 * u - 0.468_124 * v), level(y + 1.8556 * u)]
}

/// The rows of a frame in 4:4:4 of 10 bits.
fn lines(frame: &[u8], (w, h): (usize, usize), y: usize) -> [&[u8]; 3] {
    [0, 1, 2].map(|i| &frame[(i * h + y) * w * 2..][..w * 2])
}

/// A frame of an HDR clip, in 4:4:4 of 10 bits, as an SDR film can show it.
pub fn picture(frame: &[u8], size: (usize, usize), matrix: Matrix, look: Option<Look>) -> Option<Image> {
    rows::written([size.0 as i32, size.1 as i32], false, |y, row| {
        read(row, lines(frame, size, y), matrix == Matrix::Pq);
        shown(row, look);
    })
}

/// The same, and its light.
pub fn split(frame: &[u8], size: (usize, usize), matrix: Matrix, look: Option<Look>) -> Option<[Image; 2]> {
    let picture = picture(frame, size, matrix, look)?;
    let below = Bytes::of(&picture)?;
    let mut own = Points::row(below.width);
    // The light has fewer levels than the clip, and a sky would show that.
    let light = rows::written([below.width, below.height], true, |y, row| {
        read(row, lines(frame, size, y), matrix == Matrix::Pq);
        below.points(y, &mut own);
        left(row, &own, look, &LIT);
    })?;
    Some([picture, light])
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn read(row: &mut [Points], lines: [&[u8]; 3], is_pq: bool) {
    for (block, points) in row.iter_mut().enumerate() {
        let mut yuv = [[0.0f32; LANES]; 3];
        for (to, line) in yuv.iter_mut().zip(lines) {
            let mut bytes = [0; LANES * 2];
            let from = &line[block * LANES * 2..];
            let count = from.len().min(LANES * 2);
            bytes[..count].copy_from_slice(&from[..count]);
            for i in 0..LANES {
                to[i] = u16::from_le_bytes([bytes[i * 2], bytes[i * 2 + 1]]) as i32 as f32;
            }
        }
        for i in 0..LANES {
            let (y, u, v) = ((yuv[0][i] - 64.0) / 876.0, (yuv[1][i] - 512.0) / 896.0, (yuv[2][i] - 512.0) / 896.0);
            (points.r[i], points.g[i], points.b[i]) = (y + 1.4746 * v, y - 0.164_553 * u - 0.571_353 * v, y + 1.8814 * u);
            points.a[i] = 1.0;
        }
        if is_pq {
            for i in 0..LANES {
                [points.r[i], points.g[i], points.b[i]] = from_pq([points.r[i], points.g[i], points.b[i]]);
            }
        }
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn shown(row: &mut [Points], look: Option<Look>) {
    Points::change(row, |[r, g, b, a]| {
        let [r, g, b] = sdr([r, g, b]);
        [r, g, b, a]
    });
    if let Some(look) = look {
        Points::change(row, |[r, g, b, a]| {
            let [r, g, b] = coloured([r, g, b], look);
            [r, g, b, a]
        });
    }
}

/// What the clip has beyond its picture `own`. A look changes only the picture: the rest stays what it was.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn left(row: &mut [Points], own: &[Points], look: Option<Look>, lit: &[f32; 256]) {
    if let Some(look) = look {
        Points::change(row, |[r, g, b, a]| {
            let plain = sdr([r, g, b]);
            let ([pr, pg, pb], [lr, lg, lb]) = (hlg(plain), hlg(coloured(plain, look)));
            [r + lr - pr, g + lg - pg, b + lb - pb, a]
        });
    }
    Points::change_pair(row, own, [] as [&[f32]; 0], |[r, g, b, a], [or, og, ob, _], _| {
        let [or, og, ob] = of_levels([or, og, ob], lit);
        let level = |rest: f32| ((NONE as f32 + GAIN * rest) / 255.0).clamp(0.0, 1.0);
        [level(r - or), level(g - og), level(b - ob), a]
    });
}

/// Writes an even box of the finished picture, with its light if there is any, as 4:2:0 of 10 bits in HLG and BT.2020. Both are
/// premultiplied BGRA of `w` pixels a row, over black.
pub fn join(picture: &[u8], light: Option<&[u8]>, out: &mut [u8], w: usize, h: usize, r: IRect) {
    let (left, wide) = (r.left as usize, r.width() as usize);
    let mut rows = [Points::row(wide as i32), Points::row(wide as i32)];
    let mut more = Points::row(wide as i32);
    let (lights, colours) = out.split_at_mut(w * h * 2);
    let (us, vs) = colours.split_at_mut(w * h / 2);
    for y in (r.top as usize..r.bottom as usize).step_by(2) {
        for (i, row) in rows.iter_mut().enumerate() {
            let at = (y + i) * w + left;
            rows::split(&picture[at * 4..][..wide * 4], row);
            finish(row, &LIT);
            if let Some(light) = light {
                rows::split(&light[at * 4..][..wide * 4], &mut more);
                add(row, &more);
            }
            luma(row, &mut lights[at * 2..][..wide * 2]);
        }
        let at = y / 2 * w + left;
        chroma([&rows[0], &rows[1]], &mut us[at..][..wide], &mut vs[at..][..wide]);
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn finish(row: &mut [Points], lit: &[f32; 256]) {
    Points::change(row, |[r, g, b, _]| {
        let top = r.max(g).max(b);
        let [r, g, b] = of_levels([r, g, b], lit);
        // The brightest colour goes along: only so much light can belong to it.
        [r, g, b, top]
    });
}

/// Where an effect or a layer made the picture dark, its light has to go as well, although nobody told it. All colours of BT.2020 lie
/// within these limits.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn add(row: &mut [Points], light: &[Points]) {
    Points::change_pair(row, light, [] as [&[f32]; 0], |[r, g, b, top], [lr, lg, lb, la], _| {
        let (least, most) = (-0.6 * top - 0.003, 0.45 * top + 0.003);
        let none = la * NONE as f32;
        let rest = |level: f32| ((level * 255.0 - none) / GAIN).max(least).min(most);
        [r + rest(lr), g + rest(lg), b + rest(lb), top]
    });
}

#[inline(always)]
fn level(x: f32) -> u32 {
    rows::whole(x.clamp(4.0, 1019.0))
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn luma(row: &[Points], to: &mut [u8]) {
    for (points, to) in row.iter().zip(to.chunks_mut(LANES * 2)) {
        let mut bytes = [0; LANES * 2];
        for i in 0..LANES {
            let y = level(brightness([points.r[i], points.g[i], points.b[i]]) * 876.0 + 64.0);
            (bytes[i * 2], bytes[i * 2 + 1]) = (y as u8, (y >> 8) as u8);
        }
        to.copy_from_slice(&bytes[..to.len()]);
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn chroma([above, below]: [&[Points]; 2], us: &mut [u8], vs: &mut [u8]) {
    for (((above, below), us), vs) in above.iter().zip(below).zip(us.chunks_mut(LANES)).zip(vs.chunks_mut(LANES)) {
        let mut both = [[0; LANES]; 2];
        for i in 0..LANES / 2 {
            let mean = |a: &[f32; LANES], b: &[f32; LANES]| (a[i * 2] + a[i * 2 + 1] + b[i * 2] + b[i * 2 + 1]) / 4.0;
            let (r, g, b) = (mean(&above.r, &below.r), mean(&above.g, &below.g), mean(&above.b, &below.b));
            let y = brightness([r, g, b]);
            let (u, v) = (level((b - y) / 1.8814 * 896.0 + 512.0), level((r - y) / 1.4746 * 896.0 + 512.0));
            (both[0][i * 2], both[0][i * 2 + 1]) = (u as u8, (u >> 8) as u8);
            (both[1][i * 2], both[1][i * 2 + 1]) = (v as u8, (v >> 8) as u8);
        }
        us.copy_from_slice(&both[0][..us.len()]);
        vs.copy_from_slice(&both[1][..vs.len()]);
    }
}
