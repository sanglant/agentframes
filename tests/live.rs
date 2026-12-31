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

/// How many pictures each prepared file holds.
fn prepared(dir: &TempDir) -> Vec<usize> {
    let files = std::fs::read_dir(dir.join(".agentframes/cache/clips")).into_iter().flatten().map(|file| file.unwrap().path());
    let mut counts: Vec<usize> = files
        .filter(|file| file.extension().is_some_and(|e| e == "mp4"))
        .map(|file| agentframes::video::probe(&file).unwrap().frames)
        .collect();
    counts.sort_unstable();
    counts
}

/// Takes all prepared files away. Windows keeps one as long as a program reads it, and those that read frames end by themselves.
fn forget_prepared(dir: &TempDir) {
    let clips = dir.join(".agentframes/cache/clips");
    let begun = std::time::Instant::now();
    while clips.exists() {
        let gone = std::fs::remove_dir_all(&clips);
        assert!(gone.is_ok() || begun.elapsed().as_secs() < 20, "{gone:?}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// While somebody drags the end or the speed of a clip, the picture must not wait until all of the clip is prepared once more.
#[test]
fn a_picture_comes_before_its_clips_are_prepared() {
    let dir = TempDir::new();
    film(&dir);
    let args = [
        "-vf",
        "scale=out_color_matrix=bt709",
        "-pix_fmt",
        "yuv420p",
        "-colorspace",
        "bt709",
        "-color_primaries",
        "bt709",
        "-color_trc",
        "bt709",
    ];
    ffmpeg(&[&["-f", "lavfi", "-i", "testsrc2=s=500x300:r=24:d=4"][..], &args, &[dir.join("c.mp4").to_str().unwrap()]].concat());
    let clip = |name: &str, value: Value| json!({ "op": "set", "path": format!("script/scenes/one/clips/c/{name}"), "value": value });
    let small =
        |name: &str, value: Value| json!({ "op": "set", "path": format!("template/layouts/main/elements/small/{name}"), "value": value });
    let ramp = json!([{ "at": 0.5, "rate": 2 }, { "at": 1.5, "rate": 0.3, "ease": "bezier(0.5,0,0.5,1)" }, { "at": 3, "rate": 1 }]);
    let cases = [
        vec![clip("in", json!(0.7))],
        vec![clip("src", json!("c.mp4")), small("src", json!("c.mp4")), small("in", json!(0.2))],
        vec![clip("speed", ramp.clone()), small("speed", json!(1.3))],
        // This one is over before the scene is.
        vec![clip("in", json!(0.9)), small("src", json!("c.mp4")), small("in", json!(3))],
        vec![clip("src", json!("c.mp4")), clip("speed", json!(0.5)), small("src", json!("c.mp4")), small("speed", ramp)],
    ];
    let save = |name: String, bytes: &[u8]| {
        std::fs::write(dir.join(&name), bytes).unwrap();
        dir.join(&name)
    };
    for (i, ops) in cases.iter().enumerate() {
        let times = [0.0, 0.4, 1.3, 2.9];
        let soon = |time: f64| app::soon(dir.path(), None, time, 640, None, false, json!(ops)).unwrap();
        forget_prepared(&dir);
        let early: Vec<_> = times.iter().map(|time| soon(*time)).collect();
        assert!(early.iter().all(|(_, is_rough)| *is_rough), "case {i}: nothing is prepared yet");
        assert!(prepared(&dir).iter().all(|frames| *frames == 1), "case {i}: {:?}", prepared(&dir));
        for (time, (picture, _)) in times.iter().zip(&early) {
            let exact = save(format!("{i}-exact.jpg"), &app::draft(dir.path(), None, *time, 640, None, false, json!(ops)).unwrap());
            let near = likeness(&exact, &save(format!("{i}-early.jpg"), picture));
            assert!(near > 32.0, "case {i} at {time} s: {near} dB");
            // Now everything is there, and is used.
            let (picture, is_rough) = soon(*time);
            assert!(!is_rough && std::fs::read(&exact).unwrap() == picture, "case {i} at {time} s");
        }
    }
    // New pictures between the recorded ones come later; until then the nearest one shows.
    let flow = json!([clip("src", json!("c.mp4")), clip("speed", json!({ "rate": 0.25, "frames": "flow" }))]);
    let (picture, is_rough) = app::soon(dir.path(), None, 1.0, 640, None, false, flow.clone()).unwrap();
    let exact = save("exact.jpg".into(), &app::draft(dir.path(), None, 1.0, 640, None, false, flow).unwrap());
    assert!(is_rough && likeness(&exact, &save("early.jpg".into(), &picture)) > 20.0);
}
