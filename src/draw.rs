#![allow(deprecated)] // gradient_shader

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::{ensure, Context, Result};
use multiversion::multiversion;
use skia_safe::canvas::{SaveLayerRec, SrcRectConstraint};
use skia_safe::font_arguments::{variation_position::Coordinate, VariationPosition};
use skia_safe::paint::{Cap as PaintCap, Join as PaintJoin, Style as PaintStyle};
use skia_safe::textlayout::{FontCollection, Paragraph, ParagraphBuilder, ParagraphStyle, TextStyle, TypefaceFontProvider};
use skia_safe::{
    color_filters, dash_path_effect, gradient_shader, image_filters, images, luma_color_filter, surfaces, svg, BlendMode, Canvas, ClipOp,
    Color, CubicResampler, Data, FilterMode, FontArguments, FontMgr, FourByteTag, IRect, Image, ImageInfo, Matrix, MipmapMode, Paint,
    Path as SkPath, PathMeasure, Point, RRect, Rect, RoundOut, SamplingOptions, TileMode, Typeface,
};

use crate::effects::light::{apart, followed, lowered, under, unlit, Under};
use crate::effects::rows::{self, Beyond, Reader};
use crate::effects::{self, Field};
use crate::hdr::NONE;
use crate::live::Kept;
use crate::model::{
    Again, Blend, Ease, Effect, Fill, Font, Line, MaskBy, Node, Part, Pin, Reel, Shadow, Shape, Span, State, Stroke, Tip, View,
};
use crate::passage;
use crate::plane::{is_flat, sides, Quad, Sheet};
use crate::stencil;

/// The longest side of a picture, a film or a surface drawn ahead.
pub const LARGEST: f32 = 16384.0;
/// How many pictures with their effects done are kept.
const FINISHED: usize = 8;

/// Pictures and painted plates that all chunks of a render share, each made once.
#[derive(Default)]
pub struct Shared {
    images: Once<Image>,
    scaled: Once<Option<(Image, Point)>>,
    pub plates: Once<Vec<u8>>,
    /// For single pictures: the frames of videos stay in memory.
    pub is_live: bool,
}

impl Shared {
    pub fn live() -> Self {
        Shared { is_live: true, ..Shared::default() }
    }
}

pub struct Once<T>(Mutex<HashMap<String, Arc<OnceLock<Arc<T>>>>>);

impl<T> Default for Once<T> {
    fn default() -> Self {
        Once(Default::default())
    }
}

impl<T> Once<T> {
    pub fn get(&self, key: String, make: impl FnOnce() -> T) -> Arc<T> {
        // The map is unlocked while `make` runs, so chunks wait only for the entry they need.
        let slot = self.0.lock().unwrap().entry(key).or_default().clone();
        slot.get_or_init(|| Arc::new(make())).clone()
    }
}

pub struct Assets<'s> {
    pub shared: &'s Shared,
    base: PathBuf,
    fonts: FontCollection,
    paragraphs: RefCell<HashMap<String, std::rc::Rc<Paragraph>>>,
    /// The frame of the moment of every moving picture that shows, by `reel_key`.
    pub reels: RefCell<HashMap<String, Image>>,
    /// Shadows of rectangles, which never change shape.
    shadows: RefCell<HashMap<String, Option<(Image, Rect)>>>,
    /// Pictures with their effects done: those that never change, and those of one moment.
    done: RefCell<HashMap<String, Option<Image>>>,
    moment: RefCell<(f64, HashMap<String, Option<Image>>)>,
    /// The time of the frame while something is painted at several times for it.
    frame: Cell<Option<f64>>,
    /// HDR: paints the light plate.
    pub light: Cell<bool>,
    pub rests: RefCell<HashMap<String, Image>>,
    /// Frames a second of the film.
    pub fps: f64,
}

/// For colours that `render::validate` has already accepted.
fn color(hex: &str) -> Color {
    crate::color::parse(hex).expect("checked colour")
}

fn read(base: &Path, src: &str) -> Result<Data> {
    let bytes = std::fs::read(base.join(src)).with_context(|| src.to_string())?;
    Ok(Data::new_copy(&bytes))
}

pub fn load_face(base: &Path, font: &Font) -> Result<Typeface> {
    static KNOWN: Kept<Typeface> = Kept::new(64 << 20);
    let file = font.src();
    let weight = if let Font::Weight { wght, .. } = font { wght.to_string() } else { String::new() };
    // The size of the file stands for what the font takes.
    let size = || std::fs::metadata(base.join(file)).map_or(0, |data| data.len() as usize);
    KNOWN.get(&base.join(file), &weight, || Ok((read_face(base, font)?, size())))
}

fn read_face(base: &Path, font: &Font) -> Result<Typeface> {
    let file = font.src();
    let face = FontMgr::default().new_from_data(read(base, file)?, None).with_context(|| format!("{file}: not a font"))?;
    let Font::Weight { wght, .. } = font else { return Ok(face) };
    let tag = FourByteTag::from_chars('w', 'g', 'h', 't');
    let axes = face.variation_design_parameters().unwrap_or_default();
    let axis = axes.iter().find(|a| a.tag == tag).with_context(|| format!("{file}: has no weight axis, so it cannot take `wght`"))?;
    ensure!((axis.min..=axis.max).contains(wght), "{file}: wght {wght} is outside the font's {} to {}", axis.min, axis.max);
    let coordinates = [Coordinate { axis: tag, value: *wght }];
    let arguments = FontArguments::new().set_variation_design_position(VariationPosition { coordinates: &coordinates });
    face.clone_with_arguments(&arguments).with_context(|| format!("{file}: cannot be set to wght {wght}"))
}

pub fn load_image(base: &Path, src: &str) -> Result<Image> {
    static KNOWN: Kept<Image> = Kept::new(512 << 20);
    KNOWN.get(&base.join(src), "", || {
        let decoded = Image::from_encoded(read(base, src)?).and_then(|i| i.make_raster_image(None, None)?.with_default_mipmaps());
        let image = decoded.with_context(|| format!("{src}: not an image"))?;
        // Four bytes a pixel, and a third more for the smaller copies.
        let bytes = image.width() as usize * image.height() as usize * 16 / 3;
        Ok((image, bytes))
    })
}

/// An SVG and its own size.
pub fn load_svg(base: &Path, src: &str) -> Result<(svg::Dom, skia_safe::Size)> {
    let text = read(base, src)?;
    // To look through the fonts of the system takes longer than all the rest, and most drawings hold no text.
    let has_text = text.as_bytes().windows(5).any(|five| five == b"<text" || five.starts_with(b":text"));
    // Where every letter takes two bytes, it is not seen.
    let is_wide = text.as_bytes().starts_with(&[0xff, 0xfe]) || text.as_bytes().starts_with(&[0xfe, 0xff]);
    let fonts = if has_text || is_wide { FontMgr::default() } else { FontMgr::empty() };
    let dom = svg::Dom::from_bytes(&text, fonts).ok().with_context(|| format!("{src}: not an SVG"))?;
    let own = dom.root().intrinsic_size();
    anyhow::ensure!(own.width > 0.0 && own.height > 0.0, "{src}: the SVG has no size of its own; give it width and height");
    Ok((dom, own))
}

fn solid(hex: &str) -> Paint {
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_color(color(hex));
    paint
}

/// Whether nothing behind `fill` shows through it.
fn opaque(fill: &Fill) -> bool {
    match fill {
        Fill::Solid(hex) => color(hex).a() == 255,
        Fill::Linear { linear } => linear.stops.iter().all(|(_, c)| color(c).a() == 255),
    }
}

/// The paint of `fill` on the box `area`.
fn filled(fill: &Fill, area: Rect) -> Paint {
    let linear = match fill {
        Fill::Solid(hex) => return solid(hex),
        Fill::Linear { linear } => linear,
    };
    // As in CSS, the gradient line is long enough for the first and last stop to reach the corners.
    let (sin, cos) = linear.angle.to_radians().sin_cos();
    let half = ((area.width() * sin).abs() + (area.height() * cos).abs()) / 2.0;
    let (middle, reach) = (area.center(), Point::new(sin * half, -cos * half));
    let colors: Vec<Color> = linear.stops.iter().map(|(_, c)| color(c)).collect();
    let stops: Vec<f32> = linear.stops.iter().map(|(p, _)| *p).collect();
    let shader = gradient_shader::linear(
        (middle - reach, middle + reach),
        colors.as_slice(),
        stops.as_slice(),
        TileMode::Clamp,
        gradient_shader::Flags::INTERPOLATE_COLORS_IN_PREMUL,
        None,
    );
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_dither(true).set_shader(shader);
    paint
}

pub fn reel_key(reel: &Reel) -> String {
    let key = format!("{} {}@{}", reel.src, reel.first, reel.at);
    // Of a file that is read itself, several parts show in several looks. Of copies, each is a file of its own.
    let key = reel.raw.as_ref().map_or(key.clone(), |raw| format!("{key} {} {}", raw.from, raw.filters));
    reel.look.map_or(key.clone(), |look| format!("{key} {look:?}"))
}

/// How letters are set. Without a `part` all of them show.
#[derive(Clone, Copy, Debug)]
struct Set<'a> {
    font: &'a str,
    size: f32,
    ls: f32,
    part: Option<(usize, usize)>,
}

/// A letter of a line with what belongs to it, such as an accent, or several that the font draws as one.
#[derive(Clone, Copy, Debug)]
pub struct Letter {
    /// Its first character in the line, and the one after its last.
    pub from: usize,
    pub to: usize,
    pub left: f32,
    pub right: f32,
}

/// The spans, cut where the part starts and ends. What lies outside of it has no fill, but keeps its room.
fn pieces(spans: &[Span], part: Option<(usize, usize)>) -> Vec<(&str, Option<&Fill>)> {
    let Some((from, to)) = part else { return spans.iter().map(|span| (span.text.as_str(), Some(&span.color))).collect() };
    let mut pieces = Vec::new();
    let mut before = 0;
    for Span { text, color } in spans {
        let byte = |n: usize| text.char_indices().nth(n.saturating_sub(before)).map_or(text.len(), |(at, _)| at);
        let (a, b) = (byte(from), byte(to));
        let all = [(&text[..a], None), (&text[a..b], Some(color)), (&text[b..], None)];
        pieces.extend(all.into_iter().filter(|(text, _)| !text.is_empty()));
        before += text.chars().count();
    }
    pieces
}

