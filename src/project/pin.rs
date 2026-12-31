//! An element that lies on a flat surface in a video, such as a billboard, a screen or a wall, and goes along with it in perspective.

use serde::{Deserialize, Serialize};

use super::format::Kind;
use super::layout::Rect;
use crate::model::Mark;
use crate::plane::{is_flat, proportions, Quad};
use crate::vision::Spot;

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    /// Id of a clip of the scene, or of an element of the kind `video`.
    #[serde(default)]
    pub clip: Option<String>,
    #[serde(default)]
    pub video: Option<String>,
    /// Those of the surface, in shares of the picture: top left, top right, bottom right, bottom left.
    pub corners: Quad,
    /// The second of the file at which they are there.
    pub at: f64,
    /// Without it a text keeps its proportions, and everything else covers the surface.
    #[serde(default)]
    pub fit: Option<Fit>,
    /// How much of the surface it takes.
    #[serde(default = "whole")]
    pub size: f64,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    Fill,
    Contain,
}

fn whole() -> f64 {
    1.0
}

/// Seconds for which something stays where it is thought to be while the surface is not seen.
const PATIENCE: f64 = 0.2;

impl Pin {
    /// What the types alone do not refuse, and how to correct it.
    pub fn faults(&self) -> Vec<(String, &'static str)> {
        let mut faults = Vec::new();
        if self.clip.is_some() == self.video.is_some() {
            let fix = "give `clip` the id of a clip of the scene, or `video` that of a video element";
            faults.push(("a pin needs either `clip` or `video`".into(), fix));
        }
        if !self.corners.iter().flatten().all(|n| (-1.0..=2.0).contains(n)) {
            faults
                .push(("a corner of the pin is far outside the picture".into(), "use shares of the width and height, 0 to 1 inside of it"));
        } else if !is_flat(&self.corners) {
            let fix = "write them as [x, y] in the order top left, top right, bottom right, bottom left, as the surface itself has them";
            faults.push(("the `corners` of the pin are none of a flat surface".into(), fix));
        }
        if !(self.at.is_finite() && self.at >= 0.0) {
            faults.push(("`at` of the pin is before the start of the file".into(), "use seconds of the file, 0 or later"));
        }
        if !(self.size > 0.0 && self.size <= 4.0) {
            faults.push(("`size` of the pin must be above 0 and at most 4".into(), "1 is as large as the surface"));
        }
        faults
    }

    pub(super) fn mark(&self, kind: Kind, element: &str, path: String) -> Mark {
        let usual = if matches!(kind, Kind::Text | Kind::Captions) { Fit::Contain } else { Fit::Fill };
        let is_stretched = self.fit.unwrap_or(usual) == Fit::Fill;
        Mark { corners: self.corners, at: self.at, is_stretched, size: self.size, element: element.into(), path }
    }
}

/// The box that covers the surface if the element's own one lies in its middle. `picture` is the size of the video.
pub(super) fn area(mark: &Mark, [x, y, w, h]: [f32; 4], picture: (f64, f64)) -> [f32; 4] {
    let (mut wide, mut high) = (f64::from(w) / mark.size, f64::from(h) / mark.size);
    if !mark.is_stretched {
        let share = proportions(&mark.corners.map(|[x, y]| [x * picture.0, y * picture.1]), picture);
        (wide, high) = (wide.max(high * share), high.max(wide / share));
    }
    let (wide, high) = (wide as f32, high as f32);
    [x + (w - wide) / 2.0, y + (h - high) / 2.0, wide, high]
}

/// Where the surface shows something. What leaves the picture stays on it until it is gone; behind something that passes it is hidden
/// after a moment, because nobody can know what of it is covered.
pub(super) fn shown(spots: &[Spot], fps: f64) -> Vec<Option<Quad>> {
    let patience = (PATIENCE * fps).round() as usize;
    let mut away = vec![usize::MAX; spots.len()];
    let mut last = None;
    for (n, spot) in spots.iter().enumerate() {
        last = if spot.is_seen { Some(n) } else { last };
        away[n] = last.map_or(usize::MAX, |last| n - last);
    }
    let mut next = None;
    for (n, spot) in spots.iter().enumerate().rev() {
        next = if spot.is_seen { Some(n) } else { next };
        away[n] = away[n].min(next.map_or(usize::MAX, |next| next - n));
    }
    let leaves = |corners: &Quad| corners.iter().flatten().any(|n| !(0.0..=1.0).contains(n));
    spots
        .iter()
        .zip(away)
        .map(|(spot, away)| spot.corners.filter(|corners| is_flat(corners) && (away <= patience || leaves(corners))))
        .collect()
}

/// The box of an element as a node has it.
pub(super) fn of(rect: Rect) -> [f32; 4] {
    [rect.x, rect.y, rect.w, rect.h]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn read(value: Value) -> Pin {
        serde_json::from_value(value).unwrap()
    }

    const CORNERS: Quad = [[0.2, 0.2], [0.6, 0.25], [0.6, 0.6], [0.2, 0.7]];

    #[test]
    fn what_makes_no_sense() {
        assert!(read(json!({ "clip": "c1", "corners": CORNERS, "at": 1 })).faults().is_empty());
        let [a, b, c, d] = CORNERS;
        for wrong in [
            json!({ "corners": CORNERS, "at": 1 }),
            json!({ "clip": "c1", "video": "v", "corners": CORNERS, "at": 1 }),
            json!({ "clip": "c1", "corners": [b, a, d, c], "at": 1 }),
            json!({ "clip": "c1", "corners": [a, c, b, d], "at": 1 }),
            json!({ "clip": "c1", "corners": [[-3, 0], b, c, d], "at": 1 }),
            json!({ "clip": "c1", "corners": CORNERS, "at": -1 }),
            json!({ "clip": "c1", "corners": CORNERS, "at": 1, "size": 0 }),
        ] {
            assert_eq!(read(wrong.clone()).faults().len(), 1, "{wrong}");
        }
    }

    #[test]
    fn a_text_keeps_its_proportions_and_a_picture_covers_the_surface() {
        // Seen from the front, twice as wide as high.
        let corners = [[0.25, 0.25], [0.75, 0.25], [0.75, 0.6944444], [0.25, 0.6944444]];
        let pin = read(json!({ "clip": "c1", "corners": corners, "at": 0, "size": 0.5 }));
        let own = [100.0, 100.0, 400.0, 100.0];
        let of = |kind| area(&pin.mark(kind, "a", String::new()), own, (1920.0, 1080.0));
        assert_eq!(of(Kind::Image), [-100.0, 50.0, 800.0, 200.0]);
        let text = of(Kind::Text);
        assert!(text[2] == 800.0 && (text[3] - 400.0).abs() < 0.1 && (text[1] + 50.0).abs() < 0.1, "{text:?}");
    }

    #[test]
    fn it_hides_with_the_surface_and_leaves_with_it() {
        let spot = |x: f64, is_seen| Spot { corners: Some(CORNERS.map(|[a, b]| [a + x, b])), is_seen };
        let mut spots = vec![spot(0.0, true); 10];
        spots.extend(vec![spot(0.0, false); 40]);
        let shown = shown(&spots, 30.0);
        assert!(shown[15].is_some() && shown[16].is_none() && shown[49].is_none());
        let mut leaving = spots.clone();
        leaving[10..].iter_mut().enumerate().for_each(|(n, one)| *one = spot(0.41 + 0.05 * n as f64, false));
        assert!(super::shown(&leaving, 30.0).iter().all(Option::is_some), "it goes out of the picture");
    }
}
