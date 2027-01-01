//! What stays of a video or picture when its background is taken away.

use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};

use super::read::{loose, Loose};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Cutout {
    pub on: Subject,
    /// Pixels of the film by which its edge goes outwards, or inwards below 0.
    pub grow: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Subject {
    /// The one whose face is seen most, or all who are seen where there is no face.
    Person,
    /// What is in this area, in shares of the picture, at this second of the file, wherever it goes. A picture needs no second.
    Thing([f64; 4], f64),
    /// What was not there yet at this second of the file, such as a hand that comes into the picture.
    /// Only what comes into the area counts, if there is one.
    New(f64, Option<[f64; 4]>),
}

impl Subject {
    /// From `"person"` or an object with `box` and `at`.
    pub(super) fn read(value: Value) -> Result<Subject, &'static str> {
        if value == json!("person") {
            return Ok(Subject::Person);
        }
        if let Ok(SinceParts { since, r#box }) = SinceParts::deserialize(&value) {
            return Ok(Subject::New(since, r#box));
        }
        let read = BoxParts::deserialize(value).map(|BoxParts { r#box, at }| Subject::Thing(r#box, at));
        read.map_err(|_| "`on` is \"person\", {\"box\": [x, y, w, h], \"at\": second} or {\"since\": second}, which can have a `box` too")
    }
}

impl Cutout {
    pub fn faults(&self) -> Vec<(String, &'static str)> {
        let mut faults = Vec::new();
        let area = match self.on {
            Subject::Thing(area, at) => Some((area, at)),
            Subject::New(_, area) => area.map(|area| (area, 0.0)),
            Subject::Person => None,
        };
        if let Some(([x, y, w, h], at)) = area {
            if !(x >= 0.0 && y >= 0.0 && w > 0.0 && h > 0.0 && x + w <= 1.0 + 1e-6 && y + h <= 1.0 + 1e-6 && at >= 0.0) {
                let fix = "write it as [x, y, w, h], in shares of the width and height, tightly around the thing";
                faults.push(("the `box` of the cutout reaches out of the picture or is empty".into(), fix));
            }
        }
        if matches!(self.on, Subject::New(since, _) if !(since.is_finite() && since >= 0.0)) {
            faults.push((
                "`since` of the cutout is before the start of the file".into(),
                "use a second of the file at which it is not there yet",
            ));
        }
        if !(-50.0..=50.0).contains(&self.grow) {
            faults
                .push(("`grow` must be from -50 to 50 pixels".into(), "use a small number such as -1 to hide a rim of the old background"));
        }
        faults
    }

    /// Unless it makes no sense, which is told elsewhere.
    pub fn used(cutout: &Option<Cutout>) -> Option<&Cutout> {
        cutout.as_ref().filter(|cutout| cutout.faults().is_empty())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CutoutParts {
    on: Value,
    #[serde(default)]
    grow: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BoxParts {
    r#box: [f64; 4],
    #[serde(default)]
    at: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SinceParts {
    since: f64,
    #[serde(default)]
    r#box: Option<[f64; 4]>,
}

impl<'de> Loose<'de> for Cutout {
    const EXPECTS: &'static str =
        "\"person\", or {\"on\": \"person\" or {\"box\": [x, y, w, h], \"at\": second} or {\"since\": second}, \"grow\": pixels}";

    fn text(s: &str) -> Option<Self> {
        (s == "person").then_some(Cutout { on: Subject::Person, grow: 0.0 })
    }

    fn object<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let CutoutParts { on, grow } = CutoutParts::deserialize(d)?;
        Ok(Cutout { on: Subject::read(on).map_err(D::Error::custom)?, grow })
    }
}

impl<'de> Deserialize<'de> for Cutout {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        loose(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_way_to_write_it() {
        let read = |value: Value| serde_json::from_value::<Cutout>(value).ok();
        assert_eq!(read(json!("person")), read(json!({ "on": "person" })));
        let thing = read(json!({ "on": { "box": [0.1, 0.1, 0.5, 0.5], "at": 2 }, "grow": -1 })).unwrap();
        assert!(thing == Cutout { on: Subject::Thing([0.1, 0.1, 0.5, 0.5], 2.0), grow: -1.0 } && thing.faults().is_empty());
        assert_eq!(read(json!({ "on": { "since": 1.5 } })).unwrap().on, Subject::New(1.5, None));
        assert!(read(json!({ "on": { "since": 1, "box": [0, 0, 1, 0.5] } })).unwrap().faults().is_empty());
        assert_eq!(read(json!({ "on": { "since": 1, "box": [0.5, 0, 1, 0.5] } })).unwrap().faults().len(), 1);
        assert!([json!("cat"), json!(true), json!({ "on": "cat" }), json!({})].into_iter().all(|wrong| read(wrong).is_none()));
        assert_eq!(read(json!({ "on": { "box": [0.9, 0, 0.5, 0.5] } })).unwrap().faults().len(), 1);
    }
}