impl<'s> Assets<'s> {
    pub fn new(base: &Path, fonts: &BTreeMap<String, Font>, fps: f64, shared: &'s Shared) -> Result<Self> {
        let mut provider = TypefaceFontProvider::new();
        for (alias, font) in fonts {
            provider.register_typeface(load_face(base, font)?, Some(alias.as_str()));
        }
        let mut collection = FontCollection::new();
        collection.set_asset_font_manager(Some(provider.into()));
        Ok(Assets {
            shared,
            base: base.into(),
            fonts: collection,
            paragraphs: Default::default(),
            reels: Default::default(),
            shadows: Default::default(),
            done: Default::default(),
            moment: Default::default(),
            frame: Cell::new(None),
            light: Cell::new(false),
            rests: Default::default(),
            fps,
        })
    }

    /// `area` is the node's box, which a gradient spans.
    fn paragraph(&self, set: Set, spans: &[Span], area: Rect, outline: Option<&Stroke>) -> std::rc::Rc<Paragraph> {
        let key = format!("{set:?}|{area:?}|{outline:?}|{}", serde_json::to_string(spans).unwrap());
        let build = || std::rc::Rc::new(self.build(set, spans, area, outline));
        self.paragraphs.borrow_mut().entry(key).or_insert_with(build).clone()
    }

    fn build(&self, set: Set, spans: &[Span], area: Rect, outline: Option<&Stroke>) -> Paragraph {
        let mut builder = ParagraphBuilder::new(&ParagraphStyle::new(), self.fonts.clone());
        for (text, fill) in pieces(spans, set.part) {
            let mut style = TextStyle::new();
            style.set_font_families(&[set.font]).set_font_size(set.size).set_letter_spacing(set.ls);
            match (fill, outline) {
                (None, _) => style.set_color(Color::TRANSPARENT),
                (_, Some(line)) => style.set_foreground_paint(&around(line)),
                (Some(Fill::Solid(hex)), _) => style.set_color(color(hex)),
                (Some(gradient), _) => style.set_foreground_paint(&filled(gradient, area)),
            };
            builder.push_style(&style).add_text(text);
        }
        let mut paragraph = builder.build();
        paragraph.layout(f32::INFINITY);
        paragraph
    }

    /// The letters of `text` that the font cannot draw, each once.
    pub fn missing_letters(&self, font: &str, text: &str) -> String {
        let span = Span { text: text.into(), color: Fill::Solid("#000000".into()) };
        let missing = self.build(Set { font, size: 16.0, ls: 0.0, part: None }, &[span], Rect::new_empty(), None).unresolved_codepoints();
        // Skia draws a box for a control character without counting it.
        let is_missing = |c: &char| c.is_control() || missing.contains(&(*c as i32));
        let mut letters = String::new();
        for c in text.chars().filter(is_missing) {
            if !letters.contains(c) {
                letters.push(c);
            }
        }
        letters
    }

    pub fn text_width(&self, font: &str, size: f32, ls: f32, text: &str) -> f32 {
        let span = Span { text: text.into(), color: Fill::Solid("#000000".into()) };
        self.paragraph(Set { font, size, ls, part: None }, &[span], Rect::new_empty(), None).max_intrinsic_width()
    }

    /// The letters of a line from first to last, with their edges as `Shape::Text` puts them into a box that starts at 0.
    pub fn letters(&self, font: &str, size: f32, ls: f32, text: &str) -> Vec<Letter> {
        let span = Span { text: text.into(), color: Fill::Solid("#000000".into()) };
        let mut line = self.build(Set { font, size, ls, part: None }, &[span], Rect::new_empty(), None);
        let mut letters: Vec<Letter> = Vec::new();
        let mut units = 0;
        for (i, (at, c)) in text.char_indices().enumerate() {
            let glyphs = line.get_glyph_cluster_at(at);
            let (left, right) =
                glyphs.as_ref().map_or((0.0, 0.0), |glyphs| (glyphs.bounds.left - ls / 2.0, glyphs.bounds.right - ls / 2.0));
            // An accent belongs to its letter, and the letters of a ligature to each other.
            let is_accent = line.get_glyph_info_at_utf16_offset(units).is_some_and(|info| info.grapheme_cluster_text_range.start < units);
            let goes_on = is_accent || glyphs.is_some_and(|glyphs| glyphs.text_range.start < at);
            units += c.len_utf16();
            match letters.last_mut().filter(|_| goes_on) {
                Some(last) => (last.to, last.left, last.right) = (i + 1, last.left.min(left), last.right.max(right)),
                None => letters.push(Letter { from: i, to: i + 1, left, right }),
            }
        }
        letters
    }

    /// A finished picture that is made once: for good, or if it has a `t` for this moment.
    fn finished(&self, mut key: String, t: Option<f64>, make: impl FnOnce() -> Option<Image>) -> Option<Image> {
        if self.light.get() {
            key.insert_str(0, "light ");
        }
        let known = match t {
            None => self.done.borrow().get(&key).cloned(),
            Some(t) => {
                let mut moment = self.moment.borrow_mut();
                if moment.0 != t {
                    *moment = (t, HashMap::new());
                }
                moment.1.get(&key).cloned()
            }
        };
        known.unwrap_or_else(|| {
            let made = make();
            match t {
                Some(_) => drop(self.moment.borrow_mut().1.insert(key, made.clone())),
                None => {
                    let mut done = self.done.borrow_mut();
                    // Every size that a layer grows through would stay otherwise.
                    if done.len() >= FINISHED {
                        done.clear();
                    }
                    done.insert(key, made.clone());
                }
            }
            made
        })
    }

    fn image(&self, src: &str) -> Arc<Image> {
        let load = || load_image(&self.base, src).expect("checked image");
        self.shared.images.get(src.into(), load)
    }
}

fn transform(node: &Node, s: &State) -> Matrix {
    turned(node.origin, s)
}

/// Where a state puts what lies around this origin.
pub fn turned(origin: (f32, f32), s: &State) -> Matrix {
    let mut m = Matrix::translate((s.x + origin.0, s.y + origin.1));
    m.pre_rotate(s.rotation, None);
    m.pre_scale((s.scale * s.scale_x, s.scale * s.scale_y), None);
    m.pre_translate((-origin.0, -origin.1));
    m
}

fn clip_rect(node: &Node, s: &State) -> Rect {
    Rect::from_xywh(node.x, node.y, node.w - s.clip_right, node.h - s.clip_bottom)
}

/// Whether the node cuts its content: a declared clip, or an animated inset.
fn clips(node: &Node, s: &State) -> bool {
    node.clip.is_some() || s.clip_right != 0.0 || s.clip_bottom != 0.0
}

fn grow_for_shadow(r: &mut Rect, shadow: &Shadow) {
    let halo = shadow.blur * 1.5;
    let mut cast = r.with_offset((0.0, shadow.dy));
    cast.outset((halo, halo));
    r.join(cast);
}

/// Device-space box that holds every pixel the node can touch at `t`.
pub fn bounds(node: &Node, t: f64, ctm: &Matrix) -> Rect {
    reached(node, t, ctm, false)
}

/// The same; `is_exposed` is for a node inside of one that is painted at several times, which shows only one time then.
fn reached(node: &Node, t: f64, ctm: &Matrix, is_exposed: bool) -> Rect {
    let at = |t: f64, is_exposed: bool| {
        let s = node.at(t);
        if s.opacity <= 0.0 {
            return Rect::new_empty();
        }
        let r = unplaced(&node.now(t), &s, t, is_exposed);
        Matrix::concat(ctm, &transform(node, &s)).map_rect(r).0
    };
    let Some(exposure) = Exposure::of(node, t).filter(|_| !is_exposed) else { return at(t, is_exposed) };
    if node.at(t).opacity <= 0.0 {
        return Rect::new_empty();
    }
    let boxes = exposure.looks().map(|t| at(t, true));
    let mut all = Rect::new_empty();
    boxes.iter().for_each(|r| all.join(*r));
    // Between two looks a turning corner swings out a little.
    let step = |pair: &[Rect]| {
        let [a, b] = [pair[0], pair[1]].map(|r| [r.left, r.top, r.right, r.bottom]);
        a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
    };
    let swing = boxes.windows(2).map(step).fold(0.0, f32::max) / 8.0;
    if all.is_empty() {
        all
    } else {
        all.with_outset((swing, swing))
    }
}

/// The box of all that a node paints, before it is put in its place.
fn unplaced(node: &Node, s: &State, t: f64, is_exposed: bool) -> Rect {
    let mut r = content(node, s, t, is_exposed);
    if r.is_empty() {
        return r;
    }
    if !node.effects.is_empty() {
        r = affected(node, r, t);
    }
    r.outset((s.blur * 3.0, s.blur * 3.0));
    if let Some(shadow) = &node.drop {
        grow_for_shadow(&mut r, shadow);
    }
    r
}

/// What the effects of a node can paint on, if its content fills `r`.
fn affected(node: &Node, mut r: Rect, t: f64) -> Rect {
    r.join(Rect::from_xywh(node.x, node.y, node.w, node.h));
    let reach: f32 = node.effects.iter().map(|effect| effect.reach(t, [node.w, node.h])).sum();
    r.with_outset((reach, reach))
}

