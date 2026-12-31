//! How fast a recording plays: the seconds of its file against those of the film. Everything that is written about a file (`in`, `out`,
//! `focus`, the points of a speed) stays in its own seconds, so a ramp stays on the moment that it was made for.

use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::read::{loose, Loose};
use crate::model::Ease;

/// The slowest and the fastest.
pub(super) const LIMITS: std::ops::RangeInclusive<f64> = 0.1..=10.0;
/// Pieces into which a glide from one speed to the next is taken apart.
const PIECES: usize = 48;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Speed {
    /// Never empty, in the order of its times. One alone is the same speed all the time.
    pub points: Vec<Point>,
    pub pitch: Pitch,
    pub frames: Frames,
}

/// From this second of the file on it plays at this rate; the way there from the point before begins at that one.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Point {
    pub at: f64,
    pub rate: f64,
    #[serde(default = "glide")]
    pub ease: Ease,
}

pub(super) fn glide() -> Ease {
    Ease::Power2InOut
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Pitch {
    #[default]
    Keep,
    /// Lower when slow, higher when fast, as on a record.
    Follow,
}

/// What shows between the frames of a recording, and instead of several.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Frames {
    /// The nearest one.
    #[default]
    Sharp,
    /// The mean of those that pass: blurred when fast, mixed when slow.
    Blend,
    /// New ones where it is slow, by the movement in the picture; the mean where it is fast.
    Flow,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SpeedParts {
    rate: Value,
    #[serde(default)]
    pitch: Pitch,
    #[serde(default)]
    frames: Frames,
}

impl Speed {
    fn even(rate: f64) -> Speed {
        Speed { points: vec![Point { at: 0.0, rate, ease: Ease::None }], pitch: Pitch::default(), frames: Frames::default() }
    }

    /// As it is written in a clip, video or track. `None` without one, and for one that cannot be read or changes nothing.
    pub fn of(item: &Value) -> Option<Speed> {
        serde_json::from_value::<Speed>(item.get("speed")?.clone()).ok().filter(|speed| speed.faults().is_empty() && !speed.is_plain())
    }

    pub fn is_plain(&self) -> bool {
        self.points.iter().all(|point| point.rate == 1.0)
    }

    pub fn faults(&self) -> Vec<(String, &'static str)> {
        let mut faults = Vec::new();
        if let Some(point) = self.points.iter().find(|point| !LIMITS.contains(&point.rate)) {
            faults
                .push((format!("a speed of {} is not from 0.1 to 10", point.rate), "1 is as recorded, 0.5 half as fast, 2 twice as fast"));
        }
        if self.points.iter().any(|point| !(0.0..=1e6).contains(&point.at)) || self.points.windows(2).any(|two| two[1].at < two[0].at) {
            faults.push((
                "the points of `speed` are not in the order of their times".into(),
                "sort them by `at`, in seconds of the file from 0 on",
            ));
        }
        if self.points.iter().any(|point| matches!(point.ease, Ease::Spring(_)) || !(-0.001..=1.001).contains(&furthest(point.ease))) {
            faults.push(("the ease of a speed goes beyond its ends".into(), "use one such as power2InOut or none"));
        }
        faults
    }

    /// Unless it changes nothing or makes no sense, which is told elsewhere.
    pub fn used(speed: &Option<Speed>) -> Option<&Speed> {
        speed.as_ref().filter(|speed| !speed.is_plain() && speed.faults().is_empty())
    }

    /// The slowest rate between these seconds of the file.
    pub fn slowest(&self) -> f64 {
        self.points.iter().map(|point| point.rate).fold(f64::INFINITY, f64::min)
    }
}

/// The value furthest from the way between 0 and 1.
fn furthest(ease: Ease) -> f64 {
    let values = (0..=40).map(|n| f64::from(ease.apply(n as f32 / 40.0)));
    values.fold(0.5, |far, value| if (value - 0.5).abs() > (far - 0.5_f64).abs() { value } else { far })
}

impl<'de> Loose<'de> for Speed {
    const EXPECTS: &'static str =
        "a rate such as 0.5, a list of {\"at\": second of the file, \"rate\": number}, or {\"rate\": one of these, \"pitch\", \"frames\"}";

    fn number(n: f64) -> Option<Self> {
        Some(Speed::even(n))
    }

    fn list<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let points = Vec::<Point>::deserialize(d)?;
        if points.is_empty() {
            return Err(D::Error::custom("an empty list says nothing; leave `speed` out"));
        }
        Ok(Speed { points, ..Speed::even(1.0) })
    }

    fn object<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let SpeedParts { rate, pitch, frames } = SpeedParts::deserialize(d)?;
        if rate.is_object() {
            return Err(D::Error::custom("`rate` is a number, or a list of {\"at\", \"rate\"}"));
        }
        let inside: Speed = loose(rate).map_err(D::Error::custom)?;
        Ok(Speed { pitch, frames, ..inside })
    }
}

