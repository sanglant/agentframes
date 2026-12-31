//! The pictures are cut, torn or taken apart like paper.

use std::ops::Range;

use multiversion::multiversion;
use skia_safe::canvas::SrcRectConstraint;
use skia_safe::{surfaces, Canvas, Color, Color4f, Image, Matrix, Paint, PaintJoin, PaintStyle, Path, PathBuilder, Point, Rect};

use super::edge::{covering, outline};
use super::{end, size, smooth, way, Dice, Spec};
use crate::effects::motion::swing;
use crate::effects::rows::{line, readable, spread_light, written, Beyond, Bytes, Coarse, Points, Taker, Way};
use crate::effects::{choice, color, number, paint, switch, WHOLE};

/// What lies where: the first colour stands for paper or a border, the others for pictures. What no path covers is the ground.
const PAPER: Color4f = Color4f::new(1.0, 0.0, 0.0, 1.0);
const FIRST: Color4f = Color4f::new(0.0, 1.0, 0.0, 1.0);
const SECOND: Color4f = Color4f::new(0.0, 0.0, 1.0, 1.0);

struct Shadow {
    dark: f32,
    soft: f32,
    down: f32,
}

/// The ground with everything on it that the picture `places` tells of, and the shadow of all of it.
fn laid(ground: &Image, places: &Image, pictures: [(&Image, Way); 2], paper: [f32; 4], shadow: &Shadow) -> Option<Image> {
    let size = [ground.width(), ground.height()];
    let ground = readable(ground)?;
    let [first, second] = [readable(pictures[0].0)?, readable(pictures[1].0)?];
    let mut takers = [Taker::new(&first, Beyond::Mirror, size[0])?, Taker::new(&second, Beyond::Mirror, size[0])?];
    let mut dark = if shadow.dark > 0.0 { Some(Shades::new(places, shadow)?) } else { None };
    let (ground, places) = (Bytes::of(&ground)?, Bytes::of(places)?);
    let mut rows = [(); 3].map(|_| Points::row(size[0]));
    written(size, false, |y, row| {
        ground.points(y, row);
        let [place, a, b] = &mut rows;
        places.points(y, place);
        if let Some(dark) = &mut dark {
            shaded(row, dark.row(y), shadow.dark);
        }
        for ((used, taker), (to, (_, way))) in
            covered_by(place).into_iter().zip(&mut takers).zip([&mut *a, &mut *b].into_iter().zip(&pictures))
        {
            taker.part(y, way, to, used);
        }
        put_together(row, place, a, b, paper);
    })
}

/// How dark the shadow is at each point, from a small copy.
struct Shades {
    all: Coarse,
    line: Vec<f32>,
    down: usize,
}

impl Shades {
    fn new(places: &Image, shadow: &Shadow) -> Option<Shades> {
        let soft = readable(&spread_light(places, shadow.soft)?)?;
        let from = Bytes::of(&soft)?;
        let opacity = (0..soft.height() as usize).flat_map(|y| from.row(y).as_chunks::<4>().0).map(|point| f32::from(point[3]) / 255.0);
        let step = places.width() as f32 / soft.width() as f32;
        let all = Coarse::new(opacity.collect(), soft.width() as usize, step, (step - 1.0) / 2.0, places.width() as usize);
        Some(Shades { all, line: line(places.width()), down: shadow.down.round() as usize })
    }

    fn row(&mut self, y: usize) -> &[f32] {
        self.all.row(y.saturating_sub(self.down), &mut self.line);
        &self.line
    }
}

