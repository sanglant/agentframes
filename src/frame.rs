use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use multiversion::multiversion;
use skia_safe::canvas::SrcRectConstraint;
use skia_safe::{
    surfaces, AlphaType, Color, ColorType, FilterMode, IRect, Image, ImageInfo, Matrix, MipmapMode, Paint, Rect, RoundOut, SamplingOptions,
};

use crate::draw::{adjusts, bounds, covers, damage, draw, reel_key, Assets, Shared};
use crate::model::{Film, Node, Reel, Scene, VideoLayer};
use crate::tiles::Tiles;
use crate::video::{Decoder, Player};

/// BGRA pixels that are repainted only where the layers changed.
struct Plate<'a> {
    nodes: &'a [Node],
    /// The leading layers that never move, painted once.
    still: Arc<Vec<u8>>,
    moving: &'a [Node],
    px: Vec<u8>,
    w: usize,
    h: usize,
    ctm: Matrix,
}

#[allow(clippy::too_many_arguments)]
fn paint(px: &mut [u8], w: usize, h: usize, ctm: &Matrix, area: IRect, clear: bool, assets: &Assets, nodes: &[Node], t: f64) {
    let info = ImageInfo::new((w as i32, h as i32), ColorType::BGRA8888, AlphaType::Premul, None);
    let mut surface = surfaces::wrap_pixels(&info, px, w * 4, None).unwrap();
    let canvas = surface.canvas();
    canvas.clip_irect(area, None);
    if clear {
        canvas.clear(Color::TRANSPARENT);
    }
    canvas.concat(ctm);
    assets.screen.set(Some(IRect::from_wh(w as i32, h as i32)));
    for node in nodes {
        if bounds(node, t, ctm).intersects(Rect::from(area)) {
            draw(canvas, assets, node, t);
        }
    }
}

impl<'a> Plate<'a> {
    fn new(nodes: &'a [Node], w: usize, h: usize, ctm: Matrix, assets: &Assets) -> Self {
        let split = nodes.iter().position(|n| !n.is_static()).unwrap_or(nodes.len());
        let still = assets.shared.plates.get(format!("{w} {}", serde_json::to_string(&nodes[..split]).unwrap()), || {
            let mut still = vec![0; w * h * 4];
            paint(&mut still, w, h, &ctm, IRect::from_wh(w as i32, h as i32), true, assets, &nodes[..split], 0.0);
            still
        });
        Plate { nodes, px: still.to_vec(), still, moving: &nodes[split..], w, h, ctm }
    }

    fn update(&mut self, before: Option<f64>, t: f64, assets: &Assets) -> Vec<IRect> {
        let screen = IRect::from_wh(self.w as i32, self.h as i32);
        let mut dirty = Vec::new();
        match before {
            None => dirty.push(screen),
            Some(b) => damage(self.moving, b, t, &self.ctm, &mut dirty),
        }
        let mut dirty = merge(dirty, screen);
        // What is blurred or changed by effects changes with everything that they read.
        let mut changed = Vec::new();
        covers(self.moving, t, &self.ctm, &mut changed);
        let mut read: Vec<IRect> = changed.iter().map(|(area, around)| area.with_outset((*around, *around)).round_out()).collect();
        loop {
            let before = read.len();
            read.retain(|area| {
                let is_met = dirty.iter().any(|r| IRect::intersects(r, area));
                dirty.extend(is_met.then_some(*area));
                !is_met
            });
            if read.len() == before {
                break;
            }
            dirty = merge(dirty, screen);
        }
        for r in &dirty {
            for y in r.top as usize..r.bottom as usize {
                let row = (y * self.w + r.left as usize) * 4..(y * self.w + r.right as usize) * 4;
                self.px[row.clone()].copy_from_slice(&self.still[row]);
            }
            paint(&mut self.px, self.w, self.h, &self.ctm, *r, false, assets, self.moving, t);
        }
        dirty
    }
}

