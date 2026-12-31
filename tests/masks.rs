//! Masks in shapes, from the film to the picture.
mod common;

use agentframes::app;
use common::{ffmpeg, TempDir};
use serde_json::{json, Value};

const RED: [u8; 3] = [255, 0, 0];
const GROUND: [u8; 3] = [0, 0, 255];

/// A film of 320x180 on blue with these elements above. `photo.png` and `clip.mp4` are red.
fn film(dir: &TempDir, elements: Value, clips: Value) {
    for (name, more) in [("photo.png", &["-frames:v", "1"][..]), ("clip.mp4", &["-t", "2", "-pix_fmt", "yuv420p"][..])] {
        if !dir.join(name).is_file() {
            let source = ["-f", "lavfi", "-i", "color=red:s=320x180:r=30"];
            ffmpeg(&[&source[..], more, &[dir.join(name).to_str().unwrap()]].concat());
        }
    }
    if !dir.join("Jost.ttf").is_file() {
        std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/fonts/Jost-VariableFont_wght.ttf"), dir.join("Jost.ttf"))
            .unwrap();
    }
    let mut all = vec![json!({ "id": "ground", "kind": "rect", "x": 0, "y": 0, "w": "fill", "h": "fill", "fill": "#0000ff" })];
    all.extend(elements.as_array().unwrap().clone());
    let scene = json!({ "id": "a", "layout": "main", "length": 1, "clips": clips });
    let script = json!({ "fps": 30, "languages": ["en"], "outputs": ["en-wide"], "formats": [{ "name": "wide", "w": 320, "h": 180 }], "scenes": [scene] });
    let tokens = json!({ "fonts": { "jost": "Jost.ttf" }, "text": { "large": { "font": "jost", "size": 200, "color": "#ff0000" } } });
    let template = json!({ "tokens": tokens, "layouts": { "main": { "formats": ["wide"], "elements": all } } });
    std::fs::write(dir.join("script.json"), script.to_string()).unwrap();
    std::fs::write(dir.join("template.json"), template.to_string()).unwrap();
}

#[track_caller]
fn shown(dir: &TempDir, at: f64, points: &[(usize, usize)]) -> Vec<[u8; 3]> {
    let told = app::check(dir.path(), None).unwrap();
    assert_eq!(told["errors"], 0, "{told:#}");
    let told = app::frames(dir.path(), None, &[at], &dir.join("out")).unwrap();
    let file = told["frames"][0]["file"].as_str().unwrap().to_string();
    let raw = ffmpeg(&["-i", &file, "-vf", "format=rgb24", "-f", "rawvideo", "-"]);
    points.iter().map(|(x, y)| *raw[(y * 320 + x) * 3..].first_chunk().unwrap()).collect()
}

#[track_caller]
fn near(a: [u8; 3], b: [u8; 3]) {
    assert!(a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 5), "{a:?} is not {b:?}");
}

/// A red box of 200x100 at 60, 40.
fn red(more: Value) -> Value {
    let mut own = json!({ "id": "it", "kind": "rect", "x": 60, "y": 40, "w": 200, "h": 100, "fill": "#ff0000" });
    own.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    own
}

