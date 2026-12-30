//! How a value gets from one keyframe to the next. One table lists every ease, for the format, the guide and the editor alike.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::effects::{number, told_params, Param, Takes, WHOLE};

/// Written as its GSAP name, such as `power2Out` or `backOut(1.7)`.
#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(try_from = "String", into = "String")]
pub enum Ease {
    None,
    Power1In,
    Power1Out,
    Power1InOut,
    Power2In,
    Power2Out,
    Power2InOut,
    Power3In,
    Power3Out,
    Power3InOut,
    Power4In,
    Power4Out,
    Power4InOut,
    ExpoIn,
    ExpoOut,
    ExpoInOut,
    SineIn,
    SineOut,
    SineInOut,
    CircIn,
    CircOut,
    CircInOut,
    BackIn(f32),
    BackOut(f32),
    BackInOut(f32),
    Back2Out,
    BounceIn,
    BounceOut,
    BounceInOut,
    /// Amplitude and period.
    ElasticIn(f32, f32),
    ElasticOut(f32, f32),
    ElasticInOut(f32, f32),
    Steps(u16),
    /// By its damping ratio: at 1 it does not swing.
    Spring(f32),
    /// The curve of CSS `cubic-bezier`, by its two handles.
    Bezier(f32, f32, f32, f32),
}

struct Spec {
    /// Without its numbers.
    name: &'static str,
    /// One short sentence: how it feels.
    about: &'static str,
    params: &'static [Param],
    /// Whether the last numbers may be left out.
    is_short: bool,
    /// The ease with as many numbers as `params` lists.
    with: fn(&[f32]) -> Ease,
}

const fn plain(name: &'static str, about: &'static str, with: fn(&[f32]) -> Ease) -> Spec {
    Spec { name, about, params: &[], is_short: false, with }
}

const fn with_numbers(name: &'static str, about: &'static str, params: &'static [Param], with: fn(&[f32]) -> Ease) -> Spec {
    Spec { name, about, params, is_short: false, with }
}

const OVERSHOOT: &[Param] = &[number("n", [1.7, 0.0, 100.0], "", "how far it goes beyond")];
const AMPLITUDE: Param = number("amplitude", [1.0, 1.0, 10.0], "", "how far it swings; 1 is the least");
const PERIOD: Param = number("period", [0.3, 0.05, 2.0], "", "how long one swing takes, as a share of the whole time");
const SWING: &[Param] = &[AMPLITUDE, PERIOD];
/// GSAP swings slower in this one.
const SLOW_SWING: &[Param] = &[AMPLITUDE, number("period", [0.45, 0.05, 2.0], "", PERIOD.about)];