/// The box of what a node shows itself, in its own coordinates and without its effects.
fn content(node: &Node, s: &State, t: f64, is_exposed: bool) -> Rect {
    let mut r = match &node.shape {
        Shape::Group { children } => all_of(children, t, is_exposed),
        Shape::Video(reel) if !reel.shows(t) => return Rect::new_empty(),
        _ => Rect::from_xywh(node.x, node.y, node.w, node.h),
    };
    match &node.shape {
        Shape::Rect { shadow: Some(shadow), .. } => grow_for_shadow(&mut r, shadow),
        // Glyphs overshoot their line box.
        Shape::Text { size, outline, .. } => {
            let line = outline.as_ref().map_or(0.0, |line| line.width);
            r.outset((size * 0.25 + line, size * 0.35 + line));
        }
        Shape::Image { outline: Some(line), .. } => r.outset((line.width, line.width)),
        Shape::Path { d, view, stroke, line, .. } => {
            // A path may leave its box, and a tip is wider than its line.
            if let Some(path) = SkPath::from_svg(d) {
                r.join(scaled(path, *view, node).bounds().with_offset((node.x, node.y)));
            }
            let width = stroke.as_ref().map_or(0.0, |stroke| stroke.width);
            let has_tips = line.is_some_and(|line| (line.start, line.end) != (Tip::None, Tip::None));
            let around = if has_tips { width * TIP } else { width };
            r.outset((around, around));
        }
        _ => {}
    }
    if clips(node, s) && !r.intersect(clip_rect(node, s)) {
        return Rect::new_empty();
    }
    if let Some(stencil) = &node.stencil {
        let own = Rect::from_xywh(node.x, node.y, node.w, node.h);
        let shape = stencil::Placed::of(stencil, own, t);
        let edge = shape.path(own, r).compute_tight_bounds().with_outset((shape.reach(), shape.reach()));
        if !shape.is_inverted() && !r.intersect(edge) {
            return Rect::new_empty();
        }
    }
    let mask = node.mask.as_ref().filter(|mask| !mask.invert);
    if mask.is_some_and(|mask| !r.intersect(reached(&mask.node, t, &Matrix::default(), is_exposed))) {
        return Rect::new_empty();
    }
    r
}

fn all_of(nodes: &[Node], t: f64, is_exposed: bool) -> Rect {
    nodes.iter().fold(Rect::new_empty(), |mut all, node| {
        all.join(reached(node, t, &Matrix::default(), is_exposed));
        all
    })
}

/// Boxes that differ between two times.
pub fn damage(nodes: &[Node], before: f64, now: f64, ctm: &Matrix, into: &mut Vec<IRect>) {
    for node in nodes.iter().filter(|n| !n.is_static()) {
        let (a, b) = (node.at(before), node.at(now));
        if a.opacity <= 0.0 && b.opacity <= 0.0 {
            continue;
        }
        let differs = a != b
            || node.turns.iter().any(|turn| turn.differs(before, now))
            || node.effects.iter().any(|effect| effect.differs(before, now))
            || node.stencil.as_ref().is_some_and(|stencil| stencil.differs(before, now))
            || matches!(&node.shape, Shape::Video(reel) if reel.shows(before) || reel.shows(now))
            // One that has just come to rest is still blurred in the picture before.
            || Exposure::of(node, before).is_some()
            || Exposure::of(node, now).is_some();
        // What is made from all of its content changes as a whole.
        let is_whole = b.blur > 0.0 || node.drop.is_some() || !node.effects.is_empty() || node.mask.is_some() || node.stencil.is_some();
        match &node.shape {
            Shape::Group { children } if !differs && !is_whole => {
                damage(children, before, now, &Matrix::concat(ctm, &transform(node, &b)), into);
            }
            _ => {
                let mut inner = Vec::new();
                if !differs {
                    node.inside().for_each(|child| damage(std::slice::from_ref(child), before, now, &Matrix::default(), &mut inner));
                }
                if differs || !inner.is_empty() {
                    let mut r = bounds(node, before, ctm);
                    r.join(bounds(node, now, ctm));
                    let r: IRect = r.round_out();
                    into.push(r.with_outset((1, 1)));
                }
            }
        }
    }
}

/// Where something is blurred that lies below, with how far the blur reads around it.
pub fn covers(nodes: &[Node], t: f64, ctm: &Matrix, into: &mut Vec<(Rect, f32)>) {
    for node in nodes {
        if node.at(t).opacity <= 0.0 {
            continue;
        }
        let times = Exposure::of(node, t).map_or(vec![t], |exposure| exposure.looks().to_vec());
        for t in times {
            let state = node.at(t);
            match &node.shape {
                Shape::Cover { amount, .. } => {
                    let scale = ctm.map_radius(1.0).unwrap_or(1.0).max(1.0) * (state.scale * state.scale_x.max(state.scale_y)).max(1.0);
                    into.push((bounds(node, t, ctm), amount * 3.0 * scale + 2.0));
                }
                Shape::Group { children } => covers(children, t, &Matrix::concat(ctm, &transform(node, &state)), into),
                _ => {}
            }
        }
    }
}

/// Length and width of a tip in widths of its line.
const TIP: f32 = 4.5;

/// The path in the size of the node's box.
fn scaled(path: SkPath, view: Option<(f32, f32)>, node: &Node) -> SkPath {
    match view.filter(|(w, h)| *w > 0.0 && *h > 0.0) {
        Some((w, h)) => path.with_transform(&Matrix::scale((node.w / w, node.h / h))),
        None => path,
    }
}

/// Draws `drawn` of the path as a line with its tips.
fn stroked(canvas: &Canvas, path: &SkPath, stroke: &Stroke, line: Line, drawn: f32) {
    let width = stroke.width;
    let mut paint = solid(&stroke.color);
    paint.set_style(PaintStyle::Stroke).set_stroke_width(width).set_stroke_join(PaintJoin::Round).set_stroke_cap(PaintCap::Round);
    let dash = line.dash.filter(|(on, off)| *on > 0.0 && *off > 0.0).and_then(|(on, off)| dash_path_effect::new(&[on, off], 0.0));
    if dash.is_some() {
        paint.set_stroke_cap(PaintCap::Butt);
    }
    let mut measure = PathMeasure::new(path, false, None);
    loop {
        let length = measure.length();
        // An arrow ends in a point, so the line has to end before it.
        let short = |tip: Tip| if tip == Tip::Arrow { width * TIP * 0.7 } else { 0.0 };
        let (from, to) = (short(line.start).min(length / 2.0), length * drawn);
        if to > 0.0 && length > 0.0 {
            let end = (to - short(line.end)).max(from);
            if let Some(part) = measure.segment(from, end, true) {
                paint.set_path_effect(dash.clone());
                // A closed line has no ends as long as it is whole.
                let is_whole = drawn >= 1.0 && measure.is_closed();
                canvas.draw_path(if is_whole { path } else { &part }, &paint);
                if is_whole {
                    return;
                }
            }
            for (tip, at, turned) in [(line.start, 0.0, true), (line.end, to, false)] {
                if let Some((point, way)) = measure.pos_tan(at).filter(|_| tip != Tip::None) {
                    let way = if turned { -way } else { way };
                    put_tip(canvas, tip, point, way, width, &solid(&stroke.color));
                }
            }
        }
        if !measure.next_contour() {
            return;
        }
    }
}

fn put_tip(canvas: &Canvas, tip: Tip, at: Point, way: Point, width: f32, paint: &Paint) {
    let depth = canvas.save();
    canvas.translate((at.x, at.y));
    canvas.rotate(way.y.atan2(way.x).to_degrees(), None);
    let half = width * TIP / 2.0;
    match tip {
        Tip::None => {}
        Tip::Arrow => {
            let back = -width * TIP * 0.9;
            let points = [Point::new(0.0, 0.0), Point::new(back, -half), Point::new(back * 0.75, 0.0), Point::new(back, half)];
            canvas.draw_path(&SkPath::polygon(&points, true, None, None), paint);
        }
        Tip::Dot => {
            canvas.draw_circle((0.0, 0.0), half * 0.7, paint);
        }
        Tip::Bar => {
            let bar = Rect::new(-width / 2.0, -half, width / 2.0, half);
            canvas.draw_rrect(RRect::new_rect_xy(bar, width / 2.0, width / 2.0), paint);
        }
    }
    canvas.restore_to_count(depth);
}

/// Where a part of the film is painted ahead, at the resolution at which it will be seen.
struct Easel {
    /// Pixels of the picture for one of the film.
    k: f32,
    size: (i32, i32),
    /// From the coordinates of the node to the pixels of the picture.
    to: Matrix,
    /// Where the picture goes on the output if its pixels are those of the output, and else its matrix.
    at: Result<(f32, f32), Matrix>,
}

impl Easel {
    /// For the box `area` of the current coordinates. `is_kept` pictures lie on whole pixels wherever they go, so one fits all places.
    fn new(canvas: &Canvas, area: Rect, is_kept: bool) -> Option<Easel> {
        let m = canvas.local_to_device_as_3x3();
        let k = m.scale_x().hypot(m.skew_y()).max(m.scale_y().hypot(m.skew_x()));
        let is_upright = m.is_scale_translate() && m.scale_x() == m.scale_y() && k > 0.0;
        let fits = |w: f32, h: f32| w >= 1.0 && h >= 1.0 && w <= LARGEST && h <= LARGEST;
        if is_upright {
            let (mut dx, mut dy) = (m.translate_x(), m.translate_y());
            if is_kept {
                (dx, dy) = (dx.round(), dy.round());
            }
            let px: IRect = Rect::from_xywh(area.left * k + dx, area.top * k + dy, area.width() * k, area.height() * k).round_out();
            if fits(px.width() as f32, px.height() as f32) {
                let mut to = Matrix::translate((dx - px.left as f32, dy - px.top as f32));
                to.pre_scale((k, k), None);
                return Some(Easel { k, size: (px.width(), px.height()), to, at: Ok((px.left as f32, px.top as f32)) });
            }
        }
        let k = k.min(LARGEST / (area.width().max(area.height()) + 1.0));
        let size = ((area.width() * k).ceil(), (area.height() * k).ceil());
        if !(k > 0.0 && fits(size.0, size.1)) {
            return None;
        }
        let mut to = Matrix::scale((k, k));
        to.pre_translate((-area.left, -area.top));
        Some(Easel { k, size: (size.0 as i32, size.1 as i32), to, at: Err(to.invert()?) })
    }

    fn paint(&self, work: impl FnOnce(&Canvas)) -> Option<Image> {
        let mut surface = surfaces::raster_n32_premul(self.size)?;
        let canvas = surface.canvas();
        canvas.concat(&self.to);
        work(canvas);
        Some(surface.image_snapshot())
    }

