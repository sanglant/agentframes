mod common;

use std::path::{Path, PathBuf};

use agentframes::project::film::{self, Export};
use agentframes::project::{review, variant, Project};
use agentframes::video;
use common::{ffmpeg, TempDir};
use serde_json::{json, Value};

/// Two scenes of one second with their own layouts, 320x180 at 30 fps.
fn project(dir: &TempDir, layouts: [Value; 2], second: Value) -> Project {
    let mut b = json!({"id": "b", "layout": "two", "length": 1});
    b.as_object_mut().unwrap().extend(second.as_object().unwrap().clone());
    let script = json!({
        "fps": 30, "languages": ["en"], "outputs": ["en-wide"], "formats": [{"name": "wide", "w": 320, "h": 180}],
        "scenes": [{"id": "a", "layout": "one", "length": 1}, b], "master": null,
    });
    let [one, two] = layouts.map(|elements| json!({"formats": ["wide"], "elements": elements}));
    Project { dir: dir.path().into(), script, template: json!({"tokens": {}, "layouts": {"one": one, "two": two}}) }
}

fn export(p: &Project) -> PathBuf {
    let output = variant::outputs(&p.script).unwrap().remove(0);
    assert_eq!(review::check(p, std::slice::from_ref(&output)), []);
    let out = p.dir.join("out.mp4");
    film::export(p, &output, &out, &Export { encoder: "lossless".into(), ..Default::default() }, &|_| ()).unwrap();
    out
}

/// Every frame as red, green and blue.
fn frames(file: &Path) -> Vec<Vec<u8>> {
    // The colours lie where the engine puts them, whatever this ffmpeg takes a file for.
    let filter = format!("scale=flags=neighbor+accurate_rnd+full_chroma_int{},format=rgb24", video::middle("in", "yuv420p"));
    let raw = ffmpeg(&["-i", file.to_str().unwrap(), "-vf", &filter, "-f", "rawvideo", "-"]);
    raw.chunks_exact(320 * 180 * 3).map(<[u8]>::to_vec).collect()
}

#[track_caller]
fn near(frame: &[u8], (x, y): (usize, usize), want: [u8; 3]) {
    let got = &frame[(y * 320 + x) * 3..][..3];
    assert!(got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 8), "at {x},{y}: {got:?}, wanted {want:?}");
}

fn back(color: &str) -> Value {
    json!({"id": format!("back{color}"), "kind": "rect", "w": "fill", "h": "fill", "fill": color})
}

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];

fn between(transition: Value) -> Vec<Vec<u8>> {
    let dir = TempDir::new();
    let mut transition = transition;
    transition["length"] = json!(0.5);
    transition["ease"] = json!("none");
    frames(&export(&project(&dir, [json!([back("#ff0000")]), json!([back("#0000ff")])], json!({"transition": transition}))))
}

#[test]
fn crossfade_slide_and_wipe() {
    let fade = between(json!({"kind": "crossfade"}));
    assert_eq!(fade.len(), 60);
    near(&fade[29], (160, 90), RED);
    near(&fade[30], (160, 90), RED);
    near(&fade[39], (160, 90), [102, 0, 153]);
    near(&fade[45], (160, 90), BLUE);

    // At 9 of 15 frames the new picture has gone 60% of its way.
    let slide = between(json!({"kind": "slide"}));
    near(&slide[39], (100, 90), RED);
    near(&slide[39], (156, 90), BLUE);
    let down = between(json!({"kind": "slide", "direction": "down"}));
    near(&down[39], (160, 90), BLUE);
    near(&down[39], (160, 126), RED);
    let wipe = between(json!({"kind": "wipe"}));
    near(&wipe[39], (180, 90), BLUE);
    near(&wipe[39], (204, 90), RED);
    let up = between(json!({"kind": "wipe", "direction": "up"}));
    near(&up[39], (160, 60), RED);
    near(&up[39], (160, 84), BLUE);
    for all in [&slide, &down, &wipe, &up] {
        near(&all[30], (160, 90), RED);
        near(&all[45], (3, 3), BLUE);
        near(&all[45], (316, 176), BLUE);
    }
}

