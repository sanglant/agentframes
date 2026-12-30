//! Transitions that mix two finished pictures with a shader. One table describes each of them, as in `effects`.
//! Those that only move or fade layers are in `project::transition`.

mod bend;
mod edge;
mod light;
mod space;

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::{json, Value};
use skia_safe::runtime_effect::RuntimeShaderBuilder;
use skia_safe::{images, surfaces, AlphaType, ColorType, Data, FilterMode, Image, ImageInfo, Matrix, MipmapMode, Paint};
use skia_safe::{RuntimeEffect, SamplingOptions, Shader, TileMode};

use crate::effects::rows::{line, readable, taken, written, Beyond, Bytes, Coarse, Points};
use crate::effects::{number, told_params, Field, Given, Param};

pub struct Spec {
    pub name: &'static str,
    /// One short sentence: what is seen.
    pub about: &'static str,
    /// Seconds it takes unless the film says otherwise.
    pub length: f64,
    pub params: &'static [Param],
    /// The picture at `share` of the way from `before` (0) to `after` (1). Both have the same size, and `field.own` is all of
    /// it. At 0 and at 1 it must be exactly the one or the other. The ease has been applied; it can overshoot.
    pub run: fn(before: &Image, after: &Image, share: f32, &Field, &Given) -> Option<Image>,
}

pub const PASSAGES: &[Spec] = &[
    edge::IRIS,
    edge::CLOCK,
    edge::BLINDS,
    edge::DISSOLVE,
    edge::BURN,
    space::ZOOM,
    space::WHIP,
    space::COVER,
    space::FLIP,
    space::CUBE,
    space::PAGE,
    light::BLUR,
    light::FLASH,
    light::DIP,
    light::LIGHT_LEAK,
    bend::RIPPLE,
    bend::SWIRL,
    bend::WARP,
    bend::GLITCH,
    bend::PIXELATE,
];

pub fn named(name: &str) -> Option<&'static Spec> {
    PASSAGES.iter().find(|spec| spec.name == name)
}

/// What a transition of this name takes.
pub fn params(name: &str) -> &'static [Param] {
    named(name).map_or(&[], |spec| spec.params)
}

/// What the table says, as JSON for the editor and for agents.
pub fn told() -> Value {
    let one = |spec: &Spec| json!({ "name": spec.name, "about": spec.about, "length": spec.length, "params": told_params(spec.params) });
    json!(PASSAGES.iter().map(one).collect::<Vec<_>>())
}

const X: Param = number("x", [0.5, 0.0, 1.0], "", "its middle, as a share of the width");
const Y: Param = number("y", [0.5, 0.0, 1.0], "", "its middle, as a share of the height");
const DIRECTIONS: &[&str] = &["left", "right", "up", "down"];

/// Where the `direction` of a transition points.
fn way(given: &Given) -> [f32; 2] {
    let of = |word: &str| f32::from(u8::from(given.is("direction", word)));
    [of("right") - of("left"), of("down") - of("up")]
}

/// The picture itself at and beyond the ends, for those that cannot go further.
fn end(before: &Image, after: &Image, share: f32) -> Option<Image> {
    (share <= 0.0).then(|| before.clone()).or_else(|| (share >= 1.0).then(|| after.clone()))
}

/// The same for those that have a picture beyond the ends too.
fn rest(before: &Image, after: &Image, share: f32) -> Option<Image> {
    (share == 0.0).then(|| before.clone()).or_else(|| (share == 1.0).then(|| after.clone()))
}

