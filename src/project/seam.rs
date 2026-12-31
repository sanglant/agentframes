//! Where two takes of one place can be joined so that nobody is cut: a line or a rectangle on a coarse grid.

/// Both takes on a grid, row after row.
pub struct Field {
    pub w: usize,
    pub h: usize,
    /// Where people are at any moment, in what lies below and in the new take.
    pub old: Vec<bool>,
    pub new: Vec<bool>,
    /// How different both look there, in levels.
    pub apart: Vec<f32>,
}

/// In cells of the grid. The new take is seen above the line, which is turned as a mask is, or inside of the rectangle. A side of it
/// that is missing lies beyond the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Line { x: f32, y: f32, angle: f32 },
    Rectangle { left: Option<f32>, top: Option<f32>, right: Option<f32>, low: Option<f32> },
}

#[derive(Clone, Copy, Debug)]
pub struct Seam {
    pub shape: Shape,
    /// Cells from the seam to the nearest person.
    pub margin: f32,
    /// How different both takes look along it: the root of the mean square, in levels.
    pub apart: f32,
    /// The share of the old people that lies on the wrong side, and that of the new ones, added.
    pub cut: f32,
    score: f32,
}

/// Degrees between two lines that are tried.
const TURN: usize = 3;
/// How far a side of a rectangle can be from the person, in cells.
const ROOM: [f32; 8] = [3.0, 5.0, 8.0, 12.0, 18.0, 27.0, 40.0, 60.0];

/// A seam near a person, or one along which the takes differ, is worse.
fn score(apart: f32, margin: f32) -> f32 {
    apart / 4.0 + 6.0 / margin.max(0.5)
}

/// The best seam that stays `least` cells away from everybody. If one is wanted in any case, it cuts as little of the people as it can.
pub fn best(field: &Field, least: f32, is_forced: bool) -> Option<Seam> {
    let lines = (0..360).step_by(TURN).filter_map(|angle| line(field, angle as f32, least));
    let clean = lines.chain(rectangle(field, least)).min_by(|a, b| a.score.total_cmp(&b.score));
    let cut = || (0..360).step_by(TURN).map(|angle| cutting(field, angle as f32)).min_by(|a, b| a.score.total_cmp(&b.score));
    clean.or_else(|| if is_forced { cut() } else { None })
}

fn middle(i: usize, w: usize) -> [f32; 2] {
    [(i % w) as f32 + 0.5, (i / w) as f32 + 0.5]
}

/// The way that leads to the side of a line that is seen.
fn normal(angle: f32) -> [f32; 2] {
    let (sin, cos) = angle.to_radians().sin_cos();
    [sin, -cos]
}

fn along(p: [f32; 2], n: [f32; 2]) -> f32 {
    p[0] * n[0] + p[1] * n[1]
}

/// The line across `n` at this distance, and what differs along it.
fn at(field: &Field, angle: f32, offset: f32) -> (Shape, f32) {
    let n = normal(angle);
    let center = [field.w as f32 / 2.0, field.h as f32 / 2.0];
    let off = offset - along(center, n);
    let [x, y] = [center[0] + n[0] * off, center[1] + n[1] * off];
    let far = (field.w + field.h) as i32;
    let (mut sum, mut count) = (0.0, 0);
    for step in -far..=far {
        let place = [x - n[1] * step as f32, y + n[0] * step as f32];
        if place[0] >= 0.0 && place[1] >= 0.0 && place[0] < field.w as f32 && place[1] < field.h as f32 {
            sum += field.apart[place[1] as usize * field.w + place[0] as usize].powi(2);
            count += 1;
        }
    }
    (Shape::Line { x, y, angle }, (sum / count.max(1) as f32).sqrt())
}

fn ends(field: &Field, of: &[bool], n: [f32; 2]) -> Option<(f32, f32)> {
    let all = of.iter().enumerate().filter(|(_, is_there)| **is_there).map(|(i, _)| along(middle(i, field.w), n));
    all.fold(None, |ends, d| Some(ends.map_or((d, d), |(low, high): (f32, f32)| (low.min(d), high.max(d)))))
}