    /// `own` is a box in the coordinates of the node.
    fn field(&self, own: Rect, t: f64) -> Field {
        // Another number for every frame, also at 240 of them a second.
        Field { k: self.k, own: self.to.map_rect(own).0, t, frame: (t * 240.0).round().max(0.0) as u32 }
    }

    fn put(&self, canvas: &Canvas, image: &Image) {
        canvas.save();
        match &self.at {
            Ok(at) => {
                canvas.reset_matrix();
                canvas.draw_image(image, *at, None);
            }
            Err(back) => {
                canvas.concat(back);
                let smooth = SamplingOptions::new(FilterMode::Linear, MipmapMode::Linear);
                canvas.draw_image_with_sampling_options(image, (0, 0), smooth, None);
            }
        }
        canvas.restore();
    }

    /// Tells pictures apart that look different because of where they are painted.
    fn key(&self) -> String {
        format!("{:?} {:?}", self.size, self.to)
    }
}

/// The node with its effects.
fn affect(canvas: &Canvas, assets: &Assets, node: &Node, s: &State, t: f64) {
    let r = content(node, s, t, assets.frame.get().is_some());
    if r.is_empty() {
        return;
    }
    // What runs by itself, such as grain, shows one picture for a frame, or it would add up to an even grey.
    let clock = assets.frame.get().unwrap_or(t);
    let is_still = !matches!(node.shape, Shape::Video(_))
        && node.inside().all(Node::is_static)
        && node.effects.iter().all(Effect::is_static)
        && node.stencil.as_ref().is_none_or(|stencil| stencil.how.changes.is_empty());
    let Some(easel) = Easel::new(canvas, affected(node, r, t), is_still) else { return };
    let cuts = (node.clip, &node.mask, &node.stencil, [s.clip_right, s.clip_bottom, s.drawn]);
    let look = (&node.shape, &node.effects, [node.x, node.y, node.w, node.h], cuts);
    let key = format!("{} {}", easel.key(), serde_json::to_string(&look).expect("nodes are plain data"));
    let made = assets.finished(key, Some(t).filter(|_| !is_still), || {
        let field = easel.field(Rect::from_xywh(node.x, node.y, node.w, node.h), clock);
        let paint = || easel.paint(|canvas| cut(canvas, assets, node, s, t));
        let mut image = paint()?;
        // The light follows what becomes of the picture, which goes through the same effects beside it.
        let mut picture = if assets.light.replace(false) {
            let picture = paint();
            assets.light.set(true);
            picture
        } else {
            None
        };
        for effect in &node.effects {
            let Some(spec) = effects::named(&effect.kind) else { continue };
            let given = effect.given(clock);
            let run = |image: &Image| (spec.run)(image, &field, &given);
            let Some(before) = &picture else {
                image = run(&image).unwrap_or(image);
                continue;
            };
            let after = run(before).unwrap_or_else(|| before.clone());
            let light = match under(spec) {
                // At an edge it may read colours where there are none.
                Under::Moved => unlit(&image).and_then(|plain| apart(&run(&image)?, &run(&plain)?, false)),
                how => followed(&image, before, &after, how == Under::Grey),
            };
            (image, picture) = (light.unwrap_or(image), Some(after));
        }
        Some(image)
    });
    if let Some(image) = made {
        easel.put(canvas, &image);
    }
}

/// Mixes the two sides of a transition.
fn pass(canvas: &Canvas, assets: &Assets, how: &Effect, sides: [&[Node]; 2], area: Rect, share: f32, t: f64) {
    let (Some(spec), Some(easel)) = (passage::named(&how.kind), Easel::new(canvas, area, false)) else { return };
    let [before, after] = sides.map(|nodes| easel.paint(|canvas| nodes.iter().for_each(|node| draw(canvas, assets, node, t))));
    let Some((before, after)) = before.zip(after) else { return };
    let field = easel.field(area, t);
    let given = how.values_at(spec.params, t);
    let run = |before: &Image, after: &Image| (spec.run)(before, after, share, &field, &given);
    let image = if assets.light.get() {
        let run = |before: &Image, after: &Image| run(&lowered(before)?, &lowered(after)?);
        unlit(&before).zip(unlit(&after)).and_then(|(one, other)| apart(&run(&before, &after)?, &run(&one, &other)?, true))
    } else {
        run(&before, &after)
    };
    if let Some(image) = image {
        easel.put(canvas, &image);
    }
}

/// The scale of the film, without the animated scale: a shadow keeps one resolution while its node grows.
fn device_scale(canvas: &Canvas) -> f32 {
    let m = canvas.local_to_device_as_3x3();
    m.scale_x().hypot(m.skew_y()).round().max(1.0)
}

/// The shadow alone, as an image and the box it covers. A blur of many pixels holds no detail, so it is drawn small.
/// Nothing for an empty box.
fn cast(shadow: &Shadow, content: Rect, device: f32, paint: impl Fn(&Canvas)) -> Option<(Image, Rect)> {
    const SIGMA: f32 = 5.0;
    let sigma = shadow.blur / 2.0;
    let mut area = content.with_offset((0.0, shadow.dy));
    area.outset((sigma * 3.0, sigma * 3.0));
    // A very large shadow is drawn smaller still, so that its surface can be allocated.
    let scale = device.min(SIGMA / sigma).min(LARGEST / area.width().max(area.height()));
    let size = ((area.width() * scale).ceil() as i32, (area.height() * scale).ceil() as i32);
    let area = Rect::from_xywh(area.left, area.top, size.0 as f32 / scale, size.1 as f32 / scale);
    let mut surface = surfaces::raster_n32_premul(size)?;
    let canvas = surface.canvas();
    canvas.scale((scale, scale)).translate((-area.left, -area.top));
    let mut layer = Paint::default();
    layer.set_image_filter(image_filters::drop_shadow_only((0.0, shadow.dy), (sigma, sigma), color(&shadow.color), None, None, None));
    canvas.save_layer(&SaveLayerRec::default().paint(&layer));
    paint(canvas);
    canvas.restore();
    Some((surface.image_snapshot(), area))
}

fn put(canvas: &Canvas, image: &Image, area: Rect) {
    let sampling = SamplingOptions::new(FilterMode::Linear, MipmapMode::None);
    canvas.draw_image_rect_with_sampling_options(image, None, area, sampling, &Paint::default());
}

/// Whether the node is a piece of a text that was taken apart, or holds nothing else.
fn holds_slice(node: &Node) -> bool {
    match &node.shape {
        Shape::Text { part, .. } => part.is_some(),
        Shape::Group { children } => !children.is_empty() && children.iter().all(holds_slice),
        _ => false,
    }
}

/// How the node mixes with what lies below it. A node that only holds another one mixes as that one does.
fn blend_of(node: &Node) -> Option<Blend> {
    node.blend.or_else(|| {
        if let Shape::Group { children } = &node.shape {
            children.first().filter(|_| children.len() == 1).and_then(blend_of)
        } else {
            None
        }
    })
}

/// Whether children mix with each other, and so with nothing outside of the node.
fn is_mixed(node: &Node) -> bool {
    matches!(&node.shape, Shape::Group { children } if children.len() > 1 && children.iter().any(|child| blend_of(child).is_some()))
}

fn mode(blend: Blend) -> BlendMode {
    match blend {
        Blend::Multiply => BlendMode::Multiply,
        Blend::Screen => BlendMode::Screen,
        Blend::Overlay => BlendMode::Overlay,
        Blend::Darken => BlendMode::Darken,
        Blend::Lighten => BlendMode::Lighten,
        Blend::ColorDodge => BlendMode::ColorDodge,
        Blend::ColorBurn => BlendMode::ColorBurn,
        Blend::HardLight => BlendMode::HardLight,
        Blend::SoftLight => BlendMode::SoftLight,
        Blend::Difference => BlendMode::Difference,
        Blend::Exclusion => BlendMode::Exclusion,
        Blend::Hue => BlendMode::Hue,
        Blend::Saturation => BlendMode::Saturation,
        Blend::Color => BlendMode::Color,
        Blend::Luminosity => BlendMode::Luminosity,
        Blend::Add => BlendMode::Plus,
    }
}

/// Whether the light plate has to look into the node. Masks count as shapes only.
fn is_lit(assets: &Assets, node: &Node) -> bool {
    match &node.shape {
        Shape::Cover { .. } => true,
        Shape::Video(reel) if has_rest(assets, reel) => true,
        Shape::Group { children } => children.iter().any(|child| is_lit(assets, child)),
        Shape::Passage { before, after, .. } => before.iter().chain(after).any(|child| is_lit(assets, child)),
        _ => node.pins.iter().any(|pin| is_lit(assets, &pin.node)),
    }
}

/// Leaves only the shape, in the level of no light.
fn grey() -> Option<skia_safe::ColorFilter> {
    color_filters::blend(Color::from_rgb(NONE, NONE, NONE), BlendMode::SrcIn)
}

/// The light of a video that shows now. That of one that was cut out is the light of the whole video under the same mask.
fn has_rest(assets: &Assets, reel: &Reel) -> bool {
    assets.rests.borrow().contains_key(&reel_key(reel.light.as_deref().unwrap_or(reel)))
}

/// On the light plate `work` leaves only its shape, in the level of no light.
fn shaded(canvas: &Canvas, assets: &Assets, filter: Option<skia_safe::ColorFilter>, room: Option<Rect>, work: impl FnOnce(&Canvas)) {
    if !assets.light.get() {
        return work(canvas);
    }
    let mut paint = Paint::default();
    paint.set_color_filter(filter.or_else(grey));
    let mut layer = SaveLayerRec::default().paint(&paint);
    if let Some(room) = &room {
        layer = layer.bounds(room);
    }
    let depth = canvas.save_layer(&layer);
    assets.light.set(false);
    work(canvas);
    assets.light.set(true);
    canvas.restore_to_count(depth);
}

