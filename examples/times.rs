//! Milliseconds that every effect and every transition takes on one thread for 1920x1080, as it usually is, slowest first:
//! `cargo run --release --example times -- [name ...]`. On Linux it is the time on the processor, which other programs change little.

use std::time::Instant;

use agentframes::effects::{self, Field, Given};
use agentframes::passage;
use skia_safe::{gradient_shader, surfaces, Color, Image, Paint, Point, Rect, TileMode};

const W: f32 = 1920.0;
const H: f32 = 1080.0;
const RUNS: u32 = 8;

fn picture(colors: [Color; 3]) -> Image {
    let mut surface = surfaces::raster_n32_premul((W as i32, H as i32)).unwrap();
    let mut paint = Paint::default();
    #[allow(deprecated)]
    paint.set_shader(gradient_shader::linear(
        (Point::new(0.0, 0.0), Point::new(W, H)),
        colors.as_slice(),
        None,
        TileMode::Clamp,
        None,
        None,
    ));
    surface.canvas().draw_paint(&paint);
    for i in 0..60 {
        let (x, y) = ((i * 197 % 1900) as f32, (i * 113 % 1000) as f32);
        surface.canvas().draw_rect(Rect::from_xywh(x, y, 70.0, 40.0), Paint::default().set_color(colors[i % 3]));
    }
    surface.image_snapshot()
}

/// Seconds that this thread has worked, or that have passed where this cannot be asked.
fn worked(begun: Instant) -> f64 {
    let told = std::fs::read_to_string("/proc/thread-self/schedstat").ok();
    let nanoseconds = told.and_then(|told| told.split(' ').next()?.parse::<f64>().ok());
    nanoseconds.map_or_else(|| begun.elapsed().as_secs_f64(), |n| n / 1e9)
}

fn main() {
    let start = Instant::now();
    let names: Vec<String> = std::env::args().skip(1).collect();
    let is_wanted = |name: &str| names.is_empty() || names.iter().any(|wanted| wanted == name);
    let (a, b) = (picture([Color::RED, Color::WHITE, Color::BLUE]), picture([Color::BLACK, Color::GREEN, Color::YELLOW]));
    let mut found = Vec::new();
    let mut time = |name: String, work: &dyn Fn(f64)| {
        // The first one compiles the shader.
        work(0.4);
        let begun = worked(start);
        (0..RUNS).for_each(|i| work(0.45 + 0.02 * i as f64));
        found.push(((worked(start) - begun) * 1000.0 / RUNS as f64, name));
    };
    for spec in effects::all().filter(|spec| is_wanted(spec.name)) {
        time(format!("effect {}", spec.name), &|t| {
            let field = Field { k: 1.0, own: Rect::from_wh(W, H), t, frame: (t * 240.0) as u32 };
            (spec.run)(&a, &field, &Given::usual(spec.params));
        });
    }
    for spec in passage::PASSAGES.iter().filter(|spec| is_wanted(spec.name)) {
        time(format!("transition {}", spec.name), &|t| {
            let field = Field { k: 1.0, own: Rect::from_wh(W, H), t, frame: (t * 240.0) as u32 };
            (spec.run)(&a, &b, t as f32, &field, &Given::usual(spec.params));
        });
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (ms, name) in found {
        println!("{ms:7.1} ms  {name}");
    }
}
