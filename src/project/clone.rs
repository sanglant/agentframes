//! The same person twice: a second take from the same tripod is laid over the first one so that nobody sees where they meet. What is
//! measured in both recordings (`vision::takes`) becomes the place, the mask and the colours of one more video element.

use std::collections::BTreeMap;

use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Map, Value};
use skia_safe::{Path as Outline, Point, Rect as Box4};

use super::check::Finding;
use super::compile::Compiled;
use super::film;
use super::focus::Focus;
use super::format::{Clip, Element, Kind, Look, Mask, Script, TransitionKind};
use super::layout::{Placed, Rect};
use super::media::{end_of, window};
use super::nodes::Moves;
use super::ops::Op;
use super::pace::{self, Speed};
use super::seam::{self, Field, Shape};
use super::variant::{self, Output};
use super::Project;
use crate::effects::{self, Section};
use crate::stencil;
use crate::video::{self, Media};
use crate::vision::motion::Shift;
use crate::vision::takes::{self, Take};

/// Cells along the longer side of the box, on which people and differences are kept.
const CELLS: f64 = 240.0;
/// The fewest cells between a person and a seam.
const LEAST: f32 = 3.0;
/// Takes are the same place if so much of the background looks the same, within so many levels.
const SAME: f32 = 0.6;
const LEVELS: f32 = 14.0;
/// A seam along which the takes differ by more is seen, whatever is done.
const SEEN: f32 = 20.0;
/// A difference of the light that nobody sees, in levels.
const UNSEEN: f32 = 1.0;
/// How far the camera may stand from where it was, as a share of the picture, and how far it may move during a take.
const AWAY: f64 = 0.12;
const SWAY: f64 = 0.006;

pub struct Wish<'a> {
    pub scene: &'a str,
    /// A clip or a video element of the scene.
    pub video: &'a str,
    /// The file with the second take; that of the first without it.
    pub src: Option<&'a str>,
    /// The second of that file at which it begins.
    pub from: Option<f64>,
    pub by: By,
    /// The output whose picture is judged; the first one without it.
    pub output: Option<&'a str>,
}

/// How the second person comes into the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Auto,
    Mask,
    Cutout,
}

impl By {
    pub fn named(name: Option<&str>) -> Result<By> {
        match name.unwrap_or("auto") {
            "auto" => Ok(By::Auto),
            "mask" => Ok(By::Mask),
            "cutout" => Ok(By::Cutout),
            other => bail!("`by` is auto, mask or cutout, not \"{other}\""),
        }
    }
}

pub struct Plan {
    pub ops: Vec<Op>,
    /// What was found and written.
    pub told: Value,
    pub notices: Vec<String>,
}

