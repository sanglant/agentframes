mod common;

use std::path::Path;

use agentframes::model::{Ease, Fill, Prop};
use agentframes::project::check::Finding;
use agentframes::project::format::{Anchor, Cue, Edge, Field, Length, Pad, Scalar, Script, Size, Target, Template, TrackAt};
use agentframes::project::variant::{self, Names, Output};
use agentframes::project::Project;
use common::{small, write, TempDir};
use serde_json::{json, Value};

/// The fixture written to a temporary folder after a change, and opened from there.
fn reopened(change: impl FnOnce(&mut Project)) -> (Project, TempDir) {
    let dir = TempDir::new();
    let mut project = small();
    change(&mut project);
    write(&project, dir.path());
    (Project::open(dir.path()).unwrap(), dir)
}

fn output(project: &Project, name: &str) -> Output {
    variant::outputs(&project.script).unwrap().into_iter().find(|o| o.name == name).unwrap()
}

fn typed(project: &Project, name: &str) -> (Script, Template) {
    project.typed(&output(project, name)).unwrap()
}

fn findings(change: impl FnOnce(&mut Project)) -> Vec<Finding> {
    let mut project = small();
    change(&mut project);
    project.typed(&output(&project, "social-pl-wide")).expect_err("the change was accepted")
}

/// The only finding, after checking its code.
fn finding(code: &str, change: impl FnOnce(&mut Project)) -> Finding {
    let mut found = findings(change);
    assert_eq!(found.iter().map(|f| f.code).collect::<Vec<_>>(), [code], "{found:#?}");
    found.remove(0)
}

#[track_caller]
fn says(text: &str, parts: &[&str]) {
    for part in parts {
        assert!(text.contains(part), "no `{part}` in: {text}");
    }
}

fn resolve(value: Value, name: &str) -> (Value, Vec<Finding>) {
    let project = small();
    variant::resolve(&value, &output(&project, name), &Names::of(&project.script).unwrap())
}

const HEADING: &str = "/layouts/title/elements/1";
const LABEL: &str = "/layouts/card/elements/1/children/1";

fn at<'a>(root: &'a mut Value, pointer: &str) -> &'a mut Value {
    root.pointer_mut(pointer).unwrap()
}

#[test]
fn small_film_opens() {
    let project = small();
    let outputs = variant::outputs(&project.script).unwrap();
    assert_eq!(outputs.len(), 4);
    for output in &outputs {
        let (script, template) = project.typed(output).unwrap();
        assert_eq!((script.scenes.len(), template.layouts.len()), (2, 2));
    }
    let tall = &outputs[3];
    assert_eq!((tall.language.as_str(), tall.cut.as_deref(), tall.format.as_str()), ("pl", Some("social"), "tall"));

    let (script, template) = project.typed(tall).unwrap();
    assert_eq!((script.fps, script.voice.lead, script.voice.tail), (30.0, 0.5, 0.7));
    assert!(matches!(script.scenes[1].length, Length::Seconds(s) if s == 2.5));
    assert!(matches!(&script.scenes[1].fields["label"], Field::Text(t) if t == "Pobierz za darmo"));
    assert_eq!(script.scenes[1].overrides["label"]["y"], json!(80));
    let heading = &template.layouts["title"].elements[1];
    assert_eq!(heading.y, Some(800.0));
    assert_eq!(heading.motion[0].with["from"], 64.0);
    let rise = &template.presets["rise"].tracks[&Target::Prop(Prop::Y)];
    assert!(matches!(&rise[0].value, Scalar::Param(name) if name == "from"));
    assert!(matches!(rise[1].ease, Ease::Power3Out));
}

#[test]
fn most_specific_wins() {
    let value = json!({ "*": "a", "pl": "b", "pl+social": "c" });
    for (name, expected) in [("social-pl-wide", "c"), ("play-pl-wide", "b"), ("play-en-wide", "a")] {
        let (resolved, found) = resolve(value.clone(), name);
        assert_eq!((resolved, found.len()), (json!(expected), 0), "{name}");
    }
    let nested = json!([{ "a": { "wide": { "en": 1, "pl": 2 }, "tall": 3 } }]);
    assert_eq!(resolve(nested, "play-pl-wide").0, json!([{ "a": 2 }]));
}

#[test]
fn tie_is_error() {
    for value in [json!({ "pl": "a", "social": "b" }), json!({ "pl+social": "a", "social+pl": "b" })] {
        let (_, found) = resolve(value, "social-pl-wide");
        assert_eq!(found.iter().map(|f| f.code).collect::<Vec<_>>(), ["ambiguous-value"]);
        says(&found[0].message, &["pl", "social"]);
    }
}

#[test]
fn key_that_never_matches() {
    let found = resolve(json!({ "*": 1, "en+pl": 2 }), "play-pl-wide").1;
    assert_eq!(found[0].code, "invalid-value");
    says(&found[0].message, &["en+pl"]);
}

