//! Shapes, lines, covers and numbers that count, and what an export and an agent are told.
mod common;

use std::path::Path;

use agentframes::app;
use agentframes::project::film::Export;
use agentframes::project::history::Author;
use agentframes::video;
use common::{ffmpeg, pixel, TempDir};
use serde_json::{json, Value};

/// A white film of 640 x 360 with these elements in one scene of three seconds.
fn film(dir: &TempDir, elements: Value, scene: Value) {
    std::fs::copy("tests/fixtures/fonts/Jost-VariableFont_wght.ttf", dir.join("Jost.ttf")).unwrap();
    let tokens = json!({ "colors": { "red": "#ff0000", "blue": "#0000ff" }, "fonts": { "f": "Jost.ttf" }, "text": { "t": { "font": "f", "size": 60, "color": "red" } } });
    let mut all = vec![json!({ "id": "back", "kind": "rect", "x": 0, "y": 0, "w": 640, "h": 360, "fill": "#ffffff" })];
    all.extend(elements.as_array().unwrap().clone());
    let mut one = json!({ "id": "one", "layout": "main", "length": 3 });
    one.as_object_mut().unwrap().extend(scene.as_object().unwrap().clone());
    let script = json!({ "fps": 30, "languages": ["en"], "outputs": ["en-wide"], "formats": [{ "name": "wide", "w": 640, "h": 360 }], "scenes": [one] });
    let template = json!({ "tokens": tokens, "layouts": { "main": { "formats": ["wide"], "elements": all } } });
    std::fs::write(dir.join("script.json"), script.to_string()).unwrap();
    std::fs::write(dir.join("template.json"), template.to_string()).unwrap();
}

/// The exact picture and the quick one, which have to agree.
fn shown(dir: &TempDir, time: f64) -> [std::path::PathBuf; 2] {
    let told = app::frames(dir.path(), None, &[time], &dir.join("frames")).unwrap();
    let quick = dir.join(&format!("quick-{time}.jpg"));
    std::fs::write(&quick, app::draft(dir.path(), None, time, 640, None, false, json!([])).unwrap()).unwrap();
    [told["frames"][0]["file"].as_str().unwrap().into(), quick]
}

#[track_caller]
fn is(files: &[std::path::PathBuf], (x, y): (usize, usize), colour: [u8; 3]) {
    for file in files {
        let seen = pixel(file, x, y);
        assert!(
            seen.iter().zip(colour).all(|(a, b)| a.abs_diff(b) <= 45),
            "{seen:?} instead of {colour:?} at {x}, {y} in {}",
            file.display()
        );
    }
}

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const WHITE: [u8; 3] = [255, 255, 255];

#[test]
fn shapes_and_lines() {
    let dir = TempDir::new();
    let drawn = json!([{ "id": "draw", "at": 0, "tracks": { "drawn": [[0, 0], [2, 1, "none"]] } }]);
    let elements = json!([
        { "id": "oval", "kind": "ellipse", "x": 20, "y": 20, "w": 200, "h": 100, "fill": "blue", "stroke": { "width": 10, "color": "red" } },
        { "id": "triangle", "kind": "path", "x": 300, "y": 20, "w": 200, "h": 100, "view": [2, 1], "d": "M1 0L2 1L0 1Z", "fill": "blue" },
        { "id": "arrow", "kind": "path", "x": 20, "y": 200, "w": 400, "h": 40, "d": "M0 20L400 20", "stroke": { "width": 8, "color": "red" }, "line": { "end": "arrow" }, "motion": drawn },
        { "id": "dashes", "kind": "path", "x": 20, "y": 300, "w": 400, "h": 10, "d": "M0 5L400 5", "stroke": { "width": 8, "color": "red" }, "line": { "dash": [40, 40] } }
    ]);
    film(&dir, elements, json!({}));
    assert_eq!(app::check(dir.path(), None).unwrap()["findings"], json!([]));
    let half = shown(&dir, 1.0);
    is(&half, (120, 70), BLUE);
    is(&half, (25, 70), RED);
    is(&half, (22, 22), WHITE);
    is(&half, (400, 100), BLUE);
    is(&half, (310, 40), WHITE);
    is(&half, (100, 220), RED);
    is(&half, (300, 220), WHITE);
    is(&half, (40, 305), RED);
    is(&half, (80, 305), WHITE);
    let whole = shown(&dir, 2.5);
    is(&whole, (300, 220), RED);
    // The tip is wider than the line behind it.
    is(&whole, (393, 231), RED);
    is(&whole, (300, 231), WHITE);
}

