mod common;

use agentframes::project::check::{Finding, Severity};
use agentframes::project::{review, variant, Project};
use common::{ffmpeg, small, TempDir};
use serde_json::{json, Value};

fn check(p: &Project) -> Vec<Finding> {
    let found = review::check(p, &variant::outputs(&p.script).unwrap());
    let errors_first = found.iter().map(|f| f.severity == Severity::Warning).collect::<Vec<_>>();
    assert!(errors_first.is_sorted(), "{found:#?}");
    assert!(found.iter().all(|f| f.fix.as_ref().is_some_and(|fix| !fix.is_empty()) && !f.outputs.is_empty() || f.code == "field-unused"));
    found
}

/// The small film after a change.
fn changed(change: impl Fn(&mut Value, &mut Value)) -> Vec<Finding> {
    let mut p = small();
    let Project { script, template, .. } = &mut p;
    change(script, template);
    check(&p)
}

#[track_caller]
fn only<'a>(found: &'a [Finding], code: &str, severity: Severity) -> &'a Finding {
    let codes: Vec<_> = found.iter().map(|f| f.code).collect();
    assert_eq!(codes, [code], "{found:#?}");
    assert_eq!(found[0].severity, severity);
    &found[0]
}

#[test]
fn a_clean_film_and_a_missing_translation() {
    assert_eq!(changed(|_, _| ()), []);
    let found = changed(|script, _| drop(script["scenes"][0]["fields"]["title"].as_object_mut().unwrap().remove("pl")));
    assert!(found.iter().all(|f| f.code == "no-value" && f.severity == Severity::Error), "{found:#?}");
    let outputs: Vec<&String> = found.iter().flat_map(|f| &f.outputs).collect();
    assert_eq!(outputs, ["play-pl-wide", "social-pl-wide", "social-pl-tall"]);
}

#[test]
fn a_layout_that_is_not_arranged_for_a_format() {
    let found = changed(|_, template| template["layouts"]["title"]["formats"] = json!(["wide"]));
    let finding = only(&found, "format-missing", Severity::Error);
    assert_eq!((finding.scene.as_deref(), &finding.outputs[..]), (Some("intro"), &["social-pl-tall".to_string()][..]));
}

#[test]
fn outside_the_picture_only_at_rest() {
    let heading = |template: &mut Value, x: f64| template["layouts"]["title"]["elements"][1]["x"] = json!(x);
    let found = changed(|_, template| heading(template, -200.0));
    // Once per format, because the numbers differ.
    let told: Vec<_> = found.iter().map(|f| (f.code, f.element.as_deref())).collect();
    assert_eq!(told, [("off-picture", Some("heading")); 2]);
    // Coming in from outside is what an entrance does.
    let slides = json!([{ "id": "m1", "tracks": { "x": [[0, -3000], [0.5, 0]] } }]);
    assert_eq!(changed(|_, template| template["layouts"]["title"]["elements"][1]["motion"] = slides.clone()), []);
}

#[test]
fn contrast_of_text() {
    let grey = |template: &mut Value| {
        template["tokens"]["colors"]["paper"] = json!("#888888");
        template["tokens"]["colors"]["ink"] = json!("#777777");
    };
    let found = changed(|_, template| grey(template));
    assert!(found.iter().all(|f| f.code == "low-contrast" && f.message.contains("1.3")), "{found:#?}");
    assert_eq!(found.iter().map(|f| f.element.as_deref()).collect::<Vec<_>>(), [Some("heading"), Some("label")]);
    // What a gradient looks like behind the text is not known.
    let found = changed(|_, template| {
        grey(template);
        for layout in ["title", "card"] {
            template["layouts"][layout]["elements"][0]["fill"] =
                json!({ "linear": { "angle": 0, "stops": [[0, "paper"], [1, "accent"]] } });
        }
    });
    assert_eq!(found, []);
}

#[test]
fn names_that_nothing_uses_and_names_that_do_not_exist() {
    let found = changed(|script, _| script["scenes"][0]["fields"]["note"] = json!("x"));
    assert!(only(&found, "field-unused", Severity::Warning).message.contains("fields/note"));
    let found = changed(|script, _| script["scenes"][0]["overrides"] = json!({ "nobody": { "y": 1 } }));
    assert_eq!(only(&found, "override-unused", Severity::Warning).scene.as_deref(), Some("intro"));
    // The same missing colour is told once although two parts of the program see it.
    let found = changed(|_, template| template["layouts"]["title"]["elements"][0]["fill"] = json!("papr"));
    assert!(only(&found, "unknown-reference", Severity::Error).message.contains("paper"));
    // Also in a layout that no scene uses.
    let found = changed(|_, template| {
        template["layouts"]["spare"] =
            json!({ "formats": ["wide"], "elements": [{ "id": "a", "kind": "rect", "w": 9, "h": 9, "fill": "papr" }] })
    });
    assert!(only(&found, "unknown-reference", Severity::Error).message.contains("layouts/spare"));
}

