//! What `render::validate` refuses.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::Result;
use skia_safe::Path as SkPath;

use crate::color;
use crate::draw::{load_face, load_image, load_svg, LARGEST};
use crate::effects;
use crate::model::{During, Fill, Film, Font, Node, Part, Reel, Scene, Shadow, Shape, Stencil, Stroke};
use crate::passage;
use crate::stencil;
use crate::video::{self, Matrix, Media};

struct Check<'a> {
    fonts: &'a BTreeMap<String, Font>,
    base: &'a Path,
    found: Vec<String>,
    /// Sources already loaded, each as the kind it is used as.
    seen: BTreeSet<(&'static str, &'a str)>,
    reels: BTreeMap<&'a str, Result<Media, String>>,
    fps: f64,
}

impl<'a> Check<'a> {
    fn colour(&mut self, at: &str, text: &str) {
        if let Err(e) = color::parse(text) {
            self.found.push(format!("{at}: {e}"));
        }
    }

    fn fill(&mut self, at: &str, fill: &Fill, node: &Node) {
        let linear = match fill {
            Fill::Solid(colour) => return self.colour(at, colour),
            Fill::Linear { linear } => linear,
        };
        // Without a box the gradient line is a point, and one stop colours everything.
        if node.w == 0.0 || node.h == 0.0 {
            self.found.push(format!("{at}: a gradient needs a node with width and height above 0 (w {}, h {})", node.w, node.h));
        }
        if !linear.angle.is_finite() {
            self.found.push(format!("{at}: gradient angle {} is out of range", linear.angle));
        }
        if linear.stops.len() < 2 {
            self.found.push(format!("{at}: a gradient needs at least two stops"));
        }
        let mut last = 0.0;
        let ordered = linear.stops.iter().all(|&(stop, _)| (std::mem::replace(&mut last, stop)..=1.0).contains(&stop));
        if !ordered {
            self.found.push(format!("{at}: gradient stops must be in order, from 0 to 1"));
        }
        linear.stops.iter().for_each(|(_, c)| self.colour(at, c));
    }

    fn outline(&mut self, at: &str, line: Option<&Stroke>) {
        let Some(line) = line else { return };
        self.colour(at, &line.color);
        if !(0.0..=200.0).contains(&line.width) {
            self.found.push(format!("{at}: line width {} must be from 0 to 200", line.width));
        }
    }

    fn view(&mut self, at: &str, view: Option<(f32, f32)>) {
        if view.is_some_and(|(w, h)| !(w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite())) {
            self.found.push(format!("{at}: `view` needs a width and a height above 0"));
        }
    }

    fn shadow(&mut self, at: &str, shadow: &Shadow) {
        self.colour(at, &shadow.color);
        if !(0.0..=LARGEST).contains(&shadow.blur) || !(-LARGEST..=LARGEST).contains(&shadow.dy) {
            self.found.push(format!("{at}: shadow blur {} or offset {} is out of range", shadow.blur, shadow.dy));
        }
    }

    fn source(&mut self, at: &str, kind: &'static str, src: &'a str, load: fn(&Path, &str) -> Result<()>) {
        if self.seen.insert((kind, src)) {
            if let Err(e) = load(self.base, src) {
                self.found.push(format!("{at}: {e:#}"));
            }
        }
    }

    fn node(&mut self, at: &str, node: &'a Node) {
        self.alone(at, node);
        match &node.shape {
            Shape::Image { src, .. } => self.source(at, "image", src, |base, src| load_image(base, src).map(drop)),
            Shape::Svg { src } => self.source(at, "svg", src, |base, src| load_svg(base, src).map(drop)),
            Shape::Video(reel) => self.reel(at, reel),
            _ => {}
        }
        node.inside().for_each(|inner| self.node(at, inner));
    }

    fn reel(&mut self, at: &str, reel: &'a Reel) {
        let media =
            match self.reels.entry(&reel.src).or_insert_with(|| video::probe(&self.base.join(&reel.src)).map_err(|e| format!("{e:#}"))) {
                Ok(media) => media,
                Err(e) => return self.found.push(format!("{at}: video `{}`: {e}", reel.src)),
            };
        let frames = reel.first.saturating_add(reel.frames(self.fps));
        if (media.w, media.h) != reel.size || media.w == 0 {
            self.found
                .push(format!("{at}: video `{}` is {}x{}, the film declares {}x{}", reel.src, media.w, media.h, reel.size.0, reel.size.1));
        } else if !media.constant_fps || (media.fps - self.fps).abs() > self.fps * 1e-3 {
            self.found.push(format!("{at}: video `{}` runs at {:.3} fps, the film at {} fps", reel.src, media.fps, self.fps));
        } else if media.frames < frames {
            self.found.push(format!("{at}: video `{}` has {} frames, but frames up to {frames} are shown", reel.src, media.frames));
        }
    }

