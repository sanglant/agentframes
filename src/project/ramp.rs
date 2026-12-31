//! Speeds that are made for somebody: ready curves over all that plays, and a part that is slower or faster than the rest. Both only
//! write the points that a person could write as well.

use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};

use super::pace::{self, Point, Speed};
use crate::model::Ease;

/// A curve by its points: the share of the file that plays, and how fast it is there against the others.
struct Curve {
    name: &'static str,
    title: &'static str,
    about: &'static str,
    points: &'static [(f64, f64, Ease)],
}

const SOFT: Ease = Ease::Bezier(0.5, 0.0, 0.5, 1.0);
const HARD: Ease = Ease::Bezier(0.8, 0.0, 0.2, 1.0);
const EVEN: Ease = Ease::None;

const CURVES: &[Curve] = &[
    Curve {
        name: "montage",
        title: "Montage",
        about: "fast and slow in turns",
        points: &[(0.0, 0.8, EVEN), (0.18, 3.5, SOFT), (0.38, 0.5, SOFT), (0.58, 3.5, SOFT), (0.78, 0.5, SOFT), (1.0, 1.6, SOFT)],
    },
    Curve {
        name: "hero",
        title: "Hero",
        about: "slow in the middle, fast before and after it",
        points: &[(0.0, 1.2, EVEN), (0.24, 3.0, SOFT), (0.42, 0.4, SOFT), (0.58, 0.4, EVEN), (0.76, 3.0, SOFT), (1.0, 1.2, SOFT)],
    },
    Curve {
        name: "bullet",
        title: "Bullet",
        about: "very fast, then suddenly nearly still, and off again",
        points: &[(0.3, 5.0, EVEN), (0.42, 0.25, HARD), (0.56, 0.25, EVEN), (0.68, 5.0, HARD)],
    },
    Curve {
        name: "jump-cut",
        title: "Jump cut",
        about: "even, with a rush over the middle",
        points: &[(0.3, 1.0, EVEN), (0.5, 6.0, HARD), (0.7, 1.0, HARD)],
    },
    Curve {
        name: "flash-in",
        title: "Flash in",
        about: "rushes in and slows down",
        points: &[(0.1, 5.0, EVEN), (0.5, 0.7, Ease::Bezier(0.3, 0.0, 0.2, 1.0))],
    },
    Curve {
        name: "flash-out",
        title: "Flash out",
        about: "slow at first, then it rushes away",
        points: &[(0.5, 0.7, EVEN), (0.9, 5.0, Ease::Bezier(0.8, 0.0, 0.7, 1.0))],
    },
];

/// Seconds of the file on each side of a part in which the speed goes there and back.
pub const EDGE: f64 = 0.3;
/// Less than this cannot be seen as a part, and points this close are the same.
const LEAST: f64 = 0.02;

/// Every ready curve, for the editor and for agents.
pub fn told() -> Value {
    let points = |curve: &Curve| -> Vec<Value> { curve.points.iter().map(|(share, rate, ease)| json!([share, rate, ease])).collect() };
    CURVES.iter().map(|own| json!({ "name": own.name, "title": own.title, "about": own.about, "points": points(own) })).collect()
}

/// What is wanted of a speed.
#[derive(Clone, Debug, PartialEq)]
pub struct Wish {
    pub shape: Shape,
    /// What follows moves, because more or less time is needed. Otherwise it plays for as long as before.
    pub moves: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// Points whose `at` are shares of the file that plays.
    Curve(Vec<Point>),
    /// The seconds of the file from one to the other at a rate, with so many before and after them to get there.
    Part { from: f64, to: f64, rate: f64, soft: f64 },
}

