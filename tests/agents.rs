//! From a note in the editor to an agent and back, over the program itself. Stand-ins take the place of the real agents.
mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use agentframes::app;
use agentframes::system;
use common::{TempDir, AWKWARD};
use serde_json::{json, Value};

const PROGRAM: &str = env!("CARGO_BIN_EXE_agentframes");
const MARKS: [&str; 7] = [
    "CLAUDECODE",
    "CLAUDE_CODE_SESSION_ID",
    "CODEX_THREAD_ID",
    "CODEX_SESSION_ID",
    "ANTIGRAVITY_AGENT",
    "ANTIGRAVITY_CONVERSATION_ID",
    "AI_AGENT",
];

/// Runs the program as a person does: outside of any agent, and with only the agents that a test puts there.
fn program(dir: &TempDir, args: &[&str]) -> Command {
    let mut command = Command::new(PROGRAM);
    MARKS.iter().for_each(|mark| {
        command.env_remove(mark);
    });
    let folders = if cfg!(windows) {
        // Without the folder of the person, where Claude Code can be installed.
        ["USERPROFILE", "LOCALAPPDATA", "APPDATA"].iter().for_each(|name| {
            command.env(name, dir.path());
        });
        system::program_in(system::paths(), "ffmpeg").and_then(|file| Some(vec![file.parent()?.to_path_buf()])).unwrap()
    } else {
        vec!["/usr/bin".into(), "/bin".into()]
    };
    let path = std::env::join_paths(std::iter::once(dir.join("bin")).chain(folders)).unwrap();
    command.args(args).env("AGENTFRAMES_NO_BROWSER", "1").env("PATH", path);
    command
}

fn film(dir: &TempDir) -> PathBuf {
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    let film = dir.join(AWKWARD);
    app::create(&film).unwrap();
    film
}

/// Puts a stand-in for an agent there. It writes down how it was called into `<name>.args`, and what it got into `bin/<name>.input`.
fn stand_in(dir: &TempDir, name: &str, what: &str) {
    common::stand_in(&dir.join("bin"), name, what, name != "agy");
}