const FAMILIES: &[(&str, &[Spec])] = &[
    ("none", &[plain("none", "The same speed all the way, for what turns or passes without an end.", |_| Ease::None)]),
    (
        "power",
        &[
            plain("power1In", "Sets off gently and leaves at speed.", |_| Ease::Power1In),
            plain("power1Out", "Slows down gently as it arrives.", |_| Ease::Power1Out),
            plain("power1InOut", "Starts and stops gently.", |_| Ease::Power1InOut),
            plain("power2In", "Starts slowly and clearly gathers speed.", |_| Ease::Power2In),
            plain("power2Out", "Starts fast and settles softly.", |_| Ease::Power2Out),
            plain("power2InOut", "Starts and stops softly and hurries in between.", |_| Ease::Power2InOut),
            plain("power3In", "Hesitates, then leaves fast.", |_| Ease::Power3In),
            plain("power3Out", "Starts very fast and takes long to settle.", |_| Ease::Power3Out),
            plain("power3InOut", "Hesitates, crosses quickly and takes long to settle.", |_| Ease::Power3InOut),
            plain("power4In", "Hardly moves at first, then shoots off.", |_| Ease::Power4In),
            plain("power4Out", "Is nearly there at once, then glides to a stop.", |_| Ease::Power4Out),
            plain("power4InOut", "Hardly moves, shoots across and glides to a stop.", |_| Ease::Power4InOut),
        ],
    ),
    (
        "expo",
        &[
            plain("expoIn", "Stands almost still, then is gone.", |_| Ease::ExpoIn),
            plain("expoOut", "Shoots in and brakes hard, the sharpest way to arrive.", |_| Ease::ExpoOut),
            plain("expoInOut", "Stands almost still, snaps across and stands again.", |_| Ease::ExpoInOut),
        ],
    ),
    (
        "sine",
        &[
            plain("sineIn", "Gathers speed so gently that it hardly shows.", |_| Ease::SineIn),
            plain("sineOut", "Slows down so gently that it hardly shows.", |_| Ease::SineOut),
            plain("sineInOut", "Sways calmly from side to side, good for something that repeats.", |_| Ease::SineInOut),
        ],
    ),
    (
        "circ",
        &[
            plain("circIn", "Rolls off slowly and ends in a sudden rush.", |_| Ease::CircIn),
            plain("circOut", "Bursts off and then brakes evenly until it stands.", |_| Ease::CircOut),
            plain("circInOut", "Rolls off slowly, rushes through the middle and rolls out.", |_| Ease::CircInOut),
        ],
    ),
    (
        "back",
        &[
            plain("back2Out", "Goes a little too far and comes back, the same as backOut(2).", |_| Ease::Back2Out),
            with_numbers("backIn", "Draws back first, then leaves at speed.", OVERSHOOT, |n| Ease::BackIn(n[0])),
            with_numbers("backOut", "Goes a little too far and comes back.", OVERSHOOT, |n| Ease::BackOut(n[0])),
            with_numbers("backInOut", "Draws back, crosses, goes a little too far and comes back.", OVERSHOOT, |n| Ease::BackInOut(n[0])),
        ],
    ),
    (
        "bounce",
        &[
            plain("bounceIn", "Hops higher and higher, then takes off.", |_| Ease::BounceIn),
            plain("bounceOut", "Falls and bounces like a ball until it lies still.", |_| Ease::BounceOut),
            plain("bounceInOut", "Hops, takes off, lands and bounces until it lies still.", |_| Ease::BounceInOut),
        ],
    ),
    (
        "elastic",
        &[
            Spec {
                is_short: true,
                ..with_numbers("elasticIn", "Trembles more and more, then snaps away.", SWING, |n| Ease::ElasticIn(n[0], n[1]))
            },
            Spec {
                is_short: true,
                ..with_numbers("elasticOut", "Snaps past its place and trembles until it rests, like a plucked string.", SWING, |n| {
                    Ease::ElasticOut(n[0], n[1])
                })
            },
            Spec {
                is_short: true,
                ..with_numbers("elasticInOut", "Trembles, snaps across and trembles until it rests.", SLOW_SWING, |n| {
                    Ease::ElasticInOut(n[0], n[1])
                })
            },
        ],
    ),
    (
        "steps",
        &[with_numbers(
            "steps",
            "Jumps from step to step with nothing in between, like the hand of a clock.",
            &[number("n", [5.0, 1.0, 1000.0], WHOLE, "how many steps")],
            |n| Ease::Steps(n[0] as u16),
        )],
    ),
    (
        "spring",
        &[with_numbers(
            "spring",
            "Starts from rest and swings into its place like something with weight.",
            &[number("damping", [0.5, 0.1, 1.0], "", "how soon it stops swinging; at 1 it never swings")],
            |n| Ease::Spring(n[0]),
        )],
    ),
    (
        "bezier",
        &[with_numbers(
            "bezier",
            "A curve of your own as in CSS, by its two handles.",
            &[
                // Time cannot run backwards, the value may overshoot.
                number("x1", [0.2, 0.0, 1.0], "", "when the first handle pulls"),
                number("y1", [0.8, -10.0, 10.0], "", "how far the first handle pulls"),
                number("x2", [0.2, 0.0, 1.0], "", "when the second handle pulls"),
                number("y2", [1.0, -10.0, 10.0], "", "how far the second handle pulls"),
            ],
            |n| Ease::Bezier(n[0], n[1], n[2], n[3]),
        )],
    ),
];