/// The operations for one more take, or why the two cannot be joined.
pub fn plan(p: &Project, wish: &Wish) -> Result<Result<Plan, Finding>> {
    let output = film::output(p, wish.output)?;
    let judged = scene_of(p, &output, wish)?.with_context(|| format!("the output \"{}\" has no scene \"{}\"", output.name, wish.scene))?;
    let Base { first, .. } = &judged;
    let place = format!("script/scenes/{}/{}/{}", wish.scene, if first.is_clip { "clips" } else { "elements" }, first.id);
    let refused = |message: String, fix: &str| {
        let message = format!("{place}: {message}, so nothing was written");
        Ok(Err(Finding::error("clone-unfit", &place, message, Some(fix.into()))))
    };
    if let Some((why, fix)) = first.unfit() {
        return refused(why, fix);
    }

    // ---------- What is seen in all takes
    let dir = &p.dir;
    let probe = |src: &str| video::probe(&dir.join(src)).with_context(|| format!("\"{src}\" cannot be read"));
    let old_media = probe(&first.src)?;
    let src = wish.src.unwrap_or(&first.src);
    ensure!(dir.join(src).is_file(), "there is no file \"{src}\" in the film's folder; `import` brings one there");
    let media = probe(src)?;
    ensure!(media.w > 0 && media.frames > 1, "\"{src}\" is no video");
    let shown = first.window.1 - first.window.0;
    let until = pace::reaches(first.speed.as_ref(), first.from, shown);
    let length = until - first.from;
    // Of the same file it is what comes next, if there is that much.
    let next = Some(until).filter(|until| src == first.src && until + length <= end_of(&media) + 0.05);
    let from = rounded(wish.from.or(next).unwrap_or(0.0));
    ensure!(from.is_finite() && from >= 0.0, "a time must be 0 or more seconds of the file");
    ensure!(from < end_of(&media) - 0.1, "\"{src}\" is over at {:.2} s, before the second take begins", end_of(&media));
    if src == first.src && (from - first.from).abs() < 0.04 {
        let fix = "give another second of the file, one in which the person stands somewhere else";
        return refused("both takes are the same moment of the same file".into(), fix);
    }
    let count = ((length * 3.0).round() as usize).clamp(6, 48);
    let step = length / count as f64;
    let watch = |src: &str, media: &Media, from: f64| {
        Take::watch(&dir.join(src), media, from + step / 2.0, step, count).with_context(|| format!("looking at \"{src}\""))
    };
    let (old, new) = (watch(&first.src, &old_media, first.from)?, watch(src, &media, from)?);

    // ---------- Where it lies
    let mut notices = Vec::new();
    let tripod = "film both takes from a tripod, with the same zoom, and without touching the camera; or choose seconds of the files in which it stands still";
    for (take, src, from) in [(&old, first.src.as_str(), first.from), (&new, src, from)] {
        let (way, a, b) = take.sway();
        let share = way / take.size().0.max(take.size().1) as f64;
        let second = |moment: usize| from + (moment as f64 + 0.5) * step;
        let told = format!(
            "the camera moves in \"{src}\" by {:.1}% of the picture between {:.1} s and {:.1} s",
            share * 100.0,
            second(a),
            second(b)
        );
        if share > SWAY {
            return refused(told, tripod);
        }
        if share > SWAY / 4.0 {
            notices.push(format!("{told}: look at the seam there"));
        }
    }
    let apart = takes::apart(&old, &new);
    let whole = old.size().0.max(old.size().1) as f64;
    let mut sure = apart.as_ref().map_or(0.0, |apart| apart.sure);
    let mut shift = apart.map_or_else(Default::default, |apart| apart.shift);
    if sure < 0.4 {
        // A plain wall has nothing to go by. Then the takes have to lie on each other as they are.
        (sure, shift) = (0.0, Default::default());
    }
    let away = takes::far(shift, Default::default(), old.size());
    let base = first.lie(&old_media);
    let pixels = base.rect[2] / (base.window[2] * old.size().0 as f64);
    if away / whole > AWAY {
        let message = format!("the camera of the second take stands elsewhere: its picture is {:.0} pixels off", away * pixels);
        return refused(message, tripod);
    }
    // What cannot be seen is left out, because a video that lies askew by nothing would only become softer.
    let is_moved = away * pixels >= 0.25;
    shift = if is_moved { settled(shift, old.size(), 0.15 / pixels) } else { Default::default() };
    let sizes = (old.size(), new.size());
    let lie_in = |first: &First| {
        let base = first.lie(&old_media);
        let window = share_of(&media, first);
        if !is_moved && same_window(base.window, window) {
            return base;
        }
        base.with(sizes.0, sizes.1, shift, window)
    };
    let lie = lie_in(first);

    // ---------- What shows in every cell
    let grid = Grid::over(first, judged.format);
    let look = first.look.unwrap_or(PLAIN);
    let mut layers = vec![Layer { take: old, lie: base.clone(), seen: Seen::All, look, window: first.window }];
    for other in &judged.takes {
        let second = other.from - late(other, first);
        let media = probe(&other.src)?;
        let own = Layer {
            take: watch(&other.src, &media, second)?,
            lie: other.beside(first, &media),
            seen: other.seen(),
            look: other.look.unwrap_or(PLAIN),
            window: other.window,
        };
        layers.push(own);
    }
    let (looks, cells) = (new.looks().min(layers[0].take.looks()), grid.w * grid.h);
    let new_raw: Vec<Vec<Option<[f32; 3]>>> = (0..count).map(|m| grid.each(|p| lie.colour(&new, m, p, grid.step))).collect();
    let under = &layers[0].take;
    let old_raw: Vec<Vec<Option<[f32; 3]>>> =
        (0..looks).map(|look| grid.each(|p| base.colour(under, under.moment(look), p, grid.step))).collect();
    let people_new: Vec<Vec<bool>> = (0..looks).map(|look| grid.each(|p| lie.is_person(&new, look, p))).collect();
    let people_first: Vec<Vec<bool>> = (0..looks).map(|look| grid.each(|p| base.is_person(under, look, p))).collect();

    // ---------- The light, by the background alone
    let mut pairs = Vec::new();
    for look in 0..looks {
        let near: Vec<bool> = (0..cells).map(|i| people_new[look][i] || people_first[look][i]).collect();
        let far = seam::distances(&near, grid.w, grid.h);
        let both = old_raw[look].iter().zip(&new_raw[new.moment(look)]).zip(&far).filter(|(_, far)| **far > LEAST);
        pairs.extend(both.filter_map(|((old, new), _)| Some(((*old)?, (*new)?))));
    }
    let light = Light::between(&pairs, first.look.unwrap_or(PLAIN));
    if pairs.len() < cells * looks / 50 {
        notices.push("people fill nearly the whole picture, so there is little background to compare".into());
    } else if light.same < SAME {
        let message = format!(
            "\"{src}\" from {from} s shows another place than \"{}\": only {:.0}% of the background looks the same",
            first.src,
            light.same * 100.0
        );
        return refused(message, tripod);
    } else if sure == 0.0 {
        notices
            .push("the background is so plain that no shift between the takes can be measured; they lie on each other as they are".into());
    }
    if light.after > 4.0 {
        notices.push(format!("the light of the takes still differs by {:.0} levels, which `look` cannot correct: lock exposure and white balance while filming", light.after));
    }

    // ---------- Where people are, and how the takes differ
    let mut field = Field { w: grid.w, h: grid.h, old: vec![false; cells], new: vec![false; cells], apart: vec![0.0; cells] };
    let mut most = vec![0.0f32; cells];
    let seens: Vec<Vec<bool>> = layers.iter().map(|layer| (0..cells).map(|i| layer.shows(grid.middle(i))).collect()).collect();
    for (m, news) in new_raw.iter().enumerate() {
        let second = first.window.0 + pace::takes(first.speed.as_ref(), first.from, first.from + (m as f64 + 0.5) * step);
        let mut below: Vec<Option<[f32; 3]>> = vec![None; cells];
        for (layer, seen) in layers.iter().zip(&seens).filter(|(layer, _)| second >= layer.window.0 && second <= layer.window.1) {
            let (take, lie) = (&layer.take, &layer.lie);
            let own = grid.each(|p| lie.colour(take, m, p, grid.step));
            let is_cut = matches!(layer.seen, Seen::People);
            let there = if is_cut { grid.each(|p| lie.is_person(take, take.look_at(m), p)) } else { seen.clone() };
            for i in (0..cells).filter(|i| there[*i]) {
                below[i] = own[i].map(|colour| looked(colour, &layer.look)).or(below[i]);
            }
        }
        for i in 0..cells {
            if let (Some(old), Some(new)) = (below[i], news[i]) {
                let off = levels(old, looked(new, &light.look));
                field.apart[i] += off * off / count as f32;
                most[i] = most[i].max(off);
            }
        }
    }
    // Somebody who crosses a place for one moment counts too, although the mean over a long take hardly shows them.
    field.apart.iter_mut().zip(&most).for_each(|(sum, most)| *sum = sum.sqrt().max(most * 0.35));
    for look in 0..looks {
        for (layer, seen) in layers.iter().zip(&seens) {
            let (take, lie) = (&layer.take, &layer.lie);
            let own = grid.each(|p| lie.is_person(take, look, p));
            (0..cells).filter(|i| own[*i] && seen[*i]).for_each(|i| field.old[i] = true);
        }
        (0..cells).filter(|i| people_new[look][*i]).for_each(|i| field.new[i] = true);
    }
    // What the networks take for a person and looks the same in both takes is a thing, or somebody who sat there all the time.
    let differs = |part: &[usize]| part.iter().filter(|i| most[**i] > 10.0).count() as f32 / part.len().max(1) as f32;
    let real = |of: &[bool]| {
        let mut kept = vec![false; cells];
        let parts = seam::parts(of, grid.w).into_iter().filter(|part| part.len() >= 6 && differs(part) > 0.15);
        parts.flatten().for_each(|i| kept[i] = true);
        kept
    };
    (field.old, field.new) = (real(&field.old), real(&field.new));
    if !field.new.contains(&true) {
        let whole = if differs(&(0..cells).collect::<Vec<_>>()) < 0.002 {
            format!("both takes look the same: \"{src}\" from {from} s has nothing that the picture does not show already")
        } else {
            format!("nobody was found in \"{src}\" between {from} s and {:.2} s who is not in the picture already", from + length)
        };
        return refused(whole, "see with `look` where the person is seen, and give that second");
    }
    if !field.old.contains(&true) {
        notices.push("nobody was found in the first take".into());
    }

    // ---------- How they are joined
    let found = seam::best(&field, LEAST, wish.by == By::Mask);
    let (seam, why) = match (wish.by, found) {
        (By::Cutout, _) => (None, "asked for".to_string()),
        (_, None) => (None, "the people cross or come too close for a seam between them".into()),
        (By::Auto, Some(seam)) if seam.apart > SEEN => {
            (None, format!("the takes differ by {:.0} levels along the best seam, which would be seen", seam.apart))
        }
        (_, Some(seam)) if seam.cut > 0.0 => {
            notices.push(format!("the seam goes through a person: {:.0}% of them are on the wrong side; try `cutout`", seam.cut * 50.0));
            (Some(seam), "asked for".into())
        }
        (_, Some(seam)) => (Some(seam), format!("it keeps {:.0} pixels away from everybody", f64::from(seam.margin) * grid.step)),
    };
    let feather = seam.map_or(0.0, |seam| (f64::from(seam.margin) * grid.step * 1.2).min(first.rect.w as f64 * 0.04).max(4.0).round());
    if let Some(seam) = seam.filter(|seam| seam.apart > 6.0) {
        notices.push(format!(
            "beside the seam the takes differ by {:.0} levels, such as by a shadow or a reflection that crosses it: look at it",
            seam.apart
        ));
    }
    if seam.is_none() {
        notices.push("a cutout does not take the shadow of the person along; look at their feet and at the edge of the hair".into());
    }
    let cutout = seam.is_none().then(|| cutout(&grid, &lie, &new, &people_new, &most, |moment| from + (moment as f64 + 0.5) * step));

    // ---------- The element, with a place for every format
    let mut places: BTreeMap<String, (Lie, Rect)> = BTreeMap::new();
    let mut order = Vec::new();
    for output in variant::outputs(&p.script)? {
        if places.contains_key(&output.format) {
            continue;
        }
        if let Some(base) = scene_of(p, &output, wish).ok().flatten() {
            order.push(output.format.clone());
            places.insert(output.format.clone(), (lie_in(&base.first), base.first.parent));
        }
    }
    let varied = |value: &dyn Fn(&Lie, Rect) -> Value| {
        let all: Vec<(String, Value)> = order.iter().map(|format| (format.clone(), value(&places[format].0, places[format].1))).collect();
        if all.iter().all(|(_, value)| *value == all[0].1) {
            all[0].1.clone()
        } else {
            Value::Object(all.into_iter().collect())
        }
    };
    let id = free_id(p, &judged.known, &first.id);
    let mut element = Map::new();
    let mut put = |key: &str, value: Value| {
        if !value.is_null() {
            element.insert(key.into(), value);
        }
    };
    put("id", json!(id));
    put("kind", json!("video"));
    put("src", json!(src));
    put("x", varied(&|lie, parent| json!(hundredth(lie.rect[0] - f64::from(parent.x)))));
    put("y", varied(&|lie, parent| json!(hundredth(lie.rect[1] - f64::from(parent.y)))));
    put("w", varied(&|lie, _| json!(hundredth(lie.rect[2]))));
    put("h", varied(&|lie, _| json!(hundredth(lie.rect[3]))));
    if first.is_moving() {
        put("origin", varied(&|lie, _| json!([hundredth(lie.about[0] - lie.rect[0]), hundredth(lie.about[1] - lie.rect[1])])));
    }
    let turn = rounded(lie.turn + first.turn());
    put("rotation", if turn == 0.0 { Value::Null } else { json!(turn) });
    if first.is_clip {
        put("from", if first.window.0 > 1e-6 { json!(rounded(first.window.0)) } else { Value::Null });
        put("to", if first.window.1 < judged.seconds - 0.001 { json!(rounded(first.window.1)) } else { Value::Null });
    } else {
        put("from", first.raw["from"].clone());
        put("to", first.raw["to"].clone());
    }
    put("in", json!(from));
    put("speed", first.speed_from(from));
    put("focus", first.raw["focus"].clone());
    put("look", light.written.as_ref().map_or(first.raw["look"].clone(), |look| {
        json!({ "contrast": look.contrast, "saturation": look.saturation, "brightness": look.brightness, "warmth": look.warmth })
    }));
    if let Some(seam) = &seam {
        put("mask", varied(&|other, _| mask(seam.shape, &grid, &lie, other, feather)));
    }
    put("cutout", cutout.clone().unwrap_or_default());
    for key in ["opacity", "scale", "radius", "blend", "motion_blur"] {
        put(key, first.own[key].clone());
    }
    put("motion", first.motion());
    match first.effects() {
        Some(effects) => put("effects", effects),
        None => notices.push(format!(
            "the effects of \"{}\" are not on the second take: put both into a group, and the effects on that",
            first.anchor
        )),
    }

    let after = judged.takes.last().map_or(&first.anchor, |last| &last.id);
    let value = json!({ "after": after, "element": element });
    let list = format!("script/scenes/{}/elements", wish.scene);
    let is_there = p.value(&list).is_ok_and(|list| list.is_array());
    let op = if is_there {
        json!({ "op": "insert", "path": list, "value": value })
    } else {
        json!({ "op": "set", "path": list, "value": [value] })
    };

    if first.sound {
        notices.push("the second take is silent; give it `sound` to hear it".into());
    }
    if end_of(&media) - from < length - 0.05 {
        notices.push(format!("\"{src}\" is over {:.2} s before the first take, and the person will be gone then: begin it earlier, or make the first one shorter", length - (end_of(&media) - from)));
    }
    if first.is_mixed {
        notices.push(format!("\"{}\" comes with a transition, and the second take is there at once: begin it later with `from`, or put both into a scene of their own", first.id));
    }
    let edge = missing_edge(first, &lie, &grid, &field.new, judged.format);
    let closer = edge.as_ref().and_then(|(_, camera)| camera.clone());
    notices.extend(edge.map(|(told, _)| told));
    let nth = judged.takes.len() + 2;
    let told = json!({
        "id": id, "path": format!("{list}/{id}"), "take": nth, "src": src, "in": from,
        "shift": { "x": tenth(centre_way(&lie, &base)[0]), "y": tenth(centre_way(&lie, &base)[1]), "most": tenth(if is_moved { away * pixels } else { 0.0 }),
            "rotation": rounded(lie.turn), "scale": rounded(lie.rect[2] / base.rect[2]) },
        "fit": { "sure": hundredth(f64::from(sure)), "background": hundredth(f64::from(light.same)) },
        "by": match seam.map(|seam| seam.shape) { None => "cutout", Some(Shape::Line { .. }) => "line", Some(_) => "rectangle" }, "why": why,
        "seam": seam.map(|seam| json!({ "margin": (f64::from(seam.margin.min(1e4)) * grid.step).round(), "feather": feather, "difference": tenth(f64::from(seam.apart)) })),
        "light": { "difference": tenth(f64::from(light.before)), "left": tenth(f64::from(light.after)), "corrected": light.written.is_some() },
        "camera": closer,
    });
    Ok(Ok(Plan { ops: vec![serde_json::from_value(op)?], told, notices }))
}

