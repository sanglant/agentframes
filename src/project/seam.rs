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

impl Shape {
    /// Whether the new take is seen at a place.
    pub fn shows(&self, [x, y]: [f32; 2]) -> bool {
        match *self {
            Shape::Line { x: at, y: down, angle } => along([x - at, y - down], normal(angle)) > 0.0,
            Shape::Rectangle { left, top, right, low } => {
                x > left.unwrap_or(f32::MIN) && x < right.unwrap_or(f32::MAX) && y > top.unwrap_or(f32::MIN) && y < low.unwrap_or(f32::MAX)
            }
        }
    }

    /// How far a place is from the seam.
    pub fn away(&self, [x, y]: [f32; 2]) -> f32 {
        match *self {
            Shape::Line { x: at, y: down, angle } => along([x - at, y - down], normal(angle)).abs(),
            Shape::Rectangle { left, top, right, low } => {
                // Beyond a corner it is that from the corner.
                let beyond = |at: f32, low: Option<f32>, high: Option<f32>| {
                    low.map_or(0.0, |low| (low - at).max(0.0)).max(high.map_or(0.0, |high| (at - high).max(0.0)))
                };
                let (across, down) = (beyond(x, left, right), beyond(y, top, low));
                if across > 0.0 || down > 0.0 {
                    return across.hypot(down);
                }
                [left.map(|left| x - left), right.map(|right| right - x), top.map(|top| y - top), low.map(|low| low - y)]
                    .into_iter()
                    .flatten()
                    .fold(f32::MAX, f32::min)
            }
        }
    }

    /// The cells that it goes through.
    fn cells(&self, w: usize, h: usize) -> Vec<usize> {
        let is_in = |p: [f32; 2]| p[0] >= 0.0 && p[1] >= 0.0 && p[0] < w as f32 && p[1] < h as f32;
        let cell = |p: [f32; 2]| p[1] as usize * w + p[0] as usize;
        match *self {
            Shape::Line { x, y, angle } => {
                let (n, far) = (normal(angle), (w + h) as i32);
                let places = (-far..=far).map(|step| [x - n[1] * step as f32, y + n[0] * step as f32]);
                places.filter(|p| is_in(*p)).map(cell).collect()
            }
            Shape::Rectangle { left, top, right, low } => {
                let end = |side: Option<f32>, most: usize| side.map_or(most, |side| (side as usize).min(most));
                let (x0, x1, y0, y1) = (left.map_or(0, |x| x as usize), end(right, w), top.map_or(0, |y| y as usize), end(low, h));
                let upright = [left, right].into_iter().flatten().flat_map(|x| (y0..y1).map(move |y| y * w + (x as usize).min(w - 1)));
                let level = [top, low].into_iter().flatten().flat_map(|y| (x0..x1).map(move |x| (y as usize).min(h - 1) * w + x));
                upright.chain(level).collect()
            }
        }
    }
}

impl Seam {
    /// The same seam, by what differs along it in another field.
    pub fn seen_in(self, field: &Field) -> Seam {
        let cells = self.shape.cells(field.w, field.h);
        Seam { apart: differing(field, &cells), worst: worst(field, &cells), ..self }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Seam {
    pub shape: Shape,
    /// Cells from the seam to the nearest person.
    pub margin: f32,
    /// How different both takes look along it: the root of the mean square, in levels.
    pub apart: f32,
    /// How different they look where it is worst, and where that is: a shadow that is cut there, or the edge of a thing.
    pub worst: (f32, [f32; 2]),
    /// The share of the old people that lies on the wrong side, and that of the new ones, added.
    pub cut: f32,
    score: f32,
}

/// Degrees between two lines that are tried.
const TURN: usize = 3;
/// How far a side of a rectangle can be from the person, in cells.
const ROOM: [f32; 8] = [3.0, 5.0, 8.0, 12.0, 18.0, 27.0, 40.0, 60.0];

/// Cells along a seam over which its worst part is measured. A single one that differs is not seen.
const PART: usize = 4;

/// A seam near a person, or one along which the takes differ, is worse. A shadow that it cuts through is short beside its length, and
/// is seen all the same.
fn score(apart: f32, worst: f32, margin: f32) -> f32 {
    apart / 4.0 + worst / 12.0 + 6.0 / margin.max(0.5)
}

/// How different both takes look over these cells, as the root of the mean square.
fn differing(field: &Field, cells: &[usize]) -> f32 {
    (cells.iter().map(|i| field.apart[*i].powi(2)).sum::<f32>() / cells.len().max(1) as f32).sqrt()
}

/// Where the cells along a seam differ most, as the mean of a few that follow each other.
fn worst(field: &Field, cells: &[usize]) -> (f32, [f32; 2]) {
    let part = |part: &[usize]| part.iter().map(|i| field.apart[*i]).sum::<f32>() / part.len() as f32;
    let all = cells.windows(PART.min(cells.len()).max(1)).map(|own| (part(own), middle(own[own.len() / 2], field.w)));
    all.max_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or_default()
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

/// The line across `n` at this distance.
fn laid(field: &Field, angle: f32, offset: f32) -> Shape {
    let n = normal(angle);
    let center = [field.w as f32 / 2.0, field.h as f32 / 2.0];
    let off = offset - along(center, n);
    Shape::Line { x: center[0] + n[0] * off, y: center[1] + n[1] * off, angle }
}

/// That line, what differs along it, and what where most does.
fn at(field: &Field, angle: f32, offset: f32) -> (Shape, f32, (f32, [f32; 2])) {
    let shape = laid(field, angle, offset);
    let cells = shape.cells(field.w, field.h);
    (shape, differing(field, &cells), worst(field, &cells))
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
        let (shape, apart, worst) = at(field, angle, offset);
        let margin = (new - 0.5 - offset).min(old.map_or(f32::MAX, |old| offset - old - 0.5));
        let is_none = old.is_none() && offset < edge;
        Seam { shape, margin, apart, worst, cut: 0.0, score: if is_none { 0.0 } else { score(apart, worst.0, margin) } }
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
    let (shape, apart, worst) = at(field, angle, best.1 as f32 - far as f32);
    Seam { shape, margin: 0.0, apart, worst, cut: best.0, score: best.0 * 100.0 + apart / 4.0 }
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
                    let more = 0.12 * sides.iter().filter(|is_there| **is_there).count() as f32;
                    let is_better = |score: f32| best.is_none_or(|best| score + more < best.score);
                    // Its worst part takes longer to find, so only where it could still be the best.
                    if margin < least || !is_better(score(apart, 0.0, margin)) {
                        continue;
                    }
                    let shape = Shape::Rectangle { left: *left, top: *top, right: *right, low: *low };
                    let worst = worst(field, &shape.cells(w, h));
                    let score = score(apart, worst.0, margin);
                    if is_better(score) {
                        best = Some(Seam { shape, margin, apart, worst, cut: 0.0, score: score + more });
                    }
                }
            }
        }
    }
    best
}

