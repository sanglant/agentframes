//! Effects: what changes the finished picture of a layer. One table describes each of them, for the engine, the checks, the
//! guide and the editor alike, so a new effect is one entry in one of the files of this folder.

mod blur;
mod color;
mod confetti;
mod distort;
mod drawn;
mod glitch;
pub(crate) mod light;
pub(crate) mod motion;
mod noise;
pub(crate) mod rows;
mod screen;
mod transform;

pub use transform::{scaled, window};

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

use serde::Serialize;
use serde_json::{json, Value};
use skia_safe::runtime_effect::RuntimeShaderBuilder;
use skia_safe::{
    surfaces, Color, Color4f, FilterMode, Image, Matrix, MipmapMode, Paint, Rect, RuntimeEffect, SamplingOptions, Shader, TileMode,
};

/// One value that an effect or a transition takes.
pub struct Param {
    pub name: &'static str,
    pub takes: Takes,
    /// `px` for pixels of the film, `°`, `×`, `s`, `WHOLE`, or nothing for a share or a plain number.
    pub unit: &'static str,
    pub about: &'static str,
}

/// The unit of a number that counts something.
pub const WHOLE: &str = "whole";

/// What a value can be. The first number, colour or word is the usual one.
#[derive(Clone, Copy)]
pub enum Takes {
    Number {
        usual: f32,
        least: f32,
        most: f32,
    },
    /// A colour as `#rrggbb`. In the film it may be the name of one of the template. The name of such a value ends with `color`.
    Color(&'static str),
    Choice(&'static [&'static str]),
    Switch(bool),
}

pub const fn number(name: &'static str, [usual, least, most]: [f32; 3], unit: &'static str, about: &'static str) -> Param {
    Param { name, takes: Takes::Number { usual, least, most }, unit, about }
}

pub const fn color(name: &'static str, usual: &'static str, about: &'static str) -> Param {
    Param { name, takes: Takes::Color(usual), unit: "", about }
}

pub const fn choice(name: &'static str, words: &'static [&'static str], about: &'static str) -> Param {
    Param { name, takes: Takes::Choice(words), unit: "", about }
}

pub const fn switch(name: &'static str, usual: bool, about: &'static str) -> Param {
    Param { name, takes: Takes::Switch(usual), unit: "", about }
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Section {
    Color,
    Blur,
    Transform,
    Distort,
    Noise,
    Motion,
    Style,
}

pub struct Spec {
    pub name: &'static str,
    pub section: Section,
    /// One short sentence: what is seen.
    pub about: &'static str,
    pub params: &'static [Param],
    /// How far outside of the layer's own picture it paints, in pixels of the film, for an element of this width and height.
    pub reach: fn(&Given, [f32; 2]) -> f32,
    /// Whether the picture differs from frame to frame although no value does.
    pub moves: fn(&Given) -> bool,
    /// The changed picture, of the same size. `None` leaves the layer as it is.
    pub run: fn(&Image, &Field, &Given) -> Option<Image>,
}

pub fn none(_: &Given, _: [f32; 2]) -> f32 {
    0.0
}

pub fn never(_: &Given) -> bool {
    false
}

/// Every effect, by section.
pub fn all() -> impl Iterator<Item = &'static Spec> {
    [
        color::EFFECTS,
        blur::EFFECTS,
        transform::EFFECTS,
        distort::EFFECTS,
        noise::EFFECTS,
        motion::EFFECTS,
        glitch::EFFECTS,
        confetti::EFFECTS,
        screen::EFFECTS,
        drawn::EFFECTS,
    ]
    .into_iter()
    .flatten()
}

pub fn named(name: &str) -> Option<&'static Spec> {
    all().find(|spec| spec.name == name)
}

/// Whether an effect paints something of its own, so that an empty element shows it too.
pub fn paints_alone(name: &str) -> bool {
    confetti::EFFECTS.iter().any(|spec| spec.name == name)
}

/// The values of one moment: those of the film, and the usual ones for the rest.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Given {
    numbers: BTreeMap<&'static str, f32>,
    words: BTreeMap<&'static str, String>,
}