#[test]
fn a_cover_hides_what_moves_below() {
    let dir = TempDir::new();
    let clip = dir.join("clip.mp4");
    // Stripes, one black and one white, that move sideways.
    let picture = "nullsrc=s=640x360:r=30:d=4,geq=lum='if(lt(mod(X+N*4,32),16),16,235)':cb=128:cr=128";
    ffmpeg(&["-f", "lavfi", "-i", picture, "-pix_fmt", "yuv420p", "-colorspace", "bt709", clip.to_str().unwrap()]);
    let elements = json!([
        { "id": "screen", "kind": "clip", "x": 0, "y": 0, "w": 640, "h": 360 },
        { "id": "cover", "kind": "cover", "x": 100, "y": 100, "w": 200, "h": 100 },
        { "id": "mark", "kind": "rect", "x": 180, "y": 130, "w": 40, "h": 40, "fill": "red" }
    ]);
    film(&dir, elements, json!({ "clips": [{ "id": "c", "slot": "screen", "src": "clip.mp4" }] }));
    let how = Export { encoder: "lossless".into(), ..Export::default() };
    let told = app::render(dir.path(), None, None, &how, &|_| ()).unwrap();
    let film = told["films"][0]["file"].as_str().unwrap();
    // In the finished film, where only changed parts are drawn again, as in a single picture.
    for frame in [0, 7, 40, 80] {
        let png = dir.join("frame.png");
        ffmpeg(&["-i", film, "-vf", &format!("select=eq(n\\,{frame})"), "-frames:v", "1", png.to_str().unwrap()]);
        let mut all = shown(&dir, f64::from(frame) / 30.0).to_vec();
        all.push(png);
        let row = |file: &Path, y: usize| (110..170).step_by(4).map(|x| pixel(file, x, y)[0]).collect::<Vec<_>>();
        for file in &all {
            let (covered, plain) = (row(file, 150), row(file, 50));
            let spread = |values: &[u8]| values.iter().max().unwrap() - values.iter().min().unwrap();
            assert!(spread(&covered) < 25 && spread(&plain) > 150, "frame {frame}: {covered:?} {plain:?} in {}", file.display());
        }
        is(&all, (200, 150), RED);
    }
}

#[test]
fn a_number_counts() {
    let dir = TempDir::new();
    let count = json!({ "from": 0, "to": 12500, "at": 0.5, "time": 1, "separator": " ", "suffix": " km" });
    let label = json!({ "id": "n", "kind": "text", "x": 20, "y": 20, "w": 600, "h": 80, "style": "t", "count": count });
    film(&dir, json!([label]), json!({}));
    let read = |t: f64| {
        let told = app::boxes(dir.path(), None, t).unwrap();
        let all: Vec<String> = told["elements"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["seen"] == true && e["kind"] == "text")
            .map(|e| e["text"].as_str().unwrap().into())
            .collect();
        assert_eq!(all.len(), 1, "{all:?}");
        all[0].clone()
    };
    assert_eq!((read(0.0), read(0.4), read(2.9)), ("0 km".into(), "0 km".into(), "12 500 km".into()));
    let number = |t: f64| read(t).replace([' ', 'k', 'm'], "").parse::<u32>().unwrap();
    assert!(number(0.7) > 0 && number(0.7) < number(1.0) && number(1.0) < 12500);
    assert_eq!(app::check(dir.path(), None).unwrap()["findings"], json!([]));
}

#[test]
fn an_export_with_its_own_rate_name_and_folder() {
    let dir = TempDir::new();
    let moving = json!([{ "id": "go", "at": 0, "tracks": { "x": [[0, 0], [1, 300, "none"]] } }]);
    film(&dir, json!([{ "id": "box", "kind": "rect", "x": 0, "y": 100, "w": 40, "h": 40, "fill": "red", "motion": moving }]), json!({}));
    let into = dir.join("somewhere/else");
    let export = |name: Option<&str>, fps: Option<f64>, into: &Path| {
        let how = Export { fps, name: name.map(String::from), ..Export::default() };
        app::render(dir.path(), None, Some(into), &how, &|_| ())
    };
    let told = export(Some("My film.mp4"), Some(60.0), &into).unwrap();
    assert_eq!(told["films"][0]["file"], json!(into.join("My film.mp4")));
    let media = video::probe(&into.join("My film.mp4")).unwrap();
    assert!((media.fps, media.frames) == (60.0, 180) && (media.seconds - 3.0).abs() < 0.05, "{} fps, {} frames", media.fps, media.frames);
    assert_eq!(export(None, Some(120.0), &into).unwrap()["films"][0]["frames"], 360);
    assert!(into.join("en-wide-120fps.mp4").is_file());
    assert_eq!(export(None, Some(30.0), &into).unwrap()["films"][0]["file"], json!(into.join("en-wide.mp4")));
    assert_eq!(app::get(dir.path(), Some("script/fps")).unwrap()["value"], 30);
    for bad in ["", "a/b", ".hidden", ".."] {
        assert!(export(Some(bad), None, &into).is_err(), "{bad:?}");
    }
    assert!(export(None, Some(1000.0), &into).is_err());

    let told = app::folders(dir.path(), Some("somewhere")).unwrap();
    assert_eq!((&told["folders"], &told["films"]), (&json!(["else"]), &json!([])));
    assert_eq!(app::folders(dir.path(), Some("somewhere/else")).unwrap()["films"].as_array().unwrap().len(), 3);
    assert!(app::folders(dir.path(), Some("not/there")).unwrap()["path"]
        .as_str()
        .unwrap()
        .ends_with(dir.path().file_name().unwrap().to_str().unwrap()));
}