fn line(field: &Field, angle: f32, least: f32) -> Option<Seam> {
    let n = normal(angle);
    let (new, _) = ends(field, &field.new, n)?;
    // With nobody below, the line may lie beyond the picture, where it is none.
    let old = ends(field, &field.old, n).map(|(_, high)| high);
    let (w, h) = (field.w as f32, field.h as f32);
    let edge = [[0.0, 0.0], [w, 0.0], [0.0, h], [w, h]].map(|corner| along(corner, n)).into_iter().fold(f32::MAX, f32::min);
    let from = old.map_or(edge - 1.0, |old| old + 0.5 + least);
    let to = new - 0.5 - least;
    let offsets = (0..).map(|step| from + step as f32).take_while(|offset| *offset <= to);
    let seams = offsets.map(|offset| {
        let (shape, apart) = at(field, angle, offset);
        let margin = (new - 0.5 - offset).min(old.map_or(f32::MAX, |old| offset - old - 0.5));
        let is_none = old.is_none() && offset < edge;
        Seam { shape, margin, apart, cut: 0.0, score: if is_none { 0.0 } else { score(apart, margin) } }
    });
    seams.min_by(|a, b| a.score.total_cmp(&b.score))
}

/// The line at this angle that cuts the fewest people.
fn cutting(field: &Field, angle: f32) -> Seam {
    let n = normal(angle);
    let far = field.w + field.h;
    let place = |i: usize| (along(middle(i, field.w), n) + far as f32) as usize;
    let count = |of: &[bool]| {
        let mut counts = vec![0u32; 2 * far + 1];
        (0..of.len()).filter(|i| of[*i]).for_each(|i| counts[place(i)] += 1);
        let all = counts.iter().sum::<u32>().max(1) as f32;
        counts.into_iter().map(move |count| count as f32 / all).collect::<Vec<f32>>()
    };
    let (old, new) = (count(&field.old), count(&field.new));
    // The new ones below the line are lost, and the old ones above it are covered.
    let mut wrong = old.iter().sum::<f32>();
    let mut best = (f32::MAX, 0);
    for (i, (old, new)) in old.iter().zip(&new).enumerate() {
        if wrong < best.0 {
            best = (wrong, i);
        }
        wrong += new - old;
    }
    let (shape, apart) = at(field, angle, best.1 as f32 - far as f32);
    Seam { shape, margin: 0.0, apart, cut: best.0, score: best.0 * 100.0 + apart / 4.0 }
}

