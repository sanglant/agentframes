//! Masks in shapes: of a layer only what lies in the shape is seen. One table describes the shapes, as in `effects`, and all of
//! them take the same values, so that one can be exchanged for another.

use multiversion::multiversion;
use serde_json::{json, Value};
use skia_safe::{surfaces, Color, Image, ImageInfo, Matrix, Paint, Path, Point, RRect, Rect};

use crate::effects::rows::{each_row, line, softened, Coarse, Points};
use crate::effects::{number, switch, told_params, Given, Param};
use crate::model::Stencil;
use crate::outline;

pub struct Spec {
    pub name: &'static str,
    /// One short sentence: what is seen.
    pub about: &'static str,
    /// The values that mean something to it.
    pub uses: &'static [&'static str],
    /// Whether it has proportions of its own, which it keeps as long as only `w` is given.
    pub is_formed: bool,
}

const BOX: &[&str] = &["x", "y", "w", "h", "angle", "feather", "invert"];

pub const SHAPES: &[Spec] = &[
    Spec {
        name: "line",
        about: "All on one side of a line: above it, and to the right of it at 90°.",
        uses: &["x", "y", "angle", "feather", "invert"],
        is_formed: false,
    },
    Spec {
        name: "band",
        about: "A strip between two lines, `h` apart.",
        uses: &["x", "y", "h", "angle", "feather", "invert"],
        is_formed: false,
    },
    Spec { name: "circle", about: "A circle, or an ellipse if `h` is given too.", uses: BOX, is_formed: true },
    Spec {
        name: "rectangle",
        about: "A rectangle, with round corners if there is a `radius`.",
        uses: &["x", "y", "w", "h", "angle", "feather", "radius", "invert"],
        is_formed: false,
    },
    Spec { name: "heart", about: "A heart.", uses: BOX, is_formed: true },
    Spec { name: "star", about: "A star with five points.", uses: BOX, is_formed: true },
    Spec { name: "diamond", about: "A square that stands on a corner.", uses: BOX, is_formed: true },
    Spec { name: "hexagon", about: "Six even sides, with a corner at the top.", uses: BOX, is_formed: true },
    Spec { name: "triangle", about: "Three even sides, with a corner at the top.", uses: BOX, is_formed: true },
    Spec { name: "path", about: "A shape of your own: SVG path data in `d`.", uses: BOX, is_formed: true },
];

pub const PARAMS: &[Param] = &[
    number("x", [0.5, -10.0, 10.0], "", "its middle, as a share of the element's width"),
    number("y", [0.5, -10.0, 10.0], "", "its middle, as a share of the element's height"),
    number("w", [0.5, 0.0, 20.0], "", "its width, as a share of the element's"),
    number("h", [0.5, 0.0, 20.0], "", "its height, as a share of the element's"),
    number("angle", [0.0, -3600.0, 3600.0], "°", "how far it is turned around its middle, clockwise"),
    number("feather", [0.0, 0.0, 1000.0], "px", "how soft its edge is"),
    number("radius", [0.0, 0.0, 4000.0], "px", "of the corners of a rectangle"),
    switch("invert", false, "everything but the shape is seen"),
];

pub fn named(name: &str) -> Option<&'static Spec> {
    SHAPES.iter().find(|spec| spec.name == name)
}

/// What the table says, as JSON for the editor and for agents.
pub fn told() -> Value {
    let one = |spec: &Spec| {
        let mut params = told_params(PARAMS);
        params.retain(|param| spec.uses.iter().any(|name| param["name"] == *name));
        for height in params.iter_mut().filter(|param| spec.is_formed && param["name"] == "h") {
            height["usual"] = Value::Null;
            height["about"] = json!("its height, as a share of the element's; without it the shape keeps its proportions");
        }
        let needs: &[&str] = if spec.name == "path" { &["d", "view"] } else { &[] };
        json!({ "name": spec.name, "about": spec.about, "params": params, "needs": needs })
    };
    json!(SHAPES.iter().map(one).collect::<Vec<_>>())
}

/// The shape at one moment. All lengths are pixels of the film, in the coordinates of the node.
pub struct Placed {
    given: Given,
    kind: String,
    middle: Point,
    size: [f32; 2],
    /// The shape itself and its own box; none for those that are made of straight lines.
    form: Option<(Path, Rect)>,
}

