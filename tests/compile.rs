mod common;

use std::path::{Path, PathBuf};

use agentframes::model::{Ease, Node, Prop, Reel, Shape, State, Tween};
use agentframes::project::check::Finding;
use agentframes::project::compile::{self, ClipJob, Compiled, SceneTime};
use agentframes::project::{variant, Project};
use agentframes::render;
use common::{ffmpeg, pixel, small, TempDir};
use serde_json::{json, Value};

fn fonts() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fonts")
}

/// A film at 30 fps with the layout `main` and one horizontal output per language. Paths start at the fixture fonts.
fn film(elements: Value, scenes: Value) -> Project {
    let script = json!({
        "fps": 30, "languages": ["en", "pl"], "outputs": ["en-wide", "pl-wide"], "scenes": scenes,
        "formats": [{"name": "wide", "w": 1920, "h": 1080}],
    });
    let template = json!({
        "tokens": {
            "colors": {"ink": "#050a27"},
            "fonts": {"jost": "Jost-VariableFont_wght.ttf"},
            "text": {"plain": {"font": "jost", "size": 40, "line_height": 1.25, "color": "ink"}},
        },
        "presets": {
            "rise": {"params": {"from": 48, "time": 0.5}, "tracks": {"y": [[0, "$from"], ["$time", 0, "power3Out"]]}},
        },
        "layouts": {"main": {"formats": ["wide"], "elements": elements}},
    });
    Project { dir: fonts(), script, template }
}

fn with(mut value: Value, rest: Value) -> Value {
    value.as_object_mut().unwrap().extend(rest.as_object().unwrap().clone());
    value
}

fn scene(rest: Value) -> Value {
    with(json!({"id": "a", "layout": "main", "length": 4}), rest)
}

fn output(project: &Project, name: &str) -> (Option<Compiled>, Vec<Finding>) {
    let outputs = variant::outputs(&project.script).unwrap();
    compile::compile(project, outputs.iter().find(|o| o.name == name).unwrap())
}

#[track_caller]
fn clean(project: &Project, name: &str) -> Compiled {
    let (compiled, found) = output(project, name);
    assert_eq!(found, []);
    compiled.unwrap()
}

/// One scene with these elements, without any fault.
#[track_caller]
fn compiled(elements: Value, rest: Value) -> Compiled {
    clean(&film(elements, json!([scene(rest)])), "en-wide")
}

fn found(elements: Value, rest: Value) -> Vec<Finding> {
    output(&film(elements, json!([scene(rest)])), "en-wide").1
}

fn codes(found: &[Finding]) -> Vec<(&str, Option<&str>)> {
    found.iter().map(|f| (f.code, f.element.as_deref())).collect()
}

/// The only finding, after checking its code and that it belongs somewhere and can be fixed.
#[track_caller]
fn only(found: Vec<Finding>, code: &str, element: Option<&str>) -> Finding {
    assert_eq!(codes(&found), [(code, element)], "{found:#?}");
    let finding = found.into_iter().next().unwrap();
    assert_eq!((finding.scene.as_deref(), &finding.outputs[..]), (Some("a"), &["en-wide".to_string()][..]));
    assert!(finding.fix.as_ref().is_some_and(|fix| !fix.is_empty()), "{finding:?}");
    finding
}

fn says(finding: &Finding, parts: &[&str]) {
    parts.iter().for_each(|part| assert!(finding.message.contains(part), "no {part} in {}", finding.message));
}

fn rect(id: &str, rest: Value) -> Value {
    with(json!({"id": id, "kind": "rect", "x": 100, "y": 50, "w": 40, "h": 20, "fill": "ink"}), rest)
}

fn text(id: &str, words: &str, rest: Value) -> Value {
    with(json!({"id": id, "kind": "text", "style": "plain", "content": [{"text": words}]}), rest)
}

fn slot(rest: Value) -> Value {
    with(json!({"id": "screen", "kind": "clip", "x": 100, "y": 100, "w": 640, "h": 360}), rest)
}

fn group(id: &str, children: Value, rest: Value) -> Value {
    with(json!({"id": id, "kind": "group", "children": children}), rest)
}

fn moved(tracks: Value) -> Value {
    json!({"motion": [{"id": "m1", "tracks": tracks}]})
}

fn clip(id: &str, rest: Value) -> Value {
    with(json!({"id": id, "slot": "screen", "src": "screen.mp4"}), rest)
}

fn under(compiled: &Compiled) -> &[Node] {
    &compiled.film.scenes[0].under
}

fn inside(node: &Node) -> &[Node] {
    match &node.shape {
        Shape::Group { children } => children,
        _ => panic!("not a group"),
    }
}

/// Left edges of the shapes that are no group, which tell the elements of a test apart.
fn lefts(nodes: &[Node]) -> Vec<f32> {
    let left = |node: &Node| match &node.shape {
        Shape::Group { children } => lefts(children),
        _ => vec![node.x],
    };
    nodes.iter().flat_map(left).collect()
}

#[track_caller]
fn near(got: f64, want: f64) {
    assert!((got - want).abs() < 1e-3, "{got}, wanted {want}");
}

fn spans(tweens: &[Tween]) -> Vec<(f32, f32, f64, f64)> {
    let round = |n: f64| (n * 1e6).round() / 1e6;
    tweens.iter().map(|t| (t.from, t.to, round(t.at), round(t.dur))).collect()
}

/// Two seconds of sound with the words "Add a filter. Save it." from 0.2 to 1.8 s.
fn voice(dir: &TempDir, name: &str, seconds: f64) -> Value {
    let (wav, words) = (format!("{name}.wav"), format!("{name}.words.json"));
    ffmpeg(&["-f", "lavfi", "-i", &format!("sine=d={seconds}:r=48000"), dir.join(&wav).to_str().unwrap()]);
    let timings = json!([[0.2, 0.4, "Add"], [0.4, 0.5, "a"], [0.5, 1.0, "filter."], [1.2, 1.5, "Save"], [1.5, 1.8, "it."]]);
    std::fs::write(dir.join(&words), timings.to_string()).unwrap();
    json!({"src": wav, "timings": words})
}

/// Puts the film into a folder that voices can be made in.
fn at(dir: &TempDir, mut project: Project) -> Project {
    std::fs::copy(fonts().join("Jost-VariableFont_wght.ttf"), dir.join("Jost-VariableFont_wght.ttf")).unwrap();
    project.dir = dir.path().into();
    project
}

#[test]
fn two_keyframes() {
    let c = compiled(json!([rect("box", moved(json!({"opacity": [[0.5, 0.2], [1.5, 0.8, "power2Out"]]})))]), json!({}));
    let node = &under(&c)[0];
    assert_eq!(node.base.opacity, 0.2);
    assert_eq!(spans(&node.tweens), [(0.2, 0.8, 0.5, 1.0)]);
    assert_eq!((node.tweens[0].prop, String::from(node.tweens[0].ease)), (Prop::Opacity, "power2Out".to_string()));
    assert_eq!((node.at(0.0).opacity, node.at(3.0).opacity), (0.2, 0.8));

    let c = compiled(json!([rect("box", moved(json!({"x": [[0, 0], [1, 10]], "blur": [[2, 6]]})))]), json!({}));
    let node = &under(&c)[0];
    assert_eq!(String::from(node.tweens[0].ease), "power1Out");
    assert_eq!((node.tweens.len(), node.base.blur), (1, 6.0), "one keyframe is a value for the whole scene");
}

#[test]
fn jump() {
    let c = compiled(json!([rect("box", moved(json!({"x": [[0, 0], [1, 10, "none"], [1, 0], [2, 5, "none"]]})))]), json!({}));
    let x = |t: f64| f64::from(under(&c)[0].at(t).x);
    near(x(0.99), 9.9);
    assert!(x(1.0).abs() < 1e-6, "{}", x(1.0));
    near(x(1.5), 2.5);

    // A jump at the end of the track stays.
    let c = compiled(json!([rect("box", moved(json!({"x": [[0, 0], [1, 10, "none"], [1, 3]]})))]), json!({}));
    assert_eq!((under(&c)[0].at(1.0).x, under(&c)[0].at(2.0).x), (3.0, 3.0));
}

#[test]
fn hold_between() {
    // Written last to first, because the order in the file must not matter.
    let motion = json!({"motion": [
        {"id": "out", "at": 3, "tracks": {"opacity": [[0, 0.9], [0.5, 0]]}},
        {"id": "in", "tracks": {"opacity": [[0, 0], [1, 0.9]]}},
    ]});
    let c = compiled(json!([rect("box", motion)]), json!({}));
    let opacity = |t: f64| under(&c)[0].at(t).opacity;
    assert_eq!([0.0, 1.0, 2.0, 2.99, 3.0, 3.5, 4.0].map(opacity), [0.0, 0.9, 0.9, 0.9, 0.9, 0.0, 0.0]);
}