fn rounded(n: f64) -> f64 {
    (n * 1000.0).round() / 1000.0 + 0.0
}

fn hundredth(n: f64) -> f64 {
    (n * 100.0).round() / 100.0 + 0.0
}

fn tenth(n: f64) -> f64 {
    (n * 10.0).round() / 10.0 + 0.0
}

/// Without a turn and a change of size that move nothing by more than `least` pixels.
fn settled(shift: Shift, (w, h): (usize, usize), least: f64) -> Shift {
    let middle = [w as f32 / 2.0, h as f32 / 2.0];
    let far = f64::from(middle[0]).hypot(middle[1].into());
    let angle = if f64::from(shift.angle().abs()) * far < least { 0.0 } else { shift.angle() };
    let scale = if f64::from((shift.scale() - 1.0).abs()) * far < least { 1.0 } else { shift.scale() };
    let (sin, cos) = angle.sin_cos();
    let still = Shift { a: scale * cos, b: scale * sin, x: 0.0, y: 0.0 };
    let (to, from) = (shift.apply(middle), still.apply(middle));
    Shift { x: to[0] - from[0], y: to[1] - from[1], ..still }
}

fn same_window(a: [f64; 4], b: [f64; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
}

/// How far the middle of the picture went.
fn centre_way(lie: &Lie, base: &Lie) -> [f64; 2] {
    let middle = |lie: &Lie| [lie.rect[0] + lie.rect[2] / 2.0, lie.rect[1] + lie.rect[3] / 2.0];
    let (new, old) = (lie.outside(middle(lie)), middle(base));
    [new[0] - old[0], new[1] - old[1]]
}

/// How far the first take is in its file when another one begins.
fn late(other: &First, first: &First) -> f64 {
    pace::reaches(first.speed.as_ref(), first.from, other.window.0 - first.window.0) - first.from
}

// ---------- The takes that the scene has

/// The first take, or one that was added before.
struct First {
    id: String,
    /// The element with its picture: the slot of a clip.
    anchor: String,
    is_clip: bool,
    element: Element,
    rect: Rect,
    /// The box around it, from which its own place counts.
    parent: Rect,
    is_arranged: bool,
    /// Seconds of the scene.
    window: (f64, f64),
    src: String,
    from: f64,
    speed: Option<Speed>,
    focus: Focus,
    look: Option<Look>,
    stencil: Option<crate::model::Stencil>,
    sound: bool,
    is_steady: bool,
    kind: Option<TransitionKind>,
    is_mixed: bool,
    /// As it is written: what belongs to the video, and what to its element.
    raw: Value,
    own: Value,
}

struct Base {
    first: First,
    /// The takes that lie above it already, bottom first.
    takes: Vec<First>,
    seconds: f64,
    format: (f64, f64),
    /// All ids of the scene.
    known: Vec<String>,
}

fn flat<'a>(placed: &'a [Placed], moves: &'a [Moves], parent: Option<usize>, all: &mut Vec<(&'a Placed, &'a Moves, Option<usize>)>) {
    for element in placed {
        // One that shows nothing has no moves of its own, and nothing inside.
        let i = all.len();
        let Some(own) = moves.get(i) else { return };
        all.push((element, own, parent));
        flat(&element.children, moves, Some(i), all);
    }
}

