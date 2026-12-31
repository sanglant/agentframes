//! A camera over a scene: it goes to an element or a place, stays there, and goes back. What it does is one move of everything in the
//! scene; captions and the film's own elements stay where they are.

use serde::Deserialize;

use super::format::{Transition, TransitionKind};
use super::layout::{Placed, Rect};
use crate::model::{Amount, Ease, Node, Prop, Shape, State, Tween};

/// Where the camera goes at a second of the scene. Without `look_at` and `box` that is the whole picture.
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct View {
    pub at: f64,
    /// Id of an element.
    #[serde(default)]
    pub look_at: Option<String>,
    /// x, y, width and height in pixels of the film.
    #[serde(default)]
    pub r#box: Option<[f32; 4]>,
    /// How much of the picture's height or width it fills at the end, whichever comes first.
    #[serde(default = "size")]
    pub size: f32,
    /// Seconds that the camera takes to get there.
    #[serde(default = "length")]
    pub length: f64,
    #[serde(default = "ease")]
    pub ease: Ease,
}

fn size() -> f32 {
    0.7
}

fn length() -> f64 {
    0.8
}

fn ease() -> Ease {
    Ease::Power2InOut
}

/// Closer than this a film is only pixels.
const CLOSEST: f32 = 12.0;

/// One move of everything: from the picture around its middle.
#[derive(Clone, Debug)]
pub struct Move {
    pub base: State,
    pub tweens: Vec<Tween>,
}

impl View {
    pub fn faults(&self) -> Vec<(String, &'static str)> {
        let mut faults = Vec::new();
        if !(self.at.is_finite() && self.at >= 0.0) {
            faults.push(("`at` is before the start of the scene".into(), "use seconds of the scene, 0 or later"));
        }
        if !(self.size > 0.0 && self.size <= 1.0) {
            faults.push(("`size` must be above 0 and at most 1".into(), "write how much of the picture the element fills"));
        }
        if !(0.0..=600.0).contains(&self.length) {
            faults.push(("`length` must be from 0 to 600 seconds".into(), "use a number such as 0.8"));
        }
        if self.look_at.is_some() && self.r#box.is_some() {
            faults.push(("the camera can look at an element or a `box`, not both".into(), "remove one of them"));
        }
        if self.r#box.is_some_and(|[_, _, w, h]| !(w > 0.0 && h > 0.0)) {
            faults.push(("the `box` for the camera is empty".into(), "write it as [x, y, w, h] in pixels of the film"));
        }
        faults
    }
}

/// The element of this id at any depth, where it lies at rest.
fn find<'a>(placed: &'a [Placed], id: &str) -> Option<&'a Placed> {
    placed.iter().find_map(|element| if element.id == id { Some(element) } else { find(&element.children, id) })
}

/// The moves of a scene's camera, outermost first, and the names of elements that it does not have.
pub fn moves(views: &[View], punch: Option<Punch>, placed: &[Placed], (w, h): (usize, usize)) -> (Vec<Move>, Vec<String>) {
    let (w, h) = (w as f32, h as f32);
    let mut moves = Vec::new();
    if let Some(punch) = punch {
        let (from, to) = (punch.from, punch.end());
        let tween = |prop, from, to| tween(prop, from, to, 0.0, punch.length, punch.ease);
        moves.push(Move {
            base: State::default(),
            tweens: vec![
                tween(Prop::Scale, from[0], to[0]),
                tween(Prop::X, from[1] * w, to[1] * w),
                tween(Prop::Y, from[2] * h, to[2] * h),
            ],
        });
    }
    let mut unknown = Vec::new();
    let mut tweens = Vec::new();
    let mut last = [1.0, 0.0, 0.0];
    for (i, view) in views.iter().enumerate().filter(|(_, view)| view.faults().is_empty()) {
        let area = match (&view.look_at, view.r#box) {
            (Some(id), _) => match find(placed, id) {
                Some(element) => Some(element.rect),
                None => {
                    unknown.push(id.clone());
                    continue;
                }
            },
            (None, Some([x, y, w, h])) => Some(Rect { x, y, w, h }),
            (None, None) => None,
        };
        let next = area.filter(|area| area.w > 0.0 && area.h > 0.0).map_or([1.0, 0.0, 0.0], |area| {
            let scale = (view.size * w / area.w).min(view.size * h / area.h).clamp(1.0, CLOSEST);
            // As far as the picture goes, so that nothing beside it shows.
            let to =
                |middle: f32, side: f32| ((side / 2.0 - middle) * scale).clamp(-(scale - 1.0) * side / 2.0, (scale - 1.0) * side / 2.0);
            [scale, to(area.x + area.w / 2.0, w), to(area.y + area.h / 2.0, h)]
        });
        // It has to be there when the camera leaves again.
        let room = views.get(i + 1).map_or(f64::INFINITY, |later| (later.at - view.at).max(0.0));
        for (n, prop) in [Prop::Scale, Prop::X, Prop::Y].into_iter().enumerate() {
            tweens.push(tween(prop, last[n], next[n], view.at, view.length.min(room), view.ease));
        }
        last = next;
    }
    if !tweens.is_empty() {
        moves.push(Move { base: State::default(), tweens });
    }
    (moves, unknown)
}

fn tween(prop: Prop, from: f32, to: f32, at: f64, dur: f64, ease: Ease) -> Tween {
    // A little early, because the first frame and this time may differ by a rounding error.
    Tween { prop, from, to, at: at - 1e-9, dur, ease, through: Vec::new(), again: None }
}

