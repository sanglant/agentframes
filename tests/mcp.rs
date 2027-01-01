//! What an agent gets over MCP: short answers that lead to the long ones, and the moments of a film it asks to see.
mod common;

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use agentframes::app;
use common::{ffmpeg, pixel, TempDir};
use serde_json::{json, Value};

struct Server {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Server {
    fn start(film: &Path) -> Server {
        let mut child = Command::new(env!("CARGO_BIN_EXE_agentframes"))
            .arg("mcp")
            .arg(film)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (input, output) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        Server { child, input, output }
    }

    fn result(&mut self, name: &str, arguments: Value) -> Value {
        let params = json!({ "name": name, "arguments": arguments });
        writeln!(self.input, "{}", json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params })).unwrap();
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        serde_json::from_str::<Value>(&line).unwrap()["result"].clone()
    }

    fn text(&mut self, name: &str, arguments: Value) -> String {
        let result = self.result(name, arguments);
        assert_ne!(result["isError"], true, "{result:#}");
        result["content"][0]["text"].as_str().unwrap().into()
    }

    fn json(&mut self, name: &str, arguments: Value) -> Value {
        serde_json::from_str(&self.text(name, arguments)).unwrap()
    }

    fn refusal(&mut self, name: &str, arguments: Value) -> String {
        let result = self.result(name, arguments);
        assert_eq!(result["isError"], true, "{result:#}");
        result["content"][0]["text"].as_str().unwrap().into()
    }

    /// The only picture of an answer, written as a file, with its size.
    fn picture(&mut self, name: &str, arguments: Value, file: &Path) -> (usize, usize) {
        let result = self.result(name, arguments);
        let all: Vec<&Value> = result["content"].as_array().unwrap().iter().filter(|part| part["type"] == "image").collect();
        assert_eq!(all.len(), 1, "{}", result["content"][0]["text"]);
        std::fs::write(file, decoded(all[0]["data"].as_str().unwrap())).unwrap();
        let media = agentframes::video::probe(file).unwrap();
        (media.w, media.h)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn decoded(text: &str) -> Vec<u8> {
    let value = |byte: u8| match byte {
        b'A'..=b'Z' => byte - b'A',
        b'a'..=b'z' => byte - b'a' + 26,
        b'0'..=b'9' => byte - b'0' + 52,
        b'+' => 62,
        _ => 63,
    };
    let mut bytes = Vec::new();
    for part in text.trim_end_matches('=').as_bytes().chunks(4) {
        let bits = part.iter().fold(0u32, |bits, byte| bits << 6 | u32::from(value(*byte))) << (6 * (4 - part.len()));
        bytes.extend(&bits.to_be_bytes()[1..part.len()]);
    }
    bytes
}

/// Red for a second, then green, then blue.
fn colours(file: &Path) {
    let part = |color: &str| format!("color={color}:s=640x360:r=30:d=1");
    let (red, green, blue) = (part("red"), part("lime"), part("blue"));
    let args = ["-f", "lavfi", "-i", &red, "-f", "lavfi", "-i", &green, "-f", "lavfi", "-i", &blue];
    ffmpeg(&[&args[..], &["-filter_complex", "concat=n=3", "-pix_fmt", "yuv420p", file.to_str().unwrap()]].concat());
}

#[test]
fn the_guide_comes_in_parts() {
    let dir = TempDir::new();
    app::create(dir.path()).unwrap();
    let mut server = Server::start(dir.path());
    let whole = app::guide();
    let first = server.text("guide", json!({}));
    assert!(first.len() * 3 < whole.len(), "{} of {}", first.len(), whole.len());
    for needed in ["## The loop", "### Scene", "### Elements", "## Operations", "Transitions", "Tone, evenness and room"] {
        assert!(first.contains(needed), "{needed}");
    }
    assert!(!first.contains("## Commands\n"), "an agent over MCP has no use for them");
    let some = server.text("guide", json!({ "topics": ["transitions", "Motion"] }));
    assert!(some.contains("### Transitions\n") && some.contains("### Motion\n") && !some.contains("### Voice\n"));
    assert_eq!(server.text("guide", json!({ "topics": ["all"] })), whole);
    assert!(server.refusal("guide", json!({ "topics": ["cooking"] })).contains("Transitions"), "it tells what there is");

    // Headings in an example are no topics, and nothing is lost between the parts.
    let titles = app::topics();
    assert!(!titles.iter().any(|title| title == "Use when"), "{titles:?}");
    let parts: Vec<String> = titles.iter().map(|title| app::guide_to(&[title.as_str()]).unwrap()).collect();
    assert!(whole.ends_with(parts.concat().as_str()));
}

#[test]
fn effects_are_named_first_and_told_in_full_when_asked() {
    let dir = TempDir::new();
    app::create(dir.path()).unwrap();
    let mut server = Server::start(dir.path());
    let names = server.text("effects", json!({}));
    assert!(names.len() * 4 < app::effects(None).to_string().len());
    let names: Value = serde_json::from_str(&names).unwrap();
    assert!(names["effects"]["color"]["brightness"].is_string() && names["transitions"]["crossfade"].is_string(), "{names:#}");
    let told = server.json("effects", json!({ "names": ["brightness", "crossfade"] }));
    assert_eq!((told["effects"].as_array().unwrap().len(), told["transitions"].as_array().unwrap().len()), (1, 1));
    assert!(told["effects"][0]["params"][0]["most"].is_number());
    assert!(server.refusal("effects", json!({ "names": ["brightnes"] })).contains("brightnes"));
}

#[test]
fn an_edit_tells_only_what_the_agent_does_not_know() {
    let dir = TempDir::new();
    app::create(dir.path()).unwrap();
    let mut server = Server::start(dir.path());
    let got = server.json("get", json!({ "paths": ["script/scenes/opening/fields/title", "script/fps"] }));
    assert_eq!(got["values"]["script/fps"], 30);
    assert_eq!(got["values"]["script/scenes/opening/fields/title"], "Your film starts here");

    let mut edit = |base: &Value, ops: Value| server.json("edit", json!({ "base": base, "ops": ops }));
    let rules = json!([{ "op": "set", "path": "template/rules", "value": { "max_shot": 4 } }]);
    let first = edit(&got["revision"], rules);
    assert!(first.get("ops").is_none(), "{first:#}");
    assert_eq!(first["findings"][0]["code"], "shot-too-long");
    let title = |text: &str| json!([{ "op": "set", "path": "script/scenes/opening/fields/title", "value": text }]);
    let second = edit(&first["revision"], title("Two"));
    assert_eq!((&second["findings"], &second["known_warnings"]), (&json!([]), &json!(1)), "{second:#}");

    // What the program added to an operation has to be told, or the agent would not know the id.
    let motion =
        json!([{ "op": "insert", "path": "template/layouts/title/elements/title/motion", "value": { "at": 1, "preset": "rise" } }]);
    let third = edit(&second["revision"], motion);
    assert!(third["ops"][0]["value"]["id"].is_string(), "{third:#}");

    // Who asks for one change wants to see all of it.
    let change = server.json("history", json!({ "seq": third["seq"] }));
    assert!(change["ops"][0]["value"].is_object() && change["inverse"].is_array(), "{change:#}");
    let mut edit = |base: &Value, ops: Value| server.json("edit", json!({ "base": base, "ops": ops }));

    // An error is told every time, because it stops a render.
    let broken = json!([{ "op": "set", "path": "script/scenes/opening/length", "value": -1 }]);
    let broken = edit(&third["revision"], broken);
    let is_told = |told: &Value| told["findings"].as_array().unwrap().iter().any(|found| found["severity"] == "error");
    assert!(is_told(&broken), "{broken:#}");
    assert!(is_told(&edit(&broken["revision"], title("Three"))));
    assert_eq!(
        server.json("check", json!({}))["warnings"].as_u64().unwrap() + 1,
        server.json("check", json!({}))["findings"].as_array().unwrap().len() as u64
    );
}

#[test]
fn an_edit_can_show_what_came_of_it() {
    let dir = TempDir::new();
    app::create(dir.path()).unwrap();
    let mut server = Server::start(dir.path());
    let base = server.json("get", json!({}))["revision"].clone();
    let ops = json!([{ "op": "set", "path": "template/tokens/colors/paper", "value": "#ff0000" }]);
    let file = dir.join("shown.jpg");
    server.picture("edit", json!({ "base": base, "ops": ops, "show": [1] }), &file);
    let [r, g, b] = pixel(&file, 5, 5);
    assert!(r > 230 && g < 30 && b < 30, "{r} {g} {b}");
}

#[test]
fn a_timeline_is_short_until_a_scene_is_asked_for() {
    let dir = TempDir::new();
    app::create(dir.path()).unwrap();
    let mut server = Server::start(dir.path());
    let whole = app::timeline(dir.path(), None).unwrap().to_string();
    let brief = server.text("timeline", json!({}));
    assert!(brief.len() * 2 < whole.len(), "{} of {}", brief.len(), whole.len());
    let brief: Value = serde_json::from_str(&brief).unwrap();
    assert_eq!(
        (&brief["scenes"][1]["id"], &brief["scenes"][1]["from"], &brief["scenes"][1]["to"]),
        (&json!("points"), &json!(3.0), &json!(8.0))
    );
    assert!(brief["scenes"][0]["elements"].to_string().contains("Your film starts here"), "{brief:#}");
    let scene = server.json("timeline", json!({ "scene": "points" }));
    assert_eq!(scene["scenes"].as_array().unwrap().len(), 1);
    assert!(scene["scenes"][0].to_string().contains("tweens"), "{scene:#}");
    assert!(server.refusal("timeline", json!({ "scene": "nowhere" })).contains("opening"));
}

#[test]
fn moments_of_the_film_come_in_one_picture() {
    let dir = TempDir::new();
    app::create(dir.path()).unwrap();
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    colours(&dir.join("assets/colours.mp4"));
    let mut server = Server::start(dir.path());
    let base = server.json("get", json!({}))["revision"].clone();
    let over = json!([{ "op": "set", "path": "script/elements", "value": [
        { "id": "v", "kind": "video", "src": "assets/colours.mp4", "x": 0, "y": 0, "w": 1920, "h": 1080 }] }]);
    server.json("edit", json!({ "base": base, "ops": over }));
    let file = dir.join("seen.jpg");

    // One moment: not larger than an agent needs, and as large as it asks.
    assert_eq!(server.picture("frame", json!({ "at": 1.5 }), &file), (960, 540));
    assert_eq!(server.picture("frame", json!({ "at": 1.5, "size": 480 }), &file), (480, 270));
    let [r, g, b] = pixel(&file, 240, 135);
    assert!(g > 200 && r < 60 && b < 60, "{r} {g} {b}");

    // The last frame of one colour and the first of the next, side by side.
    for (name, how) in [
        ("frame", json!({ "times": [0.9667, 1.0] })),
        ("frame", json!({ "from": 0.9667, "to": 1.0, "every": 0.0333 })),
        ("look", json!({ "file": "assets/colours.mp4", "times": [0.9667, 1.0] })),
        ("look", json!({ "file": "assets/colours.mp4", "from": 0.9667, "to": 1.0, "every": 0.0333 })),
    ] {
        let (w, h) = server.picture(name, how.clone(), &file);
        assert!(w * h <= 1_200_000 && w.max(h) <= 1568, "{w}x{h}");
        // Small ones stand beside each other, large ones over each other.
        let places = if w > 2 * h { [(w / 4, h / 2), (w * 3 / 4, h / 2)] } else { [(w / 2, h / 4), (w / 2, h * 3 / 4)] };
        let [one, two] = places.map(|(x, y)| pixel(&file, x, y));
        assert!(one[0] > 200 && one[1] < 60 && two[1] > 200 && two[0] < 60, "{name} {how}: {one:?} {two:?} of {w}x{h}");
    }
    // Many of them cost no more than one large picture.
    let (w, h) = server.picture("frame", json!({ "from": 0, "to": 3, "every": 0.1 }), &file);
    assert!(w * h <= 1_200_000 && w.max(h) <= 1568, "{w}x{h}");
    assert!(server.refusal("frame", json!({ "from": 0, "to": 3, "every": 0.01 })).contains("every"));
    assert!(server.refusal("frame", json!({ "times": [99] })).contains("99"));
    assert!(server.refusal("look", json!({ "file": "assets/colours.mp4", "times": [99] })).contains("99"));
}

#[test]
fn a_part_of_a_moment_is_shown_larger() {
    let dir = TempDir::new();
    app::create(dir.path()).unwrap();
    let mut server = Server::start(dir.path());
    let base = server.json("get", json!({}))["revision"].clone();
    // A green corner on red.
    let over = json!([{ "op": "set", "path": "script/elements", "value": [
        { "id": "red", "kind": "rect", "x": 0, "y": 0, "w": 1920, "h": 1080, "fill": "#ff0000" },
        { "id": "green", "kind": "rect", "x": 1440, "y": 810, "w": 480, "h": 270, "fill": "#00ff00" }] }]);
    server.json("edit", json!({ "base": base, "ops": over }));
    let file = dir.join("part.jpg");
    for times in [json!({ "at": 1, "area": [0.75, 0.75, 0.25, 0.25] }), json!({ "times": [1, 2], "area": [0.75, 0.75, 0.25, 0.25] })] {
        let (w, _) = server.picture("frame", times.clone(), &file);
        for (x, y) in [(20, 40), (w / 2, 100), (w - 20, 40)] {
            let [r, g, _] = pixel(&file, x, y);
            assert!(g > 200 && r < 60, "{times} {x},{y}: {r} {g}");
        }
    }
    assert!(server.refusal("frame", json!({ "at": 1, "area": [0.9, 0, 0.5, 1] })).contains("area"));
}

/// Every frame is as bright as its number tells, in steps of 8.
fn counted(file: &Path, more: &[&str]) {
    let source = "nullsrc=s=320x180:r=30:d=1,format=gray,geq=lum='16+N*7',format=yuv420p";
    ffmpeg(&[&["-f", "lavfi", "-i", source][..], more, &[file.to_str().unwrap()]].concat());
}

/// Which frame a picture of `counted` shows.
fn number(file: &Path, x: usize, y: usize) -> i32 {
    ((f64::from(pixel(file, x, y)[1]) - 16.0) / 7.0).round() as i32
}

#[test]
fn sound_that_goes_on_longer_than_the_picture() {
    let dir = TempDir::new();
    app::create(dir.path()).unwrap();
    let mut server = Server::start(dir.path());
    let seen = dir.join("seen.jpg");
    for name in ["long.mp4", "long.mkv"] {
        ffmpeg(&["-f", "lavfi", "-i", "sine=d=1.5", "-c:a", "aac", dir.join("a.m4a").to_str().unwrap()]);
        let more = ["-i", dir.join("a.m4a").to_str().unwrap()].map(String::from);
        counted(&dir.join("assets").join(name), &[&more[0], &more[1]]);
        let file = format!("assets/{name}");
        server.picture("look", json!({ "file": file, "from": 0 }), &seen);
        // The end of the sound shows the last picture.
        let (w, h) = server.picture("look", json!({ "file": file, "times": [1.5] }), &seen);
        assert_eq!(number(&seen, w / 2, h / 3), 29, "{name}");
    }
}

#[test]
fn frames_of_an_uneven_recording() {
    let dir = TempDir::new();
    app::create(dir.path()).unwrap();
    // 10 frames at 30 a second, 10 at 10, and the rest at 30.
    let times = "setpts='if(lt(N,10),N/30,if(lt(N,20),1/3+(N-10)/10,4/3+(N-20)/30))/TB'";
    counted(&dir.join("assets/uneven.mp4"), &["-vf", times, "-fps_mode", "passthrough", "-video_track_timescale", "30000"]);
    let mut server = Server::start(dir.path());
    let seen = dir.join("seen.jpg");
    for (time, frame) in [(0.0, 0), (0.1, 3), (0.5, 11), (0.533, 12), (0.6, 12), (1.333, 20), (1.367, 21), (1.63, 28), (1.66, 29)] {
        let (w, h) = server.picture("look", json!({ "file": "assets/uneven.mp4", "times": [time] }), &seen);
        assert_eq!(number(&seen, w / 2, h / 3), frame, "{time}");
        let told = server.json("look", json!({ "file": "assets/uneven.mp4", "at": time }));
        assert_eq!(told["frame"], frame, "{time}");
    }
}

#[test]
fn a_stretch_over_the_command_line() {
    let dir = TempDir::new();
    app::create(dir.path()).unwrap();
    colours(&dir.join("assets/colours.mp4"));
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_agentframes")).args(args).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    let (film, seen) = (dir.path().to_str().unwrap(), dir.join("seen.jpg"));
    run(&["look", film, "assets/colours.mp4", "--from", "0", "--to", "3", "--every", "0.5", "-o", seen.to_str().unwrap()]);
    run(&["frame", film, "--from", "0", "--to", "1", "--sheet", dir.join("sheet.png").to_str().unwrap()]);
    assert!(seen.is_file() && dir.join("sheet.png").is_file());
    assert!(run(&["schema", "Motion"]).starts_with("### Motion"));
}

#[test]
fn a_film_that_was_rendered_can_be_looked_through() {
    let dir = TempDir::new();
    app::create(dir.path()).unwrap();
    let mut server = Server::start(dir.path());
    server.json("render", json!({}));
    let file = dir.join("seen.jpg");
    let (w, h) = server.picture("look", json!({ "file": "out/en-wide.mp4", "from": 0, "to": 11 }), &file);
    assert!(w > 900 && w * h <= 1_200_000, "{w}x{h}");
}
