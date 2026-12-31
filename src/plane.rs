//! A flat thing as a camera sees it: how a square lies on four corners in perspective.

/// Four corners in the order top left, top right, bottom right, bottom left, as the thing itself has them.
pub type Quad = [[f64; 2]; 4];

/// Leads from one plane to another: `(x, y)` goes to `(a x + b y + c, d x + e y + f) / (g x + h y + i)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sheet(pub [[f64; 3]; 3]);

/// The least depth at which a point still has a place.
const NEAR: f64 = 1e-9;

impl Sheet {
    pub const NONE: Sheet = Sheet([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);

    /// From the square between 0 and 1 to these corners. `None` if three of them lie on a line.
    pub fn onto(corners: Quad) -> Option<Sheet> {
        let [[x0, y0], [x1, y1], [x2, y2], [x3, y3]] = corners;
        let (sx, sy) = (x0 - x1 + x2 - x3, y0 - y1 + y2 - y3);
        let (ax, ay, bx, by) = (x1 - x2, y1 - y2, x3 - x2, y3 - y2);
        let whole = ax * by - bx * ay;
        if !whole.is_finite() || whole.abs() < 1e-6 {
            return None;
        }
        let (g, h) = ((sx * by - bx * sy) / whole, (ax * sy - sx * ay) / whole);
        Some(Sheet([[x1 - x0 + g * x1, x3 - x0 + h * x3, x0], [y1 - y0 + g * y1, y3 - y0 + h * y3, y0], [g, h, 1.0]]))
    }

    /// From this box, given as x, y, width and height, to these corners.
    pub fn from_box([x, y, w, h]: [f64; 4], corners: Quad) -> Option<Sheet> {
        let to_square = Sheet([[1.0 / w, 0.0, -x / w], [0.0, 1.0 / h, -y / h], [0.0, 0.0, 1.0]]);
        (w > 0.0 && h > 0.0).then(|| Sheet::onto(corners).map(|onto| to_square.then(onto))).flatten()
    }

    /// First this one, then the other.
    pub fn then(self, next: Sheet) -> Sheet {
        let (a, b) = (next.0, self.0);
        Sheet(std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|i| a[r][i] * b[i][c]).sum())))
    }

    pub fn inverse(self) -> Option<Sheet> {
        let m = self.0;
        let cut = |r: usize, c: usize| {
            let (r1, r2, c1, c2) = ((r + 1) % 3, (r + 2) % 3, (c + 1) % 3, (c + 2) % 3);
            m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
        };
        let det = (0..3).map(|c| m[0][c] * cut(0, c)).sum::<f64>();
        (det.is_finite() && det.abs() > 1e-12).then(|| Sheet(std::array::from_fn(|r| std::array::from_fn(|c| cut(c, r) / det))))
    }

    /// Where a point goes. One that lies beside or behind the eye goes nowhere.
    pub fn at(&self, [x, y]: [f64; 2]) -> Option<[f64; 2]> {
        let [u, v, depth] = self.0.map(|[a, b, c]| a * x + b * y + c);
        (depth > NEAR).then(|| [u / depth, v / depth])
    }
}

/// Twice the area, above 0 for corners that run clockwise on the screen.
pub fn area(corners: &Quad) -> f64 {
    (0..4).map(|i| corners[i][0] * corners[(i + 1) % 4][1] - corners[(i + 1) % 4][0] * corners[i][1]).sum()
}

/// Whether a camera could see a flat thing like this: every corner points outwards, and the front shows.
pub fn is_flat(corners: &Quad) -> bool {
    let turn = |i: usize| {
        let ([ax, ay], [bx, by], [cx, cy]) = (corners[i], corners[(i + 1) % 4], corners[(i + 2) % 4]);
        (bx - ax) * (cy - by) - (by - ay) * (cx - bx)
    };
    corners.iter().flatten().all(|n| n.is_finite()) && (0..4).all(|i| turn(i) > 1e-9 * area(corners).abs())
}

/// The lengths of the upper and lower side, and of the left and right one.
pub fn sides(corners: &Quad) -> [f64; 4] {
    let far = |a: usize, b: usize| (corners[a][0] - corners[b][0]).hypot(corners[a][1] - corners[b][1]);
    [far(0, 1), far(3, 2), far(0, 3), far(1, 2)]
}