/// Everything in these nodes under the camera, whose shutter is open for so many seconds.
pub fn under(moves: &[Move], nodes: Vec<Node>, (w, h): (usize, usize), shutter: Option<f64>) -> Vec<Node> {
    if nodes.is_empty() {
        return nodes;
    }
    moves.iter().rev().fold(nodes, |nodes, own| {
        let group = Node::new(Shape::Group { children: nodes }, [0.0, 0.0, w as f32, h as f32]);
        let shutter = shutter.filter(|seconds| *seconds > 0.0);
        vec![Node { origin: (w as f32 / 2.0, h as f32 / 2.0), base: own.base, tweens: own.tweens.clone(), shutter, ..group }]
    })
}

/// Where a box of the scene is in the picture at a second of the scene.
pub fn seen(moves: &[Move], rect: Rect, t: f64, (w, h): (usize, usize)) -> Rect {
    let (w, h) = (w as f32, h as f32);
    moves.iter().rev().fold(rect, |rect, own| {
        let bare = Node::new(Shape::Group { children: Vec::new() }, [0.0; 4]);
        let State { scale, x, y, .. } = Node { base: own.base, tweens: own.tweens.clone(), ..bare }.at(t);
        let to = |place: f32, side: f32, moved: f32| (place - side / 2.0) * scale + side / 2.0 + moved;
        Rect { x: to(rect.x, w, x), y: to(rect.y, h, y), w: rect.w * scale, h: rect.h * scale }
    })
}

/// A cut that comes with a jump closer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Punch {
    pub scale: f32,
    pub x: f32,
    pub y: f32,
    pub length: f64,
    pub ease: Ease,
    /// The view that it begins with, as `end` tells one.
    from: [f32; 3],
}

impl Punch {
    pub fn of(transition: &Transition) -> Option<Punch> {
        let number = |name: &str, usual: f32| match transition.values.get(name) {
            Some(Amount::Number(n)) => *n,
            _ => usual,
        };
        (transition.kind == TransitionKind::PunchIn).then(|| Punch {
            scale: number("scale", 1.3).clamp(1.0, CLOSEST),
            x: number("x", 0.5).clamp(0.0, 1.0),
            y: number("y", 0.5).clamp(0.0, 1.0),
            length: transition.length.unwrap_or(0.12).max(0.0),
            ease: transition.ease.unwrap_or(Ease::Power3Out),
            from: [1.0, 0.0, 0.0],
        })
    }

    /// The same after another one. It begins with the view that is there, or the picture would jump back for a moment.
    pub fn after(self, before: Option<Punch>) -> Punch {
        Punch { from: before.map_or(self.from, |before| before.end()), ..self }
    }

    /// How large everything is, and how far it has moved, in shares of the picture.
    fn end(&self) -> [f32; 3] {
        let away = |share: f32| (0.5 - share) * (self.scale - 1.0);
        [self.scale, away(self.x), away(self.y)]
    }

    /// The same as `end`, so many seconds after the cut.
    pub fn at(&self, seconds: f64) -> [f32; 3] {
        let share = if self.length > 0.0 { (seconds / self.length).clamp(0.0, 1.0) } else { 1.0 };
        let (share, end) = (self.ease.apply(share as f32), self.end());
        [0, 1, 2].map(|i| self.from[i] + (end[i] - self.from[i]) * share)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILM: (usize, usize) = (1000, 500);

    fn at(moves: &[Move], t: f64, x: f32, y: f32) -> (f32, f32) {
        let nodes = under(moves, vec![Node::new(Shape::Group { children: vec![] }, [0.0; 4])], FILM, None);
        let state = nodes[0].at(t);
        ((x - 500.0) * state.scale + 500.0 + state.x, (y - 250.0) * state.scale + 250.0 + state.y)
    }

    #[test]
    fn it_goes_to_a_place_and_back_without_leaving_the_picture() {
        let view = |at, r#box| View { at, look_at: None, r#box, size: 0.5, length: 1.0, ease: Ease::None };
        let views = [view(1.0, Some([600.0, 100.0, 100.0, 100.0])), view(3.0, Some([0.0, 0.0, 100.0, 50.0])), view(5.0, None)];
        let (moves, unknown) = moves(&views, None, &[], FILM);
        assert!(unknown.is_empty() && moves.len() == 1);
        assert_eq!((at(&moves, 0.5, 40.0, 60.0), at(&moves, 6.5, 40.0, 60.0)), ((40.0, 60.0), (40.0, 60.0)));
        // 100 of 500 pixels become half of the height, and its middle that of the picture.
        let ((a, _), (b, y)) = (at(&moves, 2.5, 600.0, 100.0), at(&moves, 2.5, 700.0, 150.0));
        assert!((b - a - 250.0).abs() < 0.01 && ((a + b) / 2.0 - 500.0).abs() < 0.01 && (y - 250.0).abs() < 0.01);
        // In the corner it stops at the edge.
        let (x, y) = at(&moves, 4.5, 0.0, 0.0);
        assert!(x.abs() < 0.01 && y.abs() < 0.01);
        for n in 0..70 {
            let t = f64::from(n) * 0.1;
            let ((x, y), (right, low)) = (at(&moves, t, 0.0, 0.0), at(&moves, t, 1000.0, 500.0));
            assert!(x < 0.01 && y < 0.01 && right > 999.99 && low > 499.99, "{t}");
        }
    }

    #[test]
    fn a_name_that_is_not_there_is_told() {
        let view = View { at: 0.0, look_at: Some("cat".into()), r#box: None, size: 0.5, length: 1.0, ease: Ease::None };
        let (moves, unknown) = moves(&[view], None, &[], FILM);
        assert!(moves.is_empty() && unknown == ["cat"]);
    }
}