/// From 0 to 1 between two values, without a jump in speed.
fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let x = ((x - from) / (to - from)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// 0 at both ends and 1 in the middle.
fn hill(share: f32) -> f32 {
    (share.clamp(0.0, 1.0) * std::f32::consts::PI).sin()
}

fn size(image: &Image) -> [f32; 2] {
    [image.width() as f32, image.height() as f32]
}

/// How far the corner that is farthest from `middle` lies from it.
fn corner(image: &Image, middle: [f32; 2]) -> f32 {
    let [w, h] = size(image);
    middle[0].max(w - middle[0]).hypot(middle[1].max(h - middle[1]))
}

fn linear() -> SamplingOptions {
    SamplingOptions::new(FilterMode::Linear, MipmapMode::None)
}

/// The picture for a shader or a paint. Its edges go on outside of it. Skia reads it in a fifth of the time that
/// `TileMode::Mirror` takes, so a shader that looks far beyond an edge mirrors its points itself.
fn seen(image: &Image) -> Option<Shader> {
    image.to_shader((TileMode::Clamp, TileMode::Clamp), linear(), None)
}

/// As `effects::shade_with`, which paints only pictures of one kind and one size, and shows nothing outside of their edges.
/// The noise comes along if the shader reads it.
fn shader_of(children: &[(&str, &Shader)], source: &'static str, uniforms: &[(&str, &[f32])]) -> Option<Shader> {
    thread_local!(static KNOWN: RefCell<HashMap<*const u8, RuntimeEffect>> = RefCell::default());
    let make = || RuntimeEffect::make_for_shader(source, None).unwrap_or_else(|e| panic!("{e}\n{source}"));
    let effect = KNOWN.with_borrow_mut(|known| known.entry(source.as_ptr()).or_insert_with(make).clone());
    let mut builder = RuntimeShaderBuilder::new(effect);
    for (name, numbers) in uniforms {
        builder.set_uniform_float(name, numbers).unwrap_or_else(|_| panic!("the shader has no uniform `{name}` of this size:\n{source}"));
    }
    for (name, child) in children {
        builder.set_child(name, Some((*child).clone().into())).unwrap_or_else(|_| panic!("the shader reads no `{name}`:\n{source}"));
    }
    if source.contains("uniform shader noise") {
        let shader = noise().to_shader((TileMode::Repeat, TileMode::Repeat), linear(), None)?;
        builder.set_child("noise", Some(shader.into())).ok()?;
    }
    builder.make_shader(&Matrix::default())
}

fn painted(size: [f32; 2], shader: Shader) -> Option<Image> {
    painted_as(ColorType::N32, size, &Matrix::default(), shader)
}

/// In `RGBAF32` a picture can hold numbers below 0 and above 1.
fn painted_as(kind: ColorType, size: [f32; 2], place: &Matrix, shader: Shader) -> Option<Image> {
    let [w, h] = size.map(|side| side.ceil().max(1.0) as i32);
    let mut surface = surfaces::raster(&ImageInfo::new((w, h), kind, AlphaType::Premul, None), None, None)?;
    surface.canvas().concat(place).draw_paint(Paint::default().set_shader(shader));
    Some(surface.image_snapshot())
}

/// Both pictures, ready to be read by rows, and room for a row of the second one.
struct Both<'a> {
    old: Bytes<'a>,
    new: Bytes<'a>,
    second: Vec<Points>,
}

impl Both<'_> {
    /// The new picture row by row. `work` puts it into its first row, with the help of the second one.
    fn joined(before: &Image, after: &Image, mut work: impl FnMut(usize, &mut [Points], &mut Both)) -> Option<Image> {
        let (old, new) = (readable(before)?, readable(after)?);
        let mut both = Both { old: Bytes::of(&old)?, new: Bytes::of(&new)?, second: Points::row(before.width()) };
        written([before.width(), before.height()], false, |y, row| work(y, row, &mut both))
    }
}

/// Four numbers that change slowly over the picture, worked out for one point in `by` times `by` and read in between.
struct Slow {
    parts: [Coarse; 4],
    lines: [Vec<f32>; 4],
}

impl Slow {
    fn row(&mut self, y: usize) -> [&[f32]; 4] {
        self.parts.iter_mut().zip(&mut self.lines).for_each(|(part, line)| part.row(y, line));
        self.lines.each_ref().map(|line| line.as_slice())
    }
}

fn coarse(of: &Image, by: f32, source: &'static str, uniforms: &[(&str, &[f32])]) -> Option<Slow> {
    let by = by.max(1.0);
    // One more point on every side, to read from up to the edge.
    let mut place = Matrix::translate((1.0, 1.0));
    place.pre_scale((1.0 / by, 1.0 / by), None);
    let points = painted_as(ColorType::RGBAF32, size(of).map(|side| (side / by).ceil() + 2.0), &place, shader_of(&[], source, uniforms)?)?;
    let pixels = points.peek_pixels()?;
    let numbers: Vec<f32> = pixels.bytes()?.as_chunks::<4>().0.iter().map(|bytes| f32::from_ne_bytes(*bytes)).collect();
    let part = |i: usize| {
        let own = numbers.iter().skip(i).step_by(4).copied().collect();
        Coarse::new(own, points.width() as usize, by, -0.5 * by - 0.5, of.width() as usize)
    };
    Some(Slow { parts: [part(0), part(1), part(2), part(3)], lines: [(); 4].map(|_| line(of.width())) })
}

/// Every point read once from its place in the picture.
fn resized(image: &Image, to: [i32; 2]) -> Option<Image> {
    let image = readable(image)?;
    let mut from = Stretched::new(&image, to)?;
    written(to, false, |y, row| from.row(y, row))
}

/// A picture that is read row by row as if it had another size.
struct Stretched<'a> {
    from: Bytes<'a>,
    places: [Vec<f32>; 2],
    step: f32,
}