/// Frame `i` of a scene, or only this area of it in pixels of the film, `width` pixels wide.
pub fn quick(
    film: &Film,
    scene: &Scene,
    base: &Path,
    i: usize,
    width: usize,
    area: Rect,
    is_clear: bool,
    assets: &Assets,
) -> Result<Image> {
    let t = scene.phase + i as f64 / film.fps;
    let mut reels: Vec<&Reel> = Vec::new();
    for node in scene.under.iter().chain(&scene.over) {
        node.reels(&mut |reel| reels.extend(Some(reel).filter(|reel| reel.shows(t) && !reels.contains(reel))));
    }
    // Every file is read by a program of its own, so they are asked for at the same time.
    let recording = scene.video.as_ref().map(|v| {
        let whole = Some((0.0, 0.0, v.w as f32, v.h as f32));
        Reel {
            src: v.src.clone(),
            at: 0.0,
            seconds: f64::MAX,
            size: (v.w, v.h),
            first: v.first,
            crop: whole,
            matrix: v.matrix,
            plays: None,
            views: Vec::new(),
        }
    });
    let still = |reel: &Reel, n: usize| Player::still(&base.join(&reel.src), reel, n, film.fps).with_context(|| reel.src.clone());
    let (shown, below) = std::thread::scope(|scope| {
        let running: Vec<_> =
            reels.iter().map(|reel| scope.spawn(|| Ok((reel_key(reel), still(reel, reel.frame(t, film.fps))?)))).collect();
        let below = recording.as_ref().map(|reel| still(reel, reel.first + i)).transpose();
        let shown = running.into_iter().map(|one| one.join().expect("reading a video does not panic")).collect::<Result<Vec<_>>>();
        (shown, below)
    });
    assets.reels.borrow_mut().extend(shown?);

    let below = below?;
    let smooth = SamplingOptions::new(FilterMode::Linear, MipmapMode::Linear);
    let painted = |area: Rect, width: usize| {
        let k = width as f32 / area.width();
        let height = (area.height() * k).round().max(1.0) as i32;
        let mut surface = surfaces::raster_n32_premul((width as i32, height)).context("the picture is too large")?;
        let canvas = surface.canvas();
        canvas.clear(if is_clear { Color::TRANSPARENT } else { Color::BLACK });
        canvas.scale((k, k));
        canvas.translate((-area.left, -area.top));
        let whole = Rect::from_wh(film.width as f32, film.height as f32);
        assets.screen.set(Some(canvas.local_to_device_as_3x3().map_rect(whole).0.round()));
        scene.under.iter().for_each(|node| draw(canvas, assets, node, t));
        if let (Some(image), Some(v)) = (&below, &scene.video) {
            let area = Rect::from_xywh(v.x as f32, v.y as f32, v.w as f32, v.h as f32);
            canvas.draw_image_rect_with_sampling_options(image, None, area, smooth, &Paint::default());
        }
        scene.over.iter().for_each(|node| draw(canvas, assets, node, t));
        anyhow::Ok(surface.image_snapshot())
    };
    let whole = Rect::from_wh(film.width as f32, film.height as f32);
    if area == whole || !(adjusts(&scene.under, t) || adjusts(&scene.over, t)) {
        return painted(area, width);
    }
    // Effects on what lies below need all of it, so the part is cut out of the whole picture. That is not as sharp from close up.
    let k = (width as f32 / area.width()).min((WIDEST / whole.width()).max(1.0));
    let image = painted(whole, (whole.width() * k).round() as usize)?;
    let k = image.width() as f32 / whole.width();
    let height = (area.height() * width as f32 / area.width()).round().max(1.0) as i32;
    let mut surface = surfaces::raster_n32_premul((width as i32, height)).context("the picture is too large")?;
    let part = Rect::from_xywh(area.left * k, area.top * k, area.width() * k, area.height() * k);
    let paint = Paint::default();
    let all = Rect::from_wh(width as f32, height as f32);
    surface.canvas().draw_image_rect_with_sampling_options(&image, Some((&part, SrcRectConstraint::Fast)), all, smooth, &paint);
    Ok(surface.image_snapshot())
}

/// How wide a picture is made of which only a part is asked for, in pixels.
const WIDEST: f32 = 3840.0;