/// The width over the height that the thing has when it is seen from the front. `size` is that of the picture, whose middle the
/// lens is taken to look at. How far away the eye is shows only in a strong perspective; otherwise that of a usual lens is taken.
pub fn proportions(corners: &Quad, (w, h): (f64, f64)) -> f64 {
    let long = w.max(h).max(1.0);
    let flat = {
        let [top, low, left, right] = sides(corners);
        ((top + low) / (left + right).max(1e-9)).clamp(0.01, 100.0)
    };
    let middle = corners.map(|[x, y]| [(x - w / 2.0) / long, (y - h / 2.0) / long]);
    let Some(Sheet([[a, b, _], [d, e, _], [g, k, _]])) = Sheet::onto(middle) else { return flat };
    // For the right distance both sides stand at a right angle.
    let squared = -(a * b + d * e) / (g * k);
    let is_strong = g.abs().min(k.abs()) > 0.08 && squared.is_finite() && (0.25..=16.0).contains(&squared);
    let far = if is_strong { squared } else { 1.1 };
    let side = |x: f64, y: f64, depth: f64| (x * x + y * y) / far + depth * depth;
    let share = (side(a, d, g) / side(b, e, k)).sqrt();
    if share.is_finite() && share > 0.0 {
        share.clamp(0.01, 100.0)
    } else {
        flat
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CORNERS: Quad = [[30.0, 20.0], [90.0, 5.0], [110.0, 90.0], [10.0, 70.0]];

    fn is_near(a: [f64; 2], b: [f64; 2]) -> bool {
        (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-9
    }

    #[test]
    fn a_square_lies_on_its_corners_and_comes_back() {
        let onto = Sheet::onto(CORNERS).unwrap();
        let back = onto.inverse().unwrap();
        for (corner, own) in CORNERS.into_iter().zip([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]) {
            assert!(is_near(onto.at(own).unwrap(), corner) && is_near(back.at(corner).unwrap(), own));
        }
        let of_box = Sheet::from_box([100.0, 50.0, 400.0, 200.0], CORNERS).unwrap();
        assert!(is_near(of_box.at([500.0, 250.0]).unwrap(), CORNERS[2]));
        assert!(is_near(onto.then(back).at([0.3, 0.7]).unwrap(), [0.3, 0.7]));
        assert!(Sheet::onto([[0.0, 0.0], [1.0, 1.0], [2.0, 2.0], [3.0, 3.0]]).is_none());
        assert!(Sheet::from_box([0.0; 4], CORNERS).is_none());
    }

    #[test]
    fn what_can_be_a_flat_thing() {
        assert!(is_flat(&CORNERS) && area(&CORNERS) > 0.0);
        let [a, b, c, d] = CORNERS;
        assert!(!is_flat(&[b, a, d, c]), "from behind");
        assert!(!is_flat(&[a, c, b, d]), "sides that cross");
        assert!(!is_flat(&[a, b, [40.0, 30.0], d]), "a corner that points inwards");
        assert!(!is_flat(&[a, b, [f64::NAN, 0.0], d]));
    }

    /// A sheet of this size, turned around two axes, before a camera.
    fn seen(w: f64, h: f64, (across, down): (f64, f64), far: f64) -> Quad {
        [[-w, -h], [w, -h], [w, h], [-w, h]].map(|[x, y]| {
            let (x, z) = (x * across.cos(), x * across.sin());
            let (y, z) = (y * down.cos() - z * down.sin(), y * down.sin() + z * down.cos());
            let k = far * 1920.0 / (4.0 + z);
            [960.0 + x * k, 540.0 + y * k]
        })
    }

    #[test]
    fn the_shape_of_a_sheet_is_known_from_the_side() {
        for (w, h) in [(1.2, 0.5), (0.5, 0.9), (0.8, 0.8)] {
            for angles in [(0.0, 0.0), (0.8, 0.0), (0.0, -0.5), (0.7, 0.45), (-0.9, 0.3)] {
                for far in [0.8, 1.05, 1.5] {
                    let share = proportions(&seen(w, h, angles, far), (1920.0, 1080.0));
                    // From one side alone, a wide sheet close by looks as a narrow one farther away.
                    assert!((share / (w / h) - 1.0).abs() < 0.2, "{w}x{h} {angles:?} {far}: {share}");
                }
            }
            let strong = proportions(&seen(w, h, (0.8, 0.5), 1.4), (1920.0, 1080.0));
            assert!((strong / (w / h) - 1.0).abs() < 0.01, "{strong}");
        }
    }
}
