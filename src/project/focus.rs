//! What of a video shows in its box: a point that stays visible, or a face, a thing or a place that the camera goes to.

use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};

use super::read::{loose, Loose};

#[derive(Clone, Debug, PartialEq)]
pub enum Focus {
    /// Shares of the width and height of the picture.
    Point(f32, f32),
    Shots(Vec<Shot>),
}

impl Default for Focus {
    fn default() -> Self {
        Focus::Point(0.5, 0.5)
    }
}

/// Something to look at. All times are seconds of the file, all places shares of its picture.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Shot {
    pub on: On,
    pub from: Option<f64>,
    pub to: Option<f64>,
    pub hold: Hold,
    /// The height of the thing as a share of that of the box.
    pub size: Option<f64>,
    /// Where in the box its middle is.
    pub place: (f64, f64),
    /// Whether a lock turns the picture so that the thing stays upright.
    pub level: bool,
    pub edges: Edges,
    /// Seconds that the camera takes to go there, and to go back.
    pub glide: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum On {
    /// The one that is seen most, or the one that is nearest to a point at a second.
    Face(Option<(f64, f64, f64)>),
    /// What is in this area at this second, wherever it goes.
    Thing([f64; 4], f64),
    /// An area that stays where it is.
    Area([f64; 4]),
    Point(f64, f64),
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Hold {
    /// A calm camera goes along.
    #[default]
    Follow,
    /// The thing stays in one place and in one size, and the world moves.
    Lock,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Edges {
    /// Closer where the picture would end.
    #[default]
    Zoom,
    /// The size stays, and what is missing is mirrored.
    Mirror,
}

/// How much of the camera's shaking is taken out.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Steady {
    /// 0 to 1.
    Calm(f64),
    /// As on a tripod.
    Still,
}

/// How the crop of a video changes with time.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Steer {
    pub shots: Vec<Shot>,
    pub steady: Option<Steady>,
    /// What stays visible where no shot says otherwise.
    pub point: (f64, f64),
    /// Seconds of the file between which the clip shows. All parts of it are planned together, or the camera would jump where
    /// one ends.
    pub span: (f64, f64),
}

impl Steer {
    /// `None` where the crop stands still.
    pub fn of(focus: &Focus, steady: Option<Steady>, span: (f64, f64)) -> Option<Steer> {
        let steady = steady.filter(|steady| *steady != Steady::Calm(0.0));
        let shots = if let Focus::Shots(shots) = focus { shots.clone() } else { Vec::new() };
        let (x, y) = focus.point();
        (steady.is_some() || !shots.is_empty()).then_some(Steer { shots, steady, point: (x.into(), y.into()), span })
    }
}

impl Focus {
    /// What stays visible without moving.
    pub fn point(&self) -> (f32, f32) {
        if let Focus::Point(x, y) = self {
            (*x, *y)
        } else {
            (0.5, 0.5)
        }
    }