/// Even-aligned boxes inside the screen; overlapping ones are joined.
fn merge(rects: Vec<IRect>, screen: IRect) -> Vec<IRect> {
    let mut out: Vec<IRect> = Vec::new();
    for r in rects {
        let Some(r) = IRect::intersect(&r, &screen) else { continue };
        let mut r = IRect::new(r.left & !1, r.top & !1, (r.right + 1) & !1, (r.bottom + 1) & !1);
        while let Some(i) = out.iter().position(|o| IRect::intersects(o, &r)) {
            let o = out.swap_remove(i);
            r = IRect::new(r.left.min(o.left), r.top.min(o.top), r.right.max(o.right), r.bottom.max(o.bottom));
        }
        out.push(r);
    }
    out
}

const TILE: usize = 32;

/// A moving picture among the layers. Its file is opened when it is first seen.
struct Playing<'a> {
    reel: &'a Reel,
    file: PathBuf,
    player: Option<Player>,
    /// The frame of the file that was read last.
    last: usize,
}

impl Playing<'_> {
    /// Puts the frame of this moment where `draw` finds it.
    fn advance(&mut self, t: f64, fps: f64, assets: &Assets) -> Result<()> {
        let key = reel_key(self.reel);
        if !self.reel.shows(t) {
            self.player = None;
            assets.reels.borrow_mut().remove(&key);
            return Ok(());
        }
        let frame = self.reel.frame(t, fps);
        if assets.shared.is_live {
            let image = Player::still(&self.file, self.reel, frame, fps).with_context(|| self.reel.src.clone())?;
            assets.reels.borrow_mut().insert(key, image);
            return Ok(());
        }
        let player = match &mut self.player {
            Some(_) if frame == self.last => return Ok(()),
            Some(player) => player,
            none => none.insert(Player::open(&self.file, self.reel, frame, fps)?),
        };
        self.last = frame;
        let image = player.frame().with_context(|| self.reel.src.clone())?;
        assets.reels.borrow_mut().insert(key, image);
        Ok(())
    }
}

pub struct SceneRenderer<'a> {
    scene: &'a Scene,
    fps: f64,
    scale: usize,
    w: usize,
    h: usize,
    assets: Assets<'a>,
    under: Plate<'a>,
    over: Plate<'a>,
    /// The under plate as BT.709 4:2:0.
    ground: Vec<u8>,
    /// Ground and video, without the over plate.
    base: Vec<u8>,
    out: Vec<u8>,
    changed: Tiles,
    video: Option<(Decoder, Tiles, Upscaler)>,
    reels: Vec<Playing<'a>>,
    before: Option<f64>,
    pub painted_px: u64,
}

impl<'a> SceneRenderer<'a> {
    /// `frames` is the part of the scene that will be asked for, in order.
    pub fn new(
        film: &Film,
        scene: &'a Scene,
        base: &Path,
        scale: usize,
        frames: std::ops::Range<usize>,
        shared: &'a Shared,
    ) -> Result<Self> {
        let (w, h) = (film.width * scale, film.height * scale);
        let ctm = Matrix::scale((scale as f32, scale as f32));
        let assets = Assets::new(base, &film.fonts, film.fps, shared)?;
        let open = |v: &VideoLayer| {
            let (src, first) = (base.join(&v.src), v.first + frames.start);
            let decoder = if shared.is_live {
                Decoder::still(&src, first, film.fps, v)?
            } else {
                Decoder::open(&src, first, frames.len(), film.fps, v)?
            };
            anyhow::Ok((decoder, Tiles::new(v.w, v.h, TILE), Upscaler::new(scale)))
        };
        let video = scene.video.as_ref().map(open).transpose()?;
        let mut reels: Vec<Playing> = Vec::new();
        for node in scene.under.iter().chain(&scene.over) {
            node.reels(&mut |reel| {
                // The same picture twice at one time is read once.
                if !reels.iter().any(|playing| playing.reel == reel) {
                    reels.push(Playing { reel, file: base.join(&reel.src), player: None, last: 0 });
                }
            });
        }
        Ok(SceneRenderer {
            scene,
            fps: film.fps,
            scale,
            w,
            h,
            under: Plate::new(&scene.under, w, h, ctm, &assets),
            over: Plate::new(&scene.over, w, h, ctm, &assets),
            assets,
            ground: vec![0; w * h * 3 / 2],
            base: vec![0; w * h * 3 / 2],
            out: vec![0; w * h * 3 / 2],
            changed: Tiles::new(w, h, TILE),
            video,
            reels,
            before: None,
            painted_px: 0,
        })
    }

