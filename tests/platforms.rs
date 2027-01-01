//! What apps lay over an upright film: who is warned, and where a new format puts things.
mod common;

use std::path::Path;
use std::process::Command;

use agentframes::app;
use agentframes::project::history::Author;
use common::TempDir;
use serde_json::{json, Value};

/// A film for these platforms with one layout of these elements.
fn film(dir: &TempDir, (w, h): (usize, usize), platforms: Value, elements: Value, more: Value) {
    let font = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fonts/Jost-VariableFont_wght.ttf");
    std::fs::copy(font, dir.join("Jost.ttf")).unwrap();
    let formats = json!([{ "name": "tall", "w": w, "h": h, "platforms": platforms }]);
    let mut script = json!({ "fps": 30, "languages": ["en"], "outputs": ["en-tall"], "formats": formats, "scenes": [{ "id": "a", "layout": "main", "length": 4 }] });
    script.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    let text = json!({ "t": { "font": "f", "size": w as f64 / 18.0, "color": "#ffffff" } });
    let template = json!({ "tokens": { "fonts": { "f": "Jost.ttf" }, "text": text }, "layouts": { "main": { "formats": ["tall"], "elements": elements } } });
    std::fs::write(dir.join("script.json"), script.to_string()).unwrap();
    std::fs::write(dir.join("template.json"), template.to_string()).unwrap();
}