impl Placed {
    /// `own` is the box of the node.
    pub fn of(stencil: &Stencil, own: Rect, t: f64) -> Placed {
        let given = stencil.how.values_at(PARAMS, t);
        let kind = stencil.how.kind.clone();
        let mut size = [given.n("w") * own.width(), given.n("h") * own.height()];
        let mut form = None;
        if named(&kind).is_some_and(|spec| spec.is_formed) {
            let path = match &stencil.d {
                Some(d) if kind == "path" => Path::from_svg(d).unwrap_or_default(),
                _ => outline::named(&kind),
            };
            let view = stencil.view.filter(|_| kind == "path").map(|(w, h)| Rect::from_wh(w, h));
            let whole = view.unwrap_or_else(|| path.compute_tight_bounds());
            if !stencil.how.has("h") && whole.width() > 0.0 {
                size[1] = size[0] * whole.height() / whole.width();
            }
            form = Some((path, whole));
        }
        let middle = Point::new(own.left + own.width() * given.n("x"), own.top + own.height() * given.n("y"));
        Placed { given, kind, middle, size, form }
    }

    pub fn is_inverted(&self) -> bool {
        self.given.on("invert")
    }

    pub fn feather(&self) -> f32 {
        self.given.n("feather")
    }

    /// How far around its outline something of the shape is seen.
    pub fn reach(&self) -> f32 {
        self.feather() * REACH / 4.0
    }

    /// `around` is all that the node paints: a line goes on beyond it.
    pub fn path(&self, own: Rect, around: Rect) -> Path {
        let [w, h] = self.size;
        let shape = match &self.form {
            Some((path, whole)) if w > 0.0 && h > 0.0 && whole.width() > 0.0 && whole.height() > 0.0 => {
                let mut fit = Matrix::scale((w / whole.width(), h / whole.height()));
                fit.pre_translate((-whole.center_x(), -whole.center_y()));
                path.with_transform(&fit)
            }
            Some(_) => Path::default(),
            None => {
                let mut all = own;
                all.join(around);
                let away = Point::distance(all.center(), self.middle);
                let far = away + all.width() + all.height() + self.feather();
                match self.kind.as_str() {
                    "line" => Path::rect(Rect::new(-far, -far, far, 0.0), None),
                    "band" if h > 0.0 => Path::rect(Rect::new(-far, -h / 2.0, far, h / 2.0), None),
                    "rectangle" if w > 0.0 && h > 0.0 => {
                        let radius = self.given.n("radius").min(w / 2.0).min(h / 2.0);
                        Path::rrect(RRect::new_rect_xy(Rect::new(-w / 2.0, -h / 2.0, w / 2.0, h / 2.0), radius, radius), None)
                    }
                    _ => Path::default(),
                }
            }
        };
        let mut place = Matrix::translate(self.middle);
        place.pre_rotate(self.given.n("angle"), None);
        shape.with_transform(&place)
    }

    /// Its values, with `w` and `h` as shares of the box, for whoever wants to draw handles around it.
    pub fn told(&self, own: Rect) -> Value {
        let share = |side: f32, of: f32| if of > 0.0 { side / of } else { 0.0 };
        let n = |name: &str| self.given.n(name);
        json!({
            "shape": self.kind, "x": n("x"), "y": n("y"), "w": share(self.size[0], own.width()), "h": share(self.size[1], own.height()),
            "angle": n("angle"), "feather": n("feather"), "radius": n("radius"), "invert": self.is_inverted(),
        })
    }
}

/// So many times its `sigma` a bell curve is followed to each side.
const REACH: f32 = 3.0;