    /// What the types alone do not refuse, and how to correct it.
    pub fn faults(&self) -> Vec<(String, &'static str)> {
        let mut faults = Vec::new();
        let is_share = |n: f64| (0.0..=1.0).contains(&n);
        let shares = "use shares of the width and height from 0 to 1";
        let shots = match self {
            Focus::Point(x, y) => {
                if !is_share((*x).into()) || !is_share((*y).into()) {
                    faults.push((format!("`focus` is [{x}, {y}], outside the picture"), shares));
                }
                return faults;
            }
            Focus::Shots(shots) => shots,
        };
        let mut last = f64::NEG_INFINITY;
        for shot in shots {
            let (points, area) = match shot.on {
                On::Face(at) => (at.map(|(x, y, _)| (x, y)), None),
                On::Point(x, y) => (Some((x, y)), None),
                On::Thing(area, _) | On::Area(area) => (None, Some(area)),
            };
            if points.is_some_and(|(x, y)| !is_share(x) || !is_share(y)) {
                faults.push(("the point to focus on is outside the picture".into(), shares));
            }
            if area.is_some_and(|[x, y, w, h]| !(x >= 0.0 && y >= 0.0 && w > 0.0 && h > 0.0 && x + w <= 1.0 + 1e-6 && y + h <= 1.0 + 1e-6))
            {
                faults.push((
                    "the `box` to focus on reaches out of the picture or is empty".into(),
                    "write it as [x, y, w, h], in shares of the width and height",
                ));
            }
            if matches!(shot.on, On::Face(Some((.., at))) | On::Thing(_, at) if at < 0.0) {
                faults.push(("`at` is before the start of the file".into(), "use seconds of the file, 0 or later"));
            }
            if !shot.size.is_none_or(|size| size > 0.0 && size <= 1.0) {
                faults.push(("`size` must be above 0 and at most 1".into(), "write the height of the thing as a share of that of the box"));
            }
            if !is_share(shot.place.0) || !is_share(shot.place.1) {
                faults.push(("`place` is outside the box".into(), shares));
            }
            if !(0.0..=60.0).contains(&shot.glide) {
                faults.push(("`glide` must be from 0 to 60 seconds".into(), "use a number such as 0.8"));
            }
            if shot.hold == Hold::Lock && matches!(shot.on, On::Area(_) | On::Point(..)) {
                faults.push((
                    "`hold: \"lock\"` needs something that moves".into(),
                    "focus on \"face\", or give the `box` a time with `at`; for a camera on a tripod use `stabilize: \"lock\"`",
                ));
            }
            let from = shot.from.unwrap_or(f64::NEG_INFINITY);
            if shot.to.is_some_and(|to| to <= from) {
                faults.push(("a focus ends before it begins".into(), "set `to` to a later second of the file than `from`"));
            }
            if from < last {
                faults.push((
                    "the list of `focus` is not in the order of its times".into(),
                    "sort it by `from`; only the first may be without it",
                ));
            }
            last = shot.from.unwrap_or(last.max(0.0));
        }
        faults
    }
}

impl<'de> Loose<'de> for Focus {
    const EXPECTS: &'static str =
        "a point [x, y] in shares of the picture, \"face\", {\"on\": \"face\" or {\"box\": [x, y, w, h], \"at\": second}, ...}, or a list of these";

    fn text(s: &str) -> Option<Self> {
        (s == "face").then(|| Focus::Shots(vec![Shot::on(On::Face(None))]))
    }

    fn list<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let items = Vec::<Value>::deserialize(d)?;
        if let [Some(x), Some(y)] = items.iter().map(Value::as_f64).collect::<Vec<_>>()[..] {
            return Ok(Focus::Point(x as f32, y as f32));
        }
        if items.is_empty() {
            return Err(D::Error::custom("an empty list says nothing; leave `focus` out"));
        }
        let shot = |item: Value| if item == "face" { Ok(Shot::on(On::Face(None))) } else { Shot::deserialize(item) };
        items.into_iter().map(shot).collect::<Result<_, _>>().map(Focus::Shots).map_err(D::Error::custom)
    }

    fn object<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Focus::Shots(vec![Shot::deserialize(d)?]))
    }
}

impl<'de> Deserialize<'de> for Focus {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        loose(d)
    }
}

impl<'de> Loose<'de> for Steady {
    const EXPECTS: &'static str = "true, a number from 0 to 1, or \"lock\"";

    fn number(n: f64) -> Option<Self> {
        (0.0..=1.0).contains(&n).then_some(Steady::Calm(n))
    }

    fn text(s: &str) -> Option<Self> {
        (s == "lock").then_some(Steady::Still)
    }
}

impl<'de> Deserialize<'de> for Steady {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match Value::deserialize(d)? {
            Value::Bool(is_on) => Ok(Steady::Calm(if is_on { 0.5 } else { 0.0 })),
            other => loose(other).map_err(D::Error::custom),
        }
    }
}

impl Shot {
    fn on(on: On) -> Shot {
        Shot { on, from: None, to: None, hold: Hold::Follow, size: None, place: (0.5, 0.5), level: true, edges: Edges::Zoom, glide: 0.8 }
    }
}

