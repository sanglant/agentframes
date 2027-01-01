mod common;

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use agentframes::project::Project;
use agentframes::video;
use common::{ffmpeg, small, write, TempDir, AWKWARD};
use serde_json::{json, Value};

const PROGRAM: &str = env!("CARGO_BIN_EXE_agentframes");

fn run(args: &[&str], input: &str) -> Output {
    let mut child = Command::new(PROGRAM).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

#[track_caller]
fn told(args: &[&str], input: &str, code: i32) -> Value {
    let out = run(args, input);
    assert_eq!(out.status.code(), Some(code), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

/// A new film in a folder whose name needs care.
fn film(dir: &TempDir) -> String {
    let folder = dir.join(AWKWARD);
    told(&["new", folder.to_str().unwrap(), "--json"], "", 0);
    folder.to_str().unwrap().into()
}

fn revision(film: &str) -> String {
    told(&["get", film], "", 0)["revision"].as_str().unwrap().into()
}

const TITLE: &str = "script/scenes/opening/fields/title";

#[test]
fn edit_and_conflict() {
    let dir = TempDir::new();
    let film = film(&dir);
    let base = revision(&film);
    let set = |text: &str| json!([{ "op": "set", "path": TITLE, "value": text }]).to_string();
    let answer = told(&["edit", &film, "-", "--base", &base, "--json"], &set("First"), 0);
    assert_ne!(answer["revision"], base.as_str());
    assert_eq!(answer["findings"], json!([]));
    assert_eq!(told(&["get", &film, TITLE], "", 0)["value"], "First");

    let answer = told(&["edit", &film, "-", "--base", &base, "--json"], &set("Second"), 1);
    assert_eq!((&answer["error"], &answer["details"][0]["current"]), (&json!("conflict"), &json!("First")));
    // With the present value and revision the next try needs no other question.
    told(&["edit", &film, "-", "--base", answer["revision"].as_str().unwrap(), "--json"], &set("Second"), 0);
    let base = revision(&film);
    told(&["edit", &film, "-", "--base", &base, "--json"], &set("First"), 0);
    let changes = told(&["history", &film, "--json"], "", 0);
    let last = changes["changes"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["author"], "agent");
    told(&["history", &film, "--undo", &last["seq"].to_string(), "--json"], "", 0);
    assert_eq!(told(&["get", &film, TITLE], "", 0)["value"], "Second");
    // A new film does not go over an old one, and a wrong path names what is there.
    assert!(told(&["new", &film, "--json"], "", 1)["message"].as_str().unwrap().contains("not empty"));
    assert!(told(&["get", &film, "script/scenes/nope", "--json"], "", 1)["message"].as_str().unwrap().contains("opening"));
}

#[test]
fn a_long_answer_may_be_cut_off() {
    let mut child = Command::new(PROGRAM).arg("effects").stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut line = String::new();
    BufReader::with_capacity(64, child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!((line.as_str(), String::from_utf8_lossy(&out.stderr).as_ref()), ("EFFECTS\n", ""));
}

#[test]
fn wrong_usage() {
    for args in [&["fly"][..], &["get"], &["edit", "x", "-"], &["check", "x", "--at", "1"], &["render", "x", "--scale", "big"]] {
        assert_eq!(run(args, "").status.code(), Some(2), "{args:?}");
    }
    assert_eq!(run(&["check", "/nowhere/at/all"], "").status.code(), Some(1));
}

#[test]
fn render_every_output_and_use_the_cache() {
    let dir = TempDir::new();
    let mut p = small();
    p.script["outputs"] = json!(["play-en-wide", "social-pl-tall"]);
    std::fs::create_dir_all(dir.join("film")).unwrap();
    let font = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fonts/Jost-VariableFont_wght.ttf");
    std::fs::copy(font, dir.join("film/Jost.ttf")).unwrap();
    p.template["tokens"]["fonts"]["bold"]["src"] = json!("Jost.ttf");
    let film = dir.join("film");
    write(&Project { dir: film.clone(), ..p }, &film);
    let film = film.to_str().unwrap();
    let answer = told(&["render", film, "--json"], "", 0);
    for (i, (name, size, frames)) in [("play-en-wide", (1920, 1080), 105), ("social-pl-tall", (1080, 1920), 135)].into_iter().enumerate() {
        let media = video::probe(&Path::new(film).join(format!("out/{name}.mp4"))).unwrap();
        assert_eq!(((media.w, media.h), media.frames), (size, frames));
        assert_eq!(answer["films"][i]["cached"], 0);
    }
    let again = told(&["render", film, "--output", "play-en-wide", "--json"], "", 0);
    assert_eq!(again["films"][0]["cached"], again["films"][0]["scenes"]);
}

#[test]
fn a_film_with_an_error_is_not_rendered() {
    let dir = TempDir::new();
    let film = film(&dir);
    let script = Path::new(&film).join("script.json");
    let text = std::fs::read_to_string(&script).unwrap().replace("\"layout\": \"list\"", "\"layout\": \"lost\"");
    std::fs::write(script, text).unwrap();
    let answer = told(&["render", &film, "--json"], "", 1);
    assert_eq!((&answer["error"], &answer["details"][0]["code"]), (&json!("invalid_film"), &json!("unknown-reference")));
    assert!(!Path::new(&film).join("out").exists());
    let answer = told(&["check", &film, "--json"], "", 1);
    assert!(answer["errors"].as_u64().unwrap() > 0);
}

#[test]
fn a_frame_is_the_one_in_the_video() {
    let dir = TempDir::new();
    let film = film(&dir);
    let out = dir.join("pictures");
    // In the middle of an entrance, in the second scene, and at the very end.
    told(&["frame", &film, "--at", "0.4,3.5,11", "-o", out.to_str().unwrap(), "--json"], "", 0);
    told(&["render", &film, "--encoder", "lossless", "--json"], "", 0);
    let video = Path::new(&film).join("out/en-wide.mp4");
    for (time, n) in [("0.4", 12), ("3.5", 105), ("11", 329)] {
        // Brightness only: a picture file stores colour finer than the video, and the way back loses a little.
        let raw = |args: &[&str]| ffmpeg(&[args, &["-frames:v", "1", "-f", "rawvideo", "-"]].concat());
        let picture = out.join(format!("en-wide-{time}.png"));
        let a = raw(&["-i", picture.to_str().unwrap(), "-vf", "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p"]);
        let distance = |n: usize| {
            let b = raw(&["-i", video.to_str().unwrap(), "-vf", &format!("select=eq(n\\,{n})")]);
            assert_eq!(a.len(), b.len());
            a[..1920 * 1080].iter().zip(&b).map(|(a, b)| f64::from(a.abs_diff(*b)).powi(2)).sum::<f64>() / (1920.0 * 1080.0)
        };
        let ratio = 10.0 * (255.0 * 255.0 / distance(n).max(1e-9)).log10();
        assert!(ratio > 45.0, "at {time} s: {ratio} dB, {} and {} for the frames around", distance(n - 1), distance(n + 1));
    }
    let sheet = dir.join("sheet.png");
    told(&["frame", &film, "--sheet", sheet.to_str().unwrap(), "--json"], "", 0);
    assert_eq!(video::probe(&sheet).unwrap().w, 3 * 496 + 16);
}

#[test]
fn the_guide_is_right_and_complete() {
    let guide = String::from_utf8(run(&["schema"], "").stdout).unwrap();
    let example = |name: &str| {
        let from = guide.split(&format!("```json {name}\n")).nth(1).unwrap();
        from.split("```").next().unwrap().to_string()
    };
    let dir = TempDir::new();
    let folder = film(&dir);
    for (block, file) in [("film-script", "script.json"), ("film-template", "template.json")] {
        std::fs::write(Path::new(&folder).join(file), example(block)).unwrap();
    }
    let answer = told(&["check", &folder, "--json"], "", 0);
    assert_eq!(answer["findings"], json!([]));

    // Every finding in the source has a line in the guide.
    let mut codes = BTreeSet::new();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/project");
    for file in std::fs::read_dir(source).unwrap().map(|file| file.unwrap().path()).filter(|path| path.is_file()) {
        let text = std::fs::read_to_string(&file).unwrap();
        for word in text.split('"').skip(1) {
            let is_code =
                word.split('-').count() > 1 && word.split('-').all(|part| part.len() > 1 && part.bytes().all(|b| b.is_ascii_lowercase()));
            if is_code && text.contains(&format!("(\"{word}\"")) {
                codes.insert(word.to_string());
            }
        }
    }
    assert!(!guide.contains("{eff") && !guide.contains("{eas") && !guide.contains("{tra") && !guide.contains("{ble"));
    for name in agentframes::effects::all().map(|spec| spec.name).chain(agentframes::passage::PASSAGES.iter().map(|spec| spec.name)) {
        assert!(guide.contains(&format!("`{name}`")), "{name}");
    }
    assert!(codes.len() > 15, "{codes:?}");
    let missing: Vec<_> = codes.iter().filter(|code| !guide.contains(&format!("`{code}`"))).collect();
    assert_eq!(missing, Vec::<&String>::new());
}

#[test]
fn mcp() {
    let dir = TempDir::new();
    let film = film(&dir);
    let mut child = Command::new(PROGRAM).args(["mcp", &film]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut ask = |id: u32, method: &str, params: Value| -> Value {
        writeln!(input, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).unwrap();
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        let answer: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(answer["id"], id);
        answer
    };
    let hello = ask(1, "initialize", json!({ "protocolVersion": "2025-03-26", "capabilities": {} }));
    assert_eq!(hello["result"]["protocolVersion"], "2025-03-26");
    let tools = ask(2, "tools/list", json!({}));
    let names: Vec<&str> = tools["result"]["tools"].as_array().unwrap().iter().filter_map(|tool| tool["name"].as_str()).collect();
    assert_eq!(
        names,
        [
            "guide",
            "new",
            "get",
            "edit",
            "check",
            "import",
            "add_language",
            "add_format",
            "assets",
            "describe",
            "suggest",
            "settle_suggestion",
            "listen",
            "look",
            "tighten",
            "beats",
            "velocity",
            "transcribe",
            "speech_programs",
            "timeline",
            "frame",
            "render",
            "history",
            "undo",
            "effects",
            "platforms",
            "skills",
            "styles",
            "apply_style",
            "save_style",
            "templates",
            "save_template",
            "open",
            "notes",
            "answer_note",
            "add_note",
            "remove_note"
        ]
    );

    let mut call = |id: u32, name: &str, arguments: Value| ask(id, "tools/call", json!({ "name": name, "arguments": arguments }));
    let read = |answer: &Value| -> Value { serde_json::from_str(answer["result"]["content"][0]["text"].as_str().unwrap()).unwrap() };
    assert!(call(3, "guide", json!({}))["result"]["content"][0]["text"].as_str().unwrap().contains("## Operations"));
    let base = read(&call(4, "get", json!({})))["revision"].clone();
    let ops = json!([{ "op": "set", "path": TITLE, "value": "From an agent" }]);
    let edited = read(&call(5, "edit", json!({ "base": base, "ops": ops })));
    assert_ne!(edited["revision"], base);
    let other = json!([{ "op": "set", "path": TITLE, "value": "Too late" }]);
    let refused = call(6, "edit", json!({ "base": base, "ops": other }));
    assert_eq!((&refused["result"]["isError"], &read(&refused)["error"]), (&json!(true), &json!("conflict")));
    let picture = call(7, "frame", json!({ "at": 1 }));
    let picture = &picture["result"]["content"][0];
    assert_eq!((&picture["type"], &picture["mimeType"]), (&json!("image"), &json!("image/jpeg")));
    assert!(picture["data"].as_str().unwrap().starts_with("/9j/"));
    let rendered = read(&call(8, "render", json!({})));
    assert!(Path::new(rendered["films"][0]["file"].as_str().unwrap()).is_file());
    assert_eq!(call(9, "fly", json!({}))["error"]["code"], -32602);
    drop(input);
    assert!(child.wait().unwrap().success());
}

/// Status and body of one request.
fn http(port: u16, method: &str, path: &str, head: &str, body: &str) -> (u16, Vec<u8>) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let host = if head.contains("Host:") { String::new() } else { format!("Host: 127.0.0.1:{port}\r\n") };
    write!(stream, "{method} {path} HTTP/1.1\r\n{host}{head}Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    let mut all = Vec::new();
    stream.read_to_end(&mut all).unwrap();
    let end = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let status = String::from_utf8_lossy(&all[9..12]).parse().unwrap();
    (status, all[end + 4..].to_vec())
}

#[test]
fn the_editor_server() {
    let dir = TempDir::new();
    let film = film(&dir);
    struct Running(std::process::Child);
    impl Drop for Running {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let child = Command::new(PROGRAM)
        .args(["open", &film, "--port", "0"])
        .env("AGENTFRAMES_NO_BROWSER", "1")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut child = Running(child);
    let mut line = String::new();
    BufReader::new(child.0.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let port: u16 = line.split("127.0.0.1:").nth(1).unwrap().split('/').next().unwrap().parse().unwrap();
    let get = |path: &str| -> Value { serde_json::from_slice(&http(port, "GET", path, "", "").1).unwrap() };
    let json_head = "Content-Type: application/json\r\n";

    assert!(String::from_utf8(http(port, "GET", "/", "", "").1).unwrap().contains("<title>"));
    assert_eq!((http(port, "GET", "/editor/base.js", "", "").0, http(port, "GET", "/editor/server.rs", "", "").0), (200, 404));
    let known = get("/api/effects");
    let names = |kind: &str| known[kind].as_array().unwrap().iter().map(|one| one["name"].as_str().unwrap()).collect::<Vec<_>>();
    assert!(names("effects").contains(&"wave") && names("transitions").starts_with(&["cut", "crossfade", "slide", "wipe", "morph"]));
    assert!(names("blends").contains(&"color-dodge") && known["eases"][0]["eases"][0]["name"].is_string());
    let curve = get("/api/ease?name=backOut(1.7)")["curve"].clone();
    assert_eq!((&curve[0], &curve[120], curve[60].as_f64().unwrap() > 1.0), (&json!(0.0), &json!(1.0), true));
    let told = get("/api/film");
    let base = told["revision"].as_str().unwrap();
    assert_eq!(told["script"]["scenes"][0]["id"], "opening");
    let edit = json!({ "base": base, "ops": [{ "op": "set", "path": TITLE, "value": "By hand" }] }).to_string();
    // Another page in the same browser gets nowhere.
    assert_eq!(http(port, "POST", "/api/edit", "Content-Type: text/plain\r\n", &edit).0, 403);
    assert_eq!(http(port, "POST", "/api/edit", &format!("{json_head}Origin: http://evil.example\r\n"), &edit).0, 403);
    assert_eq!(http(port, "GET", "/api/film", "Host: evil.example\r\n", "").0, 403);
    let from = |path: &str, site: &str| http(port, "GET", path, &format!("Sec-Fetch-Site: {site}\r\n"), "").0;
    assert_eq!((from("/api/film", "cross-site"), from("/api/film", "same-origin"), from("/", "cross-site")), (403, 200, 200));
    assert_eq!(http(port, "POST", "/api/edit", json_head, &edit).0, 200);
    let late = edit.replace("By hand", "Too late");
    assert_eq!(http(port, "POST", "/api/edit", json_head, &late).0, 409);
    assert_eq!(get("/api/history")["changes"].as_array().unwrap().last().unwrap()["author"], "editor");
    let last = get("/api/history?count=1")["changes"].as_array().unwrap()[0].clone();
    let whole = get(&format!("/api/history?seq={}", last["seq"]));
    assert_eq!((&whole["ops"][0]["value"], &whole["inverse"][0]["value"]), (&json!("By hand"), &json!("Your film starts here")));
    let boxes = get("/api/boxes?output=en-wide&t=1");
    let title = boxes["elements"].as_array().unwrap().iter().find(|e| e["id"] == "title").unwrap().clone();
    assert_eq!((&title["text"], &title["field"]), (&json!("By hand"), &json!("title")));
    // The column places it, so it has no free position of its own.
    assert_eq!((&title["free"], &title["seen"], &title["matrix"]), (&json!(false), &json!(true), &json!([1.0, 0.0, 0.0, 1.0, 0.0, 0.0])));

    // A file comes in as it is, twice under one name and once under a taken one.
    let bytes = "raw text of a picture";
    let send = |name: &str, body: &str, kind: &str| {
        http(port, "POST", &format!("/api/import?name={name}"), &format!("Content-Type: {kind}\r\n"), body)
    };
    let raw = "application/octet-stream";
    assert_eq!(send("a.svg", bytes, "text/plain").0, 403);
    let src = |answer: (u16, Vec<u8>)| serde_json::from_slice::<Value>(&answer.1).unwrap()["src"].clone();
    assert_eq!(src(send("a%20b.svg", bytes, raw)), "assets/a b.svg");
    assert_eq!(src(send("..%2F..%2Fa%20b.svg", bytes, raw)), "assets/a b.svg");
    assert_eq!(src(send("a%20b.svg", "another one", raw)), "assets/a b-2.svg");
    // Refused before it was read, a large file still gets its answer.
    for _ in 0..20 {
        assert_eq!(send("a.exe", &"x".repeat(3_000_000), raw).0, 400);
    }
    let assets = get("/api/assets");
    let names: Vec<&str> = assets["assets"].as_array().unwrap().iter().map(|a| a["src"].as_str().unwrap()).collect();
    assert_eq!(names, ["assets/Jost.ttf", "assets/a b-2.svg", "assets/a b.svg"]);
    let (status, picture) = http(port, "GET", "/api/frame?output=en-wide&t=1&w=640", "", "");
    assert!(status == 200 && picture.starts_with(&[0xff, 0xd8]));

    assert_eq!(http(port, "POST", "/api/render", json_head, r#"{"output": "en-wide"}"#).0, 200);
    let result = loop {
        let job = get("/api/render");
        if job["running"] == false {
            break job["result"].clone();
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    assert!(result["films"][0]["frames"] == 330, "{result}");
    let job = get("/api/render");
    assert_eq!([&job["done"], &job["total"], &job["output"], &job["export"]], [&json!(330), &json!(330), &json!("en-wide"), &json!(false)]);
    let (status, part) = http(port, "GET", "/films/preview/en-wide.mp4", "Range: bytes=4-7\r\n", "");
    assert_eq!((status, &part[..]), (206, &b"ftyp"[..]));
    assert_eq!(http(port, "GET", "/films/preview/../../../script.json", "", "").0, 404);
    let (status, part) = http(port, "POST", "/api/part", json_head, r#"{"output": "en-wide", "from": 2.5, "to": 4.0}"#);
    let part: Value = serde_json::from_slice(&part).unwrap();
    assert_eq!((status, &part["from"], &part["to"]), (200, &json!(2.5), &json!(4.0)));
    assert_eq!(video::probe(Path::new(part["file"].as_str().unwrap())).unwrap().frames, 45);
    assert_eq!(http(port, "GET", &format!("/films/preview/{}", part["name"].as_str().unwrap()), "", "").0, 200);
    assert!(!Path::new(&film).join("out").exists(), "a preview is no export");
}

#[test]
fn another_language_and_format_in_one_step_each() {
    let dir = TempDir::new();
    let film = film(&dir);
    let ops = json!([
        {"op": "set", "path": "script/scenes/opening/fields/title", "value": {"en": "Hello"}},
        {"op": "set", "path": "script/scenes/opening/voice", "value": {"text": "Said in English."}},
        {"op": "set", "path": "script/elements", "value": [{"id": "badge", "kind": "rect", "x": 1660, "y": 40, "w": 220, "h": 80, "fill": "accent"}]},
    ]);
    told(&["edit", &film, "-", "--base", &revision(&film), "--json"], &ops.to_string(), 0);
    let answer = told(&["add-language", &film, "pl", "--json"], "", 0);
    assert!(answer["findings"].as_array().unwrap().iter().all(|f| f["severity"] == "warning"), "{answer}");
    assert_eq!(told(&["get", &film, "script/outputs"], "", 0)["value"], json!(["en-wide", "pl-wide"]));
    assert_eq!(told(&["get", &film, TITLE], "", 0)["value"], json!({"en": "Hello", "pl": "Hello"}));
    let voice = told(&["get", &film, "script/scenes/opening/voice"], "", 0)["value"].clone();
    assert_eq!(voice["pl"], json!({"text": "Said in English."}));

    let answer = told(&["add-format", &film, "tall", "--size", "1080x1920", "--json"], "", 0);
    assert!(
        answer["findings"].as_array().unwrap().iter().all(|f| f["code"] == "voice-missing"),
        "nothing sticks out or overflows: {answer}"
    );
    let outputs = told(&["get", &film, "script/outputs"], "", 0)["value"].clone();
    assert_eq!(outputs, json!(["en-wide", "pl-wide", "en-tall", "pl-tall"]));
    let value = |path: &str| told(&["get", &film, path], "", 0)["value"].clone();
    assert_eq!(value("template/layouts/title/elements/words/w"), json!({"*": 1600, "tall": 900.0}));
    // A small thing keeps its size and its corner, a recording its shape.
    assert_eq!(value("script/elements/badge/w"), json!(220));
    assert_eq!(value("script/elements/badge/x"), json!({"*": 1660, "tall": 860.0}));
    assert_eq!(value("template/layouts/recording/elements/recording/h"), json!({"*": 1080, "tall": 608.0}));
    // Each was one change that can be taken back.
    let last = told(&["history", &film, "--json"], "", 0)["changes"].as_array().unwrap().last().unwrap()["seq"].to_string();
    told(&["history", &film, "--undo", &last, "--json"], "", 0);
    assert_eq!(value("script/outputs"), json!(["en-wide", "pl-wide"]));
    assert_eq!(told(&["add-language", &film, "en", "--json"], "", 1)["error"], "failed");
}

#[test]
fn a_folder_alone_begins_or_opens_a_film() {
    let dir = TempDir::new();
    let folder = |name: &str| {
        let folder = dir.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    };
    // The editor runs until it is stopped, so it is asked for once and then stopped.
    let opens = |folder: &Path| {
        let mut child = Command::new(PROGRAM)
            .current_dir(folder)
            .env("AGENTFRAMES_NO_BROWSER", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
        let is_up = lines.by_ref().map_while(Result::ok).any(|line| line.contains("http://127.0.0.1:"));
        child.kill().unwrap();
        child.wait().unwrap();
        is_up
    };
    let empty = folder("empty");
    std::fs::create_dir(empty.join(".git")).unwrap();
    assert!(opens(&empty) && empty.join("script.json").is_file());
    let before = std::fs::read(empty.join("script.json")).unwrap();
    assert!(opens(&empty), "a film that is there is opened");
    assert_eq!(std::fs::read(empty.join("script.json")).unwrap(), before);

    let full = folder("full");
    std::fs::write(full.join("notes.txt"), "mine").unwrap();
    assert!(!opens(&full), "without a person to ask, nothing is put among other files");
    assert_eq!(std::fs::read_dir(&full).unwrap().count(), 1);
}