impl Wish {
    /// From the values of a command, of a tool or of the editor: `curve`, or `from`, `to`, `rate` and `soft`; and `after`.
    pub fn of(given: &Value) -> Result<Wish> {
        let number = |key: &str| match &given[key] {
            Value::Null => Ok(None),
            value => value.as_f64().map(Some).with_context(|| format!("`{key}` must be a number")),
        };
        let shape = if given["curve"].is_null() {
            let needed = |key: &str| number(key)?.with_context(|| format!("`{key}` is missing: give `curve`, or `from`, `to` and `rate`"));
            Shape::Part { from: needed("from")?, to: needed("to")?, rate: needed("rate")?, soft: number("soft")?.unwrap_or(EDGE) }
        } else {
            ensure!(
                ["from", "to", "rate", "soft"].iter().all(|key| given[*key].is_null()),
                "give either `curve`, or a part with its `rate`"
            );
            Shape::Curve(curve(&given["curve"])?)
        };
        let moves = match given["after"].as_str() {
            Some("moves") => true,
            Some("stays") => false,
            None if given["after"].is_null() => matches!(shape, Shape::Part { .. }),
            _ => bail!("`after` is moves or stays"),
        };
        Ok(Wish { shape, moves })
    }
}

/// A ready curve by its name, or one of somebody's own as `[share, rate, ease]`.
fn curve(given: &Value) -> Result<Vec<Point>> {
    if let Some(name) = given.as_str() {
        let own = CURVES.iter().find(|own| own.name == name).with_context(|| {
            let known: Vec<&str> = CURVES.iter().map(|own| own.name).collect();
            format!("there is no curve \"{name}\"; known: {}", known.join(", "))
        })?;
        return Ok(own.points.iter().map(|(at, rate, ease)| Point { at: *at, rate: *rate, ease: *ease }).collect());
    }
    let wrong = "`curve` is a name, or a list of [share of what plays from 0 to 1, rate, ease]";
    let list = given.as_array().filter(|list| !list.is_empty()).context(wrong)?;
    let points = list.iter().map(|one| {
        let (at, rate) = (one[0].as_f64().context(wrong)?, one[1].as_f64().context(wrong)?);
        let ease = if one[2].is_null() { SOFT } else { serde_json::from_value(one[2].clone()).context(wrong)? };
        ensure!((0.0..=1.0).contains(&at), wrong);
        Ok(Point { at, rate, ease })
    });
    let points = points.collect::<Result<Vec<Point>>>()?;
    sound(&points)?;
    Ok(points)
}

fn sound(points: &[Point]) -> Result<()> {
    let speed = Speed { points: points.to_vec(), pitch: Default::default(), frames: Default::default() };
    match speed.faults().into_iter().next() {
        Some((message, fix)) => bail!("{message}: {fix}"),
        None => Ok(()),
    }
}

/// A speed that was made.
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    pub points: Vec<Point>,
    /// How many seconds it plays longer than before.
    pub gains: f64,
    /// The second of the file at which it is over.
    pub end: f64,
}

impl Made {
    /// The points as they are written, rounded and without the usual ease.
    pub fn rate(&self) -> Value {
        let one = |point: &Point| {
            let mut told = json!({ "at": rounded(point.at), "rate": fine(point.rate) });
            if point.ease != pace::glide() {
                told["ease"] = json!(point.ease);
            }
            told
        };
        self.points.iter().map(one).collect()
    }
}

/// Thousandths of a second.
fn rounded(n: f64) -> f64 {
    (n * 1000.0).round() / 1000.0
}

/// Finer than times, or a long file would be over a frame too early.
fn fine(rate: f64) -> f64 {
    (rate * 10000.0).round() / 10000.0
}