    pub fn pixels(&self) -> &[u8] {
        &self.out
    }

    pub fn advance(&mut self, i: usize) -> Result<()> {
        let t = self.scene.phase + i as f64 / self.fps;
        let (w, h) = (self.w, self.h);
        for playing in &mut self.reels {
            playing.advance(t, self.fps, &self.assets)?;
        }
        let under = self.under.update(self.before, t, &self.assets);
        let over = self.over.update(self.before, t, &self.assets);
        self.painted_px += under.iter().chain(&over).map(|r| (r.width() * r.height()) as u64).sum::<u64>();
        self.changed.clear();
        over.iter().for_each(|r| self.changed.mark(*r));
        for r in &under {
            to_yuv(&self.under.px, &mut self.ground, w, h, *r);
            copy_yuv(&self.ground, &mut self.base, w, h, *r);
            self.changed.mark(*r);
        }
        if let (Some((decoder, tiles, upscaler)), Some(v)) = (&mut self.video, &self.scene.video) {
            tiles.clear();
            decoder.next(tiles)?;
            let k = self.scale as i32;
            let (vx, vy) = (v.x as i32, v.y as i32);
            for r in &under {
                // The ground was just painted over the recording here.
                tiles.mark(IRect::new(r.left / k - vx, r.top / k - vy, r.right / k + 1 - vx, r.bottom / k + 1 - vy));
            }
            let slot = IRect::from_wh(v.w as i32, v.h as i32);
            for r in tiles.runs() {
                // The filter reads two pixels around, so their squares change too.
                let r = IRect::intersect(&r.with_outset((4, 4)), &slot).unwrap();
                upscaler.draw(decoder.frame(), v, r, &mut self.base, w, h);
                self.changed.mark(IRect::new((r.left + vx) * k, (r.top + vy) * k, (r.right + vx) * k, (r.bottom + vy) * k));
            }
        }
        self.before = Some(t);

        let screen = IRect::from_wh(w as i32, h as i32);
        let visible = self.over.nodes.iter().map(|n| bounds(n, t, &self.over.ctm)).filter(|b| !b.is_empty());
        let visible = merge(visible.map(|b| b.round_out()).collect(), screen);
        for r in self.changed.runs() {
            copy_yuv(&self.base, &mut self.out, w, h, r);
            for part in visible.iter().filter_map(|v| IRect::intersect(v, &r)) {
                blend_yuv(&self.over.px, &mut self.out, w, h, part);
            }
        }
        Ok(())
    }
}

/// Copies an even-aligned box between two 4:2:0 frames.
fn copy_yuv(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: IRect) {
    let (l, t, right, b) = (r.left as usize, r.top as usize, r.right as usize, r.bottom as usize);
    let mut plane = |from: usize, w: usize, rows: std::ops::Range<usize>, cols: std::ops::Range<usize>| {
        for y in rows {
            let row = from + y * w + cols.start..from + y * w + cols.end;
            dst[row.clone()].copy_from_slice(&src[row]);
        }
    };
    plane(0, w, t..b, l..right);
    plane(w * h, w / 2, t / 2..b / 2, l / 2..right / 2);
    plane(w * h * 5 / 4, w / 2, t / 2..b / 2, l / 2..right / 2);
}

/// Whole-number enlargement with a bicubic filter (a = -0.6, as in FFmpeg).
struct Upscaler {
    n: usize,
    /// Per output phase: the first source pixel it reads, relative to its own, and four weights that add up to 128.
    phases: Vec<(isize, [i32; 4])>,
    /// Rows already enlarged sideways, times 64: times 128 overflows where the filter overshoots white.
    wide: Vec<i16>,
}

impl Upscaler {
    fn new(n: usize) -> Self {
        let kernel = |x: f64| {
            let (x, a) = (x.abs(), -0.6);
            if x < 1.0 {
                (a + 2.0) * x.powi(3) - (a + 3.0) * x * x + 1.0
            } else {
                a * x.powi(3) - 5.0 * a * x * x + 8.0 * a * x - 4.0 * a
            }
        };
        let phase = |p: usize| {
            let at = (p as f64 + 0.5) / n as f64 - 0.5;
            let first = at.floor() as isize - 1;
            let mut weights = [0, 1, 2, 3].map(|k| (kernel(at - (first + k) as f64) * 128.0).round() as i32);
            let largest = if weights[1] >= weights[2] { 1 } else { 2 };
            weights[largest] += 128 - weights.iter().sum::<i32>();
            (first, weights)
        };
        Upscaler { n, phases: (0..n).map(phase).collect(), wide: Vec::new() }
    }

