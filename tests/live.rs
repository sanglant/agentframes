//! The quick picture that the editor shows while somebody works.
mod common;

use std::path::Path;

use agentframes::app;
use common::{ffmpeg, TempDir};
use serde_json::{json, Value};

/// A film with two videos over each other, a picture that turns, and text over them.
fn film(dir: &TempDir) {
    std::fs::copy("tests/fixtures/fonts/Jost-VariableFont_wght.ttf", dir.join("Jost.ttf")).unwrap();
    let args = ["-pix_fmt", "yuv420p", "-c:v", "libx264", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"];
    for (name, picture) in [("a.mp4", "testsrc2=s=640x360:r=30:d=4"), ("b.mp4", "testsrc=s=320x240:r=30:d=4")] {
        let file = dir.join(name);
        let all = [&["-f", "lavfi", "-i", picture, "-vf", "scale=out_color_matrix=bt709"][..], &args, &[file.to_str().unwrap()]].concat();
        ffmpeg(&all);
    }
    let tokens = json!({ "colors": { "ink": "#14182b" }, "fonts": { "f": "Jost.ttf" }, "text": { "t": { "font": "f", "size": 60, "color": "ink" } } });
    let elements = json!([
        { "id": "back", "kind": "rect", "x": 0, "y": 0, "w": 640, "h": 360, "fill": "#dfe6ee" },
        { "id": "screen", "kind": "clip", "x": 40, "y": 20, "w": 480, "h": 270 },
        { "id": "small", "kind": "video", "src": "b.mp4", "x": 420, "y": 180, "w": 200, "h": 150, "radius": 20, "rotation": 8 },
        { "id": "title", "kind": "text", "x": 60, "y": 270, "w": 500, "field": "title", "style": "t" }
    ]);
    let script = json!({ "fps": 30, "languages": ["en"], "outputs": ["en-wide"], "formats": [{ "name": "wide", "w": 640, "h": 360 }],
        "scenes": [{ "id": "one", "layout": "main", "length": 3, "fields": { "title": "Hello" }, "clips": [{ "id": "c", "slot": "screen", "src": "a.mp4", "in": 0.5 }] }] });
    std::fs::write(dir.join("script.json"), script.to_string()).unwrap();
    std::fs::write(
        dir.join("template.json"),
        json!({ "tokens": tokens, "layouts": { "main": { "formats": ["wide"], "elements": elements } } }).to_string(),
    )
    .unwrap();
}

/// PSNR of two pictures in dB.
fn likeness(a: &Path, b: &Path) -> f64 {
    let raw = |file: &Path| ffmpeg(&["-i", file.to_str().unwrap(), "-pix_fmt", "rgb24", "-f", "rawvideo", "-"]);
    let (a, b) = (raw(a), raw(b));
    assert_eq!(a.len(), b.len());
    let sum: f64 = a.iter().zip(&b).map(|(a, b)| (f64::from(*a) - f64::from(*b)).powi(2)).sum();
    10.0 * (65025.0 / (sum / a.len() as f64 + 1e-9)).log10()
}

fn quick(dir: &TempDir, time: f64, ops: Value) -> std::path::PathBuf {
    let file = dir.join("quick.jpg");
    std::fs::write(&file, app::draft(dir.path(), None, time, 640, None, false, ops).unwrap()).unwrap();
    file
}

#[test]
fn the_quick_picture_is_the_film() {
    let dir = TempDir::new();
    film(&dir);
    // Forwards, backwards and far away, so that frames come from memory and from new readers.
    for time in [0.0, 0.1, 1.0, 0.9, 2.9, 0.5, 2.0] {
        let told = app::frames(dir.path(), None, &[time], &dir.join("exact")).unwrap();
        let exact = Path::new(told["frames"][0]["file"].as_str().unwrap()).to_path_buf();
        let quick = quick(&dir, time, json!([]));
        // Another frame of these clips is below 25 dB.
        assert!(likeness(&exact, &quick) > 28.0, "{time} s: {} dB", likeness(&exact, &quick));
    }
}

#[test]
fn a_draft_shows_changes_and_keeps_none() {
    let dir = TempDir::new();
    film(&dir);
    let before = (app::get(dir.path(), None).unwrap()["revision"].clone(), std::fs::read(dir.join("script.json")).unwrap());
    let ops = json!([{ "op": "set", "path": "script/scenes/one/overrides/title/x", "value": 200 }]);
    let plain = quick(&dir, 1.0, json!([])).with_extension("before.jpg");
    std::fs::rename(dir.join("quick.jpg"), &plain).unwrap();
    assert!(likeness(&plain, &quick(&dir, 1.0, ops.clone())) < 35.0);
    let x = |told: &Value| told["elements"].as_array().unwrap().iter().find(|e| e["id"] == "title").unwrap()["x"].clone();
    assert_eq!(x(&app::draft_boxes(dir.path(), None, 1.0, ops).unwrap()), json!(200.0));
    assert_eq!(x(&app::boxes(dir.path(), None, 1.0).unwrap()), json!(60.0));
    assert!(app::draft(dir.path(), None, 1.0, 640, None, false, json!([{ "op": "set", "path": "script/nothing/x", "value": 1 }])).is_err());
    assert_eq!(before, (app::get(dir.path(), None).unwrap()["revision"].clone(), std::fs::read(dir.join("script.json")).unwrap()));
}

#[test]
fn many_ask_at_once() {
    let dir = TempDir::new();
    film(&dir);
    let sizes: Vec<usize> = std::thread::scope(|scope| {
        let ask = |i: usize| {
            scope.spawn({
                let dir = &dir;
                move || app::draft(dir.path(), None, (i * 37 % 90) as f64 / 30.0, 320, None, false, json!([])).unwrap().len()
            })
        };
        let running: Vec<_> = (0..24).map(ask).collect();
        running.into_iter().map(|one| one.join().unwrap()).collect()
    });
    assert!(sizes.iter().all(|size| *size > 2000), "{sizes:?}");
}

#[test]
fn a_replaced_file_is_seen() {
    let dir = TempDir::new();
    film(&dir);
    let old = quick(&dir, 1.0, json!([])).with_extension("old.jpg");
    std::fs::rename(dir.join("quick.jpg"), &old).unwrap();
    ffmpeg(&["-f", "lavfi", "-i", "color=red:s=640x360:r=30:d=4", "-pix_fmt", "yuv420p", dir.join("a.mp4").to_str().unwrap()]);
    assert!(likeness(&old, &quick(&dir, 1.0, json!([]))) < 20.0);
}

#[test]
fn a_film_plays_frame_by_frame() {
    let dir = TempDir::new();
    film(&dir);
    let begun = std::time::Instant::now();
    for n in 0..90 {
        app::draft(dir.path(), None, f64::from(n) / 30.0, 320, None, false, json!([])).unwrap();
    }
    // A new program for every run of frames would take several times as long; this leaves room for a busy machine.
    assert!(begun.elapsed().as_secs_f64() < 30.0);
    assert_eq!(app::sound(dir.path(), None).unwrap()["src"], Value::Null);
    let font = app::font(dir.path(), "f").unwrap();
    assert_eq!(font, std::fs::read(dir.join("Jost.ttf")).unwrap());
    assert!(app::font(dir.path(), "../script.json").is_err());
}

#[test]
fn a_part_of_the_picture_is_sharp() {
    let dir = TempDir::new();
    film(&dir);
    // The part itself in its own size is the same as cut out of the whole picture.
    let whole = quick(&dir, 1.0, json!([])).with_extension("cut.png");
    ffmpeg(&["-i", dir.join("quick.jpg").to_str().unwrap(), "-vf", "crop=320:180:40:100", whole.to_str().unwrap()]);
    let part = dir.join("part.jpg");
    std::fs::write(&part, app::draft(dir.path(), None, 1.0, 320, Some([40.0, 100.0, 320.0, 180.0]), false, json!([])).unwrap()).unwrap();
    assert!(likeness(&whole, &part) > 32.0, "{}", likeness(&whole, &part));
    let large = app::draft(dir.path(), None, 1.0, 1920, Some([40.0, 100.0, 320.0, 180.0]), false, json!([])).unwrap();
    std::fs::write(&part, large).unwrap();
    assert_eq!(agentframes::video::probe(&part).unwrap().w, 1920);
    assert!(app::draft(dir.path(), None, 1.0, 320, Some([900.0, 0.0, 10.0, 10.0]), false, json!([])).is_err());
}

#[test]
fn frames_out_of_order_start_one_program() {
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicUsize, Ordering};
    static STARTED: AtomicUsize = AtomicUsize::new(0);
    let dir = TempDir::new();
    let file = dir.join("frames");
    // Each frame is four times its own number.
    std::fs::write(&file, (0..250u8).flat_map(|n| [n; 4]).collect::<Vec<u8>>()).unwrap();
    let ask = |n: usize| {
        let path = file.clone();
        let open = move |from: usize| {
            STARTED.fetch_add(1, Ordering::SeqCst);
            let mut child = Command::new("tail").arg("-c").arg(format!("+{}", from * 4 + 1)).arg(&path).stdout(Stdio::piped()).spawn()?;
            let pipe = child.stdout.take().unwrap();
            Ok((child, pipe))
        };
        assert_eq!(*agentframes::live::frame(&file, "raw", n, 4, open).unwrap(), vec![n as u8; 4]);
    };
    // As four requests at once may come, and then as a player that leaves some frames out.
    for n in [103, 101, 100, 102, 104, 160, 158, 200] {
        ask(n);
    }
    assert_eq!(STARTED.load(Ordering::SeqCst), 1);
}

