//! Where elements stand in the picture at a moment, with all groups around them, their motion and the camera, and what the apps of
//! platforms would lay over them there.

use std::collections::{BTreeMap, BTreeSet};

use skia_safe::{Matrix, Rect};

use super::camera::Move;
use super::check::{rounded, Finding};
use super::compile::{Compiled, Moves};
use super::format::{Format, Kind};
use super::layout::Placed;
use super::review::{shows_captions, warning};
use crate::draw::turned;
use crate::model::{Node, Shape};
use crate::platform::{self, Platform};

/// An element of a scene or of the film, with its place among the others and its moves.
pub struct Laid<'a> {
    pub placed: &'a Placed,
    pub moves: &'a Moves,
    /// Position of the element around it in the same list.
    pub parent: Option<usize>,
}

/// The elements in the order in which the painter met them: each before those inside it.
pub fn laid<'a>(placed: &'a [Placed], moves: &'a [Moves]) -> Vec<Laid<'a>> {
    fn add<'a>(placed: &'a [Placed], moves: &'a [Moves], parent: Option<usize>, all: &mut Vec<Laid<'a>>) {
        for element in placed {
            let i = all.len();
            // One that shows nothing has no moves of its own, and nothing inside.
            let Some(own) = moves.get(i) else { return };
            all.push(Laid { placed: element, moves: own, parent });
            add(&element.children, moves, Some(i), all);
        }
    }
    let mut all = Vec::new();
    add(placed, moves, None, &mut all);
    all
}

pub fn bare() -> Node {
    Node::new(Shape::Group { children: Vec::new() }, [0.0; 4])
}

/// What the camera of a scene does to the picture at a second of the scene.
pub fn camera_at(moves: &[Move], (w, h): (usize, usize), t: f64) -> Matrix {
    let middle = (w as f32 / 2.0, h as f32 / 2.0);
    moves.iter().fold(Matrix::default(), |outer, own| {
        let node = Node { base: own.base, tweens: own.tweens.clone(), ..bare() };
        Matrix::concat(&outer, &turned(middle, &node.at(t)))
    })
}

impl Laid<'_> {
    /// From when to when it can be seen itself, whatever is around it.
    fn window(&self) -> (f64, f64) {
        let (from, to) = self.moves.window;
        self.placed.item.map_or((from, to), |(first, last)| (from.max(first), to.min(last)))
    }

    /// What its own state at a second adds to what is around it.
    pub fn turned(&self, state: &crate::model::State) -> Matrix {
        let r = self.placed.rect;
        let origin = self.placed.element.origin.unwrap_or((r.w / 2.0, r.h / 2.0));
        turned((r.x + origin.0, r.y + origin.1), state)
    }

    pub fn state(&self, t: f64) -> crate::model::State {
        Node { base: self.moves.state, tweens: self.moves.tweens.clone(), ..bare() }.at(t)
    }
}

/// The second in the middle of the time in which an element shows, the way from its own box to the picture then, and how much of it
/// can be seen. What goes on over several scenes is looked at only in the one that has its middle. The time it can have goes from
/// `begin` to `end`, in seconds of a scene that is `seconds` long.
fn halfway(
    all: &[Laid],
    i: usize,
    (begin, end, seconds): (f64, f64, f64),
    outer: &dyn Fn(&Placed, f64) -> Matrix,
) -> Option<(f64, Matrix)> {
    let mut line = vec![i];
    while let Some(parent) = all[*line.last()?].parent {
        line.push(parent);
    }
    let (from, to) = line.iter().fold((begin, end), |(from, to), i| {
        let own = all[*i].window();
        (from.max(own.0), to.min(own.1))
    });
    // What lies on a surface is not where it stands itself.
    let is_pinned = line.iter().any(|i| all[*i].placed.element.pin.is_some());
    if to <= from || is_pinned {
        return None;
    }
    let t = (from + to) / 2.0;
    if !(0.0..=seconds).contains(&t) {
        return None;
    }
    let mut matrix = outer(all[*line.last()?].placed, t);
    for i in line.iter().rev() {
        let state = all[*i].state(t);
        if state.opacity <= 0.0 {
            return None;
        }
        matrix = Matrix::concat(&matrix, &all[*i].turned(&state));
    }
    Some((t, matrix))
}

/// What of an element somebody has to see whole: its lines, or a picture that is no background.
fn matters(placed: &Placed, film: f32) -> Vec<Rect> {
    let r = placed.rect;
    match placed.element.kind {
        Kind::Text => placed.lines.iter().map(|line| Rect::from_xywh(line.x, line.y, line.w, line.h)).collect(),
        Kind::Image | Kind::Svg | Kind::Video if r.w * r.h < film / 2.0 => vec![Rect::from_xywh(r.x, r.y, r.w, r.h)],
        _ => Vec::new(),
    }
}

/// Pixels of a picture of 1080 by 1920 that may be covered, before it counts.
const SPARE: f32 = 6.0;

