//! Motion that repeats, and parts of an element that move one after the other: times, places and pictures.
mod common;

use std::path::{Path, PathBuf};

use agentframes::app;
use agentframes::model::{Fill, Node, Shape};
use agentframes::project::check::Finding;
use agentframes::project::compile::{self, Compiled};
use agentframes::project::{review, variant, Project};
use common::{ffmpeg, TempDir};
use serde_json::{json, Value};

fn template(elements: Value) -> Value {
    json!({
        "tokens": {
            "colors": { "ink": "#050a27", "accent": "#ff6b3d" },
            "fonts": { "jost": "Jost-VariableFont_wght.ttf" },
            "text": {
                "plain": { "font": "jost", "size": 40, "line_height": 1.25, "color": "ink" },
                "lined": { "font": "jost", "size": 60, "line_height": 1.25, "color": "#ffffff", "outline": { "width": 6, "color": "#1040ff" } },
                "wide": { "font": "jost", "size": 40, "line_height": 1.25, "color": "ink", "spacing": 12 },
            },
        },
        "layouts": { "main": { "formats": ["wide"], "elements": elements } },
    })
}

fn script(rest: Value) -> Value {
    let scene = with(json!({ "id": "a", "layout": "main", "length": 4 }), rest);
    json!({ "fps": 30, "languages": ["en"], "outputs": ["en-wide"], "formats": [{ "name": "wide", "w": 640, "h": 360 }], "scenes": [scene] })
}

fn with(mut value: Value, rest: Value) -> Value {
    value.as_object_mut().unwrap().extend(rest.as_object().unwrap().clone());
    value
}

fn output(elements: Value, rest: Value) -> (Option<Compiled>, Vec<Finding>) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fonts");
    let project = Project { dir, script: script(rest), template: template(elements) };
    let outputs = variant::outputs(&project.script).unwrap();
    compile::compile(&project, &outputs[0])
}

#[track_caller]
fn compiled(elements: Value) -> Compiled {
    let (compiled, found) = output(elements, json!({}));
    assert_eq!(found, []);
    compiled.unwrap()
}

/// The only finding, by its code and its words.
#[track_caller]
fn refused(elements: Value, code: &str, parts: &[&str]) {
    let found = output(elements, json!({})).1;
    assert_eq!(found.iter().map(|finding| finding.code).collect::<Vec<_>>(), [code], "{found:#?}");
    parts.iter().for_each(|part| assert!(found[0].message.contains(part), "no {part} in {}", found[0].message));
    assert!(found[0].fix.is_some(), "{found:#?}");
}

/// The warnings about parts that come too late, for a scene of 4 s.
fn late(elements: Value, rest: Value) -> Vec<Finding> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fonts");
    let project = Project { dir, script: script(rest), template: template(elements) };
    late_in(&project)
}

fn late_in(project: &Project) -> Vec<Finding> {
    let found = review::check(project, &variant::outputs(&project.script).unwrap());
    assert!(!review::has_errors(&found), "{found:#?}");
    found.into_iter().filter(|finding| finding.code == "stagger-too-long").collect()
}

#[track_caller]
fn says(finding: &Finding, message: &[&str], fix: &str) {
    message.iter().for_each(|part| assert!(finding.message.contains(part), "no {part} in {}", finding.message));
    assert!(finding.fix.as_ref().unwrap().contains(fix), "no {fix} in {:?}", finding.fix);
}

fn rect(id: &str, rest: Value) -> Value {
    with(json!({ "id": id, "kind": "rect", "x": 100, "y": 50, "w": 40, "h": 20, "fill": "ink" }), rest)
}

fn text(words: &str, rest: Value) -> Value {
    with(json!({ "id": "title", "kind": "text", "style": "plain", "x": 20, "y": 40, "content": [{ "text": words }] }), rest)
}

/// One entry of motion.
fn moved(tracks: Value, rest: Value) -> Value {
    json!({ "motion": [with(json!({ "id": "m", "tracks": tracks }), rest)] })
}

/// Something that is painted, with all that the nodes around it do to it.
#[derive(Clone, Debug)]
struct Seen {
    text: String,
    h: f32,
    x: f32,
    y: f32,
    scale: f32,
    rotation: f32,
    opacity: f32,
    color: String,
}

fn seen_in(nodes: &[Node], t: f64) -> Vec<Seen> {
    let mut all = Vec::new();
    for node in nodes {
        let (now, state) = (node.now(t), node.at(t));
        // A colour on the way between two is written with its opacity.
        let color = |fill: &Fill| match fill {
            Fill::Solid(color) if color.len() == 9 => color.trim_end_matches("ff").to_string(),
            Fill::Solid(color) => color.clone(),
            Fill::Linear { .. } => "gradient".into(),
        };
        let mut own = match &now.shape {
            Shape::Group { children } => seen_in(children, t),
            shape => {
                let (mut text, mut paint) = (String::new(), String::new());
                match shape {
                    Shape::Text { spans, part, .. } => {
                        let all: Vec<char> = spans.iter().flat_map(|span| span.text.chars()).collect();
                        let (from, to) = part.map_or((0, all.len()), |part| (part.from, part.to));
                        (text, paint) = (all[from..to].iter().collect(), color(&spans[0].color));
                    }
                    Shape::Rect { fill, .. } => paint = color(fill),
                    _ => {}
                }
                vec![Seen { text, h: now.h, x: 0.0, y: 0.0, scale: 1.0, rotation: 0.0, opacity: 1.0, color: paint }]
            }
        };
        for one in &mut own {
            (one.x, one.y, one.scale) = (one.x + state.x, one.y + state.y, one.scale * state.scale);
            (one.rotation, one.opacity) = (one.rotation + state.rotation, one.opacity * state.opacity);
        }
        all.extend(own);
    }
    all
}

