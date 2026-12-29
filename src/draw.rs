#![allow(deprecated)] // gradient_shader

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::{ensure, Context, Result};
use skia_safe::canvas::{SaveLayerRec, SrcRectConstraint};
use skia_safe::font_arguments::{variation_position::Coordinate, VariationPosition};
use skia_safe::paint::{Cap as PaintCap, Join as PaintJoin, Style as PaintStyle};
use skia_safe::textlayout::{FontCollection, Paragraph, ParagraphBuilder, ParagraphStyle, TextStyle, TypefaceFontProvider};
use skia_safe::{
    color_filters, dash_path_effect, gradient_shader, image_filters, surfaces, svg, BlendMode, Canvas, ClipOp, Color, CubicResampler, Data,
    FilterMode, FontArguments, FontMgr, FourByteTag, IRect, Image, Matrix, MipmapMode, Paint, Path as SkPath, PathMeasure, Point, RRect,
    Rect, RoundOut, SamplingOptions, TileMode, Typeface,
};

use crate::live::Kept;
use crate::model::{Fill, Font, Node, Reel, Shadow, Shape, Span, State, Stroke};
use crate::model::{Line, Tip};

/// The longest side of a picture, a film or a surface drawn ahead.
pub const LARGEST: f32 = 16384.0;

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
    let dom = svg::Dom::from_bytes(&read(base, src)?, FontMgr::default()).ok().with_context(|| format!("{src}: not an SVG"))?;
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
    format!("{} {}@{}", reel.src, reel.first, reel.at)
}