#[test]
fn a_wipe_uncovers_a_picture_that_stands_still() {
    let dir = TempDir::new();
    let mark = json!({"id": "mark", "kind": "rect", "x": 20, "y": 20, "w": 20, "h": 20, "fill": "#00ff00"});
    let transition = json!({"transition": {"kind": "wipe", "length": 0.5, "ease": "none"}});
    let all = frames(&export(&project(&dir, [json!([back("#ff0000")]), json!([back("#0000ff"), mark])], transition)));
    near(&all[36], (30, 30), [0, 255, 0]);
    near(&all[36], (50, 30), BLUE);
}

#[test]
fn morph() {
    let dir = TempDir::new();
    let entrance = json!([{"id": "in", "at": 0.2, "tracks": {"opacity": [[0, 0], [0.4, 1]], "y": [[0, 40], [0.4, 0]]}}]);
    let exit = json!([{"id": "out", "at": {"end": -0.3}, "tracks": {"opacity": [[0, 1], [0.3, 0]]}}]);
    let card = |x: f64, w: f64, fill: &str, motion: &Value| json!({"id": "card", "kind": "rect", "x": x, "y": 60, "w": w, "h": 40, "fill": fill, "motion": motion});
    let one = json!([back("#000000"), card(20.0, 40.0, "#ffffff", &exit), {"id": "old", "kind": "rect", "x": 0, "y": 150, "w": 40, "h": 20, "fill": "#ffffff"}]);
    // Inside a group its place counts all the same.
    let two = json!([back("#000000"), {"id": "g", "kind": "group", "x": 100, "y": 0, "children": [card(80.0, 120.0, "#0000ff", &entrance)]},
        {"id": "new", "kind": "rect", "x": 280, "y": 0, "w": 40, "h": 20, "fill": "#ffffff"}]);
    let transition = json!({"transition": {"kind": "morph", "length": 0.5, "ease": "none"}});
    let all = frames(&export(&project(&dir, [one, two], transition)));
    // It neither leaves nor comes in: it is there in every frame around the cut.
    near(&all[29], (40, 80), [255, 255, 255]);
    near(&all[30], (40, 80), [255, 255, 255]);
    // At 60% it spans 20..60 + 0.6 * (160..240), and its white is 60% blue.
    let row: Vec<bool> = (0..320).map(|x| all[39][(80 * 320 + x) * 3 + 2] > 100).collect();
    let (left, right) = (row.iter().position(|on| *on).unwrap(), row.iter().rposition(|on| *on).unwrap());
    assert!(left.abs_diff(116) <= 1 && right.abs_diff(203) <= 1, "{left}..{right}");
    near(&all[39], (160, 80), [102, 102, 255]);
    // What only one of the scenes has fades.
    near(&all[39], (20, 160), [102, 102, 102]);
    near(&all[39], (300, 10), [153, 153, 153]);
    // Afterwards nothing jumps: the entrance does not play.
    for frame in &all[45..60] {
        near(frame, (182, 62), BLUE);
        near(frame, (298, 98), BLUE);
        near(frame, (178, 80), [0, 0, 0]);
    }
}

/// Grey pictures whose brightness grows by 2 a frame.
fn ramp(dir: &TempDir, name: &str, seconds: f64) {
    let graph = format!("color=black:s=320x180:r=30:d={seconds},format=yuv420p,geq=lum='40+N*2':cb=128:cr=128");
    let out = dir.join(name);
    ffmpeg(&["-f", "lavfi", "-i", &graph, "-c:v", "libx264", "-qp", "1", "-colorspace", "bt709", out.to_str().unwrap()]);
}

fn lumas(file: &Path) -> Vec<f64> {
    let raw = ffmpeg(&["-i", file.to_str().unwrap(), "-f", "rawvideo", "-pix_fmt", "yuv420p", "-"]);
    raw.chunks_exact(320 * 180 * 3 / 2).map(|frame| f64::from(frame[90 * 320 + 160])).collect()
}