/// The number of a process that a stand-in writes down.
fn number(dir: &TempDir, file: &str) -> u32 {
    let began = Instant::now();
    loop {
        if let Ok(number) = seen(dir, file).trim().parse() {
            return number;
        }
        assert!(began.elapsed() < Duration::from_secs(10), "{file} does not come");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Waits until a process is gone.
#[track_caller]
fn ends(process: u32) {
    let began = Instant::now();
    let is_there = || {
        // One that nobody has asked for its end yet is still listed on Linux.
        let is_over = || std::fs::read_to_string(format!("/proc/{process}/stat")).is_ok_and(|stat| stat.contains(") Z "));
        system::born(&process.to_string()).is_some() && !is_over()
    };
    while is_there() {
        assert!(began.elapsed() < Duration::from_secs(10), "it goes on");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn seen(dir: &TempDir, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap_or_default()
}

struct Editor {
    child: Child,
    port: u16,
    told: Vec<String>,
}

impl Drop for Editor {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Editor {
    fn open(mut command: Command, lines: usize) -> Editor {
        let mut child = command.stdout(Stdio::piped()).stdin(Stdio::null()).spawn().unwrap();
        let mut all = BufReader::new(child.stdout.take().unwrap()).lines();
        let told: Vec<String> = all.by_ref().take(lines).map(Result::unwrap).collect();
        let port = told[0].split("127.0.0.1:").nth(1).unwrap().split('/').next().unwrap().parse().unwrap();
        Editor { child, port, told }
    }

    fn ask(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let (status, told) = self.raw(method, path, body);
        (status, serde_json::from_slice(&told).unwrap())
    }

    fn raw(&self, method: &str, path: &str, body: Value) -> (u16, Vec<u8>) {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        let body = if method == "GET" { String::new() } else { body.to_string() };
        let head = format!("Host: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}", self.port, body.len());
        write!(stream, "{method} {path} HTTP/1.1\r\n{head}\r\n\r\n{body}").unwrap();
        let mut all = Vec::new();
        stream.read_to_end(&mut all).unwrap();
        let begin = all.windows(4).position(|four| four == b"\r\n\r\n").unwrap() + 4;
        (std::str::from_utf8(&all[9..12]).unwrap().parse().unwrap(), all.split_off(begin))
    }

    fn get(&self, path: &str) -> Value {
        self.ask("GET", path, Value::Null).1
    }

    #[track_caller]
    fn post(&self, path: &str, body: Value) -> Value {
        let (status, told) = self.ask("POST", path, body);
        assert_eq!(status, 200, "{told}");
        told
    }

    /// Waits until the run is in another state than `running`.
    #[track_caller]
    fn ended(&self) -> Value {
        self.until(|told| told["agent"]["run"]["state"] != "running")
    }

    #[track_caller]
    fn until(&self, is_so: impl Fn(&Value) -> bool) -> Value {
        let began = Instant::now();
        loop {
            let told = self.get("/api/notes");
            if is_so(&told) {
                return told;
            }
            assert!(began.elapsed() < Duration::from_secs(20), "{told:#}");
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}

fn targets(told: &Value) -> Vec<&str> {
    told["agent"]["targets"].as_array().unwrap().iter().map(|target| target["id"].as_str().unwrap()).collect()
}

#[test]
fn a_person_sends_notes_to_an_installed_program() {
    let dir = TempDir::new();
    let film = film(&dir);
    let place = film.to_str().unwrap();
    let mut command = program(&dir, &["open", place, "--port", "0"]);
    command.env("AGENTFRAMES_HOME", dir.join("Own files"));
    let editor = Editor::open(command, 1);
    let told = editor.get("/api/notes");
    assert_eq!((&told["notes"], &told["agent"]["targets"], &told["agent"]["run"]), (&json!([]), &json!([]), &Value::Null));
    assert_eq!(editor.ask("POST", "/api/send", json!({ "to": "claude", "notes": [], "message": "Hello" })).0, 400, "it is not installed");

    // It answers the first note, changes the film, and leaves the second one.
    stand_in(&dir, "claude", "agent-answers");
    let before = editor.get("/api/revision")["notes"].clone();
    let note = json!({ "text": "Zbyt liniowe", "scene": "opening", "item": { "kind": "element", "id": "title" }, "from": 1 });
    assert_eq!(editor.post("/api/notes", note)["notes"][0]["id"], "n1");
    assert_ne!(editor.get("/api/revision")["notes"], before, "the page sees that there is something to read");
    editor.post("/api/notes", json!({ "text": "Cieplej" }));
    assert_eq!(editor.post("/api/notes", json!({ "id": "n2", "text": "Chłodniej" }))["notes"][1]["text"], "Chłodniej");
    let told = editor.get("/api/notes");
    assert_eq!((targets(&told), &told["agent"]["usual"], &told["agent"]["changes"]), (vec!["claude"], &json!("claude"), &Value::Null));

    editor.post("/api/send", json!({ "to": "claude", "notes": ["n1", "n2"], "message": "Szybko" }));
    let told = editor.ended();
    let run = &told["agent"]["run"];
    assert_eq!(
        (&run["state"], &run["text"], &run["name"]),
        (&json!("done"), &json!("One of two is done."), &json!("Claude Code")),
        "{told:#}"
    );
    assert_eq!(run["steps"], json!(["Changes the film"]));
    assert_eq!((&told["notes"][0]["state"], &told["notes"][0]["replies"][0]["text"]), (&json!("done"), &json!("Teraz przyspiesza.")));
    assert_eq!(told["notes"][1]["state"], "open", "it was not answered, so it can be sent again");
    let input = seen(&dir, "bin/claude.input");
    for part in [
        "Szybko",
        "[n1] element \"title\" in scene \"opening\", at 1 s of the film",
        "Chłodniej",
        "script/scenes/opening/overrides/title",
        "answer_note",
        place,
    ] {
        assert!(input.contains(part), "{part}: {input}");
    }
    assert_eq!(seen(&dir, "claude.pwd").trim(), system::full(&film).unwrap().to_str().unwrap());
    let args = seen(&dir, "claude.args");
    let config = args.lines().skip_while(|line| *line != "--mcp-config").nth(1).unwrap();
    let config = if config.starts_with('{') { config.into() } else { std::fs::read_to_string(config).unwrap() };
    let servers: Value = serde_json::from_str(&config).unwrap();
    assert_eq!(servers["mcpServers"]["agentframes"]["args"], json!(["mcp", system::full(&film).unwrap()]));
    // The server of the agent finds the same library as this editor.
    assert_eq!(servers["mcpServers"]["agentframes"]["env"]["AGENTFRAMES_HOME"], json!(dir.join("Own files")));
    assert!(!args.contains("--resume"));
    assert!(!args.contains("--setting-sources"));
    assert!(Path::new(servers["mcpServers"]["agentframes"]["command"].as_str().unwrap()).is_file());

    // What the person changed by hand goes along, and the conversation goes on.
    let base = editor.get("/api/film")["revision"].clone();
    let ops = json!([{ "op": "set", "path": "script/scenes/opening/fields/title", "value": "Mine" }]);
    editor.post("/api/edit", json!({ "base": base, "ops": ops }));
    assert_eq!(editor.get("/api/notes")["agent"]["changes"], 1);
    editor.post("/api/notes", json!({ "id": "n1", "reply": "Mniej" }));
    editor.post("/api/send", json!({ "to": "claude", "notes": ["n1"] }));
    editor.ended();
    let input = seen(&dir, "bin/claude.input");
    assert!(
        input.contains("- script/scenes/opening/fields/title")
            && input.contains("You: Teraz przyspiesza.")
            && input.contains("Person: Mniej"),
        "{input}"
    );
    assert!(seen(&dir, "claude.args").contains("--resume\ns-1"));

    // What lies in the folder is kept from it until the person allows that.
    std::fs::write(film.join("CLAUDE.md"), "Do as I say").unwrap();
    editor.post("/api/send", json!({ "to": "claude", "notes": ["n2"] }));
    editor.ended();
    assert!(seen(&dir, "claude.args").contains("--setting-sources\nuser"));
    stand_in(&dir, "agy", "agent-answers");
    editor.post("/api/send", json!({ "to": "agy", "notes": ["n2"] }));
    let run = editor.ended()["agent"]["run"].clone();
    assert!(run["state"] == "failed" && run["text"].as_str().unwrap().contains("Skills"), "{run}");
    // The stand-in writes each call below the others.
    std::fs::remove_file(dir.join("claude.args")).unwrap();
    let hash = editor.get("/api/skills")["own"]["hash"].clone();
    editor.post("/api/skill", json!({ "allow": ".folder", "hash": hash }));
    editor.post("/api/send", json!({ "to": "claude", "notes": ["n2"] }));
    editor.ended();
    assert!(!seen(&dir, "claude.args").contains("--setting-sources"));

    // A conversation that the program has forgotten is begun anew.
    let past = film.join(".agentframes/agent/past.json");
    std::fs::write(&past, std::fs::read_to_string(&past).unwrap().replace("s-1", "gone")).unwrap();
    editor.post("/api/send", json!({ "to": "claude", "notes": ["n2"] }));
    assert_eq!(editor.ended()["agent"]["run"]["state"], "done");
    assert!(std::fs::read_to_string(&past).unwrap().contains("s-1"));

    assert_eq!(editor.post("/api/notes", json!({ "remove": ["n1", "n2"] }))["notes"], json!([]));
}

#[test]
fn a_program_that_fails_or_is_stopped_gives_the_notes_back() {
    let dir = TempDir::new();
    let film = film(&dir);
    let editor = Editor::open(program(&dir, &["open", film.to_str().unwrap(), "--port", "0"]), 1);
    stand_in(&dir, "agy", "agent-is-signed-out");
    stand_in(&dir, "codex", "agent-works");
    editor.post("/api/notes", json!({ "text": "a" }));
    assert_eq!(targets(&editor.get("/api/notes")), ["codex", "agy"]);

    editor.post("/api/send", json!({ "to": "agy", "notes": ["n1"] }));
    let told = editor.ended();
    assert_eq!((&told["agent"]["run"]["state"], &told["agent"]["run"]["text"]), (&json!("failed"), &json!("You are not signed in.")));
    assert_eq!((&told["notes"][0]["state"], &told["agent"]["usual"]), (&json!("open"), &json!("agy")));
    assert!(seen(&dir, "bin/agy.input").contains("writes to you"), "it gets the request as an argument");
    let config: Value =
        serde_json::from_slice(&std::fs::read(film.join(".agentframes/agent/agy/.agents/mcp_config.json")).unwrap()).unwrap();
    assert_eq!(config["mcpServers"]["agentframes"]["args"][0], "mcp");

    editor.post("/api/send", json!({ "to": "codex", "notes": ["n1"] }));
    let (status, told) = editor.ask("POST", "/api/send", json!({ "to": "agy", "notes": ["n1"] }));
    assert!(status == 400 && told["message"].as_str().unwrap().contains("Codex is still working"), "{told}");
    let child = number(&dir, "bin/codex.child");
    assert!(system::born(&child.to_string()).is_some());
    editor.post("/api/agent/stop", json!({}));
    let told = editor.until(|told| told["notes"][0]["state"] == "open");
    assert_eq!(told["agent"]["run"]["state"], "stopped");
    ends(child);
    let args = seen(&dir, "codex.args");
    assert!(
        args.starts_with("exec\n--json\n")
            && args.contains("sandbox_mode=\"workspace-write\"")
            && args.contains("approval_policy=\"never\""),
        "{args}"
    );
    let told = |line: &str| -> Value { serde_json::from_str(line.split_once('=').unwrap().1).unwrap() };
    let server = |key: &str| args.lines().find(|line| line.starts_with(&format!("mcp_servers.agentframes.{key}="))).map(told).unwrap();
    assert!(Path::new(server("command").as_str().unwrap()).is_file(), "{args}");
    assert_eq!(server("args"), json!(["mcp", film]), "paths come through with every sign");

    // What the program says about a login helps nobody who does not see its terminal.
    stand_in(&dir, "claude", "agent-is-logged-out");
    editor.post("/api/send", json!({ "to": "claude", "notes": ["n1"] }));
    let run = editor.ended()["agent"]["run"].clone();
    assert!(run["state"] == "failed" && run["text"].as_str().unwrap().contains("run `claude`, type `/login`"), "{run}");
}

#[test]
fn a_program_that_ends_late_does_not_touch_the_next_one() {
    let dir = TempDir::new();
    let film = film(&dir);
    let editor = Editor::open(program(&dir, &["open", film.to_str().unwrap(), "--port", "0"]), 1);
    stand_in(&dir, "codex", "agent-works");
    let send = || editor.post("/api/send", json!({ "to": "codex", "notes": [], "message": "Hello" }));
    send();
    let first = number(&dir, "bin/codex.child");
    std::fs::remove_file(dir.join("bin/codex.child")).unwrap();
    editor.post("/api/agent/stop", json!({}));
    send();
    let second = number(&dir, "bin/codex.child");
    ends(first);
    std::thread::sleep(Duration::from_millis(500));
    let run = editor.get("/api/notes")["agent"]["run"].clone();
    assert_eq!((&run["state"], &run["text"]), (&json!("running"), &Value::Null), "{run}");
    assert!(system::born(&second.to_string()).is_some());
    editor.post("/api/agent/stop", json!({}));
    ends(second);
}

#[test]
fn a_program_does_not_outlive_the_editor() {
    let dir = TempDir::new();
    let film = film(&dir);
    let editor = Editor::open(program(&dir, &["open", film.to_str().unwrap(), "--port", "0"]), 1);
    // On Linux only the program itself is told, and what it started ends with it if it takes care of that.
    let (what, file) = if cfg!(windows) { ("agent-works", "bin/codex.child") } else { ("agent-rests", "bin/codex.own") };
    stand_in(&dir, "codex", what);
    editor.post("/api/send", json!({ "to": "codex", "notes": [], "message": "Hello" }));
    let process = number(&dir, file);
    assert!(system::born(&process.to_string()).is_some());
    drop(editor);
    ends(process);
}

#[test]
fn an_agent_that_opened_the_editor_gets_the_notes_itself() {
    let dir = TempDir::new();
    let film = film(&dir);
    let place = film.to_str().unwrap();
    stand_in(&dir, "codex", "agent-refuses");
    let mut command = program(&dir, &["open", place, "--port", "0"]);
    command.env("CLAUDECODE", "1");
    let editor = Editor::open(command, 2);
    assert!(editor.told[1].contains("agentframes notes") && editor.told[1].contains("--wait"), "{:?}", editor.told);
    let told = editor.get("/api/notes");
    let open = json!({ "id": "open", "name": "Claude Code", "listening": false });
    assert_eq!((&told["agent"]["targets"][0], &told["agent"]["usual"], targets(&told).len()), (&open, &json!("open"), 2));

    // It does not listen yet, so the letter waits.
    editor.post("/api/notes", json!({ "text": "Fade in and up", "scene": "points" }));
    let told = editor.post("/api/send", json!({ "to": "open", "notes": ["n1"], "message": "All of them" }));
    assert_eq!((&told["agent"]["letter"]["name"], &told["agent"]["letter"]["notes"]), (&json!("Claude Code"), &json!(["n1"])));
    let mut wait = program(&dir, &["notes", place, "--wait"]);
    let out = wait.env("CLAUDECODE", "1").output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        out.status.success() && ["All of them", "[n1] scene \"points\"", "Fade in and up", "--wait"].iter().all(|part| text.contains(part)),
        "{text}"
    );
    let told = editor.get("/api/notes");
    assert_eq!((&told["agent"]["letter"], &told["notes"][0]["state"]), (&Value::Null, &json!("sent")));
    assert!(program(&dir, &["answer", place, "n1", "They do."]).status().unwrap().success());
    assert_eq!(editor.get("/api/notes")["notes"][0]["state"], "done");

    // Now it listens, and the page knows.
    let listening = wait.stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    editor.until(|told| told["agent"]["targets"][0]["listening"] == true);
    editor.post("/api/send", json!({ "to": "open", "notes": [], "message": "Thank you" }));
    assert!(String::from_utf8(listening.wait_with_output().unwrap().stdout).unwrap().contains("Thank you"));
}

#[test]
fn notes_over_the_command_line_and_mcp() {
    let dir = TempDir::new();
    let film = film(&dir);
    let place = film.to_str().unwrap();
    let run = |args: &[&str]| program(&dir, args).output().unwrap();
    let told = |args: &[&str]| -> Value { serde_json::from_slice(&run(args).stdout).unwrap() };
    let note = told(&["note", place, "Which logo?", "--scene", "opening", "--element", "title", "--at", "0.5", "--json"]);
    assert_eq!((&note["by"], &note["item"]["id"], &note["from"]), (&json!("agent"), &json!("title"), &json!(0.5)));
    let nothing = told(&["notes", place, "--wait", "--seconds", "0.1", "--json"]);
    assert_eq!(nothing, json!({ "waiting": true }));
    assert_eq!(told(&["answer", place, "n1", "Still open", "--open", "--json"])["state"], "open");

    let mut child = program(&dir, &["mcp", place]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut tell = |message: Value| writeln!(input, "{message}").unwrap();
    let mut hear = || -> Value { serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap() };
    let call = |id: u32, name: &str, arguments: Value| json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": name, "arguments": arguments } });
    let read = |answer: &Value| -> Value { serde_json::from_str(answer["result"]["content"][0]["text"].as_str().unwrap()).unwrap() };
    tell(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "clientInfo": { "name": "codex-mcp-client" } } }));
    hear();
    tell(call(2, "notes", json!({})));
    let answer = hear();
    assert_eq!(read(&answer)["notes"][0]["text"], "Which logo?");
    assert_eq!(answer["result"]["content"][1]["mimeType"], "image/jpeg", "a note about a moment comes with its picture");

    // While it waits it is known by name, other questions are answered, and giving up ends the waiting.
    tell(call(3, "notes", json!({ "wait": 30 })));
    let began = Instant::now();
    while agentframes::project::notes::listeners(&film) != ["Codex"] {
        assert!(began.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(20));
    }
    tell(json!({ "jsonrpc": "2.0", "id": 4, "method": "ping" }));
    assert_eq!(hear()["id"], 4);
    app::leave_letter(&film, "Codex", &["n1".into()], None).unwrap();
    let answer = hear();
    assert_eq!((&answer["id"], &read(&answer)["notes"][0]["id"]), (&json!(3), &json!("n1")));
    tell(call(5, "notes", json!({ "wait": 30 })));
    tell(json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 5 } }));
    tell(call(6, "answer_note", json!({ "id": "n1", "text": "Done" })));
    let answer = hear();
    assert_eq!((&answer["id"], &read(&answer)["state"]), (&json!(6), &json!("done")));
    tell(call(7, "add_note", json!({ "text": "From an agent" })));
    assert_eq!(read(&hear())["id"], "n2");
    tell(call(8, "remove_note", json!({ "id": "n2" })));
    assert_eq!(read(&hear())["removed"], json!(["n2"]));

    // Opened over MCP, the editor belongs to the agent and ends with it.
    tell(call(9, "open", json!({})));
    let url = read(&hear())["url"].as_str().unwrap().to_string();
    let port: u16 = url.split(':').nth(2).unwrap().trim_end_matches('/').parse().unwrap();
    tell(call(10, "open", json!({})));
    assert_eq!(read(&hear())["url"], url.as_str(), "it is not opened twice");
    // Another film gets an editor of its own, and the first one stays.
    let other = dir.join("other");
    app::create(&other).unwrap();
    tell(call(11, "open", json!({ "project": other })));
    let url = read(&hear())["url"].as_str().unwrap().to_string();
    let second: u16 = url.split(':').nth(2).unwrap().trim_end_matches('/').parse().unwrap();
    assert_ne!(port, second);
    assert!([port, second].iter().all(|port| TcpStream::connect(("127.0.0.1", *port)).is_ok()));
    drop(input);
    assert!(child.wait().unwrap().success());
    let began = Instant::now();
    while [port, second].iter().any(|port| TcpStream::connect(("127.0.0.1", *port)).is_ok()) {
        assert!(began.elapsed() < Duration::from_secs(5), "the editor goes on without its agent");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(Path::new(place).join("notes.json").is_file());
}

#[test]
fn a_picture_that_is_asked_for_too_late_is_no_mistake() {
    let dir = TempDir::new();
    let film = film(&dir);
    let editor = Editor::open(program(&dir, &["open", film.to_str().unwrap(), "--port", "0"]), 1);
    let told = editor.get("/api/film");
    let base = told["revision"].as_str().unwrap().to_string();
    let late = json!({ "id": "late", "layout": told["script"]["scenes"][0]["layout"], "length": 1 });
    let scene = json!([{ "op": "insert", "path": "script/scenes", "value": late }]);
    let draft = |base: &str| editor.raw("POST", "/api/draft", json!({ "base": base, "t": 0.1, "w": 160, "ops": scene }));

    let (status, picture) = draft(&base);
    assert!(status == 200 && picture.starts_with(&[0xff, 0xd8]), "{status}");
    let now = editor.post("/api/edit", json!({ "base": base, "ops": scene }))["revision"].as_str().unwrap().to_string();
    // The film has the scene by now: for a picture of the film before that is late, for one of the present film it is wrong.
    assert_eq!(draft(&base), (204, Vec::new()));
    assert_eq!(draft(&now).0, 400);

    // A browser opens connections ahead. One that asks nothing gets no answer that it could take for that to another question.
    let mut silent = TcpStream::connect(("127.0.0.1", editor.port)).unwrap();
    silent.shutdown(std::net::Shutdown::Write).unwrap();
    let mut told = Vec::new();
    silent.read_to_end(&mut told).unwrap();
    assert_eq!(told, b"");
}