/// A rectangle around the new person.
fn rectangle(field: &Field, least: f32) -> Option<Seam> {
    let (w, h) = (field.w, field.h);
    let (left, right) = ends(field, &field.new, [1.0, 0.0])?;
    let (top, low) = ends(field, &field.new, [0.0, 1.0])?;
    let away = distances(&field.old, w, h);
    // Sums along rows and columns, to know what any part of a side has.
    let (mut rows, mut columns, mut olds) = (vec![0.0f32; (w + 1) * h], vec![0.0f32; w * (h + 1)], vec![0u32; (w + 1) * (h + 1)]);
    for y in 0..h {
        for x in 0..w {
            let own = field.apart[y * w + x].powi(2);
            rows[y * (w + 1) + x + 1] = rows[y * (w + 1) + x] + own;
            columns[(y + 1) * w + x] = columns[y * w + x] + own;
            olds[(y + 1) * (w + 1) + x + 1] =
                olds[y * (w + 1) + x + 1] + olds[(y + 1) * (w + 1) + x] - olds[y * (w + 1) + x] + u32::from(field.old[y * w + x]);
        }
    }
    // How far each side is from the person, or none beyond the picture.
    let sides = |start: f32, way: f32, most: f32| {
        let inside = ROOM.into_iter().filter(move |room| *room >= least).map(move |room| (start + way * (room + 0.5), room));
        let inside = inside.filter(move |(place, _)| *place > 0.0 && *place < most).map(|(place, room)| (Some(place), room));
        std::iter::once((None, f32::MAX)).chain(inside).collect::<Vec<_>>()
    };
    let (lefts, rights) = (sides(left, -1.0, w as f32), sides(right, 1.0, w as f32));
    let (tops, lows) = (sides(top, -1.0, h as f32), sides(low, 1.0, h as f32));
    let mut best: Option<Seam> = None;
    for (left, a) in &lefts {
        for (right, b) in &rights {
            let (x0, x1) = (left.map_or(0, |x| x as usize), right.map_or(w, |x| x as usize));
            for (top, c) in &tops {
                for (low, d) in &lows {
                    let (y0, y1) = (top.map_or(0, |y| y as usize), low.map_or(h, |y| y as usize));
                    let is_free = olds[y1 * (w + 1) + x1] + olds[y0 * (w + 1) + x0] == olds[y0 * (w + 1) + x1] + olds[y1 * (w + 1) + x0];
                    let sides = [left.is_some(), right.is_some(), top.is_some(), low.is_some()];
                    if !is_free || sides == [false; 4] {
                        continue;
                    }
                    let (mut sum, mut count, mut near) = (0.0, 0, f32::MAX);
                    for (y, _) in [(y0, sides[2]), (y1, sides[3])].into_iter().filter(|(_, is_there)| *is_there) {
                        let y = y.min(h - 1);
                        sum += rows[y * (w + 1) + x1] - rows[y * (w + 1) + x0];
                        count += x1 - x0;
                        near = (x0..x1).map(|x| away[y * w + x]).fold(near, f32::min);
                    }
                    for (x, _) in [(x0, sides[0]), (x1, sides[1])].into_iter().filter(|(_, is_there)| *is_there) {
                        let x = x.min(w - 1);
                        sum += columns[y1 * w + x] - columns[y0 * w + x];
                        count += y1 - y0;
                        near = (y0..y1).map(|y| away[y * w + x]).fold(near, f32::min);
                    }
                    let margin = [*a, *b, *c, *d].into_iter().fold(near - 0.5, f32::min);
                    let apart = (sum / count.max(1) as f32).sqrt();
                    // More sides are more to see.
                    let score = score(apart, margin) + 0.12 * sides.iter().filter(|is_there| **is_there).count() as f32;
                    if margin >= least && best.is_none_or(|best| score < best.score) {
                        let shape = Shape::Rectangle { left: *left, top: *top, right: *right, low: *low };
                        best = Some(Seam { shape, margin, apart, cut: 0.0, score });
                    }
                }
            }
        }
    }
    best
}

/// How far each cell is from the nearest one that is marked, nearly.
pub fn distances(of: &[bool], w: usize, h: usize) -> Vec<f32> {
    const ASIDE: f32 = std::f32::consts::SQRT_2;
    let mut far: Vec<f32> = of.iter().map(|is_there| if *is_there { 0.0 } else { (w + h) as f32 }).collect();
    let mut pass = |cells: &mut dyn Iterator<Item = usize>, way: isize| {
        for i in cells {
            let (x, y) = ((i % w) as isize, (i / w) as isize);
            for (dx, dy, more) in [(-way, 0, 1.0), (0, -way, 1.0), (-way, -way, ASIDE), (way, -way, ASIDE)] {
                let (x, y) = (x + dx, y + dy);
                if x >= 0 && y >= 0 && x < w as isize && y < h as isize {
                    far[i] = far[i].min(far[y as usize * w + x as usize] + more);
                }
            }
        }
    };
    pass(&mut (0..w * h), 1);
    pass(&mut (0..w * h).rev(), -1);
    far
}