impl<'de> Deserialize<'de> for Speed {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        loose(d)
    }
}

/// The seconds that have played against those of the file, from the moment on at which something starts.
#[derive(Clone, Debug, PartialEq)]
pub struct Pace {
    /// Played seconds and seconds of the file. Between two it goes in a straight line, and so on before the first and after the last.
    nodes: Vec<(f64, f64)>,
    first: f64,
    last: f64,
}

impl Pace {
    /// `start` is the second of the file that plays first.
    pub fn new(speed: &Speed, start: f64) -> Pace {
        let mut nodes = vec![(0.0, speed.points[0].at)];
        for two in speed.points.windows(2) {
            let (a, b) = (two[0], two[1]);
            let rate = |share: f64| a.rate + (b.rate - a.rate) * f64::from(b.ease.apply(share as f32));
            let step = (b.at - a.at) / PIECES as f64;
            for n in 0..PIECES {
                let (played, at) = nodes[nodes.len() - 1];
                // The middle of a piece stands for all of it.
                let own = rate((n as f64 + 0.5) / PIECES as f64).max(*LIMITS.start());
                if step > 0.0 {
                    nodes.push((played + step / own, at + step));
                }
            }
        }
        let (first, last) = (speed.points[0].rate, speed.points[speed.points.len() - 1].rate);
        let mut pace = Pace { nodes, first, last };
        let before = pace.played_at(start);
        pace.nodes.iter_mut().for_each(|node| node.0 -= before);
        pace
    }

    /// The second of the file that is seen or heard when so many have played. Before the start it goes on backwards.
    pub fn file_at(&self, played: f64) -> f64 {
        self.along(played, |node| node.0, |node| node.1, self.first, self.last)
    }

    pub fn played_at(&self, second: f64) -> f64 {
        self.along(second, |node| node.1, |node| node.0, 1.0 / self.first, 1.0 / self.last)
    }

    fn along(&self, at: f64, from: fn(&(f64, f64)) -> f64, to: fn(&(f64, f64)) -> f64, first: f64, last: f64) -> f64 {
        let i = self.nodes.partition_point(|node| from(node) <= at);
        if i == 0 {
            return to(&self.nodes[0]) + (at - from(&self.nodes[0])) * first;
        }
        let a = &self.nodes[i - 1];
        let Some(b) = self.nodes.get(i) else { return to(a) + (at - from(a)) * last };
        to(a) + (at - from(a)) * (to(b) - to(a)) / (from(b) - from(a))
    }
}