#[test]
fn missing_value() {
    let found = finding("no-value", |p| p.script["scenes"][0]["fields"]["title"] = json!({ "en": "a" }));
    says(&found.message, &["script/scenes/intro/fields/title", "social-pl-wide"]);
    assert_eq!((found.scene.as_deref(), found.outputs), (Some("intro"), vec!["social-pl-wide".to_string()]));
}

#[test]
fn missing_value_hides_no_other_error() {
    let found = findings(|p| {
        p.script["scenes"][0]["fields"]["title"] = json!({ "en": "a" });
        p.script["scenes"][0]["lenght"] = json!(1);
    });
    assert_eq!(found.iter().map(|f| f.code).collect::<Vec<_>>(), ["no-value", "unknown-field"]);
}

#[test]
fn gradient_is_not_choice() {
    let gradient = json!({ "linear": { "angle": 90, "stops": [[0, "ink"], [1, "accent"]] } });
    assert_eq!(resolve(gradient.clone(), "play-en-wide").0, gradient);
    let mut project = small();
    project.template["layouts"]["title"]["elements"][0]["fill"] = json!({ "wide": gradient, "tall": "ink" });
    let (_, template) = typed(&project, "play-en-wide");
    assert!(matches!(&template.layouts["title"].elements[0].fill, Some(Fill::Linear { linear }) if linear.stops.len() == 2));
}

#[test]
fn name_clash() {
    let refused = |change: fn(&mut Value)| {
        let mut project = small();
        change(&mut project.script);
        let known = Output { name: "x".into(), language: "pl".into(), cut: None, format: "wide".into() };
        assert_eq!(project.typed(&known).err().unwrap()[0].code, "invalid-variant");
        format!("{:#}", variant::outputs(&project.script).err().unwrap())
    };
    says(&refused(|s| s["cuts"][0] = json!("linear")), &["\"linear\""]);
    says(&refused(|s| s["cuts"][0] = json!("opacity")), &["\"opacity\""]);
    says(&refused(|s| s["cuts"][0] = json!("scaleX")), &["\"scaleX\""]);
    says(&refused(|s| s["cuts"][0] = json!("pl")), &["\"pl\"", "languages", "cuts"]);
    says(&refused(|s| s["formats"][1]["name"] = json!("wide")), &["\"wide\""]);
    says(&refused(|s| s["cuts"][0] = json!("a-b")), &["\"a-b\""]);
    says(&refused(|s| s["cuts"][0] = json!(7)), &["cuts"]);
    says(&refused(|s| s["languages"] = json!([])), &["languages"]);
}

#[test]
fn output_names() {
    let mut script = small().script;
    script["outputs"] = json!(["wide-pl-social"]);
    let found = variant::outputs(&script).unwrap();
    assert_eq!((found[0].name.as_str(), found[0].cut.as_deref()), ("wide-pl-social", Some("social")));

    let refused = |outputs: Value| {
        let mut script = small().script;
        script["outputs"] = outputs;
        variant::outputs(&script).err().unwrap().to_string()
    };
    says(&refused(json!(["pl-wide"])), &["pl-wide", "cuts"]);
    says(&refused(json!(["pl-en-play-wide"])), &["pl-en-play-wide", "languages"]);
    says(&refused(json!(["pl-playy-wide"])), &["playy", "did you mean play"]);
    says(&refused(json!(["pl-play-wide", "wide-pl-play"])), &["pl-play-wide", "wide-pl-play"]);
    says(&refused(json!([])), &["outputs"]);
    says(&refused(json!("pl")), &["outputs"]);

    script["cuts"] = json!([]);
    script["outputs"] = json!(["en-tall"]);
    assert_eq!(variant::outputs(&script).unwrap()[0].cut, None);
}