fn seen(compiled: &Compiled, t: f64) -> Vec<Seen> {
    let scene = &compiled.film.scenes[0];
    [seen_in(&scene.under, t), seen_in(&scene.over, t)].concat()
}

#[track_caller]
fn near(got: impl IntoIterator<Item = f32>, want: &[f32]) {
    let got: Vec<f32> = got.into_iter().collect();
    assert!(got.len() == want.len() && got.iter().zip(want).all(|(a, b)| (a - b).abs() < 2e-3), "{got:?}, wanted {want:?}");
}

fn words(seen: &[Seen]) -> Vec<&str> {
    seen.iter().map(|one| one.text.as_str()).collect()
}

#[test]
fn an_entry_plays_again() {
    let there = json!({ "x": [[0, 0], [1, 100, "none"]] });
    let at = |rest: Value, times: &[f64]| {
        let compiled = compiled(json!([rect("dot", moved(there.clone(), rest))]));
        times.iter().map(|t| seen(&compiled, *t)[0].x).collect::<Vec<_>>()
    };
    let times = [0.5, 1.0, 1.25, 2.0, 2.75, 3.5];
    near(at(json!({ "repeat": 2 }), &times), &[50.0, 0.0, 25.0, 0.0, 75.0, 100.0]);
    near(at(json!({ "repeat": 0 }), &times), &[50.0, 100.0, 100.0, 100.0, 100.0, 100.0]);
    near(at(json!({ "repeat": 2, "yoyo": true }), &times), &[50.0, 100.0, 75.0, 0.0, 75.0, 100.0]);
    near(at(json!({ "repeat": 1, "yoyo": true }), &times), &[50.0, 100.0, 75.0, 0.0, 0.0, 0.0]);
    near(at(json!({ "repeat": 1, "pause": 0.5 }), &[0.5, 1.25, 1.5, 2.0, 3.0]), &[50.0, 100.0, 0.0, 50.0, 100.0]);
    near(at(json!({ "repeat": "end", "at": 0.5 }), &[0.25, 1.0, 2.0, 3.9]), &[0.0, 50.0, 50.0, 40.0]);
}

#[test]
fn a_play_is_the_whole_entry() {
    // The shorter track waits for the longer one, and so does what begins late.
    let tracks = json!({ "x": [[0, 0], [1, 100, "none"]], "y": [[0, 0], [0.5, 10, "none"]], "opacity": [[0.5, 0], [1, 1, "none"]] });
    let all = compiled(json!([rect("dot", moved(tracks, json!({ "repeat": 1 })))]));
    let now = |t: f64| seen(&all, t).remove(0);
    near([now(1.75).x, now(1.75).y, now(1.75).opacity], &[75.0, 10.0, 0.5]);
    near([now(1.25).x, now(1.25).y, now(1.25).opacity], &[25.0, 5.0, 0.0]);
    // It starts with the first keyframe, also if that is late.
    let late = json!({ "x": [[0.5, 0], [1, 100, "none"]], "y": [[0.75, 0], [1.5, 30, "none"]] });
    let all = compiled(json!([rect("dot", moved(late, json!({ "repeat": 1, "pause": 0.5 })))]));
    let now = |t: f64| seen(&all, t).remove(0);
    near([now(0.25).x, now(0.75).x, now(1.75).x, now(2.25).x, now(2.25).y, now(2.5).y], &[0.0, 50.0, 100.0, 50.0, 0.0, 10.0]);
    // There and back in one play.
    let all =
        compiled(json!([rect("dot", moved(json!({ "x": [[0, 0], [0.5, 100, "none"], [1, 0, "none"]] }), json!({ "repeat": "end" })))]));
    near([0.25, 1.25, 1.5, 3.75].map(|t| seen(&all, t)[0].x), &[50.0, 50.0, 100.0, 50.0]);
}

#[test]
fn colours_and_effects_play_again() {
    let effects = json!([{ "id": "soft", "kind": "blur", "amount": 4 }]);
    let tracks = json!({ "fill": [[0, "#000000"], [1, "#ffffff", "none"]], "soft.amount": [[0, 0], [1, 8, "none"]] });
    let all = compiled(json!([rect("dot", with(moved(tracks, json!({ "repeat": 1, "yoyo": true })), json!({ "effects": effects })))]));
    assert_eq!(seen(&all, 1.25)[0].color, seen(&all, 0.75)[0].color);
    assert_eq!(seen(&all, 3.0)[0].color, "#000000");
    fn amount(nodes: &[Node], t: f64) -> f32 {
        let own = |node: &Node| node.effects.first().map(|effect| effect.given(t).n("amount"));
        nodes.iter().find_map(own).expect("the effect lies on the element")
    }
    near([0.25, 1.25, 2.0].map(|t| amount(&all.film.scenes[0].under, t)), &[2.0, 6.0, 0.0]);
}

#[test]
fn a_loop_that_cannot_be() {
    let tracks = json!({ "x": [[0, 0], [1, 100]] });
    refused(json!([rect("dot", moved(tracks.clone(), json!({ "repeat": 2, "fit": "end" })))]), "invalid-value", &["repeat", "fit"]);
    let motion =
        json!([{ "id": "sway", "tracks": tracks, "repeat": "end" }, { "id": "leave", "at": 3, "tracks": { "x": [[0, 0], [0.5, 900]] } }]);
    refused(json!([rect("dot", json!({ "motion": motion }))]), "motion-overlap", &["sway", "leave"]);
    let motion = json!([{ "id": "sway", "tracks": tracks, "repeat": 1 }, { "id": "leave", "at": 2, "tracks": { "x": [[0, 100], [1, 900, "none"]] } }]);
    let all = compiled(json!([rect("dot", json!({ "motion": motion }))]));
    near([1.9, 2.5].map(|t| seen(&all, t)[0].x), &[seen(&all, 0.9)[0].x, 500.0]);
}

