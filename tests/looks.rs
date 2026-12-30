//! Effects, turning colours, sizes that change, masks, blending and shader transitions, from the film to the picture.
mod common;

use agentframes::app;
use common::{pixel, TempDir};
use serde_json::{json, Value};

/// A film of 320x180 whose only layout has these elements. The scenes are `a`, and `b` if a transition is given.
fn film(dir: &TempDir, elements: Value, transition: Value) {
    let mut scenes = vec![json!({ "id": "a", "layout": "main", "length": 2 })];
    if !transition.is_null() {
        scenes.push(json!({ "id": "b", "layout": "other", "length": 2, "transition": transition }));
    }
    let script = json!({ "fps": 30, "languages": ["en"], "outputs": ["en-wide"], "formats": [{ "name": "wide", "w": 320, "h": 180 }], "scenes": scenes });
    let ground = |id: &str, fill: &str| json!([{ "id": id, "kind": "rect", "x": 0, "y": 0, "w": "fill", "h": "fill", "fill": fill }]);
    let template = json!({
        "tokens": { "colors": { "ink": "#000000", "accent": "#ff0000" } },
        "layouts": { "main": { "formats": ["wide"], "elements": elements }, "other": { "formats": ["wide"], "elements": ground("ground", "#0000ff") } },
    });
    std::fs::write(dir.join("script.json"), script.to_string()).unwrap();
    std::fs::write(dir.join("template.json"), template.to_string()).unwrap();
}

#[track_caller]
fn shown(dir: &TempDir, at: f64, points: &[(usize, usize)]) -> Vec<[u8; 3]> {
    let told = app::check(dir.path(), None).unwrap();
    assert_eq!(told["errors"], 0, "{told:#}");
    let told = app::frames(dir.path(), None, &[at], &dir.join("out")).unwrap();
    let file = told["frames"][0]["file"].as_str().unwrap().to_string();
    points.iter().map(|(x, y)| pixel(std::path::Path::new(&file), *x, *y)).collect()
}

fn found(dir: &TempDir) -> Vec<(String, String)> {
    let told = app::check(dir.path(), None).unwrap();
    let word = |value: &Value| value.as_str().unwrap_or_default().to_string();
    told["findings"].as_array().unwrap().iter().map(|finding| (word(&finding["code"]), word(&finding["message"]))).collect()
}

#[track_caller]
fn near(a: [u8; 3], b: [u8; 3]) {
    assert!(a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 4), "{a:?} is not {b:?}");
}

const RED: [u8; 3] = [255, 0, 0];
const BLACK: [u8; 3] = [0, 0, 0];

fn square(more: Value) -> Value {
    let mut own = json!({ "id": "box", "kind": "rect", "x": 100, "y": 40, "w": 100, "h": 100, "fill": "accent" });
    own.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    own
}

#[test]
fn effects_run_in_their_order_and_can_be_animated() {
    let dir = TempDir::new();
    let effects = json!([{ "id": "turned", "kind": "invert" }, { "id": "off", "kind": "invert", "on": false }]);
    film(&dir, json!([square(json!({ "effects": effects }))]), Value::Null);
    let seen = shown(&dir, 0.5, &[(150, 90), (20, 90)]);
    near(seen[0], [0, 255, 255]);
    near(seen[1], BLACK);

    let motion = json!([{ "id": "m", "at": 0, "tracks": { "turned.amount": [[0, 0], [1, 1, "none"]] } }]);
    film(&dir, json!([square(json!({ "effects": effects, "motion": motion }))]), Value::Null);
    near(shown(&dir, 0.0, &[(150, 90)])[0], RED);
    near(shown(&dir, 0.5, &[(150, 90)])[0], [128, 128, 128]);
    near(shown(&dir, 1.5, &[(150, 90)])[0], [0, 255, 255]);
    // What reaches out of the element is not cut off.
    let soft = json!([{ "id": "soft", "kind": "blur", "amount": 10 }]);
    film(&dir, json!([square(json!({ "effects": soft }))]), Value::Null);
    let seen = shown(&dir, 0.5, &[(94, 90), (150, 90), (40, 90)]);
    assert!(seen[0][0] > 40 && seen[0][0] < 120, "{seen:?}");
    near(seen[1], RED);
    near(seen[2], BLACK);
}

#[test]
fn a_group_with_an_effect_changes_as_one_picture() {
    let dir = TempDir::new();
    let group = json!({ "id": "both", "kind": "group", "x": 0, "y": 0, "w": 320, "h": 180, "effects": [{ "id": "m", "kind": "mirror", "side": "left" }],
        "children": [{ "id": "box", "kind": "rect", "x": 20, "y": 40, "w": 60, "h": 60, "fill": "accent" }] });
    film(&dir, json!([group]), Value::Null);
    let seen = shown(&dir, 0.5, &[(50, 70), (270, 70), (160, 70)]);
    (near(seen[0], RED), near(seen[1], RED), near(seen[2], BLACK));
}