#[test]
fn an_export_never_replaces_a_source() {
    let dir = TempDir::new();
    ffmpeg(&["-f", "lavfi", "-i", "color=red:s=640x360:r=30:d=4", "-pix_fmt", "yuv420p", dir.join("clip.mp4").to_str().unwrap()]);
    let before = std::fs::read(dir.join("clip.mp4")).unwrap();
    film(
        &dir,
        json!([{ "id": "screen", "kind": "clip", "x": 0, "y": 0, "w": 640, "h": 360 }]),
        json!({ "clips": [{ "id": "c", "slot": "screen", "src": "clip.mp4" }] }),
    );
    let how = Export { name: Some("clip".into()), ..Export::default() };
    let refused = app::render(dir.path(), None, Some(dir.path()), &how, &|_| ()).unwrap_err().to_string();
    assert!(refused.contains("which the film uses"), "{refused}");
    assert_eq!(std::fs::read(dir.join("clip.mp4")).unwrap(), before);
}

#[test]
fn an_agent_is_told_what_it_cannot_see() {
    let dir = TempDir::new();
    let title = json!({ "id": "title", "kind": "text", "x": 20, "y": 20, "w": 600, "field": "title", "style": "t" });
    film(&dir, json!([title]), json!({}));
    let told = app::check(dir.path(), None).unwrap();
    assert_eq!(
        (&told["errors"], &told["findings"][0]["code"]),
        (&json!(0), &json!("field-missing")),
        "a film without a text can still be rendered"
    );
    assert_eq!(app::get(dir.path(), None).unwrap()["layouts"]["main"]["fields"], json!(["title"]));

    let edit = |ops: Value| {
        let base = app::get(dir.path(), None).unwrap()["revision"].as_str().unwrap().to_string();
        app::edit(dir.path(), &base, ops, Author::Agent).unwrap()
    };
    let label = json!({ "id": "label", "kind": "rect", "x": 0, "y": 0, "w": 10, "h": 10, "fill": "red", "from": 4 });
    let second = json!({ "id": "two", "layout": "main", "length": 5, "fields": { "title": "" } });
    edit(json!([
        { "op": "set", "path": "script/scenes/one/fields", "value": { "title": "" } },
        { "op": "insert", "path": "script/scenes", "value": second },
        { "op": "set", "path": "script/elements", "value": [label] }
    ]));
    let told = edit(json!([{ "op": "set", "path": "script/scenes/one/length", "value": 1 }]));
    let slipped = &told["slipped"][0];
    assert_eq!((&slipped["path"], &slipped["keep"]), (&json!("script/elements/label"), &json!(2.0)), "{told:#}");
    assert!(edit(json!([{ "op": "set", "path": "script/scenes/two/length", "value": 6 }]))["slipped"].is_null());

    let sheet = dir.join("sheet.png");
    app::sheet(dir.path(), Some("all"), Some(&[0.5, 2.0, 4.0]), &sheet).unwrap();
    assert_eq!(video::probe(&sheet).unwrap().w, 3 * 496 + 16);
}

#[test]
fn one_layer_alone_is_clear_around() {
    let dir = TempDir::new();
    film(&dir, json!([{ "id": "box", "kind": "rect", "x": 100, "y": 100, "w": 50, "h": 50, "fill": "red" }]), json!({}));
    let hide = json!([{ "op": "set", "path": "script/scenes/one/overrides/back/hidden", "value": true }]);
    let png = dir.join("alone.png");
    std::fs::write(&png, app::draft(dir.path(), None, 0.0, 640, None, true, hide).unwrap()).unwrap();
    let raw = ffmpeg(&["-i", png.to_str().unwrap(), "-pix_fmt", "rgba", "-f", "rawvideo", "-"]);
    let at = |x: usize, y: usize| raw[(y * 640 + x) * 4..][..4].to_vec();
    assert_eq!((at(120, 120), at(20, 20)[3]), (vec![255, 0, 0, 255], 0));
}
