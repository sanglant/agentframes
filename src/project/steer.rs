//! The part of a video that shows in every frame, from what is known about its camera and about the things in it.
//!
//! Smoothing happens in the still world: a wanted window is brought there by taking the camera's way out, is made calm, and is brought
//! back. So a stabilized picture and a camera that goes along are the same work with different windows.

use super::focus::{Edges, Hold, On, Shot, Steady, Steer};
use crate::model::View;

/// Where something is in a frame, in pixels of the shown video.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub x: f64,
    pub y: f64,
    /// Its height, and how far it is turned, in radians and clockwise.
    pub h: f64,
    pub turn: f64,
    /// Whether it was seen there, or is only thought to be there.
    pub is_seen: bool,
}

/// How a frame lies on the one before: `(a, b, x, y)` maps a point of the frame before to `(a·x - b·y + x, b·x + a·y + y)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    pub a: f64,
    pub b: f64,
    pub x: f64,
    pub y: f64,
}

/// What was found in the frames of a clip.
pub struct Seen {
    /// The move of the camera from the frame before; `None` where a new shot of the recording begins.
    pub camera: Vec<Option<Move>>,
    /// For every shot of the focus, where its thing is. Empty for those that need no looking.
    pub things: Vec<Vec<Pose>>,
}

/// Seconds over which a camera that goes along is calmed, and one that is stabilized at most.
const ALONG: f64 = 0.45;
const CALMEST: f64 = 2.4;
/// Seconds that take the noise out of a lock: of the place, and of the size and the turn, which show less and are measured worse.
const NOISE: (f64, f64) = (0.012, 0.09);
/// How much closer a stabilized picture may go, and the largest share of the box that a lock gives a thing by itself.
const CLOSEST: f64 = 1.4;
const FILLED: f64 = 0.62;
/// No window is smaller than this share of the picture.
const LEAST: f64 = 0.08;
/// Seconds over which a lock goes closer before it has to.
const AHEAD: f64 = 0.5;

/// A window: its middle, the logarithm of its width, and its turn.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Window {
    x: f64,
    y: f64,
    size: f64,
    turn: f64,
}

impl Move {
    pub const NONE: Move = Move { a: 1.0, b: 0.0, x: 0.0, y: 0.0 };

    fn apply(self, x: f64, y: f64) -> (f64, f64) {
        (self.a * x - self.b * y + self.x, self.b * x + self.a * y + self.y)
    }

    /// First this one, then the other.
    fn then(self, next: Move) -> Move {
        let (x, y) = next.apply(self.x, self.y);
        Move { a: next.a * self.a - next.b * self.b, b: next.b * self.a + next.a * self.b, x, y }
    }

    fn back(self) -> Move {
        let size = (self.a * self.a + self.b * self.b).max(1e-12);
        let (a, b) = (self.a / size, -self.b / size);
        Move { a, b, x: -(a * self.x - b * self.y), y: -(b * self.x + a * self.y) }
    }

    fn window(self, w: Window) -> Window {
        let (x, y) = self.apply(w.x, w.y);
        Window { x, y, size: w.size + self.a.hypot(self.b).max(1e-9).ln(), turn: w.turn + self.b.atan2(self.a) }
    }
}

/// The picture and the shape of the box in it.
struct Frame {
    w: f64,
    h: f64,
    /// Width of the box over its height.
    aspect: f64,
    fps: f64,
}

impl Frame {
    /// The width of the largest window that is not turned.
    fn widest(&self) -> f64 {
        self.w.min(self.h * self.aspect)
    }

    /// Half of the room that a window takes.
    fn reach(&self, w: Window) -> (f64, f64) {
        let (wide, high) = (w.size.exp() / 2.0, w.size.exp() / self.aspect / 2.0);
        let (sin, cos) = (w.turn.sin().abs(), w.turn.cos().abs());
        (wide * cos + high * sin, wide * sin + high * cos)
    }

