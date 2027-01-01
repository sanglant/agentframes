//! Where the background of a recording went since one of its frames, for what hangs in it.
//!
//! Steps from frame to frame are exact, but their errors add up, and where a hand passes before the camera there are none. So
//! every frame is also compared with the marked one itself, or with one that was, where that is out of sight. Least squares
//! weigh both.

use super::motion::{background, Pyramid, Shift};

/// How far off a step and a comparison usually are, in pixels of the small picture. What is near and what is far move apart when
/// the camera goes anywhere, so after a while a comparison is off by much more than a step, and only keeps the errors of those
/// from adding up.
const STEP_OFF: f64 = 0.06;
const LOOK_OFF: f64 = 1.5;
/// From here on a move is believed.
const TRUST: f32 = 0.4;
/// Pictures that others are compared with, at most.
const KEYS: usize = 12;

/// Two pictures, and the part of the first one that counts.
pub(super) type Pair<'a> = (&'a Pyramid, &'a Pyramid, Option<[f64; 4]>);

/// Points that carry the move: each move of the picture is known by where these two go.
type Points = [f64; 4];

fn carried(shift: Shift, [ax, ay, bx, by]: Points) -> Points {
    let (a, b, x, y) = (f64::from(shift.a), f64::from(shift.b), f64::from(shift.x), f64::from(shift.y));
    let one = |px: f64, py: f64| [a * px - b * py + x, b * px + a * py + y];
    let ([ax, ay], [bx, by]) = (one(ax, ay), one(bx, by));
    [ax, ay, bx, by]
}

/// The move of the background from frame `n` to every frame: a, b, x, y as in `Shift`. None where nobody can know, as after a cut.
/// `frames` gives the pictures of a range, in any order of ranges.
/// `area` is the part of frame `n` to go by, in pixels.
pub(super) fn room<E>(
    count: usize,
    n: usize,
    area: Option<[f64; 4]>,
    together: usize,
    mut frames: impl FnMut(std::ops::Range<usize>) -> Result<Vec<Pyramid>, E>,
    at_once: impl Fn(&[Pair], &(dyn Fn(&Pair) -> (Shift, f32) + Sync)) -> Vec<(Shift, f32)>,
) -> Result<Vec<Option<[f64; 4]>>, E> {
    let compare = |pair: &Pair| background(pair.0, pair.1, pair.2);
    let believed = |(shift, sure): (Shift, f32)| (sure >= TRUST).then_some(shift);
    let first = frames(n..n + 1)?.remove(0);
    let [w, h] = first.size().map(|side| side as f64);
    let start: Points = [w * 0.2, h * 0.5, w * 0.8, h * 0.5];

    let back = |p: Points| {
        let (dx, dy, long) = (p[2] - p[0], p[3] - p[1], start[2] - start[0]);
        let (a, b) = (dx / long, dy / long);
        [a, b, p[0] - a * start[0] + b * start[1], p[1] - b * start[0] - a * start[1]]
    };
    // The same part of the room in another frame.
    let there = |place: Option<Points>| {
        area.zip(place).map(|([x, y, w, h], place)| {
            let [a, b, right, down] = back(place);
            let (wide, tall) = (w * a.abs() + h * b.abs(), w * b.abs() + h * a.abs());
            let (mx, my) = (x + w / 2.0, y + h / 2.0);
            [a * mx - b * my + right - wide / 2.0, b * mx + a * my + down - tall / 2.0, wide, tall]
        })
    };

    // The step to each frame from the one before, and how each lies against the marked one.
    let (mut steps, mut looks): (Vec<Option<Shift>>, Vec<Option<Points>>) = (Vec::new(), Vec::new());
    let (mut last, mut place): (Option<Pyramid>, Option<Points>) = (None, Some(start));
    for from in (0..count).step_by(together.max(1)) {
        let some = frames(from..(from + together).min(count))?;
        // The file may end before the stretch does.
        if some.is_empty() {
            break;
        }
        let pairs: Vec<Pair> = some.iter().map(|one| (&first, one, area)).collect();
        looks.extend(at_once(&pairs, &compare).into_iter().map(|seen| believed(seen).map(|shift| carried(shift, start))));
        if last.is_none() {
            steps.push(None);
        }
        let mut pairs: Vec<Pair> = Vec::new();
        for (i, one) in some.iter().enumerate() {
            let Some(before) = (if i == 0 { last.as_ref() } else { some.get(i - 1) }) else { continue };
            place = looks[from + i - 1].or(place);
            pairs.push((before, one, there(place)));
        }
        steps.extend(at_once(&pairs, &compare).into_iter().map(believed));
        last = some.into_iter().next_back();
    }
    let count = looks.len();
    looks[n] = Some(start);

    // Where the marked picture is out of sight, the last one that still was compared takes its place.
    for is_after in [true, false] {
        let mut key = n;
        for _ in 0..KEYS {
            let next = if is_after {
                (key..count).take_while(|i| looks[*i].is_some()).last()
            } else {
                (0..=key).rev().take_while(|i| looks[*i].is_some()).last()
            };
            let Some(next) = next.filter(|next| *next != key) else { break };
            // Something that only passes before the camera needs no other picture: it is known again behind it.
            let rest = if is_after { next + 1..count } else { 0..next };
            let missing = rest.clone().filter(|i| looks[*i].is_none()).count();
            if rest.is_empty() || missing < rest.len().min(15) {
                break;
            }
            key = next;
            let (from, place) = (frames(key..key + 1)?.remove(0), looks[key].unwrap_or(start));
            let mut at = rest.start;
            while at < rest.end {
                let some = frames(at..(at + together).min(rest.end))?;
                if some.is_empty() {
                    break;
                }
                let pairs: Vec<Pair> = some.iter().map(|one| (&from, one, there(Some(place)))).collect();
                for (i, seen) in at_once(&pairs, &compare).into_iter().enumerate() {
                    looks[at + i] = looks[at + i].or(believed(seen).map(|shift| carried(shift, place)));
                }
                at += some.len();
            }
        }
    }
    let places = joined(&steps, &looks, n);
    Ok(places.into_iter().map(|place| place.map(back)).collect())
}