    /// The node without its children and without the file it shows.
    fn alone(&mut self, at: &str, node: &Node) {
        let place = [node.x, node.y, node.origin.0, node.origin.1];
        if !place.iter().all(|v| v.abs() <= 1e6) || ![node.w, node.h].iter().all(|v| (0.0..=LARGEST).contains(v)) {
            self.found.push(format!("{at}: a position or size is out of range (x {}, y {}, w {}, h {})", node.x, node.y, node.w, node.h));
        }
        if node.tweens.iter().any(|t| t.dur < 0.0) {
            self.found.push(format!("{at}: a tween has a negative duration"));
        }
        if let Some(shadow) = &node.drop {
            self.shadow(at, shadow);
            if !matches!(node.shape, Shape::Group { .. }) {
                self.found.push(format!("{at}: `drop` only works on a group"));
            }
        }
        for effect in &node.effects {
            if effects::named(&effect.kind).is_none() {
                self.found.push(format!("{at}: there is no effect \"{}\"", effect.kind));
            }
            self.found.extend(effect.faults(effect.params()).into_iter().map(|(_, message)| format!("{at}: {message}")));
            let Some(During { from, to, fade_in, fade_out }) = effect.during else { continue };
            if from.zip(to).is_some_and(|(from, to)| to <= from) || [from, to].iter().flatten().any(|at| !at.is_finite()) {
                self.found.push(format!("{at}: the effect \"{}\" has to end after it starts", effect.kind));
            }
            if ![fade_in, fade_out].iter().all(|fade| (0.0..=3600.0).contains(fade)) {
                self.found.push(format!("{at}: the fades of the effect \"{}\" must be from 0 to 3600 s", effect.kind));
            }
        }
        if let Some(Stencil { how, d, view }) = node.stencil.as_deref() {
            if stencil::named(&how.kind).is_none() {
                self.found.push(format!("{at}: there is no mask \"{}\"", how.kind));
            }
            self.found.extend(how.faults(stencil::PARAMS).into_iter().map(|(_, message)| format!("{at}: {message}")));
            match d {
                None if how.kind == "path" => self.found.push(format!("{at}: a mask in the shape of a \"path\" needs `d`")),
                Some(d) if SkPath::from_svg(d).is_none() => self.found.push(format!("{at}: bad path data \"{d}\"")),
                _ => {}
            }
            self.view(at, *view);
        }
        for turn in &node.turns {
            let [from, to] = [&turn.from, &turn.to];
            if turn.part != Part::D {
                [from, to].into_iter().for_each(|text| self.colour(at, text));
                continue;
            }
            match (SkPath::from_svg(from), SkPath::from_svg(to)) {
                (Some(a), Some(b)) if a.is_interpolatable(&b) => {}
                (Some(_), Some(_)) => {
                    self.found.push(format!("{at}: \"{from}\" cannot turn into \"{to}\": both need the same commands in the same order"));
                }
                (a, _) => self.found.push(format!("{at}: bad path data \"{}\"", if a.is_none() { from } else { to })),
            }
        }
        if node.shutter.is_some_and(|seconds| !(0.0..=2.0).contains(&seconds)) {
            self.found.push(format!("{at}: `shutter` must be from 0 to 2 s"));
        }
        match &node.shape {
            Shape::Group { .. } | Shape::Svg { .. } => {}
            Shape::Passage { how, .. } => {
                if passage::named(&how.kind).is_none() {
                    self.found.push(format!("{at}: there is no transition \"{}\"", how.kind));
                }
                self.found.extend(how.faults(passage::params(&how.kind)).into_iter().map(|(_, message)| format!("{at}: {message}")));
            }
            Shape::Image { outline, .. } => self.outline(at, outline.as_ref()),
            Shape::Video(reel) => {
                if !(reel.at.is_finite() && reel.seconds > 0.0 && reel.seconds.is_finite()) {
                    self.found.push(format!("{at}: a video needs a time and a length above 0 (at {}, {} s)", reel.at, reel.seconds));
                }
            }
            Shape::Rect { fill, stroke, shadow, .. } => {
                self.fill(at, fill, node);
                if let Some(stroke) = stroke {
                    self.colour(at, &stroke.color);
                    if !(stroke.width >= 0.0 && stroke.width * 2.0 <= node.w.min(node.h)) {
                        let (width, w, h) = (stroke.width, node.w, node.h);
                        self.found.push(format!("{at}: stroke width {width} must be from 0 to half the smaller side of {w}x{h}"));
                    }
                }
                if let Some(shadow) = shadow {
                    self.shadow(at, shadow);
                    if shadow.blur == 0.0 && (node.w == 0.0 || node.h == 0.0) {
                        self.found.push(format!("{at}: a shadow without blur on an empty rectangle"));
                    }
                }
            }
            Shape::Radials { fill, layers } => {
                self.colour(at, fill);
                for layer in layers {
                    if !(layer.rx > 0.0 && layer.ry > 0.0) {
                        self.found.push(format!("{at}: a radial gradient needs rx and ry above 0"));
                    }
                    if layer.stops.is_empty() {
                        self.found.push(format!("{at}: a radial gradient has no stops"));
                    }
                    layer.stops.iter().for_each(|(_, c)| self.colour(at, c));
                }
            }
            Shape::Ellipse { fill, stroke } => {
                self.fill(at, fill, node);
                self.outline(at, stroke.as_ref());
            }
            Shape::Cover { amount, radius } => {
                if !(*amount > 0.0 && *amount <= 200.0) {
                    self.found.push(format!("{at}: a cover's amount {amount} must be above 0 and at most 200"));
                }
                if !(*radius >= 0.0) {
                    self.found.push(format!("{at}: radius {radius} is below 0"));
                }
            }
            Shape::Adjust { radius, .. } => {
                if !(*radius >= 0.0) {
                    self.found.push(format!("{at}: radius {radius} is below 0"));
                }
            }
            Shape::Path { d, fill, view, stroke, line } => {
                self.outline(at, stroke.as_ref());
                self.view(at, *view);
                if line.and_then(|line| line.dash).is_some_and(|(on, off)| !(on > 0.0 && off > 0.0)) {
                    self.found.push(format!("{at}: `dash` needs two lengths above 0"));
                }
                self.fill(at, fill, node);
                if SkPath::from_svg(d).is_none() {
                    self.found.push(format!("{at}: bad path data \"{d}\""));
                }
            }
            Shape::Text { font, size, spans, outline, .. } => {
                self.outline(at, outline.as_ref());
                if !self.fonts.contains_key(font) {
                    self.found.push(format!("{at}: font `{font}` is not listed in `fonts`"));
                }
                if !(*size > 0.0 && *size <= LARGEST) {
                    self.found.push(format!("{at}: text size {size} is out of range"));
                }
                if spans.iter().all(|s| s.text.is_empty()) {
                    self.found.push(format!("{at}: a text node has no text in its spans"));
                }
                // Only the first line would be placed where the box says.
                let breaks = ['\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}'];
                if spans.iter().any(|s| s.text.contains(breaks)) {
                    self.found.push(format!("{at}: a text span has a line break; give every line its own text node"));
                }
                spans.iter().for_each(|s| self.fill(at, &s.color, node));
            }
        }
    }