/// What an output shows of the scene, or `None` if it does not have it.
fn scene_of(p: &Project, output: &Output, wish: &Wish) -> Result<Option<Base>> {
    let (compiled, found) = film::compiled(p, output);
    let compiled = compiled.ok_or(film::Refused(found))?;
    let (script, _) = p.typed(output).map_err(film::Refused)?;
    let Some(i) = compiled.scenes.iter().position(|time| time.id == wish.scene) else {
        ensure!(p.value(&format!("script/scenes/{}", wish.scene)).is_ok(), "there is no scene \"{}\"", wish.scene);
        return Ok(None);
    };
    let scene = &script.scenes[i];
    let mut all = Vec::new();
    flat(&compiled.placed[i], &compiled.moves[i][0], None, &mut all);
    let seconds = compiled.scenes[i].frames as f64 / script.fps;
    let read = |id: &str| -> Result<First> { first_of(p, &script, &compiled, i, &all, id) };
    let mut first = read(wish.video)?;
    // From a take that was added before it goes down to the one that has them all.
    let extra = |id: &str| scene.elements.iter().find(|extra| extra.element.id == id);
    while !first.is_clip && first.is_take() {
        let Some(after) = extra(&first.id).and_then(|extra| extra.after.clone()) else { break };
        let clips = scene.clips.iter().filter(|clip| clip.slot == after).map(|clip| clip.id.as_str());
        let below = clips
            .chain([after.as_str()])
            .filter_map(|id| read(id).ok())
            .find(|below| below.window.0 < first.window.1 - 1e-6 && below.window.1 > first.window.0 + 1e-6);
        let Some(below) = below.filter(|below| near(below.rect, first.rect)) else { break };
        first = below;
    }
    let mut chain = vec![first.anchor.clone()];
    let mut takes: Vec<First> = Vec::new();
    while let Some(extra) = scene
        .elements
        .iter()
        .find(|extra| extra.after.as_ref().is_some_and(|after| chain.contains(after)) && !chain.contains(&extra.element.id))
    {
        chain.push(extra.element.id.clone());
        let is_shown = all.iter().any(|(placed, ..)| placed.id == extra.element.id);
        if extra.element.kind == Kind::Video && is_shown {
            let take = read(&extra.element.id)?;
            let is_there = take.window.0 < first.window.1 - 1e-6 && take.window.1 > first.window.0 + 1e-6;
            takes.extend((take.is_take() && near(take.rect, first.rect) && is_there).then_some(take));
        }
    }
    let depth = |id: &str| all.iter().position(|(placed, ..)| placed.id == id);
    takes.sort_by_key(|take| depth(&take.id));
    let known = all.iter().map(|(placed, ..)| placed.id.clone()).chain(scene.clips.iter().map(|clip| clip.id.clone())).collect();
    let format = (compiled.film.width as f64, compiled.film.height as f64);
    Ok(Some(Base { first, takes, seconds, format, known }))
}