/// The connected parts of what is marked, each with its cells.
pub fn parts(of: &[bool], w: usize) -> Vec<Vec<usize>> {
    let mut left = of.to_vec();
    let mut all = Vec::new();
    for start in 0..of.len() {
        if !std::mem::take(&mut left[start]) {
            continue;
        }
        let (mut own, mut next) = (vec![start], 0);
        while let Some(&i) = own.get(next) {
            next += 1;
            let x = i % w;
            for (dx, dy) in [(-1isize, 0isize), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)] {
                let other = i as isize + dy * w as isize + dx;
                let is_inside = x as isize + dx >= 0 && x as isize + dx < w as isize && other >= 0 && other < of.len() as isize;
                if is_inside && std::mem::take(&mut left[other as usize]) {
                    own.push(other as usize);
                }
            }
        }
        all.push(own);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 120;
    const H: usize = 60;

    fn field(old: &[[usize; 4]], new: &[[usize; 4]], apart: impl Fn(usize, usize) -> f32) -> Field {
        let marked = |boxes: &[[usize; 4]]| {
            let is_in = |i: usize| boxes.iter().any(|[x, y, w, h]| (*x..x + w).contains(&(i % W)) && (*y..y + h).contains(&(i / W)));
            (0..W * H).map(is_in).collect()
        };
        Field { w: W, h: H, old: marked(old), new: marked(new), apart: (0..W * H).map(|i| apart(i % W, i / W)).collect() }
    }

    fn is_seen(shape: Shape, x: f32, y: f32) -> bool {
        match shape {
            Shape::Line { x: at, y: down, angle } => along([x - at, y - down], normal(angle)) > 0.0,
            Shape::Rectangle { left, top, right, low } => {
                x > left.unwrap_or(-1e9) && x < right.unwrap_or(1e9) && y > top.unwrap_or(-1e9) && y < low.unwrap_or(1e9)
            }
        }
    }

    #[track_caller]
    fn keeps(field: &Field, seam: &Seam) {
        for i in 0..W * H {
            let is_seen = is_seen(seam.shape, middle(i, W)[0], middle(i, W)[1]);
            assert!(!(field.new[i] && !is_seen) && !(field.old[i] && is_seen), "{seam:?} at {}, {}", i % W, i / W);
        }
    }

    #[test]
    fn a_line_between_two_people() {
        let field = field(&[[10, 10, 15, 50]], &[[80, 10, 15, 50]], |_, _| 1.0);
        let seam = best(&field, 2.0, false).unwrap();
        keeps(&field, &seam);
        assert!(matches!(seam.shape, Shape::Line { .. }) && seam.margin > 22.0, "{seam:?}");
        // A shadow that reaches far over the middle moves it away.
        let field = self::field(&[[10, 10, 15, 50]], &[[80, 10, 15, 50]], |x, y| if x < 62 && y > 40 { 30.0 } else { 1.0 });
        let seam = best(&field, 2.0, false).unwrap();
        keeps(&field, &seam);
        assert!(seam.apart < 2.0 && seam.margin > 5.0, "{seam:?}");
    }

    #[test]
    fn a_slanted_line_and_a_rectangle() {
        // One is above to the left, the other below to the right, and no upright line passes between.
        let field = field(&[[20, 0, 40, 20]], &[[55, 38, 40, 22]], |_, _| 1.0);
        keeps(&field, &best(&field, 2.0, false).unwrap());
        // Somebody between two others.
        let field = self::field(&[[5, 10, 15, 50], [100, 10, 15, 50]], &[[50, 20, 15, 40]], |_, _| 1.0);
        let seam = best(&field, 2.0, false).unwrap();
        keeps(&field, &seam);
        assert!(matches!(seam.shape, Shape::Rectangle { top: None, low: None, .. }) && seam.margin > 10.0, "{seam:?}");
    }

    #[test]
    fn people_who_cross_have_none() {
        let field = field(&[[10, 10, 50, 50]], &[[50, 10, 50, 50]], |_, _| 1.0);
        assert!(best(&field, 2.0, false).is_none());
        let seam = best(&field, 2.0, true).unwrap();
        assert!(seam.cut > 0.1 && seam.cut < 0.45, "{seam:?}");
        // With nobody else the whole new take shows.
        let seam = best(&self::field(&[], &[[50, 10, 50, 50]], |_, _| 5.0), 2.0, false).unwrap();
        assert!((0..W * H).all(|i| is_seen(seam.shape, middle(i, W)[0], middle(i, W)[1])), "{seam:?}");
    }

    #[test]
    fn parts_and_distances() {
        let field = field(&[[10, 10, 5, 5], [14, 15, 5, 5], [60, 0, 2, 60]], &[], |_, _| 0.0);
        assert_eq!(parts(&field.old, W).iter().map(Vec::len).collect::<Vec<_>>(), [120, 50]);
        let far = distances(&field.old, W, H);
        assert_eq!((far[30 * W + 70], far[12 * W + 12], far[12 * W + 5]), (9.0, 0.0, 5.0));
    }
}