const RISE: &str = r#"{ "y": [[0, -20], [0.5, 0, "none"]] }"#;

fn rise() -> Value {
    serde_json::from_str(RISE).unwrap()
}

#[test]
fn letters_come_one_after_the_other() {
    let of = |rest: Value| compiled(json!([text("Tylko AB", moved(rise(), rest))]));
    let all = of(json!({ "stagger": { "each": 0.1, "by": "letters" } }));
    let now = seen(&all, 0.25);
    assert_eq!(words(&now), ["T", "y", "l", "k", "o", "A", "B"], "a space is no part and takes no time");
    near(now.iter().map(|one| one.y), &[-10.0, -14.0, -18.0, -20.0, -20.0, -20.0, -20.0]);
    near(seen(&all, 1.0).iter().map(|one| one.y), &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -4.0]);
    let now = |from: &str| seen(&of(json!({ "stagger": { "each": 0.1, "by": "letters", "from": from } })), 0.25);
    near(now("end").iter().map(|one| one.y), &[-20.0, -20.0, -20.0, -20.0, -18.0, -14.0, -10.0]);
    near(now("middle").iter().map(|one| one.y), &[-20.0, -18.0, -14.0, -10.0, -14.0, -18.0, -20.0]);
    let (one, two) = (now("random"), now("random"));
    assert_eq!(
        one.iter().map(|one| one.y).collect::<Vec<_>>(),
        two.iter().map(|one| one.y).collect::<Vec<_>>(),
        "every render is the same"
    );
    let mut sorted: Vec<f32> = one.iter().map(|one| one.y).collect();
    assert!(!sorted.is_sorted() && !sorted.iter().rev().is_sorted(), "{sorted:?} is no shuffle");
    sorted.sort_by(|a, b| b.total_cmp(a));
    near(sorted, &[-10.0, -14.0, -18.0, -20.0, -20.0, -20.0, -20.0]);
    // With an even number the two in the middle start.
    let even = compiled(json!([text("ABCD", moved(rise(), json!({ "stagger": { "each": 0.1, "by": "letters", "from": "middle" } })))]));
    near(seen(&even, 0.25).iter().map(|one| one.y), &[-14.0, -10.0, -10.0, -14.0]);
}

#[test]
fn words_and_lines() {
    let words_of = |words_in: &str, stagger: Value, t: f64| {
        seen(&compiled(json!([text(words_in, with(moved(rise(), json!({ "stagger": stagger })), json!({ "w": 200 })))])), t)
    };
    let now = words_of("Rank\u{a0}1 is well-known everywhere", json!(0.1), 0.25);
    assert_eq!(words(&now), ["Rank\u{a0}1", "is", "well-known", "everywhere"]);
    near(now.iter().map(|one| one.y), &[-10.0, -14.0, -18.0, -20.0]);
    let now = words_of("Rank one is well known everywhere", json!({ "each": 0.1, "by": "lines" }), 0.25);
    assert!(now.len() > 1 && words(&now).join(" ") == "Rank one is well known everywhere", "{now:?}");
    near(now[..2].iter().map(|one| one.y), &[-10.0, -14.0]);
}

#[test]
fn what_leaves_is_gone_in_time() {
    let leave = json!({ "opacity": [[0, 1], [0.5, 0, "none"]] });
    let all =
        compiled(json!([text("ABC", moved(leave.clone(), json!({ "at": { "end": -0.5 }, "stagger": { "each": 0.1, "by": "letters" } })))]));
    near(seen(&all, 3.6).iter().map(|one| one.opacity), &[0.4, 0.6, 0.8]);
    near(seen(&all, 3.29).iter().map(|one| one.opacity), &[1.0, 1.0, 1.0]);
    let stop = json!({ "to": 2 });
    let all = compiled(json!([text(
        "ABC",
        with(moved(leave, json!({ "at": { "end": -0.5 }, "stagger": { "each": 0.1, "by": "letters", "from": "end" } })), stop)
    )]));
    near(seen(&all, 1.6).iter().map(|one| one.opacity), &[0.8, 0.6, 0.4]);
}

#[test]
fn parts_and_the_whole_move_together() {
    let motion = json!([
        { "id": "in", "tracks": { "opacity": [[0, 0], [0.5, 1, "none"]], "y": [[0, -20], [0.5, 0, "none"]] }, "stagger": { "each": 0.1, "by": "letters" } },
        { "id": "out", "at": { "end": -0.5 }, "tracks": { "opacity": [[0, 1], [0.5, 0, "none"]] }, "stagger": 0.2 },
        { "id": "all", "tracks": { "x": [[0, 0], [4, 40, "none"]] } }
    ]);
    let all = compiled(json!([text("AB CD", json!({ "motion": motion, "opacity": 0.8, "rotation": 5 }))]));
    let now = seen(&all, 0.25);
    near(now.iter().map(|one| one.opacity), &[0.4, 0.24, 0.08, 0.0]);
    near(now.iter().flat_map(|one| [one.x, one.rotation]), &[2.5, 5.0, 2.5, 5.0, 2.5, 5.0, 2.5, 5.0]);
    near(seen(&all, 2.0).iter().map(|one| one.opacity), &[0.8; 4]);
    // The words leave: "AB" goes 0.2 s before "CD".
    near(seen(&all, 3.6).iter().map(|one| one.opacity), &[0.32, 0.32, 0.64, 0.64]);
}