#[test]
fn every_kind_of_element_is_seen_in_a_shape() {
    let dir = TempDir::new();
    let inner = json!([{ "id": "in", "kind": "rect", "x": 0, "y": 0, "w": 200, "h": 100, "fill": "#ff0000" }]);
    let kinds = [
        json!({}),
        json!({ "kind": "ellipse", "x": -40, "w": 400, "y": -40, "h": 260, "mask": { "shape": "circle", "w": 0.25 } }),
        json!({ "kind": "image", "src": "photo.png", "fill": null }),
        json!({ "kind": "video", "src": "clip.mp4", "fill": null }),
        json!({ "kind": "clip", "fill": null }),
        json!({ "kind": "group", "fill": null, "children": inner }),
        json!({ "kind": "rect", "fill": null, "children": inner }),
        json!({ "kind": "path", "d": "M0 0H200V100H0Z" }),
        json!({ "kind": "radials", "layers": [] }),
        json!({ "kind": "text", "fill": null, "color": "#ff0000", "style": "large", "align": "center", "y": -60, "h": 300, "content": [{ "text": "M" }],
            "mask": { "shape": "band", "h": 0.02 } }),
    ];
    for kind in kinds {
        let is_clip = kind["kind"] == "clip";
        for feather in [0, 4] {
            let mut own = red(json!({ "mask": { "shape": "circle", "w": 0.5, "feather": feather } }));
            for (name, value) in kind.as_object().unwrap() {
                if value.is_null() {
                    own.as_object_mut().unwrap().shift_remove(name);
                } else {
                    own[name] = value.clone();
                }
            }
            own["mask"]["feather"] = json!(feather);
            let clips = if is_clip { json!([{ "id": "c", "slot": "it", "src": "clip.mp4" }]) } else { json!([]) };
            film(&dir, json!([own]), clips);
            if kind["kind"] == "text" {
                let row: Vec<(usize, usize)> = (60..260).map(|x| (x, 90)).collect();
                let above: Vec<(usize, usize)> = (60..260).map(|x| (x, 70)).collect();
                let count = |row: &[(usize, usize)]| shown(&dir, 0.5, row).iter().filter(|c| c[0] > 100).count();
                assert!(count(&row) > 20 && count(&above) == 0, "{own}");
                continue;
            }
            let seen = shown(&dir, 0.5, &[(160, 90), (160, 46), (113, 90), (105, 90), (118, 48), (250, 90)]);
            for (i, want) in [RED, RED, RED, GROUND, GROUND, GROUND].into_iter().enumerate() {
                near(seen[i], want);
            }
        }
    }
}

#[test]
fn a_hard_edge_is_that_of_a_shape_that_is_filled() {
    let dir = TempDir::new();
    let row: Vec<(usize, usize)> = (100..220).flat_map(|x| [(x, 45), (x, 60), (x, 41)]).collect();
    film(&dir, json!([red(json!({ "mask": { "shape": "circle", "x": 0.503, "w": 0.45, "h": 0.97 } }))]), json!([]));
    let masked = shown(&dir, 0.5, &row);
    film(&dir, json!([red(json!({ "kind": "ellipse", "x": 115.6, "y": 41.5, "w": 90, "h": 97 }))]), json!([]));
    let filled = shown(&dir, 0.5, &row);
    assert!(filled.iter().any(|c| c[0] > 20 && c[0] < 230));
    masked.into_iter().zip(filled).for_each(|(a, b)| assert!(a[0].abs_diff(b[0]) <= 12, "{a:?} {b:?}"));
}

#[test]
fn sides_angles_and_holes() {
    let dir = TempDir::new();
    let (up, down, left, right) = ((160, 50), (160, 130), (70, 88), (250, 88));
    let check = |mask: Value, seen: [bool; 5]| {
        film(&dir, json!([red(json!({ "mask": mask }))]), json!([]));
        let got = shown(&dir, 0.5, &[(160, 91), up, down, left, right]);
        assert_eq!(got.iter().map(|c| c[0] > 128).collect::<Vec<_>>(), seen, "{mask}: {got:?}");
    };
    check(json!({ "shape": "line" }), [false, true, false, true, true]);
    check(json!({ "shape": "line", "invert": true }), [true, false, true, false, false]);
    check(json!({ "shape": "line", "angle": 90, "x": 0.4 }), [true, true, true, false, true]);
    check(json!({ "shape": "line", "angle": 180, "feather": 10, "y": 0.3 }), [true, false, true, true, true]);
    check(json!({ "shape": "band", "h": 0.4 }), [true, false, false, true, true]);
    check(json!({ "shape": "band", "h": 0.4, "angle": 90 }), [true, true, true, false, false]);
    check(json!({ "shape": "rectangle", "w": 0.2, "h": 1, "feather": 6, "invert": true }), [false, false, false, true, true]);
    check(json!({ "shape": "rectangle", "w": 0.3, "h": 0.2, "angle": 90 }), [true, false, false, false, false]);
    check(json!({ "shape": "circle", "w": 0 }), [false; 5]);
    check(json!({ "shape": "circle", "w": 0, "invert": true }), [true; 5]);
    // Points at the left, in half of the size in which it is written.
    check(json!({ "shape": "path", "d": "M0 0H100V100H0Z", "view": [200, 100], "w": 1, "h": 1 }), [false, false, false, true, false]);
    check(json!({ "shape": "path", "d": "M0 0H100V100H0Z", "w": 1, "h": 1 }), [true; 5]);
}