    /// Draws box `r` of the recording (even-aligned, source pixels) into a frame of `w` x `h`.
    fn draw(&mut self, src: &[u8], v: &VideoLayer, r: IRect, dst: &mut [u8], w: usize, h: usize) {
        let luma = v.w * v.h;
        let (l, t, right, b) = (r.left as usize, r.top as usize, r.right as usize, r.bottom as usize);
        let n = self.n;
        enlarge(self, &src[..luma], v.w, v.h, l..right, t..b, &mut dst[..w * h], w, (v.x * n, v.y * n));
        for (from, to) in [(luma, w * h), (luma * 5 / 4, w * h * 5 / 4)] {
            let (s, d) = (&src[from..from + luma / 4], &mut dst[to..to + w * h / 4]);
            enlarge(self, s, v.w / 2, v.h / 2, l / 2..right / 2, t / 2..b / 2, d, w / 2, (v.x * n / 2, v.y * n / 2));
        }
    }
}

/// One plane of `Upscaler::draw`.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
#[allow(clippy::too_many_arguments)]
fn enlarge(
    up: &mut Upscaler,
    src: &[u8],
    sw: usize,
    sh: usize,
    cols: std::ops::Range<usize>,
    rows: std::ops::Range<usize>,
    dst: &mut [u8],
    dw: usize,
    at: (usize, usize),
) {
    let n = up.n;
    if n == 1 {
        for y in rows {
            let to = (at.1 + y) * dw + at.0;
            dst[to + cols.start..to + cols.end].copy_from_slice(&src[y * sw + cols.start..y * sw + cols.end]);
        }
        return;
    }
    let span = cols.len() * n;
    let lines = rows.len() + 4;
    up.wide.resize(span * lines, 0);
    // The column box with two pixels of margin, edges repeated.
    let mut line = vec![0i32; cols.len() + 4];
    let mut part = vec![0i16; cols.len()];
    for (k, wide) in up.wide.chunks_exact_mut(span).enumerate() {
        let y = (rows.start + k).saturating_sub(2).min(sh - 1);
        let row = &src[y * sw..(y + 1) * sw];
        for (p, s) in line[2..].iter_mut().zip(&row[cols.start..]) {
            *p = *s as i32;
        }
        for i in [0, 1, cols.len() + 2, cols.len() + 3] {
            line[i] = row[(cols.start + i).saturating_sub(2).min(sw - 1)] as i32;
        }
        for (p, (first, c)) in up.phases.iter().enumerate() {
            let taps = &line[(first + 2) as usize..];
            for (o, s) in part.iter_mut().zip(taps.windows(4)) {
                *o = (c[0] * s[0] + c[1] * s[1] + c[2] * s[2] + c[3] * s[3] + 1 >> 1) as i16;
            }
            for (o, s) in wide.chunks_exact_mut(n).zip(&part) {
                o[p] = *s;
            }
        }
    }
    for (k, y) in rows.enumerate() {
        for (p, (first, c)) in up.phases.iter().enumerate() {
            let row = |j: usize| {
                let at = ((k + 2 + j) as isize + first) as usize * span;
                &up.wide[at..at + span]
            };
            let (r0, r1, r2, r3) = (row(0), row(1), row(2), row(3));
            let to = (at.1 + y * n + p) * dw + at.0 + cols.start * n;
            for (x, d) in dst[to..to + span].iter_mut().enumerate() {
                let sum = c[0] * r0[x] as i32 + c[1] * r1[x] as i32 + c[2] * r2[x] as i32 + c[3] * r3[x] as i32;
                *d = ((sum + 4096) >> 13).clamp(0, 255) as u8;
            }
        }
    }
}