impl Given {
    /// `numbers` and `words` have been checked before: a number is brought into its limits, an unknown name is left out.
    pub fn new<'a>(
        params: &'static [Param],
        numbers: impl Fn(&str) -> Option<f32>,
        words: impl Fn(&str) -> Option<&'a str>,
        switches: impl Fn(&str) -> Option<bool>,
    ) -> Given {
        let mut given = Given::default();
        for param in params {
            match param.takes {
                Takes::Number { usual, least, most } => {
                    given.numbers.insert(param.name, numbers(param.name).unwrap_or(usual).clamp(least, most));
                }
                Takes::Switch(usual) => {
                    given.numbers.insert(param.name, f32::from(u8::from(switches(param.name).unwrap_or(usual))));
                }
                Takes::Color(usual) => {
                    given.words.insert(param.name, words(param.name).unwrap_or(usual).into());
                }
                Takes::Choice(known) => {
                    given.words.insert(param.name, words(param.name).unwrap_or(known[0]).into());
                }
            }
        }
        given
    }

    /// All values as they usually are.
    pub fn usual(params: &'static [Param]) -> Given {
        Given::new(params, |_| None, |_| None, |_| None)
    }

    pub fn with(mut self, name: &'static str, number: f32) -> Given {
        self.numbers.insert(name, number);
        self
    }

    pub fn with_word(mut self, name: &'static str, word: &str) -> Given {
        self.words.insert(name, word.into());
        self
    }

    /// A number that the effect has listed.
    pub fn n(&self, name: &str) -> f32 {
        self.numbers[name]
    }

    pub fn on(&self, name: &str) -> bool {
        self.numbers[name] != 0.0
    }

    pub fn is(&self, name: &str, word: &str) -> bool {
        self.words[name] == word
    }

    pub fn word(&self, name: &str) -> &str {
        &self.words[name]
    }

    pub fn color(&self, name: &str) -> Color {
        crate::color::parse(&self.words[name]).unwrap_or(Color::MAGENTA)
    }

    /// A colour for a uniform of the type `float4`, not multiplied by its opacity.
    pub fn rgba(&self, name: &str) -> [f32; 4] {
        let Color4f { r, g, b, a } = self.color(name).into();
        [r, g, b, a]
    }
}

/// Where the picture of a layer lies. All of it is in pixels of the picture, which has `k` of them for one of the film: a
/// distance that an effect takes has to be multiplied by `k`, or a film would look different in 4K.
#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub k: f32,
    /// The box of the element. The picture is larger where something sticks out, or where an effect reaches.
    pub own: Rect,
    /// Seconds of the scene, and the number of the frame.
    pub t: f64,
    pub frame: u32,
}

impl Field {
    /// A point given in shares of the element's box.
    pub fn at(&self, x: f32, y: f32) -> [f32; 2] {
        [self.own.left + self.own.width() * x, self.own.top + self.own.height() * y]
    }
}

/// Paints a picture of the size of `image`.
pub fn paint(image: &Image, work: impl FnOnce(&skia_safe::Canvas)) -> Option<Image> {
    let mut surface = surfaces::raster_n32_premul((image.width(), image.height()))?;
    work(surface.canvas());
    Some(surface.image_snapshot())
}

/// Runs a shader over a picture. It reads the picture as `uniform shader image`, where nothing lies outside of its edges, and
/// gets the numbers as uniforms. Colours come and go multiplied by their opacity; points are pixels of the picture.
///
/// `source` is compiled once for each thread. One with a mistake in it is a mistake of the program, so it panics.
pub fn shade(image: &Image, source: &'static str, uniforms: &[(&str, &[f32])]) -> Option<Image> {
    shade_with(image, &[("image", image)], source, uniforms)
}

/// As `shade`, with other pictures than the one that gives the size.
pub fn shade_with(size: &Image, images: &[(&str, &Image)], source: &'static str, uniforms: &[(&str, &[f32])]) -> Option<Image> {
    let mut whole = Paint::default();
    whole.set_shader(shader_of(images, source, uniforms)?);
    paint(size, |canvas| {
        canvas.draw_paint(&whole);
    })
}

/// The shader alone, for what is smooth enough to be painted smaller than it is shown.
pub fn shader_of(images: &[(&str, &Image)], source: &'static str, uniforms: &[(&str, &[f32])]) -> Option<Shader> {
    let mut builder = RuntimeShaderBuilder::new(compiled(source));
    for (name, numbers) in uniforms {
        builder.set_uniform_float(name, numbers).unwrap_or_else(|_| panic!("the shader has no uniform `{name}` of this size:\n{source}"));
    }
    for (name, image) in images {
        let smooth = SamplingOptions::new(FilterMode::Linear, MipmapMode::None);
        let shader = image.to_shader((TileMode::Decal, TileMode::Decal), smooth, None)?;
        builder.set_child(name, Some(shader.into())).unwrap_or_else(|_| panic!("the shader reads no picture `{name}`:\n{source}"));
    }
    builder.make_shader(&Matrix::default())
}

