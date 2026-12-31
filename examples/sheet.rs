//! Draws every effect, every transition and every mask, or those whose names are given, into one picture to look at:
//! `cargo run --release --example sheet -- out.png [photo.jpg] [name ...]`. Effects that are named are also drawn on a text alone.

use agentframes::effects::{self, Field, Given};
use agentframes::model::{Amount, Effect, Stencil};
use agentframes::{passage, stencil};
use skia_safe::{surfaces, textlayout, Canvas, Color, Color4f, Data, EncodedImageFormat, FontMgr, Image, Paint, Rect, SamplingOptions};

const W: f32 = 480.0;
const H: f32 = 270.0;
const GAP: f32 = 36.0;

fn label(canvas: &Canvas, text: &str, x: f32, y: f32, size: f32, color: Color) {
    let mut fonts = textlayout::FontCollection::new();
    fonts.set_default_font_manager(FontMgr::default(), None);
    let mut builder = textlayout::ParagraphBuilder::new(&textlayout::ParagraphStyle::new(), fonts);
    let mut style = textlayout::TextStyle::new();
    style.set_font_size(size).set_color(color);
    builder.push_style(&style).add_text(text);
    let mut paragraph = builder.build();
    paragraph.layout(2000.0);
    paragraph.paint(canvas, (x, y));
}

/// A picture with straight lines, letters, bright and dark colours. A photo makes it easier to judge.
fn sample(photo: Option<&Image>, title: &str, ground: Color4f) -> Image {
    let mut surface = surfaces::raster_n32_premul((W as i32, H as i32)).unwrap();
    let canvas = surface.canvas();
    canvas.draw_paint(&Paint::new(ground, None));
    if let Some(photo) = photo {
        let k = (W / photo.width() as f32).max(H / photo.height() as f32);
        let (w, h) = (photo.width() as f32 * k, photo.height() as f32 * k);
        let to = Rect::from_xywh((W - w) / 2.0, (H - h) / 2.0, w, h);
        canvas.draw_image_rect_with_sampling_options(photo, None, to, SamplingOptions::default(), &Paint::default());
    } else {
        for i in 0..12 {
            let x = i as f32 * 40.0;
            canvas.draw_line((x, 0.0), (x, H), Paint::new(Color4f::new(1.0, 1.0, 1.0, 0.25), None).set_stroke_width(2.0));
            canvas.draw_line((0.0, x), (W, x), Paint::new(Color4f::new(0.0, 0.0, 0.0, 0.25), None).set_stroke_width(2.0));
        }
    }
    for (i, color) in [Color::RED, Color::GREEN, Color::BLUE, Color::YELLOW, Color::WHITE, Color::BLACK].into_iter().enumerate() {
        canvas.draw_circle((50.0 + i as f32 * 76.0, 200.0), 28.0, Paint::default().set_color(color).set_anti_alias(true));
    }
    label(canvas, title, 40.0, 50.0, 64.0, Color::WHITE);
    surface.image_snapshot()
}

fn main() {
    let mut words = std::env::args().skip(1).peekable();
    let out = words.next().expect("the picture to write");
    let is_photo = words.peek().is_some_and(|word| std::path::Path::new(word).is_file());
    let photo = words.next_if(|_| is_photo).and_then(|file| Image::from_encoded(Data::new_copy(&std::fs::read(file).unwrap())));
    let names: Vec<String> = words.collect();
    let is_wanted = |name: &str| names.is_empty() || names.iter().any(|wanted| wanted == name);
    let before = sample(photo.as_ref(), "Before", Color4f::new(0.16, 0.32, 0.62, 1.0));
    let after = sample(None, "After", Color4f::new(0.85, 0.52, 0.2, 1.0));
    // An effect is shown on a layer with room around it, so that what leaves it can be seen.
    let mut surface = surfaces::raster_n32_premul((W as i32, H as i32)).unwrap();
    let own = Rect::from_xywh(W * 0.12, H * 0.12, W * 0.76, H * 0.76);
    surface.canvas().draw_image_rect_with_sampling_options(&before, None, own, SamplingOptions::default(), &Paint::default());
    let layer = surface.image_snapshot();

    let mut surface = surfaces::raster_n32_premul((W as i32, H as i32)).unwrap();
    label(surface.canvas(), "Text g8", 70.0, 60.0, 100.0, Color::from_rgb(255, 214, 90));
    surface.canvas().draw_circle((300.0, 215.0), 24.0, Paint::default().set_color(Color::from_argb(128, 230, 60, 60)).set_anti_alias(true));
    let text = surface.image_snapshot();

    let mut tiles: Vec<(String, Image)> = vec![("(the layer)".into(), layer.clone())];
    for spec in effects::all().filter(|spec| is_wanted(spec.name)) {
        let field = Field { k: 1.0, own, t: 0.5, frame: 15 };
        let done = (spec.run)(&layer, &field, &Given::usual(spec.params)).unwrap_or_else(|| layer.clone());
        tiles.push((format!("{:?}: {}", spec.section, spec.name), done));
        if !names.is_empty() {
            let done = (spec.run)(&text, &field, &Given::usual(spec.params)).unwrap_or_else(|| text.clone());
            tiles.push((format!("{} on a text", spec.name), done));
        }
    }
    for spec in passage::PASSAGES.iter().filter(|spec| is_wanted(spec.name)) {
        for share in [0.2, 0.5, 0.8] {
            let field = Field { k: 1.0, own: Rect::from_wh(W, H), t: share, frame: (share * 18.0) as u32 };
            let done = (spec.run)(&before, &after, share as f32, &field, &Given::usual(spec.params)).unwrap();
            tiles.push((format!("transition: {} {share}", spec.name), done));
        }
    }
    for spec in stencil::SHAPES.iter().filter(|spec| is_wanted(spec.name)) {
        for (feather, angle) in [(1.0, 0.0), (60.0, 0.0), (1.0, 20.0)] {
            let values = [("feather", feather), ("angle", angle), ("w", 0.4)].map(|(name, n)| (name.to_string(), Amount::Number(n)));
            let d = (spec.name == "path").then(|| "M0 0H100V60H40L10 90V60H0Z".to_string());
            let own =
                Stencil { how: Effect { kind: spec.name.into(), values: values.into(), changes: Vec::new(), during: None }, d, view: None };
            let whole = Rect::from_wh(W, H);
            let path = stencil::Placed::of(&own, whole, 0.0).path(whole, whole);
            tiles.push((
                format!("mask: {} {feather} px, {angle}°", spec.name),
                stencil::softened_in(&before, &path, feather, false).unwrap(),
            ));
        }
    }
    let columns = 6.min(tiles.len());
    let size = ((W + 12.0) * columns as f32, (H + GAP) * tiles.len().div_ceil(columns) as f32);
    let mut surface = surfaces::raster_n32_premul((size.0 as i32, size.1 as i32)).unwrap();
    let canvas = surface.canvas();
    canvas.clear(Color::from_rgb(90, 90, 94));
    for (i, (name, image)) in tiles.iter().enumerate() {
        let (x, y) = ((i % columns) as f32 * (W + 12.0) + 6.0, (i / columns) as f32 * (H + GAP));
        label(canvas, name, x, y + 6.0, 20.0, Color::WHITE);
        canvas.draw_image(image, (x, y + GAP), None);
    }
    std::fs::write(&out, surface.image_snapshot().encode(None, EncodedImageFormat::PNG, None).unwrap().as_bytes()).unwrap();
    println!("{out}: {} pictures", tiles.len());
}