fn found(dir: &TempDir) -> Vec<Value> {
    let told = app::check(dir.path(), None).unwrap();
    assert_eq!(told["errors"], 0, "{told:#}");
    told["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|found| ["under-interface", "platform-shape"].contains(&found["code"].as_str().unwrap()))
        .cloned()
        .collect()
}

fn text(id: &str, x: f64, y: f64, more: Value) -> Value {
    let mut text = json!({ "id": id, "kind": "text", "x": x, "y": y, "w": 500, "style": "t", "content": [{ "text": "Words" }] });
    text.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    text
}

#[test]
fn only_what_matters_and_stays_there_counts() {
    let ground = json!({ "id": "ground", "kind": "rect", "x": 0, "y": 0, "w": "fill", "h": "fill", "fill": "#102030" });
    let down = |from: f64, to: f64, at: f64| json!({ "motion": [{ "id": "m", "at": at, "tracks": { "y": [[0, from], [0.5, to]] } }] });
    for (name, element, wanted) in [
        ("in the middle", text("a", 100.0, 900.0, json!({})), None),
        ("in the caption", text("a", 100.0, 1700.0, json!({})), Some("caption")),
        ("in the header", text("a", 100.0, 100.0, json!({})), Some("header")),
        ("beside the buttons", text("a", 850.0, 400.0, json!({})), None),
        ("under the buttons", text("a", 850.0, 1100.0, json!({})), Some("buttons")),
        ("comes from there", text("a", 100.0, 900.0, down(800.0, 0.0, 0.0)), None),
        ("goes there and stays", text("a", 100.0, 900.0, down(0.0, 800.0, 0.2)), Some("caption")),
        ("leaves through it", text("a", 100.0, 900.0, down(0.0, 800.0, 3.5)), None),
        ("cannot be seen", text("a", 100.0, 1700.0, json!({ "opacity": 0 })), None),
        (
            "in a group",
            json!({ "id": "g", "kind": "group", "x": 0, "y": 1000, "children": [text("a", 100.0, 700.0, json!({}))] }),
            Some("caption"),
        ),
    ] {
        let dir = TempDir::new();
        film(&dir, (1080, 1920), json!(["tiktok"]), json!([ground, element]), json!({}));
        let all = found(&dir);
        match wanted {
            None => assert_eq!(all, Vec::<Value>::new(), "{name}"),
            Some(what) => {
                assert_eq!(all.len(), 1, "{name}: {all:#?}");
                let message = all[0]["message"].as_str().unwrap();
                assert!(message.contains(what) && message.contains("TikTok") && all[0]["severity"] == "warning", "{name}: {message}");
                assert_eq!((&all[0]["scene"], &all[0]["element"]), (&json!("a"), &json!("a")));
            }
        }
    }
}

#[test]
fn many_captions_and_platforms_are_one_warning() {
    let words: Vec<Value> = (0..80)
        .map(|i| json!([i as f64 * 0.5, i as f64 * 0.5 + 0.4, if i % 4 == 3 { format!("word{i}.") } else { format!("word{i}") }]))
        .collect();
    let captions = |y: f64| json!([{ "id": "captions", "kind": "captions", "x": 100, "y": y, "w": 700, "style": "t", "max_chars": 20 }]);
    for (is_film, y, wanted) in [(true, 1700.0, 1), (false, 1700.0, 1), (true, 1300.0, 0)] {
        let dir = TempDir::new();
        common::ffmpeg(&["-f", "lavfi", "-i", "sine=f=300:d=40:r=48000", dir.join("v.wav").to_str().unwrap()]);
        std::fs::write(dir.join("v.json"), json!(words).to_string()).unwrap();
        let scene = |id: &str| json!({ "id": id, "layout": "main", "length": "voice", "voice": { "src": "v.wav", "timings": "v.json" } });
        let mut more = json!({ "scenes": [scene("a"), scene("b")] });
        if is_film {
            more["elements"] = captions(y);
        } else {
            more["scenes"][0]["elements"] = json!([{ "element": captions(y)[0] }]);
        }
        film(&dir, (1080, 1920), json!(["tiktok", "reels", "shorts"]), json!([]), more);
        let all = found(&dir);
        assert_eq!(all.len(), wanted, "{all:#?}");
        if let Some(one) = all.first() {
            assert!(one["message"].as_str().unwrap().contains("TikTok, Instagram Reels and YouTube Shorts would cover it"), "{one}");
            assert_eq!(one["scene"], if is_film { Value::Null } else { json!("a") });
        }
    }
}

#[test]
fn any_size_of_the_same_shape_and_no_other() {
    for (w, h) in [(2160, 3840), (720, 1280)] {
        let (dir, k) = (TempDir::new(), w as f64 / 1080.0);
        let mut low = text("low", 100.0 * k, 1700.0 * k, json!({}));
        low["w"] = json!(500.0 * k);
        film(&dir, (w, h), json!(["reels-ad"]), json!([low]), json!({}));
        let all = found(&dir);
        assert!(all.len() == 1 && all[0]["code"] == "under-interface", "{all:#?}");
    }
    let dir = TempDir::new();
    film(&dir, (1920, 1080), json!(["reels"]), json!([text("a", 100.0, 1000.0, json!({}))]), json!({}));
    let all = found(&dir);
    assert!(all.len() == 1 && all[0]["code"] == "platform-shape", "{all:#?}");
    film(&dir, (1920, 1080), json!([]), json!([text("a", 100.0, 1000.0, json!({}))]), json!({}));
    assert_eq!(found(&dir), Vec::<Value>::new());
    film(&dir, (1080, 1920), json!(["tiktk"]), json!([]), json!({}));
    let told = app::check(dir.path(), None).unwrap();
    assert!(told["errors"] == 1 && told["findings"][0]["message"].as_str().unwrap().contains("tiktok"), "{told:#}");
}

#[test]
fn a_camera_that_goes_closer_pushes_things_out() {
    let title = text("title", 120.0, 560.0, json!({}));
    let scene = |camera: Value| json!({ "scenes": [{ "id": "a", "layout": "main", "length": 4, "camera": camera }] });
    for (camera, wanted) in [(json!([]), 0), (json!([{ "box": [100, 500, 540, 960], "size": 1, "at": 0.1, "length": 0.2 }]), 1)] {
        let dir = TempDir::new();
        film(&dir, (1080, 1920), json!(["shorts"]), json!([title]), scene(camera));
        assert_eq!(found(&dir).len(), wanted);
    }
}

#[test]
fn a_new_format_puts_everything_where_it_is_free() {
    for platforms in [vec!["tiktok"], vec!["tiktok", "reels", "shorts"], vec!["tiktok-ad"]] {
        let dir = TempDir::new();
        let place = dir.join("film");
        app::create(&place).unwrap();
        // With a caption line and a small thing in a corner, as in most films.
        let captions = json!({ "id": "captions", "kind": "group", "x": 154, "y": 880, "w": 1612, "h": 120, "column": { "align": "center", "justify": "end" },
            "children": [{ "id": "line", "kind": "text", "w": "hug", "style": "body", "content": [{ "text": "What is said" }] }] });
        let badge =
            json!({ "id": "badge", "kind": "text", "x": 1660, "y": 40, "w": 220, "style": "body", "content": [{ "text": "Badge" }] });
        let base = app::get(&place, None).unwrap()["revision"].as_str().unwrap().to_string();
        app::edit(&place, &base, json!([{ "op": "set", "path": "script/elements", "value": [captions, badge] }]), Author::Agent).unwrap();
        let names: Vec<String> = platforms.iter().map(|name| name.to_string()).collect();
        let told = app::add_format(&place, "tall", None, None, &names, Author::Agent).unwrap();
        let codes: Vec<&str> = told["findings"].as_array().unwrap().iter().filter_map(|found| found["code"].as_str()).collect();
        assert!(!codes.contains(&"under-interface") && !codes.contains(&"off-picture"), "{platforms:?}: {told:#}");
        let format = app::get(&place, Some("script/formats")).unwrap()["value"][1].clone();
        assert_eq!(format, json!({ "name": "tall", "w": 1080, "h": 1920, "platforms": platforms }));
        assert!(app::get(&place, Some("template/layouts/recording/elements/recording/h")).unwrap()["value"].is_object());
    }
    let dir = TempDir::new();
    app::create(&dir.join("film")).unwrap();
    let add = |size, names: &[&str]| {
        let names: Vec<String> = names.iter().map(|name| name.to_string()).collect();
        app::add_format(&dir.join("film"), "x", size, None, &names, Author::Agent).unwrap_err().to_string()
    };
    assert!(
        add(None, &["myspace"]).contains("tiktok, reels")
            && add(Some((1080, 1080)), &["reels"]).contains("9:16")
            && add(None, &[]).contains("size")
    );
}

#[test]
fn the_command_line_knows_platforms() {
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_agentframes")).args(args).output().unwrap();
        (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let (_, text) = run(&["platforms"]);
    assert!(text.contains("tiktok-ad") && text.contains("free is x 120 to 780, y 240 to 1260"), "{text}");
    let told: Value = serde_json::from_str(&run(&["platforms", "--json"]).1).unwrap();
    assert_eq!(told["platforms"].as_array().unwrap().len(), 6);
    let dir = TempDir::new();
    let place = dir.join("film");
    app::create(&place).unwrap();
    assert_eq!(run(&["add-format", place.to_str().unwrap(), "tall", "--platform", "tiktok, reels"]).0, Some(0));
    assert_eq!(run(&["add-format", place.to_str().unwrap(), "more"]).0, Some(2));
}

/// A wide film with these elements over it, and a new format for these platforms.
fn grown(dir: &TempDir, languages: &[&str], elements: Value, platforms: &[&str]) -> (Value, Vec<Value>) {
    film(dir, (1920, 1080), json!([]), json!([]), json!({}));
    let mut script: Value = serde_json::from_slice(&std::fs::read(dir.join("script.json")).unwrap()).unwrap();
    script["formats"] = json!([{ "name": "wide", "w": 1920, "h": 1080 }]);
    script["languages"] = json!(languages);
    script["outputs"] = languages.iter().map(|language| format!("{language}-wide")).collect();
    script["elements"] = elements;
    std::fs::write(dir.join("script.json"), script.to_string()).unwrap();
    let template = std::fs::read_to_string(dir.join("template.json")).unwrap().replace("\"tall\"", "\"wide\"");
    std::fs::write(dir.join("template.json"), template).unwrap();
    let size = platforms.is_empty().then_some((1080, 1920));
    let told =
        app::add_format(dir.path(), "tall", size, None, &platforms.iter().map(|name| name.to_string()).collect::<Vec<_>>(), Author::Agent)
            .unwrap();
    assert_eq!(told["errors"].as_u64().unwrap_or(0), 0, "{told:#}");
    (app::get(dir.path(), Some("script/elements")).unwrap()["value"].clone(), told["findings"].as_array().unwrap().clone())
}

#[test]
fn places_that_differ_by_language_have_one_in_the_new_format_too() {
    let dir = TempDir::new();
    let all = json!([
        text("a", 0.0, 100.0, json!({ "x": { "*": 300, "en": 140 } })),
        text("b", 0.0, 300.0, json!({ "x": { "en+wide": 900, "pl+wide": 1400 } })),
        text("c", 100.0, 500.0, json!({ "opacity": { "wide": 0.5 } })),
    ]);
    let (made, _) = grown(&dir, &["en", "pl"], all, &[]);
    let x = &made[0]["x"];
    assert!(x["tall"].is_number() && x["en+tall"].is_number() && x["tall"] != x["en+tall"] && x["en"] == 140, "{x}");
    let x = &made[1]["x"];
    assert!(x["en+tall"].is_number() && x["pl+tall"].is_number() && x.get("tall").is_none(), "{x}");
    assert_eq!(made[2]["opacity"], json!({ "wide": 0.5, "tall": 0.5 }));
}

#[test]
fn what_has_no_size_is_no_background() {
    let dir = TempDir::new();
    let inside = |id: &str| json!([text(id, 100.0, 850.0, json!({ "w": 900 }))]);
    let all = json!([
        text("long", 100.0, 600.0, json!({ "w": "fill", "content": [{ "text": "Words up to the very edge" }] })),
        { "id": "pill", "kind": "group", "x": 100, "y": 850, "w": "hug", "h": "hug", "column": {}, "children": [text("p", 0.0, 0.0, json!({}))] },
        { "id": "all", "kind": "group", "w": "fill", "h": "fill", "children": inside("deep") },
    ]);
    let (made, found) = grown(&dir, &["en"], all, &["reels"]);
    assert!(!found.iter().any(|one| one["code"] == "under-interface"), "{found:#?}\n{made:#}");
    assert!(made[0]["w"]["*"] == "fill" && made[0]["w"]["tall"].is_number(), "{made:#}");
    assert!(made[2].get("x").is_none() && made[2]["w"] == "fill", "a background stays one: {made:#}");
}

#[test]
fn what_stood_clear_for_one_app_is_not_made_narrow_again() {
    let dir = TempDir::new();
    let place = dir.join("film");
    app::create(&place).unwrap();
    let add =
        |name: &str, app_: &str, from: Option<&str>| app::add_format(&place, name, None, from, &[app_.to_string()], Author::Agent).unwrap();
    add("tall", "reels", None);
    let told = add("tall2", "reels", Some("tall"));
    assert!(!told["findings"].to_string().contains("under-interface"));
    let template = app::get(&place, Some("template/layouts")).unwrap()["value"].clone();
    fn same(value: &Value) {
        if let Some(tall) = value.get("tall").and_then(Value::as_f64) {
            // Nothing is written where it would say the same.
            let other = value["tall2"].as_f64().unwrap_or(tall);
            assert!((tall - other).abs() < 2.0, "{value}");
        }
        value.as_object().into_iter().flat_map(|map| map.values()).chain(value.as_array().into_iter().flatten()).for_each(same);
    }
    same(&template);
}

#[test]
fn a_change_in_a_scene_lies_where_its_element_does() {
    let dir = TempDir::new();
    let place = dir.join("film");
    app::create(&place).unwrap();
    let base = app::get(&place, None).unwrap()["revision"].as_str().unwrap().to_string();
    let layout = app::get(&place, Some("template/layouts/title/elements")).unwrap()["value"].clone();
    let own = layout.as_array().unwrap().iter().find(|own| own["kind"] != "rect" && own["y"].is_number()).unwrap();
    let change =
        json!([{ "op": "set", "path": "script/scenes/opening/overrides", "value": { own["id"].as_str().unwrap(): { "y": own["y"] } } }]);
    app::edit(&place, &base, change, Author::Agent).unwrap();
    app::add_format(&place, "tall", None, None, &["reels".into()], Author::Agent).unwrap();
    let id = own["id"].as_str().unwrap();
    let read = |path: String| app::get(&place, Some(&path)).unwrap()["value"].clone();
    assert_eq!(read(format!("script/scenes/opening/overrides/{id}/y")), read(format!("template/layouts/title/elements/{id}/y")));
}

#[test]
fn an_element_over_a_cut_is_judged_in_the_middle_of_its_own_time() {
    let dir = TempDir::new();
    let scenes = json!([{ "id": "a", "layout": "main", "length": 4 }, { "id": "b", "layout": "main", "length": 4 }]);
    let slide = json!([{ "id": "in", "at": 0, "tracks": { "y": [[0, 800], [0.5, 0]] } }]);
    let over = text("t", 200.0, 1000.0, json!({ "from": 3.8, "to": 8, "motion": slide }));
    film(&dir, (1080, 1920), json!(["reels"]), json!([]), json!({ "scenes": scenes, "elements": [over] }));
    assert_eq!(found(&dir), Vec::<Value>::new());
    let under = text("t", 200.0, 1800.0, json!({ "from": 3.8, "to": 8 }));
    film(&dir, (1080, 1920), json!(["reels"]), json!([]), json!({ "scenes": scenes, "elements": [under] }));
    assert_eq!(found(&dir).len(), 1);
}