/// The way that agrees best with all steps and all looks.
fn joined(steps: &[Option<Shift>], looks: &[Option<Points>], n: usize) -> Vec<Option<Points>> {
    let count = looks.len();
    // First along the steps, then from look to look.
    let mut places: Vec<Option<Points>> = looks.to_vec();
    for i in 1..count {
        places[i] = places[i].or(places[i - 1].zip(steps[i]).map(|(place, step)| carried(step, place)));
    }
    for i in (1..count).rev() {
        places[i - 1] = places[i - 1].or(places[i].zip(steps[i]).map(|(place, step)| carried(step.inverse(), place)));
    }
    let Some((from, to)) = places.iter().position(Option::is_some).zip(places.iter().rposition(Option::is_some)) else { return places };
    let mut now: Vec<Points> = Vec::new();
    for i in from..=to {
        let before = now.last().copied();
        now.push(places[i].unwrap_or_else(|| {
            // Hidden for a moment: on the way from the last place to the next one.
            let next = (i..=to).find(|j| places[*j].is_some()).unwrap_or(to);
            let (a, b) = (before.unwrap_or_default(), places[next].unwrap_or_default());
            std::array::from_fn(|k| a[k] + (b[k] - a[k]) / (next - i + 1) as f64)
        }));
    }
    let long = now.len();
    let mut trust = vec![1.0f64; long];
    for _ in 0..8 {
        let mut next = now.clone();
        for k in 0..4 {
            // Three lines of numbers: each place is tied to the ones beside it by a step, and to its own look.
            let (mut own, mut beside, mut pull) = (vec![1e-9; long], vec![0.0; long], vec![0.0; long]);
            for i in 0..long {
                pull[i] += own[i] * now[i][k];
                if let Some(look) = looks[from + i] {
                    let weight = if from + i == n { 1e6 } else { trust[i] / (LOOK_OFF * LOOK_OFF) };
                    own[i] += weight;
                    pull[i] += weight * look[k];
                }
                if i == 0 {
                    continue;
                }
                let (weight, way) = match steps[from + i] {
                    Some(step) => (1.0 / (STEP_OFF * STEP_OFF), carried(step, now[i - 1])[k] - now[i - 1][k]),
                    None => (1e-3, 0.0),
                };
                own[i] += weight;
                own[i - 1] += weight;
                beside[i] = -weight;
                pull[i] += weight * way;
                pull[i - 1] -= weight * way;
            }
            for i in 1..long {
                let share = beside[i] / own[i - 1];
                own[i] -= share * beside[i];
                pull[i] -= share * pull[i - 1];
            }
            let mut after = 0.0;
            for i in (0..long).rev() {
                after = (pull[i] - if i + 1 < long { beside[i + 1] * after } else { 0.0 }) / own[i];
                next[i][k] = after;
            }
        }
        now = next;
        for (i, trust) in trust.iter_mut().enumerate() {
            let Some(look) = looks[from + i] else { continue };
            let off = (0..4).map(|k| (look[k] - now[i][k]).powi(2)).sum::<f64>().sqrt();
            *trust = 1.0 / (1.0 + (off / (3.0 * LOOK_OFF)).powi(2));
        }
    }
    (0..count).map(|i| (from..=to).contains(&i).then(|| now[i - from])).collect()
}

#[cfg(test)]
mod tests {
    use super::super::motion::tests::{picture, spots};
    use super::*;

    /// A wall with marks that goes its way while the camera shakes. In some frames something is right before the lens.
    fn walk(hidden: std::ops::Range<usize>) -> (Vec<Pyramid>, Vec<[f64; 2]>) {
        let way: Vec<[f64; 2]> =
            (0..60).map(|i| [f64::from(i) * 0.9 + (f64::from(i) * 1.7).sin() * 2.0, (f64::from(i) * 0.9).cos() * 3.0]).collect();
        let of = |(i, at): (usize, &[f64; 2])| {
            picture(320, 240, |x, y| if hidden.contains(&i) { 250.0 } else { spots(3, x - at[0], y - at[1]) })
        };
        (way.iter().enumerate().map(of).collect(), way)
    }

    #[test]
    fn it_is_where_it_was_after_something_passed_by() {
        let (frames, way) = walk(25..31);
        let take = |range: std::ops::Range<usize>| Ok::<_, ()>(frames[range].to_vec());
        let found = room(60, 10, None, 16, take, |pairs, work| pairs.iter().map(work).collect()).unwrap();
        for (i, (found, at)) in found.iter().zip(&way).enumerate() {
            let [a, b, x, y] = found.unwrap();
            let off =
                (x + (a - 1.0) * 160.0 - b * 120.0 - (at[0] - way[10][0])).hypot(y + b * 160.0 + (a - 1.0) * 120.0 - (at[1] - way[10][1]));
            let most = if (25..31).contains(&i) { 8.0 } else { 0.15 };
            assert!(off < most, "frame {i} is {off} pixels off");
        }
    }
}