/// Widths and heights of the clips that have been prepared.
fn copies(dir: &TempDir) -> Vec<(usize, usize)> {
    let files = std::fs::read_dir(dir.join(".agentframes/cache/clips")).into_iter().flatten().flatten().map(|file| file.path());
    let videos = files.filter(|file| file.extension().is_some_and(|end| end == "mp4"));
    let mut sizes: Vec<_> = videos.map(|file| agentframes::video::probe(&file).unwrap()).map(|media| (media.w, media.h)).collect();
    sizes.sort_unstable();
    sizes
}

/// A film as large as `large.mp4`, which its clip fills, with a turned video from the same file over it.
fn large(dir: &TempDir) {
    film(dir);
    let picture = "testsrc2=s=1920x1080:r=30:d=4";
    let matrix = "scale=out_color_matrix=bt709";
    let args = ["-f", "lavfi", "-i", picture, "-vf", matrix, "-pix_fmt", "yuv420p", "-c:v", "libx264", "-preset", "ultrafast"];
    let tags = ["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", dir.join("large.mp4").to_str().unwrap()]
        .map(String::from);
    ffmpeg(&args.into_iter().chain(tags.iter().map(String::as_str)).collect::<Vec<_>>());
    for (name, from, to) in [
        ("script.json", json!({ "w": 640, "h": 360 }), json!({ "w": 1920, "h": 1080 })),
        ("script.json", json!("a.mp4"), json!("large.mp4")),
        // With other colours no video can be shown as it is.
        ("script.json", json!({ "fps": 30 }), json!({ "fps": 30, "look": { "saturation": 1.1 } })),
        ("template.json", json!("b.mp4"), json!("large.mp4")),
        ("template.json", json!({ "x": 40, "y": 20, "w": 480, "h": 270 }), json!({ "x": 0, "y": 0, "w": 1920, "h": 1080 })),
    ] {
        let inner = |value: &Value| {
            let text = value.to_string();
            text.strip_prefix('{').and_then(|text| text.strip_suffix('}')).map_or(text.clone(), String::from)
        };
        let text = std::fs::read_to_string(dir.join(name)).unwrap();
        assert!(text.contains(&inner(&from)), "{from} in {text}");
        std::fs::write(dir.join(name), text.replace(&inner(&from), &inner(&to))).unwrap();
    }
}