    fn video(&mut self, film: &Film, scene: &Scene, probed: &BTreeMap<&str, Result<Media>>) {
        let Some(v) = &scene.video else { return };
        let at = format!("scene `{}`: clip `{}`", scene.id, v.src);
        if adjusts(&scene.over) {
            self.found.push(format!("{at}: is copied in after everything else, so an `adjust` above cannot change it; draw it as a node"));
        }
        if [v.x, v.y, v.w, v.h].iter().any(|n| n % 2 != 0) || v.w == 0 || v.h == 0 {
            self.found.push(format!("{at}: x {}, y {}, w {} and h {} must be even, with a size above 0", v.x, v.y, v.w, v.h));
        }
        let fits = |from: usize, size: usize, of: usize| from.checked_add(size).is_some_and(|end| end <= of);
        if !fits(v.x, v.w, film.width) || !fits(v.y, v.h, film.height) {
            self.found.push(format!("{at}: reaches outside the film"));
        }
        let media = match &probed[v.src.as_str()] {
            Ok(media) => media,
            Err(e) => return self.found.push(format!("{at}: {e:#}")),
        };
        if media.w == 0 {
            return self.found.push(format!("{at}: has no picture"));
        }
        if (media.w, media.h) != (v.w, v.h) {
            self.found.push(format!("{at}: the file is {}x{}, the film declares {}x{}", media.w, media.h, v.w, v.h));
        }
        let fps = film.fps;
        if !media.constant_fps {
            self.found.push(format!("{at}: has a variable frame rate; the film needs {fps} fps"));
        } else if (media.fps - fps).abs() > fps * 1e-4 {
            self.found.push(format!("{at}: runs at {} fps, the film at {fps} fps", (media.fps * 1000.0).round() / 1000.0));
        } else {
            let end = v.first.saturating_add(scene.frames);
            if end > media.frames {
                let short = end - media.frames;
                self.found.push(format!("{at}: {short} frames short (the scene needs frames up to {end}, the file has {})", media.frames));
            }
        }
        if media.alpha {
            self.found.push(format!("{at}: has transparency, which would be lost"));
        }
        // An RGB file is tagged `gbr`, and ffmpeg turns it into BT.601 YUV.
        let tagged = match media.color_space.as_str() {
            "" => return,
            "bt709" => Matrix::Bt709,
            "smpte170m" | "bt470bg" | "gbr" => Matrix::Bt601,
            other => return self.found.push(format!("{at}: the colour matrix {other} is not supported; convert the clip to bt709")),
        };
        if tagged != v.matrix {
            let name = if tagged == Matrix::Bt709 { "bt709" } else { "bt601" };
            self.found.push(format!("{at}: the file is tagged {}; set \"matrix\": \"{name}\" on the clip", media.color_space));
        }
    }
}