/// A line that moves with the people.
#[derive(Clone, Debug)]
pub struct Moving {
    /// Where it is at every moment, and before the first and after the last one, half a step away.
    pub shapes: Vec<Shape>,
    pub margin: f32,
    pub apart: f32,
    score: f32,
}

/// The line that is between the old and the new people at every moment, although their ways cross. `moments` follow each other so
/// closely that people go straight on between two of them.
pub fn moving(moments: &[Field], least: f32) -> Option<Moving> {
    let all = (0..360).step_by(2 * TURN).filter_map(|angle| led(moments, angle as f32, least));
    all.min_by(|a, b| a.score.total_cmp(&b.score))
}

fn led(moments: &[Field], angle: f32, least: f32) -> Option<Moving> {
    let n = normal(angle);
    let (w, h) = (moments.first()?.w as f32, moments[0].h as f32);
    let corners = [[0.0, 0.0], [w, 0.0], [0.0, h], [w, h]].map(|corner| along(corner, n));
    let (near, far) = (corners.into_iter().fold(f32::MAX, f32::min), corners.into_iter().fold(f32::MIN, f32::max));
    // The room between them. Where one of them is not there, it goes on to the edge of the picture.
    let mut rooms: Vec<(f32, f32)> = Vec::new();
    for field in moments {
        let low = ends(field, &field.old, n).map_or(near, |(_, high)| high + 0.5);
        let high = ends(field, &field.new, n).map_or(far, |(low, _)| low - 0.5);
        rooms.push((low, high));
    }
    let on = |a: (f32, f32), b: (f32, f32)| (b.0 + (b.0 - a.0) / 2.0, b.1 + (b.1 - a.1) / 2.0);
    if let [first, second, .., last, end] = rooms[..] {
        rooms.insert(0, on(second, first));
        rooms.push(on(last, end));
    }
    if rooms.iter().any(|(low, high)| high - low < 2.0 * least) {
        return None;
    }
    // It stays where it is as long as it can, and never comes nearer than a third of the room.
    let held: Vec<(f32, f32)> = rooms.iter().map(|(low, high)| (low + (high - low) / 3.0, high - (high - low) / 3.0)).collect();
    let mut offsets = Vec::new();
    let mut now = (held[0].0 + held[0].1) / 2.0;
    for (low, high) in &held {
        now = now.clamp(*low, *high);
        offsets.push(now);
    }
    let margin = offsets.iter().zip(&rooms).map(|(offset, (low, high))| (offset - low).min(high - offset)).fold(f32::MAX, f32::min);
    let last = moments.len() - 1;
    let shapes: Vec<Shape> = offsets.iter().map(|offset| laid(&moments[0], angle, *offset)).collect();
    let extra = (offsets.len() - moments.len()) / 2;
    let apart = |i: usize| at(&moments[i.saturating_sub(extra).min(last)], angle, offsets[i]).1;
    let apart = ((0..offsets.len()).map(|i| apart(i).powi(2)).sum::<f32>() / offsets.len() as f32).sqrt();
    Some(Moving { shapes, margin, apart, score: score(apart, 0.0, margin) })
}