impl<'de> Deserialize<'de> for Shot {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let ShotParts { on, from, to, hold, size, place, level, edges, glide } = ShotParts::deserialize(d)?;
        Ok(Shot { on, from, to, hold, size, place, level, edges, glide })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ShotParts {
    on: On,
    #[serde(default)]
    from: Option<f64>,
    #[serde(default)]
    to: Option<f64>,
    #[serde(default)]
    hold: Hold,
    #[serde(default)]
    size: Option<f64>,
    #[serde(default = "middle")]
    place: (f64, f64),
    #[serde(default = "yes")]
    level: bool,
    #[serde(default)]
    edges: Edges,
    #[serde(default = "glide")]
    glide: f64,
}

fn middle() -> (f64, f64) {
    (0.5, 0.5)
}

fn yes() -> bool {
    true
}

fn glide() -> f64 {
    0.8
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OnParts {
    #[serde(default)]
    face: Option<(f64, f64)>,
    #[serde(default)]
    r#box: Option<[f64; 4]>,
    #[serde(default)]
    point: Option<(f64, f64)>,
    #[serde(default)]
    at: Option<f64>,
}

impl<'de> Deserialize<'de> for On {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(d)?;
        if value == json!("face") {
            return Ok(On::Face(None));
        }
        let wrong = "`on` is \"face\", {\"face\": [x, y], \"at\": second}, {\"box\": [x, y, w, h], \"at\": second}, {\"box\": [x, y, w, h]} or {\"point\": [x, y]}";
        let parts = OnParts::deserialize(value).map_err(|e| D::Error::custom(format!("{wrong}: {e}")))?;
        match parts {
            OnParts { face: Some((x, y)), at: Some(at), r#box: None, point: None } => Ok(On::Face(Some((x, y, at)))),
            OnParts { r#box: Some(area), at: Some(at), face: None, point: None } => Ok(On::Thing(area, at)),
            OnParts { r#box: Some(area), at: None, face: None, point: None } => Ok(On::Area(area)),
            OnParts { point: Some((x, y)), at: None, face: None, r#box: None } => Ok(On::Point(x, y)),
            _ => Err(D::Error::custom(wrong)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(value: Value) -> Focus {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn every_way_to_write_it() {
        assert_eq!(read(json!([0.25, 1])), Focus::Point(0.25, 1.0));
        assert_eq!(read(json!("face")), read(json!({ "on": "face" })));
        let Focus::Shots(shots) = read(json!(["face", { "on": { "box": [0.1, 0.2, 0.3, 0.4], "at": 2 }, "hold": "lock", "from": 3 }]))
        else {
            panic!()
        };
        assert_eq!((&shots[0].on, &shots[1].on), (&On::Face(None), &On::Thing([0.1, 0.2, 0.3, 0.4], 2.0)));
        assert_eq!((shots[1].hold, shots[1].from, shots[1].level), (Hold::Lock, Some(3.0), true));
        for wrong in
            [json!("cat"), json!([]), json!(3), json!({ "on": { "box": [0, 0, 1] } }), json!({ "on": { "face": [0, 0] } }), json!({})]
        {
            let error = serde_json::from_value::<Focus>(wrong.clone()).unwrap_err().to_string();
            assert!(!error.is_empty(), "{wrong}");
        }
        let steady = |value: Value| serde_json::from_value::<Steady>(value).ok();
        let read = [json!(true), json!(false), json!(0.8), json!("lock"), json!(2), json!("much")].map(steady);
        assert_eq!(read, [Some(Steady::Calm(0.5)), Some(Steady::Calm(0.0)), Some(Steady::Calm(0.8)), Some(Steady::Still), None, None]);
    }

    #[test]
    fn what_makes_no_sense() {
        let faults = |value: Value| read(value).faults().len();
        assert_eq!(faults(json!({ "on": { "box": [0.1, 0.1, 0.2, 0.2], "at": 1 }, "size": 0.5, "hold": "lock" })), 0);
        assert_eq!(faults(json!([{ "on": "face", "to": 2 }, { "on": { "point": [0.2, 0.2] }, "from": 2, "to": 3 }])), 0);
        for wrong in [
            json!([1.5, 0]),
            json!({ "on": { "box": [0.9, 0.1, 0.2, 0.2] } }),
            json!({ "on": "face", "size": 0 }),
            json!({ "on": "face", "from": 3, "to": 2 }),
            json!({ "on": { "box": [0, 0, 1, 1] }, "hold": "lock" }),
            json!([{ "on": "face", "from": 3 }, { "on": "face", "from": 1 }]),
        ] {
            assert_eq!(faults(wrong.clone()), 1, "{wrong}");
        }
        assert_eq!(Steer::of(&Focus::Point(0.1, 0.2), Some(Steady::Calm(0.0)), (0.0, 1.0)), None);
    }
}