/// Points for a file that plays from one second to another at the speed `now`, and has `whole` seconds.
pub fn made(now: Option<&Speed>, (from, end): (f64, f64), whole: f64, wish: &Wish) -> Result<Made> {
    ensure!(end - from >= 2.0 * LEAST, "too little of the file plays for that");
    let before = pace::takes(now, from, end);
    let of = |points: &[Point]| Speed { points: points.to_vec(), pitch: Default::default(), frames: Default::default() };
    let (points, end) = match &wish.shape {
        Shape::Curve(shares) => {
            let laid = |k: f64| -> Vec<Point> {
                let least = *pace::LIMITS.start();
                let one = |own: &Point| Point {
                    at: rounded(from + own.at * (end - from)),
                    rate: fine(own.rate * k).clamp(least, *pace::LIMITS.end()),
                    ease: own.ease,
                };
                shares.iter().map(one).collect()
            };
            if wish.moves {
                (laid(1.0), end)
            } else {
                // Rates that would be too fast or too slow stay at the limit, so the factor is looked for.
                let (mut low, mut high) = (0.001f64, 1000.0f64);
                for _ in 0..60 {
                    let middle = (low * high).sqrt();
                    if pace::takes(Some(&of(&laid(middle))), from, end) > before {
                        low = middle;
                    } else {
                        high = middle;
                    }
                }
                (laid(high), end)
            }
        }
        Shape::Part { from: a, to: b, rate, soft } => {
            let points = part(now, (from, end), (*a, *b), *rate, *soft)?;
            let stop = if wish.moves { end } else { pace::reaches(Some(&of(&points)), from, before).min(whole.max(end)) };
            (points, stop)
        }
    };
    sound(&points)?;
    let gains =
        if matches!(wish.shape, Shape::Curve(_)) && !wish.moves { 0.0 } else { pace::takes(Some(&of(&points)), from, end) - before };
    Ok(Made { points, gains: if gains.abs() < 1e-3 { 0.0 } else { gains }, end })
}

/// The points of `now` with a part at another rate. What lies outside it and its edges plays as before.
fn part(now: Option<&Speed>, (from, end): (f64, f64), (a, b): (f64, f64), rate: f64, soft: f64) -> Result<Vec<Point>> {
    ensure!((0.0..=60.0).contains(&soft), "`soft` must be from 0 to 60 s of the file");
    ensure!(
        a >= from - LEAST && b <= end + LEAST && b - a >= LEAST,
        "the part must lie in what plays of the file, from second {} to {}",
        rounded(from),
        rounded(end)
    );
    let known = now.map_or(&[] as &[Point], |speed| &speed.points);
    let (left, right) = ((a - soft).max(from), (b + soft).min(end));
    let mut points = Vec::new();
    // A part that begins with the film of it has no way in, and one that lasts to its end none out.
    if a - from >= LEAST {
        points.extend(known.iter().take_while(|point| point.at < left - 1e-3).copied());
        let old = rate_at(known, left, true);
        points.push(Point { at: left, rate: old.0, ease: old.1 });
    }
    points.push(Point { at: a.max(from), rate, ease: pace::glide() });
    points.push(Point { at: b.min(end), rate, ease: Ease::None });
    if end - b >= LEAST {
        let old = rate_at(known, right, false);
        points.push(Point { at: right, rate: old.0, ease: pace::glide() });
        let later = known.iter().skip_while(|point| point.at <= right + 1e-3).copied();
        points.extend(later.enumerate().map(|(i, point)| if i == 0 { Point { ease: old.2, ..point } } else { point }));
    }
    Ok(points)
}

/// The rate at a second of the file, and the eases of the way there from the point before and of the way on to the next. Where it jumps,
/// `is_before` asks for the rate that comes first.
fn rate_at(points: &[Point], at: f64, is_before: bool) -> (f64, Ease, Ease) {
    let i = points.partition_point(|point| if is_before { point.at < at - 1e-6 } else { point.at <= at });
    match (i.checked_sub(1).map(|i| points[i]), points.get(i)) {
        (None, None) => (1.0, pace::glide(), pace::glide()),
        (None, Some(next)) => (next.rate, pace::glide(), next.ease),
        (Some(last), None) => (last.rate, pace::glide(), pace::glide()),
        (Some(a), Some(b)) => {
            let share = (at - a.at) / (b.at - a.at);
            (a.rate + (b.rate - a.rate) * value(b.ease, share), piece(b.ease, 0.0, share), piece(b.ease, share, 1.0))
        }
    }
}

fn value(ease: Ease, share: f64) -> f64 {
    f64::from(ease.apply(share as f32))
}

