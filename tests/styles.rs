//! Styles: kept from one film, tried and used in another.
mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use agentframes::app;
use agentframes::project::history::Author;
use common::{pixel, TempDir};
use serde_json::{json, Value};

static HOME: LazyLock<PathBuf> = LazyLock::new(|| {
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("styles {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::env::set_var("AGENTFRAMES_HOME", &home);
    home
});

fn film(dir: &TempDir, name: &str) -> PathBuf {
    let _ = &*HOME;
    let film = dir.join(name);
    app::create(&film).unwrap();
    film
}

fn edit(film: &Path, ops: Value) {
    let base = app::get(film, None).unwrap()["revision"].as_str().unwrap().to_string();
    let told = app::edit(film, &base, ops, Author::Editor).unwrap();
    assert!(told["findings"].as_array().unwrap().iter().all(|found| found["severity"] == "warning"), "{told:#}");
}

fn value(film: &Path, path: &str) -> Value {
    app::get(film, Some(path)).unwrap()["value"].clone()
}

/// A film in two languages and formats with a look of its own.
fn dark(dir: &TempDir) -> PathBuf {
    let film = film(dir, "one");
    app::add_language(&film, "pl", None, Author::Editor).unwrap();
    app::add_format(&film, "tall", Some((1080, 1920)), None, &[], Author::Editor).unwrap();
    std::fs::rename(film.join("assets/Jost.ttf"), film.join("assets/Brand.ttf")).unwrap();
    edit(
        &film,
        json!([
            { "op": "set", "path": "template/tokens/fonts", "value": { "bold": { "src": "assets/Brand.ttf", "wght": 800 }, "regular": "assets/Brand.ttf" } },
            { "op": "set", "path": "template/tokens/colors/paper", "value": "#101418" },
            { "op": "set", "path": "template/tokens/colors/ink", "value": { "wide": "#f0f0f0", "tall": "#ffffff" } },
            { "op": "set", "path": "template/tokens/colors/extra", "value": "#ff8800" },
            { "op": "set", "path": "template/tokens/text/title/size", "value": { "wide": 90, "tall": 70 } },
            { "op": "set", "path": "template/rules", "value": { "max_shot": 7 } },
            { "op": "set", "path": "script/look", "value": "warm" },
            { "op": "set", "path": "script/master", "value": { "lufs": -12, "tone": "deep" } },
            { "op": "set", "path": "script/sound", "value": { "music": { "tone": "warm" } } },
        ]),
    );
    film
}

#[test]
fn a_style_goes_from_one_film_to_another() {
    let dir = TempDir::new();
    let one = dark(&dir);
    app::save_style(&one, "Dark", Some("pl-tall"), Some("For evenings"), false).unwrap();
    assert!(app::save_style(&one, "Dark", None, None, false).unwrap_err().to_string().contains("already"));
    // Without the first film, which had the font.
    std::fs::remove_dir_all(&one).unwrap();
    let kept: Value = serde_json::from_slice(&std::fs::read(HOME.join("styles/Dark.json")).unwrap()).unwrap();
    assert_eq!((&kept["tokens"]["colors"]["ink"], &kept["tokens"]["text"]["title"]["size"]), (&json!("#ffffff"), &json!(70)));
    assert_eq!(kept["tokens"]["fonts"]["bold"], json!({ "src": "user:fonts/Brand.ttf", "wght": 800 }));
    assert!(!kept.to_string().contains("languages") && !kept.to_string().contains(dir.path().to_str().unwrap()));

    let two = film(&dir, "two");
    edit(&two, json!([{ "op": "set", "path": "template/tokens/colors/own", "value": "#123456" }]));
    let before = app::get(&two, None).unwrap()["revision"].clone();
    let list = app::styles();
    let own = list["styles"].as_array().unwrap().iter().find(|style| style["name"] == "Dark").unwrap();
    assert_eq!((&own["about"], &own["colors"]["paper"], &own["sound"]), (&json!("For evenings"), &json!("#101418"), &json!(true)));

    // Tried, it changes nothing, not even files.
    let tried = app::try_style(&two, "Dark").unwrap()["ops"].clone();
    let picture = app::draft(&two, None, 1.0, 320, None, false, tried).unwrap();
    std::fs::write(dir.join("tried.jpg"), picture).unwrap();
    assert!(pixel(&dir.join("tried.jpg"), 5, 5)[0] < 40);
    assert!(app::get(&two, None).unwrap()["revision"] == before && !two.join("assets/Brand.ttf").exists());

    let told = app::apply_style(&two, "Dark", Author::Editor).unwrap();
    assert!(told["findings"].as_array().unwrap().iter().all(|found| found["severity"] == "warning"), "{told:#}");
    assert_eq!(value(&two, "template/tokens/fonts/bold/src"), "assets/Brand.ttf");
    assert!(two.join("assets/Brand.ttf").is_file());
    assert_eq!(
        (value(&two, "template/tokens/colors/paper"), value(&two, "template/tokens/colors/own")),
        (json!("#101418"), json!("#123456"))
    );
    assert_eq!(
        (value(&two, "script/look"), value(&two, "script/master/lufs"), value(&two, "template/rules/max_shot")),
        (json!("warm"), json!(-12), json!(7))
    );
    assert_eq!(value(&two, "script/outputs"), json!(["en-wide"]));
    assert_eq!(app::try_style(&two, "Dark").unwrap()["ops"], json!([]), "the page sees that it is in use");
    let told_again = app::apply_style(&two, "Dark", Author::Editor).unwrap_err().to_string();
    assert!(told_again.contains("already"), "{told_again}");
    let shot = app::frames(&two, None, &[1.0], &dir.join("frames")).unwrap();
    assert!(pixel(Path::new(shot["frames"][0]["file"].as_str().unwrap()), 5, 5)[0] < 30);
    app::undo(&two, told["seq"].as_u64().unwrap(), Author::Editor).unwrap();
    assert_eq!(app::get(&two, None).unwrap()["revision"], before);
}

#[test]
fn what_is_no_style_is_told() {
    let dir = TempDir::new();
    let film = film(&dir, "film");
    for name in ["", " ", "a/b", "nul", "x:y", ".hidden", "what?"] {
        assert!(app::save_style(&film, name, None, None, true).is_err(), "{name:?}");
    }
    std::fs::create_dir_all(HOME.join("styles")).unwrap();
    let write = |name: &str, text: &str| std::fs::write(HOME.join(format!("styles/{name}.json")), text).unwrap();
    write("torn", "{ \"about\"");
    write("strange", r#"{ "scenes": [] }"#);
    write("wrong", r#"{ "tokens": { "text": { "title": { "size": "large" } } } }"#);
    write("lost", r#"{ "tokens": { "fonts": { "bold": "user:fonts/gone.ttf" } } }"#);
    // As somebody writes it on Windows.
    write("plain", "\u{feff}{\r\n  \"look\": \"mono\"\r\n}\r\n");
    let list = app::styles()["styles"].clone();
    let of = |name: &str| list.as_array().unwrap().iter().find(|style| style["name"] == name).unwrap().clone();
    assert!(
        of("torn")["trouble"].is_string()
            && of("strange")["trouble"].as_str().unwrap().contains("scenes")
            && of("plain")["trouble"].is_null()
    );
    let before = app::get(&film, None).unwrap()["revision"].clone();
    for name in ["torn", "strange", "wrong", "lost", "nobody"] {
        assert!(app::apply_style(&film, name, Author::Agent).is_err(), "{name}");
    }
    assert_eq!(app::get(&film, None).unwrap()["revision"], before);
    app::apply_style(&film, "plain", Author::Agent).unwrap();
    assert_eq!(value(&film, "script/look"), "mono");
}

#[test]
fn styles_over_the_command_line() {
    let dir = TempDir::new();
    let film = film(&dir, "film");
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_agentframes")).args(args).env("AGENTFRAMES_HOME", &*HOME).output().unwrap();
        (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let place = film.to_str().unwrap();
    assert_eq!(run(&["save-style", place, "Zażółć 1", "--about", "Bright"]).0, Some(0));
    assert_eq!(run(&["save-style", place, "Zażółć 1"]).0, Some(1));
    assert_eq!(run(&["save-style", place, "Zażółć 1", "--replace", "--about", "Brighter"]).0, Some(0));
    assert!(run(&["styles"]).1.contains("Zażółć 1: Brighter"));
    edit(&film, json!([{ "op": "set", "path": "template/tokens/colors/paper", "value": "#000000" }]));
    assert_eq!(run(&["apply-style", place, "Zażółć 1"]).0, Some(0));
    assert_eq!(value(&film, "template/tokens/colors/paper"), "#f6f7f9");
}

#[test]
fn a_style_leaves_the_film_whole() {
    let dir = TempDir::new();
    let (one, two) = (film(&dir, "first"), film(&dir, "second"));
    let preset = json!({ "params": { "dist": 30 }, "tracks": { "y": [[0, "$dist"], [0.5, 0]] } });
    let used = value(&one, "template").to_string().contains("\"with\"");
    assert!(!used, "the starter film gives its presets nothing, so they can change");
    edit(&one, json!([{ "op": "set", "path": "template/presets/rise", "value": preset }]));
    app::save_style(&one, "Whole", None, None, false).unwrap();
    app::add_format(&two, "tall", Some((1080, 1920)), None, &[], Author::Editor).unwrap();
    let motion = json!([{ "id": "own", "preset": "rise", "at": 0, "with": { "from": 100 } }]);
    let element = json!({ "id": "x", "kind": "rect", "x": 0, "y": 0, "w": 10, "h": 10, "fill": "#ffffff", "motion": motion });
    edit(
        &two,
        json!([
            { "op": "set", "path": "script/elements", "value": [element] },
            { "op": "set", "path": "template/tokens/text/title/size", "value": { "wide": 60, "tall": 40 } },
        ]),
    );
    let told = app::apply_style(&two, "Whole", Author::Editor).unwrap();
    assert!(told["errors"].as_u64().unwrap_or(0) == 0, "{told:#}");
    assert!(value(&two, "template/presets/rise/params").get("from").is_some());
    let usual = value(&one, "template/tokens/text/title/size").as_f64().unwrap();
    assert_eq!(value(&two, "template/tokens/text/title/size"), json!({ "wide": usual, "tall": usual * 40.0 / 60.0 }));
    assert_eq!(app::try_style(&two, "Whole").unwrap()["ops"], json!([]));
}