#[test]
fn letters_take_colours_of_their_own() {
    let tracks = json!({ "color": [[0, "#000000"], [0.4, "#ffffff", "none"]] });
    let all = compiled(json!([text("ABC", moved(tracks, json!({ "stagger": { "each": 0.2, "by": "letters" } })))]));
    let colors: Vec<String> = seen(&all, 0.4).into_iter().map(|one| one.color).collect();
    assert_eq!(colors, ["#ffffff", "#808080", "#000000"]);
    // One for all of them later on.
    let motion = json!([
        { "id": "in", "tracks": { "color": [[0, "#000000"], [0.4, "#ffffff", "none"]] }, "stagger": { "each": 0.2, "by": "letters" } },
        { "id": "then", "at": 2, "tracks": { "color": [[0, "#ffffff"], [1, "#ff0000", "none"]] } }
    ]);
    let all = compiled(json!([text("ABC", json!({ "motion": motion }))]));
    let colors = |t: f64| seen(&all, t).into_iter().map(|one| one.color).collect::<Vec<_>>();
    assert_eq!((colors(0.0), colors(3.0)), (vec!["#000000".to_string(); 3], vec!["#ff0000".to_string(); 3]));
}

#[test]
fn captions_hand_the_parts_to_each_text() {
    let dir = TempDir::new();
    std::fs::copy("tests/fixtures/fonts/Jost-VariableFont_wght.ttf", dir.join("Jost-VariableFont_wght.ttf")).unwrap();
    ffmpeg(&["-f", "lavfi", "-i", "sine=d=2:r=48000", dir.join("vo.wav").to_str().unwrap()]);
    let timings = json!([[0.2, 0.4, "Add"], [0.4, 0.5, "a"], [0.5, 1.0, "filter."], [1.2, 1.5, "Save"], [1.5, 1.8, "it."]]);
    std::fs::write(dir.join("vo.json"), timings.to_string()).unwrap();
    let own = |rest: Value| with(json!({ "id": "lines", "kind": "captions", "style": "plain" }), rest);
    let of = |lines: Value| {
        let script = script(json!({ "voice": { "src": "vo.wav", "timings": "vo.json" } }));
        let project = Project { dir: dir.path().into(), script, template: template(json!([lines])) };
        let outputs = variant::outputs(&project.script).unwrap();
        compile::compile(&project, &outputs[0])
    };
    let enter = moved(rise(), json!({ "at": { "item": "start" }, "stagger": 0.1 }));
    let (compiled, found) = of(own(enter.clone()));
    assert_eq!(found, []);
    let compiled = compiled.unwrap();
    // "Add a filter." shows from 0.7 s, "Save it." from 1.7 s.
    let now = |t: f64| seen(&compiled, t).into_iter().filter(|one| one.opacity > 0.0).collect::<Vec<_>>();
    assert_eq!((words(&now(0.95)), words(&now(1.95))), (vec!["Add", "a", "filter."], vec!["Save", "it."]));
    near([now(0.95), now(1.95)].concat().iter().map(|one| one.y), &[-10.0, -14.0, -18.0, -10.0, -14.0]);
    // With an `item` the element itself holds texts that never show together.
    let item = json!({ "id": "x", "kind": "text", "style": "plain", "field": "caption" });
    let found = of(own(with(moved(rise(), json!({ "stagger": 0.1 })), json!({ "item": item, "style": null })))).1;
    assert_eq!(found.iter().map(|finding| finding.code).collect::<Vec<_>>(), ["kind-mismatch"], "{found:#?}");
    assert!(found[0].fix.as_ref().unwrap().contains("item"));
}

#[test]
fn an_accent_stays_with_its_letter() {
    let all = compiled(json!([text("e\u{301}a\u{328}x", moved(rise(), json!({ "stagger": { "each": 0.1, "by": "letters" } })))]));
    assert_eq!(words(&seen(&all, 0.0)), ["e\u{301}", "a\u{328}", "x"]);
}

#[test]
fn a_plain_clip_zooms_again() {
    let zoom = moved(json!({ "scale": [[0, 1], [1, 1.2, "none"]] }), json!({ "repeat": "end", "yoyo": true }));
    let slot = with(json!({ "id": "screen", "kind": "clip", "x": 0, "y": 0, "w": 640, "h": 360 }), zoom);
    let clip = |id: &str, rest: Value| with(json!({ "id": id, "slot": "screen", "src": "a.mp4" }), rest);
    let (compiled, found) = output(json!([slot]), json!({ "clips": [clip("one", json!({ "out": 1.5 })), clip("two", json!({}))] }));
    assert_eq!(found, []);
    let clips = compiled.unwrap().clips;
    assert_eq!(clips.len(), 2, "it is still copied and not drawn");
    // As the clips are prepared: from the first tween to the last, at the frames of each part.
    let scale = |i: usize, t: f64| clips[i].scale.iter().filter(|tween| t >= tween.at).fold(1.0, |_, tween| tween.value(t));
    near([scale(0, 0.5), scale(0, 1.0), scale(0, 44.0 / 30.0)], &[1.1, 1.2, 1.2 - 0.2 * 14.0 / 30.0]);
    near([scale(1, 0.0), scale(1, 0.5), scale(1, 1.0)], &[1.1, 1.0, 1.1]);
}