// BT.709 limited range in 16.16 fixed point.
#[inline(always)]
fn luma(b: i32, g: i32, r: i32) -> i32 {
    11966 * r + 40254 * g + 4064 * b
}
#[inline(always)]
fn cb(b: i32, g: i32, r: i32) -> i32 {
    -6596 * r - 22189 * g + 28784 * b
}
#[inline(always)]
fn cr(b: i32, g: i32, r: i32) -> i32 {
    28784 * r - 26145 * g - 2639 * b
}

/// Sum of a 2x2 block for one channel.
#[inline(always)]
fn quad(a: &[u8], b: &[u8], x: usize, c: usize) -> i32 {
    a[x * 8 + c] as i32 + a[x * 8 + 4 + c] as i32 + b[x * 8 + c] as i32 + b[x * 8 + 4 + c] as i32
}

#[inline(always)]
fn rows(px: &[u8], w: usize, r: IRect, y: usize) -> &[u8] {
    &px[(y * w + r.left as usize) * 4..(y * w + r.right as usize) * 4]
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn to_yuv(px: &[u8], out: &mut [u8], w: usize, h: usize, r: IRect) {
    let (oy, chroma) = out.split_at_mut(w * h);
    let (ou, ov) = chroma.split_at_mut(w * h / 4);
    let (left, right) = (r.left as usize, r.right as usize);
    for y in r.top as usize..r.bottom as usize {
        for (d, s) in oy[y * w + left..y * w + right].iter_mut().zip(rows(px, w, r, y).chunks_exact(4)) {
            *d = ((luma(s[0] as i32, s[1] as i32, s[2] as i32) + (16 << 16) + 32768) >> 16) as u8;
        }
    }
    for y in (r.top as usize..r.bottom as usize).step_by(2) {
        let (a, b) = (rows(px, w, r, y), rows(px, w, r, y + 1));
        let at = y / 2 * (w / 2);
        let us = &mut ou[at + left / 2..at + right / 2];
        let vs = &mut ov[at + left / 2..at + right / 2];
        for (x, (u, v)) in us.iter_mut().zip(vs).enumerate() {
            let (bb, gg, rr) = (quad(a, b, x, 0), quad(a, b, x, 1), quad(a, b, x, 2));
            *u = ((cb(bb, gg, rr) + (512 << 16) + 131072) >> 18) as u8;
            *v = ((cr(bb, gg, rr) + (512 << 16) + 131072) >> 18) as u8;
        }
    }
}

/// Source-over of premultiplied BGRA on the YUV frame. YUV is affine in RGB, so this equals blending in RGB.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn blend_yuv(px: &[u8], out: &mut [u8], w: usize, h: usize, r: IRect) {
    let (oy, chroma) = out.split_at_mut(w * h);
    let (ou, ov) = chroma.split_at_mut(w * h / 4);
    let (left, right) = (r.left as usize, r.right as usize);
    for y in r.top as usize..r.bottom as usize {
        for (d, s) in oy[y * w + left..y * w + right].iter_mut().zip(rows(px, w, r, y).chunks_exact(4)) {
            let a = s[3] as i32;
            let ink = luma(s[0] as i32, s[1] as i32, s[2] as i32) + ((16 * a) << 16) / 255;
            *d = ((ink + ((*d as i32 * (255 - a)) << 16) / 255 + 32768) >> 16) as u8;
        }
    }
    for y in (r.top as usize..r.bottom as usize).step_by(2) {
        let (a, b) = (rows(px, w, r, y), rows(px, w, r, y + 1));
        let at = y / 2 * (w / 2);
        let us = &mut ou[at + left / 2..at + right / 2];
        let vs = &mut ov[at + left / 2..at + right / 2];
        for (x, (u, v)) in us.iter_mut().zip(vs).enumerate() {
            let (bb, gg, rr, aa) = (quad(a, b, x, 0), quad(a, b, x, 1), quad(a, b, x, 2), quad(a, b, x, 3) as i64);
            let mix = |ink: i32, d: u8| {
                let base = (128 * aa + d as i64 * (1020 - aa)) * 65536 / 255;
                ((ink as i64 + base + 131072) >> 18) as u8
            };
            *u = mix(cb(bb, gg, rr), *u);
            *v = mix(cr(bb, gg, rr), *v);
        }
    }
}
