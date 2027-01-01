//! Files of the person that no film holds, what is written about files, and what an agent suggests of them.
mod common;

use std::path::Path;
use std::process::Command;
use std::sync::LazyLock;

use agentframes::app;
use agentframes::project::history::Author;
use common::{ffmpeg, pixel, stand_in, TempDir};
use serde_json::{json, Value};

/// A folder for all tests of this file: the library is found by a variable, which a process has only once.
static HOME: LazyLock<String> = LazyLock::new(|| {
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("Biblioteka d'Ą {}", std::process::id()));
    std::fs::create_dir_all(home.join("assets/hits")).unwrap();
    std::env::set_var("AGENTFRAMES_HOME", &home);
    for (name, color) in [("red", "red"), ("blue", "blue")] {
        ffmpeg(&[
            "-f",
            "lavfi",
            "-i",
            &format!("color={color}:s=64x64"),
            "-frames:v",
            "1",
            home.join(format!("assets/{name}.png")).to_str().unwrap(),
        ]);
    }
    // Loudest at 0.3 s.
    let swell = "aevalsrc='0.8*sin(2*PI*500*t)*exp(-pow((t-0.3)/0.03\\,2))':d=0.8:s=48000";
    ffmpeg(&["-f", "lavfi", "-i", swell, home.join("assets/hits/Whoosh Big.wav").to_str().unwrap()]);
    let font = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fonts/Jost-VariableFont_wght.ttf");
    std::fs::copy(font, home.join("assets/Own.ttf")).unwrap();
    home.to_str().unwrap().into()
});
const WHOOSH: &str = "user:hits/Whoosh Big.wav";

fn library(name: &str) -> std::path::PathBuf {
    Path::new(&*HOME).join("assets").join(name)
}

fn film(dir: &TempDir, script: Value, elements: Value) {
    let _ = &*HOME;
    let mut all = json!({ "fps": 30, "languages": ["en"], "outputs": ["en-wide"], "formats": [{ "name": "wide", "w": 320, "h": 180 }] });
    all.as_object_mut().unwrap().extend(script.as_object().unwrap().clone());
    let template = json!({ "tokens": {}, "layouts": { "main": { "formats": ["wide"], "elements": elements } } });
    std::fs::write(dir.join("script.json"), all.to_string()).unwrap();
    std::fs::write(dir.join("template.json"), template.to_string()).unwrap();
}

fn scene(more: Value) -> Value {
    let mut scene = json!({ "id": "a", "layout": "main", "length": 1 });
    scene.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    scene
}

fn picture(more: Value) -> Value {
    let mut picture = json!({ "id": "pic", "kind": "image", "x": 0, "y": 0, "w": 320, "h": 180 });
    picture.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    picture
}

fn middle(dir: &TempDir) -> [u8; 3] {
    let told = app::frames(dir.path(), None, &[0.5], &dir.join("frames")).unwrap();
    pixel(Path::new(told["frames"][0]["file"].as_str().unwrap()), 160, 90)
}

/// Everything that lies in the folder of a film.
fn files(folder: &Path) -> Vec<String> {
    let inside = |entry: std::fs::DirEntry| {
        let own = entry.file_name().to_string_lossy().into_owned();
        if entry.path().is_dir() { files(&entry.path()) } else { vec![] }.into_iter().chain([own]).collect::<Vec<_>>()
    };
    std::fs::read_dir(folder).unwrap().flatten().flat_map(inside).collect()
}

/// The folder of the library must not be in an answer: another computer has another one.
#[track_caller]
fn names_no_folder(told: &Value) {
    let text = told.to_string().replace("\\\\", "/");
    assert!(!text.contains("Biblioteka"), "{told:#}");
}