#[test]
fn same_property_twice() {
    let twice = |second: Value| {
        let motion = json!([{"id": "in", "tracks": {"opacity": [[0, 0], [1, 1]]}}, second]);
        found(json!([group("card", json!([rect("box", json!({ "motion": motion }))]), json!({}))]), json!({}))
    };
    let finding = only(twice(json!({"id": "out", "at": 0.6, "tracks": {"opacity": [[0, 1], [1, 0]]}})), "motion-overlap", Some("box"));
    says(&finding, &["in", "out", "opacity"]);
    assert_eq!(finding.time, Some(0.6));
    let at_once = only(twice(json!({"id": "out", "tracks": {"opacity": [[0, 1], [1, 0]]}})), "motion-overlap", Some("box"));
    assert_eq!(serde_json::to_string(&at_once.time).unwrap(), "0.0");
    // A value set in the middle of another motion is an overlap as well.
    only(twice(json!({"id": "out", "at": 0.6, "tracks": {"opacity": [[0, 1]]}})), "motion-overlap", Some("box"));

    assert_eq!(twice(json!({"id": "out", "at": 1, "tracks": {"opacity": [[0, 1], [1, 0]]}})), [], "ends that touch");
    assert_eq!(twice(json!({"id": "out", "at": 0.6, "tracks": {"y": [[0, 1], [1, 0]]}})), [], "another property");
}

#[test]
fn a_value_at_the_start_of_another_motion() {
    let motion = json!({"motion": [
        {"id": "move", "at": 1, "tracks": {"x": [[0, 0], [1, 10, "none"]]}},
        {"id": "set", "at": 1, "tracks": {"x": [[0, 5]]}},
    ]});
    let c = compiled(json!([rect("box", motion)]), json!({}));
    near(under(&c)[0].at(0.5).x.into(), 5.0);
    near(under(&c)[0].at(1.2).x.into(), 2.0);
    near(under(&c)[0].at(2.0).x.into(), 10.0);
}

#[test]
fn values_that_add_and_values_that_replace() {
    let own = json!({"rotation": -7, "scale": 2, "opacity": 0.5});
    let tracks = json!({"rotation": [[0, -9], [1, 0]], "x": [[0, 30], [1, 0]], "scale": [[0, 1.5], [1, 1]], "scaleX": [[0, 0], [1, 1]]});
    let c = compiled(json!([rect("box", with(own.clone(), moved(tracks))), rect("still", own)]), json!({}));
    let node = &under(&c)[0];
    let (start, end) = (node.at(0.0), node.at(1.0));
    assert_eq!((start.rotation, start.x, start.scale, start.scale_x, start.opacity), (-16.0, 30.0, 1.5, 0.0, 0.5));
    assert_eq!((end.rotation, end.x, end.scale, end.scale_x, end.opacity), (-7.0, 0.0, 1.0, 1.0, 0.5));
    assert_eq!(node.x, 100.0, "the box stays where the layout put it");
    let still = under(&c)[1].at(2.0);
    assert_eq!((still.rotation, still.scale, still.opacity), (-7.0, 2.0, 0.5));
}

#[test]
fn preset_parameters() {
    let motion = json!([{"id": "m1", "at": 1, "preset": "rise", "with": {"from": 64}}]);
    let c = compiled(json!([rect("box", json!({ "motion": motion }))]), json!({}));
    assert_eq!(spans(&under(&c)[0].tweens), [(64.0, 0.0, 1.0, 0.5)]);

    let faulty = |entry: Value| found(json!([rect("box", json!({"motion": [with(json!({"id": "m1"}), entry)]}))]), json!({}));
    let finding = only(faulty(json!({"preset": "rise", "with": {"frm": 64}})), "unknown-reference", Some("box"));
    says(&finding, &["frm", "did you mean from?"]);
    says(&only(faulty(json!({"preset": "rose"})), "unknown-reference", Some("box")), &["rose", "did you mean rise?"]);
    says(&only(faulty(json!({"tracks": {"x": [[0, "$far"], [1, 0]]}})), "unknown-reference", Some("box")), &["$far"]);

    let mut project = film(json!([rect("box", json!({"motion": [{"id": "m1", "preset": "none"}]}))]), json!([scene(json!({}))]));
    project.template["presets"]["none"] = json!({"tracks": {}});
    says(&only(output(&project, "en-wide").1, "invalid-value", Some("box")), &["none", "tracks"]);
}

#[test]
fn keyframes_that_run_backwards() {
    let elements = |tracks: Value| json!([rect("box", moved(tracks))]);
    says(&only(found(elements(json!({"x": [[0, 0], [1, 5], [0.5, 0]]})), json!({})), "invalid-value", Some("box")), &["backwards", "0.5"]);
    only(found(elements(json!({"x": []})), json!({})), "invalid-value", Some("box"));
    only(found(elements(json!({"x": [[0, 1e300]]})), json!({})), "invalid-value", Some("box"));
}

#[test]
fn a_fault_in_repeated_items_is_reported_once() {
    let rows = json!({"fields": {"rows": [{"name": "a"}, {"name": "b"}, {"name": "c"}]}});
    let item = rect("mark", json!({"motion": [{"id": "m1", "preset": "rose"}]}));
    let repeat = json!({"id": "list", "kind": "repeat", "items": {"field": "rows"}, "item": item});
    only(found(json!([repeat]), rows), "unknown-reference", Some("list/1/mark"));
}

#[test]
fn times_from_the_end() {
    let motion = |entry: Value| json!([rect("box", json!({"motion": [with(json!({"id": "m1"}), entry)]}))]);
    // The scene lasts 31 frames, so its end is at 31/30 s.
    let c = compiled(motion(json!({"at": {"end": -0.5}, "tracks": {"opacity": [[0, 1], [0.5, 0]]}})), json!({"length": 1.01}));
    near(under(&c)[0].tweens[0].at, 31.0 / 30.0 - 0.5);
    let fitted = json!({"at": 0.2, "fit": "end", "tracks": {"scaleX": [[0, 0], [0.5, 0.4], [1, 1, "none"]]}});
    let c = compiled(motion(fitted), json!({"length": 1.01}));
    let end = 31.0 / 30.0 - 0.2;
    let tweens = &under(&c)[0].tweens;
    near(tweens[0].at, 0.2);
    near(tweens[1].at, 0.2 + end / 2.0);
    near(tweens[1].at + tweens[1].dur, 31.0 / 30.0);

    let around = json!({"at": -0.5, "tracks": {"x": [[0, 10], [9, 0, "none"]]}});
    let c = compiled(motion(around), json!({}));
    near(under(&c)[0].at(4.0).x.into(), 5.0);
}

#[test]
fn cue_anchor() {
    let dir = TempDir::new();
    let motion = json!({"motion": [{"id": "m1", "at": {"cue": "open", "offset": -0.2}, "tracks": {"opacity": [[0, 0], [0.3, 1]]}}]});
    let start = |cue: Value, rest: Value| {
        let voiced = with(voice(&dir, "vo", 2.0), rest);
        let project = film(json!([rect("box", motion.clone())]), json!([scene(json!({"voice": voiced, "cues": {"open": cue}}))]));
        under(&clean(&at(&dir, project), "en-wide"))[0].tweens[0].at
    };
    near(start(json!("a filter"), json!({})), 0.5 + 0.4 - 0.2);
    near(start(json!("Save it"), json!({"lead": 1})), 1.0 + 1.2 - 0.2);
    near(start(json!(2.5), json!({})), 2.5 - 0.2);
}

#[test]
fn missing_cue() {
    let dir = TempDir::new();
    let elements = json!([rect("box", json!({"motion": [{"id": "m1", "at": {"cue": "open"}, "tracks": {"x": [[0, 1]]}}]}))]);
    let found = |rest: Value| output(&at(&dir, film(elements.clone(), json!([scene(rest)]))), "en-wide").1;
    says(&only(found(json!({})), "cue-undefined", Some("box")), &["\"open\"", "\"en\"", "\"a\""]);
    let voiced = json!({"voice": voice(&dir, "vo", 2.0), "cues": {"open": "delete it"}});
    says(&only(found(voiced), "cue-not-spoken", Some("box")), &["delete it", "\"en\"", "\"a\""]);
    says(&only(found(json!({"cues": {"open": "delete it"}})), "cue-not-spoken", Some("box")), &["no voice", "\"en\"", "\"a\""]);
}

#[test]
fn origin_center() {
    let elements = json!([
        rect("middle", json!({"rotation": 10})),
        rect("corner", json!({"rotation": 10, "origin": [0, 3]})),
        group("card", json!([rect("inner", json!({"scale": 2}))]), json!({"x": 200, "y": 300, "w": 500, "h": 100, "scale": 0.5})),
    ]);
    let c = compiled(elements, json!({}));
    let nodes = under(&c);
    assert_eq!((nodes[0].origin, nodes[1].origin), ((120.0, 60.0), (100.0, 53.0)));
    assert_eq!((nodes[2].origin, inside(&nodes[2])[0].origin), ((450.0, 350.0), (320.0, 360.0)));
}