#[test]
fn its_numbers_move_and_the_shadow_follows() {
    let dir = TempDir::new();
    let motion =
        json!([{ "id": "open", "tracks": { "mask.w": [[0, 0], [0.5, 0.4, "none"]], "mask.x": [[0.5, 0.5], [0.8, 0.8, "none"]] } }]);
    film(&dir, json!([red(json!({ "mask": { "shape": "circle" }, "motion": motion }))]), json!([]));
    let points = [(160, 90), (190, 90), (220, 90)];
    let seen = |t: f64| shown(&dir, t, &points).iter().map(|c| c[0] > 128).collect::<Vec<_>>();
    assert_eq!(seen(0.0), [false, false, false]);
    assert_eq!(seen(0.3), [true, false, false]);
    assert_eq!(seen(0.5), [true, true, false]);
    assert_eq!(seen(0.9), [false, true, true]);
    let boxes = app::boxes(dir.path(), None, 0.25).unwrap();
    let own = boxes["elements"].as_array().unwrap().iter().find(|own| own["id"] == "it").unwrap();
    let n = |name: &str| own["mask"][name].as_f64().unwrap();
    assert!(own["mask"]["shape"] == "circle" && own["mask"]["invert"] == false, "{own}");
    assert!((n("w") - 0.2).abs() < 0.02 && (n("h") - 2.0 * n("w")).abs() < 0.001 && n("x") == 0.5, "{own}");
    assert_eq!(boxes["elements"][0]["mask"], Value::Null);
    let told = app::timeline(dir.path(), None).unwrap();
    let bars = told["scenes"][0]["elements"][1]["tweens"].as_array().unwrap();
    assert!(
        bars.iter().any(|bar| bar["prop"] == "mask.x" && bar["start"] == 0.5 && (bar["to"].as_f64().unwrap() - 0.8).abs() < 1e-6),
        "{bars:#?}"
    );

    // A shadow and an effect start from what the mask leaves.
    let shadow = json!({ "dy": 30, "blur": 0, "color": "#00ff00" });
    film(&dir, json!([red(json!({ "mask": { "shape": "rectangle", "w": 0.2, "h": 0.4 }, "shadow": shadow }))]), json!([]));
    let got = shown(&dir, 0.5, &[(160, 90), (160, 125), (160, 145), (100, 125)]);
    (near(got[0], RED), near(got[1], [0, 255, 0]), near(got[2], GROUND), near(got[3], GROUND));
    let effects = json!([{ "id": "turned", "kind": "invert" }, { "id": "soft", "kind": "blur", "amount": 6 }]);
    film(&dir, json!([red(json!({ "mask": { "shape": "rectangle", "w": 0.2, "h": 0.4 }, "effects": effects }))]), json!([]));
    let got = shown(&dir, 0.5, &[(160, 90), (182, 90), (230, 90)]);
    near(got[0], [0, 255, 255]);
    assert!(got[1][1] > 40 && got[1][1] < 200, "{got:?}");
    near(got[2], GROUND);
}