/// One finding for each element that lies under what an app shows, however many of its lines or captions do.
pub(super) fn covered(compiled: &Compiled, format: &Format, scenes: &[super::format::Scene], output: &str) -> Vec<Finding> {
    let size = (compiled.film.width, compiled.film.height);
    if format.platforms.is_empty() {
        return Vec::new();
    }
    let path = format!("script/formats/{}", format.name);
    if !platform::fits(size) {
        let message = format!("{path}: {}x{} is not upright 9:16, so the apps show the film smaller or cut it", size.0, size.1);
        let fix = "use 1080x1920 for these platforms, or take `platforms` away";
        return vec![warning(Finding::error("platform-shape", &path, message, Some(fix.into())))];
    }
    struct Hit {
        scene: Option<String>,
        element: String,
        time: f64,
        apps: BTreeSet<Platform>,
        what: BTreeSet<&'static str>,
    }
    let (w, h) = (size.0 as f32, size.1 as f32);
    let spare = SPARE * w / platform::SIZE.0 as f32;
    let zones: Vec<(Platform, &str, Rect)> = format
        .platforms
        .iter()
        .flat_map(|own| {
            let place = |[x, y, wide, high]: [f64; 4]| Rect::from_xywh(x as f32 * w, y as f32 * h, wide as f32 * w, high as f32 * h);
            own.about().zones().into_iter().map(move |zone| (*own, zone.what, place(zone.area)))
        })
        .collect();
    let mut hits: BTreeMap<String, Hit> = BTreeMap::new();
    let length = compiled.scenes.last().map_or(0, |last| last.first + last.frames) as f64 / compiled.film.fps;
    for (i, (time, scene)) in compiled.scenes.iter().zip(scenes).enumerate() {
        let seconds = time.frames as f64 / compiled.film.fps;
        let camera = compiled.cameras.get(i).map_or(&[][..], Vec::as_slice);
        for (placed, moves, is_film) in
            [(&compiled.placed[i], &compiled.moves[i][0], false), (&compiled.over[i], &compiled.moves[i][1], true)]
        {
            let all = laid(placed, moves);
            let outer =
                |placed: &Placed, t: f64| if is_film || shows_captions(placed) { Matrix::default() } else { camera_at(camera, size, t) };
            let start = time.first as f64 / compiled.film.fps;
            let span = |mut i: usize| {
                while let Some(parent) = all[i].parent {
                    i = parent;
                }
                // Captions are others in every scene.
                let is_long = is_film && !shows_captions(all[i].placed);
                if is_long {
                    (-start, length - start, seconds)
                } else {
                    (0.0, seconds, seconds)
                }
            };
            for (n, own) in all.iter().enumerate() {
                let parts = matters(own.placed, w * h);
                let Some((t, matrix)) = (!parts.is_empty()).then(|| halfway(&all, n, span(n), &outer)).flatten() else { continue };
                for part in parts {
                    let seen = matrix.map_rect(part).0;
                    for (app, what, zone) in &zones {
                        let both = Rect::intersects2(seen, *zone).then(|| {
                            Rect::from_ltrb(
                                seen.left.max(zone.left),
                                seen.top.max(zone.top),
                                seen.right.min(zone.right),
                                seen.bottom.min(zone.bottom),
                            )
                        });
                        if both.is_none_or(|both| both.width() <= spare || both.height() <= spare) {
                            continue;
                        }
                        let id = &own.placed.element.id;
                        let path =
                            if is_film { format!("script/elements/{id}") } else { format!("script/scenes/{}/elements/{id}", scene.id) };
                        let new = || Hit {
                            scene: (!is_film).then(|| scene.id.clone()),
                            element: id.clone(),
                            time: t,
                            apps: BTreeSet::new(),
                            what: BTreeSet::new(),
                        };
                        let hit = hits.entry(path).or_insert_with(new);
                        hit.apps.insert(*app);
                        hit.what.insert(*what);
                    }
                }
            }
        }
    }
    let [x, y, wide, high] = platform::free(&format.platforms);
    let side = |from: f64, long: f64, of: f32| format!("{:.0} to {:.0}", from * f64::from(of), (from + long) * f64::from(of));
    let fix = format!("keep it inside x {} and y {}", side(x, wide, w), side(y, high, h));
    let tell = |(path, hit): (String, Hit)| {
        let apps: Vec<&str> = hit.apps.iter().map(|app| app.about().name).collect();
        let what: Vec<&str> = hit.what.iter().map(|what| if *what == "edge" { "the edge that phones cut off" } else { what }).collect();
        let message = format!("{path}: {} would cover it ({})", joined(&apps), what.join(", "));
        let finding = Finding::error("under-interface", &path, message, Some(fix.clone()));
        let time = hit.scene.is_some().then(|| rounded(hit.time));
        warning(Finding { outputs: vec![output.into()], scene: hit.scene, element: Some(hit.element), time, ..finding })
    };
    hits.into_iter().map(tell).collect()
}

fn joined(words: &[&str]) -> String {
    match words {
        [first @ .., last] if !first.is_empty() => format!("{} and {last}", first.join(", ")),
        words => words.concat(),
    }
}