fn all() -> impl Iterator<Item = &'static Spec> {
    FAMILIES.iter().flat_map(|(_, eases)| *eases)
}

/// The usual number, the least and the most.
fn limits(param: &Param) -> [f32; 3] {
    let Takes::Number { usual, least, most } = param.takes else { unreachable!("an ease takes numbers") };
    [usual, least, most]
}

impl Spec {
    fn usual(&self) -> Ease {
        (self.with)(&self.params.iter().map(|param| limits(param)[0]).collect::<Vec<_>>())
    }

    /// The ease with these numbers, if they are as many as it takes and within their limits.
    fn given(&self, given: &[f32]) -> Option<Ease> {
        let is_enough = given.len() == self.params.len() || self.is_short && given.len() < self.params.len();
        let number = |(i, param): (usize, &Param)| {
            let [usual, least, most] = limits(param);
            Some(given.get(i).copied().unwrap_or(usual)).filter(|n| (least..=most).contains(n))
        };
        let numbers = self.params.iter().enumerate().map(number).collect::<Option<Vec<f32>>>()?;
        let ease = (self.with)(&numbers);
        // Half a step would be lost.
        (is_enough && ease.numbers() == numbers).then_some(ease)
    }
}

/// Every ease by its family, as JSON for the editor and for agents.
pub fn told() -> Value {
    let one = |spec: &Spec| json!({ "name": String::from(spec.usual()), "about": spec.about, "params": told_params(spec.params) });
    let family = |(name, eases): &(&str, &[Spec])| json!({ "family": name, "eases": eases.iter().map(one).collect::<Vec<_>>() });
    FAMILIES.iter().map(family).collect()
}

/// Every name with its numbers and their limits, in one line.
fn known() -> String {
    let family = |(_, eases): &(&str, &[Spec])| {
        let name = |spec: &Spec| match spec.params {
            [] => spec.name.to_string(),
            params => format!("{}({})", spec.name, params.iter().map(|param| param.name).collect::<Vec<_>>().join(",")),
        };
        let limit = |param: &Param| {
            let [_, least, most] = limits(param);
            format!("{} from {least} to {most}", param.name)
        };
        let names = eases.iter().map(name).collect::<Vec<_>>().join(", ");
        match eases.last().map_or(&[][..], |spec| spec.params) {
            [] => names,
            params => format!("{names} with {}", params.iter().map(limit).collect::<Vec<_>>().join(", ")),
        }
    };
    FAMILIES.iter().map(family).collect::<Vec<_>>().join("; ")
}

impl TryFrom<String> for Ease {
    type Error = String;

    fn try_from(text: String) -> std::result::Result<Self, String> {
        let read = || {
            let (name, numbers) = match text.split_once('(') {
                Some((name, rest)) => {
                    (name, rest.strip_suffix(')')?.split(',').map(|n| n.trim().parse().ok()).collect::<Option<Vec<f32>>>()?)
                }
                None => (text.as_str(), Vec::new()),
            };
            all().find(|spec| spec.name == name)?.given(&numbers)
        };
        read().ok_or_else(|| format!("unknown ease \"{text}\"; known: {}", known()))
    }
}

impl From<Ease> for String {
    fn from(ease: Ease) -> String {
        let same = |spec: &&Spec| std::mem::discriminant(&spec.usual()) == std::mem::discriminant(&ease);
        let name = all().find(same).expect("every ease is listed").name;
        match &ease.numbers()[..] {
            [] => name.into(),
            numbers => format!("{name}({})", numbers.iter().map(f32::to_string).collect::<Vec<_>>().join(",")),
        }
    }
}

