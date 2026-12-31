//! Outlines that a transition opens and a mask cuts, each around 0 and with a size of about 1.

use std::f32::consts::{FRAC_1_SQRT_2, PI};

use skia_safe::{Path, Point, Rect};

/// The outline of this name. What is not listed here is a circle.
pub(crate) fn named(name: &str) -> Path {
    match name {
        "triangle" => corners(3, 0.5),
        "diamond" => corners(4, FRAC_1_SQRT_2),
        "hexagon" => corners(6, 0.75_f32.sqrt()),
        "star" => corners(5, 0.46),
        "burst" => corners(14, 0.78),
        "square" => Path::rect(Rect::new(-0.88, -0.88, 0.88, 0.88), None),
        "heart" => {
            const HEART: &str = "M0 -.55 C.2 -.98 1 -.98 1 -.3 C1 .25 .4 .6 0 1 C-.4 .6 -1 .25 -1 -.3 C-1 -.98 -.2 -.98 0 -.55Z";
            Path::from_svg(HEART).expect("a path")
        }
        _ => Path::circle((0.0, 0.0), 1.0, None),
    }
}

/// Corners at 1, the first at the top, and between two of them a point at `inner`.
fn corners(count: u32, inner: f32) -> Path {
    let point = |i: u32| {
        let (sin, cos) = (i as f32 * PI / count as f32).sin_cos();
        let far = if i.is_multiple_of(2) { 1.0 } else { inner };
        Point::new(sin * far, -cos * far)
    };
    Path::polygon(&(0..count * 2).map(point).collect::<Vec<_>>(), true, None, None)
}