pub fn draw(canvas: &Canvas, assets: &Assets, node: &Node, t: f64) {
    if assets.light.get() {
        let room = Some(bounds(node, t, &Matrix::default()));
        match blend_of(node) {
            None if is_lit(assets, node) => {}
            None => return shaded(canvas, assets, None, room, |c| draw(c, assets, node, t)),
            Some(Blend::Multiply | Blend::ColorBurn | Blend::Darken) => {
                // As much light goes as the picture gets darker.
                let z = f32::from(NONE) / 255.0;
                #[rustfmt::skip]
                let m = [0.0,0.0,0.0,0.0,z, 0.0,0.0,0.0,0.0,z, 0.0,0.0,0.0,0.0,z, -0.2126,-0.7152,-0.0722,0.0,1.0];
                return shaded(canvas, assets, Some(color_filters::matrix_row_major(&m, None)), room, |c| {
                    c.clear(Color::WHITE);
                    draw(c, assets, node, t);
                });
            }
            Some(Blend::Color | Blend::Saturation | Blend::Hue) => {
                // The picture gets other colours, so the light loses its own.
                let mut paint = Paint::default();
                paint.set_color_filter(grey()).set_blend_mode(BlendMode::Color);
                let depth = canvas.save_layer(&SaveLayerRec::default().paint(&paint));
                assets.light.set(false);
                draw(canvas, assets, &Node { blend: None, ..node.clone() }, t);
                assets.light.set(true);
                canvas.restore_to_count(depth);
                return;
            }
            Some(_) => return,
        }
    }
    let exposure = Exposure::of(node, t).filter(|_| assets.frame.get().is_none());
    if let Some(exposure) = exposure {
        assets.frame.set(Some(t));
        let is_done = expose(canvas, assets, node, t, &exposure);
        assets.frame.set(None);
        if is_done {
            return;
        }
    }
    layer(canvas, assets, node, &node.at(t), t);
}

/// The node as this state places it.
fn layer(canvas: &Canvas, assets: &Assets, node: &Node, s: &State, t: f64) {
    if s.opacity <= 0.0 {
        return;
    }
    let node = &*node.now(t);
    let is_exposed = assets.frame.get().is_some();
    let depth = canvas.save();
    canvas.concat(&transform(node, s));
    // A layer of its own would have nothing below that could be blurred.
    let is_cover = matches!(node.shape, Shape::Cover { .. });
    let is_faded = s.opacity < 1.0 || s.blur > 0.0;
    let blend = if is_faded || node.stencil.is_some() { blend_of(node) } else { node.blend };
    let is_apart = blend.is_some() || is_mixed(node);
    if (is_faded || is_apart) && !is_cover {
        let mut paint = Paint::default();
        paint.set_alpha_f(s.opacity).set_blend_mode(blend.map_or(BlendMode::SrcOver, mode));
        if s.blur > 0.0 {
            paint.set_image_filter(image_filters::blur((s.blur, s.blur), TileMode::Decal, None, None));
        }
        // A layer as large as the screen for every letter of a text would take most of the time.
        let is_bare = node.drop.is_none() && node.effects.is_empty();
        let room = if is_apart && s.blur <= 0.0 {
            Some(unplaced(node, s, t, is_exposed))
        } else {
            (is_bare && holds_slice(node)).then(|| content(node, s, t, is_exposed))
        };
        let mut layer = SaveLayerRec::default().paint(&paint);
        if let Some(room) = &room {
            layer = layer.bounds(room);
        }
        canvas.save_layer(&layer);
    }
    if let (Some(d), Shape::Group { children }) = (&node.drop, &node.shape) {
        let content = all_of(children, t, is_exposed);
        if !content.is_empty() {
            shaded(canvas, assets, None, None, |canvas| {
                if let Some((image, area)) = cast(d, content, device_scale(canvas), |c| children.iter().for_each(|n| draw(c, assets, n, t)))
                {
                    put(canvas, &image, area);
                }
            });
        }
    }
    if node.effects.is_empty() {
        cut(canvas, assets, node, s, t);
    } else {
        affect(canvas, assets, node, s, t);
    }
    canvas.restore_to_count(depth);
}

/// The shape of the node with everything that is cut off from it.
fn cut(canvas: &Canvas, assets: &Assets, node: &Node, s: &State, t: f64) {
    let Some(stencil) = &node.stencil else { return uncovered(canvas, assets, node, s, t) };
    let room = content(node, s, t, assets.frame.get().is_some());
    if room.is_empty() {
        return;
    }
    let own = Rect::from_xywh(node.x, node.y, node.w, node.h);
    let shape = stencil::Placed::of(stencil, own, t);
    let path = shape.path(own, room);
    if shape.feather() <= 0.0 {
        canvas.save();
        canvas.clip_path(&path, if shape.is_inverted() { ClipOp::Difference } else { ClipOp::Intersect }, true);
        uncovered(canvas, assets, node, s, t);
        canvas.restore();
        return;
    }
    let Some(easel) = Easel::new(canvas, room, false) else { return };
    let whole = easel.paint(|canvas| uncovered(canvas, assets, node, s, t));
    let path = path.with_transform(&easel.to);
    if let Some(image) = whole.and_then(|image| stencil::softened_in(&image, &path, shape.feather() * easel.k, shape.is_inverted())) {
        easel.put(canvas, &image);
    }
}

/// The shape of the node, cut to its box and to its mask if it has to be.
fn uncovered(canvas: &Canvas, assets: &Assets, node: &Node, s: &State, t: f64) {
    let depth = canvas.save();
    let room = node.mask.as_ref().map(|_| content(node, s, t, assets.frame.get().is_some()));
    if let Some(room) = &room {
        if room.is_empty() {
            return;
        }
        canvas.save_layer(&SaveLayerRec::default().bounds(room));
    }
    let inner = canvas.save();
    if clips(node, s) {
        let r = clip_rect(node, s);
        let radius = node.clip.unwrap_or(0.0);
        canvas.clip_rrect(RRect::new_rect_xy(r, radius, radius), ClipOp::Intersect, true);
    }
    shape(canvas, assets, node, t);
    canvas.restore_to_count(inner);
    if let (Some(room), Some(mask)) = (&room, &node.mask) {
        let mut keep = Paint::default();
        keep.set_blend_mode(if mask.invert { BlendMode::DstOut } else { BlendMode::DstIn });
        if mask.by == MaskBy::Light {
            keep.set_color_filter(luma_color_filter::new());
        }
        canvas.save_layer(&SaveLayerRec::default().bounds(room).paint(&keep));
        let was = assets.light.replace(false);
        draw(canvas, assets, &mask.node, t);
        assets.light.set(was);
    }
    canvas.restore_to_count(depth);
}

/// The time for which a node is exposed that moves in it.
#[derive(Clone, Copy, Debug)]
struct Exposure {
    from: f64,
    to: f64,
}

impl Exposure {
    /// `None` for a node that stands still or has no shutter. What it holds has shutters of its own.
    fn of(node: &Node, t: f64) -> Option<Exposure> {
        let half = node.shutter.filter(|seconds| *seconds > 0.0)? / 2.0;
        if node.tweens.is_empty() && node.turns.is_empty() || matches!(node.shape, Shape::Cover { .. }) {
            return None;
        }
        let (mut from, mut to) = (t - half, t + half);
        jumps(node, (from, to), &mut |at| {
            if at <= t {
                from = from.max(at);
            } else {
                to = to.min(at - 1e-6);
            }
        });
        let exposure = Exposure { from, to };
        exposure.moves(node).then_some(exposure)
    }

    fn at(&self, share: f64) -> f64 {
        self.from + (self.to - self.from) * share
    }

    /// Some moments of it, with both ends.
    fn looks(&self) -> [f64; 9] {
        std::array::from_fn(|i| self.at(i as f64 / 8.0))
    }

    /// Whether the node gets another place or another shape in this time. Fading alone needs no more than one picture.
    fn moves(&self, node: &Node) -> bool {
        let outline = |t: f64| State { opacity: 1.0, blur: 0.0, ..node.at(t) };
        let first = outline(self.from);
        !node.tweens.is_empty() && self.looks()[1..].iter().any(|t| outline(*t) != first) || self.turns(node)
    }

    fn turns(&self, node: &Node) -> bool {
        node.turns.iter().any(|turn| turn.part == Part::D && turn.differs(self.from, self.to))
    }

    /// Whether something in the node moves in it, or the node changes its shape.
    fn is_loose(&self, node: &Node) -> bool {
        let sizes = |t: f64| resting_state(&node.at(t));
        let first = sizes(self.from);
        self.looks()[1..].iter().any(|t| sizes(*t) != first) || self.turns(node) || node.inside().any(|inner| self.shifts(inner))
    }

    fn shifts(&self, node: &Node) -> bool {
        self.moves(node) || node.inside().any(|inner| self.shifts(inner))
    }

    /// The longest way in pixels that a corner of the node, or of something in it, takes from one place to the next.
    fn way(&self, node: &Node, places: &[Matrix; 9]) -> f32 {
        let looks = self.looks();
        let states = looks.map(|t| node.at(t));
        let placed: [Matrix; 9] = std::array::from_fn(|i| Matrix::concat(&places[i], &transform(node, &states[i])));
        let corners: [[Point; 4]; 9] = std::array::from_fn(|i| {
            let [w, h, _] = states[i].sizes();
            let (w, h) = (w.unwrap_or(node.w) - states[i].clip_right, h.unwrap_or(node.h) - states[i].clip_bottom);
            placed[i].map_rect_to_quad(Rect::from_xywh(node.x, node.y, w, h))
        });
        let side = Point::distance(corners[0][0], corners[0][1]).max(Point::distance(corners[0][1], corners[0][2]));
        let mut way = (0..4).map(|i| corners.windows(2).map(|two| Point::distance(two[0][i], two[1][i])).sum()).fold(0.0, f32::max);
        way += states.windows(2).map(|two| (two[0].drawn - two[1].drawn).abs() * side).sum::<f32>();
        for turn in node.turns.iter().filter(|turn| turn.part == Part::D && turn.differs(self.from, self.to)) {
            way += side * ((self.to - self.from) / turn.dur.max(1e-6)).min(1.0) as f32;
        }
        node.inside().map(|inner| self.way(inner, &placed)).fold(way, f32::max)
    }
}