    /// The nearest window that lies inside of the picture: smaller if it has to be, then moved.
    fn inside(&self, mut w: Window) -> Window {
        w.size = w.size.clamp((self.widest() * LEAST).ln(), self.widest().ln());
        let (x, y) = self.reach(w);
        w.size += (self.w / 2.0 / x).min(self.h / 2.0 / y).min(1.0).ln();
        let (x, y) = self.reach(w);
        // Rounding may leave less than no room.
        w.x = w.x.clamp(x.min(self.w / 2.0), (self.w - x).max(self.w / 2.0));
        w.y = w.y.clamp(y.min(self.h / 2.0), (self.h - y).max(self.h / 2.0));
        w
    }

    /// How many times as large a window can be made around a point that keeps its place in it, until it meets an edge.
    fn room(&self, w: Window, at: (f64, f64)) -> f64 {
        let (wide, high) = (w.size.exp() / 2.0, w.size.exp() / self.aspect / 2.0);
        let (sin, cos) = w.turn.sin_cos();
        let mut most = f64::INFINITY;
        for (x, y) in [(-wide, -high), (wide, -high), (-wide, high), (wide, high)] {
            let (dx, dy) = (w.x + x * cos - y * sin - at.0, w.y + x * sin + y * cos - at.1);
            for (d, at, end) in [(dx, at.0, self.w), (dy, at.1, self.h)] {
                let room = if d > 1e-9 {
                    (end - at) / d
                } else if d < -1e-9 {
                    at / -d
                } else {
                    f64::INFINITY
                };
                most = most.min(room.max(0.0));
            }
        }
        most
    }
}

/// The nearest view that lies inside of a picture of this size. It goes up to one and a half times closer to a point rather than move
/// it to another place, because an eye that looks there sees that first.
pub fn inside(view: View, at: (f32, f32), (w, h): (usize, usize)) -> View {
    let aspect = f64::from(view.w) / f64::from(view.h);
    let frame = Frame { w: w as f64, h: h as f64, aspect, fps: 1.0 };
    let window =
        Window { x: view.x.into(), y: view.y.into(), size: f64::from(view.w).max(1e-6).ln(), turn: f64::from(view.turn).to_radians() };
    let share = frame.room(window, (at.0.into(), at.1.into())).clamp(1.0 / 1.5, 1.0);
    let (x, y) = (f64::from(at.0), f64::from(at.1));
    let window = Window { x: x + (window.x - x) * share, y: y + (window.y - y) * share, size: window.size + share.ln(), ..window };
    let window = frame.inside(window);
    let wide = window.size.exp();
    View { x: window.x as f32, y: window.y as f32, w: wide as f32, h: (wide / aspect) as f32, ..view }
}

/// The view of every frame from the first one of the clip on, or `None` if there is none.
pub fn views(steer: &Steer, seen: &Seen, (w, h): (usize, usize), aspect: f64, fps: f64) -> Vec<View> {
    let frame = Frame { w: w as f64, h: h as f64, aspect, fps };
    let count = seen.camera.len();
    let base = {
        let middle = Window { x: steer.point.0 * frame.w, y: steer.point.1 * frame.h, size: frame.widest().ln(), turn: 0.0 };
        steadied(&frame, vec![frame.inside(middle); count], steer.steady, 0.0, seen)
    };
    let mut all = base;
    for (i, shot) in steer.shots.iter().enumerate() {
        let mut own = shown(&frame, steer.steady, shot, seen, &seen.things[i]);
        if shot.edges == Edges::Zoom {
            own.iter_mut().for_each(|window| *window = frame.inside(*window));
        }
        let next = steer.shots.get(i + 1).and_then(|next| Some((next.from?, next.glide)));
        for (n, window) in all.iter_mut().enumerate() {
            *window = mixed(*window, own[n], weight(shot, next, steer.span.0 + n as f64 / fps));
        }
    }
    let may_reach_out = steer.shots.iter().any(|shot| shot.edges == Edges::Mirror);
    let view = |window: Window| {
        let window = if may_reach_out { window } else { frame.inside(window) };
        let round = |n: f64, most: f64| ((n * most).round() / most) as f32;
        let wide = window.size.exp();
        View {
            x: round(window.x, 1000.0),
            y: round(window.y, 1000.0),
            w: round(wide, 1000.0),
            h: round(wide / aspect, 1000.0),
            turn: round(window.turn.to_degrees(), 10000.0),
        }
    };
    all.into_iter().map(view).collect()
}