fn adjusts(nodes: &[Node]) -> bool {
    nodes.iter().any(|node| matches!(node.shape, Shape::Adjust { .. }) || node.inside().any(|inner| adjusts(std::slice::from_ref(inner))))
}

/// Every file is probed once, all of them at the same time.
fn probe_all<'a>(base: &Path, sources: BTreeSet<&'a str>) -> BTreeMap<&'a str, Result<Media>> {
    std::thread::scope(|scope| {
        let running: Vec<_> = sources.into_iter().map(|s| (s, scope.spawn(move || video::probe(&base.join(s))))).collect();
        running.into_iter().map(|(s, probe)| (s, probe.join().expect("probe"))).collect()
    })
}

/// What is wrong with a node and everything in it, apart from the files they show. Every message starts with `at`.
pub(crate) fn faults(at: &str, node: &Node, fonts: &BTreeMap<String, Font>) -> Vec<String> {
    let mut check = Check { fonts, base: Path::new(""), found: Vec::new(), seen: BTreeSet::new(), reels: BTreeMap::new(), fps: 0.0 };
    check.alone(at, node);
    let mut found = check.found;
    node.inside().for_each(|inner| found.extend(faults(at, inner, fonts)));
    found
}

/// Whether a film can be this wide or high.
pub(crate) fn is_side(n: usize) -> bool {
    n > 0 && n.is_multiple_of(2) && n <= LARGEST as usize
}

/// Every problem that would stop a render or make it draw wrongly.
pub fn validate(film: &Film, base: &Path) -> Vec<String> {
    let mut check = Check { fonts: &film.fonts, base, found: Vec::new(), seen: BTreeSet::new(), reels: BTreeMap::new(), fps: film.fps };
    if !is_side(film.width) || !is_side(film.height) {
        check.found.push(format!("the film is {}x{}: both sides must be even, up to {LARGEST}", film.width, film.height));
    }
    if !(film.fps > 0.0 && film.fps <= 1000.0) {
        check.found.push(format!("fps {} is out of range", film.fps));
    }
    if film.scenes.is_empty() {
        check.found.push("the film has no scenes".into());
    }
    for font in film.fonts.values() {
        if let Err(e) = load_face(base, font) {
            check.found.push(format!("{e:#}"));
        }
    }
    let clips = film.scenes.iter().filter_map(|s| s.video.as_ref()).map(|v| v.src.as_str());
    let probed = probe_all(base, clips.chain(film.audio.iter().map(|a| a.src.as_str())).collect());
    let mut before = 0usize;
    for scene in &film.scenes {
        let at = format!("scene `{}`", scene.id);
        if scene.first != before {
            check.found.push(format!("{at}: `first` is {}, but the scenes before it have {before} frames", scene.first));
        }
        before = before.saturating_add(scene.frames);
        if scene.frames == 0 {
            check.found.push(format!("{at}: has no frames"));
        }
        scene.under.iter().chain(&scene.over).for_each(|n| check.node(&at, n));
        check.video(film, scene, &probed);
    }
    for clip in &film.audio {
        if !(clip.at >= 0.0 && clip.at.is_finite()) {
            check.found.push(format!("audio `{}`: starts at {} s, before the film", clip.src, clip.at));
        }
        match &probed[clip.src.as_str()] {
            Ok(media) if media.channels == 0 => check.found.push(format!("audio `{}`: has no sound", clip.src)),
            Ok(_) => {}
            Err(e) => check.found.push(format!("audio `{}`: {e:#}", clip.src)),
        }
    }
    check.found
}