impl Ease {
    fn numbers(self) -> Vec<f32> {
        match self {
            Ease::BackIn(n) | Ease::BackOut(n) | Ease::BackInOut(n) | Ease::Spring(n) => vec![n],
            Ease::ElasticIn(a, b) | Ease::ElasticOut(a, b) | Ease::ElasticInOut(a, b) => vec![a, b],
            Ease::Steps(n) => vec![n.into()],
            Ease::Bezier(a, b, c, d) => vec![a, b, c, d],
            _ => Vec::new(),
        }
    }

    /// Same curves as GSAP 3, and a spring.
    pub fn apply(self, p: f32) -> f32 {
        use std::f32::consts::{FRAC_PI_2, PI, TAU};
        let q = 1.0 - p;
        // An in-out curve is the in curve on the first half and its mirror image on the second.
        let in_out = |curve: &dyn Fn(f32) -> f32| if p < 0.5 { curve(p * 2.0) / 2.0 } else { 1.0 - curve(q * 2.0) / 2.0 };
        let expo = |p: f32| 2f32.powf(10.0 * (p - 1.0)) * p + p.powi(6) * (1.0 - p);
        let circ = |p: f32| 1.0 - (1.0 - p * p).sqrt();
        let back = |p: f32, over: f32| p * p * ((over + 1.0) * p - over);
        // Four parabolas, seen from the end: each bounce is lower than the one before.
        let bounce = |p: f32| {
            let hop = |middle: f32, floor: f32| 1.0 - (7.5625 * (1.0 - p - middle / 2.75).powi(2) + floor);
            match (1.0 - p) * 2.75 {
                n if n < 1.0 => hop(0.0, 0.0),
                n if n < 2.0 => hop(1.5, 0.75),
                n if n < 2.5 => hop(2.25, 0.9375),
                _ => hop(2.625, 0.984375),
            }
        };
        let elastic = |p: f32, amplitude: f32, period: f32| {
            // It would still be moving a little.
            if p <= 0.0 {
                return 0.0;
            }
            let delay = period / TAU * (1.0 / amplitude).asin();
            -amplitude * 2f32.powf(-10.0 * (1.0 - p)) * ((1.0 - p - delay) * TAU / period).sin()
        };
        match self {
            Ease::None => p,
            Ease::Power1In => p * p,
            Ease::Power1Out => 1.0 - q * q,
            Ease::Power1InOut => in_out(&|p| p * p),
            Ease::Power2In => p.powi(3),
            Ease::Power2Out => 1.0 - q.powi(3),
            Ease::Power2InOut => in_out(&|p| p.powi(3)),
            Ease::Power3In => p.powi(4),
            Ease::Power3Out => 1.0 - q.powi(4),
            Ease::Power3InOut => in_out(&|p| p.powi(4)),
            Ease::Power4In => p.powi(5),
            Ease::Power4Out => 1.0 - q.powi(5),
            Ease::Power4InOut => in_out(&|p| p.powi(5)),
            Ease::ExpoIn => expo(p),
            Ease::ExpoOut => 1.0 - expo(q),
            Ease::ExpoInOut => in_out(&expo),
            Ease::SineIn => 1.0 - (p * FRAC_PI_2).cos(),
            Ease::SineOut => (p * FRAC_PI_2).sin(),
            Ease::SineInOut => (1.0 - (p * PI).cos()) / 2.0,
            Ease::CircIn => circ(p),
            Ease::CircOut => 1.0 - circ(q),
            Ease::CircInOut => in_out(&circ),
            Ease::BackIn(over) => back(p, over),
            Ease::BackOut(over) => (p - 1.0) * (p - 1.0) * ((over + 1.0) * (p - 1.0) + over) + 1.0,
            Ease::BackInOut(over) => in_out(&|p| back(p, over)),
            Ease::Back2Out => Ease::BackOut(2.0).apply(p),
            Ease::BounceIn => bounce(p),
            Ease::BounceOut => 1.0 - bounce(q),
            Ease::BounceInOut => in_out(&bounce),
            Ease::ElasticIn(amplitude, period) => elastic(p, amplitude, period),
            Ease::ElasticOut(amplitude, period) => 1.0 - elastic(q, amplitude, period),
            Ease::ElasticInOut(amplitude, period) => in_out(&|p| elastic(p, amplitude, period)),
            // As in GSAP, the first and the last value stay as long as the others.
            Ease::Steps(n) => (p * (f32::from(n) + 1.0)).floor().min(n.into()) / f32::from(n),
            Ease::Spring(damping) => {
                // Fades as fast as an elastic ease, so weak damping means quicker swings and not a longer way to rest.
                let fades = 10.0 * std::f32::consts::LN_2;
                let turns = fades * (1.0 - damping * damping).sqrt() / damping;
                let left = |p: f32| {
                    let sway = if turns > 0.0 { (turns * p).sin() / turns } else { p };
                    (-fades * p).exp() * ((turns * p).cos() + fades * sway)
                };
                // What is left at the end is taken away bit by bit, without a push at the start.
                1.0 - (left(p) - left(1.0) * p * p)
            }
            Ease::Bezier(a, b, c, d) => {
                let at = |u: f32, first: f32, second: f32| {
                    let v = 1.0 - u;
                    3.0 * v * v * u * first + 3.0 * v * u * u * second + u * u * u
                };
                // The time only grows along the curve, so halving finds its place.
                let (mut low, mut high) = (0.0f32, 1.0f32);
                for _ in 0..24 {
                    let middle = (low + high) / 2.0;
                    if at(middle, a, c) < p {
                        low = middle;
                    } else {
                        high = middle;
                    }
                }
                at((low + high) / 2.0, b, d)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ease(name: &str) -> Ease {
        Ease::try_from(name.to_string()).unwrap_or_else(|e| panic!("{e}"))
    }

    fn near(name: &str, p: f32, want: f32) {
        let got = ease(name).apply(p);
        assert!((got - want).abs() < 2e-5, "{name} at {p} is {got}, not {want}");
    }

    /// The numbers are those of `gsap.parseEase` in GSAP 3.15.
    #[test]
    fn curves_are_those_of_gsap() {
        const AT: [f32; 7] = [0.1, 0.25, 0.4, 0.5, 0.6, 0.75, 0.9];
        for (name, want) in [
            ("power4In", [0.00001, 0.0009766, 0.01024, 0.03125, 0.07776, 0.2373047, 0.59049]),
            ("power4Out", [0.40951, 0.7626953, 0.92224, 0.96875, 0.98976, 0.9990234, 0.99999]),
            ("power4InOut", [0.00016, 0.015625, 0.16384, 0.5, 0.83616, 0.984375, 0.99984]),
            ("expoInOut", [0.0004162, 0.0117188, 0.1262144, 0.5, 0.8737856, 0.9882813, 0.9995838]),
            ("circIn", [0.0050126, 0.0317542, 0.0834849, 0.1339746, 0.2, 0.3385622, 0.5641101]),
            ("circOut", [0.4358899, 0.6614378, 0.8, 0.8660254, 0.9165151, 0.9682458, 0.9949874]),
            ("circInOut", [0.0101021, 0.0669873, 0.2, 0.5, 0.8, 0.9330127, 0.9898979]),
            ("backInOut(1.7)", [-0.0232, -0.04375, 0.1472, 0.5, 0.8528, 1.04375, 1.0232]),
            ("backInOut(3)", [-0.044, -0.125, 0.064, 0.5, 0.936, 1.125, 1.044]),
            ("bounceIn", [0.011875, 0.0273438, 0.2275, 0.234375, 0.09, 0.5273438, 0.924375]),
            ("bounceOut", [0.075625, 0.4726563, 0.91, 0.765625, 0.7725, 0.9726563, 0.988125]),
            ("bounceInOut", [0.03, 0.1171875, 0.34875, 0.5, 0.65125, 0.8828125, 0.97]),
            ("elasticIn(1,0.3)", [0.0019531, -0.0055243, 0.015625, -0.015625, -0.03125, 0.0883883, -0.25]),
            ("elasticOut(1,0.3)", [1.25, 0.9116117, 1.03125, 1.015625, 0.984375, 1.0055243, 0.9980469]),
            ("elasticInOut(1,0.3)", [-0.0009766, -0.0078125, -0.0625, 0.5, 1.0625, 1.0078125, 1.0009766]),
            ("elasticInOut(1,0.45)", [0.0003392, 0.0119694, -0.1174616, 0.5, 1.1174616, 0.9880306, 0.9996608]),
            ("elasticOut(1.5,0.4)", [1.559017, 0.9852458, 0.9375, 1.0349386, 1.015625, 0.9917264, 1.0021837]),
            ("steps(1)", [0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]),
            ("steps(4)", [0.0, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0]),
            ("steps(5)", [0.0, 0.2, 0.4, 0.6, 0.6, 0.8, 1.0]),
        ] {
            AT.into_iter().zip(want).for_each(|(p, want)| near(name, p, want));
            near(name, 0.0, 0.0);
            assert_eq!(ease(name).apply(1.0), 1.0, "{name} ends at 1");
        }
    }

    /// A real spring that starts from rest, whose motion fades to a thousandth by the end.
    #[test]
    fn a_spring_follows_physics() {
        for damping in [0.1f32, 0.2, 0.35, 0.5, 0.7, 0.9, 1.0] {
            let spring = ease(&format!("spring({damping})"));
            assert_eq!((spring.apply(0.0), spring.apply(1.0)), (0.0, 1.0), "{damping}");
            // From rest the way grows with the square of the time.
            let soon = 0.01 * damping;
            let growth = spring.apply(2.0 * soon) / spring.apply(soon);
            assert!((growth - 4.0).abs() < 0.3, "{damping}: twice the time goes {growth} times as far");
            let values: Vec<f32> = (0..=2000).map(|i| spring.apply(i as f32 / 2000.0)).collect();
            let peak = values.iter().copied().fold(0.0, f32::max);
            let want = 1.0 + (-std::f32::consts::PI * damping / (1.0 - damping * damping).sqrt()).exp();
            assert!((peak - want).abs() < 0.004, "{damping}: the first swing reaches {peak}, not {want}");
            assert!(values[1900..].iter().all(|value| (value - 1.0).abs() < 0.005), "{damping} is still moving");
            assert!(values.windows(2).all(|pair| (pair[1] - pair[0]).abs() < 0.03), "{damping} jumps");
        }
        let calm: Vec<f32> = (0..=2000).map(|i| ease("spring(1)").apply(i as f32 / 2000.0)).collect();
        assert!(calm.windows(2).all(|pair| pair[0] <= pair[1] + 1e-6), "without swinging it never turns back");
    }

    /// Holds for every ease that is ever added.
    #[test]
    fn every_ease_is_whole() {
        let mut names = Vec::new();
        for family in told().as_array().unwrap() {
            assert!(family["family"].is_string(), "{family}");
            for one in family["eases"].as_array().unwrap() {
                let name = one["name"].as_str().unwrap();
                assert_eq!(String::from(ease(name)), name, "a name can be used as it stands");
                let short = name.split('(').next().unwrap();
                assert!(!names.contains(&short.to_string()), "{short} is there twice");
                names.push(short.to_string());
                let about = one["about"].as_str().unwrap();
                assert!(about.ends_with('.') && about.len() < 90, "{name}: `about` is one short sentence");

                let written = |numbers: &[f32]| match numbers {
                    [] => short.to_string(),
                    _ => format!("{short}({})", numbers.iter().map(f32::to_string).collect::<Vec<_>>().join(",")),
                };
                let number = |param: &Value, of: &str| param[of].as_f64().unwrap() as f32;
                let params = one["params"].as_array().unwrap();
                let usual: Vec<f32> = params.iter().map(|param| number(param, "usual")).collect();
                assert_eq!(written(&usual), name, "the name shows the usual numbers");
                let mut tried = vec![usual.clone()];
                for (i, param) in params.iter().enumerate() {
                    let with =
                        |n: f32| usual.iter().enumerate().map(|(other, usual)| if other == i { n } else { *usual }).collect::<Vec<_>>();
                    let (least, most) = (number(param, "least"), number(param, "most"));
                    tried.extend([with(least), with(most)]);
                    for n in [least - 0.01, most + 0.01] {
                        assert!(Ease::try_from(written(&with(n))).is_err(), "{} is beyond its limits", written(&with(n)));
                    }
                }
                for name in tried.iter().map(|numbers| written(numbers)) {
                    near(&name, 0.0, 0.0);
                    near(&name, 1.0, 1.0);
                    assert!((0..=1000).all(|i| ease(&name).apply(i as f32 / 1000.0).is_finite()), "{name}");
                }
            }
        }
        assert_eq!(names.len(), 35, "{names:?}");
    }

    #[test]
    fn the_list_has_numbers_and_words() {
        let told = told();
        let families: Vec<&str> = told.as_array().unwrap().iter().map(|family| family["family"].as_str().unwrap()).collect();
        assert_eq!(families, ["none", "power", "expo", "sine", "circ", "back", "bounce", "elastic", "steps", "spring", "bezier"]);
        let elastic = &told[7]["eases"][2];
        assert_eq!(elastic["name"], "elasticInOut(1,0.45)");
        let period = &elastic["params"][1];
        assert_eq!((period["name"].as_str(), period["takes"].as_str()), (Some("period"), Some("number")));
        assert_eq!(["usual", "least", "most"].map(|of| period[of].as_f64().unwrap() as f32), [0.45, 0.05, 2.0]);
        assert_eq!(told[1]["eases"][0]["params"], json!([]));
    }

    #[test]
    fn elastic_has_usual_numbers() {
        for (short, whole) in [
            ("elasticIn", "elasticIn(1,0.3)"),
            ("elasticOut", "elasticOut(1,0.3)"),
            ("elasticInOut", "elasticInOut(1,0.45)"),
            ("elasticOut(2)", "elasticOut(2,0.3)"),
        ] {
            assert_eq!(String::from(ease(short)), whole);
        }
    }

    #[test]
    fn names_come_back() {
        let plain = "none power1In power1Out power1InOut power2In power2Out power2InOut power3In power3Out power3InOut power4In power4Out \
            power4InOut expoIn expoOut expoInOut sineIn sineOut sineInOut circIn circOut circInOut back2Out bounceIn bounceOut bounceInOut";
        let numbered = "backIn(1.7) backOut(0) backInOut(100) elasticIn(1,0.3) elasticOut(1.5,0.4) elasticInOut(10,2) steps(1) steps(12) spring(0.1) spring(1) \
            bezier(0.25,0.1,0.25,1)";
        for name in plain.split_whitespace().chain(numbered.split_whitespace()) {
            assert_eq!(String::from(ease(name)), name);
        }
        assert_eq!(String::from(ease("elasticOut(1.5, 0.4)")), "elasticOut(1.5,0.4)");
    }

    #[test]
    fn wrong_numbers_are_refused() {
        for name in [
            "power4In(2)",
            "backInOut",
            "backInOut(-1)",
            "elasticOut()",
            "elasticOut(0.5,0.3)",
            "elasticOut(1,0)",
            "elasticOut(1,0.3,1)",
            "elasticIn(nan)",
            "spring",
            "spring(0.05)",
            "spring(1.01)",
            "steps",
            "steps(0)",
            "steps(2.5)",
            "steps(1e9)",
            "steps(4",
        ] {
            let error = Ease::try_from(name.to_string()).expect_err(name);
            for part in [name, "power4InOut", "backInOut(n)", "elasticOut(amplitude,period)", "period from 0.05 to 2", "steps(n)"] {
                assert!(error.contains(part), "{part:?} is not in: {error}");
            }
        }
    }
}