#[test]
fn every_way_to_name_a_file_leads_to_the_library() {
    let red = |found: [u8; 3]| found[0] > 200 && found[1] < 60 && found[2] < 60;
    let repeat = |item: Value| json!([{ "id": "all", "kind": "repeat", "items": item, "x": 0, "y": 0, "w": 320, "h": 180, "column": {}, "item": picture(json!({ "field": "file" })) }]);
    let states = json!({ "current": { "pic": { "src": "user:red.png" } } });
    let mut by_state = repeat(json!("scenes"));
    (by_state[0]["states"], by_state[0]["item"]) = (states, picture(json!({ "src": "user:blue.png" })));
    for (name, more, elements) in [
        ("src", json!({}), json!([picture(json!({ "src": "user:red.png" }))])),
        ("field", json!({ "fields": { "file": "user:red.png" } }), json!([picture(json!({ "field": "file" }))])),
        ("row", json!({ "fields": { "rows": [{ "file": "user:red.png" }] } }), repeat(json!({ "field": "rows" }))),
        ("override", json!({ "overrides": { "pic": { "src": "user:red.png" } } }), json!([picture(json!({ "src": "user:blue.png" }))])),
        ("state", json!({}), by_state),
        ("element", json!({ "elements": [{ "element": picture(json!({ "src": "user:red.png" })) }] }), json!([])),
    ] {
        let dir = TempDir::new();
        film(&dir, json!({ "scenes": [scene(more)] }), elements);
        let told = app::check(dir.path(), None).unwrap();
        assert_eq!(told["errors"], 0, "{name}: {told:#}");
        let found = middle(&dir);
        assert!(red(found), "{name}: {found:?}");
        let boxes = app::boxes(dir.path(), None, 0.5).unwrap();
        names_no_folder(&boxes);
        let one = boxes["elements"].as_array().unwrap().iter().find(|one| one["kind"] == "image").unwrap();
        assert_eq!(one["src"], "user:red.png", "{name}");
    }
}