#[test]
fn a_morph_keeps_loops_and_no_entrance_of_letters() {
    let motion = |x: f64| {
        json!([
            { "id": "in", "tracks": { "opacity": [[0, 0], [0.5, 1, "none"]] }, "stagger": { "each": 0.4, "by": "letters" } },
            { "id": "sway", "tracks": { "y": [[0, x], [1, 0, "none"]] }, "repeat": "end", "yoyo": true }
        ])
    };
    let mut script = script(json!({}));
    let next = json!({ "id": "b", "layout": "main", "length": 4, "transition": { "kind": "morph", "length": 0.5 } });
    script["scenes"].as_array_mut().unwrap().push(next);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fonts");
    let project = Project { dir, script, template: template(json!([text("ABCDEFG", json!({ "motion": motion(-10.0) }))])) };
    let outputs = variant::outputs(&project.script).unwrap();
    let (compiled, found) = compile::compile(&project, &outputs[0]);
    assert_eq!(found, []);
    let compiled = compiled.unwrap();
    let last = compiled.film.scenes.last().unwrap();
    let now = seen_in(&[&last.under[..], &last.over[..]].concat(), 0.75);
    near(now.iter().map(|one| one.opacity), &[1.0; 7]);
    near([now[0].y], &[-2.5]);
}

fn boxes(count: usize) -> Value {
    (0..count).map(|i| rect(&format!("b{i}"), json!({ "x": 100 * i, "y": 0 }))).collect()
}

fn group(children: Value, rest: Value) -> Value {
    with(json!({ "id": "all", "kind": "group", "x": 10, "y": 10, "w": 500, "h": 100, "children": children }), rest)
}

#[test]
fn children_are_parts() {
    let stagger = json!({ "stagger": { "each": 0.1, "by": "letters" } });
    let motion = moved(rise(), stagger.clone());
    let row = with(motion.clone(), json!({ "row": { "gap": 10 } }));
    for all in [group(boxes(3), motion.clone()), group(boxes(3), row)] {
        near(seen(&compiled(json!([all])), 0.25).iter().map(|one| one.y), &[-10.0, -14.0, -18.0]);
    }
    // A box with children stands still itself.
    let card = with(rect("card", json!({ "w": 400, "h": 100, "children": boxes(2) })), motion.clone());
    near(seen(&compiled(json!([card])), 0.25).iter().map(|one| one.y), &[0.0, -10.0, -14.0]);
    // Each turns around its own middle.
    let all = compiled(json!([group(boxes(2), moved(json!({ "rotation": [[0, 90], [1, 0]] }), stagger.clone()))]));
    let origins = |nodes: &[Node]| -> Vec<(f32, f32)> {
        let Shape::Group { children } = &nodes[0].shape else { panic!("no group") };
        children.iter().map(|part| part.origin).collect()
    };
    assert_eq!(origins(&all.film.scenes[0].under), [(30.0, 20.0), (130.0, 20.0)]);
    // The one that masks is none.
    let masked = with(group(boxes(3), motion), json!({ "mask": { "child": "b0" } }));
    near(seen(&compiled(json!([masked])), 0.25).iter().map(|one| one.y), &[-10.0, -14.0]);
}

#[test]
fn rows_of_a_repeat_are_parts() {
    let list = json!({ "id": "list", "kind": "repeat", "items": { "field": "rows" }, "x": 0, "y": 0, "w": 600, "h": 300, "column": {},
        "item": text("", json!({ "id": "line", "x": 0, "y": 0, "content": null, "field": "name" })), "motion": [{ "id": "m", "tracks": rise(), "stagger": 0.1 }] });
    let (compiled, found) =
        output(json!([list]), json!({ "fields": { "rows": [{ "name": "one" }, { "name": "two" }, { "name": "three" }] } }));
    assert_eq!(found, []);
    let now = seen(&compiled.unwrap(), 0.25);
    assert_eq!(words(&now), ["one", "two", "three"]);
    near(now.iter().map(|one| one.y), &[-10.0, -14.0, -18.0]);
}

#[test]
fn children_take_sizes_and_colours() {
    let tracks = json!({ "h": [[0, 0], [0.5, 50, "none"]], "fill": [[0, "#000000"], [0.5, "#ffffff", "none"]] });
    let mixed = json!([rect("one", json!({})), text("word", json!({})), rect("two", json!({}))]);
    let all = compiled(json!([group(mixed, moved(tracks, json!({ "stagger": 0.1 })))]));
    let now = seen(&all, 0.7);
    near([now[0].h, now[2].h], &[50.0, 50.0]);
    let now = seen(&all, 0.25);
    near([now[0].h, now[2].h], &[25.0, 5.0]);
    assert_eq!([&now[0].color, &now[1].color, &now[2].color], ["#808080", "#050a27", "#1a1a1a"], "a text has no `fill`");
}

#[test]
fn a_child_text_takes_the_colour_and_splits() {
    let split = |motion: Value| with(moved(rise(), json!({ "stagger": { "each": 0.1, "by": "letters" } })), motion);
    let tracks = json!({ "color": [[0, "#000000"], [0.4, "#ffffff", "none"]] });
    let words_in = json!([text("AB", split(json!({ "id": "one" }))), text("CD", split(json!({ "id": "two" })))]);
    let all = compiled(json!([group(words_in, moved(tracks, json!({ "stagger": 0.2 })))]));
    let now = seen(&all, 0.4);
    assert_eq!(now.iter().map(|one| one.color.as_str()).collect::<Vec<_>>(), ["#ffffff", "#ffffff", "#808080", "#808080"]);
}

#[test]
fn what_cannot_be_staggered() {
    let effects = json!({ "effects": [{ "id": "soft", "kind": "blur", "amount": 4 }] });
    let stagger = json!({ "stagger": 0.1 });
    let soft = moved(json!({ "soft.amount": [[0, 0], [1, 8]] }), stagger.clone());
    refused(json!([text("one two", with(soft, effects))]), "invalid-value", &["soft.amount", "stagger"]);
    refused(json!([group(boxes(2), moved(json!({ "color": [[0, "ink"], [1, "accent"]] }), stagger.clone()))]), "kind-mismatch", &["color"]);
    refused(json!([text("one two", moved(json!({ "w": [[0, 0], [1, 50]] }), stagger.clone()))]), "kind-mismatch", &["`w`"]);
    // What has no parts moves as a whole.
    near([seen(&compiled(json!([rect("dot", moved(rise(), stagger))])), 0.25)[0].y], &[-10.0]);
}

