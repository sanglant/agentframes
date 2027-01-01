//! Templates: whole films from which others begin.
mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use agentframes::app;
use agentframes::project::history::Author;
use common::{ffmpeg, TempDir};
use serde_json::{json, Value};

static HOME: LazyLock<PathBuf> = LazyLock::new(|| {
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("templates {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::env::set_var("AGENTFRAMES_HOME", &home);
    home
});

fn value(film: &Path, path: &str) -> Value {
    app::get(film, Some(path)).unwrap()["value"].clone()
}

fn edit(film: &Path, ops: Value) {
    let base = app::get(film, None).unwrap()["revision"].as_str().unwrap().to_string();
    let told = app::edit(film, &base, ops, Author::Agent).unwrap_or_else(|e| panic!("{e:#}"));
    assert!(told["findings"].as_array().unwrap().iter().all(|found| found["severity"] == "warning"), "{told:#}");
}

fn sound(file: &Path) {
    ffmpeg(&["-f", "lavfi", "-i", "sine=440:d=2", file.to_str().unwrap()]);
}

/// A film of a brand: a logo over everything, music, and things that belong only to this one film.
fn branded(dir: &TempDir) -> PathBuf {
    let _ = &*HOME;
    let film = dir.join("first");
    app::create(&film).unwrap();
    ffmpeg(&["-f", "lavfi", "-i", "color=red:s=64x64", "-frames:v", "1", film.join("assets/logo.png").to_str().unwrap()]);
    std::fs::write(film.join("assets/logo.png.md"), "The logo.\n").unwrap();
    ffmpeg(&["-f", "lavfi", "-i", "testsrc=s=320x180:r=30:d=2", "-pix_fmt", "yuv420p", film.join("assets/clip.mp4").to_str().unwrap()]);
    for name in ["music.wav", "hit.wav", "voice.wav", "unused.wav"] {
        sound(&film.join("assets").join(name));
    }
    edit(
        &film,
        json!([
            { "op": "set", "path": "template/tokens/colors/paper", "value": "#101418" },
            { "op": "set", "path": "script/brief", "value": "Only about the launch in May" },
            { "op": "set", "path": "script/markers", "value": [{ "at": 2 }] },
            { "op": "set", "path": "script/elements", "value": [
                { "id": "logo", "kind": "image", "src": "assets/logo.png", "x": 1800, "y": 40, "w": 64, "h": 64 },
                { "id": "badge", "kind": "text", "content": [{ "text": "May" }], "style": "body", "x": 100, "y": 100, "w": 300, "from": 4, "to": 6 }] },
            { "op": "set", "path": "script/audio", "value": [
                { "id": "music", "src": "assets/music.wav", "role": "music", "loop": true },
                { "id": "hit", "src": "assets/hit.wav", "role": "effect", "at": 8.5 },
                { "id": "end", "src": "assets/hit.wav", "role": "effect", "at": { "scene": "closing", "offset": 0.1 } }] },
            { "op": "insert", "path": "script/scenes", "value": { "id": "shown", "layout": "recording", "length": 1, "clips": [{ "id": "c", "slot": "recording", "src": "assets/clip.mp4" }] } },
            { "op": "set", "path": "script/scenes/opening/voice", "value": { "src": "assets/voice.wav", "text": "Welcome to the launch" } }
        ]),
    );
    film
}

#[test]
fn a_film_begins_from_a_template() {
    let dir = TempDir::new();
    let film = branded(&dir);
    let saved = app::save_template(&film, "Brand", Some("For product news"), &[], false).unwrap();
    assert_eq!(saved["scenes"], json!(["opening", "points", "shown"]), "one scene shows how each layout is filled");
    // Without the film it came from.
    std::fs::remove_dir_all(&film).unwrap();

    let all = app::templates();
    let own = all["templates"].as_array().unwrap().iter().find(|one| one["name"] == "Brand").unwrap().clone();
    assert_eq!((&own["about"], &own["layouts"]), (&json!("For product news"), &json!(["title", "list", "recording", "blank"])));
    assert_eq!(own["formats"], json!(["wide 1920x1080"]));

    let new = dir.join("second");
    let told = app::create_from(&new, Some("Brand")).unwrap();
    assert_eq!((&told["errors"], &told["scenes"][1]["id"]), (&json!(0), &json!("points")), "{told:#}");
    assert_eq!(value(&new, "template/tokens/colors/paper"), "#101418");
    assert_eq!(value(&new, "script/elements/logo/src"), "assets/logo.png");
    assert!(new.join("assets/logo.png").is_file() && new.join("assets/logo.png.md").is_file() && new.join("assets/music.wav").is_file());

    // What belonged to the first film stayed there.
    let script: Value = serde_json::from_slice(&std::fs::read(new.join("script.json")).unwrap()).unwrap();
    assert!(script.get("brief").is_none() && script.get("markers").is_none(), "{script:#}");
    assert_eq!(script["elements"].as_array().unwrap().len(), 1);
    assert_eq!(script["audio"].as_array().unwrap().len(), 1);
    assert_eq!(script["scenes"][0]["voice"], json!({ "text": "Welcome to the launch" }));
    assert!(script["scenes"][2].get("clips").is_none());
    for name in ["voice.wav", "hit.wav", "unused.wav", "clip.mp4"] {
        assert!(!new.join("assets").join(name).exists(), "{name}");
    }
    // A change of the new film leaves the template as it is.
    edit(&new, json!([{ "op": "set", "path": "template/tokens/colors/paper", "value": "#ffffff" }]));
    app::create_from(&dir.join("third"), Some("Brand")).unwrap();
    assert_eq!(value(&dir.join("third"), "template/tokens/colors/paper"), "#101418");
}

#[test]
fn chosen_scenes_are_kept_with_their_sounds() {
    let dir = TempDir::new();
    let film = branded(&dir);
    app::save_template(&film, "Frame", None, &["opening".into(), "shown".into(), "closing".into()], false).unwrap();
    let new = dir.join("new");
    app::create_from(&new, Some("Frame")).unwrap();
    let script: Value = serde_json::from_slice(&std::fs::read(new.join("script.json")).unwrap()).unwrap();
    let ids = |list: &str| script[list].as_array().unwrap().iter().map(|one| one["id"].as_str().unwrap()).collect::<Vec<_>>();
    assert_eq!((ids("scenes"), ids("audio")), (vec!["opening", "closing", "shown"], vec!["music", "end"]));
    assert!(new.join("assets/clip.mp4").is_file(), "an intro that was asked for keeps its recording");
    // The editor replaces without naming scenes, and the choice stays.
    let told = app::save_template(&film, "Frame", None, &[], true).unwrap();
    assert_eq!(told["scenes"], json!(["opening", "closing", "shown"]));
    assert!(HOME.join("templates/Frame/assets/clip.mp4").is_file());
    let wrong = app::save_template(&film, "Other", None, &["nowhere".into()], false).unwrap_err().to_string();
    assert!(wrong.contains("nowhere") && wrong.contains("opening"), "{wrong}");
}

#[test]
fn what_is_there_is_not_lost() {
    let dir = TempDir::new();
    let film = branded(&dir);
    app::save_template(&film, "Twice", Some("For two"), &[], false).unwrap();
    let place = HOME.join("templates/Twice");
    std::fs::create_dir_all(place.join("out")).unwrap();
    std::fs::write(place.join("out/en-wide.mp4"), "an export").unwrap();
    std::fs::write(place.join("assets/logo.png"), "changed by hand").unwrap();
    assert!(app::save_template(&film, "Twice", None, &[], false).unwrap_err().to_string().contains("already"));
    edit(&film, json!([{ "op": "set", "path": "template/tokens/colors/paper", "value": "#00ff00" }]));
    // Written with other letters it is still the same one.
    let told = app::save_template(&film, "twice", None, &[], true).unwrap();
    assert_eq!(told["name"], "Twice");
    let before = Path::new(told["before"].as_str().unwrap());
    assert_eq!(std::fs::read(before.join("out/en-wide.mp4")).unwrap(), b"an export");
    assert_eq!(std::fs::read(before.join("assets/logo.png")).unwrap(), b"changed by hand");
    let again = app::save_template(&film, "Twice", None, &[], true).unwrap();
    assert!(again["before"] != told["before"] && before.join("script.json").is_file());
    // A template that is open as a film is changed by every edit.
    assert!(app::save_template(&place, "Twice", None, &[], true).unwrap_err().to_string().contains("already"));
    assert_eq!(std::fs::read(place.join("about.md")).unwrap(), b"For two\n");
    let new = dir.join("new");
    app::create_from(&new, Some("Twice")).unwrap();
    assert_eq!(value(&new, "template/tokens/colors/paper"), "#00ff00");

    // A film with errors makes no template, and the one that is there stays.
    std::fs::remove_file(film.join("assets/logo.png")).unwrap();
    assert!(app::save_template(&film, "Twice", None, &[], true).is_err());
    app::create_from(&dir.join("again"), Some("Twice")).unwrap();

    for name in ["", "../up", "a/b", ".hidden", "nul"] {
        assert!(app::save_template(&film, name, None, &[], false).is_err(), "{name}");
        assert!(app::create_from(&dir.join("bad"), Some(name)).is_err(), "{name}");
    }
    let unknown = app::create_from(&dir.join("bad"), Some("Nothing")).unwrap_err().to_string();
    assert!(unknown.contains("Twice") && !dir.join("bad").exists(), "{unknown}");
    // Another file of the same name in the folder is somebody's own.
    let full = dir.join("full");
    std::fs::create_dir_all(full.join("assets")).unwrap();
    std::fs::write(full.join("assets/logo.png"), "mine").unwrap();
    assert!(app::begin(&full, Some("Twice")).unwrap_err().to_string().contains("logo.png"));
    assert!(std::fs::read(full.join("assets/logo.png")).unwrap() == b"mine" && !full.join("script.json").exists());
}

#[test]
fn what_is_left_out_is_told() {
    let dir = TempDir::new();
    let film = branded(&dir);
    std::fs::write(film.join("config.json"), "{}").unwrap();
    edit(
        &film,
        json!([
            { "op": "insert", "path": "script/audio", "value": { "id": "later", "src": "assets/music.wav", "role": "music", "at": 4 } },
            { "op": "set", "path": "script/scenes/opening/fields/title", "value": "config.json" },
            { "op": "set", "path": "script/scenes/shown/elements", "value": [
                { "element": { "id": "sign", "kind": "text", "content": [{ "text": "Open" }], "style": "body", "w": "hug",
                  "pin": { "clip": "c", "corners": [[0.3, 0.3], [0.6, 0.3], [0.6, 0.6], [0.3, 0.6]], "at": 0.2 } } },
                { "after": "sign", "element": { "id": "plain", "kind": "text", "content": [{ "text": "Stays" }], "style": "body", "x": 10, "y": 10, "w": 300 } }] }
        ]),
    );
    let told = app::save_template(&film, "Left", None, &[], false).unwrap();
    assert_eq!(told["left_out"], json!({ "elements": ["badge", "shown/sign"], "audio": ["hit", "end", "later"] }), "{told:#}");
    let new = dir.join("new");
    app::create_from(&new, Some("Left")).unwrap();
    assert_eq!(value(&new, "script/scenes/shown/elements").as_array().unwrap().len(), 1);
    assert!(!new.join("config.json").exists(), "a text is no file");
    assert!(new.join("assets/Jost-OFL.txt").is_file(), "a font keeps its license");
}

#[test]
fn a_file_outside_of_the_film_is_told() {
    let dir = TempDir::new();
    let film = branded(&dir);
    std::fs::copy(film.join("assets/logo.png"), dir.join("shared.png")).unwrap();
    edit(&film, json!([{ "op": "set", "path": "script/elements/logo/src", "value": "../shared.png" }]));
    let told = app::save_template(&film, "Outside", None, &[], false).unwrap_err().to_string();
    assert!(told.contains("../shared.png") && told.contains("import"), "{told}");
}

#[test]
fn templates_over_the_command_line() {
    let dir = TempDir::new();
    let film = branded(&dir);
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_agentframes")).args(args).env("AGENTFRAMES_HOME", &*HOME).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    let (film, new) = (film.to_str().unwrap(), dir.join("new"));
    run(&["save-template", film, "Line", "--about", "From the shell", "--scenes", "opening,closing"]);
    assert!(run(&["templates"]).contains("From the shell"));
    run(&["new", new.to_str().unwrap(), "--template", "Line"]);
    assert_eq!(value(&new, "script/scenes/closing/layout"), "title");
    // A film that is there cannot begin from a template any more.
    let mut again = Command::new(env!("CARGO_BIN_EXE_agentframes"));
    again.arg(&new).args(["--template", "Line"]).env("AGENTFRAMES_HOME", &*HOME).env("AGENTFRAMES_NO_BROWSER", "1");
    let out = again.output().unwrap();
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("already"));
}