/// The blocks of a row that show anything of the first and of the second picture.
fn covered_by(place: &[Points]) -> [Range<usize>; 2] {
    let range = |of: fn(&Points) -> &[f32; 16]| {
        let any = |points: &Points| of(points).iter().fold(0.0f32, |most, share| most.max(*share)) > 0.0;
        let first = place.iter().position(any).unwrap_or(place.len());
        first..place.iter().rposition(any).map_or(first, |last| last + 1)
    };
    [range(|points| &points.g), range(|points| &points.b)]
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn shaded(row: &mut [Points], shade: &[f32], dark: f32) {
    Points::change_with(row, [shade], |c, [shade]| {
        let stays = 1.0 - shade * dark;
        [c[0] * stays, c[1] * stays, c[2] * stays, 1.0 - (1.0 - c[3]) * stays]
    });
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn put_together(row: &mut [Points], place: &[Points], a: &[Points], b: &[Points], paper: [f32; 4]) {
    for (((points, place), a), b) in row.iter_mut().zip(place).zip(a).zip(b) {
        let ground = points.clone();
        let one = |ground: &[f32; 16], a: &[f32; 16], b: &[f32; 16], paper: f32| {
            let mut to = [0.0; 16];
            for i in 0..16 {
                to[i] = ground[i] * (1.0 - place.a[i]) + paper * place.r[i] + a[i] * place.g[i] + b[i] * place.b[i];
            }
            to
        };
        points.r = one(&ground.r, &a.r, &b.r, paper[0] * paper[3]);
        points.g = one(&ground.g, &a.g, &b.g, paper[1] * paper[3]);
        points.b = one(&ground.b, &a.b, &b.b, paper[2] * paper[3]);
        points.a = one(&ground.a, &a.a, &b.a, paper[3]);
    }
}

fn filled(of: Color4f) -> Paint {
    let mut paint = Paint::new(of, None);
    paint.set_anti_alias(true);
    paint
}

/// Goes from 0 beyond 1 and back to it.
fn popped(x: f32, bounce: f32) -> f32 {
    let (x, more) = (x - 1.0, bounce * 3.4);
    1.0 + x * x * ((more + 1.0) * x + more)
}

/// The middles of the shapes along the longer side of the picture and across it. The last one comes on top.
const SEATS: [&[[f32; 2]]; 5] = [
    &[[0.5, 0.5]],
    &[[0.3, 0.45], [0.7, 0.55]],
    &[[0.21, 0.42], [0.79, 0.38], [0.5, 0.6]],
    &[[0.2, 0.36], [0.62, 0.3], [0.38, 0.68], [0.8, 0.64]],
    &[[0.16, 0.32], [0.84, 0.3], [0.24, 0.74], [0.76, 0.72], [0.5, 0.5]],
];

pub const SHAPE_CUTOUT: Spec = Spec {
    name: "shape-cutout",
    about: "The new picture pops up as a cut-out sticker, turns and grows until it fills all.",
    length: 1.1,
    params: &[
        choice("shape", &["circle", "square", "star", "heart", "triangle", "hexagon", "diamond", "burst"], "of the sticker"),
        number("count", [1.0, 1.0, 5.0], WHOLE, "how many stickers"),
        switch("together", false, "several pop up at once instead of one after the other"),
        number("border", [16.0, 0.0, 200.0], "px", "how wide its edge is"),
        color("border_color", "#ffffff", "of its edge"),
        number("turn", [-25.0, -720.0, 720.0], "°", "how far it is turned when it pops up"),
        number("bounce", [0.5, 0.0, 1.0], "", "how far it pops up beyond its size"),
        number("shadow", [0.6, 0.0, 1.0], "", "how dark the shadow is"),
    ],
    run: |before, after, share, field, given| {
        end(before, after, share).or_else(|| {
            let ([w, h], k) = (size(before), field.k);
            let count = given.n("count").round().clamp(1.0, 5.0) as usize;
            let least = w.min(h);
            let base = least * [0.34, 0.27, 0.23, 0.2, 0.19][count - 1];
            // It rests a moment before it grows.
            let grown = ((share - 0.42) / 0.58).clamp(0.0, 1.0).powf(1.8);
            let shape = outline(given, 1.0);
            let left = (1.0 - grown).powi(2);
            let mut largest: f32 = 0.0;
            let mut stickers = Vec::new();
            for (i, [along, across]) in SEATS[count - 1].iter().enumerate() {
                let middle = if w >= h { [w * along, h * across] } else { [w * across, h * along] };
                let start = if given.on("together") { 0.0 } else { 0.34 * i as f32 / count as f32 };
                let out = ((share - start) / 0.3).clamp(0.0, 1.0);
                // Neighbours lean to different sides.
                let side = if i % 2 == 0 { 1.0 } else { -0.7 };
                let angle = given.n("turn") * side * (0.4 + 0.6 * (1.0 - out).powi(2)) * left;
                let turned = shape.with_transform(&Matrix::rotate_deg(angle));
                let reach = covering(&shape, middle, [w, h], given.n("border") * k + 2.0).max(base);
                let scale = popped(out, given.n("bounce")).max(0.0) * base * (reach / base).powf(grown);
                if out > 0.0 && scale > 0.5 {
                    largest = largest.max(scale);
                    stickers.push((middle, scale, turned, angle, given.n("border") * k * out.min(1.0)));
                }
            }
            let mut surface = surfaces::raster_n32_premul((before.width(), before.height()))?;
            for (middle, scale, shape, _, border) in &stickers {
                let mut place = Matrix::translate((middle[0], middle[1]));
                place.pre_scale((*scale, *scale), None);
                let shape = shape.with_transform(&place);
                let mut edge = filled(PAPER);
                edge.set_style(PaintStyle::StrokeAndFill).set_stroke_width(border * 2.0).set_stroke_join(PaintJoin::Round);
                surface.canvas().draw_path(&shape, &edge).draw_path(&shape, &filled(FIRST));
            }
            // A single sticker shows a smaller picture that is turned with it, several are windows on the same one.
            let middle = [w / 2.0, h / 2.0];
            let way = if count == 1 {
                let angle = stickers.first().map_or(0.0, |sticker| sticker.3).to_radians();
                let small = (largest / (least / 2.0) * 1.06).clamp(0.74, 1.0);
                Way::new(middle, angle, [small; 2], [0.0; 2])
            } else {
                Way::new(middle, 0.0, [1.0 + 0.12 * left; 2], [0.0; 2])
            };
            let shadow = Shadow { dark: given.n("shadow") * smooth(0.0, 0.1, share), soft: 26.0 * k, down: 12.0 * k };
            laid(before, &readable(&surface.image_snapshot())?, [(after, way), (after, way)], given.rgba("border_color"), &shadow)
        })
    },
};

pub const PAPER_TEAR: Spec = Spec {
    name: "paper-tear",
    about: "The old picture is torn in two like paper, along a ragged white edge.",
    length: 1.0,
    params: &[
        number("angle", [14.0, -180.0, 180.0], "°", "of the tear: 0 runs straight down, 90 from side to side"),
        number("ragged", [34.0, 0.0, 400.0], "px", "how far the tear leaves a straight line"),
        number("edge", [26.0, 0.0, 200.0], "px", "how wide the torn paper shows"),
        color("paper_color", "#fbfaf6", "of the torn paper"),
        number("shadow", [0.55, 0.0, 1.0], "", "how dark the shadow is"),
        number("seed", [0.0, 0.0, 1000.0], "", "another number tears another way"),
    ],
    run: |before, after, share, field, given| {
        end(before, after, share).or_else(|| {
            let ([w, h], k, seed) = (size(before), field.k, given.n("seed"));
            let (sin, cos) = given.n("angle").to_radians().sin_cos();
            // Down along the tear, and to the side on which the first half lies.
            let (along, aside) = ([-sin, cos], [-cos, -sin]);
            let long = (w * along[0].abs() + h * along[1].abs()) / 2.0;
            let wide = (w * aside[0].abs() + h * aside[1].abs()) / 2.0;
            let middle = [w / 2.0, h / 2.0];
            let far = long + w + h;
            let at = |t: f32, off: f32| Point::new(middle[0] + along[0] * t + aside[0] * off, middle[1] + along[1] * t + aside[1] * off);
            // The tear, or the line where the colour has come off `more` beside it.
            let line = |more: f32| {
                let step = 5.0 * k;
                let count = ((2.0 * long + 80.0 * k) / step) as i32;
                let point = |i: i32| {
                    let t = -long - 40.0 * k + i as f32 * step;
                    let film = f64::from(t / k);
                    let off = swing(film / 330.0, seed, 41) + 0.35 * swing(film / 70.0, seed, 42) + 0.16 * swing(film / 11.0, seed, 43);
                    let bare = 0.55 + 0.45 * swing(film / 90.0, seed, 44) + 0.25 * swing(film / 9.0, seed, 45);
                    at(t, off * given.n("ragged") * k + bare.max(0.05) * more)
                };
                (0..=count).map(point).collect::<Vec<Point>>()
            };
            let half = |line: &[Point], side: f32| {
                let mut path = PathBuilder::new();
                path.move_to(at(-far, far * side)).line_to(at(-far, 0.0));
                line.iter().for_each(|point| _ = path.line_to(*point));
                path.line_to(at(far, 0.0)).line_to(at(far, far * side)).close();
                path.detach()
            };
            let open = smooth(0.0, 0.16, share);
            let edge = given.n("edge") * k * open;
            let tear = line(0.0);
            let halves = [(half(&line(edge), 1.0), half(&tear, 1.0)), (half(&line(-edge * 0.45), -1.0), half(&tear, -1.0))];
            // Pulled apart at the top first, then thrown to both sides.
            let turn = share * (1.6 - 0.6 * share) * 0.2;
            let gone = (0.12 * share + 0.88 * share.powf(2.4)) * (wide * 1.05 + given.n("ragged") * k * 1.6 + long * turn.sin());
            let foot = at(long, 0.0);
            let moves = [(-turn, 1.0), (turn, -1.0)].map(|(turn, side)| (turn, [aside[0] * gone * side, aside[1] * gone * side]));
            let mut surface = surfaces::raster_n32_premul((before.width(), before.height()))?;
            let draw = |canvas: &Canvas, (bare, whole): &(Path, Path), (angle, by): (f32, [f32; 2]), of: Color4f| {
                canvas.save();
                canvas.translate((by[0], by[1])).rotate(angle.to_degrees(), Some(foot));
                canvas.clip_rect(Rect::from_wh(w, h), None, true);
                canvas.draw_path(whole, &filled(PAPER)).draw_path(bare, &filled(of));
                canvas.restore();
            };
            let canvas = surface.canvas();
            draw(canvas, &halves[1], moves[1], SECOND);
            draw(canvas, &halves[0], moves[0], FIRST);
            let ways = moves.map(|(angle, by)| (before, Way::new([foot.x, foot.y], angle, [1.0; 2], by)));
            let shadow = Shadow { dark: given.n("shadow") * open, soft: 30.0 * k, down: 10.0 * k };
            laid(after, &readable(&surface.image_snapshot())?, ways, given.rgba("paper_color"), &shadow)
        })
    },
};

pub const STRIPS: Spec = Spec {
    name: "strips",
    about: "The old picture falls apart into slices that leave one after the other.",
    length: 0.9,
    params: &[
        choice("direction", &["up", "down", "left", "right"], "where the slices move to"),
        number("count", [9.0, 2.0, 60.0], WHOLE, "how many slices"),
        switch("alternate", true, "every second slice goes the other way"),
        choice("order", &["one-by-one", "from-middle", "random"], "in which the slices leave"),
        number("stagger", [0.5, 0.0, 0.95], "", "how late the last one leaves, as a share of the time"),
        switch("push", false, "the slices of the new picture come behind those of the old one, instead of lying below them"),
        number("dim", [0.45, 0.0, 1.0], "", "how dark the new picture is at first, if it lies below"),
    ],
    run: |before, after, share, _, given| {
        end(before, after, share).or_else(|| {
            let ([w, h], [dx, dy]) = (size(before), way(given));
            let count = given.n("count").round() as usize;
            let mut ranks: Vec<f32> = (0..count).map(|i| i as f32).collect();
            if given.is("order", "random") {
                let mut dice = Dice::new(count as u32);
                (1..count).rev().for_each(|i| ranks.swap(i, dice.next() as usize % (i + 1)));
            } else if given.is("order", "from-middle") {
                ranks.iter_mut().for_each(|rank| *rank = (2.0 * *rank - (count as f32 - 1.0)).abs());
            }
            let last = ranks.iter().copied().fold(1.0, f32::max);
            let (late, push) = (given.n("stagger"), given.on("push"));
            paint(before, |canvas| {
                if !push {
                    canvas.draw_image(after, (0, 0), None);
                    canvas.draw_color(Color::from_argb((given.n("dim") * (1.0 - smooth(0.0, 0.85, share)) * 255.0) as u8, 0, 0, 0), None);
                }
                for (i, rank) in ranks.iter().enumerate() {
                    let own = ((share - late * rank / last) / (1.0 - late)).clamp(0.0, 1.0);
                    // Slow at first, as if each had to come loose.
                    let own = if push { own * own * (3.0 - 2.0 * own) } else { own * own };
                    let side = if given.on("alternate") && i % 2 == 1 { -1.0 } else { 1.0 };
                    let to = ((dx * w * own * side).round(), (dy * h * own * side).round());
                    let ends = [i, i + 1].map(|i| i as f32 / count as f32);
                    let slice = if dx == 0.0 {
                        Rect::new((w * ends[0]).round(), 0.0, (w * ends[1]).round(), h)
                    } else {
                        Rect::new(0.0, (h * ends[0]).round(), w, (h * ends[1]).round())
                    };
                    let put = |image: &Image, at: (f32, f32)| {
                        canvas.draw_image_rect(image, Some((&slice, SrcRectConstraint::Fast)), slice.with_offset(at), &Paint::default());
                    };
                    put(before, to);
                    if push {
                        put(after, (to.0 - dx * w * side, to.1 - dy * h * side));
                    }
                }
            })
        })
    },
};