/// Pixels of the film at a moment, three bytes each.
fn picture(elements: Value, t: f64) -> Vec<u8> {
    let dir = TempDir::new();
    std::fs::copy("tests/fixtures/fonts/Jost-VariableFont_wght.ttf", dir.join("Jost-VariableFont_wght.ttf")).unwrap();
    let ground = json!({ "id": "ground", "kind": "rect", "x": 0, "y": 0, "w": "fill", "h": "fill", "fill": "#e8ecf4" });
    let all: Vec<Value> = [vec![ground], elements.as_array().unwrap().clone()].concat();
    std::fs::write(dir.join("script.json"), script(json!({})).to_string()).unwrap();
    std::fs::write(dir.join("template.json"), template(json!(all)).to_string()).unwrap();
    let told = app::frames(dir.path(), None, &[t], &dir.join("out")).unwrap();
    let file = PathBuf::from(told["frames"][0]["file"].as_str().unwrap());
    ffmpeg(&["-i", file.to_str().unwrap(), "-pix_fmt", "rgb24", "-f", "rawvideo", "-"])
}

fn most(a: &[u8], b: &[u8]) -> u8 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap()
}

#[test]
fn split_text_at_rest_is_the_whole_text() {
    let across = json!({ "linear": { "angle": 100, "stops": [[0, "#ff2060"], [1, "#2040ff"]] } });
    for (name, own) in [
        ("kerning", text("AVATAR Tylko fi", json!({}))),
        ("gradient", text("AVATAR Tylko", json!({ "color": across }))),
        ("outline", text("AVATAR Tylko", json!({ "style": "lined" }))),
        ("spacing", text("AVATAR", json!({ "style": "wide" }))),
        ("right", text("To the right side of the box", json!({ "w": 300, "align": "right" }))),
        ("centre", text("In the middle of the box", json!({ "w": 300, "align": "center" }))),
        ("colours", with(text("", json!({})), json!({ "content": [{ "text": "AV", "color": "accent" }, { "text": "ATAR one" }] }))),
        ("shadow", text("AVATAR", json!({ "shadow": { "dy": 6, "blur": 12, "color": "#000000a0" } }))),
        ("faded shadow", text("AVATAR", json!({ "shadow": { "dy": 30, "blur": 12, "color": "#000000" }, "opacity": 0.6 }))),
        ("faded glow", text("AVATAR", json!({ "effects": [{ "id": "soft", "kind": "blur", "amount": 10 }], "opacity": 0.6 }))),
    ] {
        let whole = picture(json!([own]), 3.0);
        assert!(whole.chunks(3).any(|pixel| pixel != [0xe8, 0xec, 0xf4]), "{name} shows nothing");
        for by in ["letters", "words", "lines"] {
            let tracks = json!({ "y": [[0, 30], [0.3, 0]], "opacity": [[0, 0], [0.3, 1]], "rotation": [[0, 40], [0.3, 0]] });
            let split = with(own.clone(), moved(tracks, json!({ "stagger": { "each": 0.02, "by": by } })));
            assert!(most(&whole, &picture(json!([split]), 3.0)) <= 2, "{name} by {by}: {}", most(&whole, &picture(json!([split]), 3.0)));
        }
    }
}

#[test]
fn a_fading_letter_hides_the_line_below_it() {
    // Far from each other, so that nothing overlaps: then half of each letter is half of the text.
    for tracks in [json!({ "opacity": [[0, 0], [1, 1, "none"]] }), json!({ "blur": [[0, 4], [1, 0, "none"]] })] {
        let own = |rest: Value| json!([text("O I O", with(moved(tracks.clone(), rest), json!({ "style": "lined" })))]);
        let whole = picture(own(json!({})), 0.5);
        for by in ["letters", "words"] {
            let split = picture(own(json!({ "stagger": { "each": 0, "by": by } })), 0.5);
            assert!(most(&whole, &split) <= 3, "by {by}: {}", most(&whole, &split));
        }
    }
}

/// The first and the last column with something on it.
fn columns(picture: &[u8]) -> (usize, usize) {
    let has = |x: &usize| (0..360).any(|y| picture[(y * 640 + x) * 3].abs_diff(0xe8) > 60);
    let all: Vec<usize> = (0..640).filter(has).collect();
    (*all.first().expect("something shows"), *all.last().unwrap())
}

#[test]
fn a_letter_grows_from_its_middle() {
    // Only the second letter shows, at full size and at half of it.
    let shown = |scale: f64| {
        let motion = json!([
            { "id": "one", "tracks": { "opacity": [[0, 0], [0.1, 1], [0.9, 1], [1, 0]] }, "stagger": { "each": 1, "by": "letters" } },
            { "id": "size", "tracks": { "scale": [[0, scale]] }, "stagger": { "each": 0, "by": "letters" } }
        ]);
        columns(&picture(json!([text("IOI", json!({ "motion": motion }))]), 1.5))
    };
    let (a, b) = (shown(1.0), shown(0.5));
    let middle = |(from, to): (usize, usize)| (from + to) as f64 / 2.0;
    assert!((middle(a) - middle(b)).abs() <= 1.0 && (b.1 - b.0) * 10 < (a.1 - a.0) * 7, "{a:?} and {b:?}");
}