#[test]
fn clips_sounds_voices_and_fonts_from_the_library() {
    let _ = &*HOME;
    let clip = ["-f", "lavfi", "-i", "color=lime:s=320x180:r=30:d=5", "-f", "lavfi", "-i", "sine=f=300:d=5:r=48000", "-pix_fmt", "yuv420p"];
    let tags = ["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"];
    ffmpeg(&[&clip[..], &tags[..], &[library("clip one.mp4").to_str().unwrap()]].concat());
    ffmpeg(&["-f", "lavfi", "-i", "sine=f=300:d=1:r=48000", library("voice.wav").to_str().unwrap()]);
    std::fs::write(library("voice.json"), r#"[[0.1, 0.9, "Hello"]]"#).unwrap();
    let dir = TempDir::new();
    let clips = json!([{ "id": "c", "slot": "screen", "src": "user:clip one.mp4", "sound": 0 }]);
    let voice = json!({ "src": "user:voice.wav", "timings": "user:voice.json" });
    let text = json!({ "id": "text", "kind": "text", "x": 0, "y": 0, "w": 300, "style": "t", "content": [{ "text": "Hi" }] });
    let slot = json!({ "id": "screen", "kind": "clip", "x": 0, "y": 0, "w": 320, "h": 180 });
    let audio = json!([{ "id": "w", "src": WHOOSH, "role": "effect", "at": 0.2 }]);
    film(
        &dir,
        json!({ "scenes": [scene(json!({ "length": "voice", "clips": clips, "voice": voice }))], "audio": audio }),
        json!([slot, text]),
    );
    let mut template: Value = serde_json::from_slice(&std::fs::read(dir.join("template.json")).unwrap()).unwrap();
    template["tokens"] = json!({ "fonts": { "own": { "src": "user:Own.ttf", "wght": 700 } }, "text": { "t": { "font": "own", "size": 20, "color": "#000000" } } });
    std::fs::write(dir.join("template.json"), template.to_string()).unwrap();

    let told = app::check(dir.path(), None).unwrap();
    assert_eq!(told["errors"], 0, "{told:#}");
    let seen = app::timeline(dir.path(), None).unwrap();
    names_no_folder(&seen);
    let of = |value: &Value| value["src"].as_str().unwrap().to_string();
    assert_eq!(
        [of(&seen["scenes"][0]["clips"][0]), of(&seen["scenes"][0]["voice"]), of(&seen["audio"][0])],
        ["user:clip one.mp4", "user:voice.wav", WHOOSH]
    );
    assert_eq!(seen["seconds"], 2.2);
    assert!(!app::font(dir.path(), "own").unwrap().is_empty() && !app::font(dir.path(), "user:Own.ttf").unwrap().is_empty());
    let found = middle(&dir);
    assert!(found[1] > 200 && found[0] < 60, "{found:?}");
    let how = agentframes::project::film::Export { encoder: "x264-quick".into(), ..Default::default() };
    names_no_folder(&app::render(dir.path(), None, None, &how, &|_| ()).unwrap());

    // A longer one under the same name, without any change of the film.
    ffmpeg(&["-f", "lavfi", "-i", "sine=f=300:d=3:r=48000", library("voice.wav").to_str().unwrap()]);
    assert_eq!(app::timeline(dir.path(), None).unwrap()["seconds"], 4.2);
    for name in files(dir.path()) {
        assert!(!name.contains(':'), "{name}");
    }
    let film = std::fs::read_to_string(dir.join("script.json")).unwrap();
    assert!(film.contains(WHOOSH) && !film.contains("Biblioteka"));
}

#[test]
fn what_is_missing_or_wrong_is_told() {
    let dir = TempDir::new();
    let audio = |src: &str, role: &str| json!({ "scenes": [scene(json!({}))], "audio": [{ "id": "w", "src": src, "role": role }] });
    let only = |dir: &TempDir| {
        let told = app::check(dir.path(), None).unwrap();
        assert_eq!(told["findings"].as_array().unwrap().len(), 1, "{told:#}");
        told["findings"][0].clone()
    };
    // A film without its bought effects still renders; without its music it does not.
    for (role, severity) in [("effect", "warning"), ("music", "error")] {
        film(&dir, audio("user:gone.wav", role), json!([]));
        let found = only(&dir);
        assert_eq!((&found["code"], &found["severity"]), (&json!("missing-file"), &json!(severity)));
        assert!(found["message"].as_str().unwrap().contains("\"user:gone.wav\""), "{found}");
        assert!(found["fix"].as_str().unwrap().contains("Biblioteka"), "it tells where the file belongs: {found}");
    }
    film(&dir, audio("assets/gone.wav", "effect"), json!([]));
    assert_eq!(only(&dir)["severity"], "error");
    for src in ["user:../x.wav", "user:", "user:C:/x.wav", "user:a\\x.wav", "user:nul.wav"] {
        film(&dir, audio(src, "effect"), json!([]));
        let found = only(&dir);
        assert_eq!((&found["code"], &found["severity"]), (&json!("invalid-value"), &json!("error")), "{src}");
        assert!(found["message"].as_str().unwrap().starts_with("script/audio/w/src: "), "{found}");
        assert!(app::listen(dir.path(), src).is_err());
    }
    film(&dir, audio("user:hits/whoosh big.wav", "effect"), json!([]));
    let found = only(&dir);
    if found["code"] == "missing-file" {
        assert_eq!(found["fix"], format!("write \"{WHOOSH}\", as the file is called"));
    } else {
        assert_eq!((&found["code"], &found["severity"]), (&json!("name-case"), &json!("warning")), "{found}");
    }
    film(&dir, json!({ "scenes": [scene(json!({}))] }), json!([picture(json!({ "src": "user:../red.png" }))]));
    assert_eq!(only(&dir)["code"], "invalid-value");
}

#[test]
fn nothing_is_written_over_the_library() {
    let dir = TempDir::new();
    film(&dir, json!({ "scenes": [scene(json!({}))] }), json!([]));
    let how = agentframes::project::film::Export { name: Some("red".into()), ..Default::default() };
    let inside = library("hits");
    for told in [
        app::render(dir.path(), None, Some(&library("")), &how, &|_| ()).map(drop),
        app::render(dir.path(), None, Some(&library("new/folder")), &how, &|_| ()).map(drop),
        app::frames(dir.path(), None, &[0.0], &inside).map(drop),
        app::sheet(dir.path(), None, None, &library("red.png")).map(drop),
    ] {
        assert!(told.unwrap_err().to_string().contains("other films"));
    }
    assert!(!library("new").exists());
}

#[test]
fn files_have_descriptions() {
    let dir = TempDir::new();
    film(&dir, json!({ "scenes": [scene(json!({}))] }), json!([]));
    std::fs::copy(library("red.png"), dir.join("own.png")).unwrap();
    std::fs::write(library("bell.wav.md"), "---\r\nrole: effect\r\n---\r\nA bell, from example.com\r\n").unwrap();
    let text = "---\nmost: 2\n---\nThe logo.\n\n## Use when\nAt the end.";
    for src in ["own.png", "user:blue.png"] {
        assert_eq!(app::describe(dir.path(), src, None).unwrap()["text"], Value::Null);
        app::describe(dir.path(), src, Some(text)).unwrap();
        assert_eq!(app::describe(dir.path(), src, None).unwrap()["text"], format!("{text}\n"));
    }
    let told = app::assets(dir.path()).unwrap();
    let about = |src: &str| {
        let all = told["assets"].as_array().unwrap();
        let own = all.iter().find(|asset| asset["src"] == src).unwrap_or_else(|| panic!("{src}: {told:#}"));
        (own["from"].as_str().unwrap().to_string(), own["about"].clone())
    };
    let wanted = json!({ "text": "The logo.", "use_when": "At the end.", "most": 2 });
    assert_eq!(about("own.png"), ("film".into(), wanted.clone()));
    assert_eq!(about("user:blue.png"), ("user".into(), wanted));
    assert_eq!(about(WHOOSH), ("user".into(), Value::Null));
    assert_eq!(told["missing"], json!([{ "src": "user:bell.wav", "about": { "text": "A bell, from example.com", "role": "effect" } }]));
    assert!(told["library"].as_str().unwrap().contains("Biblioteka"));

    for (src, text) in [("own.png", "---\nhit: x\n---\n"), ("../own.png", "x"), ("gone.png", "x"), ("script.json", "x")] {
        assert!(app::describe(dir.path(), src, Some(text)).is_err(), "{src}");
    }
    app::describe(dir.path(), "user:blue.png", Some(" ")).unwrap();
    assert!(!library("blue.png.md").exists());
}

#[test]
fn a_file_goes_into_the_library_when_asked() {
    let dir = TempDir::new();
    film(&dir, json!({ "scenes": [scene(json!({}))] }), json!([]));
    let run = |args: &[&str]| {
        let out =
            Command::new(env!("CARGO_BIN_EXE_agentframes")).args(args).arg("--json").env("AGENTFRAMES_HOME", &*HOME).output().unwrap();
        (
            out.status.success(),
            serde_json::from_slice::<Value>(&out.stdout).unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stderr))),
        )
    };
    let (project, file) = (dir.path().to_str().unwrap(), dir.join("Ding.wav"));
    ffmpeg(&["-f", "lavfi", "-i", "sine=f=900:d=0.5:r=48000", file.to_str().unwrap()]);
    let (_, told) = run(&["import", project, file.to_str().unwrap(), "--user"]);
    assert_eq!((&told["src"], &told["from"]), (&json!("user:Ding.wav"), &json!("user")));
    assert!(library("Ding.wav").is_file() && !dir.join("assets/Ding.wav").exists());
    assert_eq!(run(&["import", project, file.to_str().unwrap()]).1["src"], "assets/Ding.wav");
    let (_, told) = run(&["describe", project, "user:Ding.wav", "A ding."]);
    assert_eq!(told["about"]["text"], "A ding.");
    let (_, told) = run(&["suggest", project, "user:Ding.wav", "An idea comes.", "--scene", "a", "--at", "0.5"]);
    assert_eq!((&told["id"], &told["state"]), (&json!("s1"), &json!("waiting")));
    let (is_fine, told) = run(&["settle", project, "s1", "add"]);
    assert!(is_fine && told["added"] == "ding" && told["suggestions"][0]["state"] == "added", "{told:#}");
    assert!(!run(&["settle", project, "s1", "eat"]).0);
}