#[test]
fn shadow_on_text() {
    let shadow = json!({"shadow": {"dy": 4, "blur": 10, "color": "ink"}});
    let faded = with(shadow.clone(), json!({"opacity": 0.5}));
    let c = compiled(json!([text("t", "Hello", faded.clone()), rect("box", faded), text("two", "a\nb", shadow)]), json!({}));
    let nodes = under(&c);
    let drop = nodes[0].drop.as_ref().unwrap();
    assert_eq!((drop.dy, drop.blur, drop.color.as_str(), nodes[0].base.opacity), (4.0, 10.0, "#050a27", 0.5));
    let line = &inside(&nodes[0])[0];
    assert!(matches!(line.shape, Shape::Text { .. }) && line.base == State::default(), "only the group fades");
    assert!(nodes[1].drop.is_none() && matches!(&nodes[1].shape, Shape::Rect { shadow: Some(_), .. }), "the engine has its own for boxes");
    assert!(nodes[2].drop.is_some() && inside(&nodes[2]).len() == 2);
}

#[test]
fn a_cut_shadow_follows_the_cut() {
    let cut = json!({"shadow": {"dy": 4, "blur": 10, "color": "ink"}, "motion": [{"id": "m1", "tracks": {
        "clipRight": [[0, 40], [1, 0]], "opacity": [[0, 0], [1, 1]]}}]});
    let c = compiled(json!([rect("box", cut)]), json!({}));
    let node = &under(&c)[0];
    let inner = &inside(node)[0];
    assert!(node.drop.is_some() && matches!(&inner.shape, Shape::Rect { shadow: None, .. }));
    assert_eq!((node.at(0.0).clip_right, node.at(0.0).opacity), (0.0, 0.0));
    assert_eq!((inner.at(0.0).clip_right, inner.at(0.0).opacity), (40.0, 1.0));
}

#[test]
fn text_is_cut_at_its_box() {
    let c = compiled(
        json!([text("t", "Hello", with(json!({"x": 10, "y": 20, "w": 600}), moved(json!({"clipRight": [[0, 600], [1, 0]]}))))]),
        json!({}),
    );
    let node = &under(&c)[0];
    assert_eq!((node.x, node.y, node.w, node.h), (10.0, 20.0, 600.0, 50.0));
}

#[test]
fn boxes_with_children() {
    let children = json!([rect("inner", json!({"x": 5, "y": 5}))]);
    let c = compiled(json!([rect("card", json!({"clip": 12, "radius": 12, "opacity": 0.5, "children": children}))]), json!({}));
    let card = &under(&c)[0];
    assert_eq!((card.clip, card.base.opacity), (None, 0.5), "the box itself is not cut");
    let [body, content] = inside(card) else { panic!("a body and its content") };
    assert!(matches!(&body.shape, Shape::Rect { radius, .. } if *radius == 12.0));
    assert_eq!((content.clip, content.x, content.y, content.w, content.h), (Some(12.0), 100.0, 50.0, 40.0, 20.0));
    assert_eq!(lefts(inside(content)), [105.0]);

    let c = compiled(json!([rect("bare", json!({"fill": null, "children": children}))]), json!({"overrides": {"bare": {"fill": null}}}));
    assert_eq!(lefts(under(&c)), [105.0], "a box without a look draws nothing");
}

#[test]
fn paths_and_radials_keep_their_place() {
    let layers = json!([{"cx": 10, "cy": 20, "rx": 5, "ry": 6, "stops": [[0, "ink"], [1, "#fff0"]]}]);
    let c = compiled(
        json!([
            {"id": "glow", "kind": "radials", "x": 100, "y": 50, "w": 300, "h": 300, "fill": "ink", "layers": layers},
            {"id": "line", "kind": "path", "x": 100, "y": 50, "w": 10, "h": 10, "d": "M0 0L10 10", "fill": "ink"},
        ]),
        json!({}),
    );
    let Shape::Radials { layers, .. } = &under(&c)[0].shape else { panic!("no radials") };
    assert_eq!((layers[0].cx, layers[0].cy), (110.0, 70.0));
    assert_eq!((under(&c)[1].x, under(&c)[1].y), (100.0, 50.0));
}

#[test]
fn frames_round_up() {
    let scenes = json!([scene(json!({"length": 1.01})), scene(json!({"id": "b", "length": 1}))]);
    let c = clean(&film(json!([]), scenes), "en-wide");
    let engine: Vec<_> = c.film.scenes.iter().map(|s| (s.id.as_str(), s.first, s.frames, s.phase)).collect();
    assert_eq!(engine, [("a", 0, 31, 0.0), ("b", 31, 30, 0.0)]);
    let time = |id: &str, first, frames| SceneTime { id: id.into(), first, frames };
    assert_eq!(c.scenes, [time("a", 0, 31), time("b", 31, 30)]);
    assert_eq!((c.film.width, c.film.height, c.film.fps, c.film.audio.len()), (1920, 1080, 30.0, 0));
}

#[test]
fn voice_length() {
    let dir = TempDir::new();
    let voices = json!({"en": voice(&dir, "en", 2.0), "pl": with(voice(&dir, "pl", 3.0), json!({"tail": 1.5}))});
    let project = at(&dir, film(json!([]), json!([scene(json!({"length": "voice", "voice": voices})), scene(json!({"id": "b"}))])));
    let (en, pl) = (clean(&project, "en-wide"), clean(&project, "pl-wide"));
    assert_eq!((en.scenes[0].frames, pl.scenes[0].frames), (96, 150));
    assert_eq!((en.scenes[1].first, pl.scenes[1].first), (96, 150));

    let mut project = project;
    project.script["voice"] = json!({"lead": 1, "tail": 1});
    assert_eq!((clean(&project, "en-wide").scenes[0].frames, clean(&project, "pl-wide").scenes[0].frames), (120, 165));
}

#[test]
fn talk_is_in_film_time() {
    let dir = TempDir::new();
    let voiced = |id: &str| scene(json!({"id": id, "length": "voice", "voice": voice(&dir, "vo", 2.0)}));
    let untimed = scene(json!({"id": "c", "voice": {"src": "vo.wav"}}));
    let c = clean(&at(&dir, film(json!([]), json!([voiced("a"), voiced("b"), untimed, scene(json!({"id": "d"}))]))), "en-wide");
    assert_eq!(c.talk.iter().map(|(.., scene)| scene.as_str()).collect::<Vec<_>>(), ["a", "b", "c"]);
    for ((from, to, _), want) in c.talk.iter().zip([(0.7, 2.3), (3.2 + 0.7, 3.2 + 2.3), (6.4 + 0.5, 6.4 + 2.5)]) {
        near(*from, want.0);
        near(*to, want.1);
    }
}

#[test]
fn a_voice_that_cannot_be_read() {
    let dir = TempDir::new();
    let elements = json!([rect(
        "box",
        json!({"motion": [
            {"id": "m1", "at": {"cue": "open"}, "tracks": {"x": [[0, 1]]}},
            {"id": "m2", "preset": "rose"},
        ]})
    )]);
    let found = |voice: Value| {
        let scenes = json!([scene(json!({"length": "voice", "cues": {"open": "Save"}, "voice": voice}))]);
        let (compiled, found) = output(&at(&dir, film(elements.clone(), scenes)), "en-wide");
        assert!(compiled.unwrap().scenes[0].frames > 30, "a guess stands in");
        assert_eq!(codes(&found)[1..], [("unknown-reference", Some("box"))], "{found:#?}");
        only(found.into_iter().take(1).collect(), "invalid-value", None);
    };
    std::fs::write(dir.join("text.mp3"), "not sound").unwrap();
    found(json!({"src": "text.mp3"}));

    let scenes = json!([scene(json!({"length": "voice", "voice": {"src": "gone.mp3"}}))]);
    let missing = output(&at(&dir, film(json!([]), scenes)), "en-wide").1;
    says(&only(missing, "missing-file", None), &["gone.mp3"]);
    let made = voice(&dir, "vo", 1.0);
    let scenes = json!([scene(json!({"voice": with(made, json!({"timings": "gone.json"}))}))]);
    says(&only(output(&at(&dir, film(json!([]), scenes)), "en-wide").1, "missing-file", None), &["gone.json"]);
}

#[test]
fn length_of_a_voice_that_is_not_there() {
    says(&only(found(json!([]), json!({"length": "voice"})), "invalid-value", None), &["voice"]);
}