#[test]
fn a_colour_that_is_none() {
    let found = changed(|_, template| template["tokens"]["colors"]["accent"] = json!("#12"));
    let finding = only(&found, "invalid-value", Severity::Error);
    assert!(finding.message.contains("\"accent\" is \"#12\""), "{}", finding.message);
}

#[test]
fn a_film_that_is_far_too_long() {
    let found = changed(|script, _| script["scenes"][0]["length"] = json!(1e12));
    assert!(only(&found, "out-of-range", Severity::Error).message.contains("intro/length"));
}

/// A film with a voice of two seconds.
fn spoken(dir: &TempDir, length: Value, voice: Value) -> Vec<Finding> {
    ffmpeg(&["-f", "lavfi", "-i", "sine=d=2", dir.join("v.wav").to_str().unwrap()]);
    std::fs::write(dir.join("v.json"), r#"[[0.1, 0.5, "Hello"], [0.6, 1.0, "there"], [1.1, 1.8, "everyone"]]"#).unwrap();
    let mut all = json!({ "src": "v.wav", "timings": "v.json" });
    all.as_object_mut().unwrap().extend(voice.as_object().unwrap().clone());
    let script = json!({
        "fps": 30, "languages": ["en"], "outputs": ["en-wide"], "formats": [{ "name": "wide", "w": 320, "h": 180 }],
        "scenes": [{ "id": "a", "layout": "main", "length": length, "voice": all }],
    });
    let template = json!({ "tokens": {}, "layouts": { "main": { "formats": ["wide"], "elements": [] } } });
    check(&Project { dir: dir.path().into(), script, template })
}

#[test]
fn a_voice_and_what_belongs_to_it() {
    let dir = TempDir::new();
    assert_eq!(spoken(&dir, json!("voice"), json!({ "text": "Hello there, everyone!" })), []);
    only(&spoken(&dir, json!(1.5), json!({})), "length-below-voice", Severity::Error);
    only(&spoken(&dir, json!("voice"), json!({ "text": "Something else entirely" })), "voice-outdated", Severity::Warning);
    let lines = json!({ "captions": ["Wrong words that nobody", "ever said in this place"] });
    only(&spoken(&dir, json!("voice"), lines), "captions-outdated", Severity::Warning);
    only(&spoken(&dir, json!("voice"), json!({ "lead": -1 })), "out-of-range", Severity::Error);
    // How long a planned voice will be is only a guess.
    let planned = spoken(&dir, json!(0.5), json!({ "src": null, "timings": null, "text": "Quite a long sentence for so short a scene." }));
    assert!(
        planned.iter().any(|f| f.code == "length-below-voice") && planned.iter().all(|f| f.severity == Severity::Warning),
        "{planned:#?}"
    );
    // Without word times the captions stay, spread over the audio, and that is told where captions are shown.
    let plain = |extra: Value| {
        let mut all = json!({ "timings": null, "text": "Hello there, everyone!" });
        all.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        spoken(&dir, json!("voice"), all)
    };
    assert_eq!(plain(json!({})), []);
    only(&plain(json!({ "made_from": "Hello you." })), "voice-outdated", Severity::Warning);
}

#[test]
fn clips_are_judged_without_converting_them() {
    let dir = TempDir::new();
    let clip = dir.join("c.mp4");
    ffmpeg(&["-f", "lavfi", "-i", "color=red:s=320x180:r=30:d=2", clip.to_str().unwrap()]);
    let film = |clip: Value| {
        let mut all = json!({ "id": "c1", "slot": "screen", "src": "c.mp4" });
        all.as_object_mut().unwrap().extend(clip.as_object().unwrap().clone());
        let script = json!({
            "fps": 30, "languages": ["en"], "outputs": ["en-wide"], "formats": [{ "name": "wide", "w": 320, "h": 180 }],
            "scenes": [{ "id": "a", "layout": "main", "length": 1, "clips": [all] }],
        });
        let screen = json!({ "id": "screen", "kind": "clip", "x": 0, "y": 0, "w": 160, "h": 90 });
        let template = json!({ "tokens": {}, "layouts": { "main": { "formats": ["wide"], "elements": [screen] } } });
        check(&Project { dir: dir.path().into(), script, template })
    };
    assert_eq!(film(json!({})), []);
    only(&film(json!({ "in": 1.5 })), "clip-too-short", Severity::Error);
    only(&film(json!({ "sound": 0 })), "clip-without-sound", Severity::Error);
    only(&film(json!({ "focus": [2, 0.5] })), "out-of-range", Severity::Error);
    only(&film(json!({ "src": "gone.mp4" })), "missing-file", Severity::Error);
    assert!(film(json!({ "in": 1, "out": 0.5 })).iter().any(|f| f.code == "out-of-range"));
    assert!(!dir.join(".agentframes/cache/clips").exists());
}