#[test]
fn unknown_field() {
    let unknown = |path: &str, change: fn(&mut Project)| {
        let found = finding("unknown-field", change);
        assert!(found.message.starts_with(&format!("{path}: ")), "expected {path} in: {}", found.message);
        found
    };
    let found = unknown("script/scenes/outro/overrides/label/opactiy", |p| {
        p.script["scenes"][1]["overrides"]["label"]["opactiy"] = json!(1);
    });
    says(&found.message, &["did you mean opacity"]);
    assert_eq!((found.scene.as_deref(), found.element.as_deref()), (Some("outro"), Some("label")));

    let nested = unknown("template/layouts/card/elements/label/opactiy", |p| at(&mut p.template, LABEL)["opactiy"] = json!(1));
    assert_eq!(nested.element.as_deref(), Some("label"));
    unknown("script/scenes/intro/elements/badge/opactiy", |p| {
        p.script["scenes"][0]["elements"] = json!([{ "element": { "id": "badge", "kind": "group", "opactiy": 1 } }]);
    });
    unknown("script/scenes/intro/voice/pl/sorce", |p| {
        p.script["scenes"][0]["voice"] = json!({ "pl": { "src": "a.mp3", "sorce": 1 }, "en": { "src": "b.mp3" } });
    });
    unknown("script/scenes/intro/cues/open/nht", |p| {
        p.script["scenes"][0]["cues"] = json!({ "open": { "phrase": "a", "nht": 2 } });
    });
    unknown("template/layouts/title/elements/heading/shadow/dx", |p| {
        at(&mut p.template, HEADING)["shadow"] = json!({ "dx": 1, "dy": 1, "blur": 2, "color": "ink" });
    });
    unknown("template/layouts/title/elements/heading/color/linear/angel", |p| {
        at(&mut p.template, HEADING)["color"] = json!({ "linear": { "angle": 1, "angel": 1, "stops": [] } });
    });
    unknown("template/layouts/title/elements/heading/color/radial", |p| {
        at(&mut p.template, HEADING)["color"] = json!({ "linear": { "angle": 1, "stops": [] }, "radial": 1 });
    });
    unknown("template/tokens/fonts/bold/weight", |p| p.template["tokens"]["fonts"]["bold"]["weight"] = json!(1));
    unknown("template/layouts/title/elements/heading/motion/m1/at/ofset", |p| {
        at(&mut p.template, HEADING)["motion"][0]["at"] = json!({ "cue": "open", "ofset": 1 });
    });
    unknown("script/fsp", |p| p.script["fsp"] = json!(1));
}

#[test]
fn errors_are_listed_together() {
    let found = findings(|p| {
        p.script["scenes"][0]["lenght"] = json!(1);
        p.script["scenes"][0]["feilds"] = json!(1);
        p.script["scenes"][1]["layuot"] = json!(1);
        p.template["token"] = json!(1);
        at(&mut p.template, HEADING)["w"] = json!([1]);
        at(&mut p.template, LABEL)["w"] = json!([1]);
    });
    assert_eq!(found.len(), 6, "{found:#?}");
}

#[test]
fn kind_mismatch() {
    let found = finding("kind-mismatch", |p| at(&mut p.template, HEADING)["radius"] = json!(4));
    says(&found.message, &["template/layouts/title/elements/heading", "radius", "text"]);
    assert_eq!(found.element.as_deref(), Some("heading"));
}

#[test]
fn duplicate_ids() {
    let scenes = finding("duplicate-id", |p| p.script["scenes"][1]["id"] = json!("intro"));
    says(&scenes.message, &["script/scenes", "\"intro\""]);
    let nested = finding("duplicate-id", |p| at(&mut p.template, LABEL)["id"] = json!("background"));
    says(&nested.message, &["template/layouts/card", "\"background\""]);
    let extra = finding("duplicate-id", |p| {
        p.script["scenes"][0]["elements"] = json!([{ "element": { "id": "heading", "kind": "group" } }]);
    });
    says(&extra.message, &["script/scenes/intro", "\"heading\""]);
    let clips = json!([{ "id": "a", "slot": "s", "src": "a" }, { "id": "a", "slot": "s", "src": "b" }]);
    finding("duplicate-id", |p| p.script["scenes"][0]["clips"] = clips);
    finding("duplicate-id", |p| {
        let entry = at(&mut p.template, HEADING)["motion"][0].clone();
        at(&mut p.template, HEADING)["motion"].as_array_mut().unwrap().push(entry);
    });
}

#[test]
fn unusable_ids() {
    for id in ["", "a/b"] {
        let found = finding("invalid-value", |p| at(&mut p.template, LABEL)["id"] = json!(id));
        says(&found.message, &[&format!("\"{id}\"")]);
    }
}