/// The picture inside of the shape, or outside of it, with an edge that is `soft` pixels wide. `shape` is in pixels of the
/// picture.
///
/// The edge is the shape under a bell curve. That holds no detail, so it is worked out for few points and read in between.
pub fn softened_in(image: &Image, shape: &Path, soft: f32, is_inverted: bool) -> Option<Image> {
    let sigma = soft / 4.0;
    let step = (sigma / 3.0).max(1.0);
    // What lies beyond the picture counts too, or the edges of the picture would become soft.
    let more = (sigma * REACH / step).ceil() + 1.0;
    let count = |side: i32| (side as f32 / step + 2.0 * more).ceil() as i32 + 1;
    let (width, height) = (count(image.width()), count(image.height()));
    let mut surface = surfaces::raster(&ImageInfo::new_a8((width, height)), None, None)?;
    let canvas = surface.canvas();
    canvas.clear(Color::TRANSPARENT).translate((more, more)).scale((1.0 / step, 1.0 / step));
    canvas.draw_path(shape, Paint::default().set_anti_alias(true));
    let pixels = surface.peek_pixels()?;
    let rows = pixels.bytes()?.chunks(pixels.row_bytes()).take(height as usize);
    let covered: Vec<f32> = rows.flat_map(|row| &row[..width as usize]).map(|level| f32::from(*level) / 255.0).collect();
    let spread = softened(&covered, width as usize, sigma / step, false);
    let mut spread = Coarse::new(spread, width as usize, step, (0.5 - more) * step - 0.5, image.width() as usize);
    let mut seen = line(image.width());
    each_row(image, true, |y, row| {
        spread.row(y, &mut seen);
        keep(row, &seen, is_inverted);
    })
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn keep(row: &mut [Points], seen: &[f32], is_inverted: bool) {
    let (first, way) = if is_inverted { (1.0, -1.0) } else { (0.0, 1.0) };
    Points::change_with(row, [seen], |[r, g, b, a], [seen]| {
        let share = (first + way * seen).clamp(0.0, 1.0);
        [r * share, g * share, b * share, a * share]
    });
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use skia_safe::Color4f;

    use super::*;
    use crate::model::{Amount, Effect};

    fn stencil(kind: &str, values: &[(&str, f32)]) -> Stencil {
        let values: BTreeMap<String, Amount> = values.iter().map(|(name, n)| (name.to_string(), Amount::Number(*n))).collect();
        let d = (kind == "path").then(|| "M10 10H40V30H10Z".to_string());
        Stencil { how: Effect { kind: kind.into(), values, changes: Vec::new(), during: None }, d, view: None }
    }

    /// Holds for every shape that is ever added.
    #[test]
    fn every_shape_fills_its_box() {
        let own = Rect::from_xywh(20.0, 10.0, 400.0, 200.0);
        for (i, spec) in SHAPES.iter().enumerate() {
            assert!(!SHAPES[..i].iter().any(|other| other.name == spec.name) && spec.about.ends_with('.'), "{}", spec.name);
            assert!(spec.uses.iter().all(|name| PARAMS.iter().any(|param| param.name == *name)), "{}", spec.name);
            let at = |values: &[(&str, f32)]| Placed::of(&stencil(spec.name, values), own, 0.0).path(own, own).compute_tight_bounds();
            let near = |a: f32, b: f32| (a - b).abs() < 0.05;
            let whole = at(&[("x", 0.25), ("w", 0.5), ("h", 0.6)]);
            if spec.uses.contains(&"w") {
                assert!(near(whole.width(), 200.0) && near(whole.height(), 120.0), "{}: {whole:?}", spec.name);
                assert!(near(whole.center_x(), 120.0) && near(whole.center_y(), 110.0), "{}: {whole:?}", spec.name);
                assert!(at(&[("w", 0.0)]).is_empty(), "{}", spec.name);
            }
            if spec.is_formed {
                let free = at(&[("w", 0.5)]);
                let ratio = free.width() / free.height();
                assert!(near(free.width(), 200.0) && (0.8..=1.6).contains(&ratio), "{}: {free:?}", spec.name);
            }
        }
    }

    #[test]
    fn a_soft_edge_is_half_seen_where_the_hard_one_was() {
        let mut surface = surfaces::raster_n32_premul((300, 60)).unwrap();
        surface.canvas().draw_paint(&Paint::new(Color4f::new(1.0, 1.0, 1.0, 1.0), None));
        let image = surface.image_snapshot();
        for soft in [2.0, 8.0, 40.0, 120.0] {
            for is_inverted in [false, true] {
                let left = Path::rect(Rect::new(-1000.0, -1000.0, 150.0, 1000.0), None);
                let done = softened_in(&image, &left, soft, is_inverted).unwrap();
                let pixels = done.peek_pixels().unwrap();
                let alpha = |x: usize, y: usize| {
                    let a = f32::from(pixels.bytes().unwrap()[y * pixels.row_bytes() + x * 4 + 3]) / 255.0;
                    if is_inverted {
                        1.0 - a
                    } else {
                        a
                    }
                };
                for y in [0, 30, 59] {
                    assert!((alpha(149, y) + alpha(150, y) - 1.0).abs() < 0.03, "{soft}: {} {}", alpha(149, y), alpha(150, y));
                    assert!(alpha(0, y) > 0.99 && alpha(299, y) < 0.01, "{soft} at {y}");
                    // A quarter of its width further it is the bell curve at 1 sigma.
                    let away = (149.5 - soft / 4.0).round() as usize;
                    if soft > 8.0 {
                        assert!((alpha(away, y) - 0.84).abs() < 0.03, "{soft}: {}", alpha(away, y));
                    }
                }
            }
        }
    }
}