/// The exact picture at one second in half the size, and how like it another one is.
fn like_exact(dir: &TempDir, picture: Vec<u8>) -> f64 {
    let told = app::frames(dir.path(), None, &[1.0], &dir.join("exact")).unwrap();
    let (exact, own) = (dir.join("exact.png"), dir.join("own.jpg"));
    ffmpeg(&["-i", told["frames"][0]["file"].as_str().unwrap(), "-vf", "scale=960:540:flags=area", exact.to_str().unwrap()]);
    std::fs::write(&own, picture).unwrap();
    likeness(&exact, &own)
}

#[test]
fn playing_reads_small_copies() {
    let dir = TempDir::new();
    large(&dir);
    app::copies(dir.path(), None).unwrap();
    // One for both places: they show the same seconds of one file.
    assert_eq!(copies(&dir), [(960, 540)]);
    let playing = app::playing(dir.path(), None, 1.0, 960).unwrap();
    // As wide as the film it still plays from them, and nobody waits for larger ones.
    app::playing(dir.path(), None, 1.0, 1920).unwrap();
    assert_eq!(copies(&dir), [(960, 540)]);
    let next = app::playing(dir.path(), None, 1.1, 960).unwrap();
    let (this, next) = (like_exact(&dir, playing), like_exact(&dir, next));
    assert!(this > 26.0 && this > next + 4.0, "{this} dB, and {next} dB a moment later");
}

#[test]
fn a_picture_at_rest_waits_for_no_full_copy_and_takes_one_that_is_there() {
    let dir = TempDir::new();
    large(&dir);
    let at_rest = || app::draft(dir.path(), None, 1.0, 960, None, false, json!([])).unwrap();
    let soon = at_rest();
    assert_eq!(copies(&dir), [(960, 540)]);
    // The exact picture makes the full copies.
    like_exact(&dir, soon.clone());
    assert!(copies(&dir).contains(&(1920, 1080)));
    let (soon, later) = (like_exact(&dir, soon), like_exact(&dir, at_rest()));
    assert!(soon > 26.0 && later > soon, "{soon} dB, then {later} dB");
}

/// A clip that begins between two frames of its file was one frame ahead of the film while it played.
#[test]
fn playing_shows_the_frame_of_the_film() {
    let dir = TempDir::new();
    large(&dir);
    let script = std::fs::read_to_string(dir.join("script.json")).unwrap();
    std::fs::write(dir.join("script.json"), script.replace("\"in\":0.5", "\"in\":0.95")).unwrap();
    let [before, this, next] = [29.0, 30.0, 31.0].map(|n| like_exact(&dir, app::playing(dir.path(), None, n / 30.0, 960).unwrap()));
    assert!(this > before && this > next, "{before} dB before, {this} dB, {next} dB after");
}