#[test]
fn what_is_wrong_with_a_mask_is_told() {
    let dir = TempDir::new();
    let says = |own: Value, code: &str, words: &[&str]| {
        film(&dir, json!([red(own.clone())]), json!([]));
        let told = app::check(dir.path(), None).unwrap();
        let has = |finding: &Value| {
            let message = finding["message"].as_str().unwrap();
            finding["code"] == code && words.iter().all(|word| message.contains(word))
        };
        assert!(told["findings"].as_array().unwrap().iter().any(has), "{own}: {told:#}");
    };
    let mask = |mask: Value| json!({ "mask": mask });
    says(mask(json!({ "shape": "cirle" })), "unknown-reference", &["mask/shape", "cirle", "circle"]);
    says(mask(json!({ "shape": "circle", "feather": -4 })), "invalid-value", &["feather", "circle", "from 0 to 1000"]);
    says(mask(json!({ "shape": "circle", "x": "a" })), "invalid-value", &["mask/x"]);
    says(mask(json!({ "shape": "circle", "wide": 1 })), "unknown-field", &["mask/wide", "feather"]);
    says(mask(json!({ "shape": "circle", "child": "a" })), "invalid-value", &["`child`", "`shape`", "not both"]);
    says(mask(json!({ "invert": true })), "invalid-value", &["needs a `child` or a `shape`"]);
    says(mask(json!({ "shape": "circle", "by": "light" })), "invalid-value", &["`by`", "`child`"]);
    says(mask(json!({ "child": "a", "x": 0.2 })), "invalid-value", &["`x`", "`shape`"]);
    says(mask(json!({ "shape": "path" })), "invalid-value", &["path", "`d`"]);
    says(mask(json!({ "shape": "path", "d": "Q nothing" })), "invalid-value", &["bad path data"]);
    says(mask(json!({ "shape": "path", "d": "M0 0H9V9Z", "view": [0, 4] })), "invalid-value", &["`view`"]);
    says(mask(json!({ "shape": "star", "d": "M0 0H9V9Z" })), "invalid-value", &["`d`", "star"]);
    says(json!({ "kind": "ellipse", "mask": { "child": "a" } }), "kind-mismatch", &["ellipse", "no children"]);
    says(json!({ "kind": "cover", "mask": { "shape": "circle" } }), "kind-mismatch", &["cover", "`mask`"]);
    let effect = json!([{ "id": "mask", "kind": "blur" }]);
    says(json!({ "mask": { "shape": "circle" }, "effects": effect }), "invalid-value", &["effects/mask", "`mask.x`"]);
    let moved = |mask: Value, tracks: Value| json!({ "mask": mask, "motion": [{ "id": "m", "tracks": tracks }] });
    says(moved(Value::Null, json!({ "mask.x": [[0, 0]] })), "unknown-reference", &["no mask", "`mask.x`"]);
    says(moved(json!({ "shape": "line" }), json!({ "mask.high": [[0, 0]] })), "unknown-reference", &["high"]);
    says(moved(json!({ "shape": "line" }), json!({ "mask.invert": [[0, 0]] })), "invalid-value", &["invert", "cannot be animated"]);
    says(moved(json!({ "shape": "line" }), json!({ "mask.x": [[0, 0], [1, 99]] })), "invalid-value", &["`x`", "from -10 to 10"]);

    // An effect that was called so before there were shapes keeps its tracks.
    let old = json!({ "effects": effect, "motion": [{ "id": "m", "tracks": { "mask.amount": [[0, 0], [1, 9]] } }] });
    film(&dir, json!([red(old)]), json!([]));
    assert_eq!(app::check(dir.path(), None).unwrap()["errors"], 0);
}

#[test]
fn the_editor_and_agents_are_told_what_there_is() {
    let told = app::effects(None);
    let masks = told["masks"].as_array().unwrap();
    let names: Vec<&str> = masks.iter().map(|mask| mask["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["line", "band", "circle", "rectangle", "heart", "star", "diamond", "hexagon", "triangle", "path"]);
    let params = |i: usize| masks[i]["params"].as_array().unwrap().iter().map(|param| param["name"].as_str().unwrap()).collect::<Vec<_>>();
    assert_eq!(params(0), ["x", "y", "angle", "feather", "invert"]);
    assert_eq!(params(3), ["x", "y", "w", "h", "angle", "feather", "radius", "invert"]);
    assert_eq!((&masks[2]["params"][3]["usual"], &masks[3]["params"][3]["usual"]), (&Value::Null, &json!(0.5)));
    assert_eq!(app::effects(Some("heart"))["masks"].as_array().unwrap().len(), 1);
    let guide = app::guide();
    assert!(names.iter().all(|name| guide.contains(&format!("`{name}`"))) && !guide.contains("{masks}"));
}