#[test]
fn captions_show_one_at_a_time() {
    let dir = TempDir::new();
    let fade = json!([
        {"id": "in", "at": {"item": "start"}, "tracks": {"opacity": [[0, 0], [0.1, 1]]}},
        {"id": "out", "at": {"item": "end", "offset": -0.1}, "tracks": {"opacity": [[0, 1], [0.1, 0]]}},
    ]);
    let pill = rect("pill", json!({"w": "hug", "h": "hug", "row": {}, "children": [text("words", "x", json!({"motion": fade}))]}));
    let elements = json!([
        {"id": "plain", "kind": "captions", "style": "plain"},
        {"id": "pills", "kind": "captions", "y": 500, "item": pill},
    ]);
    let c = clean(&at(&dir, film(elements, json!([scene(json!({"voice": voice(&dir, "vo", 2.0)}))]))), "en-wide");
    // "Add a filter." from 0.7 to 1.5 s, "Save it." from 1.7 to 2.3 s.
    let shown = |captions: &Node, t: f64| inside(captions).iter().map(|c| c.at(t).opacity).collect::<Vec<_>>();
    for captions in under(&c) {
        assert_eq!(shown(captions, 0.5), [0.0, 0.0]);
        assert_eq!(shown(captions, 1.0), [1.0, 0.0]);
        assert_eq!(shown(captions, 1.6), [0.0, 0.0]);
        assert_eq!(shown(captions, 2.0), [0.0, 1.0]);
        assert_eq!(shown(captions, 2.31), [0.0, 0.0]);
    }
    let gate = &inside(&under(&c)[1])[1];
    let words = &inside(&inside(gate)[0])[1];
    assert_eq!([1.7, 1.8, 2.2].map(|t| (words.at(t + 1e-9).opacity * 100.0).round()), [0.0, 100.0, 100.0]);
}

#[test]
fn item_anchor_outside_captions() {
    let motion = json!({"motion": [{"id": "m1", "at": {"item": "start"}, "tracks": {"x": [[0, 1]]}}]});
    says(&only(found(json!([rect("box", motion)]), json!({})), "invalid-value", Some("box")), &["captions"]);
}

#[test]
fn clips_in_a_row() {
    let clips = json!([
        clip("one", json!({"in": 10, "out": 11.5})),
        clip("two", json!({"src": "b.mp4", "in": 2, "out": 3.5, "focus": [0.2, 0.7]})),
        clip("three", json!({"in": 4})),
    ]);
    let bar = rect("bar", moved(json!({"scaleX": [[0, 0], [4.5, 1, "none"]]})));
    let c = compiled(json!([slot(json!({})), bar]), json!({"length": 4.5, "clips": clips}));
    let engine: Vec<_> = c.film.scenes.iter().map(|s| (s.id.as_str(), s.first, s.frames, s.phase)).collect();
    assert_eq!(engine, [("a", 0, 45, 0.0), ("a-2", 45, 45, 1.5), ("a-3", 90, 45, 3.0)]);
    assert_eq!(c.scenes, [SceneTime { id: "a".into(), first: 0, frames: 135 }]);
    for (part, want) in c.film.scenes.iter().zip([0.2, 1.7 / 4.5, 3.2 / 4.5]) {
        assert!(part.video.is_none() && part.under.is_empty());
        assert_eq!(spans(&part.over[0].tweens), [(0.0, 1.0, 0.0, 4.5)]);
        near(part.over[0].at(part.phase + 0.2).scale_x.into(), if part.phase == 0.0 { 0.2 / 4.5 } else { want });
    }
    let job = |j: &ClipJob| (j.index, j.clip.clone(), j.src.clone(), (j.from * 1e6).round() / 1e6, j.frames);
    let want = [("one", "screen.mp4", 10.0), ("two", "b.mp4", 2.0), ("three", "screen.mp4", 4.0)];
    let want: Vec<_> = want.iter().enumerate().map(|(i, (id, src, from))| (i, id.to_string(), src.to_string(), *from, 45)).collect();
    assert_eq!(c.clips.iter().map(job).collect::<Vec<_>>(), want);
    let two = &c.clips[1];
    assert_eq!((two.x, two.y, two.w, two.h, two.focus), (100, 100, 640, 360, (0.2, 0.7)));
    assert_eq!((two.scene.as_str(), two.element.as_str(), two.scale.len()), ("a", "screen", 0));
}

#[test]
fn clip_boundaries_between_frames() {
    let clips = json!([clip("one", json!({"in": 1, "out": 1.51})), clip("two", json!({"out": 0.51})), clip("three", json!({}))]);
    let c = compiled(json!([slot(json!({}))]), json!({"length": 2.01, "clips": clips}));
    assert_eq!(c.clips.iter().map(|j| j.frames).collect::<Vec<_>>(), [16, 15, 30]);
    assert_eq!(c.scenes[0].frames, 61);
    // Frame 16 is at 0.5333 s, and the second clip starts at 0.51 s.
    near(c.clips[1].from, 16.0 / 30.0 - 0.51);
    near(c.clips[2].from, 31.0 / 30.0 - 1.02);

    // A clip as long as its scene is long enough, although the scene is rounded up.
    let c = compiled(json!([slot(json!({}))]), json!({"length": 1.01, "clips": [clip("one", json!({"out": 1.01}))]}));
    assert_eq!(c.clips[0].frames, 31);
}

#[test]
fn ids_of_split_scenes_stay_unique() {
    let split = json!({"clips": [clip("one", json!({"out": 1})), clip("two", json!({}))]});
    let scenes = json!([scene(split.clone()), scene(json!({"id": "a-2"})), scene(with(split, json!({"id": "b"})))]);
    let c = clean(&film(json!([slot(json!({}))]), scenes), "en-wide");
    assert_eq!(c.film.scenes.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["a", "a-3", "a-2", "b", "b-2"]);
    assert_eq!(c.clips.iter().map(|j| j.index).collect::<Vec<_>>(), [0, 1, 3, 4]);
}

#[test]
fn clips_that_do_not_fill_the_scene() {
    let slots = json!([slot(json!({}))]);
    let clips = json!([clip("one", json!({"out": 1.5})), clip("two", json!({"out": 1}))]);
    let finding = only(found(slots.clone(), json!({ "clips": clips })), "clip-too-short", Some("screen"));
    says(&finding, &["two", "1.5"]);
    assert_eq!(finding.time, Some(2.5));

    let clips = json!([clip("one", json!({})), clip("two", json!({"out": 1}))]);
    says(&only(found(slots, json!({ "clips": clips })), "invalid-value", Some("screen")), &["one", "out"]);
}

#[test]
fn a_slot_without_a_clip_is_not_drawn() {
    let c = compiled(json!([rect("below", json!({"x": 1})), slot(json!({"radius": 9})), rect("above", json!({"x": 2}))]), json!({}));
    assert_eq!((lefts(under(&c)), c.film.scenes[0].over.len(), c.clips.len()), (vec![1.0, 2.0], 0, 0));

    let lost = json!({"clips": [clip("one", json!({"slot": "scren"}))]});
    says(&only(found(json!([slot(json!({}))]), lost), "unknown-reference", None), &["scren", "did you mean screen?"]);
    let hidden = json!({"clips": [clip("one", json!({}))]});
    assert_eq!(found(json!([slot(json!({"hidden": true}))]), hidden), []);
}

#[test]
fn clip_in_group() {
    let shadow = json!({"shadow": {"dy": 4, "blur": 10, "color": "ink"}, "clip": 0, "w": 1900, "h": 1000});
    let inner = group("inner", json!([rect("two", json!({"x": 2})), slot(json!({})), rect("three", json!({"x": 3}))]), json!({}));
    let window = group("window", json!([rect("one", json!({"x": 1})), inner, rect("four", json!({"x": 4}))]), shadow);
    let alone = group("alone", json!([rect("six", json!({"x": 6}))]), json!({"shadow": {"dy": 1, "blur": 2, "color": "ink"}}));
    let elements = json!([rect("zero", json!({"x": 0})), window, rect("five", json!({"x": 5})), alone]);
    let c = compiled(elements, json!({"clips": [clip("one", json!({}))]}));
    let scene = &c.film.scenes[0];
    assert_eq!((lefts(&scene.under), lefts(&scene.over)), (vec![0.0, 1.0, 2.0], vec![3.0, 4.0, 5.0, 6.0]));
    assert!(scene.under[1].drop.is_some() && scene.over[0].drop.is_none(), "the shadow stays below the clip");
    assert!(scene.over[2].drop.is_some(), "a group wholly above the clip keeps its shadow");
    let cut = |node: &Node| node.clip == Some(0.0) || inside(node)[0].clip == Some(0.0);
    assert!(cut(&scene.under[1]) && cut(&scene.over[0]), "both sides are cut to the box");
}

/// The moving pictures among the layers, which are drawn and not copied.
fn reels(c: &Compiled) -> Vec<Reel> {
    let mut found = Vec::new();
    let scene = &c.film.scenes[0];
    scene.under.iter().chain(&scene.over).for_each(|node| node.reels(&mut |reel| found.push(reel.clone())));
    found
}

#[test]
fn a_shadow_with_only_the_clip_to_cast_it() {
    let copied = |children: Value| {
        let window = group("window", children, json!({"shadow": {"dy": 4, "blur": 10, "color": "ink"}}));
        let c = compiled(json!([window]), json!({"clips": [clip("one", json!({}))]}));
        assert_eq!(reels(&c).is_empty(), c.clips[0].node.is_none());
        reels(&c).is_empty()
    };
    assert!(!copied(json!([slot(json!({}))])));
    assert!(!copied(json!([slot(json!({})), rect("label", json!({}))])));
    assert!(!copied(json!([group("inner", json!([slot(json!({}))]), json!({}))])));
    assert!(copied(json!([rect("back", json!({})), slot(json!({}))])));
}