/// Whether two boxes are nearly the same.
fn near(a: Rect, b: Rect) -> bool {
    let middle = |rect: Rect| (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    let ((ax, ay), (bx, by)) = (middle(a), middle(b));
    (ax - bx).hypot(ay - by) < 0.15 * b.w.max(b.h) && (0.75..1.33).contains(&(a.w / b.w.max(1.0)))
}

fn first_of(
    p: &Project,
    script: &Script,
    compiled: &Compiled,
    i: usize,
    all: &[(&Placed, &Moves, Option<usize>)],
    id: &str,
) -> Result<First> {
    let scene = &script.scenes[i];
    let clip = scene.clips.iter().position(|clip| clip.id == id);
    let anchor = clip.map_or(id, |n| scene.clips[n].slot.as_str());
    let place = all.iter().position(|(placed, ..)| placed.id == anchor);
    let place = place.with_context(|| format!("the scene \"{}\" shows no clip or video \"{id}\"", scene.id))?;
    let (placed, moves, parent) = all[place];
    let element = placed.element.clone();
    ensure!(clip.is_some() || element.kind == Kind::Video, "\"{id}\" is neither a clip nor a video");
    let parts = |i: Option<usize>| i.map(|i| all[i].0);
    let arranges = |placed: &Placed| {
        placed.element.row.is_some() || placed.element.column.is_some() || matches!(placed.element.kind, Kind::Repeat | Kind::Captions)
    };
    let is_own = scene
        .elements
        .iter()
        .any(|extra| p.value(&format!("script/scenes/{}/elements/{}", scene.id, anchor)).is_ok() && extra_has(&extra.element, anchor));
    let home = if is_own {
        format!("script/scenes/{}/elements/{anchor}", scene.id)
    } else {
        format!("template/layouts/{}/elements/{anchor}", scene.layout)
    };
    let mut own = p.value(&home).unwrap_or_default();
    if own["element"].is_object() {
        own = own["element"].take();
    }
    let changes = p.value(&format!("script/scenes/{}/overrides/{anchor}", scene.id)).unwrap_or_default();
    for (key, value) in changes.as_object().into_iter().flatten() {
        own[key] = value.clone();
    }
    let end = compiled.scenes[i].frames as f64 / script.fps;
    let common = |raw: Value| First {
        id: id.into(),
        anchor: anchor.into(),
        is_clip: clip.is_some(),
        rect: placed.rect,
        parent: parts(parent).map_or_else(Rect::default, |parent| parent.rect),
        is_arranged: parts(parent).is_some_and(arranges) || anchor.contains('/'),
        window: (moves.window.0.max(0.0), moves.window.1.min(end)),
        src: element.src.clone().unwrap_or_default(),
        from: element.r#in.unwrap_or_default(),
        speed: element.speed.clone(),
        focus: element.focus.clone().unwrap_or_default(),
        look: element.look.or(script.look),
        stencil: moves.stencil.clone(),
        sound: element.sound.is_some(),
        is_steady: element.stabilize.is_some(),
        kind: None,
        is_mixed: false,
        element: element.clone(),
        raw,
        own: own.clone(),
    };
    let Some(n) = clip else {
        ensure!(element.src.is_some(), "\"{id}\" has no file");
        let first = common(own.clone());
        // One that began before the scene is further in its file by then.
        let from = pace::reaches(Speed::used(&first.speed), first.from, first.window.0 - moves.window.0);
        return Ok(First { from, speed: Speed::used(&first.speed).cloned(), ..first });
    };
    let Clip { src, r#in, speed, focus, look, sound, stabilize, transition, slot, .. } = &scene.clips[n];
    let takes = |clip: &Clip| clip.out.map(|out| pace::takes(Speed::used(&clip.speed), clip.r#in, out).max(0.0));
    let start: f64 = scene.clips[..n].iter().filter(|other| other.slot == *slot).filter_map(takes).sum();
    let stop = takes(&scene.clips[n]).map_or(end, |seconds| (start + seconds).min(end));
    ensure!(stop > start, "the clip \"{id}\" does not show in the scene");
    let kind = transition.as_ref().map(|how| how.kind).filter(|_| start > 0.0);
    Ok(First {
        window: (start, stop),
        src: src.clone(),
        from: *r#in,
        speed: Speed::used(speed).cloned(),
        focus: focus.clone(),
        look: look.or(script.look),
        sound: sound.is_some(),
        is_steady: stabilize.is_some(),
        kind,
        is_mixed: kind.is_some_and(|kind| !matches!(kind, TransitionKind::Cut | TransitionKind::JCut | TransitionKind::LCut)),
        ..common(p.value(&format!("script/scenes/{}/clips/{id}", scene.id))?)
    })
}

fn extra_has(element: &Element, id: &str) -> bool {
    let mut has = false;
    element.walk(&mut |inner| has |= inner.id == id);
    has
}

fn free_id(p: &Project, known: &[String], id: &str) -> String {
    let id = id.rsplit('/').next().unwrap_or(id);
    let is_taken =
        |name: &String| known.contains(name) || p.script["elements"].as_array().into_iter().flatten().any(|other| other["id"] == **name);
    (2..).map(|n| format!("{id}-take-{n}")).find(|name| !is_taken(name)).expect("there is always a next number")
}

impl First {
    /// Whether it is one that was laid over another: a part of a video, by a seam or a cutout.
    fn is_take(&self) -> bool {
        let is_seam = self
            .element
            .mask
            .as_ref()
            .and_then(Mask::stencil)
            .is_some_and(|own| ["line", "band", "rectangle"].contains(&own.how.kind.as_str()));
        self.element.kind == Kind::Video && (is_seam || self.element.cutout.is_some())
    }

    /// Why nothing can be laid over it, and what to do.
    fn unfit(&self) -> Option<(String, &'static str)> {
        let id = &self.anchor;
        if matches!(self.focus, Focus::Shots(_)) || self.is_steady {
            let fix = "remove `focus` or `stabilize` there, which a tripod does not need; the scene's `camera` can go closer to both takes at once";
            return Some((
                format!("the picture of \"{}\" follows something or is held still, and a second take would move differently", self.id),
                fix,
            ));
        }
        if matches!(self.kind, Some(TransitionKind::PunchIn | TransitionKind::Match)) {
            return Some((
                format!("\"{}\" comes with a cut to a closer view, which a second take would not have", self.id),
                "use a plain cut, and the scene's `camera` to go closer to both takes",
            ));
        }
        if self.element.mask.is_some() || self.element.cutout.is_some() {
            return Some((format!("\"{id}\" has a mask or a cutout of its own"), "put it into a group, and the mask on that group"));
        }
        if self.is_arranged {
            return Some((
                format!("\"{id}\" lies in a row, a column or a repeat, where nothing can lie above it"),
                "put it into a group with a size of its own",
            ));
        }
        let turns =
            |motion: &super::format::Motion| motion.tracks.keys().any(|target| ["rotation", "w", "h"].contains(&target.name().as_str()));
        if self.element.motion.iter().any(turns) {
            return Some((format!("\"{id}\" turns or changes its size by motion"), "put it into a group, and the motion on that group"));
        }
        None
    }

    fn turn(&self) -> f64 {
        f64::from(self.element.rotation.unwrap_or_default())
    }

    /// Whether anything turns or scales it, and so has a point around which it does.
    fn is_moving(&self) -> bool {
        let own = &self.element;
        self.turn() != 0.0 || own.scale.is_some_and(|scale| scale != 1.0) || own.origin.is_some() || !own.motion.is_empty()
    }

    fn about(&self) -> [f64; 2] {
        let (x, y) = self.element.origin.unwrap_or((self.rect.w / 2.0, self.rect.h / 2.0));
        [f64::from(self.rect.x + x), f64::from(self.rect.y + y)]
    }

    /// Before anything turns or moves it.
    fn lie(&self, media: &Media) -> Lie {
        let Rect { x, y, w, h } = self.rect;
        Lie { rect: [x, y, w, h].map(f64::from), turn: 0.0, about: self.about(), is_own: !self.is_moving(), window: share_of(media, self) }
    }

    /// How a take that was added before lies on the first one, without what turns both.
    fn beside(&self, first: &First, media: &Media) -> Lie {
        Lie { turn: self.turn() - first.turn(), ..self.lie(media) }
    }

    fn seen(&self) -> Seen {
        let Rect { x, y, w, h } = self.rect;
        let own = Box4::from_xywh(x, y, w, h);
        match &self.stencil {
            Some(stencil) => {
                let placed = stencil::Placed::of(stencil, own, 0.0);
                Seen::In(placed.path(own, own), placed.is_inverted())
            }
            None if self.element.cutout.is_some() => Seen::People,
            None => Seen::All,
        }
    }

    /// Its speed for a file that begins at another second.
    fn speed_from(&self, from: f64) -> Value {
        match self.speed.as_ref().filter(|speed| speed.points.len() > 1) {
            Some(speed) => json!({ "rate": later(&speed.points, from - self.from), "pitch": speed.pitch, "frames": speed.frames }),
            None => self.raw["speed"].clone(),
        }
    }

    /// Its motion, which counts from the start of the element: a clip that comes later in the scene moves with its slot.
    fn motion(&self) -> Value {
        let mut motion = self.own["motion"].clone();
        if self.is_clip && self.window.0 > 0.0 {
            for entry in motion.as_array_mut().into_iter().flatten() {
                if entry["at"].is_null() || entry["at"].is_number() {
                    entry["at"] = json!(rounded(entry["at"].as_f64().unwrap_or(0.0) - self.window.0));
                }
            }
        }
        motion
    }

    /// Those that change colours alone. Any other would show the seam. `None` if there is one.
    fn effects(&self) -> Option<Value> {
        let is_colour = |kind: &str| effects::named(kind).is_some_and(|spec| spec.section == Section::Color);
        let all = self.element.effects.iter().filter(|effect| effect.on).all(|effect| is_colour(&effect.kind));
        all.then(|| self.own["effects"].clone())
    }
}

/// The points of a ramp, so many seconds later in the file.
fn later(points: &[pace::Point], by: f64) -> Vec<pace::Point> {
    let mut points: Vec<pace::Point> = points.iter().map(|point| pace::Point { at: rounded(point.at + by), ..*point }).collect();
    // Before the start of the file there are none; the speed of that moment stands for them.
    while points.len() > 1 && points[1].at <= 0.0 {
        points.remove(0);
    }
    if points[0].at < 0.0 {
        if let Some(next) = points.get(1) {
            let share = -points[0].at / (next.at - points[0].at);
            points[0].rate += (next.rate - points[0].rate) * f64::from(next.ease.apply(share as f32));
        }
        points[0].at = 0.0;
    }
    points
}

/// The part of a file's picture that shows in the box, in shares of its width and height.
fn share_of(media: &Media, first: &First) -> [f64; 4] {
    let size = ((media.w as f64 * media.sar).round().max(1.0) as usize, media.h.max(1));
    let (x, y, w, h) = window(size, (first.rect.w, first.rect.h), first.focus.point());
    let (wide, high) = (size.0 as f64, size.1 as f64);
    [f64::from(x) / wide, f64::from(y) / high, f64::from(w) / wide, f64::from(h) / high]
}

// ---------- How a take lies in the film

/// A box with the part of a video in it, turned around a point.
#[derive(Clone, Debug)]
struct Lie {
    rect: [f64; 4],
    /// Degrees, clockwise.
    turn: f64,
    about: [f64; 2],
    /// Whether that point is the middle of its own box.
    is_own: bool,
    window: [f64; 4],
}

fn turned([x, y]: [f64; 2], about: [f64; 2], degrees: f64) -> [f64; 2] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (dx, dy) = (x - about[0], y - about[1]);
    [about[0] + dx * cos - dy * sin, about[1] + dx * sin + dy * cos]
}

impl Lie {
    /// From a place in the film to one in the box as if it were not turned, and back.
    fn inside(&self, p: [f64; 2]) -> [f64; 2] {
        turned(p, self.about, -self.turn)
    }

    fn outside(&self, p: [f64; 2]) -> [f64; 2] {
        turned(p, self.about, self.turn)
    }

    /// The place in the picture of the file, in shares.
    fn share(&self, p: [f64; 2]) -> [f64; 2] {
        let p = self.inside(p);
        [0, 1].map(|i| self.window[i] + (p[i] - self.rect[i]) / self.rect[i + 2] * self.window[i + 2])
    }

    /// Whether the box covers a place.
    fn within(&self, p: [f64; 2]) -> bool {
        let p = self.inside(p);
        (0..2).all(|i| p[i] >= self.rect[i] && p[i] <= self.rect[i] + self.rect[i + 2])
    }

    /// The place of a pixel, whose middles are whole numbers.
    fn pixel(&self, p: [f64; 2], size: (usize, usize)) -> [f32; 2] {
        let share = self.share(p);
        [(share[0] * size.0 as f64 - 0.5) as f32, (share[1] * size.1 as f64 - 0.5) as f32]
    }

    fn colour(&self, take: &Take, moment: usize, p: [f64; 2], step: f64) -> Option<[f32; 3]> {
        let [x, y] = self.pixel(p, take.size());
        let wide = step / self.rect[2] * self.window[2] * take.size().0 as f64;
        take.colour(moment, x, y, wide as f32).filter(|_| self.within(p)).map(parted)
    }

    fn is_person(&self, take: &Take, look: usize, p: [f64; 2]) -> bool {
        let [x, y] = self.pixel(p, take.size());
        self.within(p) && take.is_person(look, x, y)
    }

    /// Another take over this one. `shift` leads from its small picture to that of this one.
    fn with(&self, old: (usize, usize), new: (usize, usize), shift: Shift, window: [f64; 4]) -> Lie {
        let scale = self.rect[2] / (self.window[2] * old.0 as f64) * f64::from(shift.scale());
        let w = window[2] * new.0 as f64 * scale;
        let h = w * self.rect[3] / self.rect[2];
        let middle = [0, 1].map(|i| window[i] + window[i + 2] / 2.0);
        let [x, y] = shift.apply([(middle[0] * new.0 as f64 - 0.5) as f32, (middle[1] * new.1 as f64 - 0.5) as f32]).map(f64::from);
        let share = [(x + 0.5) / old.0 as f64, (y + 0.5) / old.1 as f64];
        let middle = [0, 1].map(|i| self.rect[i] + (share[i] - self.window[i]) / self.window[i + 2] * self.rect[i + 2]);
        let turn = rounded(f64::from(shift.angle()).to_degrees());
        let about = if self.is_own { middle } else { self.about };
        let [x, y] = turned(middle, about, -turn);
        Lie { rect: [x - w / 2.0, y - h / 2.0, w, h], turn, about, is_own: self.is_own, window }
    }
}

// ---------- The grid

/// Cells over the box of the first take, as far as the film goes.
struct Grid {
    x: f64,
    y: f64,
    step: f64,
    w: usize,
    h: usize,
}

impl Grid {
    fn over(first: &First, format: (f64, f64)) -> Grid {
        let Rect { x, y, w, h } = first.rect;
        let (mut left, mut top, mut right, mut low) = (f64::from(x), f64::from(y), f64::from(x + w), f64::from(y + h));
        if !first.is_moving() && first.parent == Rect::default() && left < format.0 && top < format.1 && right > 0.0 && low > 0.0 {
            (left, top, right, low) = (left.max(0.0), top.max(0.0), right.min(format.0), low.min(format.1));
        }
        let step = ((right - left).max(low - top) / CELLS).max(1.0);
        let count = |side: f64| ((side / step).round() as usize).max(1);
        Grid { x: left, y: top, step, w: count(right - left), h: count(low - top) }
    }

    fn place(&self, [x, y]: [f32; 2]) -> [f64; 2] {
        [self.x + f64::from(x) * self.step, self.y + f64::from(y) * self.step]
    }

    fn middle(&self, i: usize) -> [f64; 2] {
        self.place([(i % self.w) as f32 + 0.5, (i / self.w) as f32 + 0.5])
    }

    fn each<T: Send>(&self, value: impl Fn([f64; 2]) -> T + Sync) -> Vec<T> {
        let rows: Vec<usize> = (0..self.h).collect();
        let row = |y: &usize| (0..self.w).map(|x| value(self.middle(y * self.w + x))).collect::<Vec<T>>();
        crate::vision::at_once(&rows, row).into_iter().flatten().collect()
    }
}

enum Seen {
    All,
    /// In this outline, or outside of it.
    In(Outline, bool),
    People,
}

struct Layer {
    take: Take,
    lie: Lie,
    seen: Seen,
    look: Look,
    window: (f64, f64),
}

impl Layer {
    fn shows(&self, p: [f64; 2]) -> bool {
        match &self.seen {
            Seen::All | Seen::People => true,
            Seen::In(outline, is_inverted) => {
                let [x, y] = self.lie.inside(p);
                outline.contains(Point::new(x as f32, y as f32)) != *is_inverted
            }
        }
    }
}

// ---------- Colours

const PLAIN: Look = Look { contrast: 0.0, saturation: 1.0, brightness: 0.0, warmth: 0.0 };

/// Light, and the two differences of colour that a video keeps, from blue, green and red; all as shares.
fn parted([b, g, r]: [f32; 3]) -> [f32; 3] {
    let y = (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0;
    [y, (b / 255.0 - y) / 1.8556, (r / 255.0 - y) / 1.5748]
}

/// What `media::coloured` does with them.
fn looked([y, u, v]: [f32; 3], look: &Look) -> [f32; 3] {
    let [contrast, saturation, brightness, warmth] = [look.contrast, look.saturation, look.brightness, look.warmth].map(|n| n as f32);
    let light = y + contrast * (y * y * (3.0 - 2.0 * y) - y) + 2.0 * brightness * y * (1.0 - y);
    let by = 20.0 * warmth / 224.0;
    [light.clamp(0.0, 1.0), u * saturation - by, v * saturation + by]
}

/// How different two colours are, in levels of 255.
fn levels(a: [f32; 3], b: [f32; 3]) -> f32 {
    255.0 * ((a[0] - b[0]).abs() + 0.5 * ((a[1] - b[1]).abs() + (a[2] - b[2]).abs()))
}

/// How the light of the second take differs, and what corrects it.
struct Light {
    /// What the second take gets, and whether that has to be written.
    look: Look,
    written: Option<Look>,
    /// The share of the background that looks the same afterwards.
    same: f32,
    /// How far the light is off on average, in levels, before and after.
    before: f32,
    after: f32,
}

impl Light {
    /// `pairs` are the same places in both takes; `base` is what the first one gets.
    fn between(pairs: &[([f32; 3], [f32; 3])], base: Look) -> Light {
        let off = |look: &Look| {
            let mut sum = [0.0f64; 3];
            for (old, new) in pairs {
                let (old, new) = (looked(*old, &base), looked(*new, look));
                (0..3).for_each(|c| sum[c] += f64::from(new[c] - old[c]) * 255.0 / pairs.len() as f64);
            }
            sum.map(|sum| sum.abs() as f32)
        };
        let share = |look: &Look| {
            let is_same = |(old, new): &&([f32; 3], [f32; 3])| levels(looked(*old, &base), looked(*new, look)) < LEVELS;
            pairs.iter().filter(is_same).count() as f32 / pairs.len().max(1) as f32
        };
        let worst = |off: [f32; 3]| off.into_iter().fold(0.0, f32::max);
        let before = worst(off(&base));
        if pairs.len() < 100 {
            return Light { look: base, written: None, same: share(&base), before, after: before };
        }
        // What differs for another reason, such as leaves in the wind, is left out more and more.
        let mut look = base;
        for round in 0..5 {
            let error = |(old, new): &([f32; 3], [f32; 3])| levels(looked(*old, &base), looked(*new, &look));
            let mut errors: Vec<f32> = pairs.iter().map(error).collect();
            let middle = errors.len() / 2;
            let limit = if round == 0 { f32::MAX } else { errors.select_nth_unstable_by(middle, f32::total_cmp).1.max(1.0) * 2.5 };
            let used: Vec<_> = pairs.iter().filter(|pair| error(pair) <= limit).collect();
            look = fitted(&used, &base);
        }
        let after = worst(off(&look));
        // Two places that have nothing in common can also be brought to the same mean.
        let is_better = before >= UNSEEN && after < before * 0.8;
        let look = if is_better { look } else { base };
        Light { look, written: is_better.then_some(look), same: share(&look), before, after: if is_better { after } else { before } }
    }
}

/// The look that brings the second colours nearest to the first ones, as they are shown: least squares, with a slight pull towards
/// what the first ones get.
fn fitted(pairs: &[&([f32; 3], [f32; 3])], base: &Look) -> Look {
    /// `a * p + b * q` nearest to `c`, for rows of a, b and c.
    fn solved(rows: impl Iterator<Item = [f64; 3]>, start: [f64; 2], pull: [f64; 2]) -> [f64; 2] {
        let (mut aa, mut ab, mut bb, mut ac, mut bc) = (0.0, 0.0, 0.0, 0.0, 0.0);
        let mut count = 0.0;
        for [a, b, c] in rows {
            let c = c - a * start[0] - b * start[1];
            (aa, ab, bb, ac, bc) = (aa + a * a, ab + a * b, bb + b * b, ac + a * c, bc + b * c);
            count += 1.0;
        }
        (aa, bb) = (aa + pull[0] * count, bb + pull[1] * count);
        let whole = aa * bb - ab * ab;
        if whole.abs() < 1e-12 {
            return start;
        }
        [start[0] + (ac * bb - bc * ab) / whole, start[1] + (bc * aa - ac * ab) / whole]
    }
    // Near black and white nothing can be told, because the recording was cut off there.
    let clear = pairs.iter().filter(|(old, new)| (0.03..0.97).contains(&old[0]) && (0.03..0.97).contains(&new[0]));
    let light = clear.map(|(old, new)| {
        let (goal, y) = (f64::from(looked(*old, base)[0]), f64::from(new[0]));
        [y * y * (3.0 - 2.0 * y) - y, 2.0 * y * (1.0 - y), goal - y]
    });
    let [contrast, brightness] = solved(light, [base.contrast, base.brightness], [2e-6, 2e-6]);
    let colour = pairs.iter().flat_map(|(old, new)| {
        let goal = looked(*old, base);
        [[f64::from(new[1]), -20.0 / 224.0, goal[1].into()], [f64::from(new[2]), 20.0 / 224.0, goal[2].into()]]
    });
    let [saturation, warmth] = solved(colour, [base.saturation, base.warmth], [2e-5, 1e-6]);
    Look {
        contrast: rounded(contrast.clamp(-1.0, 1.0)),
        saturation: rounded(saturation.clamp(0.0, 3.0)),
        brightness: rounded(brightness.clamp(-1.0, 1.0)),
        warmth: rounded(warmth.clamp(-1.0, 1.0)),
    }
}

// ---------- What is written

/// The seam as a mask in the box of a take. `judged` is that of the output in which it was found, `other` that of a format.
fn mask(shape: Shape, grid: &Grid, judged: &Lie, other: &Lie, feather: f64) -> Value {
    // By way of the picture, which other formats show in other parts.
    let place = |p: [f64; 2]| {
        let share = judged.share(p);
        [0, 1].map(|i| ((share[i] - other.window[i]) / other.window[i + 2] * 1e5).round() / 1e5)
    };
    let part = |side: f64, i: usize| (side / judged.rect[i + 2] * judged.window[i + 2] / other.window[i + 2] * 1e5).round() / 1e5;
    let k = (other.rect[2] / other.window[2]) / (judged.rect[2] / judged.window[2]);
    let (feather, more) = ((feather * k).round().max(2.0), feather + 0.25 * judged.rect[2].max(judged.rect[3]));
    match shape {
        Shape::Line { x, y, angle } => {
            let [x, y] = place(grid.place([x, y]));
            json!({ "shape": "line", "x": x, "y": y, "angle": rounded(f64::from(angle) - judged.turn), "feather": feather })
        }
        Shape::Rectangle { left, top, right, low } => {
            let start = grid.place([left.unwrap_or(0.0), top.unwrap_or(0.0)]);
            let end = grid.place([right.unwrap_or(grid.w as f32), low.unwrap_or(grid.h as f32)]);
            // Where a side is missing, it goes on far enough for its soft edge.
            let open = |side: Option<f32>, at: f64, way: f64| if side.is_none() { at + way * more } else { at };
            let (left, top) = (open(left, start[0], -1.0), open(top, start[1], -1.0));
            let (right, low) = (open(right, end[0], 1.0), open(low, end[1], 1.0));
            let [x, y] = place([(left + right) / 2.0, (top + low) / 2.0]);
            let mut told =
                json!({ "shape": "rectangle", "x": x, "y": y, "w": part(right - left, 0), "h": part(low - top, 1), "feather": feather });
            if judged.turn != 0.0 {
                told["angle"] = json!(-judged.turn);
            }
            told
        }
    }
}

/// Who of the new take is cut out: the only person, or the one who is not in the picture yet.
fn cutout(grid: &Grid, lie: &Lie, new: &Take, people: &[Vec<bool>], most: &[f32], second: impl Fn(usize) -> f64) -> Value {
    struct Part {
        look: usize,
        ends: [usize; 4],
        size: usize,
        own: f32,
    }
    let mut all: Vec<Vec<Part>> = Vec::new();
    for (look, mask) in people.iter().enumerate() {
        let mut parts: Vec<Part> = Vec::new();
        for cells in seam::parts(mask, grid.w).into_iter().filter(|cells| cells.len() >= 12) {
            let (mut ends, mut own) = ([usize::MAX, usize::MAX, 0, 0], 0.0);
            for i in &cells {
                let (x, y) = (i % grid.w, i / grid.w);
                ends = [ends[0].min(x), ends[1].min(y), ends[2].max(x + 1), ends[3].max(y + 1)];
                own += f32::from(u8::from(most[*i] > 10.0));
            }
            // Legs below a railing belong to who stands behind it.
            let is_over = |part: &Part| {
                part.ends[2].min(ends[2]) as f32 - part.ends[0].max(ends[0]) as f32
                    > 0.5 * (part.ends[2] - part.ends[0]).min(ends[2] - ends[0]) as f32
            };
            match parts.iter_mut().find(|part| is_over(part)) {
                Some(part) => {
                    part.ends =
                        [part.ends[0].min(ends[0]), part.ends[1].min(ends[1]), part.ends[2].max(ends[2]), part.ends[3].max(ends[3])];
                    (part.size, part.own) = (part.size + cells.len(), part.own + own);
                }
                None => parts.push(Part { look, ends, size: cells.len(), own }),
            }
        }
        all.push(parts);
    }
    if all.iter().all(|parts| parts.len() <= 1) {
        return json!("person");
    }
    let Some(best) = all.iter().flatten().max_by(|a, b| (a.own * a.own / a.size as f32).total_cmp(&(b.own * b.own / b.size as f32))) else {
        return json!("person");
    };
    let [left, top, right, low] = best.ends.map(|n| n as f32);
    let (a, b) = (lie.share(grid.place([left, top])), lie.share(grid.place([right, low])));
    let share = |n: f64| rounded(n.clamp(0.0, 1.0));
    let (a, b) = (a.map(share), b.map(share));
    json!({ "on": { "box": [a[0], a[1], rounded(b[0] - a[0]), rounded(b[1] - a[1])], "at": rounded(second(new.moment(best.look))) } })
}

/// Where the second take was moved, a strip of its box is empty and shows the first one. That is seen only on a person who reaches
/// the edge there.
fn missing_edge(first: &First, lie: &Lie, grid: &Grid, people: &[bool], format: (f64, f64)) -> Option<(String, Option<Value>)> {
    let [x, y, w, h] = lie.rect;
    let corners = [[x, y], [x + w, y], [x, y + h], [x + w, y + h]].map(|corner| lie.outside(corner));
    let (left, top) = (grid.x, grid.y);
    let (right, low) = (left + grid.w as f64 * grid.step, top + grid.h as f64 * grid.step);
    let near = |is_there: &dyn Fn(usize, usize) -> bool| (0..people.len()).any(|i| people[i] && is_there(i % grid.w, i / grid.w));
    let strips = [
        (corners[0][0].max(corners[2][0]) - left, near(&|x, _| x < 3), "left"),
        (right - corners[1][0].min(corners[3][0]), near(&|x, _| x + 3 >= grid.w), "right"),
        (corners[0][1].max(corners[1][1]) - top, near(&|_, y| y < 3), "top"),
        (low - corners[2][1].min(corners[3][1]), near(&|_, y| y + 3 >= grid.h), "bottom"),
    ];
    let (_, _, side) = strips.iter().filter(|(strip, is_near, _)| *strip > 0.7 && *is_near).max_by(|a, b| a.0.total_cmp(&b.0))?;
    let strip = strips.iter().map(|(strip, ..)| *strip).fold(0.0, f64::max).ceil() + 1.0;
    let told =
        format!("the person reaches the {side} edge of the picture, where up to {} pixels of the second take are missing", strip - 1.0);
    let is_whole = !first.is_moving() && (left, top) == (0.0, 0.0) && (right - format.0).abs() < 1.0 && (low - format.1).abs() < 1.0;
    if !is_whole {
        return Some((format!("{told}: put both takes into a group that clips, and make both a little larger"), None));
    }
    let share = strip / format.0.min(format.1);
    let area = [format.0 * share, format.1 * share, format.0 * (1.0 - 2.0 * share), format.1 * (1.0 - 2.0 * share)].map(tenth);
    let camera = json!([{ "at": 0, "box": area, "size": 1, "length": 0 }]);
    Some((format!("{told}: go a little closer to both with the scene's `camera`: {camera}"), Some(camera)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_take_lies_where_its_background_does() {
        for about in [None, Some([300.0, 900.0])] {
            let base = Lie {
                rect: [100.0, 50.0, 1600.0, 900.0],
                turn: 0.0,
                about: about.unwrap_or([900.0, 500.0]),
                is_own: about.is_none(),
                window: [0.1, 0.1, 0.8, 0.8],
            };
            let (sin, cos) = 0.02f32.sin_cos();
            let shift = Shift { a: 1.03 * cos, b: 1.03 * sin, x: 7.0, y: -4.0 };
            let lie = base.with((960, 540), (640, 360), shift, [0.0, 0.0, 1.0, 1.0]);
            for p in [[200.0, 100.0], [900.0, 500.0], [1600.0, 900.0]] {
                let new = lie.pixel(p, (640, 360));
                let (old, there) = (base.pixel(p, (960, 540)), shift.apply(new));
                assert!((old[0] - there[0]).hypot(old[1] - there[1]) < 0.02, "{old:?} {there:?}");
            }
        }
    }

    #[test]
    fn a_ramp_goes_along_to_another_second() {
        let point = |at, rate| pace::Point { at, rate, ease: crate::model::Ease::None };
        let ramp = [point(1.0, 1.0), point(3.0, 0.5), point(5.0, 2.0)];
        assert_eq!(later(&ramp, 4.0), [point(5.0, 1.0), point(7.0, 0.5), point(9.0, 2.0)]);
        assert_eq!(later(&ramp, -2.0), [point(0.0, 0.75), point(1.0, 0.5), point(3.0, 2.0)]);
        assert_eq!(later(&ramp, -9.0), [point(0.0, 2.0)]);
    }

    #[test]
    fn light_is_brought_to_that_of_the_first() {
        let base = Look { contrast: 0.12, saturation: 1.07, brightness: 0.0, warmth: 0.06 };
        let colour = |i: usize| parted([(i * 37 % 200 + 25) as f32, (i * 11 % 180 + 40) as f32, (i * 23 % 190 + 30) as f32]);
        // Darker and bluer, and every tenth place has something else.
        let pairs: Vec<_> = (0..4000)
            .map(|i| {
                let [y, u, v] = colour(i);
                (if i % 10 == 0 { colour(i * 7 + 3) } else { [y, u, v] }, [y * 0.88, u * 0.88 + 0.01, v * 0.88 - 0.01])
            })
            .collect();
        let light = Light::between(&pairs, base);
        assert!(light.before > 10.0 && light.after < 1.5 && light.same > 0.85, "{} {} {}", light.before, light.after, light.same);
        let same: Vec<_> = (0..4000).map(|i| (colour(i), colour(i))).collect();
        assert!(Light::between(&same, base).written.is_none());
    }
}