#[test]
fn a_suggestion_is_taken_or_left() {
    let dir = TempDir::new();
    film(&dir, json!({ "scenes": [scene(json!({})), scene(json!({ "id": "b" }))] }), json!([]));
    let states = |dir: &TempDir| {
        let all = app::suggestions(dir.path()).unwrap();
        all.as_array().unwrap().iter().map(|one| one["state"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    let what = json!({ "src": WHOOSH, "text": "A new topic.", "scene": "b", "from": 0.0 });
    let told = app::suggest(dir.path(), &what).unwrap();
    assert_eq!((&told["id"], &told["role"], &told["state"]), (&json!("s1"), &json!("effect"), &json!("waiting")));
    assert!(app::suggest(dir.path(), &what).unwrap_err().to_string().contains("already"));
    let more = json!({ "src": "user:red.png", "text": "The product.", "scene": "a", "from": 0.25 });
    app::suggest(dir.path(), &more).unwrap();
    for (key, value) in [("src", "user:gone.wav"), ("src", "user:Own.ttf"), ("text", " "), ("scene", "nope")] {
        let mut wrong = json!({ "src": WHOOSH, "text": "x", "scene": "a" });
        wrong[key] = json!(value);
        assert!(app::suggest(dir.path(), &wrong).is_err(), "{key}: {value}");
    }
    // It is no note, so nobody is asked anything.
    assert_eq!(
        (app::plain_notes(dir.path()).unwrap(), app::notes(dir.path()).unwrap()["suggestions"][0]["id"].clone()),
        (json!([]), json!("s1"))
    );

    // Its loudest moment lies on the cut, and its attack stays.
    let told = app::settle_suggestion(dir.path(), "s1", "add", Author::Editor).unwrap();
    assert_eq!((&told["added"], &told["findings"]), (&json!("whoosh-big"), &json!([])), "{told:#}");
    let track = app::get(dir.path(), Some("script/audio/whoosh-big")).unwrap()["value"].clone();
    let offset = track["at"]["offset"].as_f64().unwrap();
    assert!((offset + 0.3).abs() < 0.03 && track["at"]["scene"] == "b" && track["fade_in"] == 0 && track["src"] == WHOOSH, "{track}");
    assert!(app::settle_suggestion(dir.path(), "s1", "add", Author::Editor).is_err());
    let told = app::settle_suggestion(dir.path(), "s2", "add", Author::Editor).unwrap();
    assert_eq!(told["errors"], Value::Null);
    let element = app::get(dir.path(), Some("script/scenes/a/elements/red")).unwrap()["value"].clone();
    assert_eq!(
        element["element"],
        json!({ "id": "red", "kind": "image", "src": "user:red.png", "x": 115, "y": 45, "w": 90, "h": 90, "from": 0.25 })
    );
    assert_eq!(states(&dir), ["added", "added"]);

    // Undo needs to know nothing of suggestions, and names are followed.
    let rename =
        json!([{ "op": "rename", "path": "script/scenes/b", "id": "c" }, { "op": "rename", "path": "script/audio/whoosh-big", "id": "w" }]);
    app::edit(dir.path(), told["revision"].as_str().unwrap(), rename, Author::Editor).unwrap();
    assert_eq!(states(&dir), ["added", "added"]);
    assert_eq!(app::suggestions(dir.path()).unwrap()[0]["scene"], "c");
    app::undo(dir.path(), told["seq"].as_u64().unwrap(), Author::Editor).unwrap();
    assert_eq!(states(&dir), ["added", "waiting"]);
    app::settle_suggestion(dir.path(), "s2", "dismiss", Author::Editor).unwrap();
    assert_eq!(states(&dir), ["added", "dismissed"]);
    app::settle_suggestion(dir.path(), "s2", "wait", Author::Editor).unwrap();
    assert_eq!(states(&dir), ["added", "waiting"]);
}

#[test]
fn a_sound_only_so_often() {
    let dir = TempDir::new();
    ffmpeg(&["-f", "lavfi", "-i", "sine=f=900:d=0.2:r=48000", library("once.wav").to_str().unwrap()]);
    std::fs::write(library("once.wav.md"), "---\nmost: 1\n---\n").unwrap();
    let track = |id: &str, at: f64| json!({ "id": id, "src": "user:once.wav", "role": "effect", "at": at });
    film(&dir, json!({ "scenes": [scene(json!({}))], "audio": [track("one", 0.1)] }), json!([]));
    assert_eq!(app::check(dir.path(), None).unwrap()["findings"], json!([]));
    film(&dir, json!({ "scenes": [scene(json!({}))], "audio": [track("one", 0.1), track("two", 0.5)] }), json!([]));
    let found = app::check(dir.path(), None).unwrap()["findings"].clone();
    assert_eq!(
        (found.as_array().unwrap().len(), &found[0]["code"], &found[0]["severity"]),
        (1, &json!("sound-too-often"), &json!("warning")),
        "{found:#}"
    );
}

#[test]
fn word_times_of_a_library_file_have_a_plain_name() {
    let dir = TempDir::new();
    ffmpeg(&["-f", "lavfi", "-i", "sine=f=300:d=3:r=48000", library("talk.wav").to_str().unwrap()]);
    film(&dir, json!({ "scenes": [scene(json!({}))] }), json!([]));
    let programs = dir.join("programs");
    stand_in(&programs.join("whisper"), "whisper-cli", "whisper", false);
    std::fs::write(programs.join("whisper/ggml-small.bin"), "").unwrap();
    let args = ["transcribe", dir.path().to_str().unwrap(), "user:talk.wav", "--with", "whisper", "--json"];
    let out = Command::new(env!("CARGO_BIN_EXE_agentframes"))
        .args(args)
        .env("AGENTFRAMES_HOME", &*HOME)
        .env("AGENTFRAMES_SPEECH", &programs)
        .output()
        .unwrap();
    let told: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stderr)));
    assert_eq!((&told["timings"], &told["src"]), (&json!("timings/talk-en.json"), &json!("user:talk.wav")), "{told:#}");
    assert!(files(dir.path()).iter().all(|name| !name.contains(':')));
}