/// The state without what only puts the picture of a node somewhere.
fn resting_state(s: &State) -> State {
    State { opacity: 1.0, x: 0.0, y: 0.0, scale: 1.0, scale_x: 1.0, scale_y: 1.0, rotation: 0.0, blur: 0.0, ..*s }
}

/// Finds when something in the node changes at once: it appears, an ease makes a step, a loop starts again. Such a change is
/// no way that could be blurred, so no exposure goes over it.
fn jumps(node: &Node, (from, to): (f64, f64), found: &mut dyn FnMut(f64)) {
    let mut entry = |at: f64, dur: f64, ease: Ease, again: Option<Again>| {
        let steps = if let Ease::Steps(n) = ease { u32::from(n) } else { 0 };
        let own = |i: u32| if dur <= 0.0 { at } else { at + dur * f64::from(i) / f64::from(steps + 1) };
        let owns = if dur <= 0.0 { 0..1 } else { 1..steps + 1 };
        let Some(again) = again.filter(|again| again.length + again.pause > 0.0) else { return owns.for_each(|i| found(own(i))) };
        let span = again.length + again.pause;
        let play = |t: f64| ((t - again.at) / span).floor().clamp(0.0, f64::from(again.times)) as u32;
        for n in play(from)..=play(to) {
            let start = again.at + f64::from(n) * span;
            let is_back = again.yoyo && n % 2 == 1;
            owns.clone().for_each(|i| found(if is_back { start + again.length - (own(i) - again.at) } else { start + own(i) - again.at }));
            if n > 0 && !again.yoyo {
                found(start);
            }
        }
    };
    node.tweens.iter().for_each(|tween| entry(tween.at, tween.dur, tween.ease, tween.again));
    node.turns.iter().for_each(|turn| entry(turn.at, turn.dur, turn.ease, turn.again));
    let of_mask = node.stencil.iter().flat_map(|stencil| &stencil.how.changes);
    of_mask.for_each(|change| entry(change.at, change.dur, change.ease, change.again));
    if let Shape::Video(reel) = &node.shape {
        entry(reel.at, 0.0, Ease::None, None);
        entry(reel.at + reel.seconds, 0.0, Ease::None, None);
    }
    node.inside().for_each(|inner| jumps(inner, (from, to), found));
}

/// The node painted once, to be moved, turned and scaled as a picture: with its matrix, and the box that it fills.
struct Still {
    image: Image,
    back: Matrix,
    room: Rect,
}

impl Still {
    /// A picture of more pixels than this would cost more than it saves.
    const MOST: i64 = 1 << 25;

    fn new(canvas: &Canvas, assets: &Assets, node: &Node, t: f64, exposure: &Exposure) -> Option<Still> {
        let now = node.at(t);
        let s = State { blur: now.blur, ..resting_state(&now) };
        // With a clear border the edges stay soft when it is turned.
        let room = unplaced(&node.now(t), &s, t, true).with_outset((2.0, 2.0));
        let size = |s: &State| (s.scale * s.scale_x.abs().max(s.scale_y.abs())).abs();
        let largest = exposure.looks().map(|t| node.at(t)).into_iter().max_by(|a, b| size(a).total_cmp(&size(b)))?;
        canvas.save();
        canvas.concat(&transform(node, &largest));
        let easel = Easel::new(canvas, room, true);
        canvas.restore();
        let easel = easel.filter(|easel| i64::from(easel.size.0) * i64::from(easel.size.1) <= Still::MOST)?;
        Some(Still { image: easel.paint(|canvas| layer(canvas, assets, node, &s, t))?, back: easel.to.invert()?, room })
    }
}

/// Whether something in the node blurs what lies below it.
fn holds_cover(node: &Node) -> bool {
    match &node.shape {
        Shape::Cover { .. } => true,
        Shape::Group { children } => children.iter().any(holds_cover),
        _ => false,
    }
}

/// What has been painted in this area of the screen so far.
fn painted(canvas: &Canvas, area: IRect) -> Option<Vec<u8>> {
    let below = canvas.access_top_layer_pixels()?;
    let (left, width) = ((area.left - below.origin.x) as usize * 4, area.width() as usize * 4);
    let rows = (area.top..area.bottom).map(|y| (y - below.origin.y) as usize * below.row_bytes + left);
    Some(rows.flat_map(|row| below.pixels[row..row + width].iter().copied()).collect())
}