/// A piece of an ease as an ease of its own: the handles that keep its slope at both ends and come closest to it between them.
fn piece(ease: Ease, from: f64, to: f64) -> Ease {
    let (a, b) = (value(ease, from), value(ease, to));
    if ease == Ease::None || to - from >= 1.0 || (b - a).abs() < 1e-4 {
        return ease;
    }
    let own = |u: f64| (value(ease, from + (to - from) * u) - a) / (b - a);
    let small = 0.02;
    let slope = |x: f64, by: f64| ((-3.0 * own(x) + 4.0 * own(x + by) - own(x + 2.0 * by)) / (2.0 * by)).max(0.0);
    let (first, last) = (slope(0.0, small), slope(1.0, -small));
    let wanted: Vec<(f32, f64)> = (1..16).map(|n| f64::from(n) / 16.0).map(|u| (u as f32, own(u))).collect();
    let mut best = (f64::INFINITY, Ease::None);
    for n in 0..=20 {
        for m in 0..=20 {
            let (x, z) = (f64::from(n) / 20.0, f64::from(m) / 20.0);
            let short = |n: f64| (n.clamp(0.0, 1.0) * 100.0).round() as f32 / 100.0;
            let tried = Ease::Bezier(short(x), short(first * x), short(z), short(1.0 - last * (1.0 - z)));
            let off = wanted.iter().map(|(u, value)| (f64::from(tried.apply(*u)) - value).abs()).fold(0.0, f64::max);
            if off < best.0 {
                best = (off, tried);
            }
        }
    }
    best.1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn speed(value: Value) -> Speed {
        serde_json::from_value(value).unwrap()
    }
    fn wish(value: Value) -> Wish {
        Wish::of(&value).unwrap()
    }
    /// The rate at a second of the file, worked out from what is written.
    fn rate(made: &Made, at: f64) -> f64 {
        rate_at(&speed(made.rate()).points, at, false).0
    }

    #[test]
    fn every_curve_plays_for_as_long_as_before() {
        for name in told().as_array().unwrap().iter().map(|own| own["name"].clone()) {
            for (now, from, end) in [(None, 0.0, 4.0), (Some(speed(json!(2))), 3.0, 40.0), (Some(speed(json!(0.2))), 1.0, 2.0)] {
                let before = pace::takes(now.as_ref(), from, end);
                let made = made(now.as_ref(), (from, end), 60.0, &wish(json!({ "curve": name }))).unwrap();
                let after = pace::takes(Some(&speed(made.rate())), from, end);
                assert!((after - before).abs() < 0.004 && (made.gains, made.end) == (0.0, end), "{name}: {after} instead of {before}");
                assert!(speed(made.rate()).faults().is_empty(), "{name}");
            }
        }
        let made = made(None, (0.0, 10.0), 10.0, &wish(json!({ "curve": "jump-cut", "after": "moves" }))).unwrap();
        assert!((pace::takes(Some(&speed(made.rate())), 0.0, 10.0) - 10.0 - made.gains).abs() < 1e-3 && made.gains < -1.0, "{made:?}");
        let own = wish(json!({ "curve": [[0.2, 1], [0.6, 4, "bezier(0.1,0.2,0.3,0.4)"]], "after": "moves" }));
        let made = super::made(None, (0.0, 10.0), 10.0, &own).unwrap();
        let wanted = json!([{ "at": 2.0, "rate": 1.0, "ease": "bezier(0.5,0,0.5,1)" }, { "at": 6.0, "rate": 4.0, "ease": "bezier(0.1,0.2,0.3,0.4)" }]);
        assert_eq!(made.rate(), wanted);
    }

    #[test]
    fn a_part_of_a_plain_file() {
        let made = made(None, (1.0, 9.0), 9.0, &wish(json!({ "from": 4, "to": 5, "rate": 0.25 }))).unwrap();
        let wanted = json!([{ "at": 3.7, "rate": 1.0 }, { "at": 4.0, "rate": 0.25 }, { "at": 5.0, "rate": 0.25, "ease": "none" }, { "at": 5.3, "rate": 1.0 }]);
        assert_eq!(made.rate(), wanted);
        assert!(made.gains > 3.0 && made.end == 9.0);
        // As long as before: less of the file is seen.
        let stays = super::made(None, (1.0, 9.0), 9.0, &wish(json!({ "from": 4, "to": 5, "rate": 0.25, "after": "stays" }))).unwrap();
        assert!(stays.points == made.points && stays.gains == 0.0 && (9.0 - stays.end - made.gains).abs() < 1e-6, "{stays:?}");
        // A fast part needs more of the file. Here there is one second more, and then nothing.
        let fast = wish(json!({ "from": 4, "to": 7, "rate": 3, "soft": 0, "after": "stays" }));
        let there = super::made(None, (1.0, 9.0), 20.0, &fast).unwrap();
        assert!((there.end - 11.0).abs() < 1e-6 && there.gains == 0.0, "{there:?}");
        let over = super::made(None, (1.0, 9.0), 10.0, &fast).unwrap();
        assert!((over.end - 10.0).abs() < 1e-6 && (over.gains + 1.0).abs() < 1e-6, "{over:?}");
    }

    #[test]
    fn a_part_leaves_the_rest_of_a_ramp_as_it_was() {
        let rates = json!([{ "at": 1, "rate": 1 }, { "at": 5, "rate": 4, "ease": "bezier(0.7,0,0.9,0.6)" }, { "at": 6, "rate": 4 }, { "at": 9, "rate": 0.5, "ease": "power4InOut" }]);
        let now = speed(rates);
        let made = made(Some(&now), (0.0, 10.0), 10.0, &wish(json!({ "from": 3, "to": 7, "rate": 0.4, "soft": 0.5 }))).unwrap();
        for n in 0..=100 {
            let at = f64::from(n) * 0.1;
            let (old, new) = (rate_at(&now.points, at, false).0, rate(&made, at));
            if (3.01..6.99).contains(&at) {
                assert!((new - 0.4).abs() < 1e-9, "{at}: {new}");
            } else if !(2.5..=7.5).contains(&at) {
                assert!((new - old).abs() < 0.05, "{at}: {new} instead of {old}");
            }
        }
        // Again is the same, but for what the first one took away.
        let again =
            super::made(Some(&speed(made.rate())), (0.0, 10.0), 10.0, &wish(json!({ "from": 3, "to": 7, "rate": 0.4, "soft": 0.5 })))
                .unwrap();
        assert_eq!(again.rate(), made.rate());
    }

    #[test]
    fn a_part_at_an_end_has_no_edge_there() {
        let part = |from: f64, to: f64| made(None, (2.0, 6.0), 9.0, &wish(json!({ "from": from, "to": to, "rate": 2 }))).unwrap().rate();
        assert_eq!(part(2.0, 3.0)[0], json!({ "at": 2.0, "rate": 2.0 }));
        assert_eq!(part(5.0, 6.0).as_array().unwrap().last().unwrap(), &json!({ "at": 6.0, "rate": 2.0, "ease": "none" }));
        // Close to it the edge is as long as there is room.
        assert_eq!(part(2.1, 3.0)[0], json!({ "at": 2.0, "rate": 1.0 }));
    }

    #[test]
    fn what_makes_no_sense_is_told() {
        for (given, words) in [
            (json!({}), "`from` is missing"),
            (json!({ "curve": "her" }), "known: montage, hero"),
            (json!({ "curve": "hero", "rate": 2 }), "either"),
            (json!({ "curve": [[2, 1]] }), "[share of what plays"),
            (json!({ "curve": [[0.5, 1], [0.6, 2, "backOut(1.7)"]] }), "beyond its ends"),
            (json!({ "curve": "hero", "after": "goes" }), "moves or stays"),
            (json!({ "from": 1, "to": "x", "rate": 2 }), "`to` must be a number"),
            (json!({ "from": 1, "to": 2, "rate": 20 }), "not from 0.1 to 10"),
            (json!({ "from": 0.5, "to": 2, "rate": 2 }), "from second 1 to 5"),
            (json!({ "from": 2, "to": 2, "rate": 2 }), "must lie in"),
            (json!({ "from": 2, "to": 3, "rate": 2, "soft": -1 }), "`soft` must be"),
        ] {
            let refused = Wish::of(&given).and_then(|wish| made(None, (1.0, 5.0), 5.0, &wish)).unwrap_err();
            assert!(format!("{refused:#}").contains(words), "{given}: {refused:#}");
        }
    }
}