/// How much of a shot shows at a second of the file. One that is followed at once stays until the next one is there.
fn weight(shot: &Shot, next: Option<(f64, f64)>, t: f64) -> f64 {
    let ramp = |from: f64, seconds: f64| {
        let p = if seconds > 0.0 { ((t - from) / seconds).clamp(0.0, 1.0) } else { f64::from(u8::from(t >= from - 1e-6)) };
        p * p * p * (p * (p * 6.0 - 15.0) + 10.0)
    };
    let came = shot.from.map_or(1.0, |from| ramp(from, shot.glide));
    let left = shot.to.map_or(0.0, |to| match next.filter(|(from, _)| *from <= to + shot.glide) {
        Some((from, glide)) => ramp((from + glide).max(to), 0.0),
        None => ramp(to, shot.glide),
    });
    came * (1.0 - left)
}

fn mixed(a: Window, b: Window, share: f64) -> Window {
    let mix = |a: f64, b: f64| a + (b - a) * share;
    // The short way round.
    let turn = a.turn + (b.turn - a.turn + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
    Window { x: mix(a.x, b.x), y: mix(a.y, b.y), size: mix(a.size, b.size), turn: mix(a.turn, turn) }
}

fn shown(frame: &Frame, steady: Option<Steady>, shot: &Shot, seen: &Seen, poses: &[Pose]) -> Vec<Window> {
    let count = seen.camera.len();
    let widest = frame.widest();
    // As high as the thing, so that `size` is a share of it.
    let fitted =
        |high: f64, size: Option<f64>| size.map_or(widest, |size| (high / size * frame.aspect).min(widest).max(widest * LEAST)).ln();
    let around = |x: f64, y: f64, size: f64| {
        let wide = size.exp();
        let (dx, dy) = ((0.5 - shot.place.0) * wide, (0.5 - shot.place.1) * wide / frame.aspect);
        Window { x: x + dx, y: y + dy, size, turn: 0.0 }
    };
    let still = match shot.on {
        On::Point(x, y) => Some(around(x * frame.w, y * frame.h, widest.ln())),
        On::Area([x, y, w, h]) => {
            // All of it shows, also if it is wide and low.
            let high = (h * frame.h).max(w * frame.w / frame.aspect);
            Some(around((x + w / 2.0) * frame.w, (y + h / 2.0) * frame.h, fitted(high, Some(shot.size.unwrap_or(0.8)))))
        }
        On::Face(_) | On::Thing(..) => None,
    };
    if let Some(window) = still {
        return steadied(frame, vec![frame.inside(window); count], steady, 0.0, seen);
    }
    if poses.len() != count || !poses.iter().any(|pose| pose.is_seen) {
        let middle = Window { x: frame.w / 2.0, y: frame.h / 2.0, size: widest.ln(), turn: 0.0 };
        return steadied(frame, vec![middle; count], steady, 0.0, seen);
    }
    if shot.hold == Hold::Lock {
        return locked(frame, shot, seen, poses);
    }
    // The size of a thing changes with every breath; the camera goes closer or farther only slowly.
    let highs = calmed(&poses.iter().map(|pose| pose.h.max(1.0).ln()).collect::<Vec<_>>(), 1.2 * frame.fps, &cuts(seen));
    let windows = poses.iter().zip(highs).map(|(pose, high)| {
        let window = around(pose.x, pose.y, fitted(high.exp(), shot.size));
        // Before it is calmed, or the camera would run into the edge and stop there with a jerk.
        if shot.edges == Edges::Zoom {
            frame.inside(window)
        } else {
            window
        }
    });
    steadied(frame, windows.collect(), steady, ALONG, seen)
}

/// The frames at which another shot of the recording begins, the first one and the end included.
fn cuts(seen: &Seen) -> Vec<usize> {
    let mut cuts = vec![0];
    cuts.extend((1..seen.camera.len()).filter(|n| seen.camera[*n].is_none()));
    cuts.push(seen.camera.len());
    cuts
}

/// Windows made calm over some seconds, or longer if the camera is to be stabilized. They stay inside of the picture.
fn steadied(frame: &Frame, windows: Vec<Window>, steady: Option<Steady>, seconds: f64, seen: &Seen) -> Vec<Window> {
    let (is_still, calm) = match steady {
        Some(Steady::Still) => (true, CALMEST),
        Some(Steady::Calm(share)) => (false, 0.08 + (CALMEST - 0.08) * share * share),
        None if seconds > 0.0 => (false, 0.0),
        None => return windows,
    };
    let mut all = Vec::with_capacity(windows.len());
    for ends in cuts(seen).windows(2) {
        let (first, end) = (ends[0], ends[1]);
        if first == end {
            continue;
        }
        // From every frame to the first one of its shot.
        let mut home = vec![Move::NONE];
        for n in first + 1..end {
            let step = seen.camera[n].filter(|_| steady.is_some()).unwrap_or(Move::NONE);
            home.push(step.back().then(*home.last().expect("it has one")));
        }
        let there: Vec<Window> = home.iter().zip(&windows[first..end]).map(|(home, window)| home.window(*window)).collect();
        let sigma = calm.hypot(seconds) * frame.fps;
        let parts: Vec<Vec<f64>> = [|w: &Window| w.x, |w: &Window| w.y, |w: &Window| w.size, |w: &Window| w.turn]
            .iter()
            .map(|part| {
                let values: Vec<f64> = there.iter().map(part).collect();
                if is_still && seconds == 0.0 {
                    let mut sorted = values.clone();
                    sorted.sort_by(f64::total_cmp);
                    return vec![sorted[sorted.len() / 2]; values.len()];
                }
                calmed(&values, sigma, &[0, values.len()])
            })
            .collect();
        let calm = (0..end - first).map(|n| {
            let window = Window { x: parts[0][n], y: parts[1][n], size: parts[2][n], turn: parts[3][n] };
            home[n].back().window(window)
        });
        all.extend(if steady.is_some() { closer(frame, calm.collect()) } else { calm.collect() });
    }
    all
}

/// Goes so much closer that shaking windows stay inside of the picture, and brings back what still reaches out without a jerk.
fn closer(frame: &Frame, mut windows: Vec<Window>) -> Vec<Window> {
    let mut rooms: Vec<f64> = windows.iter().map(|window| frame.room(*window, (window.x, window.y)).min(1.0)).collect();
    let least = rooms.iter().copied().fold(1.0, f64::min);
    rooms.sort_by(f64::total_cmp);
    let share = least.max(1.0 / CLOSEST).min(rooms[rooms.len() / 2].max(1.0 / CLOSEST));
    windows.iter_mut().for_each(|window| window.size += share.ln());
    let ends = [0, windows.len()];
    for _ in 0..4 {
        let off: Vec<Window> = windows.iter().map(|window| frame.inside(*window)).collect();
        if windows.iter().zip(&off).all(|(a, b)| (a.x - b.x).abs() < 0.01 && (a.y - b.y).abs() < 0.01) {
            break;
        }
        let [x, y] = [|w: &Window| w.x, |w: &Window| w.y].map(|part| {
            let back: Vec<f64> = windows.iter().zip(&off).map(|(window, inside)| part(inside) - part(window)).collect();
            calmed(&back, 0.2 * frame.fps, &ends)
        });
        windows.iter_mut().enumerate().for_each(|(n, window)| (window.x, window.y) = (window.x + x[n], window.y + y[n]));
    }
    windows
}

/// The thing in one place, in one size and upright.
fn locked(frame: &Frame, shot: &Shot, seen: &Seen, poses: &[Pose]) -> Vec<Window> {
    let cuts = cuts(seen);
    let calm = |part: fn(&Pose) -> f64, seconds: f64| calmed(&poses.iter().map(part).collect::<Vec<_>>(), seconds * frame.fps, &cuts);
    let (xs, ys) = (calm(|pose| pose.x, NOISE.0), calm(|pose| pose.y, NOISE.0));
    let (highs, turns) = (calm(|pose| pose.h.max(1.0).ln(), NOISE.1), calm(|pose| pose.turn, NOISE.1));
    // A window as high as the thing. Larger ones keep the thing at its place in them.
    let window = |n: usize, times: f64| {
        let (high, turn) = (highs[n].exp() * times, if shot.level { turns[n] } else { 0.0 });
        let wide = high * frame.aspect;
        let (dx, dy) = ((0.5 - shot.place.0) * wide, (0.5 - shot.place.1) * high);
        let (sin, cos) = turn.sin_cos();
        Window { x: xs[n] + dx * cos - dy * sin, y: ys[n] + dx * sin + dy * cos, size: wide.max(1e-6).ln(), turn }
    };
    let rooms: Vec<f64> = (0..poses.len()).map(|n| frame.room(window(n, 1.0), (xs[n], ys[n]))).collect();
    let mut own: Vec<f64> = rooms.iter().zip(poses).filter(|(_, pose)| pose.is_seen).map(|(room, _)| *room).collect();
    own.sort_by(f64::total_cmp);
    let wanted = shot.size.map(|size| 1.0 / size).unwrap_or_else(|| {
        // As much as every frame has, unless one of them has next to nothing.
        let at = if shot.edges == Edges::Mirror { own.len() / 10 } else { 0 };
        own[at].max(1.0 / FILLED)
    });
    if shot.edges == Edges::Mirror {
        return (0..poses.len()).map(|n| window(n, wanted)).collect();
    }
    // Where there is less room it goes closer in time, and never too late: the mean of the least values around a frame is no more
    // than its own.
    let far = (AHEAD * frame.fps).round() as usize;
    let mut times = vec![0.0; poses.len()];
    for ends in cuts.windows(2) {
        let (first, end) = (ends[0], ends[1]);
        let near = |n: usize| (n.saturating_sub(far).max(first), (n + far + 1).min(end));
        let least: Vec<f64> = (first..end)
            .map(|n| {
                let (a, b) = near(n);
                rooms[a..b].iter().copied().fold(wanted, f64::min).max(1e-3).ln()
            })
            .collect();
        for n in first..end {
            let (a, b) = near(n);
            let bell = |m: usize| 1.0 + (std::f64::consts::PI * (m as f64 - n as f64) / (far + 1) as f64).cos();
            let sum: f64 = (a..b).map(bell).sum();
            times[n] = ((a..b).map(|m| least[m - first] * bell(m)).sum::<f64>() / sum).exp();
        }
    }
    (0..poses.len()).map(|n| window(n, times[n].min(wanted))).collect()
}

/// A mean over about `sigma` values to both sides, never over a cut. At the ends it goes on as the values do there, so a steady move
/// stays one.
fn calmed(values: &[f64], sigma: f64, cuts: &[usize]) -> Vec<f64> {
    if sigma < 0.05 {
        return values.to_vec();
    }
    let far = (sigma * 3.0).ceil() as usize;
    let bell: Vec<f64> = (0..=far).map(|d| (-0.5 * (d as f64 / sigma).powi(2)).exp()).collect();
    let mut calm = Vec::with_capacity(values.len());
    for ends in cuts.windows(2) {
        let own = &values[ends[0]..ends[1]];
        for n in 0..own.len() {
            // A straight line through the values around it, weighted by how near they are.
            let (mut w, mut wx, mut wxx, mut wy, mut wxy) = (0.0, 0.0, 0.0, 0.0, 0.0);
            for m in n.saturating_sub(far)..(n + far + 1).min(own.len()) {
                let (d, k) = (m as f64 - n as f64, bell[m.abs_diff(n)]);
                (w, wx, wxx) = (w + k, wx + k * d, wxx + k * d * d);
                (wy, wxy) = (wy + k * own[m], wxy + k * d * own[m]);
            }
            let det = w * wxx - wx * wx;
            calm.push(if det > 1e-9 * w * w { (wxx * wy - wx * wxy) / det } else { wy / w });
        }
    }
    calm
}

#[cfg(test)]
mod tests {
    use super::super::focus::Focus;
    use super::*;
    use serde_json::{json, Value};

    const FPS: f64 = 30.0;
    const SIZE: (usize, usize) = (1920, 1080);

    fn steer(focus: Value, steady: Value) -> Steer {
        let steady = (!steady.is_null()).then(|| serde_json::from_value(steady).unwrap());
        Steer::of(&serde_json::from_value::<Focus>(focus).unwrap(), steady, (0.0, 10.0)).unwrap()
    }

    /// A shaking camera: where the frame before lies in each frame.
    fn shaking(count: usize) -> (Vec<Option<Move>>, Vec<(f64, f64)>) {
        let at = |n: usize| {
            let t = n as f64 / FPS;
            (18.0 * (t * 9.0).sin() + 7.0 * (t * 31.0).sin(), 12.0 * (t * 11.0).cos() + 6.0 * (t * 27.0).sin())
        };
        let ways: Vec<(f64, f64)> = (0..count).map(at).collect();
        let step = |n: usize| (n > 0).then(|| Move { x: ways[n].0 - ways[n - 1].0, y: ways[n].1 - ways[n - 1].1, ..Move::NONE });
        ((0..count).map(step).collect(), ways)
    }

    fn still(count: usize) -> Vec<Option<Move>> {
        (0..count).map(|n| (n > 0).then_some(Move::NONE)).collect()
    }

    fn is_inside(view: &View) -> bool {
        let (sin, cos) = f64::from(view.turn).to_radians().sin_cos();
        let (w, h) = (f64::from(view.w) / 2.0, f64::from(view.h) / 2.0);
        let (x, y) = (w * cos.abs() + h * sin.abs(), w * sin.abs() + h * cos.abs());
        let (cx, cy) = (f64::from(view.x), f64::from(view.y));
        cx - x > -0.1 && cy - y > -0.1 && cx + x < SIZE.0 as f64 + 0.1 && cy + y < SIZE.1 as f64 + 0.1
    }

    /// Where a point of the picture lies in the box, as shares of it.
    fn in_box(view: &View, (x, y): (f64, f64)) -> (f64, f64) {
        let (sin, cos) = f64::from(-view.turn).to_radians().sin_cos();
        let (dx, dy) = (x - f64::from(view.x), y - f64::from(view.y));
        ((dx * cos - dy * sin) / f64::from(view.w) + 0.5, (dx * sin + dy * cos) / f64::from(view.h) + 0.5)
    }

    fn spread(values: impl Iterator<Item = f64>) -> f64 {
        let (least, most) = values.fold((f64::MAX, f64::MIN), |(a, b), n| (a.min(n), b.max(n)));
        most - least
    }

    #[test]
    fn a_move_and_its_way_back() {
        let one = Move { a: 1.1, b: 0.2, x: 5.0, y: -3.0 };
        let both = one.then(one.back());
        assert!((both.a - 1.0).abs() < 1e-9 && both.b.abs() < 1e-9 && both.x.abs() < 1e-9 && both.y.abs() < 1e-9, "{both:?}");
    }

    #[test]
    fn a_shaking_camera_is_held_still() {
        let (camera, ways) = shaking(300);
        for (steady, most) in [(json!("lock"), 0.001), (json!(1), 0.004), (json!(true), 0.012)] {
            let seen = Seen { camera: camera.clone(), things: vec![] };
            let views = views(&steer(json!([0.5, 0.5]), steady.clone()), &seen, SIZE, 16.0 / 9.0, FPS);
            assert!(views.len() == 300 && views.iter().all(is_inside), "{steady}");
            // A point of the world stays where it is in the box.
            let seen = |axis: fn((f64, f64)) -> f64| {
                spread(views.iter().zip(&ways).map(|(view, way)| axis(in_box(view, (900.0 + way.0, 500.0 + way.1)))))
            };
            assert!(seen(|p| p.0) < most && seen(|p| p.1) < most * 1.5, "{steady}: {} {}", seen(|p| p.0), seen(|p| p.1));
            assert!(views[0].w > 1700.0, "{steady}: not closer than needed, {}", views[0].w);
        }
    }

    #[test]
    fn a_pan_stays_a_pan() {
        let camera = (0..200).map(|n| (n > 0).then_some(Move { x: -4.0, ..Move::NONE })).collect();
        let views = views(&steer(json!([0.5, 0.5]), json!(true)), &Seen { camera, things: vec![] }, SIZE, 16.0 / 9.0, FPS);
        assert!(views.iter().all(|view| (view.x - 960.0).abs() < 1.0 && view.w > 1900.0), "{:?}", views[0]);
    }

    fn walking(count: usize) -> Vec<Pose> {
        let pose = |n: usize| {
            let t = n as f64 / FPS;
            Pose {
                x: 700.0 + 260.0 * (t * 0.9).sin() + 9.0 * (t * 17.0).sin(),
                y: 480.0 + 60.0 * (t * 1.7).sin(),
                h: 220.0 * (1.0 + 0.25 * (t * 0.7).sin()),
                turn: 0.12 * (t * 1.3).sin(),
                is_seen: true,
            }
        };
        (0..count).map(pose).collect()
    }

    #[test]
    fn a_face_is_locked_into_its_place() {
        for (focus, size) in [
            (json!({ "on": "face", "hold": "lock" }), None),
            (json!({ "on": "face", "hold": "lock", "size": 0.5, "place": [0.5, 0.4] }), Some(0.5)),
        ] {
            let poses = walking(300);
            let seen = Seen { camera: still(300), things: vec![poses.clone()] };
            for aspect in [16.0 / 9.0, 9.0 / 16.0] {
                let views = views(&steer(focus.clone(), Value::Null), &seen, SIZE, aspect, FPS);
                assert!(views.iter().all(is_inside));
                let places: Vec<(f64, f64)> = views.iter().zip(&poses).map(|(view, pose)| in_box(view, (pose.x, pose.y))).collect();
                assert!(spread(places.iter().map(|p| p.0)) < 0.003 && spread(places.iter().map(|p| p.1)) < 0.003, "{focus} {aspect}");
                assert!((places[9].1 - if size.is_some() { 0.4 } else { 0.5 }).abs() < 0.002);
                let sizes = views.iter().zip(&poses).map(|(view, pose)| pose.h / f64::from(view.h));
                assert!(spread(sizes.clone()) < 0.02, "one size: {}", spread(sizes));
                assert!(views.iter().zip(&poses).all(|(view, pose)| (f64::from(view.turn).to_radians() - pose.turn).abs() < 0.01));
                assert!(size.is_none_or(|size| (sizes.clone().next().unwrap() - size).abs() < 0.01));
            }
        }
    }

    #[test]
    fn a_lock_goes_closer_at_the_edge_and_a_mirror_does_not() {
        let mut poses = walking(300);
        poses.iter_mut().enumerate().for_each(|(n, pose)| (pose.x, pose.turn) = (900.0 - 800.0 * (n as f64 / 299.0), 0.0));
        let seen = Seen { camera: still(300), things: vec![poses.clone()] };
        let of = |edges: &str| {
            views(&steer(json!({ "on": "face", "hold": "lock", "size": 0.3, "edges": edges }), Value::Null), &seen, SIZE, 1.0, FPS)
        };
        let (zoom, mirror) = (of("zoom"), of("mirror"));
        assert!(zoom.iter().all(is_inside) && !mirror.iter().all(is_inside));
        assert!(zoom.iter().zip(&poses).all(|(view, pose)| (in_box(view, (pose.x, pose.y)).0 - 0.5).abs() < 0.01));
        let share = |views: &[View], n: usize| poses[n].h / f64::from(views[n].h);
        assert!((share(&mirror, 299) - 0.3).abs() < 0.01 && share(&zoom, 299) > 0.6 && (share(&zoom, 20) - 0.3).abs() < 0.01);
        let jumps = zoom.windows(2).map(|two| (two[1].w / two[0].w - 1.0).abs()).fold(0.0, f32::max);
        assert!(jumps < 0.04, "it goes closer without a jump: {jumps}");
    }

    #[test]
    fn a_camera_goes_along_calmly() {
        let poses = walking(300);
        let seen = Seen { camera: still(300), things: vec![poses.clone()] };
        let views = views(&steer(json!("face"), Value::Null), &seen, SIZE, 9.0 / 16.0, FPS);
        assert!(views.iter().all(is_inside) && views.iter().all(|view| (view.h - 1080.0).abs() < 0.1 && view.turn == 0.0));
        assert!(
            views.iter().zip(&poses).all(|(view, pose)| (in_box(view, (pose.x, pose.y)).0 - 0.5).abs() < 0.2),
            "it stays in the picture"
        );
        let bends = views.windows(3).map(|v| (v[2].x - 2.0 * v[1].x + v[0].x).abs()).fold(0.0, f32::max);
        assert!(bends < 0.7, "{bends}");
    }

    #[test]
    fn shots_follow_each_other() {
        let list = json!([
            { "on": { "box": [0.1, 0.1, 0.2, 0.2] }, "from": 1, "to": 3, "size": 0.5 },
            { "on": { "box": [0.7, 0.6, 0.2, 0.2] }, "from": 3, "to": 5, "size": 0.5 }
        ]);
        let seen = Seen { camera: still(300), things: vec![vec![], vec![]] };
        let views = views(&steer(list, Value::Null), &seen, SIZE, 16.0 / 9.0, FPS);
        let at = |seconds: f64| views[(seconds * FPS) as usize];
        assert_eq!((at(0.5).w, at(0.5).x, at(9.0).w), (1920.0, 960.0, 1920.0));
        assert!((at(2.5).w - 768.0).abs() < 1.0 && (at(2.5).x - 384.0).abs() < 1.0, "{:?}", at(2.5));
        assert!((at(4.5).x - 1536.0).abs() < 1.0 && (at(3.4).w - 768.0).abs() < 1.0, "it goes over without going back: {:?}", at(3.4));
        assert!(views.iter().all(is_inside));
    }

    #[test]
    fn a_cut_in_the_recording_is_no_move() {
        let mut camera = still(120);
        camera[60] = None;
        let mut poses = walking(120);
        poses[60..].iter_mut().for_each(|pose| pose.x += 700.0);
        let seen = Seen { camera, things: vec![poses.clone()] };
        let views = views(&steer(json!("face"), Value::Null), &seen, SIZE, 9.0 / 16.0, FPS);
        assert!(views[60].x - views[59].x > 400.0, "{} {}", views[59].x, views[60].x);
    }

    #[test]
    fn nothing_found_and_nonsense_give_a_plain_picture() {
        let nowhere = Pose { x: f64::NAN, y: 0.0, h: 0.0, turn: 0.0, is_seen: false };
        for things in [vec![], vec![nowhere; 5]] {
            let seen = Seen { camera: still(5), things: vec![things] };
            let views = views(&steer(json!({ "on": "face", "hold": "lock" }), json!(true)), &seen, SIZE, 1.0, FPS);
            assert!(views.len() == 5 && views.iter().all(|view| view.w == 1080.0 && view.x == 960.0));
        }
        let empty = Seen { camera: vec![], things: vec![vec![]] };
        assert!(views(&steer(json!("face"), Value::Null), &empty, SIZE, 1.0, FPS).is_empty());
    }
}