#[test]
fn a_clip_plays_on_under_the_next_scene_and_the_next_clip() {
    let dir = TempDir::new();
    ramp(&dir, "long.mp4", 3.0);
    ramp(&dir, "short.mp4", 1.0);
    let screen = json!([{"id": "screen", "kind": "clip", "x": 0, "y": 0, "w": 320, "h": 180}]);
    let transition = json!({"kind": "crossfade", "length": 0.5, "ease": "none"});
    for (src, plays_on) in [("long.mp4", true), ("short.mp4", false)] {
        let mut p = project(&dir, [screen.clone(), json!([back("#000000")])], json!({"transition": transition}));
        p.script["scenes"][0]["clips"] = json!([{"id": "c", "slot": "screen", "src": src}]);
        let got = lumas(&export(&p));
        for (n, got) in got.iter().enumerate().take(45) {
            // A file that is over keeps showing its last frame.
            let below = 40.0 + 2.0 * if plays_on || n < 30 { n as f64 } else { 29.0 };
            let share = (n as f64 - 30.0).max(0.0) / 15.0;
            let want = below + (16.0 - below) * share;
            assert!((got - want).abs() <= 2.5, "{src}, frame {n}: {got}, wanted {want}");
        }
    }
    // Between two clips of one slot. The first is cut at 0.5 s and goes on from there while the second one comes.
    let mut p = project(&dir, [screen.clone(), screen], json!({}));
    p.script["scenes"][0]["clips"] = json!([
        {"id": "c1", "slot": "screen", "src": "long.mp4", "out": 0.5},
        {"id": "c2", "slot": "screen", "src": "long.mp4", "in": 2, "transition": {"kind": "crossfade", "length": 0.2, "ease": "none"}},
    ]);
    let got = lumas(&export(&p));
    for (n, got) in got.iter().enumerate().take(30) {
        let (old, new) = (40.0 + n as f64 * 2.0, 40.0 + (60.0 + n as f64 - 15.0) * 2.0);
        let share = ((n as f64 - 15.0) / 6.0).clamp(0.0, 1.0);
        let want = old + (new - old) * share;
        assert!((got - want).abs() <= 2.5, "frame {n}: {got}, wanted {want}");
    }
}

#[test]
fn a_part_is_the_same_as_in_the_film() {
    let dir = TempDir::new();
    ramp(&dir, "long.mp4", 3.0);
    let screen = json!([{"id": "screen", "kind": "clip", "x": 0, "y": 0, "w": 320, "h": 180}]);
    let transition = json!({"transition": {"kind": "crossfade", "length": 0.3}});
    let mut p = project(&dir, [screen, json!([back("#0000ff")])], transition);
    p.script["scenes"][0]["clips"] = json!([{"id": "c", "slot": "screen", "src": "long.mp4", "in": 0.5}]);
    let whole = lumas(&export(&p));
    let output = variant::outputs(&p.script).unwrap().remove(0);
    let out = dir.join(".agentframes/cache/preview/part.mp4");
    assert_eq!(film::part(&p, &output, (0.5, 1.2), &out).unwrap(), (0.5, 1.2));
    let part = lumas(&out);
    assert_eq!(part.len(), 21);
    for (n, (part, whole)) in part.iter().zip(&whole[15..]).enumerate() {
        assert!((part - whole).abs() <= 3.0, "frame {n}: {part} and {whole}");
    }
}

#[test]
fn morphing_letters_keep_their_shape() {
    let dir = TempDir::new();
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fonts/Jost-VariableFont_wght.ttf"), dir.join("Jost.ttf"))
        .unwrap();
    // An `o` is as wide as it is high, whatever the longer text beside it does.
    let text = |words: &str, x: f64, y: f64| json!([back("#000000"), {"id": "t", "kind": "text", "x": x, "y": y, "w": 200, "style": "s", "content": [{"text": words}]}]);
    let transition = json!({"transition": {"kind": "morph", "length": 0.5, "ease": "none"}});
    let mut p = project(&dir, [text("o", 20.0, 20.0), text("oooooo", 60.0, 100.0)], transition);
    p.template["tokens"] = json!({"fonts": {"f": "Jost.ttf"}, "text": {"s": {"font": "f", "size": 60, "color": "#ffffff"}}});
    let all = frames(&export(&p));
    let bright =
        |frame: &[u8]| -> Vec<(usize, usize)> { (0..320 * 180).filter(|i| frame[i * 3] > 90).map(|i| (i % 320, i / 320)).collect() };
    let left = |points: &[(usize, usize)]| points.iter().map(|p| p.0).min().unwrap();
    let height = |points: &[(usize, usize)]| points.iter().map(|p| p.1).max().unwrap() - points.iter().map(|p| p.1).min().unwrap();
    let (before, between) = (bright(&all[10]), bright(&all[37]));
    assert!(height(&before).abs_diff(height(&between)) <= 1, "{} and {}", height(&before), height(&between));
    // Near the middle of its way from x 20 to x 60 it still begins where it stands.
    assert!((left(&between) - left(&before)).abs_diff(19) <= 1, "{} and {}", left(&before), left(&between));
}