#[test]
fn order_is_kept() {
    let (project, dir) = reopened(|_| {});
    assert_eq!(project.revision(), small().revision());
    for name in ["script.json", "template.json"] {
        let original = std::fs::read(small().dir.join(name)).unwrap();
        assert!(std::fs::read(dir.join(name)).unwrap() == original, "{name} changed");
    }
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn revision_follows_content() {
    let revision = small().revision();
    assert!(revision.len() == 12 && revision.bytes().all(|b| b.is_ascii_hexdigit()), "{revision}");
    let mut changed = small();
    changed.template["tokens"]["colors"]["ink"] = json!("#000");
    assert_ne!(changed.revision(), revision);
}

#[test]
fn missing_ids() {
    let clip = json!({ "slot": "screen", "src": "a.mp4" });
    let named = json!({ "id": "c1", "slot": "screen", "src": "a.mp4" });
    let motion = json!([{ "tracks": { "x": [[0, 1]] } }]);
    let missing = |path: &str, id: &str, change: &dyn Fn(&mut Project)| {
        let (project, dir) = reopened(change);
        let raw: Value = serde_json::from_slice(&std::fs::read(dir.join("script.json")).unwrap()).unwrap();
        assert_eq!(project.script, raw, "opening filled something in");
        let found = project.typed(&output(&project, "social-pl-wide")).expect_err("the id is not missed");
        assert_eq!(found.iter().map(|f| f.code).collect::<Vec<_>>(), ["missing-id"], "{path}: {found:#?}");
        assert!(found[0].message.starts_with(&format!("{path}: ")), "expected {path} in: {}", found[0].message);
        let fix = found[0].fix.clone().unwrap();
        assert_eq!(fix, project.typed(&output(&project, "play-en-wide")).err().unwrap()[0].fix.clone().unwrap(), "the proposal changes");
        // An id made from the content ends in four hex digits; one that another variant has already is taken over.
        let proposed = fix.split('"').nth(3).unwrap();
        let digits = proposed.strip_prefix(id).unwrap_or_else(|| panic!("expected {id} in: {fix}"));
        let is_hex = digits.len() == 4 && digits.bytes().all(|b| b.is_ascii_hexdigit());
        assert!(is_hex || id == "c7" && digits.is_empty(), "{fix}");
        assert_eq!(found[0].outputs, ["social-pl-wide"]);
        found.into_iter().next().unwrap()
    };
    let intro = "script/scenes/intro";
    let found = missing(&format!("{intro}/clips/1"), "c-", &|p| p.script["scenes"][0]["clips"] = json!([named, clip]));
    assert_eq!((found.scene.as_deref(), found.element), (Some("intro"), None));
    missing(&format!("{intro}/clips/0/pl"), "c7", &|p| {
        p.script["scenes"][0]["clips"] = json!([{ "en": { "id": "c7", "slot": "s", "src": "a" }, "pl": clip }])
    });
    missing(&format!("{intro}/clips/social/0"), "c-", &|p| p.script["scenes"][0]["clips"] = json!({ "play": [named], "social": [clip] }));
    let element = json!({ "id": "x", "kind": "group", "motion": motion });
    missing(&format!("{intro}/elements/x/motion/0"), "m-", &|p| p.script["scenes"][0]["elements"] = json!([{ "element": element }]));
    let found = missing(&format!("{intro}/overrides/heading/motion/0"), "m-", &|p| {
        p.script["scenes"][0]["overrides"] = json!({ "heading": { "motion": motion } })
    });
    assert_eq!((found.scene.as_deref(), found.element.as_deref()), (Some("intro"), Some("heading")));
    missing(&format!("{intro}/overrides/a/states/current/b/motion/0"), "m-", &|p| {
        p.script["scenes"][0]["overrides"] = json!({ "a": { "states": { "current": { "b": { "motion": motion } } } } })
    });
    let found = missing("template/layouts/card/elements/label/motion/0", "m-", &|p| at(&mut p.template, LABEL)["motion"] = motion.clone());
    assert_eq!((found.scene, found.element.as_deref()), (None, Some("label")));
    missing("template/layouts/title/elements/heading/motion/wide/0", "m-", &|p| {
        at(&mut p.template, HEADING)["motion"] = json!({ "wide": motion, "tall": [{ "id": "m1", "preset": "rise" }] })
    });
    let repeat = |item: Value, state: Value| {
        json!({ "id": "r", "kind": "repeat", "items": "scenes", "item": { "id": "i", "kind": "group", "motion": item },
                "states": { "current": { "i": { "motion": state } } } })
    };
    let own = json!([{ "id": "m1", "preset": "rise" }]);
    let elements = |p: &mut Project, element: Value| p.template["layouts"]["title"]["elements"].as_array_mut().unwrap().push(element);
    missing("template/layouts/title/elements/i/motion/0", "m-", &|p| elements(p, repeat(motion.clone(), own.clone())));
    missing("template/layouts/title/elements/r/states/current/i/motion/0", "m-", &|p| elements(p, repeat(own.clone(), motion.clone())));

    // Other errors in the same item are found as well.
    let found = findings(|p| p.script["scenes"][0]["clips"] = json!([{ "slot": "s", "src": "a", "inn": 1 }]));
    assert_eq!(found.iter().map(|f| f.code).collect::<Vec<_>>(), ["missing-id", "unknown-field"], "{found:#?}");
}

#[test]
fn proposed_ids_follow_the_content() {
    let clip = |src: &str| json!({ "slot": "screen", "src": src });
    let proposals = |clips: Value| {
        let found = findings(|p| p.script["scenes"][0]["clips"] = clips);
        found.iter().map(|f| f.fix.as_ref().unwrap().split('"').nth(3).unwrap().to_string()).collect::<Vec<_>>()
    };
    let named = |id: &str, src: &str| json!({ "id": id, "slot": "screen", "src": src });
    let ids = proposals(json!([clip("a"), clip("b"), clip("a")]));
    assert!(ids[0] != ids[1] && ids[0] != ids[2] && ids[1] != ids[2], "{ids:?}");
    // Neither the place of an item nor what else is in the list matters.
    assert_eq!(proposals(json!([named("c1", "x"), clip("b"), clip("a")])), [ids[1].clone(), ids[0].clone()]);
    // Once the first of two equal items has its id, the other keeps its proposal.
    assert_eq!(proposals(json!([named(&ids[0], "a"), clip("a")])), [ids[2].clone()]);
    let mut many = proposals(json!(vec![clip("a"); 100]));
    many.sort();
    many.dedup();
    assert_eq!(many.len(), 100);
}

#[test]
fn only_limits_scenes() {
    let mut project = small();
    project.script["scenes"][0]["only"] = json!(["social"]);
    project.script["scenes"][0]["fields"]["title"] = json!({ "social": "a" });
    assert_eq!(typed(&project, "play-en-wide").0.scenes.len(), 1);
    assert_eq!(typed(&project, "social-pl-wide").0.scenes.len(), 2);
    project.script["scenes"][0]["only"] = json!(["en+play"]);
    assert_eq!(typed(&project, "play-pl-wide").0.scenes.len(), 1);

    let found = finding("invalid-value", |p| p.script["scenes"][0]["only"] = json!(["socail"]));
    says(&found.message, &["script/scenes/intro/only", "\"socail\"", "did you mean social"]);
}

#[test]
fn full_script() {
    let mut project = small();
    project.script["fps"] = json!("30000/1001");
    project.script["audio"] = json!([
        { "id": "song", "src": "a.mp3", "role": "music", "at": { "scene": "outro", "offset": -0.5 }, "in": 1.9, "loop": true },
        { "id": "pop", "src": "b.mp3", "role": "effect" }
    ]);
    let scene = &mut project.script["scenes"][0];
    scene["length"] = json!("voice");
    scene["voice"] = json!({ "src": "a.json", "made_from": "Hi", "lead": 0.9, "captions": ["Hi"] });
    scene["cues"] = json!({ "a": "word", "b": 1.5, "c": { "phrase": "word", "nth": 2 } });
    scene["clips"] = json!([{ "id": "c1", "slot": "s", "src": "a.mp4" }]);
    scene["transition"] = json!({ "kind": "slide", "direction": "left", "length": 0.4, "ease": "power2Out" });
    scene["fields"]["rows"] = json!([{ "name": "a" }]);
    let (script, _) = typed(&project, "play-en-wide");
    assert_eq!(script.fps, 30000.0 / 1001.0);
    let song = &script.audio[0];
    assert!(matches!(&song.at, TrackAt::Scene { scene, offset } if scene == "outro" && *offset == -0.5));
    assert_eq!((song.r#in, song.out, song.volume, song.under, song.fade_in, song.fade_out), (1.9, None, 0.0, -10.0, 0.08, 0.8));
    assert!(song.r#loop && !script.audio[1].r#loop);
    let scene = &script.scenes[0];
    assert!(matches!(scene.length, Length::Voice));
    assert_eq!(scene.voice.as_ref().unwrap().lead, Some(0.9));
    assert!(matches!(&scene.cues["a"], Cue::Phrase { nth: 1, .. }));
    assert!(matches!(&scene.cues["b"], Cue::Seconds(s) if *s == 1.5));
    assert!(matches!(&scene.cues["c"], Cue::Phrase { nth: 2, .. }));
    assert_eq!((scene.clips[0].r#in, scene.clips[0].focus.point(), scene.clips[0].sound), (0.0, (0.5, 0.5), None));
    assert!(matches!(&scene.fields["rows"], Field::Rows(rows) if rows[0]["name"] == "a"));

    let master = script.master.expect("on unless switched off");
    assert_eq!((master.lufs, master.peak), (-14.0, -1.0));
    project.script["master"] = Value::Null;
    assert!(typed(&project, "play-en-wide").0.master.is_none());
}

#[test]
fn full_element() {
    let mut project = small();
    let anchors = [json!(1), json!({ "start": 1 }), json!({ "end": -1 }), json!({ "cue": "a", "offset": 1 }), json!({ "clip": "c1" })];
    let mut motion: Vec<Value> =
        anchors.iter().enumerate().map(|(i, at)| json!({ "id": format!("m{i}"), "at": at, "preset": "rise" })).collect();
    motion.push(json!({ "id": "x", "at": { "item": "end" }, "tracks": { "clipRight": [[0, 0], [1, 5, "backOut(2)"]] }, "fit": "end" }));
    project.template["layouts"]["title"]["elements"] = json!([
        { "id": "pill", "kind": "rect", "w": "hug", "h": 40, "fill": "ink", "column": { "gap": 4, "align": "center", "pad": [16, 40] },
          "motion": motion,
          "children": [{ "id": "t", "kind": "text", "style": "label", "align": "right", "valign": "middle", "max_lines": 2,
                         "content": [{ "field": "word" }, { "text": ".", "color": "accent" }] }] },
        { "id": "chapters", "kind": "repeat", "items": "scenes", "where": { "layout": "card" }, "gap": 16,
          "item": { "id": "chapter", "kind": "rect", "fill": "ink" }, "states": { "current": { "chapter": { "fill": "accent" } } } },
        { "id": "rows", "kind": "repeat", "items": { "field": "rows" }, "item": { "id": "row", "kind": "group" } },
        { "id": "screen", "kind": "clip", "radius": 12 },
        { "id": "captions", "kind": "captions", "style": "label", "max_chars": 44 }
    ]);
    let (_, template) = typed(&project, "play-en-wide");
    let pill = &template.layouts["title"].elements[0];
    assert!(matches!((pill.w, pill.h), (Some(Size::Hug), Some(Size::Px(h))) if h == 40.0));
    assert!(matches!(pill.column.as_ref().unwrap().pad, Pad { y, x } if (y, x) == (16.0, 40.0)));
    assert_eq!(pill.children[0].content.as_ref().unwrap()[1].text.as_deref(), Some("."));
    let at: Vec<&Anchor> = pill.motion.iter().map(|m| &m.at).collect();
    assert!(matches!(at[0], Anchor::Start(s) if *s == 1.0) && matches!(at[1], Anchor::Start(s) if *s == 1.0));
    assert!(matches!(at[2], Anchor::End(s) if *s == -1.0));
    assert!(matches!(at[3], Anchor::Cue { cue, offset } if cue == "a" && *offset == 1.0));
    assert!(matches!(at[4], Anchor::Clip { clip, offset } if clip == "c1" && *offset == 0.0));
    assert!(matches!(at[5], Anchor::Item { edge: Edge::End, .. }));
    assert!(matches!(pill.motion[5].tracks[&Target::Prop(Prop::ClipRight)][0].ease, Ease::Power1Out));

    project.template["layouts"]["title"]["elements"][1]["states"]["current"]["chapter"]["fil"] = json!(1);
    let found = project.typed(&output(&project, "play-en-wide")).err().unwrap();
    says(&found[0].message, &["template/layouts/title/elements/chapters/states/current/chapter/fil:", "did you mean fill"]);
}

#[test]
fn wrong_types_are_findings() {
    let bad = |path: &str, change: &dyn Fn(&mut Project)| {
        let found = findings(change);
        assert!(found.iter().any(|f| f.message.starts_with(&format!("{path}: "))), "expected {path} in {found:#?}");
    };
    for fps in
        [json!(null), json!(0), json!(-1), json!("NaN"), json!("NaN/1"), json!("30/0"), json!("0/1"), json!(1e300), json!([]), json!({})]
    {
        bad("script/fps", &|p| p.script["fps"] = fps.clone());
    }
    for length in [json!(null), json!("voise"), json!({}), json!([1]), json!(true)] {
        bad("script/scenes/intro/length", &|p| p.script["scenes"][0]["length"] = length.clone());
    }
    let heading = "template/layouts/title/elements/heading";
    for (name, value) in [
        ("x", json!(1e39)),
        ("w", json!(1e39)),
        ("w", json!("hugg")),
        ("opacity", json!("NaN")),
        ("origin", json!([1])),
        ("origin", json!([1, 2, 3])),
        ("color", json!(5)),
        ("content", json!("text")),
        ("max_lines", json!(-1)),
        ("kind", json!("txt")),
    ] {
        bad(&format!("{heading}/{name}"), &|p| at(&mut p.template, HEADING)[name] = value.clone());
        if name != "kind" {
            let over = format!("script/scenes/intro/overrides/heading/{name}");
            bad(&over, &|p| p.script["scenes"][0]["overrides"] = json!({ "heading": { name: value } }));
        }
    }
    for tracks in [json!({ "y": [[0]] }), json!({ "y": [[0, "from"]] }), json!({ "y": [[0, "$"]] }), json!({ "y": [[0, 1, "none", 2]] })] {
        let entry = json!([{ "id": "m1", "tracks": tracks }]);
        let found = findings(|p| at(&mut p.template, HEADING)["motion"] = entry);
        says(&found[0].message, &[&format!("{heading}/motion/m1/tracks/y/0")]);
    }
    for entry in [
        json!({ "id": "m1" }),
        json!({ "id": "m1", "preset": "rise", "tracks": { "y": [[0, 1]] } }),
        json!({ "id": "m1", "preset": "rise", "fit": "end" }),
        json!({ "id": "m1", "tracks": { "y": [[0, 1]] }, "with": { "from": 1 } }),
        json!({ "id": "m1", "preset": "rise", "at": { "start": 1, "end": 1 } }),
        json!({ "id": "m1", "preset": "rise", "at": {} }),
        json!({ "id": "m1", "preset": "rise", "at": { "start": 1, "offset": 1 } }),
    ] {
        let found = findings(|p| at(&mut p.template, HEADING)["motion"] = json!([entry]));
        says(&found[0].message, &[&format!("{heading}/motion/m1")]);
    }
    bad(&format!("{heading}/content/0"), &|p| at(&mut p.template, HEADING)["content"] = json!([{ "text": "a", "field": "b" }]));
    bad("script/scenes/intro/overrides/heading/id", &|p| p.script["scenes"][0]["overrides"] = json!({ "heading": { "id": "b" } }));
    bad("script/scenes", &|p| p.script["scenes"] = Value::Null);
    bad("script/scenes/0", &|p| p.script["scenes"][0] = json!([]));
    bad("template", &|p| p.template = json!({}));
}

#[test]
fn unreadable_projects() {
    let refused = |script: &str| {
        let dir = TempDir::new();
        std::fs::write(dir.join("script.json"), script).unwrap();
        std::fs::write(dir.join("template.json"), "{}").unwrap();
        format!("{:#}", Project::open(dir.path()).expect_err("the script was read"))
    };
    says(&refused("{\n  \"fps\": 30,\n}"), &["script.json", "line 3"]);
    says(&refused(""), &["script.json"]);
    says(&refused("[]"), &["script.json", "object"]);
    says(&refused("{\"fps\": 1e999}"), &["script.json"]);
    says(&refused(&"[".repeat(100_000)), &["script.json"]);
    says(&format!("{:#}", Project::open(Path::new("/nonexistent")).err().unwrap()), &["/nonexistent"]);
    // Readable JSON that is not a film.
    let dir = TempDir::new();
    for script in ["{}", "{\"scenes\": 1, \"languages\": null}", "{\"scenes\": [null, {}, {\"clips\": [null]}]}"] {
        std::fs::write(dir.join("script.json"), script).unwrap();
        std::fs::write(dir.join("template.json"), "{\"layouts\": {\"a\": null, \"b\": {\"elements\": [1]}}}").unwrap();
        assert!(variant::outputs(&Project::open(dir.path()).unwrap().script).is_err());
    }
}

#[test]
fn override_for_one_format() {
    let mut project = small();
    let tall_only = json!({ "x": { "tall": 60 }, "y": { "tall": { "en": 1 } }, "opacity": 0.5 });
    project.script["scenes"][0]["overrides"] = json!({ "heading": tall_only, "background": { "tall": { "opacity": 0.5 } } });
    let wide = typed(&project, "social-pl-wide").0.scenes.remove(0).overrides;
    assert_eq!(json!(wide), json!({ "heading": { "opacity": 0.5 } }));
    let tall = typed(&project, "social-pl-tall").0.scenes.remove(0).overrides;
    assert_eq!(json!(tall), json!({ "heading": { "x": 60, "opacity": 0.5 }, "background": { "opacity": 0.5 } }));

    let repeat =
        |states: Value| json!({ "id": "r", "kind": "repeat", "items": "scenes", "item": { "id": "i", "kind": "group" }, "states": states });
    let elements = &mut project.template["layouts"]["title"]["elements"];
    elements[0] = repeat(json!({ "current": { "i": { "x": { "tall": 5 } } } }));
    let states = |project: &Project, name: &str| typed(project, name).1.layouts["title"].elements[0].states.clone();
    assert!(states(&project, "social-pl-wide").unwrap().current["i"].is_empty());
    assert_eq!(states(&project, "social-pl-tall").unwrap().current["i"]["x"], 5);
    project.template["layouts"]["title"]["elements"][0] = repeat(json!({ "tall": { "current": { "i": { "x": 5 } } } }));
    assert!(states(&project, "social-pl-wide").is_none());

    // Anything but a missing override is still an error.
    finding("ambiguous-value", |p| p.script["scenes"][0]["overrides"] = json!({ "heading": { "x": { "pl": 1, "social": 2 } } }));
    finding("no-value", |p| at(&mut p.template, HEADING)["x"] = json!({ "tall": 1 }));
}

#[test]
fn long_numbers_are_kept() {
    let numbers = json!([123.33333333333333, 0.1, 1919.9999999999998, 0.30000000000000004, 1e-7]);
    let text = format!("{:#}\n", json!({ "x": numbers }));
    let dir = TempDir::new();
    std::fs::write(dir.join("script.json"), &text).unwrap();
    std::fs::write(dir.join("template.json"), "{}\n").unwrap();
    assert!(text.contains("123.33333333333333"));
    write(&Project::open(dir.path()).unwrap(), dir.path());
    assert_eq!(std::fs::read_to_string(dir.join("script.json")).unwrap(), text);
}

#[test]
fn overrides_are_checked_like_elements() {
    let on_heading = |properties: Value| move |p: &mut Project| p.script["scenes"][0]["overrides"] = json!({ "heading": properties });
    let base = "script/scenes/intro/overrides/heading";
    for (code, path, properties) in [
        ("unknown-field", "/states/current/a/opactiy", json!({ "states": { "current": { "a": { "opactiy": 1 } } } })),
        ("unknown-field", "/states/curent", json!({ "states": { "curent": {} } })),
        ("invalid-value", "/content/0", json!({ "content": [{}] })),
        ("invalid-value", "", json!({ "row": {}, "column": {} })),
        ("invalid-value", "/states/after/a", json!({ "states": { "after": { "a": { "row": {}, "column": {} } } } })),
        ("invalid-value", "/motion/m1", json!({ "motion": [{ "id": "m1" }] })),
        ("duplicate-id", "/motion", json!({ "motion": [{ "id": "m", "preset": "rise" }, { "id": "m", "preset": "rise" }] })),
    ] {
        let found = finding(code, on_heading(properties));
        assert!(found.message.starts_with(&format!("{base}{path}: ")), "expected {path} in: {}", found.message);
    }
    // A property the element's kind does not use is left for a later check, and `null` takes a property away.
    let mut project = small();
    on_heading(json!({ "radius": 4, "row": {}, "column": null }))(&mut project);
    typed(&project, "social-pl-wide");
}

#[test]
fn author_names_are_not_choices() {
    let (project, _dir) = reopened(|p| {
        p.script["scenes"][0]["fields"] = json!({ "social": { "en": "a", "pl": "b" } });
        p.script["scenes"][0]["cues"] = json!({ "social": { "phrase": "follow", "nth": 2 } });
        p.script["scenes"][0]["overrides"] =
            json!({ "social": { "motion": [{ "id": "m1", "preset": "play", "with": { "pl": { "wide": 1, "tall": 2 } } }] } });
        p.script["scenes"][1]["fields"] = json!({ "label": [{ "pl": { "en": "c", "pl": "d" } }] });
        p.script["scenes"][1]["layout"] = json!("social");
        p.template["tokens"] = json!({
            "colors": { "social": { "wide": "#fff", "tall": "#000" } },
            "fonts": { "social": { "src": "a.ttf", "wght": 400 } },
            "text": { "social": { "font": "social", "size": 20, "color": "social" } }
        });
        p.template["presets"] = json!({ "play": { "params": { "pl": 1 }, "tracks": { "x": [[0, "$pl"]] } } });
        p.template["layouts"] = json!({ "social": { "formats": ["wide"], "elements": [
            { "id": "social", "kind": "group", "motion": [{ "id": "m1", "preset": "play" }] }
        ] } });
    });
    let (script, template) = typed(&project, "social-pl-wide");
    assert!(matches!(&script.scenes[0].fields["social"], Field::Text(t) if t == "b"));
    assert!(matches!(&script.scenes[0].cues["social"], Cue::Phrase { phrase, nth: 2 } if phrase == "follow"));
    let motion = &script.scenes[0].overrides["social"]["motion"][0];
    assert_eq!((&motion["id"], &motion["with"]["pl"]), (&json!("m1"), &json!(1)));
    assert!(matches!(&script.scenes[1].fields["label"], Field::Rows(rows) if rows[0]["pl"] == "d"));
    assert_eq!(template.tokens.colors["social"], "#fff");
    assert_eq!(template.tokens.fonts["social"].src(), "a.ttf");
    assert_eq!(template.tokens.text["social"].size, 20.0);
    assert_eq!(template.presets["play"].params["pl"], 1.0);
    assert_eq!(template.layouts["social"].elements[0].motion[0].id, "m1");

    // A choice in place of such a map is refused, not guessed at.
    findings(|p| p.script["scenes"][0]["fields"] = json!({ "pl": { "title": "a" }, "en": { "title": "b" } }));
    findings(|p| p.script["scenes"][0]["overrides"] = json!({ "wide": { "heading": { "x": 1 } } }));
}

#[test]
fn key_written_twice() {
    for (name, other) in [("script.json", "template.json"), ("template.json", "script.json")] {
        let dir = TempDir::new();
        std::fs::write(dir.join(other), "{}").unwrap();
        std::fs::write(dir.join(name), "{\n  \"a\": [{ \"x\": 1 }, { \"x\": 1 }],\n  \"b\": [{ \"x\": 1,\n    \"\\u0078\": 2 }]\n}")
            .unwrap();
        let error = format!("{:#}", Project::open(dir.path()).expect_err("the file was read"));
        says(&error, &[name, "\"x\"", "twice", "line 4"]);
    }
}