#[test]
fn colours_sizes_and_paths_turn_into_others() {
    let dir = TempDir::new();
    let tracks =
        json!({ "fill": [[0, "accent"], [1, "#0000ff", "none"]], "w": [[0, 20], [1, 100, "none"]], "radius": [[0, 0], [1, 50, "none"]] });
    film(&dir, json!([square(json!({ "motion": [{ "id": "m", "at": 0, "tracks": tracks }] }))]), Value::Null);
    let seen = shown(&dir, 0.0, &[(110, 90), (130, 90), (101, 41)]);
    (near(seen[0], RED), near(seen[1], BLACK), near(seen[2], RED));
    let seen = shown(&dir, 0.5, &[(110, 90), (150, 90), (170, 90)]);
    (near(seen[0], [128, 0, 128]), near(seen[1], [128, 0, 128]), near(seen[2], BLACK));
    let seen = shown(&dir, 1.5, &[(190, 90), (103, 43)]);
    (near(seen[0], [0, 0, 255]), near(seen[1], BLACK));

    let path = json!({ "id": "p", "kind": "path", "x": 0, "y": 0, "w": 320, "h": 180, "fill": "accent", "d": "M0 0H50V50H0Z",
        "motion": [{ "id": "m", "at": 0, "tracks": { "d": [[0, "M0 0L50 0L50 50L0 50Z"], [1, "M100 0L150 0L150 50L100 50Z", "none"]] } }] });
    film(&dir, json!([path]), Value::Null);
    let seen = shown(&dir, 0.5, &[(75, 25), (25, 25), (125, 25)]);
    (near(seen[0], RED), near(seen[1], BLACK), near(seen[2], BLACK));

    // A box keeps its children in their places, and still draws its own line.
    let holder = json!({ "id": "holder", "kind": "rect", "x": 20, "y": 20, "w": 200, "h": 100, "fill": "#00ff00",
        "motion": [{ "id": "m", "at": 0, "tracks": { "w": [[0, 200], [1, 100, "none"]] } }],
        "children": [{ "id": "inner", "kind": "rect", "x": 150, "y": 10, "w": 20, "h": 20, "fill": "accent" }] });
    film(&dir, json!([holder]), Value::Null);
    let seen = shown(&dir, 1.5, &[(60, 100), (160, 100), (180, 40)]);
    (near(seen[0], [0, 255, 0]), near(seen[1], BLACK), near(seen[2], RED));
}

#[test]
fn a_shader_transition_mixes_two_scenes_and_two_clips() {
    let dir = TempDir::new();
    let ground = json!([{ "id": "ground", "kind": "rect", "x": 0, "y": 0, "w": "fill", "h": "fill", "fill": "accent" }]);
    film(&dir, ground.clone(), json!({ "kind": "iris", "length": 1, "ease": "none", "x": 0.25 }));
    let points = [(80, 90), (300, 10)];
    let seen = shown(&dir, 1.5, &points);
    (near(seen[0], RED), near(seen[1], RED));
    let seen = shown(&dir, 2.5, &points);
    (near(seen[0], [0, 0, 255]), near(seen[1], RED));
    let seen = shown(&dir, 3.5, &points);
    (near(seen[0], [0, 0, 255]), near(seen[1], [0, 0, 255]));
    let told = app::timeline(dir.path(), None).unwrap();
    assert_eq!((&told["scenes"][1]["transition"]["kind"], &told["scenes"][1]["transition"]["x"]), (&json!("iris"), &json!(0.25)));
}

