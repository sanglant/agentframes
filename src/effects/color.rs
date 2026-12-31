//! Effects that change only the colour of each point.
#![allow(deprecated)] // gradient_shader

use super::rows::{each_row, line, readable, smooth, softened, whole, Bytes, Coarse, Points, LANES};
use super::{choice, color, never, none, number, paint, switch, Field, Given, Section, Spec};
use multiversion::multiversion;
use skia_safe::{gradient_shader, BlendMode, Color, Image, Paint, Point, TileMode};

pub const EFFECTS: &[Spec] = &[
    Spec {
        name: "brightness",
        section: Section::Color,
        about: "Makes everything brighter or darker by the same factor.",
        params: &[number("amount", [1.3, 0.0, 5.0], "×", "1 changes nothing, 0 is black")],
        reach: none,
        moves: never,
        run: |image, _, given| {
            let amount = given.n("amount");
            mixed(image, [[amount, 0.0, 0.0, 0.0], [0.0, amount, 0.0, 0.0], [0.0, 0.0, amount, 0.0]])
        },
    },
    Spec {
        name: "contrast",
        section: Section::Color,
        about: "Moves light and dark further apart, or closer together.",
        params: &[
            number("amount", [1.4, 0.0, 4.0], "×", "1 changes nothing, 0 is one flat grey"),
            number("pivot", [0.5, 0.05, 0.95], "", "the brightness that stays as it is"),
            switch("soft", true, "keeps detail in the brightest and darkest parts instead of cutting it off"),
        ],
        reach: none,
        moves: never,
        run: |image, _, given| {
            let curve = |x| contrasted(x, given.n("amount"), given.n("pivot"), given.on("soft"));
            graded(image, SAME, [curve; 3], SAME, 1.0)
        },
    },
    Spec {
        name: "color-correction",
        section: Section::Color,
        about: "Corrects light and colour in one step.",
        params: &[
            number("exposure", [0.0, -10.0, 10.0], "", "in stops: 1 is twice the light, -1 half of it"),
            number("contrast", [1.0, 0.0, 4.0], "×", "1 changes nothing"),
            number("saturation", [1.0, 0.0, 4.0], "×", "1 changes nothing, 0 is without colour"),
            number("temperature", [0.0, -1.0, 1.0], "", "warmer above 0, cooler below"),
            number("tint", [0.0, -1.0, 1.0], "", "towards magenta above 0, towards green below"),
        ],
        reach: none,
        moves: never,
        run: |image, _, given| {
            let gains = daylight_gains(given.n("temperature"), given.n("tint"));
            let exposed = |x| lit(x, given.n("exposure").exp2(), true);
            let curve = |gain| move |x| contrasted(lit(exposed(x), gain, false).min(1.0), given.n("contrast"), 0.5, true);
            graded(image, SAME, gains.map(curve), saturated(given.n("saturation")), 1.0)
        },
    },
    Spec {
        name: "color-key",
        section: Section::Color,
        about: "Makes one colour see-through, such as a green screen.",
        params: &[
            color("key_color", "#00b140", "of the screen, picked from the picture; black or white work too"),
            number("tolerance", [0.3, 0.0, 1.0], "", "how far from this colour a point may be and still disappear"),
            number("softness", [0.4, 0.0, 1.0], "", "how gradually it comes back after that; more for hair and smoke"),
            number("spill", [1.0, 0.0, 1.0], "", "how much of the light of the screen is taken off what stays"),
            switch("mask", false, "shows in white what stays, to check the key"),
        ],
        reach: none,
        moves: never,
        run: color_key,
    },
    Spec {
        name: "curves",
        section: Section::Color,
        about: "Bends the brightness of dark, middle and bright parts, together or by channel.",
        params: &[
            number("shadows", [0.0, -0.5, 0.5], "", "lifts the dark parts, or lowers them below 0"),
            number("middle", [0.0, -0.5, 0.5], "", "the same for the middle"),
            number("lights", [0.0, -0.5, 0.5], "", "the same for the bright parts"),
            number("red_shadows", [0.0, -0.5, 0.5], "", "red in the dark parts; below 0 it turns to cyan"),
            number("red_middle", [0.0, -0.5, 0.5], "", "red in the middle"),
            number("red_lights", [0.0, -0.5, 0.5], "", "red in the bright parts"),
            number("green_shadows", [0.0, -0.5, 0.5], "", "green in the dark parts; below 0 it turns to magenta"),
            number("green_middle", [0.0, -0.5, 0.5], "", "green in the middle"),
            number("green_lights", [0.0, -0.5, 0.5], "", "green in the bright parts"),
            number("blue_shadows", [0.0, -0.5, 0.5], "", "blue in the dark parts; below 0 it turns to yellow"),
            number("blue_middle", [0.0, -0.5, 0.5], "", "blue in the middle"),
            number("blue_lights", [0.0, -0.5, 0.5], "", "blue in the bright parts"),
        ],
        reach: none,
        moves: never,
        run: |image, _, given| {
            let bent = |names: [&str; 3]| MonotoneCurve::new(&lifted(names.map(|name| given.n(name))));
            let all = bent(["shadows", "middle", "lights"]);
            let channels = [
                bent(["red_shadows", "red_middle", "red_lights"]),
                bent(["green_shadows", "green_middle", "green_lights"]),
                bent(["blue_shadows", "blue_middle", "blue_lights"]),
            ];
            graded(image, SAME, channels.each_ref().map(|channel| |x| all.at(channel.at(x))), SAME, 1.0)
        },
    },
    Spec {
        name: "duotone",
        section: Section::Color,
        about: "Shows the picture in two colours, one for dark and one for light.",
        params: &[
            color("dark_color", "#220a66", "of the dark parts"),
            color("light_color", "#ffcf9e", "of the bright parts"),
            number("amount", [1.0, 0.0, 1.0], "", "how much of it"),
        ],
        reach: none,
        moves: never,
        run: |image, _, given| {
            let (dark, light, amount) = (given.rgba("dark_color"), given.rgba("light_color"), given.n("amount"));
            let row = |i: usize| {
                let [r, g, b] = LUMA.map(|weight| weight * (light[i] - dark[i]));
                [r, g, b, dark[i]]
            };
            mixed(image, partly([row(0), row(1), row(2)], amount))
        },
    },
    Spec {
        name: "exposure",
        section: Section::Color,
        about: "Gives the picture more or less light, as a camera does.",
        params: &[
            number("stops", [1.0, -10.0, 10.0], "", "1 is twice the light, -1 half of it"),
            switch("soft", true, "keeps detail in the brightest parts instead of burning them out"),
        ],
        reach: none,
        moves: never,
        run: |image, _, given| {
            let curve = |x| lit(x, given.n("stops").exp2(), given.on("soft"));
            graded(image, SAME, [curve; 3], SAME, 1.0)
        },
    },
    Spec {
        name: "gradient-tint",
        section: Section::Color,
        about: "Colours the picture with a gradient and keeps its light and dark.",
        params: &[
            color("from_color", "#ff2e88", "where the gradient begins"),
            color("to_color", "#2f6bff", "where it ends"),
            number("angle", [135.0, -100000.0, 100000.0], "°", "180 runs from top to bottom, 90 from left to right"),
            number("amount", [0.8, 0.0, 1.0], "", "how much of it"),
        ],
        reach: none,
        moves: never,
        run: |image, field, given| {
            let ink = Ink {
                ends: ends_of(field, given.n("angle")),
                colors: [given.rgba("from_color"), given.rgba("to_color")],
                amount: given.n("amount"),
            };
            each_row(image, true, |y, row| tinted(row, y, &ink))
        },
    },
    Spec {
        name: "grayscale",
        section: Section::Color,
        about: "Takes the colour away.",
        params: &[number("amount", [1.0, 0.0, 1.0], "", "how much of it")],
        reach: none,
        moves: never,
        run: |image, _, given| mixed(image, saturated(1.0 - given.n("amount"))),
    },
    Spec {
        name: "hue",
        section: Section::Color,
        about: "Turns every colour around the colour wheel.",
        params: &[
            number("angle", [90.0, -100000.0, 100000.0], "°", "120 turns red into green; animate it to run through all colours"),
            switch("keep_light", true, "keeps how bright each colour looks; without it pure colours stay pure"),
        ],
        reach: none,
        moves: never,
        run: |image, _, given| mixed(image, turned(given.n("angle"), given.on("keep_light"))),
    },
    Spec {
        name: "invert",
        section: Section::Color,
        about: "Turns every colour into its opposite.",
        params: &[number("amount", [1.0, 0.0, 1.0], "", "how much of it")],
        reach: none,
        moves: never,
        run: |image, _, given| {
            let opposite = [[-1.0, 0.0, 0.0, 1.0], [0.0, -1.0, 0.0, 1.0], [0.0, 0.0, -1.0, 1.0]];
            mixed(image, partly(opposite, given.n("amount")))
        },
    },
    Spec {
        name: "levels",
        section: Section::Color,
        about: "Sets which brightness becomes black and which becomes white.",
        params: &[
            number("black", [0.0, 0.0, 1.0], "", "everything darker becomes black"),
            number("white", [1.0, 0.0, 1.0], "", "everything brighter becomes white"),
            number("gamma", [1.0, 0.1, 10.0], "", "brightens the middle above 1, darkens it below"),
            number("out_black", [0.0, 0.0, 1.0], "", "how bright black is afterwards; a little gives a faded look"),
            number("out_white", [1.0, 0.0, 1.0], "", "how bright white is afterwards"),
        ],
        reach: none,
        moves: never,
        run: |image, _, given| {
            let (black, from, to) = (given.n("black"), given.n("out_black"), given.n("out_white"));
            let range = (given.n("white") - black).max(1.0 / 255.0);
            let curve = |x: f32| from + (to - from) * ((x - black) / range).clamp(0.0, 1.0).powf(1.0 / given.n("gamma"));
            graded(image, SAME, [curve; 3], SAME, 1.0)
        },
    },
    Spec {
        name: "linear-gradient",
        section: Section::Color,
        about: "Lays a gradient over the picture, inside of its shape.",
        params: &[
            color("from_color", "#ff2e88", "where the gradient begins; a see-through one lets the picture show"),
            color("to_color", "#2f6bff", "where it ends"),
            number("angle", [180.0, -100000.0, 100000.0], "°", "180 runs from top to bottom, 90 from left to right"),
            number("start", [0.0, -2.0, 3.0], "", "where the first colour ends, as a share of the way"),
            number("end", [1.0, -2.0, 3.0], "", "where the second colour is reached"),
            number("amount", [1.0, 0.0, 1.0], "", "how much of it"),
        ],
        reach: none,
        moves: never,
        run: |image, field, given| {
            let [from, to] = ends_of(field, given.n("angle"));
            let at = |share: f32| Point::new(from.x + (to.x - from.x) * share, from.y + (to.y - from.y) * share);
            let (start, end) = (given.n("start"), given.n("end"));
            let end = if (end - start).abs() < 0.001 { start + 0.001 } else { end };
            let colors = [given.color("from_color"), given.color("to_color")];
            lay_gradient(image, [at(start), at(end)], &colors, &[0.0, 1.0], TileMode::Clamp, given.n("amount"))
        },
    },
    Spec {
        name: "lut",
        section: Section::Color,
        about: "Gives the picture the colours of a well-known look.",
        params: &[
            choice(
                "look",
                &["teal-orange", "faded", "vintage", "sepia", "noir", "bleach-bypass", "cross-process", "golden-hour", "moonlight", "neon"],
                "which one",
            ),
            number("amount", [1.0, 0.0, 1.0], "", "how much of it"),
        ],
        reach: none,
        moves: never,
        run: |image, _, given| {
            let look = LOOKS.iter().find(|look| given.is("look", look.name))?;
            let curves = look.curves.map(MonotoneCurve::new);
            graded(image, look.mix, curves.each_ref().map(|curve| |x| curve.at(x)), SAME, given.n("amount"))
        },
    },
    Spec {
        name: "repeating-gradient",
        section: Section::Color,
        about: "Lays a pattern of two colours over the picture, inside of its shape.",
        params: &[
            color("from_color", "#ff2e88", "the first one"),
            color("to_color", "#2f6bff", "the second one; a see-through one lets the picture show"),
            choice("shape", &["stripes", "waves", "ramps"], "sharp stripes, soft ones, or a gradient that starts again and again"),
            number("length", [80.0, 4.0, 4000.0], "px", "from one repetition to the next"),
            number("angle", [135.0, -100000.0, 100000.0], "°", "180 runs from top to bottom, 90 from left to right"),
            number("phase", [0.0, -100000.0, 100000.0], "°", "moves the pattern along; 360 is one repetition, so it loops"),
            number("amount", [1.0, 0.0, 1.0], "", "how much of it"),
        ],
        reach: none,
        moves: never,
        run: repeating_gradient,
    },
    Spec {
        name: "saturation",
        section: Section::Color,
        about: "Makes all colours stronger or weaker.",
        params: &[number("amount", [1.5, 0.0, 4.0], "×", "1 changes nothing, 0 is without colour")],
        reach: none,
        moves: never,
        run: |image, _, given| mixed(image, saturated(given.n("amount"))),
    },
    Spec {
        name: "shadows-highlights",
        section: Section::Color,
        about: "Brings back detail in dark and in bright areas, each on its own.",
        params: &[
            number("shadows", [0.5, -1.0, 1.0], "", "brightens the dark areas, or darkens them below 0"),
            number("highlights", [0.0, -1.0, 1.0], "", "brightens the bright areas; below 0 it brings their detail back"),
            number("radius", [60.0, 0.0, 400.0], "px", "how large an area is; small flattens the picture, large keeps its depth"),
        ],
        reach: none,
        moves: never,
        run: shadows_highlights,
    },
    Spec {
        name: "thermal",
        section: Section::Color,
        about: "Shows light and dark as a heat camera shows warm and cold.",
        params: &[
            choice("palette", &["iron", "rainbow"], "its colours, from cold to hot"),
            number("amount", [1.0, 0.0, 1.0], "", "how much of it"),
        ],
        reach: none,
        moves: never,
        run: |image, _, given| {
            let palette = if given.is("palette", "iron") { IRON } else { RAINBOW };
            let curves = [0, 1, 2].map(|i| MonotoneCurve::new(&palette.map(|(at, color)| (at, color[i] / 255.0))));
            graded(image, saturated(0.0), curves.each_ref().map(|curve| |x| curve.at(x)), SAME, given.n("amount"))
        },
    },
    Spec {
        name: "tint",
        section: Section::Color,
        about: "Colours the picture with one colour.",
        params: &[
            color("color", "#ff7a1a", "the colour"),
            number("amount", [0.7, 0.0, 1.0], "", "how much of it"),
            switch("keep_light", true, "keeps light and dark, so white stays white; without it the colour covers all, as for an icon"),
        ],
        reach: none,
        moves: never,
        run: |image, _, given| {
            let ink = given.rgba("color");
            if given.on("keep_light") {
                let ink = Ink { ends: [Point::new(0.0, 0.0), Point::new(1.0, 0.0)], colors: [ink; 2], amount: given.n("amount") };
                return each_row(image, false, |y, row| tinted(row, y, &ink));
            }
            let flat = [0, 1, 2].map(|i| [0.0, 0.0, 0.0, ink[i]]);
            mixed(image, partly(flat, given.n("amount") * ink[3]))
        },
    },
    Spec {
        name: "vibrance",
        section: Section::Color,
        about: "Makes pale colours stronger and leaves strong ones and skin alone.",
        params: &[number("amount", [0.8, -1.0, 2.0], "", "below 0 it takes colour away")],
        reach: none,
        moves: never,
        run: |image, _, given| each_row(image, false, |_, row| livened(row, given.n("amount"))),
    },
    Spec {
        name: "white-balance",
        section: Section::Color,
        about: "Makes the light of the picture warmer or cooler.",
        params: &[
            number("temperature", [0.3, -1.0, 1.0], "", "warmer above 0, cooler below"),
            number("tint", [0.0, -1.0, 1.0], "", "towards magenta above 0, towards green below"),
            color("neutral_color", "#ffffff", "a colour in the picture that should be grey, to take a colour cast away"),
        ],
        reach: none,
        moves: never,
        run: |image, _, given| {
            let [r, g, b, _] = given.rgba("neutral_color");
            let cast = [r, g, b].map(|x| to_light(x).max(0.01));
            let wanted = daylight_gains(given.n("temperature"), given.n("tint"));
            let curve = |gain| move |x| lit(x, gain, false);
            graded(image, SAME, [0, 1, 2].map(|i| curve(wanted[i] * luma(cast) / cast[i])), SAME, 1.0)
        },
    },
];

