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
use super::seam::{self, Field, Moving, Shape};
use super::variant::{self, Output};
use super::Project;
use crate::effects::{self, Section};
use crate::model;
use crate::stencil;
use crate::video::{self, Media};
use crate::vision::motion::Shift;
use crate::vision::takes::{self, Take};

/// Cells along the longer side of the box, on which people and differences are kept.
const CELLS: f64 = 240.0;
/// The fewest cells between a person and a seam, and what will do before anybody is cut out, who loses their shadow and often more.
const LEAST: f32 = 3.0;
const CLOSE: f32 = 1.0;
/// How much of the people a seam may take, as the shares of both added: a finger, or the edge of a sleeve.
const NICK: f32 = 0.02;
/// The longest time between two looks at people who walk, in seconds.
const STRIDE: f64 = 0.4;
/// Takes are the same place if so much of the background looks the same, within so many levels.
const SAME: f32 = 0.6;
const LEVELS: f32 = 14.0;
/// A seam along which the takes differ by more is seen, whatever is done.
const SEEN: f32 = 20.0;
/// A difference of the light that nobody sees, in levels, and in stops.
const UNSEEN: f32 = 1.0;
const STEADY: f64 = 0.015;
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
    let (old, mut new) = (watch(&first.src, &old_media, first.from)?, watch(src, &media, from)?);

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
    let mut layers = vec![Layer { take: old, lie: base.clone(), seen: Seen::All, look, lights: Vec::new(), window: first.window }];
    for other in &judged.takes {
        let second = other.from - late(other, first);
        let media = probe(&other.src)?;
        let own = Layer {
            take: watch(&other.src, &media, second)?,
            lie: other.beside(first, &media),
            seen: other.seen(),
            look: other.look.unwrap_or(PLAIN),
            lights: other.lights.clone(),
            window: other.window,
        };
        layers.push(own);
    }
    let cells = grid.w * grid.h;
    // The second of the scene at which a moment of the takes is seen.
    let seconds: Vec<f64> =
        (0..count).map(|m| first.window.0 + pace::takes(first.speed.as_ref(), first.from, first.from + (m as f64 + 0.5) * step)).collect();
    let moments: Vec<usize> = (0..count).collect();
    let coloured = |take: &Take, lie: &Lie| -> Vec<Vec<Option<[f32; 3]>>> {
        moments.iter().map(|m| grid.each(|p| lie.colour(take, *m, p, grid.step).map(|colour| looked(colour, &look)))).collect()
    };
    let (olds, news) = (coloured(&layers[0].take, &base), coloured(&new, &lie));
    let seen_by =
        |take: &Take, lie: &Lie| -> Vec<Vec<bool>> { (0..take.looks()).map(|look| grid.each(|p| lie.is_person(take, look, p))).collect() };
    let mut people_new = seen_by(&new, &lie);

    // ---------- The light, by the background alone
    let people_first = seen_by(&layers[0].take, &base);
    let clear = |new: &[Vec<bool>], old: &[Vec<bool>]| -> Vec<Vec<bool>> {
        let far = |(new, old): (&Vec<bool>, &Vec<bool>)| {
            let near: Vec<bool> = new.iter().zip(old).map(|(new, old)| *new || *old).collect();
            seam::distances(&near, grid.w, grid.h).into_iter().map(|far| far > LEAST).collect()
        };
        new.iter().zip(old).map(far).collect()
    };
    let free = clear(&people_new, &people_first);
    let look_of: Vec<usize> = moments.iter().map(|m| new.look_at(*m)).collect();
    let light = Light::between(&olds, &news, &|m, i| f32::from(u8::from(free[look_of[m]][i])));
    if light.room < 0.02 {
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

    // ---------- Where people are, and how the takes differ
    let ways: Vec<Vec<Vec<bool>>> = layers
        .iter()
        .map(|layer| {
            let at = |second: f64| layer.shown(&grid, second);
            if layer.seen.is_moving() {
                seconds.iter().map(|second| at(*second)).collect()
            } else {
                vec![at(first.window.0)]
            }
        })
        .collect();
    let seen = |layer: usize, m: usize| &ways[layer][m.min(ways[layer].len() - 1)];
    // What the scene shows there without the new take.
    let mut below = olds;
    for (n, layer) in layers.iter().enumerate().skip(1) {
        let (take, lie) = (&layer.take, &layer.lie);
        for (m, below) in below.iter_mut().enumerate().filter(|(m, _)| seconds[*m] >= layer.window.0 && seconds[*m] <= layer.window.1) {
            let own = grid.each(|p| lie.colour(take, m, p, grid.step));
            let is_cut = matches!(layer.seen, Seen::People);
            let there = if is_cut { grid.each(|p| lie.is_person(take, take.look_at(m), p)) } else { seen(n, m).clone() };
            let gains = layer.gains(seconds[m]);
            for i in (0..cells).filter(|i| there[*i]) {
                below[i] = own[i].map(|colour| lit(looked(colour, &layer.look), gains)).or(below[i]);
            }
        }
    }
    let differ = |light: &Light| -> Vec<Vec<f32>> {
        let off = |(old, new): (&Option<[f32; 3]>, &Option<[f32; 3]>), gains| {
            old.zip(*new).map_or(0.0, |(old, new)| levels(old, lit(new, gains)))
        };
        let row = |m: &usize| below[*m].iter().zip(&news[*m]).map(|pair| off(pair, light.gains(*m))).collect::<Vec<f32>>();
        crate::vision::at_once(&moments, row)
    };
    let apart = differ(&light);
    let mut most = vec![0.0f32; cells];
    apart.iter().for_each(|own| most.iter_mut().zip(own).for_each(|(most, own)| *most = most.max(*own)));
    let mut field = Field { w: grid.w, h: grid.h, old: vec![false; cells], new: vec![false; cells], apart: over_time(&apart) };
    let old_people = |layers: &[Layer]| -> Vec<Vec<bool>> {
        let looks = layers.iter().map(|layer| layer.take.looks()).min().unwrap_or_default();
        let mut all = vec![vec![false; cells]; looks];
        for (n, layer) in layers.iter().enumerate() {
            for (look, own) in seen_by(&layer.take, &layer.lie).into_iter().take(looks).enumerate() {
                let there = seen(n, layer.take.moment(look));
                (0..cells).filter(|i| own[*i] && there[*i]).for_each(|i| all[look][i] = true);
            }
        }
        all
    };
    let mut people_old = old_people(&layers);
    people_old.iter().for_each(|own| field.old.iter_mut().zip(own).for_each(|(all, own)| *all |= own));
    people_new.iter().for_each(|own| field.new.iter_mut().zip(own).for_each(|(all, own)| *all |= own));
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
    let (is_free, is_forced) = (wish.by != By::Cutout, wish.by == By::Mask);
    let found = seam::best(&field, LEAST, false).or_else(|| seam::best(&field, CLOSE, false)).filter(|_| is_free);
    // One that nobody comes near can also move, as long as the people do not stand in each other's place at the same moment.
    let mut path: Option<Moving> = None;
    if is_free && step <= STRIDE && found.is_none_or(|seam| seam.apart > SEEN) {
        layers.iter_mut().for_each(|layer| layer.take.look_everywhere());
        new.look_everywhere();
        (people_old, people_new) = (old_people(&layers), seen_by(&new, &lie));
        let of = |all: &[bool], real: &[bool]| all.iter().zip(real).map(|(own, real)| *own && *real).collect();
        // Somebody who was seen only now counts as well.
        let whole = |all: &[Vec<bool>]| real(&(0..cells).map(|i| all.iter().any(|own| own[i])).collect::<Vec<bool>>());
        (field.old, field.new) = (whole(&people_old), whole(&people_new));
        let one = |m: usize| Field {
            w: grid.w,
            h: grid.h,
            old: of(&people_old[m], &field.old),
            new: of(&people_new[m], &field.new),
            apart: apart[m].clone(),
        };
        let all: Vec<Field> = (0..count).map(one).collect();
        path = seam::moving(&all, LEAST).or_else(|| seam::moving(&all, CLOSE)).filter(|path| path.apart <= SEEN);
    }
    let found = if path.is_some() { None } else { found };
    // Before somebody is cut out, a seam may take a finger.
    let nicked = || seam::best(&field, LEAST, true).filter(|seam| is_forced || is_free && seam.cut <= NICK && seam.apart <= SEEN);
    let found = found.or_else(|| if path.is_some() { None } else { nicked() });
    let pixels_of = |margin: f32| f64::from(margin.min(1e4)) * grid.step;
    let (mut seam, why) = match (found, &path) {
        (_, Some(path)) => {
            (None, format!("their ways cross, so it moves with them, and keeps {:.0} pixels away from everybody", pixels_of(path.margin)))
        }
        (None, None) if wish.by == By::Cutout => (None, "asked for".to_string()),
        (None, None) => (None, "the people cross or come too close for a seam between them".into()),
        (Some(seam), _) if seam.apart > SEEN && !is_forced => {
            (None, format!("the takes differ by {:.0} levels along the best seam, which would be seen", seam.apart))
        }
        (Some(seam), _) if seam.cut > 0.0 => {
            notices.push(format!("the seam goes through a person: {:.1}% of them are on the wrong side; try `cutout`", seam.cut * 50.0));
            (
                Some(seam),
                if is_forced { "asked for".into() } else { "the people nearly touch, and a cutout would lose more of them".into() },
            )
        }
        (Some(seam), _) => (Some(seam), format!("it keeps {:.0} pixels away from everybody", pixels_of(seam.margin))),
    };
    let is_cut = seam.is_none() && path.is_none();

    // Where it is seen, along the seam, the light has to fit best; elsewhere a window may have become darker.
    let along = seam.map(|seam| vec![seam.shape]).or_else(|| path.as_ref().map(|path| path.shapes.clone()));
    let near: Option<Vec<f32>> = along.map(|shapes| {
        let far = |i: usize| {
            shapes.iter().map(|shape| shape.away([(i % grid.w) as f32 + 0.5, (i / grid.w) as f32 + 0.5])).fold(f32::MAX, f32::min)
        };
        (0..cells).map(|i| 1.0 / (1.0 + (far(i) / 8.0).powi(2))).collect()
    });
    let light = match near.as_deref() {
        Some(near) if light.room >= 0.02 => {
            let free = clear(&people_new, &people_old);
            Light::between(&below, &news, &|m, i| if free[new.look_at(m)][i] { near[i] } else { 0.0 })
        }
        _ => light,
    };
    let apart = differ(&light);
    field.apart = over_time(&apart);
    seam = seam.map(|seam| seam.seen_in(&field));
    if light.after > 4.0 {
        notices.push(format!("the light of the takes still differs by up to {:.0} levels, which cannot be corrected: lock exposure and white balance while filming", light.after));
    }
    let margin = seam.map(|seam| seam.margin).or(path.as_ref().map(|path| path.margin));
    let feather = margin.map_or(0.0, |margin| (f64::from(margin) * grid.step * 1.2).min(first.rect.w as f64 * 0.04).max(4.0).round());
    if let Some(seam) = seam.filter(|seam| seam.apart > 6.0 || seam.worst.0 > 14.0) {
        let [x, y] = grid.place(seam.worst.1);
        notices.push(format!(
            "at the seam near x {x:.0}, y {y:.0} the takes differ by {:.0} levels, such as by a shadow or a reflection that ends there: look at it",
            seam.worst.0
        ));
    }
    let cutout = is_cut.then(|| {
        let is_new = |look: usize, i: usize| {
            let m = new.moment(look);
            let pair = below[m][i].zip(news[m][i]).map(|(old, new)| (old, lit(new, light.gains(m))));
            apart[m][i] > 24.0 && pair.is_some_and(|(old, new)| !is_shaded(old, new))
        };
        let hips = |look: usize| -> Vec<[f32; 2]> {
            let share = |hip: &[f32; 2]| [0, 1].map(|i| (f64::from(hip[i]) + 0.5) / [new.size().0, new.size().1][i] as f64);
            new.hips(look).iter().map(|hip| grid.cell(lie.at(share(hip)))).collect()
        };
        let (cutout, told) =
            cutout(&grid, &lie, (&people_old, &people_new), (is_new, hips), |look| from + (new.moment(look) as f64 + 0.5) * step);
        notices.extend(told);
        cutout
    });

    // ---------- The element, with a place for every format
    let mut places: BTreeMap<String, (Lie, First, (f64, f64))> = BTreeMap::new();
    let mut order = Vec::new();
    for output in variant::outputs(&p.script)? {
        if places.contains_key(&output.format) {
            continue;
        }
        if let Some(base) = scene_of(p, &output, wish).ok().flatten() {
            order.push(output.format.clone());
            places.insert(output.format.clone(), (lie_in(&base.first), base.first, base.format));
        }
    }
    let varied = |value: &dyn Fn(&Lie, Rect) -> Value| {
        let all: Vec<(String, Value)> =
            order.iter().map(|format| (format.clone(), value(&places[format].0, places[format].1.parent))).collect();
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
    put("look", first.raw["look"].clone());
    let shown = seam.map(|seam| seam.shape).or_else(|| path.as_ref().map(|path| path.shapes[0]));
    if let Some(shape) = shown {
        put("mask", varied(&|other, _| mask(shape, &grid, &lie, other, feather)));
    }
    put("cutout", cutout.clone().unwrap_or_default());
    for key in ["opacity", "scale", "radius", "blend", "motion_blur"] {
        put(key, first.own[key].clone());
    }
    // The light comes first, so that what the first take gets for its look does the same to both.
    let theirs = first.effects();
    if theirs.is_none() {
        notices.push(format!(
            "the effects of \"{}\" are not on the second take: put both into a group, and the effects on that",
            first.anchor
        ));
    }
    // Nothing of the first take may have the same id.
    let is_taken =
        |id: &str| ["effects", "motion"].iter().any(|list| first.own[*list].as_array().into_iter().flatten().any(|own| own["id"] == id));
    let free = |word: &str| {
        (1..)
            .map(|n| if n == 1 { word.to_string() } else { format!("{word}-{n}") })
            .find(|id| !is_taken(id))
            .expect("there is always a next number")
    };
    let (shine, balance, way) = (free("light"), free("balance"), free("seam"));
    let mut effects = light.effects(&shine, &balance);
    effects.extend(theirs.unwrap_or_default().as_array().cloned().unwrap_or_default());
    put("effects", if effects.is_empty() { Value::Null } else { json!(effects) });
    // Times count from where the element begins, which can be before the scene.
    let times: Vec<f64> = seconds.iter().map(|second| rounded(second - first.begins)).collect();
    let motion = varied(&|other, _| {
        let mut all = first.motion().as_array().cloned().unwrap_or_default();
        all.extend(light.motion(&shine, &times));
        if let Some(path) = &path {
            let ends = [first.window.0, first.window.1].map(|second| rounded(second - first.begins));
            let times: Vec<f64> = std::iter::once(ends[0]).chain(times.iter().copied()).chain([ends[1]]).collect();
            all.push(led(&way, &path.shapes, &times, |shape| mask(shape, &grid, &lie, other, feather)));
        }
        if all.is_empty() {
            Value::Null
        } else {
            json!(all)
        }
    });
    put("motion", motion);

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
    // Every format shows another part of the picture, with other edges.
    let mut boxes = Vec::new();
    for name in &order {
        let (other, own, format) = &places[name];
        let there = |p: [f64; 2]| lie.at(other.share(p));
        let words = if order.len() > 1 { format!("in the format \"{name}\" ") } else { String::new() };
        let is_seen = |p: [f64; 2]| shown.is_some_and(|shape| shape.shows(grid.cell(there(p))));
        notices.extend(beyond(own, other, is_seen, *format).map(|told| format!("{words}{told}")));
        let is_person = |p: [f64; 2]| {
            let [x, y] = grid.cell(there(p));
            x >= 0.0 && y >= 0.0 && x < grid.w as f32 && y < grid.h as f32 && field.new[y as usize * grid.w + x as usize]
        };
        let edge = missing_edge(own, other, &Grid::over(own, *format), is_person, *format);
        boxes.push(edge.as_ref().map(|(_, area)| *area));
        notices.extend(edge.map(|(told, _)| format!("{words}{told}")));
    }
    let closer = boxes.iter().flatten().all(Option::is_some) && boxes.iter().any(Option::is_some);
    let closer = closer.then(|| {
        let whole = |name: &String| [0.0, 0.0, places[name].2 .0, places[name].2 .1];
        let all = order.iter().zip(&boxes).map(|(name, area)| (name.clone(), json!(area.flatten().unwrap_or_else(|| whole(name)))));
        let areas: Map<String, Value> = all.collect();
        let area = if areas.len() == 1 { areas[&order[0]].clone() } else { Value::Object(areas) };
        json!([{ "at": 0, "box": area, "size": 1, "length": 0 }])
    });
    if let Some(camera) = &closer {
        notices.push(format!("go a little closer to both with the scene's `camera`, and no edge is missing: {camera}"));
    }
    let nth = judged.takes.len() + 2;
    let told = json!({
        "id": id, "path": format!("{list}/{id}"), "take": nth, "src": src, "in": from,
        "shift": { "x": tenth(centre_way(&lie, &base)[0]), "y": tenth(centre_way(&lie, &base)[1]), "most": tenth(if is_moved { away * pixels } else { 0.0 }),
            "rotation": rounded(lie.turn), "scale": rounded(lie.rect[2] / base.rect[2]) },
        "fit": { "sure": hundredth(f64::from(sure)), "background": hundredth(f64::from(light.same)) },
        "by": match shown { None => "cutout", Some(Shape::Line { .. }) => "line", Some(_) => "rectangle" }, "why": why,
        "seam": margin.map(|margin| json!({ "margin": pixels_of(margin).round(), "feather": feather, "moves": path.is_some(),
            "difference": tenth(f64::from(seam.map_or_else(|| path.as_ref().map_or(0.0, |path| path.apart), |seam| seam.apart))),
            "worst": seam.map(|seam| tenth(f64::from(seam.worst.0))) })),
        "light": { "difference": tenth(f64::from(light.before)), "left": tenth(f64::from(light.after)), "corrected": light.is_written, "changes": light.is_changing() },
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
    /// Where its motion counts from, which can be before the scene.
    begins: f64,
    src: String,
    from: f64,
    speed: Option<Speed>,
    focus: Focus,
    look: Option<Look>,
    /// Its effects that change the light, as `clone` writes them.
    lights: Vec<model::Effect>,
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
        begins: moves.window.0,
        src: element.src.clone().unwrap_or_default(),
        from: element.r#in.unwrap_or_default(),
        speed: element.speed.clone(),
        focus: element.focus.clone().unwrap_or_default(),
        look: element.look.or(script.look),
        lights: element
            .effects
            .iter()
            .filter(|effect| effect.on && ["exposure", "white-balance"].contains(&effect.kind.as_str()))
            .map(|effect| {
                let changes = moves.changes.iter().filter(|(id, _)| *id == effect.id).map(|(_, change)| change.clone()).collect();
                let during = moves.during.iter().find(|(id, _)| *id == effect.id).map(|(_, during)| *during);
                model::Effect { kind: effect.kind.clone(), values: effect.values.clone(), changes, during }
            })
            .collect(),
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
        begins: start,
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
                let stencil = stencil.clone();
                let is_moving = !stencil.how.changes.is_empty();
                Seen::In(
                    Box::new(move |t| {
                        let placed = stencil::Placed::of(&stencil, own, t);
                        (placed.path(own, own), placed.is_inverted())
                    }),
                    is_moving,
                )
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

    /// The place in the film at which a place of the picture is seen.
    fn at(&self, share: [f64; 2]) -> [f64; 2] {
        self.outside([0, 1].map(|i| self.rect[i] + (share[i] - self.window[i]) / self.window[i + 2] * self.rect[i + 2]))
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

    fn cell(&self, [x, y]: [f64; 2]) -> [f32; 2] {
        [((x - self.x) / self.step) as f32, ((y - self.y) / self.step) as f32]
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
    /// In this outline, or outside of it, at a second of the scene; and whether that changes.
    In(Box<dyn Fn(f64) -> (Outline, bool) + Sync>, bool),
    People,
}

impl Seen {
    fn is_moving(&self) -> bool {
        matches!(self, Seen::In(_, true))
    }
}

struct Layer {
    take: Take,
    lie: Lie,
    seen: Seen,
    look: Look,
    lights: Vec<model::Effect>,
    window: (f64, f64),
}

impl Layer {
    /// The cells of the grid that show it at a second of the scene.
    fn shown(&self, grid: &Grid, second: f64) -> Vec<bool> {
        let all = grid.w * grid.h;
        let Seen::In(outline, _) = &self.seen else { return vec![true; all] };
        let (outline, is_inverted) = outline(second);
        let is_in = |i: usize| {
            let [x, y] = self.lie.inside(grid.middle(i));
            outline.contains(Point::new(x as f32, y as f32)) != is_inverted
        };
        (0..all).map(is_in).collect()
    }

    /// What its own light does to red, green and blue at a second of the scene.
    fn gains(&self, second: f64) -> [f32; 3] {
        let mut all = [1.0; 3];
        for effect in &self.lights {
            let Some(spec) = effects::named(&effect.kind) else { continue };
            let given = effect.values_at(spec.params, second);
            let own = match effect.kind.as_str() {
                "exposure" => [given.n("stops").exp2(); 3],
                _ => effects::daylight_gains(given.n("temperature"), given.n("tint")),
            };
            let weight = effect.weight(second);
            (0..3).for_each(|c| all[c] *= 1.0 + (own[c] - 1.0) * weight);
        }
        all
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

/// A colour under other light, as the effects `exposure` and `white-balance` do it.
fn lit([y, u, v]: [f32; 3], gains: [f32; 3]) -> [f32; 3] {
    if gains == [1.0; 3] {
        return [y, u, v];
    }
    let (r, b) = (y + 1.5748 * v, y + 1.8556 * u);
    let g = (y - 0.2126 * r - 0.0722 * b) / 0.7152;
    let [r, g, b] = [(r, gains[0]), (g, gains[1]), (b, gains[2])].map(|(x, gain)| effects::lit(x.clamp(0.0, 1.0), gain, false).min(1.0));
    parted([b * 255.0, g * 255.0, r * 255.0])
}

/// The value below which half of the weight lies.
fn middle_of(mut all: Vec<(f32, f32)>) -> Option<f32> {
    all.retain(|(value, weight)| *weight > 0.0 && value.is_finite());
    all.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let half = all.iter().map(|(_, weight)| f64::from(*weight)).sum::<f64>() / 2.0;
    let mut sum = 0.0;
    all.iter()
        .find(|(_, weight)| {
            sum += f64::from(*weight);
            sum >= half
        })
        .map(|(value, _)| *value)
}

/// Whether a place is only darker, as in a shadow: all colours by the same share, and not nearly black.
fn is_shaded(old: [f32; 3], new: [f32; 3]) -> bool {
    let share = |c: usize| {
        let of = |[y, u, v]: [f32; 3]| {
            let (r, b) = (y + 1.5748 * v, y + 1.8556 * u);
            [r, (y - 0.2126 * r - 0.0722 * b) / 0.7152, b][c]
        };
        of(new) / of(old).max(0.02)
    };
    let all = [share(0), share(1), share(2)];
    let (least, most) = all.iter().fold((f32::MAX, f32::MIN), |(a, b), share| (a.min(*share), b.max(*share)));
    least > 0.35 && most < 0.98 && most - least < 0.1
}

/// How the light of the second take differs, and what corrects it: more or less light, which can change with every moment as clouds
/// and cameras change it, and a white balance for all of it. Both do to a picture what the camera did, so they fit every wall.
struct Light {
    /// For every moment of the takes.
    stops: Vec<f64>,
    temperature: f64,
    tint: f64,
    is_written: bool,
    /// The share of the background that looks the same afterwards, and how much of the picture that is.
    same: f32,
    room: f32,
    /// How far the light is off where it is worst, in levels, before and after.
    before: f32,
    after: f32,
}

impl Light {
    /// Between what is seen at the same places and moments. `weigh` says how much a cell counts, which is nothing where people are.
    /// What differs for another reason, such as a shadow, has no say, because it is the middle one of all answers that counts.
    fn between(olds: &[Vec<Option<[f32; 3]>>], news: &[Vec<Option<[f32; 3]>>], weigh: &(dyn Fn(usize, usize) -> f32 + Sync)) -> Light {
        type Cell = (f32, [f32; 3], [f32; 3]);
        let moments: Vec<usize> = (0..olds.len()).collect();
        let cells = |m: usize| -> Vec<Cell> {
            let all = olds[m].iter().zip(&news[m]).enumerate();
            all.filter_map(|(i, (old, new))| Some((weigh(m, i), (*old)?, (*new)?))).filter(|(weight, ..)| *weight > 0.0).collect()
        };
        let all: Vec<Vec<Cell>> = crate::vision::at_once(&moments, |m| cells(*m));
        let count: usize = all.iter().map(Vec::len).sum();
        let room = count as f32 / olds.iter().map(Vec::len).sum::<usize>().max(1) as f32;
        let none = |same: f32, before: f32| Light {
            stops: vec![0.0; olds.len()],
            temperature: 0.0,
            tint: 0.0,
            is_written: false,
            same,
            room,
            before,
            after: before,
        };
        // As light, and only what is neither cut off at white nor lost in the dark.
        let light = |colour: [f32; 3]| -> Option<[f32; 3]> {
            let [y, u, v] = colour;
            let (r, b) = (y + 1.5748 * v, y + 1.8556 * u);
            let all = [r, (y - 0.2126 * r - 0.0722 * b) / 0.7152, b];
            all.iter().all(|x| (0.06..0.97).contains(x)).then(|| all.map(effects::to_light))
        };
        let luma = |[r, g, b]: [f32; 3]| 0.2126 * r + 0.7152 * g + 0.0722 * b;
        // Of a long take every so many-th cell will do.
        let some = (count / 200_000).max(1);
        let clear: Vec<(f32, [f32; 3], [f32; 3])> = all
            .iter()
            .flatten()
            .step_by(some)
            .filter_map(|(weight, old, new)| Some((weight * new[0], light(*old)?, light(*new)?)))
            .collect();
        let ratio = |a: usize, b: usize| {
            middle_of(clear.iter().map(|(weight, old, new)| ((old[a] / new[a] / (old[b] / new[b])).ln(), *weight)).collect())
        };
        // How far each moment is off, as the middle one of all differences: a mean would count a shadow too.
        let off = |gains: &(dyn Fn(usize) -> [f32; 3] + Sync)| {
            let one = |m: &usize| {
                let pairs: Vec<_> = all[*m]
                    .iter()
                    .step_by((all[*m].len() / 8000).max(1))
                    .map(|(weight, old, new)| (*weight, *old, lit(*new, gains(*m))))
                    .collect();
                let part = |c: usize| {
                    middle_of(pairs.iter().map(|(weight, old, new)| (new[c] - old[c], *weight)).collect()).unwrap_or(0.0).abs() * 255.0
                };
                (0..3).map(part).fold(0.0, f32::max)
            };
            crate::vision::at_once(&moments, one).into_iter().fold(0.0, f32::max)
        };
        let same = |gains: &(dyn Fn(usize) -> [f32; 3] + Sync)| {
            let (mut same, mut whole) = (0.0, 0.0f64);
            for (m, cells) in all.iter().enumerate() {
                let gains = gains(m);
                for (weight, old, new) in cells.iter().step_by(some) {
                    whole += f64::from(*weight);
                    same += if levels(*old, lit(*new, gains)) < LEVELS { f64::from(*weight) } else { 0.0 };
                }
            }
            (same / whole.max(1e-9)) as f32
        };
        let still = |_: usize| [1.0; 3];
        let before = off(&still);
        let (Some(warmer), Some(greener)) = (ratio(0, 2), ratio(1, 0)) else { return none(same(&still), before) };
        if clear.len() < 100 {
            return none(same(&still), before);
        }

        // The temperature by red against blue, which the tint does not change, and then the tint by what is missing in green.
        let (mut low, mut high) = (-1.0f32, 1.0f32);
        let balance = |temperature: f32| effects::daylight_gains(temperature, 0.0);
        for _ in 0..24 {
            let middle = (low + high) / 2.0;
            let [r, _, b] = balance(middle);
            if (r / b).ln() < warmer {
                low = middle
            } else {
                high = middle
            }
        }
        let temperature = rounded(f64::from(low + high) / 2.0);
        let [r, g, _] = balance(temperature as f32);
        let tint = rounded(f64::from((-2.0 * (greener - (g / r).ln()) / std::f32::consts::LN_2).clamp(-1.0, 1.0)));
        let gains = effects::daylight_gains(temperature as f32, tint as f32);
        let more = |cells: &mut dyn Iterator<Item = &Cell>| {
            let of = |(weight, old, new): &Cell| {
                let (old, new) = (light(*old)?, light(*new)?);
                Some(((luma(old) / luma([new[0] * gains[0], new[1] * gains[1], new[2] * gains[2]])).log2(), weight * luma(new)))
            };
            middle_of(cells.filter_map(of).collect())
        };
        let whole = more(&mut all.iter().flatten().step_by(some)).unwrap_or(0.0);
        let one = |m: &usize| more(&mut all[*m].iter()).unwrap_or(whole);
        let mut stops: Vec<f64> =
            crate::vision::at_once(&moments, one).into_iter().map(|stops| f64::from(stops.clamp(-10.0, 10.0))).collect();
        let (least, most) = stops.iter().fold((f64::MAX, f64::MIN), |(a, b), stops| (a.min(*stops), b.max(*stops)));
        if most - least < 2.0 * STEADY {
            stops.fill(f64::from(whole));
        }
        stops.iter_mut().for_each(|stops| *stops = rounded(*stops));
        let gained = |m: usize| gains.map(|gain| gain * (stops[m] as f32).exp2());
        let after = off(&gained);
        if before < UNSEEN || after > before * 0.8 {
            return none(same(&still), before);
        }
        Light { same: same(&gained), room, before, after, is_written: true, temperature, tint, stops }
    }

    fn gains(&self, moment: usize) -> [f32; 3] {
        if !self.is_written {
            return [1.0; 3];
        }
        effects::daylight_gains(self.temperature as f32, self.tint as f32).map(|gain| gain * (self.stops[moment] as f32).exp2())
    }

    fn is_changing(&self) -> bool {
        self.stops.windows(2).any(|two| two[0] != two[1])
    }

    /// With these ids.
    fn effects(&self, light: &str, balance: &str) -> Vec<Value> {
        let mut all = Vec::new();
        if self.is_written && (self.is_changing() || self.stops[0].abs() >= STEADY / 2.0) {
            all.push(json!({ "id": light, "kind": "exposure", "stops": self.stops[0], "soft": false }));
        }
        if self.is_written && self.temperature.abs().max(self.tint.abs()) >= 0.01 {
            all.push(json!({ "id": balance, "kind": "white-balance", "temperature": self.temperature, "tint": self.tint }));
        }
        all
    }

    /// `times` are those of the moments, from where the element begins.
    fn motion(&self, id: &str, times: &[f64]) -> Option<Value> {
        // The first and the last moment are half a step away from the ends, and the light goes on until there.
        let mut points: Vec<[f64; 2]> = times.iter().zip(&self.stops).map(|(time, stops)| [*time, *stops]).collect();
        if let [a, b, .., c, d] = points[..] {
            let on = |from: [f64; 2], to: [f64; 2]| [0, 1].map(|i| rounded(to[i] + (to[i] - from[i]) / 2.0));
            points.insert(0, on(b, a));
            points.push(on(c, d));
        }
        let keys: Vec<Value> = fewest(&points, STEADY / 2.0).into_iter().map(|i| json!([points[i][0], points[i][1], "none"])).collect();
        self.is_changing().then(|| json!({ "id": id, "tracks": { format!("{id}.stops"): keys } }))
    }
}

/// The points of a line that are needed so that none of the others is off by more than `most`.
fn fewest<const N: usize>(points: &[[f64; N]], most: f64) -> Vec<usize> {
    let mut kept = vec![0, points.len() - 1];
    let mut parts = vec![(0, points.len() - 1)];
    while let Some((start, end)) = parts.pop() {
        let (a, b) = (points[start], points[end]);
        let off = |i: &usize| {
            let share = (points[*i][0] - a[0]) / (b[0] - a[0]).max(1e-9);
            (1..N).map(|n| (points[*i][n] - a[n] - share * (b[n] - a[n])).abs()).fold(0.0, f64::max)
        };
        if let Some(far) = (start + 1..end).max_by(|i, j| off(i).total_cmp(&off(j))).filter(|i| off(i) > most) {
            kept.push(far);
            parts.extend([(start, far), (far, end)]);
        }
    }
    kept.sort_unstable();
    kept.dedup();
    kept
}

/// How different two takes are in every cell, over all moments. Somebody who crosses a place for one moment counts too, although the
/// mean over a long take hardly shows them.
fn over_time(apart: &[Vec<f32>]) -> Vec<f32> {
    let cells = apart.first().map_or(0, Vec::len);
    let one = |i: usize| {
        let (sum, most) = apart.iter().fold((0.0, 0.0f32), |(sum, most), own| (sum + own[i] * own[i], most.max(own[i])));
        (sum / apart.len() as f32).sqrt().max(most * 0.35)
    };
    (0..cells).map(one).collect()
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

/// The way of a line, as an entry of motion with as few keyframes as it needs.
fn led(id: &str, shapes: &[Shape], times: &[f64], mask: impl Fn(Shape) -> Value) -> Value {
    let points: Vec<[f64; 3]> = shapes
        .iter()
        .zip(times)
        .map(|(shape, time)| {
            let mask = mask(*shape);
            [*time, mask["x"].as_f64().unwrap_or(0.5), mask["y"].as_f64().unwrap_or(0.5)]
        })
        .collect();
    let keys = fewest(&points, 0.002);
    let track = |n: usize| keys.iter().map(|i| json!([points[*i][0], points[*i][n], "none"])).collect::<Vec<_>>();
    json!({ "id": id, "tracks": { "mask.x": track(1), "mask.y": track(2) } })
}

/// Who of the new take is cut out, and what to look at then. The only person is found by their face. If there are more, or if that
/// misses a part of them, the box says who it is. It does so for everybody whose legs are seen, because what is found by a face ends at
/// the hips, which are at `hips` in every look. `is_new` tells what the second take has at a place that is neither
/// in the first nor a shadow.
fn cutout(
    grid: &Grid,
    lie: &Lie,
    (old, new): (&[Vec<bool>], &[Vec<bool>]),
    (is_new, hips): (impl Fn(usize, usize) -> bool, impl Fn(usize) -> Vec<[f32; 2]>),
    second: impl Fn(usize) -> f64,
) -> (Value, Vec<String>) {
    struct Part {
        look: usize,
        cells: Vec<usize>,
        /// The first and last column.
        ends: (usize, usize),
    }
    let mut all: Vec<(Part, f32)> = Vec::new();
    let (mut most, mut missed, mut whole, mut close) = (0, 0, 0, Vec::new());
    for (look, (old, new)) in old.iter().zip(new).enumerate() {
        let field = Field { w: grid.w, h: grid.h, old: old.clone(), new: new.clone(), apart: vec![0.0; new.len()] };
        let is_close = new.contains(&true) && seam::best(&field, CLOSE, false).is_none();
        if is_close {
            close.push(second(look));
        }
        // What the networks missed of the old one, such as their legs, is the old one's.
        let added: Vec<bool> = (0..new.len()).map(|i| is_new(look, i)).collect();
        let (theirs, body) = seam::divided(&added, old, new, grid.w);
        let (from_old, from_new) = (seam::distances(&theirs, grid.w, grid.h), seam::distances(new, grid.w, grid.h));
        let mut parts: Vec<Part> = Vec::new();
        for cells in seam::parts(&body, grid.w).into_iter().filter(|cells| cells.len() >= 12) {
            let columns = cells.iter().map(|i| i % grid.w);
            let ends = columns.fold((usize::MAX, 0), |(low, high), x| (low.min(x), high.max(x + 1)));
            // Legs below a railing belong to who stands behind it.
            let is_over = |part: &Part| {
                let both = part.ends.1.min(ends.1) as f32 - part.ends.0.max(ends.0) as f32;
                both > 0.5 * (part.ends.1 - part.ends.0).min(ends.1 - ends.0) as f32
            };
            match parts.iter_mut().find(|part| is_over(part)) {
                Some(part) => {
                    part.ends = (part.ends.0.min(ends.0), part.ends.1.max(ends.1));
                    part.cells.extend(cells);
                }
                None => parts.push(Part { look, cells, ends }),
            }
        }
        // Things that were moved are none of them.
        parts.retain(|part| part.cells.iter().filter(|i| new[**i]).count() >= 12);
        most = most.max(parts.len());
        for part in parts {
            let count = |is: &dyn Fn(usize) -> bool| part.cells.iter().filter(|i| is(**i)).count();
            let own = count(&|i| added[i]) as f32;
            whole += part.cells.len();
            missed += count(&|i| from_new[i] > 2.0);
            // Best is all of them, and nobody else near.
            let room = part.cells.iter().map(|i| from_old[*i]).fold(f32::MAX, f32::min);
            let worth = own * own / part.cells.len() as f32 * if is_close { 0.01 } else { 0.1 + (room / 12.0).min(1.0) };
            all.push((part, worth));
        }
    }
    let mut told =
        vec!["a cutout does not take the shadow of the person along; look at their feet and at the edge of the hair".to_string()];
    if let (Some(start), Some(end)) = (close.first(), close.last().filter(|_| close.len() < new.len())) {
        told.push(format!("they are too close to each other between {start:.1} s and {end:.1} s of the file: a seam, with their shadows, needs seconds without that"));
    }
    let best = all.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|(part, _)| part);
    let has_legs = |part: &Part| {
        let low = part.cells.iter().map(|i| i / grid.w).max().unwrap_or_default() as f32;
        let is_own = |hip: &[f32; 2]| (part.ends.0 as f32..part.ends.1 as f32).contains(&hip[0]);
        hips(part.look).iter().any(|hip| is_own(hip) && low > hip[1] + LEAST)
    };
    let Some(best) = best.filter(|best| most > 1 || missed as f32 > 0.1 * whole as f32 || has_legs(best)) else {
        return (json!("person"), told);
    };
    // Without single cells at its edges, such as the end of a shadow.
    let ends = |of: &dyn Fn(usize) -> usize, count: usize| {
        let mut sums = vec![0; count];
        best.cells.iter().for_each(|i| sums[of(*i)] += 1);
        let is_there = |n: &usize| sums[*n] >= 3;
        ((0..count).find(is_there).unwrap_or(0) as f32, (0..count).rfind(is_there).map_or(count, |n| n + 1) as f32)
    };
    let ((left, right), (top, low)) = (ends(&|i| i % grid.w, grid.w), ends(&|i| i / grid.w, grid.h));
    let share = |n: f64| rounded(n.clamp(0.0, 1.0));
    let (a, b) = (lie.share(grid.place([left, top])).map(share), lie.share(grid.place([right, low])).map(share));
    let area = [a[0], a[1], rounded(b[0] - a[0]), rounded(b[1] - a[1])];
    (json!({ "on": { "box": area, "at": rounded(second(best.look)) } }), told)
}

/// The second take reaches beyond the box of the first where it was moved, and is seen there if the box is smaller than the film.
fn beyond(first: &First, lie: &Lie, is_seen: impl Fn([f64; 2]) -> bool, format: (f64, f64)) -> Option<String> {
    let Rect { x, y, w, h } = first.rect;
    let [left, top, right, low] = [x, y, x + w, y + h].map(f64::from);
    let mut most = 0.0f64;
    for step in 0..=40 {
        let share = f64::from(step) / 40.0;
        let [x, y, w, h] = lie.rect;
        for p in [[x + w * share, y], [x + w * share, y + h], [x, y + h * share], [x + w, y + h * share]].map(|p| lie.outside(p)) {
            let far = (left - p[0]).max(p[0] - right).max(top - p[1]).max(p[1] - low);
            if p[0] > 0.0 && p[1] > 0.0 && p[0] < format.0 && p[1] < format.1 && is_seen(p) {
                most = most.max(far);
            }
        }
    }
    let told = || {
        format!("the second take reaches up to {:.0} pixels beyond the box of \"{}\": put both into a group with `clip` and the size of that box", most.round().max(1.0), first.anchor)
    };
    (most > 0.7).then(told)
}

/// Where the second take was moved, a strip of its box is empty and shows the first one. That is seen only on a person who reaches
/// the edge there. With it comes the part of the film that has no such strip.
fn missing_edge(
    first: &First,
    lie: &Lie,
    grid: &Grid,
    is_person: impl Fn([f64; 2]) -> bool,
    format: (f64, f64),
) -> Option<(String, Option<[f64; 4]>)> {
    let [x, y, w, h] = lie.rect;
    let corners = [[x, y], [x + w, y], [x, y + h], [x + w, y + h]].map(|corner| lie.outside(corner));
    let (left, top) = (grid.x, grid.y);
    let (right, low) = (left + grid.w as f64 * grid.step, top + grid.h as f64 * grid.step);
    let near = |is_there: &dyn Fn(usize, usize) -> bool| {
        (0..grid.w * grid.h).any(|i| is_there(i % grid.w, i / grid.w) && is_person(grid.middle(i)))
    };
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
    Some((told, Some(area)))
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
        let colour = |i: usize| parted([(i * 37 % 120 + 95) as f32, (i * 11 % 110 + 100) as f32, (i * 23 % 100 + 110) as f32]);
        let base = Look { contrast: 0.12, saturation: 1.07, brightness: 0.0, warmth: 0.06 };
        // Darker, bluer and greener, less so with every moment, and every tenth place has something else.
        let filmed = |m: usize, i: usize| lit(colour(i), [0.62, 0.68, 0.71].map(|gain| gain + 0.02 * m as f32));
        let olds: Vec<Vec<_>> = (0..9)
            .map(|_| (0..4000).map(|i| Some(looked(if i % 10 == 0 { colour(i * 7 + 3) } else { colour(i) }, &base))).collect())
            .collect();
        let news: Vec<Vec<_>> = (0..9).map(|m| (0..4000).map(|i| Some(looked(filmed(m, i), &base))).collect()).collect();
        let light = Light::between(&olds, &news, &|_, _| 1.0);
        assert!(light.before > 20.0 && light.after < 2.0 && light.same > 0.85, "{} {} {}", light.before, light.after, light.same);
        assert!(light.is_changing() && light.stops[0] - light.stops[8] > 0.2, "{:?}", light.stops);
        let effects = light.effects("light", "balance");
        assert!(light.temperature > 0.02 && effects.len() == 2, "{effects:?}");
        // As evenly as it goes, two keyframes will do.
        let times: Vec<f64> = (0..9).map(f64::from).collect();
        assert!(light.motion("light", &times).unwrap()["tracks"]["light.stops"].as_array().unwrap().len() <= 4);
        assert!(Light::between(&olds, &olds, &|_, _| 1.0).effects("light", "balance").is_empty());
    }
}