impl<'s> Assets<'s> {
    pub fn new(base: &Path, fonts: &BTreeMap<String, Font>, shared: &'s Shared) -> Result<Self> {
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
        })
    }

    /// `area` is the node's box, which a gradient spans.
    fn paragraph(&self, font: &str, size: f32, ls: f32, spans: &[Span], area: Rect, outline: Option<&Stroke>) -> std::rc::Rc<Paragraph> {
        let key = format!("{font}|{size}|{ls}|{area:?}|{outline:?}|{}", serde_json::to_string(spans).unwrap());
        let build = || std::rc::Rc::new(self.build(font, size, ls, spans, area, outline));
        self.paragraphs.borrow_mut().entry(key).or_insert_with(build).clone()
    }

    fn build(&self, font: &str, size: f32, ls: f32, spans: &[Span], area: Rect, outline: Option<&Stroke>) -> Paragraph {
        let mut builder = ParagraphBuilder::new(&ParagraphStyle::new(), self.fonts.clone());
        for span in spans {
            let mut style = TextStyle::new();
            style.set_font_families(&[font]).set_font_size(size).set_letter_spacing(ls);
            match &span.color {
                _ if outline.is_some() => style.set_foreground_paint(&around(outline.expect("just asked"))),
                Fill::Solid(hex) => style.set_color(color(hex)),
                gradient => style.set_foreground_paint(&filled(gradient, area)),
            };
            builder.push_style(&style).add_text(&span.text);
        }
        let mut paragraph = builder.build();
        paragraph.layout(f32::INFINITY);
        paragraph
    }

    /// The letters of `text` that the font cannot draw, each once.
    pub fn missing_letters(&self, font: &str, text: &str) -> String {
        let span = Span { text: text.into(), color: Fill::Solid("#000000".into()) };
        let missing = self.build(font, 16.0, 0.0, &[span], Rect::new_empty(), None).unresolved_codepoints();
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
        self.paragraph(font, size, ls, &[span], Rect::new_empty(), None).max_intrinsic_width()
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
    let s = node.at(t);
    if s.opacity <= 0.0 {
        return Rect::new_empty();
    }
    let mut r = match &node.shape {
        Shape::Group { children } => children.iter().fold(Rect::new_empty(), |mut acc, c| {
            acc.join(bounds(c, t, &Matrix::default()));
            acc
        }),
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
    if clips(node, &s) && !r.intersect(clip_rect(node, &s)) {
        return Rect::new_empty();
    }
    r.outset((s.blur * 3.0, s.blur * 3.0));
    if let Some(shadow) = &node.drop {
        grow_for_shadow(&mut r, shadow);
    }
    Matrix::concat(ctm, &transform(node, &s)).map_rect(r).0
}

/// Boxes that differ between two times.
pub fn damage(nodes: &[Node], before: f64, now: f64, ctm: &Matrix, into: &mut Vec<IRect>) {
    for node in nodes.iter().filter(|n| !n.is_static()) {
        let (a, b) = (node.at(before), node.at(now));
        if a.opacity <= 0.0 && b.opacity <= 0.0 {
            continue;
        }
        let filtered = b.blur > 0.0 || node.drop.is_some();
        match &node.shape {
            Shape::Group { children } if a == b && !filtered => {
                damage(children, before, now, &Matrix::concat(ctm, &transform(node, &b)), into);
            }
            _ => {
                let mut inner = Vec::new();
                if let Shape::Group { children } = &node.shape {
                    damage(children, before, now, &Matrix::default(), &mut inner);
                }
                let plays = matches!(&node.shape, Shape::Video(reel) if reel.shows(before) || reel.shows(now));
                if a != b || plays || !inner.is_empty() {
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
        let state = node.at(t);
        if state.opacity <= 0.0 {
            continue;
        }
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

pub fn draw(canvas: &Canvas, assets: &Assets, node: &Node, t: f64) {
    let s = node.at(t);
    if s.opacity <= 0.0 {
        return;
    }
    let depth = canvas.save();
    canvas.concat(&transform(node, &s));
    // A layer of its own would have nothing below that could be blurred.
    let layered = (s.opacity < 1.0 || s.blur > 0.0) && !matches!(node.shape, Shape::Cover { .. });
    if layered {
        let mut paint = Paint::default();
        paint.set_alpha_f(s.opacity);
        if s.blur > 0.0 {
            paint.set_image_filter(image_filters::blur((s.blur, s.blur), TileMode::Decal, None, None));
        }
        canvas.save_layer(&SaveLayerRec::default().paint(&paint));
    }
    if let (Some(d), Shape::Group { children }) = (&node.drop, &node.shape) {
        let content = children.iter().fold(Rect::new_empty(), |mut acc, c| {
            acc.join(bounds(c, t, &Matrix::default()));
            acc
        });
        if !content.is_empty() {
            if let Some((image, area)) = cast(d, content, device_scale(canvas), |c| children.iter().for_each(|n| draw(c, assets, n, t))) {
                put(canvas, &image, area);
            }
        }
    }
    if clips(node, &s) {
        let r = clip_rect(node, &s);
        let radius = node.clip.unwrap_or(0.0);
        canvas.clip_rrect(RRect::new_rect_xy(r, radius, radius), ClipOp::Intersect, true);
    }
    shape(canvas, assets, node, t);
    canvas.restore_to_count(depth);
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

fn shape(canvas: &Canvas, assets: &Assets, node: &Node, t: f64) {
    let r = Rect::from_xywh(node.x, node.y, node.w, node.h);
    match &node.shape {
        Shape::Group { children } => {
            for c in children {
                match &c.shape {
                    Shape::Image { src, outline: None } if node.clip.is_some() && c.is_static() && c.base == State::default() => {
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
        Shape::Text { font, size, ls, spans, outline } => {
            // The baseline as Chrome rounds it; Skia puts half of the letter spacing before the first glyph, CSS none.
            let p = assets.paragraph(font, *size, *ls, spans, r, None);
            let line = &p.get_line_metrics()[0];
            let (ascent, descent) = (line.ascent.round() as f32, line.descent.round() as f32);
            let baseline = node.y + ((node.h - ascent - descent) / 2.0).floor() + ascent;
            let at = (node.x - ls / 2.0, baseline - p.alphabetic_baseline());
            if let Some(line) = outline.as_ref().filter(|line| line.width > 0.0) {
                assets.paragraph(font, *size, *ls, spans, r, Some(line)).paint(canvas, at);
            }
            p.paint(canvas, at);
        }
        Shape::Image { src, outline } => match outline.as_ref().filter(|line| line.width > 0.0) {
            Some(line) => outlined(canvas, assets, src, r, line),
            None => picture(canvas, assets, src, r, r),
        },
        Shape::Video(reel) => {
            let reels = assets.reels.borrow();
            let Some(image) = reels.get(&reel_key(reel)).filter(|_| reel.shows(t)) else { return };
            let m = canvas.local_to_device_as_3x3();
            let (x, y, w, h) = reel.crop.unwrap_or((0.0, 0.0, image.width() as f32, image.height() as f32));
            let part = Rect::from_xywh(x, y, w, h);
            let shrinks = m.scale_x().hypot(m.skew_y()) * r.width() < w * 0.99;
            let sampling = if shrinks {
                SamplingOptions::new(FilterMode::Linear, MipmapMode::Linear)
            } else {
                SamplingOptions::from(CubicResampler::catmull_rom())
            };
            canvas.draw_image_rect_with_sampling_options(image, Some((&part, SrcRectConstraint::Strict)), r, sampling, &Paint::default());
        }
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