fn compiled(source: &'static str) -> RuntimeEffect {
    thread_local!(static KNOWN: RefCell<HashMap<*const u8, RuntimeEffect>> = RefCell::default());
    let make = || RuntimeEffect::make_for_shader(source, None).unwrap_or_else(|e| panic!("{e}\n{source}"));
    KNOWN.with_borrow_mut(|known| known.entry(source.as_ptr()).or_insert_with(make).clone())
}

/// What the table says, as JSON for the editor and for agents.
pub fn told() -> Value {
    json!(all()
        .map(|spec| json!({ "name": spec.name, "section": spec.section, "about": spec.about, "params": told_params(spec.params) }))
        .collect::<Vec<_>>())
}

pub fn told_params(params: &[Param]) -> Vec<Value> {
    // As it was written, and not as the nearest number of twice the length.
    let plain =
        |n: f32| if n.fract() == 0.0 && n.abs() < 1e9 { json!(n as i64) } else { json!(n.to_string().parse::<f64>().unwrap_or_default()) };
    let one = |param: &Param| {
        let mut told = match param.takes {
            Takes::Number { usual, least, most } => {
                json!({ "takes": "number", "usual": plain(usual), "least": plain(least), "most": plain(most) })
            }
            Takes::Color(usual) => json!({ "takes": "color", "usual": usual }),
            Takes::Choice(words) => json!({ "takes": "choice", "usual": words[0], "words": words }),
            Takes::Switch(usual) => json!({ "takes": "switch", "usual": usual }),
        };
        (told["name"], told["unit"], told["about"]) = (json!(param.name), json!(param.unit), json!(param.about));
        if param.unit == WHOLE {
            (told["unit"], told["whole"]) = (json!(""), json!(true));
        }
        told
    };
    params.iter().map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Holds for every effect that is ever added.
    #[test]
    fn every_effect_is_whole() {
        let mut names = Vec::new();
        let mut surface = surfaces::raster_n32_premul((96, 64)).unwrap();
        surface
            .canvas()
            .clear(Color::TRANSPARENT)
            .draw_rect(Rect::from_xywh(16.0, 12.0, 64.0, 40.0), &Paint::new(Color4f::new(0.8, 0.4, 0.2, 1.0), None));
        let image = surface.image_snapshot();
        for spec in all() {
            assert!(!names.contains(&spec.name) && spec.name.chars().all(|c| c.is_ascii_lowercase() || c == '-'), "{}", spec.name);
            names.push(spec.name);
            assert!(spec.about.ends_with('.') && spec.about.len() < 90, "{}: `about` is one short sentence", spec.name);
            check_params(spec.name, spec.params);
            let given = Given::usual(spec.params);
            assert!((spec.reach)(&given, [64.0, 40.0]) >= 0.0);
            for k in [1.0, 2.0] {
                let field = Field { k, own: Rect::from_xywh(16.0, 12.0, 64.0, 40.0), t: 0.5, frame: 15 };
                let done = (spec.run)(&image, &field, &given).unwrap_or_else(|| panic!("{} does nothing as it usually is", spec.name));
                assert_eq!((done.width(), done.height()), (96, 64), "{}", spec.name);
            }
        }
    }

    pub fn check_params(of: &str, params: &[Param]) {
        for (i, param) in params.iter().enumerate() {
            let name = param.name;
            assert!(!params[..i].iter().any(|other| other.name == name), "{of}: `{name}` is there twice");
            assert!(name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'), "{of}: `{name}`");
            assert!(!["id", "kind", "on"].contains(&name), "{of}: `{name}` means something else already");
            assert!(!param.about.is_empty() && !param.about.ends_with('.'), "{of}: `{name}` needs a few words about it");
            match param.takes {
                Takes::Number { usual, least, most } => assert!(least <= usual && usual <= most && least < most, "{of}: `{name}`"),
                Takes::Color(usual) => assert!(crate::color::parse(usual).is_ok() && name.ends_with("color"), "{of}: `{name}`"),
                Takes::Choice(words) => assert!(words.len() > 1, "{of}: `{name}`"),
                Takes::Switch(_) => {}
            }
        }
    }
}