/// Which of the cells in `all` belong to the first and which to the second: whoever is nearer on a way through such cells. A part that
/// touches neither belongs to nobody.
pub fn divided(all: &[bool], first: &[bool], second: &[bool], w: usize) -> (Vec<bool>, Vec<bool>) {
    let mut owner: Vec<u8> = first.iter().zip(second).map(|(first, second)| if *first { 1 } else { u8::from(*second) * 2 }).collect();
    let mut next: std::collections::VecDeque<usize> = (0..owner.len()).filter(|i| owner[*i] > 0).collect();
    while let Some(i) = next.pop_front() {
        for other in around(i, w, all.len()) {
            if all[other] && owner[other] == 0 {
                owner[other] = owner[i];
                next.push_back(other);
            }
        }
    }
    (owner.iter().map(|owner| *owner == 1).collect(), owner.iter().map(|owner| *owner == 2).collect())
}

/// The eight cells around one, as far as they are in the grid.
fn around(i: usize, w: usize, count: usize) -> impl Iterator<Item = usize> {
    let (x, y) = ((i % w) as isize, (i / w) as isize);
    let places = [(-1isize, 0isize), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)].map(|(dx, dy)| (x + dx, y + dy));
    let (w, h) = (w as isize, (count / w) as isize);
    places.into_iter().filter(move |(x, y)| *x >= 0 && *x < w && *y >= 0 && *y < h).map(move |(x, y)| (y * w + x) as usize)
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
            own.extend(around(i, w, of.len()).filter(|other| std::mem::take(&mut left[*other])));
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

    #[track_caller]
    fn keeps(field: &Field, seam: &Seam) {
        for i in 0..W * H {
            let is_seen = seam.shape.shows(middle(i, W));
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
        assert!((0..W * H).all(|i| seam.shape.shows(middle(i, W))), "{seam:?}");
    }

    #[test]
    fn a_shadow_across_the_seam_is_found() {
        // It is as dark as it is short: hardly anything of the whole seam, and yet cut in two.
        let field = field(&[[10, 10, 15, 50]], &[[80, 10, 15, 50]], |_, y| if (30..34).contains(&y) { 40.0 } else { 1.0 });
        let seam = best(&field, 2.0, false).unwrap();
        assert!(seam.apart < 15.0 && seam.worst.0 > 30.0 && (seam.worst.1[1] - 32.0).abs() < 4.0, "{seam:?}");
    }

    #[test]
    fn a_line_goes_along_with_people_whose_ways_cross() {
        // The old one leaves to the left, the new one comes from the right to where the old one was.
        let people = |i: usize| field(&[[40 - 5 * i, 10, 12, 50]], &[[90 - 7 * i, 10, 12, 50]], |_, _| 1.0);
        let moments: Vec<Field> = (0..8).map(people).collect();
        let all = |of: fn(&Field) -> &Vec<bool>| (0..W * H).map(|i| moments.iter().any(|field| of(field)[i])).collect();
        let whole = Field { w: W, h: H, old: all(|field| &field.old), new: all(|field| &field.new), apart: vec![1.0; W * H] };
        assert!(best(&whole, 1.0, false).is_none());
        let moving = moving(&moments, 3.0).unwrap();
        assert_eq!(moving.shapes.len(), 10);
        for (field, shape) in moments.iter().zip(&moving.shapes[1..]) {
            keeps(field, &Seam { shape: *shape, margin: 0.0, apart: 0.0, worst: Default::default(), cut: 0.0, score: 0.0 });
        }
        assert!(moving.margin >= 3.0, "{moving:?}");
        // Where they are in each other's place at the same moment there is none.
        let moments: Vec<Field> = (0..8).map(|i| field(&[[10 + 8 * i, 10, 12, 50]], &[[80 - 8 * i, 10, 12, 50]], |_, _| 1.0)).collect();
        assert!(super::moving(&moments, 1.0).is_none());
    }

    #[test]
    fn parts_and_distances() {
        let field = field(&[[10, 10, 5, 5], [14, 15, 5, 5], [60, 0, 2, 60]], &[], |_, _| 0.0);
        assert_eq!(parts(&field.old, W).iter().map(Vec::len).collect::<Vec<_>>(), [120, 50]);
        let far = distances(&field.old, W, H);
        assert_eq!((far[30 * W + 70], far[12 * W + 12], far[12 * W + 5]), (9.0, 0.0, 5.0));
        // Legs belong to who stands on them, although the other one's head is nearer.
        let people = self::field(&[[10, 0, 10, 20]], &[[24, 0, 10, 50]], |_, _| 0.0);
        let legs = self::field(&[[10, 20, 10, 40], [24, 50, 10, 10], [80, 0, 9, 9]], &[], |_, _| 0.0).old;
        let (old, new) = divided(&legs, &people.old, &people.new, W);
        assert_eq!([old, new].map(|own| own.iter().filter(|own| **own).count()), [600, 600]);
    }
}