impl<'a> Stretched<'a> {
    fn new(image: &'a Image, to: [i32; 2]) -> Option<Stretched<'a>> {
        let steps = [image.width() as f32 / to[0] as f32, image.height() as f32 / to[1] as f32];
        let mut places = [line(to[0]), line(to[0])];
        places[0].iter_mut().enumerate().for_each(|(x, place)| *place = (x as f32 + 0.5) * steps[0]);
        Some(Stretched { from: Bytes::of(image)?, places, step: steps[1] })
    }

    fn row(&mut self, y: usize, row: &mut [Points]) {
        self.places[1].fill((y as f32 + 0.5) * self.step);
        taken(row, &self.from, Beyond::Edge, [&self.places[0], &self.places[1]]);
    }
}

/// A copy that is `by` times smaller. Every step halves at most, so that no point is left out.
fn shrunk(image: &Image, by: f32) -> Option<Image> {
    let to = size(image).map(|side| (side / by).ceil().max(1.0) as i32);
    let mut now = image.clone();
    while [now.width(), now.height()] != to {
        let next = [to[0].max((now.width() + 1) / 2), to[1].max((now.height() + 1) / 2)];
        now = resized(&now, next)?;
    }
    Some(now)
}

/// Chance that falls the same way at every render.
struct Dice(u32);

impl Dice {
    fn new(seed: u32) -> Self {
        Dice(seed.wrapping_add(1).wrapping_mul(0x9e37_79b9) | 1)
    }

    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0.wrapping_mul(0x2545_f491)
    }

    /// From 0 to below 1.
    fn roll(&mut self) -> f32 {
        (self.next() >> 8) as f32 / (1 << 24) as f32
    }
}

/// Three even random numbers for each of 256 x 256 cells.
fn noise() -> &'static Image {
    static NOISE: OnceLock<Image> = OnceLock::new();
    NOISE.get_or_init(|| {
        let mut dice = Dice::new(0);
        let bytes: Vec<u8> = (0..256 * 256).flat_map(|_| (dice.next() | 0xff00_0000).to_le_bytes()).collect();
        let info = ImageInfo::new_n32((256, 256), AlphaType::Opaque, None);
        images::raster_from_data(&info, Data::new_copy(&bytes), 256 * 4).expect("a picture of this size")
    })
}

/// `cells` is smooth noise with one value for every whole number, `clouds` three layers of it, spread evenly over 0 to 1.
macro_rules! noises {
    () => {
        "
        uniform shader noise;
        float3 cells(float2 p) {
            float2 at = floor(p);
            float2 on = p - at;
            return noise.eval(at + on * on * (3 - 2 * on) + 0.5).rgb;
        }
        float3 clouds(float2 p) {
            float3 sum = cells(p) * 0.55;
            p = float2(p.x * 1.7 - p.y * 1.1, p.x * 1.1 + p.y * 1.7) + 37.3;
            sum += cells(p) * 0.29;
            p = float2(p.x * 1.7 - p.y * 1.1, p.x * 1.1 + p.y * 1.7) + 71.9;
            sum += cells(p) * 0.16;
            return smoothstep(0.2, 0.8, sum);
        }"
    };
}

/// Falls to 0 towards the edge of the picture, so that nothing beyond it moves in.
macro_rules! pinned {
    () => {
        "
        uniform float2 size;
        float pinned(float2 p, float reach) {
            float2 near = clamp(min(p, size - p) / reach, 0, 1);
            return near.x * near.y;
        }"
    };
}

use {noises, pinned};

#[cfg(test)]
mod tests {
    use skia_safe::{surfaces, Color, Rect};

    use super::*;

    fn picture(corner: Color, rest: Color) -> Image {
        let mut surface = surfaces::raster_n32_premul((96, 54)).unwrap();
        surface.canvas().clear(rest).draw_rect(Rect::from_wh(30.0, 20.0), skia_safe::Paint::default().set_color(corner));
        surface.image_snapshot()
    }

    fn pixels(image: &Image) -> Vec<u8> {
        image.peek_pixels().unwrap().bytes().unwrap().to_vec()
    }

    /// Holds for every transition that is ever added.
    #[test]
    fn every_transition_starts_and_ends_with_the_pictures_themselves() {
        let (before, after) = (picture(Color::RED, Color::from_rgb(20, 40, 60)), picture(Color::GREEN, Color::from_rgb(240, 230, 200)));
        let mut names = Vec::new();
        for spec in PASSAGES {
            assert!(!names.contains(&spec.name) && spec.name.chars().all(|c| c.is_ascii_lowercase() || c == '-'), "{}", spec.name);
            names.push(spec.name);
            assert!(spec.about.ends_with('.') && spec.about.len() < 90 && spec.length > 0.0, "{}", spec.name);
            let given = Given::usual(spec.params);
            for k in [1.0, 2.0] {
                let field = Field { k, own: Rect::from_wh(96.0, 54.0), t: 0.5, frame: 15 };
                let at =
                    |share: f32| (spec.run)(&before, &after, share, &field, &given).unwrap_or_else(|| panic!("{}: nothing", spec.name));
                let near = |a: &Image, b: &Image| pixels(a).iter().zip(pixels(b)).all(|(a, b)| a.abs_diff(b) <= 1);
                assert!(near(&at(0.0), &before), "{}: it does not start with the picture before", spec.name);
                assert!(near(&at(1.0), &after), "{}: it does not end with the picture after", spec.name);
                let middle = at(0.5);
                assert!(!near(&middle, &before) && !near(&middle, &after), "{}: nothing happens on the way", spec.name);
                // An ease such as `backOut` goes past both ends.
                for share in [-0.1, 1.1] {
                    at(share);
                }
            }
        }
    }
}