#[test]
fn the_timeline_tells_loops_and_parts() {
    let dir = TempDir::new();
    std::fs::copy("tests/fixtures/fonts/Jost-VariableFont_wght.ttf", dir.join("Jost-VariableFont_wght.ttf")).unwrap();
    let motion = json!([
        { "id": "in", "at": 0.5, "tracks": { "y": [[0, 30], [0.4, 0]], "color": [[0, "accent"], [0.4, "ink"]] }, "stagger": { "each": 0.1, "by": "letters", "from": "end" } },
        { "id": "sway", "tracks": { "x": [[0, 0], [1, 10]] }, "repeat": "end", "yoyo": true, "pause": 0.2 }
    ]);
    std::fs::write(dir.join("script.json"), script(json!({})).to_string()).unwrap();
    std::fs::write(dir.join("template.json"), template(json!([text("AB CD", json!({ "motion": motion }))])).to_string()).unwrap();
    let told = app::timeline(dir.path(), None).unwrap();
    let bar = &told["scenes"][0]["elements"][0];
    let of = |prop: &str| {
        bar["tweens"].as_array().unwrap().iter().find(|tween| tween["prop"] == prop).unwrap_or_else(|| panic!("no {prop} in {bar:#}"))
    };
    assert_eq!(of("x")["again"], json!({ "at": 0.0, "length": 1.0, "pause": 0.2, "times": null, "yoyo": true }));
    assert_eq!(of("x").get("parts"), None);
    let parts = json!({ "count": 4, "each": 0.1, "by": "letters", "from": "end", "spread": 0.3 });
    for prop in ["y", "color"] {
        assert_eq!((&of(prop)["parts"], &of(prop)["start"], &of(prop)["end"]), (&parts, &json!(0.5), &json!(0.9)), "{prop}");
    }
    // The box of the element does not move with its first letter.
    let boxes = app::boxes(dir.path(), None, 0.5).unwrap();
    assert_eq!(boxes["elements"][0]["state"]["y"], 0.0);
}

/// 37 letters in 7 words.
const LONG: &str = "Forty small ones wait hereto comein atlasts";

fn enter() -> Value {
    json!({ "opacity": [[0, 0], [0.5, 1]], "y": [[0, 20], [0.3, 0]] })
}

fn letters(each: f64) -> Value {
    json!({ "stagger": { "each": each, "by": "letters" } })
}

#[test]
fn letters_that_never_arrive() {
    let of = |each: f64, rest: Value| late(json!([text(LONG, with(moved(enter(), letters(each)), rest))]), json!({}));
    // The last of them starts after 36 * 0.15 s and takes 0.5 s; there are 4 s, so 3.5 s for 36 steps.
    let found = of(0.15, json!({}));
    assert_eq!((found.len(), found[0].element.as_deref(), found[0].time), (1, Some("title"), Some(3.967)));
    says(&found[0], &["motion/m", "the last of 37 letters", "5.9 s", "gone at 4 s"], "`each` 0.097 or less");
    assert_eq!((of(0.097, json!({})), of(0.05, json!({}))), (vec![], vec![]));
    says(&of(0.05, json!({ "to": 2 }))[0], &["2.3 s", "gone at 2 s"], "0.041");
    // From the middle there are half as many steps.
    let middle = |each: f64| with(moved(enter(), json!({ "stagger": { "each": each, "by": "letters", "from": "middle" } })), json!({}));
    assert_eq!(late(json!([text(LONG, middle(0.15))]), json!({})), []);
    says(&late(json!([text(LONG, middle(0.25))]), json!({}))[0], &["5 s"], "0.194");
    // Without a delay none of them is late because of the others.
    assert_eq!(late(json!([text(LONG, moved(json!({ "opacity": [[0, 0], [9, 1]] }), json!({})))]), json!({})), []);
    // Even the first has no time to arrive.
    says(&of(0.1, json!({ "to": 0.4 }))[0], &["gone at 0.4 s"], "show it longer");
}

#[test]
fn children_that_never_arrive() {
    let all = group(boxes(6), moved(json!({ "h": [[0, 0], [1, 50]] }), json!({ "stagger": 1 })));
    says(&late(json!([all]), json!({}))[0], &["the last of 6 children", "6 s", "gone at 4 s"], "0.6 or less");
}

#[test]
fn letters_that_leave_before_they_are_there() {
    let entries = |out: Value| {
        json!([with(json!({ "id": "in", "tracks": enter() }), letters(0.09)), with(json!({ "id": "out", "at": { "end": -0.5 } }), out)])
    };
    let of = |out: Value| late(json!([text(LONG, json!({ "motion": entries(out) }))]), json!({}));
    let fade = json!({ "opacity": [[0, 1], [0.5, 0]] });
    // The last letter is there at 3.74 s, and the text fades from 3.5 s on.
    let found = of(json!({ "tracks": fade }));
    assert_eq!(found.len(), 1);
    says(&found[0], &["motion/in", "3.74 s", "begins to leave at 3.5 s"], "0.083 or less");
    assert_eq!(of(json!({ "tracks": { "scale": [[0, 1], [0.5, 0]] } })).len(), 1);
    // What does not hide it is no exit.
    assert_eq!(of(json!({ "tracks": { "x": [[0, 0], [0.5, 40]], "opacity": [[0, 1], [0.5, 0.5]] } })), []);
    // The words leave one after the other, and the last at 3.5 s. From the end the last word is the first, at 2.9 s.
    assert_eq!(of(json!({ "tracks": fade, "stagger": 0.1 })).len(), 1);
    says(&of(json!({ "tracks": fade, "stagger": { "each": 0.1, "from": "end" } }))[0], &["leave at 2.9 s"], "0.066");
    // The group around it fades.
    let around = with(moved(fade, json!({ "at": { "end": -1 } })), json!({ "id": "around" }));
    let own = text(LONG, moved(enter(), letters(0.09)));
    let found = late(json!([with(group(json!([own]), json!({ "w": 640, "h": 300 })), around)]), json!({}));
    says(&found[0], &["begins to leave at 3 s"], "0.069");
}