#[test]
fn clip_in_a_box() {
    let card = rect(
        "card",
        json!({"x": 90, "y": 90, "w": 700, "h": 400, "radius": 18, "children": [slot(json!({"x": 10, "y": 10})), rect("dot", json!({"x": 1}))]}),
    );
    let c = compiled(json!([card]), json!({"clips": [clip("one", json!({}))]}));
    assert_eq!((lefts(under(&c)), lefts(&c.film.scenes[0].over)), (vec![90.0], vec![91.0]));
}

#[test]
fn clip_parent_moves() {
    let drawn = |parent: Value| {
        let parent = with(json!({"x": 90, "y": 90, "w": 700, "h": 400}), parent);
        let elements = json!([group("window", json!([slot(json!({"x": 10, "y": 10}))]), parent)]);
        reels(&compiled(elements, json!({"clips": [clip("one", json!({}))]}))).len()
    };
    let parents = [
        moved(json!({"y": [[0, 10], [1, 0]]})),
        moved(json!({"blur": [[0, 8], [1, 0]]})),
        json!({"opacity": 0.5}),
        json!({"rotation": 3}),
        json!({"scale": 1.1}),
        json!({"clip": 12}),
        json!({"clip": 0, "w": 300}),
    ];
    for parent in parents {
        assert_eq!(drawn(parent.clone()), 1, "{parent}");
    }
    assert_eq!(drawn(json!({"clip": 0})), 0);
}

#[test]
fn a_clip_inside_captions() {
    let dir = TempDir::new();
    let lines = |item: Value| json!([{"id": "lines", "kind": "captions", "w": 900, "h": 500, "item": item}]);
    let rest = json!({"voice": voice(&dir, "vo", 2.0), "clips": [clip("one", json!({}))]});
    for item in [slot(json!({})), group("window", json!([slot(json!({}))]), json!({}))] {
        let c = clean(&at(&dir, film(lines(item), json!([scene(rest.clone())]))), "en-wide");
        assert!(!reels(&c).is_empty());
    }
}

#[test]
fn a_clip_can_look_and_move_like_anything_else() {
    let clips = json!({"clips": [clip("one", json!({"out": 1})), clip("two", json!({"in": 3, "focus": [0.2, 0.5], "sound": -3}))]});
    let looks = [
        json!({"radius": 12}),
        json!({"shadow": {"dy": 1, "blur": 1, "color": "ink"}}),
        json!({"opacity": 0.5}),
        json!({"rotation": 2}),
        moved(json!({"opacity": [[0, 0], [1, 1]]})),
        moved(json!({"x": [[0, 0], [1, 1]]})),
        moved(json!({"scale": [[0, 0.5], [1, 1]]})),
        json!({"origin": [0, 0], "scale": 1.2}),
        json!({"x": 1500}),
        json!({"from": 0, "to": 4}),
    ];
    for look in looks {
        let c = compiled(json!([slot(look.clone())]), clips.clone());
        let times: Vec<_> = reels(&c).iter().map(|reel| (reel.at, reel.seconds)).collect();
        assert_eq!(times, [(0.0, 1.0), (1.0, 3.0)], "{look}");
        assert_eq!((c.film.scenes.len(), c.clips.len()), (1, 2), "the scene is not cut into pieces");
        assert_eq!((c.clips[1].from, c.clips[1].frames, c.clips[1].focus), (3.0, 90, (0.2, 0.5)));
        assert_eq!((c.sounds.len(), c.sounds[0].at, c.sounds[0].from), (1, 1.0, 3.0));
    }
    let plain = compiled(json!([slot(json!({"radius": 0, "opacity": 1, "rotation": 0, "motion": []}))]), clips);
    assert_eq!(reels(&plain), [], "a plain one is copied, which is faster");

    // Two at once: the lower one is copied, the upper one drawn.
    let both = json!({"clips": [clip("one", json!({})), clip("two", json!({"slot": "face"}))]});
    let c = compiled(json!([slot(json!({})), slot(json!({"id": "face", "w": 200, "h": 200}))]), both);
    assert_eq!((c.clips.len(), reels(&c).len(), c.film.scenes[0].over.len()), (2, 1, 1));
    let one = json!({"clips": [clip("one", json!({}))]});
    only(found(json!([slot(json!({"w": 0}))]), one), "invalid-value", Some("screen"));
}

fn video(id: &str, rest: Value) -> Value {
    with(json!({"id": id, "kind": "video", "src": "face.webm", "x": 10, "y": 10, "w": 301, "h": 200}), rest)
}

#[test]
fn a_video_is_an_element_with_a_time() {
    let entry = json!([{"id": "in", "at": 0.5, "tracks": {"opacity": [[0, 0], [0.5, 1]]}}, {"id": "out", "at": {"end": -1}, "tracks": {"opacity": [[0, 1], [1, 0]]}}]);
    let c = compiled(json!([video("face", json!({"from": 1, "to": 3, "in": 5, "sound": 0, "motion": entry}))]), json!({}));
    let job = &c.clips[0];
    assert_eq!((job.from, job.frames, job.w, job.h, job.is_loose), (5.0, 60, 302, 200, false));
    assert_eq!((reels(&c)[0].at, c.sounds[0].at, c.sounds[0].seconds), (1.0, 1.0, 2.0));
    // Motion counts from the element's own start and end.
    let node = &inside(&under(&c)[0])[0];
    assert_eq!(node.tweens.iter().map(|t| (t.at * 100.0).round() / 100.0).collect::<Vec<_>>(), [1.5, 2.0]);

    // Without an end it shows to the end of the scene, or of the file.
    let c = compiled(json!([video("face", json!({"from": 1}))]), json!({}));
    assert_eq!((c.clips[0].frames, c.clips[0].is_loose), (90, true));
    // In a group with a time of its own the inner time counts from there.
    let c = compiled(json!([group("g", json!([video("face", json!({"from": 0.5}))]), json!({"from": 1, "to": 2}))]), json!({}));
    assert_eq!((reels(&c)[0].at, c.clips[0].frames), (1.5, 15));
    only(found(json!([video("face", json!({"from": 2, "to": 1}))]), json!({})), "out-of-range", Some("face"));
    // What lies outside the scene is no fault: the scene may have become shorter.
    assert_eq!(compiled(json!([video("face", json!({"from": 5, "to": 6}))]), json!({})).clips.len(), 0);
}

#[test]
fn elements_of_the_film_lie_over_its_scenes() {
    let mut project =
        film(json!([rect("card", json!({"x": 1}))]), json!([scene(json!({})), scene(json!({"id": "b"})), scene(json!({"id": "c"}))]));
    let logo = rect("logo", with(json!({"x": 7, "from": 3, "to": 5}), moved(json!({"opacity": [[0, 0], [1, 1]]}))));
    project.script["elements"] = json!([logo, video("face", json!({"from": 3.5, "to": 9, "sound": 0}))]);
    let c = clean(&project, "en-wide");
    let shown: Vec<Vec<f32>> = c.film.scenes.iter().map(|scene| lefts(&scene.under)).collect();
    assert_eq!(shown, [vec![1.0, 7.0, 10.0], vec![1.0, 7.0, 10.0], vec![1.0, 10.0]]);
    // The second scene starts at 4 s of the film, a second after the logo.
    let start = |i: usize| inside(&c.film.scenes[i].under[1])[0].tweens[0].at.round();
    assert_eq!((start(0), start(1)), (3.0, -1.0));
    let faces: Vec<_> = c.clips.iter().map(|job| (job.from, job.frames, job.path.as_str())).collect();
    assert_eq!(faces, [(0.0, 15, "script/elements/face"), (0.5, 120, "script/elements/face"), (4.5, 30, "script/elements/face")]);
    let sounds: Vec<_> = c.sounds.iter().map(|sound| (sound.at, sound.starts, sound.ends)).collect();
    assert_eq!(sounds, [(3.5, true, false), (4.0, false, false), (8.0, false, true)]);

    // Times that a mouse makes: whatever the sums round to, a video starts at its first frame and never before it.
    for tenth in 1..110 {
        let from = f64::from(tenth) / 10.0;
        project.script["elements"] = json!([video("face", json!({"from": from, "to": from + 1.0}))]);
        let c = clean(&project, "en-wide");
        assert_eq!(c.clips[0].from, 0.0, "from {from}");
    }

    project.script["elements"] = json!([rect("logo", json!({"fill": "nocolour"}))]);
    let (_, found) = output(&project, "en-wide");
    assert!(found.iter().all(|f| f.scene.is_none() && f.message.starts_with("script/elements/logo: ")), "{found:#?}");
    project.script["elements"] = json!([rect("logo", json!({})), rect("logo", json!({}))]);
    assert_eq!(output(&project, "en-wide").1[0].code, "duplicate-id");
}