#[test]
fn what_is_wrong_is_told_with_its_place() {
    let dir = TempDir::new();
    let mut says = |own: Value, code: &str, words: &[&str]| {
        film(&dir, json!([square(own.clone())]), Value::Null);
        let found = found(&dir);
        assert!(found.iter().any(|(known, message)| known == code && words.iter().all(|word| message.contains(word))), "{own}: {found:#?}");
    };
    let motion = |tracks: Value| json!({ "effects": [{ "id": "w", "kind": "wave" }], "motion": [{ "id": "m", "tracks": tracks }] });
    says(json!({ "effects": [{ "id": "e", "kind": "wav" }] }), "unknown-reference", &["wav", "wave"]);
    says(json!({ "effects": [{ "id": "e", "kind": "sunshine" }] }), "unknown-reference", &["sunshine", "there are"]);
    says(json!({ "effects": [{ "id": "e", "kind": "wave", "amplitude": -4 }] }), "invalid-value", &["amplitude", "from 0 to 500"]);
    says(json!({ "effects": [{ "id": "e", "kind": "wave", "hight": 4 }] }), "invalid-value", &["hight", "amplitude"]);
    says(json!({ "effects": [{ "id": "e", "kind": "vignette", "color": "inc" }] }), "unknown-reference", &["inc"]);
    says(json!({ "effects": [{ "kind": "wave" }] }), "missing-id", &["effects"]);
    says(motion(json!({ "x.amplitude": [[0, 0]] })), "unknown-reference", &["effect", "\"x\""]);
    says(motion(json!({ "w.hight": [[0, 0]] })), "unknown-reference", &["hight"]);
    says(motion(json!({ "w.direction": [[0, "vertical"]] })), "invalid-value", &["cannot be animated"]);
    says(motion(json!({ "fill": [[0, 4]] })), "invalid-value", &["fill", "text"]);
    says(motion(json!({ "opacity": [[0, "ink"]] })), "invalid-value", &["ink", "no number"]);
    says(motion(json!({ "color": [[0, "ink"]] })), "kind-mismatch", &["rect", "color"]);
    says(motion(json!({ "colour": [[0, "ink"]] })), "invalid-value", &["colour", "color"]);
    says(json!({ "motion_blur": 900 }), "out-of-range", &["motion_blur"]);
    says(json!({ "mask": { "child": "nobody" } }), "unknown-reference", &["nobody"]);
    says(json!({ "motion": [{ "id": "m", "yoyo": true, "tracks": { "x": [[0, 0]] } }] }), "invalid-value", &["repeat"]);

    let ground = json!([{ "id": "ground", "kind": "rect", "x": 0, "y": 0, "w": "fill", "h": "fill", "fill": "accent" }]);
    for (transition, words) in [
        (json!({ "kind": "irs" }), vec!["irs", "iris"]),
        (json!({ "kind": "iris", "x": 3 }), vec!["`x`", "from 0 to 1"]),
        (json!({ "kind": "slide", "x": 0.5 }), vec!["`x`", "slide"]),
    ] {
        film(&dir, ground.clone(), transition.clone());
        let found = found(&dir);
        assert!(found.iter().any(|(_, message)| words.iter().all(|word| message.contains(word))), "{transition}: {found:#?}");
    }
}

#[test]
fn colours_are_renamed_wherever_they_are_used() {
    let dir = TempDir::new();
    let own = json!({
        "effects": [{ "id": "v", "kind": "vignette", "color": "accent" }],
        "motion": [{ "id": "m", "tracks": { "fill": [[0, "accent"], [1, "ink"]], "v.color": [[0, "ink"], [1, "accent"]] } }],
    });
    film(&dir, json!([square(own)]), Value::Null);
    let base = app::get(dir.path(), None).unwrap()["revision"].as_str().unwrap().to_string();
    let ops = json!([{ "op": "rename", "path": "template/tokens/colors/accent", "id": "brand" }]);
    let told = app::edit(dir.path(), &base, ops, agentframes::project::history::Author::Agent).unwrap();
    assert_eq!(told["findings"], json!([]));
    let own = app::get(dir.path(), Some("template/layouts/main/elements/box")).unwrap()["value"].clone();
    assert!(!own.to_string().contains("accent") && own.to_string().matches("brand").count() == 4, "{own}");
    // The tracks follow an effect that gets another name, and undoing takes both back.
    let rename = json!([{ "op": "rename", "path": "template/layouts/main/elements/box/effects/v", "id": "edges" }]);
    let author = agentframes::project::history::Author::Agent;
    let renamed = app::edit(dir.path(), told["revision"].as_str().unwrap(), rename, author).unwrap();
    assert_eq!(renamed["findings"], json!([]));
    let tracks = || app::get(dir.path(), Some("template/layouts/main/elements/box/motion/m/tracks")).unwrap()["value"].clone();
    assert!(tracks().get("edges.color").is_some() && tracks().get("v.color").is_none(), "{}", tracks());
    let told = app::undo(dir.path(), renamed["seq"].as_u64().unwrap(), author).unwrap();
    assert!(tracks().get("v.color").is_some(), "{}", tracks());
    let path = "template/layouts/main/elements/box/effects/v/amount";
    let base = told["revision"].as_str().unwrap();
    app::edit(dir.path(), base, json!([{ "op": "set", "path": path, "value": 0.9 }]), agentframes::project::history::Author::Agent)
        .unwrap();
    assert_eq!(app::get(dir.path(), Some(path)).unwrap()["value"], 0.9);
}