#[test]
fn what_is_not_late() {
    let leave = json!({ "opacity": [[0, 1], [0.5, 0]] });
    for motion in [
        // Exits, colours and what sways without an end hide nothing.
        moved(leave.clone(), with(letters(0.2), json!({ "at": 2 }))),
        moved(leave, with(letters(0.05), json!({ "at": { "end": -0.5 } }))),
        moved(json!({ "color": [[0, "ink"], [1, "accent"]] }), letters(0.2)),
        moved(json!({ "y": [[0, 0], [0.5, -20]] }), with(letters(0.2), json!({ "repeat": "end", "yoyo": true }))),
    ] {
        assert_eq!(late(json!([text(LONG, motion.clone())]), json!({})), [], "{motion}");
    }
}

#[test]
fn what_a_morph_brings_does_not_come_in() {
    let dir = TempDir::new();
    std::fs::copy("tests/fixtures/fonts/Jost-VariableFont_wght.ttf", dir.join("Jost-VariableFont_wght.ttf")).unwrap();
    let mut script = script(json!({}));
    let next = json!({ "id": "b", "layout": "main", "length": 4, "transition": { "kind": "morph", "length": 0.5 } });
    script["scenes"].as_array_mut().unwrap().push(next);
    let line = |id: &str| json!({ "id": id, "kind": "path", "x": 0, "y": 0, "w": 100, "h": 100, "d": "M0 0L100 100", "stroke": { "width": 4, "color": "ink" } });
    let lines = group(json!([line("one"), line("two")]), moved(json!({ "drawn": [[0, 0], [1, 1]] }), json!({ "stagger": 0.5 })));
    let elements = json!([text(LONG, moved(enter(), letters(0.15))), lines]);
    std::fs::write(dir.join("script.json"), script.to_string()).unwrap();
    std::fs::write(dir.join("template.json"), template(elements).to_string()).unwrap();
    let project = Project::open(dir.path()).unwrap();
    // Only the first scene has an entrance that can be late, and bars for it.
    let found = late_in(&project);
    assert_eq!(found.iter().map(|finding| finding.scene.as_deref()).collect::<Vec<_>>(), [Some("a")], "{found:#?}");
    let told = app::timeline(dir.path(), None).unwrap();
    let bars = |scene: usize, element: usize| told["scenes"][scene]["elements"][element]["tweens"].as_array().unwrap().len();
    assert_eq!([bars(0, 0), bars(0, 1), bars(1, 0), bars(1, 1)], [2, 1, 0, 0]);
    let outputs = variant::outputs(&project.script).unwrap();
    let compiled = compile::compile(&project, &outputs[0]).0.unwrap();
    fn drawn(nodes: &[Node], t: f64) -> Vec<f32> {
        let own = |node: &Node| match &node.shape {
            Shape::Group { children } => drawn(children, t),
            Shape::Path { .. } => vec![node.at(t).drawn],
            _ => Vec::new(),
        };
        nodes.iter().flat_map(own).collect()
    }
    let last = compiled.film.scenes.last().unwrap();
    assert_eq!(drawn(&last.under, 0.6), [1.0, 1.0]);
}

#[test]
fn a_long_caption_and_the_film_itself() {
    let dir = TempDir::new();
    std::fs::copy("tests/fixtures/fonts/Jost-VariableFont_wght.ttf", dir.join("Jost-VariableFont_wght.ttf")).unwrap();
    ffmpeg(&["-f", "lavfi", "-i", "sine=d=2:r=48000", dir.join("vo.wav").to_str().unwrap()]);
    let timings = json!([[0.2, 0.4, "Add"], [0.4, 0.5, "a"], [0.5, 1.0, "filter."], [1.2, 1.5, "Save"], [1.5, 1.8, "it."]]);
    std::fs::write(dir.join("vo.json"), timings.to_string()).unwrap();
    let motion = moved(enter(), with(letters(0.05), json!({ "at": { "item": "start" } })));
    let lines = with(json!({ "id": "lines", "kind": "captions", "style": "plain" }), motion);
    let voice = json!({ "voice": { "src": "vo.wav", "timings": "vo.json" } });
    let project = Project { dir: dir.path().into(), script: script(voice), template: template(json!([lines])) };
    // "Add a filter." shows for 0.8 s with 11 letters, "Save it." for 0.6 s with 7: one warning, with what fits both.
    let found = late_in(&project);
    assert_eq!(found.len(), 1, "{found:#?}");
    says(&found[0], &["lines/2", "the last of 7 letters", "gone at 2.3 s"], "0.016");

    // An element of the film counts in seconds of the film and is told once.
    let mut script = script(json!({}));
    script["scenes"].as_array_mut().unwrap().push(json!({ "id": "b", "layout": "main", "length": 2 }));
    script["elements"] = json!([text(LONG, with(moved(enter(), with(letters(0.2), json!({ "at": 1 }))), json!({ "id": "over" })))]);
    let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fonts");
    let found = late_in(&Project { dir: fonts, script, template: template(json!([])) });
    assert_eq!((found.len(), found[0].scene.as_deref(), found[0].element.as_deref()), (1, None, Some("over")), "{found:#?}");
    says(&found[0], &["script/elements/over/motion/m", "8.7 s", "gone at 6 s"], "0.125");
}
