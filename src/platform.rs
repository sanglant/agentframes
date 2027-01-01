//! What the apps that a film is made for lay over it: one entry each, which the format, the checks, the guide, MCP and the editor read.
//! Places are in pixels of a picture of 1080x1920.
//!
//! Advertisements have zones that the platforms publish. For ordinary posts none of them does, so those are careful values from what
//! several people have measured on phones; `docs/knowledge/platforms.md` tells from where, and how far they differ.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const SIZE: (usize, usize) = (1080, 1920);

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
pub enum Platform {
    Tiktok,
    Reels,
    Shorts,
    TiktokAd,
    ReelsAd,
    ShortsAd,
}

/// A part of the picture that is covered.
#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
pub struct Zone {
    /// What lies there: `header`, `caption`, `buttons`, or `edge`, which phones of another shape cut off.
    pub what: &'static str,
    /// x, y, width and height as shares of the picture.
    #[serde(rename = "box")]
    pub area: [f64; 4],
}

pub struct About {
    pub platform: Platform,
    pub key: &'static str,
    pub name: &'static str,
    /// Top, bottom, left and right.
    edges: [f64; 4],
    /// The column of buttons: where it begins from the left and from the top, and how wide it is. It goes down to the caption.
    buttons: Option<[f64; 3]>,
    pub source: &'static str,
}

const MEASURED: &str = "measured on phones, not published by the platform";

pub const PLATFORMS: [About; 6] = [
    About {
        platform: Platform::Tiktok,
        key: "tiktok",
        name: "TikTok",
        edges: [252.0, 380.0, 65.0, 65.0],
        buttons: Some([880.0, 780.0, 200.0]),
        source: MEASURED,
    },
    About {
        platform: Platform::Reels,
        key: "reels",
        name: "Instagram Reels",
        edges: [270.0, 420.0, 64.0, 64.0],
        buttons: Some([889.0, 860.0, 191.0]),
        source: MEASURED,
    },
    About {
        platform: Platform::Shorts,
        key: "shorts",
        name: "YouTube Shorts",
        edges: [240.0, 420.0, 60.0, 60.0],
        buttons: Some([900.0, 720.0, 180.0]),
        source: MEASURED,
    },
    About {
        platform: Platform::TiktokAd,
        key: "tiktok-ad",
        name: "TikTok ad",
        edges: [240.0, 660.0, 120.0, 120.0],
        buttons: Some([780.0, 840.0, 180.0]),
        source: "TikTok's template for In-Feed ads without a product link, 2025-04",
    },
    About {
        platform: Platform::ReelsAd,
        key: "reels-ad",
        name: "Reels ad",
        edges: [269.0, 672.0, 65.0, 65.0],
        buttons: None,
        source: "Meta Ads Guide: 14% at the top, 35% at the bottom, 6% at the sides",
    },
    About {
        platform: Platform::ShortsAd,
        key: "shorts-ad",
        name: "Shorts ad",
        edges: [288.0, 672.0, 48.0, 192.0],
        buttons: None,
        source: "Google Ads Help, diagram for vertical video ads",
    },
];

impl Platform {
    pub fn about(self) -> &'static About {
        PLATFORMS.iter().find(|about| about.platform == self).expect("every platform has an entry")
    }

    pub fn named(key: &str) -> Option<Platform> {
        PLATFORMS.iter().find(|about| about.key == key).map(|about| about.platform)
    }
}

impl About {
    pub fn zones(&self) -> Vec<Zone> {
        let (w, h) = (SIZE.0 as f64, SIZE.1 as f64);
        let [top, bottom, left, right] = self.edges;
        let middle = h - top - bottom;
        let mut all = vec![
            ("header", [0.0, 0.0, w, top]),
            ("caption", [0.0, h - bottom, w, bottom]),
            ("edge", [0.0, top, left, middle]),
            ("edge", [w - right, top, right, middle]),
        ];
        all.extend(self.buttons.map(|[x, y, wide]| ("buttons", [x, y, wide, h - bottom - y])));
        all.into_iter().map(|(what, [x, y, wide, high])| Zone { what, area: [x / w, y / h, wide / w, high / h] }).collect()
    }
}

/// The largest box that all of these leave free, as x, y, width and height in shares. Buttons are left at one side as a whole.
pub fn free(platforms: &[Platform]) -> [f64; 4] {
    let (w, h) = (SIZE.0 as f64, SIZE.1 as f64);
    let (mut from, mut to) = ((0.0f64, 0.0f64), (w, h));
    for about in platforms.iter().map(|platform| platform.about()) {
        let [top, bottom, left, right] = about.edges;
        from = (from.0.max(left), from.1.max(top));
        to = (to.0.min(w - right), to.1.min(h - bottom));
        to.0 = about.buttons.map_or(to.0, |[x, ..]| to.0.min(x));
    }
    [from.0 / w, from.1 / h, (to.0 - from.0) / w, (to.1 - from.1) / h]
}

/// Whether the apps show a picture of this size as it is, or nearly.
pub fn fits((w, h): (usize, usize)) -> bool {
    let wanted = SIZE.0 as f64 / SIZE.1 as f64;
    (w as f64 / h as f64 / wanted - 1.0).abs() <= 0.01
}

pub fn told() -> Value {
    let tell = |about: &About| json!({ "key": about.key, "name": about.name, "zones": about.zones(), "free": free(&[about.platform]), "source": about.source });
    json!({ "size": [SIZE.0, SIZE.1], "platforms": PLATFORMS.iter().map(tell).collect::<Vec<_>>() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_platform_leaves_a_middle_that_is_free() {
        for about in &PLATFORMS {
            assert_eq!(serde_json::to_value(about.platform).unwrap(), about.key);
            let [x, y, w, h] = free(&[about.platform]);
            assert!(w > 0.55 && h > 0.45, "{}: {w} x {h}", about.key);
            for Zone { what, area: [zx, zy, zw, zh] } in about.zones() {
                assert!(zx >= 0.0 && zy >= 0.0 && zx + zw <= 1.0 + 1e-9 && zy + zh <= 1.0 + 1e-9, "{}: {what}", about.key);
                let is_apart = zx + zw <= x + 1e-9 || zx >= x + w - 1e-9 || zy + zh <= y + 1e-9 || zy >= y + h - 1e-9;
                assert!(is_apart, "{}: {what} lies in the free box", about.key);
            }
        }
        let all: Vec<Platform> = PLATFORMS.iter().map(|about| about.platform).collect();
        assert!(free(&all)[2] > 0.5 && free(&all)[3] > 0.45, "{:?}", free(&all));
    }

    #[test]
    fn only_upright_pictures_fit() {
        assert!(fits((1080, 1920)) && fits((2160, 3840)) && fits((720, 1280)));
        assert!(!fits((1920, 1080)) && !fits((1080, 1350)) && !fits((1080, 1080)));
    }
}