#[test]
fn scale_of_a_clip() {
    let zoom = moved(json!({"scale": [[0, 1.03], [0.6, 1, "power2Out"]]}));
    let job = |look: Value, clips: Value| compiled(json!([slot(look)]), json!({ "clips": clips })).clips;
    let whole = job(zoom.clone(), json!([clip("one", json!({}))]));
    assert_eq!(spans(&whole[0].scale), [(1.03, 1.0, 0.0, 0.6)]);

    // Times count from the first frame of each part, and a part after the motion has none.
    let parts = job(zoom, json!([clip("one", json!({"out": 0.4})), clip("two", json!({"out": 1})), clip("three", json!({}))]));
    assert_eq!(
        parts.iter().map(|j| spans(&j.scale)).collect::<Vec<_>>(),
        [vec![(1.03, 1.0, 0.0, 0.6)], vec![(1.03, 1.0, -0.4, 0.6)], vec![]]
    );

    // A value that holds is there from the first frame.
    assert_eq!(spans(&job(json!({"scale": 1.2}), json!([clip("one", json!({}))]))[0].scale), [(1.2, 1.2, 0.0, 0.0)]);
    let late = moved(json!({"scale": [[1, 1.5], [2, 1.2]]}));
    let parts = job(late, json!([clip("one", json!({"out": 2.5})), clip("two", json!({}))]));
    assert_eq!(spans(&parts[0].scale), [(1.5, 1.5, 0.0, 0.0), (1.5, 1.2, 1.0, 1.0)]);
    assert_eq!(spans(&parts[1].scale), [(1.2, 1.2, 0.0, 0.0)]);
}

/// The state of a node of `over` in every frame of the film, at the times the engine asks for.
fn frames_of(c: &Compiled, node: impl Fn(&[Node]) -> &Node) -> Vec<State> {
    let times = |s: &agentframes::model::Scene| (0..s.frames).map(|i| s.phase + i as f64 / c.film.fps).collect::<Vec<_>>();
    c.film
        .scenes
        .iter()
        .flat_map(|s| times(s).into_iter().map(|t| node(if s.over.is_empty() { &s.under } else { &s.over }).at(t)))
        .collect()
}

/// Clips of 0.7 s, whose starts are no round numbers of frames or binary fractions.
fn many_clips() -> Value {
    let short = |i: usize| clip(&format!("c{i}"), if i < 11 { json!({"out": 0.7}) } else { json!({}) });
    (0..12).map(short).collect()
}