#[test]
fn an_added_suggestion_is_known_wherever_it_goes() {
    let dir = TempDir::new();
    film(&dir, json!({ "scenes": [scene(json!({})), scene(json!({ "id": "b" }))] }), json!([]));
    let at = |scene: &str, src: &str| json!({ "src": src, "text": "x", "scene": scene });
    let states = || {
        app::suggestions(dir.path())
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|one| one["state"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    app::suggest(dir.path(), &at("a", "user:red.png")).unwrap();
    let told = app::settle_suggestion(dir.path(), "s1", "add", Author::Editor).unwrap();
    let element = app::get(dir.path(), Some("script/scenes/a/elements/red")).unwrap()["value"]["element"].clone();
    let group = json!({ "element": { "id": "g", "kind": "group", "x": 0, "y": 0, "children": [element] } });
    let moved = json!([{ "op": "remove", "path": "script/scenes/a/elements/red" }, { "op": "insert", "path": "script/scenes/b/elements", "value": group }]);
    app::edit(dir.path(), told["revision"].as_str().unwrap(), moved, Author::Editor).unwrap();
    assert_eq!(states(), ["added"]);

    // One that was undone is not taken for another one of the same file.
    app::suggest(dir.path(), &at("a", WHOOSH)).unwrap();
    let told = app::settle_suggestion(dir.path(), "s2", "add", Author::Editor).unwrap();
    app::undo(dir.path(), told["seq"].as_u64().unwrap(), Author::Editor).unwrap();
    app::suggest(dir.path(), &at("b", WHOOSH)).unwrap();
    let other = app::settle_suggestion(dir.path(), "s3", "add", Author::Editor).unwrap();
    assert_ne!(told["added"], other["added"]);
    assert_eq!(states(), ["added", "waiting", "added"]);

    // A long sound has no single moment for which one hears it.
    let rain = "aevalsrc='0.3*sin(2*PI*300*t)*exp(-pow((t-20)/2\\,2))':d=25:s=8000";
    ffmpeg(&["-f", "lavfi", "-i", rain, dir.join("rain.wav").to_str().unwrap()]);
    assert_eq!(app::suggest(dir.path(), &at("b", "rain.wav")).unwrap()["role"], "music");
    app::settle_suggestion(dir.path(), "s4", "add", Author::Editor).unwrap();
    assert_eq!(app::get(dir.path(), Some("script/audio/rain/at/offset")).unwrap()["value"].as_f64(), Some(0.0));
}

#[test]
fn a_description_comes_as_an_argument_and_a_new_folder_stays_out() {
    let dir = TempDir::new();
    film(&dir, json!({ "scenes": [scene(json!({}))] }), json!([]));
    ffmpeg(&["-f", "lavfi", "-i", "sine=d=0.2", dir.join("s.wav").to_str().unwrap()]);
    let program = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_agentframes"));
        command.env("AGENTFRAMES_HOME", &*HOME);
        command
    };
    let text = "---\nrole: music\n---\nRain";
    assert!(program().args(["describe", dir.path().to_str().unwrap(), "s.wav", text]).status().unwrap().success());
    assert!(std::fs::read_to_string(dir.join("s.wav.md")).unwrap().contains("Rain"));
    let out =
        program().current_dir(library("hits")).args(["frame", dir.path().to_str().unwrap(), "--at", "0.5", "-o", "new"]).output().unwrap();
    assert!(!out.status.success() && !library("hits/new").exists(), "{out:?}");
}