const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];

type Mix = [[f32; 4]; 3];

struct Look {
    name: &'static str,
    mix: Mix,
    curves: [&'static [(f32, f32)]; 3],
}

const LOOKS: &[Look] = &[
    Look {
        name: "teal-orange",
        mix: saturated(1.15),
        curves: [
            &[(0.0, 0.0), (0.25, 0.19), (0.5, 0.52), (0.75, 0.82), (1.0, 1.0)],
            &[(0.0, 0.01), (0.25, 0.24), (0.5, 0.5), (0.75, 0.75), (1.0, 0.98)],
            &[(0.0, 0.05), (0.25, 0.3), (0.5, 0.49), (0.75, 0.66), (1.0, 0.9)],
        ],
    },
    Look {
        name: "faded",
        mix: saturated(0.75),
        curves: [
            &[(0.0, 0.09), (0.25, 0.27), (0.5, 0.52), (0.75, 0.76), (1.0, 0.95)],
            &[(0.0, 0.1), (0.25, 0.28), (0.5, 0.52), (0.75, 0.75), (1.0, 0.94)],
            &[(0.0, 0.13), (0.25, 0.3), (0.5, 0.51), (0.75, 0.72), (1.0, 0.9)],
        ],
    },
    Look {
        name: "vintage",
        mix: saturated(0.8),
        curves: [
            &[(0.0, 0.07), (0.25, 0.3), (0.5, 0.6), (0.75, 0.84), (1.0, 1.0)],
            &[(0.0, 0.04), (0.25, 0.25), (0.5, 0.52), (0.75, 0.77), (1.0, 0.95)],
            &[(0.0, 0.14), (0.25, 0.28), (0.5, 0.44), (0.75, 0.6), (1.0, 0.76)],
        ],
    },
    Look {
        name: "sepia",
        mix: saturated(0.0),
        curves: [
            &[(0.0, 0.03), (0.25, 0.31), (0.5, 0.59), (0.75, 0.83), (1.0, 1.0)],
            &[(0.0, 0.02), (0.25, 0.23), (0.5, 0.48), (0.75, 0.73), (1.0, 0.95)],
            &[(0.0, 0.01), (0.25, 0.15), (0.5, 0.34), (0.75, 0.57), (1.0, 0.82)],
        ],
    },
    Look {
        name: "noir",
        mix: [[0.4, 0.55, 0.05, 0.0]; 3],
        curves: [&[(0.0, 0.0), (0.25, 0.13), (0.5, 0.47), (0.75, 0.84), (1.0, 1.0)]; 3],
    },
    Look {
        name: "bleach-bypass",
        mix: saturated(0.4),
        curves: [
            &[(0.0, 0.0), (0.25, 0.17), (0.5, 0.52), (0.75, 0.87), (1.0, 1.0)],
            &[(0.0, 0.0), (0.25, 0.17), (0.5, 0.52), (0.75, 0.87), (1.0, 1.0)],
            &[(0.0, 0.01), (0.25, 0.19), (0.5, 0.52), (0.75, 0.85), (1.0, 0.98)],
        ],
    },
    Look {
        name: "cross-process",
        mix: saturated(1.1),
        curves: [
            &[(0.0, 0.0), (0.25, 0.14), (0.5, 0.53), (0.75, 0.88), (1.0, 1.0)],
            &[(0.0, 0.0), (0.25, 0.22), (0.5, 0.56), (0.75, 0.84), (1.0, 1.0)],
            &[(0.0, 0.16), (0.25, 0.31), (0.5, 0.46), (0.75, 0.62), (1.0, 0.8)],
        ],
    },
    Look {
        name: "golden-hour",
        mix: saturated(1.1),
        curves: [
            &[(0.0, 0.03), (0.25, 0.31), (0.5, 0.6), (0.75, 0.85), (1.0, 1.0)],
            &[(0.0, 0.01), (0.25, 0.25), (0.5, 0.51), (0.75, 0.76), (1.0, 0.96)],
            &[(0.0, 0.03), (0.25, 0.19), (0.5, 0.36), (0.75, 0.56), (1.0, 0.8)],
        ],
    },
    Look {
        name: "moonlight",
        mix: saturated(0.45),
        curves: [
            &[(0.0, 0.0), (0.25, 0.08), (0.5, 0.21), (0.75, 0.42), (1.0, 0.76)],
            &[(0.0, 0.01), (0.25, 0.12), (0.5, 0.29), (0.75, 0.53), (1.0, 0.87)],
            &[(0.0, 0.05), (0.25, 0.22), (0.5, 0.45), (0.75, 0.71), (1.0, 0.98)],
        ],
    },
    Look {
        name: "neon",
        mix: saturated(1.35),
        curves: [
            &[(0.0, 0.05), (0.25, 0.23), (0.5, 0.56), (0.75, 0.86), (1.0, 1.0)],
            &[(0.0, 0.0), (0.25, 0.13), (0.5, 0.41), (0.75, 0.74), (1.0, 0.97)],
            &[(0.0, 0.16), (0.25, 0.41), (0.5, 0.66), (0.75, 0.86), (1.0, 1.0)],
        ],
    },
];

type Palette = [(f32, [f32; 3]); 7];

const IRON: Palette = [
    (0.0, [0.0, 0.0, 12.0]),
    (0.17, [38.0, 0.0, 108.0]),
    (0.37, [140.0, 8.0, 150.0]),
    (0.55, [214.0, 48.0, 78.0]),
    (0.72, [247.0, 126.0, 14.0]),
    (0.88, [255.0, 212.0, 40.0]),
    (1.0, [255.0, 255.0, 236.0]),
];

const RAINBOW: Palette = [
    (0.0, [12.0, 0.0, 70.0]),
    (0.18, [10.0, 50.0, 220.0]),
    (0.36, [0.0, 180.0, 235.0]),
    (0.52, [30.0, 210.0, 90.0]),
    (0.68, [240.0, 230.0, 20.0]),
    (0.85, [250.0, 90.0, 10.0]),
    (1.0, [200.0, 0.0, 30.0]),
];

const SAME: Mix = saturated(1.0);

fn mixed(image: &Image, mix: Mix) -> Option<Image> {
    #[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
    fn run(row: &mut [Points], mix: &Mix) {
        Points::change(row, |color| [blend(&mix[0], color), blend(&mix[1], color), blend(&mix[2], color), color[3]]);
    }
    each_row(image, false, |_, row| run(row, &mix))
}

#[inline(always)]
fn blend(shares: &[f32; 4], [r, g, b, a]: [f32; 4]) -> f32 {
    shares[0] * r + shares[1] * g + shares[2] * b + shares[3] * a
}

const STEPS: f32 = 1020.0;

fn graded<F: Fn(f32) -> f32>(image: &Image, first: Mix, curves: [F; 3], last: Mix, amount: f32) -> Option<Image> {
    let tables: [[f32; 1024]; 3] = curves.map(|curve| std::array::from_fn(|i| curve((i as f32 / STEPS).min(1.0)).clamp(0.0, 1.0)));
    let blocks = (image.width() as usize).div_ceil(LANES);
    let mut places = vec![[[0u32; LANES]; 3]; blocks];
    let mut found = vec![[[0.0; LANES]; 3]; blocks];
    each_row(image, false, |_, row| {
        place(row, &first, &mut places);
        for (found, places) in found.iter_mut().zip(&places) {
            for ((found, places), table) in found.iter_mut().zip(places).zip(&tables) {
                found.iter_mut().zip(places).for_each(|(found, place)| *found = table[*place as usize & 1023]);
            }
        }
        replace(row, &found, &last, amount);
    })
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn place(row: &[Points], mix: &Mix, places: &mut [[[u32; LANES]; 3]]) {
    for (points, places) in row.iter().zip(places) {
        for (places, mix) in places.iter_mut().zip(mix) {
            for (i, place) in places.iter_mut().enumerate() {
                let seen = blend(mix, [points.r[i], points.g[i], points.b[i], points.a[i]]) / points.a[i].max(0.001);
                *place = whole((seen * STEPS).clamp(0.0, STEPS));
            }
        }
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn replace(row: &mut [Points], found: &[[[f32; LANES]; 3]], mix: &Mix, amount: f32) {
    for (points, [red, green, blue]) in row.iter_mut().zip(found) {
        for i in 0..LANES {
            let a = points.a[i];
            let color = [red[i] * a, green[i] * a, blue[i] * a, a];
            points.r[i] += (blend(&mix[0], color) - points.r[i]) * amount;
            points.g[i] += (blend(&mix[1], color) - points.g[i]) * amount;
            points.b[i] += (blend(&mix[2], color) - points.b[i]) * amount;
        }
    }
}

fn partly(mix: Mix, amount: f32) -> Mix {
    std::array::from_fn(|i| std::array::from_fn(|j| SAME[i][j] + (mix[i][j] - SAME[i][j]) * amount))
}

const fn saturated(amount: f32) -> Mix {
    let [r, g, b] = [LUMA[0] * (1.0 - amount), LUMA[1] * (1.0 - amount), LUMA[2] * (1.0 - amount)];
    [[r + amount, g, b, 0.0], [r, g + amount, b, 0.0], [r, g, b + amount, 0.0]]
}

fn turned(angle: f32, keep_light: bool) -> Mix {
    let (sin, cos) = angle.to_radians().sin_cos();
    let (same, side) = ((1.0 - cos) / 3.0, sin / 3f32.sqrt());
    let mut mix = [
        [cos + same, same - side, same + side, 0.0],
        [same + side, cos + same, same - side, 0.0],
        [same - side, same + side, cos + same, 0.0],
    ];
    if keep_light {
        let lost: [f32; 3] = std::array::from_fn(|j| LUMA[j] - (0..3).map(|i| LUMA[i] * mix[i][j]).sum::<f32>());
        mix.iter_mut().for_each(|row| (0..3).for_each(|j| row[j] += lost[j]));
    }
    mix
}

#[inline(always)]
pub(super) fn luma([r, g, b]: [f32; 3]) -> f32 {
    r * LUMA[0] + g * LUMA[1] + b * LUMA[2]
}

pub(crate) fn to_light(x: f32) -> f32 {
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

fn from_light(x: f32) -> f32 {
    if x <= 0.0031308 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

/// A value of a picture under more or less light; `soft` keeps what is bright from burning out.
pub(crate) fn lit(x: f32, gain: f32, soft: bool) -> f32 {
    const KNEE: f32 = 0.5;
    let (bright, most) = (from_light(gain * to_light(x)), from_light(gain));
    if !soft || most <= 1.0 || bright <= KNEE {
        return bright;
    }
    let left = (1.0 - (bright - KNEE) / (most - KNEE)).max(0.0);
    1.0 - (1.0 - KNEE) * left.powf((most - KNEE) / (1.0 - KNEE))
}

fn contrasted(x: f32, amount: f32, pivot: f32, soft: bool) -> f32 {
    if !soft || amount <= 1.0 {
        pivot + (x - pivot) * amount
    } else if x < pivot {
        pivot * (x / pivot).powf(amount)
    } else {
        1.0 - (1.0 - pivot) * ((1.0 - x) / (1.0 - pivot)).powf(amount)
    }
}

/// What the light of another day does to red, green and blue. White stays as bright as it is.
pub(crate) fn daylight_gains(temperature: f32, tint: f32) -> [f32; 3] {
    let light = |temperature: f32| {
        let t = 1000.0 / (1e6 / (153.75 + 95.0 * temperature));
        let x = if t >= 1.0 / 7.0 {
            0.244063 + 0.09911 * t + 2.9678 * t * t - 4.6070 * t * t * t
        } else {
            0.237040 + 0.24748 * t + 1.9018 * t * t - 2.0064 * t * t * t
        };
        let y = -3.0 * x * x + 2.87 * x - 0.275;
        let (x, z) = (x / y, (1.0 - x - y) / y);
        [3.2406 * x - 1.5372 - 0.4986 * z, -0.9689 * x + 1.8758 + 0.0415 * z, 0.0557 * x - 0.2040 + 1.0570 * z]
    };
    let (wanted, day) = (light(temperature), light(0.0));
    let mut gains: [f32; 3] = std::array::from_fn(|i| wanted[i] / day[i]);
    gains[1] *= (-0.5 * tint).exp2();
    gains.map(|gain| gain / luma(gains))
}

struct MonotoneCurve {
    points: Vec<(f32, f32)>,
    slopes: Vec<f32>,
}

impl MonotoneCurve {
    fn new(points: &[(f32, f32)]) -> MonotoneCurve {
        let steep: Vec<f32> = points.windows(2).map(|pair| (pair[1].1 - pair[0].1) / (pair[1].0 - pair[0].0)).collect();
        let slope = |i: usize| match (i.checked_sub(1).map(|i| steep[i]), steep.get(i)) {
            (Some(before), Some(&after)) if before * after <= 0.0 => 0.0,
            (Some(before), Some(&after)) => 2.0 * before * after / (before + after),
            (Some(only), None) | (None, Some(&only)) => only,
            (None, None) => 0.0,
        };
        MonotoneCurve { points: points.to_vec(), slopes: (0..points.len()).map(slope).collect() }
    }

    fn at(&self, x: f32) -> f32 {
        let i = self.points.partition_point(|point| point.0 <= x).clamp(1, self.points.len() - 1) - 1;
        let ((x0, y0), (x1, y1)) = (self.points[i], self.points[i + 1]);
        let (long, t) = (x1 - x0, ((x - x0) / (x1 - x0)).clamp(0.0, 1.0));
        let (t2, t3) = (t * t, t * t * t);
        let ends = y0 * (2.0 * t3 - 3.0 * t2 + 1.0) + y1 * (3.0 * t2 - 2.0 * t3);
        ends + long * (self.slopes[i] * (t3 - 2.0 * t2 + t) + self.slopes[i + 1] * (t3 - t2))
    }
}

fn lifted([shadows, middle, lights]: [f32; 3]) -> [(f32, f32); 5] {
    let shadows = (0.25 + shadows).clamp(0.0, 1.0);
    let middle = (0.5 + middle).clamp(shadows, 1.0);
    [(0.0, 0.0), (0.25, shadows), (0.5, middle), (0.75, (0.75 + lights).clamp(middle, 1.0)), (1.0, 1.0)]
}

fn ends_of(field: &Field, angle: f32) -> [Point; 2] {
    let (sin, cos) = angle.to_radians().sin_cos();
    let half = ((field.own.width() * sin).abs() + (field.own.height() * cos).abs()) / 2.0;
    let (middle, reach) = (field.own.center(), Point::new(sin * half, -cos * half));
    [middle - reach, middle + reach]
}

fn lay_gradient(image: &Image, ends: [Point; 2], colors: &[Color], stops: &[f32], tiles: TileMode, amount: f32) -> Option<Image> {
    let premul = gradient_shader::Flags::INTERPOLATE_COLORS_IN_PREMUL;
    let mut over = Paint::default();
    over.set_shader(gradient_shader::linear((ends[0], ends[1]), colors, stops, tiles, premul, None)?);
    over.set_alpha_f(amount).set_dither(true).set_blend_mode(BlendMode::SrcATop);
    paint(image, |canvas| {
        canvas.draw_image(image, (0, 0), None).draw_paint(&over);
    })
}

fn repeating_gradient(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    let length = given.n("length") * field.k;
    let [from, to] = ends_of(field, given.n("angle"));
    let whole = Point::distance(from, to).max(1.0);
    let step = Point::new((to.x - from.x) / whole * length, (to.y - from.y) / whole * length);
    let shift = (given.n("phase") / 360.0).rem_euclid(1.0);
    let start = Point::new(from.x + step.x * shift, from.y + step.y * shift);
    let (a, b) = (given.color("from_color"), given.color("to_color"));
    let soft = (0.5 / length).min(0.12);
    let (colors, stops) = if given.is("shape", "stripes") {
        let between = middle(a, b, 0.5);
        (vec![between, a, a, b, b, between], vec![0.0, soft, 0.5 - soft, 0.5 + soft, 1.0 - soft, 1.0])
    } else if given.is("shape", "ramps") {
        (vec![a, b, a], vec![0.0, 1.0 - 2.0 * soft, 1.0])
    } else {
        let share = |i: usize| i as f32 / 16.0;
        let wave = |i: usize| middle(a, b, 0.5 - 0.5 * (share(i) * std::f32::consts::TAU).cos());
        ((0..=16).map(wave).collect(), (0..=16).map(share).collect())
    };
    lay_gradient(image, [start, start + step], &colors, &stops, TileMode::Repeat, given.n("amount"))
}

fn middle(a: Color, b: Color, share: f32) -> Color {
    let mix = |a: f32, b: f32| a + (b - a) * share;
    let alpha = mix(a.a() as f32, b.a() as f32);
    let channel = |x: u8, y: u8| (mix(x as f32 * a.a() as f32, y as f32 * b.a() as f32) / alpha.max(1.0)).round() as u8;
    Color::from_argb(alpha.round() as u8, channel(a.r(), b.r()), channel(a.g(), b.g()), channel(a.b(), b.b()))
}

struct Ink {
    ends: [Point; 2],
    colors: [[f32; 4]; 2],
    amount: f32,
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn tinted(row: &mut [Points], y: usize, ink: &Ink) {
    let [from, to] = ink.ends;
    let long = ((to.x - from.x).powi(2) + (to.y - from.y).powi(2)).max(1.0);
    let way = [(to.x - from.x) / long, (to.y - from.y) / long];
    let start = (0.5 - from.x) * way[0] + (y as f32 + 0.5 - from.y) * way[1];
    let [first, last] = ink.colors;
    let mut x = -1i32;
    Points::change(row, |[r, g, b, a]| {
        x += 1;
        let share = (start + x as f32 * way[0]).clamp(0.0, 1.0);
        let color: [f32; 4] = std::array::from_fn(|i| first[i] + (last[i] - first[i]) * share);
        let own = luma([color[0], color[1], color[2]]).clamp(0.02, 0.98);
        let light = luma([r, g, b]);
        let white = (light - own * a).max(0.0) / (1.0 - own);
        let full = light.min(own * a) / own - white;
        let amount = ink.amount * color[3];
        let mix = |now: f32, color: f32| now + (color * full + white - now) * amount;
        [mix(r, color[0]), mix(g, color[1]), mix(b, color[2]), a]
    });
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn livened(row: &mut [Points], amount: f32) {
    Points::change(row, |[r, g, b, a]| {
        let most = r.max(g).max(b).max(0.001);
        let strong = (most - r.min(g).min(b)) / most;
        let skin = ((r - g).min(g - b) / most * 8.0).clamp(0.0, 1.0);
        let factor = 1.0 + amount * (1.0 - strong) * (1.0 - 0.5 * skin);
        let light = luma([r, g, b]);
        [light + (r - light) * factor, light + (g - light) * factor, light + (b - light) * factor, a]
    });
}

struct Key {
    color: [f32; 3],
    way: [f32; 2],
    strong: f32,
    tolerance: f32,
    softness: f32,
    spill: f32,
    mask: f32,
}

#[inline(always)]
fn tone([r, g, b]: [f32; 3]) -> [f32; 2] {
    let light = luma([r, g, b]);
    [(b - light) / 1.8556, (r - light) / 1.5748]
}

fn color_key(image: &Image, _: &Field, given: &Given) -> Option<Image> {
    let [r, g, b, _] = given.rgba("key_color");
    let [x, y] = tone([r, g, b]);
    let strong = x.hypot(y);
    let key = Key {
        color: [r, g, b],
        way: [x / strong.max(0.001), y / strong.max(0.001)],
        strong,
        tolerance: given.n("tolerance"),
        softness: given.n("softness").max(0.001),
        spill: given.n("spill"),
        mask: given.n("mask"),
    };
    each_row(image, false, |_, row| keyed(row, &key))
}

/// A point at an edge is a mixture of the screen and of what stands in front of it, so the share of the screen is taken out.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn keyed(row: &mut [Points], key: &Key) {
    let is_grey = key.strong < 0.03;
    let far = 1.0 / key.strong.max(0.03);
    Points::change(row, |[r, g, b, a]| {
        let whole = 1.0 / a.max(0.001);
        let seen = [r * whole, g * whole, b * whole];
        let [x, y] = tone(seen);
        let colored = (x * key.way[0] + y * key.way[1] - (x * key.way[1] - y * key.way[0]).abs()) * far;
        let off: [f32; 3] = std::array::from_fn(|i| seen[i] - key.color[i]);
        let near = 1.0 - (off[0] * off[0] + off[1] * off[1] + off[2] * off[2]).sqrt();
        let screen = if is_grey { near } else { colored };
        let stays = ((1.0 - key.tolerance - screen) / key.softness).clamp(0.0, 1.0);
        let share = screen.clamp(0.0, 1.0);
        let rest = 1.0 / (1.0 - share).max(0.25);
        let color = |i: usize| {
            let alone = ((seen[i] - share * key.color[i]) * rest).clamp(0.0, 1.0);
            let clean = (seen[i] + (alone - seen[i]) * key.spill) * stays;
            (clean + (stays - clean) * key.mask) * a
        };
        [color(0), color(1), color(2), (stays + (1.0 - stays) * key.mask) * a]
    });
}

fn shadows_highlights(image: &Image, field: &Field, given: &Given) -> Option<Image> {
    let sigma = given.n("radius") * field.k / 2.0;
    let step = (sigma / 2.0).clamp(1.0, 16.0) as usize;
    let (width, height) = (image.width() as usize, image.height() as usize);
    let (across, down) = (width.div_ceil(step), height.div_ceil(step));
    let (mut lights, mut opacities) = (vec![0.0; across * down], vec![0.0; across * down]);
    let source = readable(image)?;
    let source = Bytes::of(&source)?;
    for y in 0..height {
        let start = y / step * across;
        for ((block, light), opacity) in source.row(y).chunks(step * 4).zip(&mut lights[start..]).zip(&mut opacities[start..]) {
            let sum = block.chunks_exact(4).fold([0u32; 4], |sum, point| std::array::from_fn(|i| sum[i] + point[i] as u32));
            *light += luma([sum[2] as f32, sum[1] as f32, sum[0] as f32]);
            *opacity += sum[3] as f32;
        }
    }
    let by = sigma / step as f32;
    let (lights, opacities) = (softened(&lights, across, by, false), softened(&opacities, across, by, false));
    let (shadows, highlights) = (given.n("shadows"), given.n("highlights"));
    let factor = |(light, opacity): (&f32, &f32)| {
        let area = light / opacity.max(0.001);
        (1.4 * (shadows * (1.0 - smooth(0.0, 0.6, area)) + highlights * smooth(0.4, 1.0, area))).exp2()
    };
    let factors = lights.iter().zip(&opacities).map(factor).collect();
    let mut factors = Coarse::new(factors, across, step as f32, (step as f32 - 1.0) / 2.0, width);
    let mut now = line(image.width());
    each_row(image, true, |y, row| {
        factors.row(y, &mut now);
        relit(row, &now);
    })
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn relit(row: &mut [Points], factors: &[f32]) {
    Points::change_with(row, [factors], |[r, g, b, a], [factor]| {
        let gain = factor / (1.0 + (factor - 1.0) * luma([r, g, b]) / a.max(0.001));
        [r * gain, g * gain, b * gain, a]
    });
}

#[cfg(test)]
mod tests {
    use skia_safe::{surfaces, AlphaType, ColorType, ImageInfo, Rect};

    use super::super::named;
    use super::*;

    const FIELD: Field = Field { k: 1.0, own: Rect { left: 0.0, top: 0.0, right: 40.0, bottom: 20.0 }, t: 0.5, frame: 15 };

    fn usual(name: &str) -> Given {
        Given::usual(named(name).unwrap().params)
    }

    fn changed(name: &str, given: &Given, color: [u8; 4]) -> [u8; 4] {
        let mut surface = surfaces::raster_n32_premul((40, 20)).unwrap();
        surface.canvas().clear(Color::from_argb(color[3], color[0], color[1], color[2]));
        let done = (named(name).unwrap().run)(&surface.image_snapshot(), &FIELD, given).unwrap();
        points(&done)[10 * 40 + 20]
    }

    fn points(image: &Image) -> Vec<[u8; 4]> {
        let pixels = readable(image).unwrap();
        pixels.peek_pixels().unwrap().bytes().unwrap().chunks_exact(4).map(|point| [point[2], point[1], point[0], point[3]]).collect()
    }

    fn mixture() -> Image {
        let info = ImageInfo::new((40, 20), ColorType::BGRA8888, AlphaType::Premul, None);
        let point = |i: u32| {
            let a = [255, 255, 128, 40, 3, 0][i as usize % 6];
            let part = |by: u32| (i * by % 256 * a / 255) as u8;
            [part(7), part(13), part(29), a as u8]
        };
        let bytes: Vec<u8> = (0..800).flat_map(point).collect();
        skia_safe::images::raster_from_data(&info, skia_safe::Data::new_copy(&bytes), 160).unwrap()
    }

    #[test]
    fn colours_come_out_as_calculated() {
        let one = |name: &str, given: Given, from: [u8; 3], to: [u8; 3]| {
            let done = changed(name, &given, [from[0], from[1], from[2], 255]);
            assert_eq!(done, [to[0], to[1], to[2], 255], "{name} of {from:?}");
        };
        one("invert", usual("invert"), [10, 100, 255], [245, 155, 0]);
        one("grayscale", usual("grayscale"), [255, 0, 0], [54, 54, 54]);
        one("saturation", usual("saturation").with("amount", 0.0), [0, 255, 0], [182, 182, 182]);
        one("brightness", usual("brightness").with("amount", 2.0), [50, 100, 200], [100, 200, 255]);
        one("hue", usual("hue").with("angle", 120.0).with("keep_light", 0.0), [255, 0, 0], [0, 255, 0]);
        one("hue", usual("hue").with("angle", 720.0), [12, 200, 99], [12, 200, 99]);
        one("exposure", usual("exposure").with("stops", -1.0), [255, 255, 255], [188, 188, 188]);
        one("exposure", usual("exposure").with("soft", 0.0), [188, 0, 255], [255, 0, 255]);
        one("exposure", usual("exposure"), [255, 0, 255], [255, 0, 255]);
        one("contrast", usual("contrast").with("amount", 3.0).with("soft", 0.0), [51, 102, 204], [0, 51, 255]);
        one("contrast", usual("contrast").with("amount", 0.0), [51, 0, 204], [128, 128, 128]);
        one("levels", usual("levels").with("black", 0.2).with("white", 0.8), [51, 102, 204], [0, 85, 255]);
        one("levels", usual("levels").with("out_black", 1.0).with("out_white", 0.0), [0, 55, 255], [255, 200, 0]);
        one("curves", usual("curves").with("shadows", 0.1).with("red_middle", 0.0), [0, 255, 0], [0, 255, 0]);
        one("thermal", usual("thermal"), [0, 0, 0], [0, 0, 12]);
        let duotone = || usual("duotone").with_word("dark_color", "#102030").with_word("light_color", "#f0e0d0");
        one("duotone", duotone(), [0, 0, 0], [16, 32, 48]);
        one("duotone", duotone(), [255, 255, 255], [240, 224, 208]);
        let tint = || usual("tint").with("amount", 1.0).with_word("color", "#336699");
        one("tint", tint(), [255, 255, 255], [255, 255, 255]);
        one("tint", tint(), [0, 0, 0], [0, 0, 0]);
        one("tint", tint().with("keep_light", 0.0), [255, 255, 255], [51, 102, 153]);
        let balance = usual("white-balance").with("temperature", 0.0).with_word("neutral_color", "#c8a078");
        let [r, g, b, _] = changed("white-balance", &balance, [0xc8, 0xa0, 0x78, 255]);
        assert!(r.abs_diff(g) <= 1 && b.abs_diff(g) <= 1, "{r} {g} {b}");
        let [r, _, b, _] = changed("white-balance", &usual("white-balance"), [128, 128, 128, 255]);
        assert!(r > 130 && b < 126, "warmer: {r} {b}");
    }

    #[test]
    fn a_key_takes_the_screen_out_of_the_edges() {
        let key = |given: Given, color: [u8; 4]| changed("color-key", &given, color);
        assert_eq!(key(usual("color-key"), [0, 177, 64, 255]), [0; 4]);
        for color in [[200, 30, 40, 255], [240, 200, 30, 255], [30, 90, 200, 255], [222, 171, 140, 255]] {
            assert_eq!(key(usual("color-key"), color), color);
        }
        let exact = usual("color-key").with("tolerance", 0.0).with("softness", 1.0);
        let half = key(exact, [128, 216, 160, 255]);
        assert!(half.iter().all(|x| x.abs_diff(128) <= 2), "{half:?}");
        let black = usual("color-key").with_word("key_color", "#000000");
        assert_eq!(key(black.clone(), [0, 0, 0, 255]), [0; 4]);
        assert_eq!(key(black, [255, 255, 255, 255]), [255; 4]);
        assert_eq!(key(usual("color-key").with("mask", 1.0), [0, 177, 64, 255]), [0, 0, 0, 255]);
    }

    #[test]
    fn a_gradient_lies_inside_of_the_picture() {
        let image = mixture();
        let done = (named("linear-gradient").unwrap().run)(&image, &FIELD, &usual("linear-gradient")).unwrap();
        for (before, after) in points(&image).iter().zip(points(&done)) {
            assert_eq!(before[3], after[3]);
        }
        let ends = |name: &str, given: &Given| {
            let mut surface = surfaces::raster_n32_premul((40, 20)).unwrap();
            surface.canvas().clear(Color::GRAY);
            let done = points(&(named(name).unwrap().run)(&surface.image_snapshot(), &FIELD, given).unwrap());
            [done[0], done[39], done[19 * 40]]
        };
        let near = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 8);
        let [left, right, below] = ends("linear-gradient", &usual("linear-gradient").with("angle", 90.0));
        assert!(near(left, [255, 46, 136, 255]) && near(right, [47, 107, 255, 255]) && near(below, left), "{left:?} {right:?}");
        let stripes = usual("repeating-gradient").with("angle", 90.0).with("length", 20.0);
        let [first, _, _] = ends("repeating-gradient", &stripes.clone().with("phase", 90.0));
        assert_eq!(first, ends("repeating-gradient", &stripes.with("phase", 450.0))[0]);
    }

    #[test]
    fn what_changes_nothing_leaves_every_point_alone() {
        let image = mixture();
        let still = [
            ("brightness", usual("brightness").with("amount", 1.0)),
            ("contrast", usual("contrast").with("amount", 1.0)),
            ("color-correction", usual("color-correction")),
            ("curves", usual("curves")),
            ("duotone", usual("duotone").with("amount", 0.0)),
            ("exposure", usual("exposure").with("stops", 0.0)),
            ("gradient-tint", usual("gradient-tint").with("amount", 0.0)),
            ("grayscale", usual("grayscale").with("amount", 0.0)),
            ("hue", usual("hue").with("angle", 0.0)),
            ("levels", usual("levels")),
            ("linear-gradient", usual("linear-gradient").with("amount", 0.0)),
            ("lut", usual("lut").with("amount", 0.0)),
            ("saturation", usual("saturation").with("amount", 1.0)),
            ("shadows-highlights", usual("shadows-highlights").with("shadows", 0.0)),
            ("thermal", usual("thermal").with("amount", 0.0)),
            ("tint", usual("tint").with("amount", 0.0)),
            ("vibrance", usual("vibrance").with("amount", 0.0)),
            ("white-balance", usual("white-balance").with("temperature", 0.0)),
        ];
        for (name, given) in still {
            let done = (named(name).unwrap().run)(&image, &FIELD, &given).unwrap();
            assert!(points(&done) == points(&image), "{name}");
        }
    }

    #[test]
    fn see_through_edges_stay_clean() {
        let image = mixture();
        for spec in EFFECTS {
            let done = (spec.run)(&image, &FIELD, &Given::usual(spec.params)).unwrap();
            for (before, after) in points(&image).iter().zip(points(&done)) {
                assert!(after[..3].iter().all(|x| *x <= after[3]), "{}: {after:?} is brighter than its opacity", spec.name);
                assert!(before[3] == after[3] || spec.name == "color-key", "{}: {before:?} became {after:?}", spec.name);
            }
        }
    }

    #[test]
    fn a_curve_never_turns_back() {
        let curve = MonotoneCurve::new(&lifted([-0.25, 0.4, -0.5]));
        let line: Vec<f32> = (0..=100).map(|i| curve.at(i as f32 / 100.0)).collect();
        assert!(line.windows(2).all(|pair| pair[1] >= pair[0] - 1e-6) && line[0] == 0.0 && line[100] == 1.0, "{line:?}");
        for look in LOOKS {
            look.curves.iter().for_each(|points| assert!(points[0].0 == 0.0 && points[points.len() - 1].0 == 1.0, "{}", look.name));
        }
        let param = named("lut").unwrap().params.iter().find(|param| param.name == "look").unwrap();
        let super::super::Takes::Choice(names) = param.takes else { panic!("`look` is a choice") };
        assert_eq!(names, LOOKS.iter().map(|look| look.name).collect::<Vec<_>>());
    }
}