#[test]
fn times_on_a_frame_change_that_frame() {
    // Every hundredth of a second before the end and after the start of an 8 s scene.
    let jump =
        |id: String, at: Value| rect(&id, json!({"motion": [{"id": "m", "at": at, "tracks": {"opacity": [[-9, 0], [0, 0], [0, 1]]}}]}));
    let ends = (0..800).map(|k| jump(format!("e{k}"), json!({"end": -f64::from(k) / 100.0})));
    let starts = (0..800).map(|k| jump(format!("s{k}"), json!(f64::from(k) / 100.0)));
    let elements: Vec<Value> = std::iter::once(slot(json!({}))).chain(ends).chain(starts).collect();
    let mut wrong = Vec::new();
    for (fps, n, d) in [(json!(30), 30, 1), (json!(24), 24, 1), (json!("30000/1001"), 30000, 1001)] {
        for clips in [json!([]), many_clips()] {
            let split = clips != json!([]);
            let mut project = film(json!(elements), json!([scene(json!({"length": 8, "clips": clips}))]));
            project.script["fps"] = fps.clone();
            let c = clean(&project, "en-wide");
            assert_eq!(c.film.scenes.len(), if split { 12 } else { 1 });
            let total = c.scenes[0].frames;
            for k in 0..800usize {
                // The first frame at or after total * d / n - k / 100 and after k / 100, without rounding.
                let wanted = [total - k * n / (100 * d), (k * n).div_ceil(100 * d)];
                for (i, wanted) in wanted.into_iter().enumerate() {
                    let states = frames_of(&c, |nodes| &nodes[i * 800 + k]);
                    let got = states.iter().position(|state| state.opacity == 1.0).unwrap_or(total);
                    if got != wanted.min(total) {
                        wrong.push((fps.to_string(), split, i, k, got, wanted));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong, such as {:?}", wrong.len(), &wrong[..wrong.len().min(5)]);
}

#[test]
fn captions_come_and_go_on_their_frame() {
    let dir = TempDir::new();
    let mut voiced = voice(&dir, "vo", 8.0);
    // Forty words of 0.1 s with a pause of 0.1 s after each, every one a caption.
    let words: Vec<_> = (0..40).map(|i| json!([f64::from(i) / 5.0, f64::from(i) / 5.0 + 0.1, format!("w{i}.")])).collect();
    std::fs::write(dir.join("vo.words.json"), json!(words).to_string()).unwrap();
    voiced["lead"] = json!(0);
    let elements = json!([slot(json!({})), {"id": "lines", "kind": "captions", "style": "plain"}]);
    for clips in [json!([]), many_clips()] {
        let scenes = json!([scene(json!({"length": 8, "voice": voiced, "clips": clips}))]);
        let c = clean(&at(&dir, film(elements.clone(), scenes)), "en-wide");
        for i in 0..40 {
            let states = frames_of(&c, |nodes| &inside(&nodes[0])[i]);
            let shown: Vec<usize> = (0..240).filter(|frame| states[*frame].opacity == 1.0).collect();
            assert_eq!(shown, [6 * i, 6 * i + 1, 6 * i + 2], "caption {i}");
        }
    }
}

#[test]
fn the_scale_of_a_clip_changes_on_its_frame() {
    for tenth in 1..80usize {
        let at = json!({"end": -(tenth as f64) / 10.0});
        let zoom = json!({"motion": [{"id": "z", "at": at, "tracks": {"scale": [[-9, 1], [0, 1, "none"], [0, 1.5]]}}]});
        let c = compiled(json!([slot(zoom)]), json!({"length": 8, "clips": many_clips()}));
        let mut node = Node { base: State::default(), ..small_node() };
        let mut scales = Vec::new();
        for job in &c.clips {
            node.tweens = job.scale.clone();
            scales.extend((0..job.frames).map(|i| node.at(i as f64 / 30.0).scale));
        }
        assert_eq!(scales.iter().position(|scale| *scale == 1.5), Some(240 - 3 * tenth), "{tenth}");
    }
    // A change on the first frame of the next clip is nothing for this one.
    let zoom = json!({"motion": [{"id": "z", "at": {"clip": "c1"}, "tracks": {"scale": [[-9, 1], [0, 1, "none"], [0, 1.5]]}}]});
    let c = compiled(json!([slot(zoom)]), json!({"length": 8, "clips": many_clips()}));
    assert_eq!(spans(&c.clips[1].scale), [(1.5, 1.5, 0.0, 0.0)]);
    assert!(c.clips[0].scale.iter().all(|tween| tween.to == 1.0));
}

fn small_node() -> Node {
    serde_json::from_value(json!({"kind": "group", "children": []})).unwrap()
}

#[test]
fn clip_anchor() {
    let entry =
        |clip: &str| json!({"motion": [{"id": "m1", "at": {"clip": clip, "offset": 0.1}, "tracks": {"opacity": [[0, 0], [0.2, 1]]}}]});
    let clips = json!({"clips": [clip("one", json!({"out": 1.01})), clip("two", json!({}))]});
    let c = compiled(json!([slot(json!({})), rect("label", entry("two"))]), clips.clone());
    near(c.film.scenes[0].over[0].tweens[0].at, 31.0 / 30.0 + 0.1);
    says(&only(found(json!([slot(json!({})), rect("label", entry("too"))]), clips), "unknown-reference", Some("label")), &["too"]);
}

#[test]
fn a_transition_changes_no_times() {
    let film_with = |transition: Value| {
        let second = with(json!({"id": "b", "clips": [clip("one", json!({"sound": 0}))]}), transition);
        clean(&film(json!([slot(json!({}))]), json!([scene(json!({})), scene(second)])), "en-wide")
    };
    let (cut, faded) = (film_with(json!({})), film_with(json!({"transition": {"kind": "crossfade", "length": 1}})));
    assert_eq!(cut.scenes, faded.scenes);
    let spans = |c: &Compiled| c.film.scenes.iter().map(|s| (s.first, s.frames)).collect::<Vec<_>>();
    assert_eq!((spans(&cut), spans(&faded)), (vec![(0, 120), (120, 120)], vec![(0, 120), (120, 30), (150, 90)]));
    let sound = |c: &Compiled| (c.sounds.len(), c.sounds[0].at, c.sounds[0].from, c.sounds[0].seconds);
    assert_eq!((sound(&cut), sound(&faded)), ((1, 4.0, 0.0, 4.0), (1, 4.0, 0.0, 4.0)));
    // Drawn while it is mixed, and copied as fast as ever afterwards.
    let jobs: Vec<_> = faded.clips.iter().map(|job| (job.node.is_some(), job.from, job.frames)).collect();
    assert_eq!(jobs, [(true, 0.0, 30), (false, 1.0, 90)]);

    // The first scene has nothing to come from, and a transition is not longer than its scene.
    let first = json!({"transition": {"kind": "wipe"}});
    assert_eq!(compiled(json!([]), first).film.scenes.len(), 1);
    let long = json!({"id": "b", "transition": {"kind": "slide", "length": 5}});
    let found = output(&film(json!([]), json!([scene(json!({})), scene(long)])), "en-wide").1;
    assert_eq!(codes(&found), [("out-of-range", None)]);
}

#[test]
fn only_filters() {
    let mut project = small();
    let list =
        json!({"id": "bar", "kind": "repeat", "w": 900, "h": 10, "items": "scenes", "item": rect("mark", json!({"fill": "accent"}))});
    project.template["layouts"]["title"]["elements"].as_array_mut().unwrap().push(list);
    project.script["scenes"][1]["only"] = json!(["social"]);
    let shown = |name: &str| {
        let c = clean(&project, name);
        let marks = c.film.scenes[0].under.last().map(|bar| inside(bar).len()).unwrap();
        (c.scenes.into_iter().map(|s| s.id).collect::<Vec<_>>(), marks)
    };
    assert_eq!(shown("play-en-wide"), (vec!["intro".to_string()], 1));
    assert_eq!(shown("social-pl-wide"), (vec!["intro".to_string(), "outro".to_string()], 2));
}

#[test]
fn empty_output() {
    let project = film(json!([]), json!([scene(json!({"only": ["pl"]}))]));
    let (compiled, found) = output(&project, "en-wide");
    assert!(compiled.is_none());
    assert_eq!((codes(&found), found[0].outputs.join(",")), (vec![("film-empty", None)], "en-wide".to_string()));
    assert!(found[0].fix.is_some());

    let (compiled, found) = output(&film(json!([]), json!([scene(json!({"length": 0}))])), "en-wide");
    only(found, "scene-too-short", None);
    assert_eq!(compiled.unwrap().scenes[0].frames, 1);
}

#[test]
fn fps_ntsc() {
    let mut project = film(json!([]), json!([scene(json!({"length": 60}))]));
    project.script["fps"] = json!("30000/1001");
    assert_eq!(clean(&project, "en-wide").scenes[0].frames, 1799);
}

#[test]
fn small_film_renders() {
    let project = small();
    let dir = TempDir::new();
    for output in variant::outputs(&project.script).unwrap() {
        let c = clean(&project, &output.name);
        assert_eq!(render::validate(&c.film, &project.dir), Vec::<String>::new(), "{}", output.name);
        assert_eq!(c.film.scenes.len(), 2);
        let (png, tall) = (dir.join(&format!("{}.png", output.name)), output.format == "tall");
        render::still(&c.film, &project.dir, 2.5, &png).unwrap();
        let (x, y) = if tall { (90, 800) } else { (510, 400) };
        let near = |got: [u8; 3], want: [i32; 3]| got.iter().zip(want).all(|(g, w)| (i32::from(*g) - w).abs() < 6);
        assert!(near(pixel(&png, x + 60, y + 4), [0x69, 0x68, 0xfb]), "the rule at rest");
        assert!(near(pixel(&png, x + 60, y + 20), [0xf8, 0xf9, 0xfa]), "the ground");
        let title = &c.film.scenes[0].under[1];
        assert_eq!(spans(&title.tweens), [(0.0, 1.0, 0.2, 0.45), (64.0, 0.0, 0.2, 0.45)]);
    }
}

#[test]
fn what_the_engine_refuses_is_found() {
    let picture = |src: &str| json!({"id": "p", "kind": "image", "w": 10, "h": 10, "src": src});
    let gradient = json!({"linear": {"angle": 90, "stops": [[0, "ink"], [1, "ink"]]}});
    let faults = [
        (picture("gone.png"), "missing-file"),
        (picture("OFL.txt"), "invalid-value"),
        (json!({"id": "p", "kind": "image", "w": 10, "h": 10}), "invalid-value"),
        (json!({"id": "p", "kind": "path", "w": 10, "h": 10, "fill": "ink"}), "invalid-value"),
        (json!({"id": "p", "kind": "path", "w": 10, "h": 10, "fill": "ink", "d": "what"}), "invalid-value"),
        (rect("p", json!({"w": 0, "fill": gradient})), "invalid-value"),
        (rect("p", json!({"stroke": {"width": 30, "color": "ink"}})), "invalid-value"),
        (rect("p", json!({"x": 1e9})), "invalid-value"),
    ];
    for (element, code) in faults {
        let project = film(json!([element]), json!([scene(json!({}))]));
        let (compiled, found) = output(&project, "en-wide");
        only(found, code, Some("p"));
        assert_eq!(render::validate(&compiled.unwrap().film, &project.dir), Vec::<String>::new(), "what cannot be drawn is left out");
    }
}

#[test]
fn captions_the_engine_refuses_are_found() {
    let dir = TempDir::new();
    let line = json!({"id": "x", "kind": "text", "style": "plain", "field": "caption"});
    for fault in [json!({"shadow": {"dy": 0, "blur": 99999, "color": "ink"}}), json!({"origin": [1e9, 0]})] {
        let plain = json!({"id": "lines", "kind": "captions", "style": "plain"});
        let items = json!({"id": "lines", "kind": "captions", "item": with(line.clone(), fault.clone())});
        for (lines, element) in [(with(plain, fault.clone()), "lines/1"), (items, "lines/1/x")] {
            let project = at(&dir, film(json!([lines]), json!([scene(json!({"voice": voice(&dir, "vo", 2.0)}))])));
            let (compiled, found) = output(&project, "en-wide");
            only(found, "invalid-value", Some(element));
            assert_eq!(render::validate(&compiled.unwrap().film, &project.dir), Vec::<String>::new());
        }
    }
}

#[test]
fn boxes_of_captions() {
    let dir = TempDir::new();
    for size in [json!({"w": 20000}), json!({"h": 20000}), json!({"h": -5})] {
        let item = json!({"id": "x", "kind": "text", "style": "plain", "field": "caption"});
        let lines = json!({"id": "lines", "kind": "captions", "item": with(item, size.clone())});
        let project = at(&dir, film(json!([lines]), json!([scene(json!({"voice": voice(&dir, "vo", 2.0)}))])));
        let (compiled, found) = output(&project, "en-wide");
        assert!(found.iter().all(|f| f.code == "text-overflow"), "a plain text takes this too: {found:#?}");
        assert_eq!(render::validate(&compiled.unwrap().film, &project.dir), Vec::<String>::new(), "{size}");
    }
}

#[test]
fn whatever_compiles_without_a_finding_can_be_rendered() {
    let dir = TempDir::new();
    std::fs::write(dir.join("dot.svg"), "<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'><rect width='9' height='9'/></svg>")
        .unwrap();
    ffmpeg(&["-f", "lavfi", "-i", "color=red:s=8x8", "-frames:v", "1", dir.join("dot.png").to_str().unwrap()]);
    let voiced = voice(&dir, "vo", 2.0);
    let gradient = json!({"linear": {"angle": 90, "stops": [[0, "ink"], [1, "#fff"]]}});
    let layers = json!([{"cx": 1, "cy": 1, "rx": 5, "ry": 6, "stops": [[0, "ink"], [1, "#fff"]]}]);
    let line = text("line", "Hello", json!({}));
    let spoken = json!({"id": "spoken", "kind": "text", "style": "plain", "field": "caption"});
    let sized = |rest: Value| with(json!({"id": "it", "x": 10, "y": 10, "w": 300, "h": 200}), rest);
    // The element to spoil is `it`, on its own or as the item.
    let elements = [
        sized(json!({"kind": "group", "children": [line]})),
        sized(
            json!({"kind": "group", "clip": 4, "children": [line, slot(json!({"x": 0, "y": 0, "w": 100, "h": 100})), rect("top", json!({}))]}),
        ),
        sized(json!({"kind": "rect", "fill": gradient})),
        sized(json!({"kind": "rect", "fill": "ink", "clip": 4, "children": [line]})),
        sized(json!({"kind": "radials", "fill": "ink", "layers": layers})),
        sized(json!({"kind": "path", "d": "M0 0L10 10L0 10Z", "fill": "ink"})),
        sized(json!({"kind": "text", "style": "plain", "content": [{"text": "Hello"}]})),
        sized(json!({"kind": "text", "style": "plain", "color": gradient, "content": [{"text": "Hello\nyou"}]})),
        sized(json!({"kind": "image", "src": "dot.png", "clip": 4})),
        sized(json!({"kind": "svg", "src": "dot.svg"})),
        sized(json!({"kind": "clip"})),
        sized(json!({"kind": "captions", "style": "plain"})),
        sized(json!({"kind": "captions", "item": spoken})),
        sized(json!({"kind": "repeat", "items": "scenes", "item": line})),
        json!({"id": "around", "kind": "captions", "item": sized(json!({"kind": "text", "style": "plain", "field": "caption"}))}),
        json!({"id": "around", "kind": "captions", "item": sized(json!({"kind": "rect", "fill": "ink", "children": [spoken]}))}),
        json!({"id": "around", "kind": "repeat", "items": "scenes", "item": sized(json!({"kind": "rect", "fill": "ink"}))}),
    ];
    let shadow = |dy: f64, blur: f64| json!({"shadow": {"dy": dy, "blur": blur, "color": "ink"}});
    let mut faults = vec![json!({}), shadow(0.0, 0.0), shadow(0.0, 99999.0), shadow(0.0, -1.0), shadow(1e9, 5.0)];
    for side in ["x", "y", "w", "h"] {
        faults.extend([-1e9, -5.0, 0.0, 20000.0, 1e9].map(|n| json!({ (side): n })));
    }
    faults.extend([[1e9, 0.0], [0.0, -1e9]].map(|origin| json!({ "origin": origin })));
    faults.extend([-1.0, 0.0, 120.0, 1e9].map(|width| json!({"stroke": {"width": width, "color": "ink"}})));
    faults.extend(["radius", "clip"].into_iter().flat_map(|key| [-5.0, 1e9].map(|n| json!({ (key): n }))));
    let cut = moved(json!({"clipRight": [[0, 50], [1, 0]]}));
    let surroundings = [json!({}), shadow(2.0, 5.0), with(shadow(2.0, 5.0), cut.clone()), cut];

    let looks: Vec<Value> = surroundings.iter().flat_map(|more| faults.iter().map(|fault| with(more.clone(), fault.clone()))).collect();
    let bare = at(&dir, film(json!([]), json!([scene(json!({}))])));
    ffmpeg(&["-f", "lavfi", "-i", "color=red:s=32x32:r=30:d=9", dir.join("reel.mp4").to_str().unwrap()]);

    // How many looks of this element are fine.
    let try_all = |element: &Value| {
        let mut accepted = 0;
        for look in &looks {
            let mut element = element.clone();
            let spoiled = if element["id"] == "it" { &mut element } else { &mut element["item"] };
            *spoiled = with(spoiled.take(), look.clone());
            let slot = if spoiled["kind"] == "clip" { "it" } else { "screen" };
            let name = element.to_string();
            let has = |kind: &str| name.contains(&format!("\"kind\":\"{kind}\""));
            let mut project = bare.clone();
            if has("captions") {
                project.script["scenes"][0]["voice"] = voiced.clone();
            }
            if has("clip") {
                project.script["scenes"][0]["clips"] = json!([clip("one", json!({ "slot": slot }))]);
            }
            project.template["layouts"]["main"]["elements"] = json!([element]);
            let (compiled, found) = output(&project, "en-wide");
            let Some(compiled) = compiled else {
                // Not every kind has every property, which is found before anything is compiled.
                assert!(found.iter().all(|f| f.code == "kind-mismatch") && !found.is_empty(), "{name}: {found:#?}");
                continue;
            };
            // The clips are prepared later; any film will do in their place.
            let mut compiled = compiled;
            for scene in &mut compiled.film.scenes {
                Node::retain_reels(&mut scene.under, &mut |reel, _| {
                    *reel = Reel { src: "reel.mp4".into(), size: (32, 32), ..reel.clone() };
                    true
                });
            }
            assert_eq!(render::validate(&compiled.film, &project.dir), Vec::<String>::new(), "{name}: {found:#?}");
            accepted += usize::from(found.is_empty());
            assert!(found.iter().all(|f| f.scene.as_deref() == Some("a") && f.element.is_some()), "{name}: {found:#?}");

            // One fault is one finding, also in every caption: apart from the numbers no message comes twice.
            let plain = |f: &Finding| {
                let step = f.element.as_ref().and_then(|id| id.rsplit('/').find(|step| step.parse::<usize>().is_err()));
                let words = f.message.replace(&f.path, "").replace(|c: char| c.is_ascii_digit() || ".-".contains(c), "");
                (step.map(String::from), f.code, words)
            };
            let errors: Vec<_> = found.iter().filter(|f| f.code != "text-overflow").map(plain).collect();
            assert!(errors.iter().enumerate().all(|(i, error)| !errors[..i].contains(error)), "{name}: {found:#?}");
        }
        accepted
    };
    std::thread::scope(|scope| {
        let running: Vec<_> = elements.iter().map(|element| (element, scope.spawn(|| try_all(element)))).collect();
        for (element, tried) in running {
            let accepted = tried.join().unwrap();
            assert!(accepted > 0, "nothing is fine for {element}");
        }
    });
}

#[test]
fn fonts_and_formats_that_cannot_be_used() {
    let found = |font: Value, w: usize| {
        let mut project = film(json!([]), json!([scene(json!({}))]));
        project.template["tokens"]["fonts"]["jost"] = font;
        project.script["formats"][0]["w"] = json!(w);
        let found = output(&project, "en-wide").1;
        assert!(found.iter().all(|f| f.fix.is_some() && f.outputs == ["en-wide"]));
        found.into_iter().map(|f| (f.code, f.path)).collect::<Vec<_>>()
    };
    let jost = "Jost-VariableFont_wght.ttf";
    let font = "template/tokens/fonts/jost".to_string();
    assert_eq!(found(json!("gone.ttf"), 1920), [("missing-file", font.clone())]);
    assert_eq!(found(json!("OFL.txt"), 1920), [("not-a-font", font.clone())]);
    assert_eq!(found(json!({"src": jost, "wght": 5000}), 1920), [("invalid-value", font)]);
    assert_eq!(found(json!(jost), 1921), [("invalid-value", "script/formats/wide".to_string())]);
}

#[test]
fn faults_of_the_files_come_first() {
    let mut project = small();
    project.script["scenes"][0]["lenght"] = json!(1);
    let (compiled, found) = output(&project, "play-en-wide");
    assert!(compiled.is_none());
    assert_eq!(codes(&found), [("unknown-field", None)]);
}

#[test]
fn same_project_same_film() {
    let make = || {
        let c = clean(&small(), "social-pl-tall");
        serde_json::to_string(&c.film).unwrap()
    };
    assert_eq!(make(), make());
}

#[test]
fn a_bent_path_has_an_even_speed() {
    let tracks = |bend: Value| json!({"x": [[0, 0], [2, 600, "none", bend[0]]], "y": [[0, 0], [2, 400, "none", bend[1]]]});
    let c = compiled(json!([rect("dot", moved(tracks(json!([[300, 0], [0, -300]]))))]), json!({}));
    let node = &under(&c)[0];
    let at = |t: f64| (node.at(t).x, node.at(t).y);
    assert!(at(0.0).0.abs() < 1e-3 && at(0.0).1.abs() < 1e-3 && at(2.0) == (600.0, 400.0), "{:?} {:?}", at(0.0), at(2.0));
    // It leaves to the right and arrives from above.
    let (first, last) = (at(0.05), at(1.95));
    assert!(first.1 < first.0 / 10.0 && 600.0 - last.0 < (400.0 - last.1) / 10.0, "{first:?} {last:?}");
    let steps: Vec<f32> =
        (0..60).map(|n| (at(f64::from(n) / 30.0), at(f64::from(n + 1) / 30.0))).map(|(a, b)| (a.0 - b.0).hypot(a.1 - b.1)).collect();
    let (slow, fast) = (steps.iter().copied().fold(f32::MAX, f32::min), steps.iter().copied().fold(0.0, f32::max));
    assert!(fast / slow < 1.03, "{slow} to {fast} px per frame");
    // The straight way is as it was, and a bend of one property alone changes only its own values.
    let straight = compiled(json!([rect("dot", moved(json!({"x": [[0, 0], [2, 600, "none"]]})))]), json!({}));
    assert!(under(&straight)[0].tweens[0].through.is_empty() && under(&straight)[0].at(0.5).x == 150.0);
    let turn = compiled(json!([rect("dot", moved(json!({"rotation": [[0, 0], [1, 90, "none", [60, 0]]]})))]), json!({}));
    assert!((under(&turn)[0].at(0.5).rotation - 45.0).abs() < 1.0);
}

#[test]
fn an_ease_of_ones_own() {
    let value =
        |ease: &str, t: f64| under(&compiled(json!([rect("dot", moved(json!({"x": [[0, 0], [1, 100, ease]]})))]), json!({})))[0].at(t).x;
    // Values of CSS `ease` and of a straight line.
    for (t, want) in [(0.25, 40.9), (0.5, 80.2), (0.75, 96.0)] {
        assert!((value("bezier(0.25, 0.1, 0.25, 1)", t) - want).abs() < 0.3, "at {t}: {}", value("bezier(0.25, 0.1, 0.25, 1)", t));
    }
    assert!((value("bezier(0,0,1,1)", 0.3) - 30.0).abs() < 0.1);
    assert!(value("bezier(0.3,1.8,0.6,1)", 0.5) > 100.0, "it may overshoot");
    assert_eq!(String::from(Ease::Bezier(0.25, 0.1, 0.25, 1.0)), "bezier(0.25,0.1,0.25,1)");
    for wrong in ["bezier(1.2,0,1,1)", "bezier(0,0,1)", "bezier(0,0,1,99)", "bezier"] {
        let found = found(json!([rect("dot", moved(json!({"x": [[0, 0], [1, 100, wrong]]})))]), json!({}));
        assert!(found[0].message.contains("bezier(x1,y1,x2,y2)"), "{found:#?}");
    }
}