/// Paints the node at many moments of its exposure and shows the mean of these pictures. `false` if it moves so little that
/// one picture is enough.
fn expose(canvas: &Canvas, assets: &Assets, node: &Node, t: f64, exposure: &Exposure) -> bool {
    let ctm = canvas.local_to_device_as_3x3();
    let way = exposure.way(node, &[ctm; 9]);
    if way < 0.5 {
        return false;
    }
    let all: IRect = bounds(node, t, &ctm).round_out();
    let Some(area) = canvas.device_clip_bounds().and_then(|clip| IRect::intersect(&clip, &all.with_outset((1, 1)))) else { return true };
    // What blurs needs its ground, so that is part of every picture then.
    let below = if holds_cover(node) { painted(canvas, area) } else { None };
    let still = if below.is_none() && !exposure.is_loose(node) { Still::new(canvas, assets, node, t, exposure) } else { None };
    let (w, h) = (area.width() as usize, area.height() as usize);
    let info = ImageInfo::new_n32_premul((area.width(), area.height()), None);
    let (mut px, mut sums) = (vec![0; w * h * 4], vec![0; w * h * 4]);
    // One for every pixel of the way, but as many as a sum of 16 bits and the time allow.
    let count = way.ceil().clamp(8.0, 64.0) as usize;
    for i in 0..count {
        let t = exposure.at((i as f64 + 0.5) / count as f64);
        let s = node.at(t);
        let mut part = area;
        if let Some(still) = &still {
            let seen: IRect = Matrix::concat(&ctm, &transform(node, &s)).map_rect(still.room).0.round_out();
            let Some(seen) = IRect::intersect(&seen, &area) else { continue };
            part = seen;
        }
        let part = part.with_offset((-area.left, -area.top));
        if let Some(below) = &below {
            px.copy_from_slice(below);
        }
        let mut surface = surfaces::wrap_pixels(&info, &mut px, w * 4, None).expect("the pixels have the size of the area");
        let c = surface.canvas();
        c.clip_irect(part, None);
        if below.is_none() {
            c.clear(Color::TRANSPARENT);
        }
        c.translate((-area.left as f32, -area.top as f32)).concat(&ctm);
        if let Some(still) = &still {
            let smooth = SamplingOptions::new(FilterMode::Linear, MipmapMode::None);
            c.concat(&transform(node, &s)).concat(&still.back);
            c.draw_image_with_sampling_options(&still.image, (0, 0), smooth, Some(Paint::default().set_alpha_f(s.opacity)));
        } else {
            layer(c, assets, node, &s, t);
        }
        drop(surface);
        add(&px, &mut sums, w, part);
    }
    mean(&sums, count as u32, &mut px);
    let Some(image) = images::raster_from_data(&info, Data::new_copy(&px), w * 4) else { return false };
    let mut paint = Paint::default();
    paint.set_blend_mode(if below.is_some() { BlendMode::Src } else { blend_of(node).map_or(BlendMode::SrcOver, mode) });
    canvas.save();
    canvas.reset_matrix();
    canvas.draw_image(&image, (area.left, area.top), Some(&paint));
    canvas.restore();
    true
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn add(px: &[u8], sums: &mut [u16], w: usize, part: IRect) {
    for y in part.top as usize..part.bottom as usize {
        let row = (y * w + part.left as usize) * 4..(y * w + part.right as usize) * 4;
        for (sum, n) in sums[row.clone()].iter_mut().zip(&px[row]) {
            *sum += u16::from(*n);
        }
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn mean(sums: &[u16], count: u32, px: &mut [u8]) {
    let share = (65536 + count / 2) / count;
    for (n, sum) in px.iter_mut().zip(sums) {
        *n = ((u32::from(*sum) * share + 32768) >> 16) as u8;
    }
}

/// The paint of a line around letters. Half of a stroke lies inside them, hidden by the letters themselves.
fn around(line: &Stroke) -> Paint {
    let mut paint = solid(&line.color);
    paint.set_style(PaintStyle::Stroke).set_stroke_width(line.width * 2.0).set_stroke_join(PaintJoin::Round);
    paint
}

/// A picture with a line around its shape: the shape in the line's colour, moved to every side, lies below it.
fn outlined(canvas: &Canvas, assets: &Assets, src: &str, r: Rect, line: &Stroke) {
    const SIDES: usize = 32;
    let sampling = SamplingOptions::new(FilterMode::Linear, MipmapMode::Nearest);
    let mut area = r;
    area.outset((line.width, line.width));
    resting(canvas, assets, &format!("{src} {} {}", line.width, line.color), area, area, |c| {
        let image = assets.image(src);
        let mut paint = Paint::default();
        paint.set_color_filter(color_filters::blend(color(&line.color), BlendMode::SrcIn));
        for side in 0..SIDES {
            let (sin, cos) = (side as f32 / SIDES as f32 * std::f32::consts::TAU).sin_cos();
            let moved = r.with_offset((cos * line.width, sin * line.width));
            c.draw_image_rect_with_sampling_options(&*image, None, moved, sampling, &paint);
        }
        c.draw_image_rect_with_sampling_options(&*image, None, r, sampling, &Paint::default());
    });
}

fn picture(canvas: &Canvas, assets: &Assets, src: &str, r: Rect, shown: Rect) {
    let sampling = SamplingOptions::new(FilterMode::Linear, MipmapMode::Nearest);
    resting(canvas, assets, src, r, shown, |c| {
        c.draw_image_rect_with_sampling_options(&*assets.image(src), None, r, sampling, &Paint::default());
    });
}

/// Fills `r` with a part of a picture that can be turned.
fn steered(canvas: &Canvas, image: &Image, r: Rect, view: View) {
    let (sx, sy) = (view.w / r.width(), view.h / r.height());
    let (sin, cos) = view.turn.to_radians().sin_cos();
    // From a point of the canvas to one of the picture.
    let taken = |x: f32, y: f32| {
        let (x, y) = ((x - r.center_x()) * sx, (y - r.center_y()) * sy);
        [view.x + x * cos - y * sin, view.y + x * sin + y * cos]
    };
    let m = canvas.local_to_device_as_3x3();
    if m.is_scale_translate() && m.scale_x() > 0.0 && m.scale_y() > 0.0 {
        // Read by loops of our own, which take an eighth of the time that Skia does, and only what is painted.
        let Some(clip) = canvas.device_clip_bounds() else { return };
        let whole: IRect = m.map_rect(r).0.round_out();
        let Some(seen) = IRect::intersect(&whole, &clip) else { return };
        let size = (seen.width() as usize, seen.height() as usize);
        let onto = |drawn: Image| {
            canvas.save();
            canvas.clip_rect(r, None, true);
            canvas.reset_matrix();
            canvas.draw_image(drawn, (seen.left, seen.top), None);
            canvas.restore();
        };
        if view.turn == 0.0 {
            // From the canvas itself, so that every part of it is the same however it is cut up for painting.
            let step = [f64::from(sx) / f64::from(m.scale_x()), f64::from(sy) / f64::from(m.scale_y())];
            let middle = [m.scale_x() * r.center_x() + m.translate_x(), m.scale_y() * r.center_y() + m.translate_y()];
            let first = [0, 1].map(|i| f64::from([view.x, view.y][i]) + (0.5 - f64::from(middle[i])) * step[i]);
            if let Some(drawn) = effects::scaled(image, size, (seen.left, seen.top), first, step) {
                return onto(drawn);
            }
        }
        let (kx, ky) = (1.0 / m.scale_x(), 1.0 / m.scale_y());
        let local = |x: f32, y: f32| taken((x - m.translate_x()) * kx, (y - m.translate_y()) * ky);
        let (left, top) = (seen.left as f32 + 0.5, seen.top as f32 + 0.5);
        let first = local(left, top);
        let way = |to: [f32; 2]| [to[0] - first[0], to[1] - first[1]];
        // Over a long way, so that nothing is lost by rounding.
        let (right, down) = (way(local(left + 1024.0, top)), way(local(left, top + 1024.0)));
        if let Some(drawn) = effects::window(image, size, first, right.map(|v| v / 1024.0), down.map(|v| v / 1024.0)) {
            return onto(drawn);
        }
    }
    let mut to_box = Matrix::translate((r.center_x(), r.center_y()));
    to_box.pre_scale((1.0 / sx, 1.0 / sy), None).pre_rotate(-view.turn, None).pre_translate((-view.x, -view.y));
    let sampling = if m.scale_x().hypot(m.skew_y()) < 0.99 * sx {
        SamplingOptions::new(FilterMode::Linear, MipmapMode::Linear)
    } else {
        SamplingOptions::from(CubicResampler::catmull_rom())
    };
    let mut paint = Paint::default();
    paint.set_shader(image.to_shader((TileMode::Mirror, TileMode::Mirror), sampling, &to_box));
    canvas.draw_rect(r, &paint);
}

/// Draws the picture `src` into `r`, of which only `shown` can be seen. While it is not scaled or turned, its pixels
/// are made once for its resting place and then moved by whole pixels.
fn resting(canvas: &Canvas, assets: &Assets, src: &str, r: Rect, shown: Rect, paint: impl Fn(&Canvas)) {
    let m = canvas.local_to_device_as_3x3();
    let scale = m.scale_x();
    let upright = m.is_scale_translate() && scale == m.scale_y() && scale >= 1.0 && scale.fract() == 0.0;
    let direct = || {
        canvas.save();
        paint(canvas);
        canvas.restore();
    };
    if !upright {
        return direct();
    }
    let mut seen = r;
    if !seen.intersect(shown) {
        return;
    }
    let ready = assets.shared.scaled.get(format!("{src} {r:?} {shown:?} {scale}"), || {
        let px: IRect = Matrix::scale((scale, scale)).map_rect(seen).0.round_out();
        let mut surface = surfaces::raster_n32_premul((px.width(), px.height()))?;
        let c = surface.canvas();
        c.translate((-px.left as f32, -px.top as f32)).scale((scale, scale));
        paint(c);
        Some((surface.image_snapshot(), Point::new(px.left as f32, px.top as f32)))
    });
    // Enlarged too far to be kept as pixels, the picture is painted where it is.
    let Some((image, at)) = &*ready else { return direct() };
    canvas.save();
    canvas.reset_matrix();
    canvas.draw_image(image, (at.x + m.translate_x().round(), at.y + m.translate_y().round()), None);
    canvas.restore();
}

/// The frame of a video that shows at this moment.
fn filmed(canvas: &Canvas, assets: &Assets, reel: &Reel, r: Rect, t: f64) {
    let (reels, rests) = (assets.reels.borrow(), assets.rests.borrow());
    let light = || rests.get(&reel_key(reel.light.as_deref().unwrap_or(reel)));
    let Some(image) = Some(()).filter(|()| assets.light.get()).and_then(|()| light()).or_else(|| reels.get(&reel_key(reel))) else {
        return;
    };
    let m = canvas.local_to_device_as_3x3();
    // The picture is that of a whole frame, also while it is painted at several times.
    if let Some(view) = reel.view(assets.frame.get().unwrap_or(t), assets.fps) {
        return steered(canvas, image, r, view);
    }
    let (x, y, w, h) = reel.crop.unwrap_or((0.0, 0.0, image.width() as f32, image.height() as f32));
    // One to one it is copied. Everything else that is not turned is made by loops of our own, which are several times faster.
    let (kx, ky) = (m.scale_x() * r.width() / w, m.scale_y() * r.height() / h);
    let is_copied = (kx - 1.0).abs().max((ky - 1.0).abs()) < 1e-4;
    if m.is_scale_translate() && kx > 0.0 && ky > 0.0 && !is_copied && r.width() > 0.0 && r.height() > 0.0 {
        return steered(canvas, image, r, View { x: x + w / 2.0, y: y + h / 2.0, w, h, turn: 0.0 });
    }
    let part = Rect::from_xywh(x, y, w, h);
    let shrinks = m.scale_x().hypot(m.skew_y()) * r.width() < w * 0.99;
    let sampling = if shrinks {
        SamplingOptions::new(FilterMode::Linear, MipmapMode::Linear)
    } else {
        SamplingOptions::from(CubicResampler::catmull_rom())
    };
    canvas.draw_image_rect_with_sampling_options(image, Some((&part, SrcRectConstraint::Strict)), r, sampling, &Paint::default());
}

/// Where the corners of a surface in the picture of a video are in its box `r`.
fn on_video(reel: &Reel, r: Rect, corners: [[f32; 2]; 4], t: f64, fps: f64) -> Quad {
    let (wide, high) = (reel.size.0 as f32, reel.size.1 as f32);
    let View { x, y, w, h, turn } = reel.view(t, fps).unwrap_or_else(|| {
        let (x, y, w, h) = reel.crop.unwrap_or((0.0, 0.0, wide, high));
        View { x: x + w / 2.0, y: y + h / 2.0, w, h, turn: 0.0 }
    });
    let (sin, cos) = turn.to_radians().sin_cos();
    corners.map(|corner| {
        let (dx, dy) = (corner[0] * wide - x, corner[1] * high - y);
        let own = [(dx * cos + dy * sin) / w * r.width(), (dy * cos - dx * sin) / h * r.height()];
        [f64::from(r.center_x() + own[0]), f64::from(r.center_y() + own[1])]
    })
}

/// Lays something on a surface in the picture of a video, which fills `r`. It is painted flat, as large as it is seen where it is
/// nearest, and then read from there in perspective: so everything a node can do works, and one that rests is painted once.
fn lay(canvas: &Canvas, assets: &Assets, pin: &Pin, reel: &Reel, r: Rect, t: f64) {
    /// More pixels than this would cost more than anybody sees.
    const MOST: f32 = (1 << 24) as f32;
    // The picture is that of a whole frame, also while it is painted at several times.
    let moment = assets.frame.get().unwrap_or(t);
    let spot = pin.spots.get(reel.nth(moment, assets.fps).min(pin.spots.len().saturating_sub(1)));
    let Some(corners) = spot.copied().flatten() else { return };
    let ctm = canvas.local_to_device_as_3x3();
    let device = on_video(reel, r, corners, moment, assets.fps).map(|[x, y]| {
        let at = ctm.map_point((x as f32, y as f32));
        [f64::from(at.x), f64::from(at.y)]
    });
    let Some(onto) = Sheet::from_box(pin.area.map(f64::from), device) else { return };
    // What reaches beyond the surface is on its plane too, but not so far that it would be beside the eye.
    let [x, y, w, h] = pin.area;
    let area = Rect::from_xywh(x, y, w, h);
    let mut room = bounds(&pin.node, t, &Matrix::default()).with_outset((1.0, 1.0));
    let corners_of = |room: Rect| {
        let mut corners = [[0.0; 2]; 4];
        for (to, from) in
            corners.iter_mut().zip([(room.left, room.top), (room.right, room.top), (room.right, room.bottom), (room.left, room.bottom)])
        {
            *to = onto.at([from.0.into(), from.1.into()])?;
        }
        is_flat(&corners).then_some(corners)
    };
    if room.is_empty() || !room.intersect(area.with_outset((w, h))) {
        return;
    }
    let mut seen = corners_of(room);
    if seen.is_none() && room.intersect(area) {
        seen = corners_of(room);
    }
    let Some(seen) = seen else { return };
    let [top, low, left, right] = sides(&seen).map(|side| side as f32);
    let k = (top.max(low) / room.width()).max(left.max(right) / room.height());
    let is_still = pin.node.is_static();
    // In a few sizes only: letters are set on whole pixels, so in a size that changes with every frame they would tremble. One that
    // rests need not be painted again either while the camera comes closer.
    let k = 2f32.powf((k.max(1e-3).log2() * 2.0).ceil() / 2.0);
    let k = k.min((MOST / (room.width() * room.height())).sqrt()).min(LARGEST / room.width().max(room.height()));
    let size = ((room.width() * k).ceil() as i32, (room.height() * k).ceil() as i32);
    let (across, down) = ([0, 1, 2, 3].map(|i| seen[i][0] as f32), [0, 1, 2, 3].map(|i| seen[i][1] as f32));
    let least = |all: [f32; 4]| all.into_iter().fold(f32::INFINITY, f32::min);
    let most = |all: [f32; 4]| all.into_iter().fold(f32::NEG_INFINITY, f32::max);
    let whole: IRect = Rect::new(least(across), least(down), most(across), most(down)).round_out();
    let part = canvas.device_clip_bounds().and_then(|clip| IRect::intersect(&clip, &whole)).filter(|part| !part.is_empty());
    let (Some(part), true) = (part, size.0 > 0 && size.1 > 0) else { return };
    let mut to = Matrix::scale((k, k));
    to.pre_translate((-room.left, -room.top));
    let key = format!("pin {k} {room:?} {}", serde_json::to_string(&pin.node).expect("nodes are plain data"));
    let flat = assets.finished(key, Some(t).filter(|_| !is_still), || {
        let mut surface = surfaces::raster_n32_premul(size)?;
        surface.canvas().concat(&to);
        draw(surface.canvas(), assets, &pin.node, t);
        rows::readable(&surface.image_snapshot())
    });
    let to_flat = Sheet([[k.into(), 0.0, f64::from(-room.left * k)], [0.0, k.into(), f64::from(-room.top * k)], [0.0, 0.0, 1.0]]);
    let (Some(flat), Some(back)) = (flat, onto.inverse().map(|back| back.then(to_flat))) else { return };
    let Some(mut reader) = Reader::new(&flat, Beyond::Nothing, part.width()) else { return };
    // On the far side of the horizon, everything has the other sign.
    let front = back.0[2].iter().zip([seen[0][0], seen[0][1], 1.0]).map(|(a, b)| a * b).sum::<f64>().signum();
    let place = |_: usize, xs: &mut [f32], ys: &mut [f32]| {
        for (x, y) in xs.iter_mut().zip(ys) {
            let (dx, dy) = (f64::from(*x) + f64::from(part.left), f64::from(*y) + f64::from(part.top));
            let [u, v, depth] = back.0.map(|[a, b, c]| a * dx + b * dy + c);
            (*x, *y) = if depth * front > 1e-12 { ((u / depth) as f32, (v / depth) as f32) } else { (-1e4, -1e4) };
        }
    };
    let Some(image) = rows::written([part.width(), part.height()], false, |y, row| reader.row(y, row, place)) else { return };
    let mut paint = Paint::default();
    paint.set_blend_mode(blend_of(&pin.node).filter(|_| !assets.light.get()).map_or(BlendMode::SrcOver, mode));
    canvas.save();
    canvas.clip_rect(r, None, true);
    canvas.reset_matrix();
    canvas.draw_image(image, (part.left, part.top), Some(&paint));
    canvas.restore();
}

fn shape(canvas: &Canvas, assets: &Assets, node: &Node, t: f64) {
    let r = Rect::from_xywh(node.x, node.y, node.w, node.h);
    match &node.shape {
        Shape::Group { children } => {
            for c in children {
                match &c.shape {
                    Shape::Image { src, outline: None }
                        if !assets.light.get() && node.clip.is_some() && c.is_static() && c.base == State::default() =>
                    {
                        picture(canvas, assets, src, Rect::from_xywh(c.x, c.y, c.w, c.h), r)
                    }
                    _ => draw(canvas, assets, c, t),
                }
            }
        }
        Shape::Rect { fill, radius, stroke, shadow } => {
            let body = RRect::new_rect_xy(r, *radius, *radius);
            if let Some(sh) = shadow {
                let own = RRect::new_rect_xy(Rect::from_wh(node.w, node.h), *radius, *radius);
                let scale = device_scale(canvas);
                let key = format!("{} {} {radius} {} {} {} {scale}", node.w, node.h, sh.dy, sh.blur, sh.color);
                let ready = assets
                    .shadows
                    .borrow_mut()
                    .entry(key)
                    .or_insert_with(|| {
                        cast(sh, *own.rect(), scale, |c| {
                            c.draw_rrect(own, &solid("#000000"));
                        })
                    })
                    .clone();
                canvas.save();
                if opaque(fill) {
                    // Only the rim shows; painting under the body is most of the work for a large window.
                    let hidden = r.with_inset((*radius + 1.0, *radius + 1.0));
                    if !hidden.is_empty() {
                        canvas.clip_rect(hidden, ClipOp::Difference, false);
                    }
                } else {
                    // As CSS `box-shadow`, which never shows inside the box.
                    canvas.clip_rrect(body, ClipOp::Difference, true);
                }
                if let Some((image, area)) = ready {
                    put(canvas, &image, area.with_offset((node.x, node.y)));
                }
                canvas.restore();
            }
            canvas.draw_rrect(body, &filled(fill, r));
            let drawn = node.at(t).drawn;
            if let Some(stroke) = stroke.as_ref().filter(|s| s.width > 0.0 && drawn < 1.0) {
                let inset = stroke.width / 2.0;
                let middle = (radius.min(node.w.min(node.h) / 2.0) - inset).max(0.0);
                let line = RRect::new_rect_xy(r.with_inset((inset, inset)), middle, middle);
                stroked(canvas, &SkPath::rrect(line, None), stroke, Line::default(), drawn);
            } else if let Some(stroke) = stroke.as_ref().filter(|s| s.width > 0.0) {
                let outer = radius.min(node.w.min(node.h) / 2.0);
                let inner = (outer - stroke.width).max(0.0);
                let hole = RRect::new_rect_xy(r.with_inset((stroke.width, stroke.width)), inner, inner);
                canvas.draw_drrect(body, hole, &solid(&stroke.color));
            }
        }
        Shape::Radials { fill: ground, layers } => {
            canvas.draw_rect(r, &solid(ground));
            for l in layers {
                let colors: Vec<Color> = l.stops.iter().map(|(_, c)| color(c)).collect();
                let stops: Vec<f32> = l.stops.iter().map(|(p, _)| *p).collect();
                let mut m = Matrix::translate((l.cx, l.cy));
                m.pre_scale((l.rx, l.ry), None);
                let shader =
                    gradient_shader::radial(Point::new(0.0, 0.0), 1.0, colors.as_slice(), stops.as_slice(), TileMode::Clamp, None, &m);
                let mut paint = Paint::default();
                paint.set_shader(shader).set_dither(true);
                canvas.draw_rect(r, &paint);
            }
        }
        Shape::Ellipse { fill, stroke } => {
            canvas.draw_oval(r, &filled(fill, r));
            if let Some(stroke) = stroke.as_ref().filter(|s| s.width > 0.0) {
                let line = r.with_inset((stroke.width / 2.0, stroke.width / 2.0));
                if !line.is_empty() {
                    stroked(canvas, &SkPath::oval(line, None), stroke, Line::default(), node.at(t).drawn);
                }
            }
        }
        Shape::Path { d, fill, view, stroke, line } => {
            canvas.translate((node.x, node.y));
            let path = scaled(SkPath::from_svg(d).expect("path data"), *view, node);
            canvas.draw_path(&path, &filled(fill, Rect::from_wh(node.w, node.h)));
            if let Some(stroke) = stroke.as_ref().filter(|s| s.width > 0.0) {
                stroked(canvas, &path, stroke, line.unwrap_or_default(), node.at(t).drawn.clamp(0.0, 1.0));
            }
        }
        Shape::Cover { amount, radius } => {
            canvas.clip_rrect(RRect::new_rect_xy(r, *radius, *radius), ClipOp::Intersect, true);
            let mut paint = Paint::default();
            paint.set_alpha_f(node.at(t).opacity);
            if let Some(blur) = image_filters::blur((*amount, *amount), TileMode::Mirror, None, None) {
                canvas.save_layer(&SaveLayerRec::default().bounds(&r).paint(&paint).backdrop(&blur).backdrop_tile_mode(TileMode::Mirror));
                canvas.restore();
            }
        }
        Shape::Text { font, size, ls, spans, outline, part } => {
            let set = Set { font, size: *size, ls: *ls, part: part.map(|part| (part.from, part.to)) };
            let r = part.map_or(r, |line| Rect::from_xywh(line.x, node.y, line.w, node.h));
            // The baseline as Chrome rounds it; Skia puts half of the letter spacing before the first glyph, CSS none.
            let p = assets.paragraph(set, spans, r, None);
            let line = &p.get_line_metrics()[0];
            let (ascent, descent) = (line.ascent.round() as f32, line.descent.round() as f32);
            let baseline = node.y + ((node.h - ascent - descent) / 2.0).floor() + ascent;
            let at = (r.left - ls / 2.0, baseline - p.alphabetic_baseline());
            if let Some(line) = outline.as_ref().filter(|line| line.width > 0.0) {
                assets.paragraph(set, spans, r, Some(line)).paint(canvas, at);
            }
            p.paint(canvas, at);
        }
        Shape::Image { src, outline } => match outline.as_ref().filter(|line| line.width > 0.0) {
            Some(line) => outlined(canvas, assets, src, r, line),
            None => picture(canvas, assets, src, r, r),
        },
        Shape::Video(reel) if reel.shows(t) => {
            if has_rest(assets, reel) {
                filmed(canvas, assets, reel, r, t);
            } else {
                shaded(canvas, assets, None, Some(r), |canvas| filmed(canvas, assets, reel, r, t));
            }
            node.pins.iter().for_each(|pin| lay(canvas, assets, pin, reel, r, t));
        }
        Shape::Video(_) => {}
        Shape::Passage { how, before, after } => pass(canvas, assets, how, [before, after], r, node.at(t).drawn, t),
        Shape::Svg { src } => {
            resting(canvas, assets, src, r, r, |c| {
                let (dom, own) = load_svg(&assets.base, src).expect("checked SVG");
                c.translate((node.x, node.y));
                c.scale((node.w / own.width, node.h / own.height));
                dom.render(c);
            });
        }
    }
}