/// Pairs of a second since the start and one of the file, between which it goes in straight lines, for a program that shows how a
/// recording plays. `None` for one that plays as it was recorded.
pub fn told(speed: Option<&Speed>, from: f64, played: f64) -> Option<Vec<[f64; 2]>> {
    let pace = Pace::new(speed?, from);
    let round = |n: f64| (n * 10000.0).round() / 10000.0;
    let inside = pace.nodes.iter().filter(|node| node.0 > 0.0 && node.0 < played).step_by(4).copied();
    let all = std::iter::once((0.0, from)).chain(inside).chain([(played, pace.file_at(played))]);
    Some(all.map(|(a, b)| [round(a), round(b)]).collect())
}

/// How long a part of a file plays.
pub fn takes(speed: Option<&Speed>, from: f64, to: f64) -> f64 {
    speed.map_or(to - from, |speed| Pace::new(speed, from).played_at(to))
}

/// The second of the file after so many have played.
pub fn reaches(speed: Option<&Speed>, from: f64, played: f64) -> f64 {
    speed.map_or(from + played, |speed| Pace::new(speed, from).file_at(played))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(value: Value) -> Speed {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn every_way_to_write_it() {
        assert_eq!(read(json!(2)), read(json!({ "rate": 2 })));
        let full = read(
            json!({ "rate": [{ "at": 1, "rate": 1 }, { "at": 2, "rate": 0.5, "ease": "none" }], "pitch": "follow", "frames": "flow" }),
        );
        assert_eq!((full.points.len(), full.pitch, full.frames, full.slowest()), (2, Pitch::Follow, Frames::Flow, 0.5));
        for wrong in [json!("fast"), json!([]), json!({ "rate": { "rate": 1 } }), json!({ "pitch": "keep" }), json!([{ "at": 1 }])] {
            assert!(serde_json::from_value::<Speed>(wrong.clone()).is_err(), "{wrong}");
        }
        let faults = |value: Value| read(value).faults().len();
        assert_eq!([json!(0.1), json!(10), json!(0), json!(-1), json!(11)].map(faults), [0, 0, 1, 1, 1]);
        assert_eq!(faults(json!([{ "at": 2, "rate": 1 }, { "at": 1, "rate": 1 }])), 1);
        assert_eq!(faults(json!([{ "at": 1, "rate": 1 }, { "at": 2, "rate": 0.1, "ease": "backOut(1.7)" }])), 1);
        assert!(
            Speed::of(&json!({ "speed": 1 })).is_none() && Speed::of(&json!({})).is_none() && Speed::of(&json!({ "speed": 3 })).is_some()
        );
    }

    #[test]
    fn an_even_speed() {
        let pace = Pace::new(&read(json!(0.5)), 4.0);
        assert_eq!((pace.file_at(0.0), pace.file_at(2.0), pace.file_at(-2.0), pace.played_at(6.0)), (4.0, 5.0, 3.0, 4.0));
        assert_eq!((takes(None, 1.0, 3.5), reaches(None, 1.0, 2.0)), (2.5, 3.0));
    }

    #[test]
    fn a_ramp_there_and_back() {
        let speed = read(json!([{ "at": 1, "rate": 1 }, { "at": 2, "rate": 4 }, { "at": 5, "rate": 4 }, { "at": 5, "rate": 0.25 }]));
        let pace = Pace::new(&speed, 0.0);
        assert!((pace.played_at(1.0) - 1.0).abs() < 1e-9);
        // From 2 to 5 at 4 times the speed, then a jump without a glide.
        assert!((pace.played_at(5.0) - pace.played_at(2.0) - 0.75).abs() < 1e-9);
        assert!((pace.played_at(6.0) - pace.played_at(5.0) - 4.0).abs() < 1e-9);
        for n in 0..200 {
            let at = f64::from(n) * 0.05;
            assert!((pace.played_at(pace.file_at(at)) - at).abs() < 1e-9 && pace.file_at(at + 0.01) > pace.file_at(at), "{at}");
        }
        // Another start only moves it.
        let later = Pace::new(&speed, 3.0);
        assert!((later.file_at(0.5) - 5.0).abs() < 1e-9 && (later.played_at(3.0)).abs() < 1e-9);
    }
}
