//! The actions of a project as MCP tools: JSON-RPC over standard input and output, one message per line.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde_json::{json, Value};

use crate::agents;
use crate::app::{self, Moments};
use crate::brief;
use crate::platform;
use crate::project::film::Export;
use crate::project::history::Author;
use crate::project::notes::{self, By};
use crate::system::{self, Ends, Group};

/// Newest first. A client that asks for another one gets the first and decides.
const VERSIONS: [&str; 4] = ["2025-06-18", "2025-03-26", "2024-11-05", "2025-11-25"];
/// Longer side of a picture of the film: enough to judge it, and a part can be asked for larger.
const LONGEST: usize = 960;
/// The same for a frame of a file, in which places are read from a scale.
const MEASURED: usize = 1280;
/// As many notes come with a picture. For more the agent can ask for a `frame`.
const PICTURES: usize = 6;

const INSTRUCTIONS: &str = "AgentFrames makes videos from two JSON files: a script (scenes, texts, clips, voice, music) and a template (colours, layouts, motion). Read `guide` once before you write or change a film; it names the parts to ask for when you need them. Then: `get` for the outline and its revision, `edit` with operations for that revision, which also tells what is wrong and with `show` how it looks, `frame` to look at more, `render` for the MP4. Answers are short and name what tells more; ask for several things in one call (`paths`, `topics`, `names`, `times`), not in several. `templates` are films of the person from which a new one can begin. Every tool takes `project`, the folder of the film; without it, it is the one the server was started with. A person may have the same film open in the editor and sees your changes at once; on a conflict read the value again and decide. They can also write notes to you there: `open` opens the editor, `notes` reads or waits for notes, `answer_note` answers them.";

/// Everything that lasts longer than one message.
#[derive(Default)]
struct Session {
    /// The program that asks, by the name a person knows.
    client: String,
    /// Waits for notes that have not been answered, by their message, and whether the client gave up.
    waits: BTreeMap<String, Arc<AtomicBool>>,
    /// The findings that the agent has read, by film.
    read: BTreeMap<PathBuf, Vec<Value>>,
    /// The editors that were opened from here, one for each film. They end with this process.
    editors: Vec<(Child, Group)>,
}

fn write(message: &Value) -> Result<()> {
    // One line at a time, also from those that wait.
    static OUTPUT: Mutex<()> = Mutex::new(());
    let _one = OUTPUT.lock().unwrap();
    let mut output = std::io::stdout();
    writeln!(output, "{message}").and_then(|()| output.flush()).context("standard output")
}

/// Answers until the input ends.
pub fn serve(project: Option<&Path>) -> Result<()> {
    let mut session = Session { client: agents::called(""), ..Session::default() };
    for line in std::io::stdin().lock().lines() {
        let line = line.context("standard input")?;
        if line.trim().is_empty() {
            continue;
        }
        let answer = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(all)) => {
                let answers: Vec<Value> = all.iter().filter_map(|message| session.answer(project, message)).collect();
                (!answers.is_empty()).then_some(Value::Array(answers))
            }
            Ok(message) => session.answer(project, &message),
            Err(e) => Some(problem(&Value::Null, -32700, &format!("not JSON: {e}"))),
        };
        if let Some(answer) = answer {
            write(&answer)?;
        }
    }
    for (mut editor, _group) in session.editors {
        let _ = editor.kill();
        let _ = editor.wait();
    }
    Ok(())
}

fn problem(id: &Value, code: i32, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

impl Session {
    /// The answer to one message. A notification has none, and one that waits for notes answers later.
    fn answer(&mut self, project: Option<&Path>, message: &Value) -> Option<Value> {
        let params = &message["params"];
        match (message["method"].as_str()?, params["name"].as_str()) {
            ("initialize", _) => self.client = agents::called(params["clientInfo"]["name"].as_str().unwrap_or_default()),
            ("notifications/cancelled", _) => {
                self.waits.remove(&params["requestId"].to_string()).into_iter().for_each(|is_over| is_over.store(true, Ordering::Relaxed));
            }
            ("tools/call", Some("notes")) => {
                let seconds = params["arguments"]["wait"].as_f64().filter(|seconds| *seconds > 0.0);
                if let (Some(seconds), Some(id)) = (seconds, message.get("id")) {
                    return self.wait(project, id, &params["arguments"], seconds);
                }
            }
            ("tools/call", Some("open")) => {
                let opened = folder(project, &params["arguments"]).and_then(|dir| self.open(&dir)).map(|told| vec![text(&told)]);
                return Some(json!({ "jsonrpc": "2.0", "id": message.get("id")?, "result": result(opened) }));
            }
            _ => {}
        }
        answer(project, message, &mut self.read)
    }

    /// Waits beside the other messages, because a person may take long to write.
    fn wait(&mut self, project: Option<&Path>, id: &Value, arguments: &Value, seconds: f64) -> Option<Value> {
        let dir = match folder(project, arguments) {
            Ok(dir) => dir,
            Err(e) => return Some(json!({ "jsonrpc": "2.0", "id": id, "result": result(Err(e)) })),
        };
        let is_over = Arc::new(AtomicBool::new(false));
        self.waits.retain(|_, is_over| Arc::strong_count(is_over) > 1);
        self.waits.insert(id.to_string(), is_over.clone());
        let (id, name) = (id.clone(), self.client.clone());
        std::thread::spawn(move || {
            let until = Instant::now() + Duration::from_secs_f64(seconds.min(86400.0));
            let got = app::wait_for_notes(&dir, &name, Some(until), &mut || is_over.load(Ordering::Relaxed));
            if is_over.load(Ordering::Relaxed) {
                return;
            }
            let content = got.map(|told| match told {
                Some(told) => with_pictures(&dir, told),
                None => vec![text(
                    &json!({ "waiting": true, "message": "Nothing was sent yet. Call `notes` with `wait` again to go on waiting." }),
                )],
            });
            let _ = write(&json!({ "jsonrpc": "2.0", "id": id, "result": result(content) }));
        });
        None
    }

    /// Opens the editor for the person, unless it is open.
    fn open(&mut self, dir: &Path) -> Result<Value> {
        let told = |port: u16| json!({ "url": format!("http://127.0.0.1:{port}/"), "message": "The person can write notes to you there. Call `notes` with `wait` to get them, do them, answer each with `answer_note`, and wait again." });
        if let Some(port) = notes::editor(dir) {
            return Ok(told(port));
        }
        let mut command = system::command(std::env::current_exe()?);
        command.arg("open").arg(dir).env("AGENTFRAMES_AGENT", &self.client);
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let (mut child, group) = system::start(&mut command, Ends::Alone).context("the editor")?;
        let mut lines = BufReader::new(child.stdout.take().context("the editor's output")?).lines();
        let port = lines.next().and_then(Result::ok).and_then(|line| line.split("127.0.0.1:").nth(1)?.split('/').next()?.parse().ok());
        let Some(port) = port else {
            let mut why = String::new();
            child.stderr.take().map(|mut pipe| pipe.read_to_string(&mut why));
            let _ = child.wait();
            anyhow::bail!("the editor did not start: {}", why.trim());
        };
        // It writes one line more, which would fail if nobody could read it.
        lines.next();
        self.editors.push((child, group));
        Ok(told(port))
    }
}

/// The film that a call is about.
fn folder(project: Option<&Path>, arguments: &Value) -> Result<PathBuf> {
    let given = arguments["project"].as_str().map(system::given).map(|given| project.map_or(given.clone(), |project| project.join(&given)));
    given.or_else(|| project.map(Path::to_path_buf)).context("`project` is missing: the folder of the film")
}

fn result(content: Result<Vec<Value>>) -> Value {
    match content {
        Ok(content) => json!({ "content": content }),
        Err(e) => json!({ "content": [text(&app::failure(&e))], "isError": true }),
    }
}

/// Notes for an agent: without those that are done, and with pictures of their moments.
fn with_pictures(dir: &Path, mut told: Value) -> Vec<Value> {
    if let Some(notes) = told["notes"].as_array_mut() {
        notes.retain(|note| note["state"] != "done");
    }
    let mut moments: Vec<(f64, Option<&str>, Vec<&str>)> = Vec::new();
    for note in told["notes"].as_array().into_iter().flatten() {
        let (Some(time), Some(id)) = (note["time"].as_f64(), note["id"].as_str()) else { continue };
        let output = note["output"].as_str();
        match moments.iter_mut().find(|(at, of, _)| *at == time && *of == output) {
            Some((_, _, ids)) => ids.push(id),
            None => moments.push((time, output, vec![id])),
        }
    }
    let mut content = vec![text(&told)];
    for (time, output, ids) in moments.iter().take(PICTURES) {
        // A film with errors has no pictures; the notes are worth reading all the same.
        let moment = Moments { at: Some(*time), ..Moments::default() };
        if let Ok(picture) = app::picture(dir, *output, &moment, LONGEST, None) {
            content.push(image(&picture));
            content.push(text(&json!(format!("The picture above is {time} s of the film, for {}.", ids.join(", ")))));
        }
    }
    content
}

/// The answer to one message that needs nothing but itself.
fn answer(project: Option<&Path>, message: &Value, read: &mut BTreeMap<PathBuf, Vec<Value>>) -> Option<Value> {
    let id = message.get("id")?;
    let method = message["method"].as_str()?;
    let params = &message["params"];
    let result = match method {
        "initialize" => {
            let asked = params["protocolVersion"].as_str().unwrap_or_default();
            let version = VERSIONS.into_iter().find(|version| *version == asked).unwrap_or(VERSIONS[0]);
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "agentframes", "version": env!("CARGO_PKG_VERSION") },
                "instructions": INSTRUCTIONS,
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools(project.is_some()) }),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or_default();
            if !tools(true).iter().any(|tool| tool["name"] == name) {
                return Some(problem(id, -32602, &format!("there is no tool \"{name}\"")));
            }
            result(call(project, name, &params["arguments"], read))
        }
        _ => return Some(problem(id, -32601, &format!("there is no method \"{method}\""))),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn image(jpeg: &[u8]) -> Value {
    json!({ "type": "image", "data": base64(jpeg), "mimeType": "image/jpeg" })
}

fn text(told: &Value) -> Value {
    json!({ "type": "text", "text": told.as_str().map_or_else(|| told.to_string(), String::from) })
}

fn tools(has_project: bool) -> Vec<Value> {
    // Said once in the instructions, and not with every tool.
    let folder = json!({ "type": "string" });
    let numbers = |description: &str| json!({ "type": "array", "items": { "type": "number" }, "description": description });
    let names = |description: &str| json!({ "type": "array", "items": { "type": "string" }, "description": description });
    let moments = |mut properties: Value| {
        properties["times"] = numbers("Several seconds, shown in one picture, with `at` if that is given");
        properties["from"] = json!({ "type": "number", "description": "With `to` and `every`: a stretch, shown in one picture" });
        properties["to"] = json!({ "type": "number" });
        properties["every"] = json!({ "type": "number", "description": "Seconds from one to the next, down to single frames; 12 moments without it, 64 at most" });
        properties
    };
    let output = json!({ "type": "string", "description": "Name of an output such as \"en-wide\"" });
    let tool = |name: &str, description: &str, properties: Value, required: &[&str], is_read_only: bool| {
        let mut properties = properties;
        let mut required: Vec<&str> = required.to_vec();
        if !["guide", "effects", "platforms", "styles", "templates"].contains(&name) {
            properties["project"] = folder.clone();
            if !has_project || name == "new" {
                required.push("project");
            }
        }
        let schema = json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false });
        json!({ "name": name, "description": description, "inputSchema": schema, "annotations": { "readOnlyHint": is_read_only } })
    };
    let ops = json!({
        "type": "array",
        "description": "Operations, all applied or none: set {path, value}, remove {path}, insert {path, value, before?}, move {path, before?}, rename {path, id}",
        "items": {
            "type": "object",
            "properties": {
                "op": { "type": "string", "enum": ["set", "remove", "insert", "move", "rename"] },
                "path": { "type": "string", "description": "Such as script/scenes/intro/fields/title or template/tokens/colors/ink" },
                "value": { "description": "Any JSON" },
                "before": { "type": "string" },
                "id": { "type": "string" },
            },
            "required": ["op", "path"],
        },
    });
    vec![
        tool(
            "guide",
            "How to write a film: what every film needs, and the names of the other parts. Read it before the first edit. With `topics`, those parts.",
            json!({ "topics": names("Such as [\"Motion\", \"Transitions\"]; [\"all\"] is everything, which is long") }),
            &[],
            true,
        ),
        tool(
            "new",
            "Makes a film to start from in a new or empty folder: a small one, or with `template` one that looks like the person's others.",
            json!({ "template": { "type": "string", "description": "As `templates` names it" } }),
            &[],
            false,
        ),
        tool(
            "get",
            "The outline of the film with its revision, scenes and times; or, with a path or several, values in full.",
            json!({ "path": { "type": "string", "description": "Such as script/scenes/intro" }, "paths": names("Several at once") }),
            &[],
            true,
        ),
        tool(
            "edit",
            "Changes the film. Answers with the new revision, all errors, the warnings you have not read yet, and what the program added to your operations; or with a conflict if someone else changed the same values.",
            json!({ "base": { "type": "string", "description": "The revision your operations were made for" }, "ops": ops,
                "show": numbers("Seconds of the film to see afterwards, in one picture, instead of calling `frame`"), "output": output }),
            &["base", "ops"],
            false,
        ),
        tool("check", "Everything that is wrong with the film. Errors stop a render.", json!({ "output": output }), &[], true),
        tool(
            "import",
            "Copies a video, picture, sound or font into the film's `assets` and answers with the path to write as `src`, its length and size.",
            json!({ "file": { "type": "string", "description": "Path of the file on this computer" },
                "user": { "type": "boolean", "description": "Into the person's library instead, for all films: only if they ask for it" } }),
            &["file"],
            false,
        ),
        tool(
            "add_language",
            "Adds a language with its outputs in one change. Texts that differ by language start as copies to translate, voices as plans.",
            json!({ "name": { "type": "string", "description": "Such as pl" }, "from": { "type": "string", "description": "Language to copy; the first one without it" } }),
            &["name"],
            false,
        ),
        tool(
            "add_format",
            "Adds a format such as 1080x1920 with its outputs and a first arrangement of every element, in one change. Look at `frame` for the new output and correct what does not fit.",
            json!({ "name": { "type": "string", "description": "Such as tall" }, "w": { "type": "integer" }, "h": { "type": "integer" },
                "from": { "type": "string", "description": "Format to start from; the first one without it" },
                "platforms": { "type": "array", "items": { "type": "string", "enum": platform::PLATFORMS.map(|about| about.key) },
                    "description": "The apps it is for. It is 1080x1920 then, without `w` and `h`, and what matters goes where their buttons and texts do not cover it. `-ad` is for advertisements, which more is laid over" } }),
            &["name"],
            false,
        ),
        tool(
            "assets",
            "Every video, picture, sound and font that the film can use: those in its folder, and those in the person's library, whose `src` begins with `user:`. `about` tells what a file is, and when to suggest it and when not.",
            json!({}),
            &[],
            true,
        ),
        tool(
            "describe",
            "The whole description of a file; with `text`, writes it. Free text, then `## Use when` and `## Not when`. Look at or listen to the file first.",
            json!({ "file": { "type": "string", "description": "As `assets` names it" }, "text": { "type": "string", "description": "An empty one takes the description away" } }),
            &["file"],
            false,
        ),
        tool(
            "suggest",
            "Leaves a file from `assets` at a moment of the film for the person to take or to leave, with the reason. Nothing is in the film until they add it.",
            json!({
                "src": { "type": "string", "description": "As `assets` names it" },
                "text": { "type": "string", "description": "Why it fits there, in a sentence in the person's language" },
                "scene": { "type": "string" },
                "from": { "type": "number", "description": "Second of the scene, or of the film without one, at which it should be heard or seen" },
                "role": { "type": "string", "enum": ["effect", "music"] },
            }),
            &["src", "text"],
            false,
        ),
        tool(
            "settle_suggestion",
            "Decides about a suggestion when the person told you to: `add` writes it into the film, `dismiss` leaves it, `wait` takes that back.",
            json!({ "id": { "type": "string", "description": "Such as s1" }, "do": { "type": "string", "enum": ["add", "dismiss", "wait"] } }),
            &["id", "do"],
            false,
        ),
        tool(
            "listen",
            "What can be heard in a file: silence at its ends, where the main part of music begins, stretches of speech, and the beats, in seconds.",
            json!({ "file": { "type": "string", "description": "Path in the film's folder, such as assets/track.mp3" } }),
            &["file"],
            true,
        ),
        tool(
            "look",
            "With `times` or a stretch: these moments of a video file in one picture, to find your way in a recording or to go through a film that was rendered, such as out/en-wide.mp4. Else a frame of a video or picture as it was recorded, with a scale of shares along its edges, and the boxes of the faces in it: what a `focus` that follows a face, a `box` around any other thing, and the `corners` of a surface for a `pin` are written from.",
            moments(json!({ "file": { "type": "string", "description": "Path in the film's folder, such as assets/talk.mp4" },
                "at": { "type": "number", "description": "Second of the file; 0 without it" },
                "area": numbers("Only this part, enlarged and with a finer scale: [x, y, w, h] in shares of the picture. Look at each corner of a surface like this") })),
            &["file"],
            true,
        ),
        tool(
            "tighten",
            "Cuts long pauses in speech out of a clip, which becomes several clips, and shortens the scene by as much.",
            json!({ "scene": { "type": "string" }, "clip": { "type": "string" },
                "pause": { "type": "number", "description": "Longest pause in seconds that stays; 0.5 without it" } }),
            &["scene", "clip"],
            false,
        ),
        tool(
            "beats",
            "Puts markers on the beat of a music track, to line cuts up with, in place of those made before.",
            json!({ "track": { "type": "string" }, "every": { "type": "integer", "minimum": 1, "description": "4 marks every fourth beat" }, "output": output }),
            &["track"],
            false,
        ),
        tool(
            "velocity",
            "Writes speed ramps for a clip or video of a scene from the beats of a track: slow on the beat, fast between, over at the same second of its file as before. For edits to music.",
            json!({ "scene": { "type": "string" }, "video": { "type": "string", "description": "Id of a clip or of a video element of the scene" },
                "track": { "type": "string", "description": "Id of the music in script/audio" },
                "slow": { "type": "number", "description": "Speed on the beat, 0.1 to 0.95; 0.4 without it" },
                "every": { "type": "integer", "description": "2 for every second beat" },
                "frames": { "type": "string", "enum": ["sharp", "blend", "flow"], "description": "flow, the usual one, makes new frames for the slow parts and takes longest" },
                "output": output }),
            &["scene", "video", "track"],
            false,
        ),
        tool(
            "transcribe",
            "Writes down what is said in a file, with the time of each word; with `scene`, in the voice of that scene, which then has exact captions and cues. Needs a program that a person installed: `speech_programs` tells which.",
            json!({ "file": { "type": "string" }, "scene": { "type": "string" }, "language": { "type": "string", "description": "Such as pl; the first one of the film without it" },
                "with": { "type": "string", "enum": ["tinyasr", "whisper", "kirinki"], "description": "The one in script/speech without it" } }),
            &[],
            false,
        ),
        tool(
            "speech_programs",
            "The programs that can write down speech, whether each is installed, and what has to be put where. Installing is for the person to decide.",
            json!({}),
            &[],
            true,
        ),
        tool(
            "timeline",
            "Everything over time in seconds of the film: scenes with their elements, clips and voices, the film's own elements, and sound, a line for each. With `scene`, one in full with all motion. What is not told is empty or false.",
            json!({ "output": output, "scene": { "type": "string" } }),
            &[],
            true,
        ),
        tool(
            "frame",
            "The film at a time in seconds; or several moments in one picture, each with its second and frame, which costs as much as one or two: every scene without a time, `times`, or a stretch to see a motion or a cut frame by frame. Look at a detail with `area`.",
            moments(json!({ "output": output, "at": { "type": "number", "description": "One moment, exactly as it will be exported" },
                "area": numbers("Only this part, larger: [x, y, w, h] in shares of the picture"),
                "size": { "type": "integer", "minimum": 64, "maximum": 1920, "description": "Longer side of the picture of one moment in pixels; 960 without it" } })),
            &[],
            true,
        ),
        tool(
            "render",
            "Exports the film as MP4 and answers when it is done. Only changed scenes are drawn again.",
            json!({
                "output": output,
                "folder": { "type": "string", "description": "Where to; `out` in the film's folder without it" },
                "name": { "type": "string", "description": "Name of the file; the name of the output without it" },
                "fps": { "type": "number", "description": "Frames per second, such as 60; those of the film without it" },
                "scale": { "type": "integer", "minimum": 1, "description": "2 turns 1920x1080 into 4K" },
                "encoder": { "type": "string", "enum": if cfg!(windows) { json!(["x264-quick", "x264", "lossless"]) } else { json!(["x264-quick", "x264", "vaapi", "lossless"]) } },
                "hdr": { "type": "boolean", "description": "Writes `<name>-hdr.mp4` instead: HEVC in HLG, in which HDR clips of a phone keep their bright parts. For YouTube and phones, and only worth it if `get` tells `hdr` of the output. Takes longer" },
                "surround": { "type": "boolean", "description": "Also writes `<name>-5.1.mp4`, the same picture with sound for six speakers: only for YouTube, Vimeo and televisions" },
            }),
            &[],
            false,
        ),
        tool(
            "history",
            "The changes after a revision, or the last 50, with who made them; or, with `seq`, one change in full with what it replaced.",
            json!({ "since": { "type": "string", "description": "A revision" }, "seq": { "type": "integer", "description": "Number of a change" } }),
            &[],
            true,
        ),
        tool(
            "undo",
            "Takes back one change by its number from `history`, if what it wrote is still there.",
            json!({ "seq": { "type": "integer" } }),
            &["seq"],
            false,
        ),
        tool(
            "effects",
            "Every effect, transition, mask, ease and blend mode that a film can use, by name and what it is. With `names`, what these take, with usual values and limits; with `word`, the same of all that fit one such as \"blur\" or \"noise\".",
            json!({ "names": names("Such as [\"glow\", \"crossfade\"]"), "word": { "type": "string" } }),
            &[],
            true,
        ),
        tool(
            "platforms",
            "The apps that a format can be checked for, with the parts of the picture that each covers and the box it leaves free, in shares.",
            json!({}),
            &[],
            true,
        ),
        tool(
            "skills",
            "How the person wants you to work on this film: the skills it has (`chosen`) and the others there are. With `name`, the whole text of one; with `file`, another file of it. Read the chosen ones before you begin.",
            json!({ "name": { "type": "string" }, "file": { "type": "string", "description": "As `files` of the skill names it" } }),
            &[],
            true,
        ),
        tool("styles", "The person's styles: how a film can look and sound, each with its colours and fonts.", json!({}), &[], true),
        tool(
            "apply_style",
            "Gives the film a style in one change: colours, fonts, text styles, motions, look and sound. What has the same name is replaced, the rest stays. Look at `frame` afterwards.",
            json!({ "name": { "type": "string", "description": "As `styles` names it" } }),
            &["name"],
            false,
        ),
        tool(
            "save_style",
            "Keeps how this film looks and sounds in the person's library, for their other films. Only if they ask for it.",
            json!({ "name": { "type": "string" }, "about": { "type": "string", "description": "What it is like and for what films, in a sentence" }, "output": output,
                "replace": { "type": "boolean", "description": "In place of the style of this name" } }),
            &["name"],
            false,
        ),
        tool("templates", "The person's templates: films from which `new` can begin, each with its layouts, formats and colours. Look here before you begin a film for a brand or a series.", json!({}), &[], true),
        tool(
            "save_template",
            "Keeps this film as a template in the person's library: its look, layouts, logo and music, and some scenes as examples. Left out are the brief, notes, recorded voices, and what is timed to seconds of this film, which `left_out` names. Only if they ask for it.",
            json!({ "name": { "type": "string" }, "about": { "type": "string", "description": "For what films it is, in a sentence" },
                "scenes": names("Ids of the scenes that every new film begins with, such as its intro and outro; with their clips. Without it the first one of each layout, without clips"),
                "replace": { "type": "boolean", "description": "In place of the template of this name, which is kept in the folder that `before` tells" } }),
            &["name"],
            false,
        ),
        tool(
            "open",
            "Opens the film in the editor for the person, who can change it there and write notes to you, and answers with its address. The editor ends with this server.",
            json!({}),
            &[],
            false,
        ),
        tool(
            "notes",
            "What the person wants done or corrected: notes that are not done, each with its place, its paths in the film and a picture of its moment, a message, and what they changed by hand since they last wrote. With `wait` it answers when they send something in the editor.",
            json!({ "wait": { "type": "number", "description": "Seconds to wait at most, such as 50. Many programs end a call after a minute" } }),
            &[],
            true,
        ),
        tool(
            "answer_note",
            "Answers a note in one or two sentences, in its language. It counts as done unless `done` is false: for a question, or if it cannot be done.",
            json!({ "id": { "type": "string", "description": "Such as n1" }, "text": { "type": "string" }, "done": { "type": "boolean" } }),
            &["id", "text"],
            false,
        ),
        tool(
            "add_note",
            "Leaves a note for the person in the editor, such as a question about a scene.",
            json!({
                "text": { "type": "string" },
                "scene": { "type": "string" },
                "item": {
                    "type": "object",
                    "properties": { "kind": { "type": "string", "enum": ["element", "clip", "voice", "audio"] }, "id": { "type": "string" } },
                    "required": ["kind"],
                },
                "from": { "type": "number", "description": "Seconds from the start of the scene, or of the film without one" },
                "to": { "type": "number" },
                "output": output,
            }),
            &["text"],
            false,
        ),
        tool("remove_note", "Deletes a note.", json!({ "id": { "type": "string" } }), &["id"], false),
    ]
}

fn call(project: Option<&Path>, name: &str, arguments: &Value, read: &mut BTreeMap<PathBuf, Vec<Value>>) -> Result<Vec<Value>> {
    let word = |key: &str| arguments[key].as_str();
    match name {
        "guide" => {
            let topics = listed(&arguments["topics"]);
            let topics: Vec<&str> = topics.iter().map(String::as_str).collect();
            let told = if topics.is_empty() { brief::first_guide(&app::guide()) } else { app::guide_to(&topics)? };
            return Ok(vec![text(&json!(told))]);
        }
        "effects" => {
            let told = match (listed(&arguments["names"]), word("word")) {
                (names, _) if !names.is_empty() => brief::of_names(app::effects(None), &names)?,
                (_, None) => brief::names(&app::effects(None)),
                (_, word) => app::effects(word),
            };
            return Ok(vec![text(&told)]);
        }
        "templates" => return Ok(vec![text(&app::templates())]),
        "platforms" => return Ok(vec![text(&app::platforms())]),
        "styles" => return Ok(vec![text(&app::styles())]),
        _ => {}
    }
    let dir = folder(project, arguments)?;
    let output = word("output");
    let told = match name {
        "new" => app::create_from(&dir, word("template"))?,
        "get" => match listed(&arguments["paths"]) {
            paths if paths.is_empty() => app::get(&dir, word("path"))?,
            paths => app::values(&dir, &paths.into_iter().chain(word("path").map(String::from)).collect::<Vec<_>>())?,
        },
        "save_template" => {
            let name = word("name").context("`name` is missing")?;
            app::save_template(&dir, name, word("about"), &listed(&arguments["scenes"]), arguments["replace"] == true)?
        }
        "edit" => app::edit(&dir, word("base").context("`base` is missing")?, arguments["ops"].clone(), Author::Agent)?,
        "check" => app::check(&dir, output)?,
        "import" => app::import(&dir, &system::given(word("file").context("`file` is missing")?), arguments["user"] == true)?,
        "assets" => app::assets(&dir)?,
        "skills" => match word("name") {
            None => app::skills(&dir, false)?,
            Some(name) => app::skill(&dir, name, word("file"), false)?,
        },
        "apply_style" => app::apply_style(&dir, word("name").context("`name` is missing")?, Author::Agent)?,
        "save_style" => {
            app::save_style(&dir, word("name").context("`name` is missing")?, output, word("about"), arguments["replace"] == true)?
        }
        "describe" => app::describe(&dir, word("file").context("`file` is missing")?, word("text"))?,
        "suggest" => app::suggest(&dir, arguments)?,
        "settle_suggestion" => {
            let (id, what) = (word("id").context("`id` is missing")?, word("do").context("`do` is missing")?);
            app::settle_suggestion(&dir, id, what, Author::Agent)?
        }
        "add_language" => app::add_language(&dir, word("name").context("`name` is missing")?, word("from"), Author::Agent)?,
        "add_format" => {
            let side = |key: &str| arguments[key].as_u64().map(|n| n as usize).with_context(|| format!("`{key}` is missing"));
            let platforms = listed(&arguments["platforms"]);
            let size = if arguments["w"].is_null() && !platforms.is_empty() { None } else { Some((side("w")?, side("h")?)) };
            app::add_format(&dir, word("name").context("`name` is missing")?, size, word("from"), &platforms, Author::Agent)?
        }
        "listen" => app::listen(&dir, word("file").context("`file` is missing")?)?,
        "look" => {
            let (file, part, moments) = (word("file").context("`file` is missing")?, area(arguments)?, moments(arguments)?);
            if moments.are_several() {
                return Ok(vec![image(&app::looked_through(&dir, file, &moments, part)?)]);
            }
            let (told, picture) = app::looked(&dir, file, moments.at.unwrap_or(0.0), MEASURED, part)?;
            return Ok(vec![text(&told), image(&picture)]);
        }
        "tighten" => {
            let (scene, clip) = (word("scene").context("`scene` is missing")?, word("clip").context("`clip` is missing")?);
            app::tighten(&dir, scene, clip, arguments["pause"].as_f64().unwrap_or(app::PAUSE), Author::Agent)?
        }
        "beats" => {
            let every = arguments["every"].as_u64().unwrap_or(1) as usize;
            app::beats(&dir, word("track").context("`track` is missing")?, every, output, Author::Agent)?
        }
        "velocity" => {
            let given = |key: &str| word(key).with_context(|| format!("`{key}` is missing"));
            let frames = serde_json::from_value(json!(word("frames").unwrap_or("flow"))).context("`frames` is sharp, blend or flow")?;
            let every = arguments["every"].as_u64().unwrap_or(1) as usize;
            let how = app::Velocity { slow: arguments["slow"].as_f64().unwrap_or(0.4), every, frames };
            app::velocity(&dir, given("scene")?, given("video")?, given("track")?, how, output, Author::Agent)?
        }
        "transcribe" => app::transcribe(&dir, app::spoken(word("file"), word("scene"))?, word("language"), word("with"), Author::Agent)?,
        "speech_programs" => app::programs(Some(&dir))?,
        "timeline" => brief::timeline(app::timeline(&dir, output)?, word("scene"))?,
        "frame" => {
            let longest = arguments["size"].as_u64().map_or(LONGEST, |size| size.clamp(64, 1920) as usize);
            return Ok(vec![image(&app::picture(&dir, output, &moments(arguments)?, longest, area(arguments)?)?)]);
        }
        "render" => {
            let scale = arguments["scale"].as_u64().unwrap_or(1) as usize;
            let encoder = Export::encoder(word("encoder"), arguments["hdr"] == true)?;
            let how = Export {
                encoder,
                scale,
                fps: arguments["fps"].as_f64(),
                name: word("name").map(String::from),
                surround: arguments["surround"] == true,
            };
            app::render(&dir, output, word("folder").map(Path::new), &how, &|_| ())?
        }
        "history" if arguments["seq"].is_u64() => app::change(&dir, arguments["seq"].as_u64().unwrap_or_default())?,
        "history" => app::history(&dir, word("since"), app::RECENT)?,
        "undo" => app::undo(&dir, arguments["seq"].as_u64().context("`seq` is missing")?, Author::Agent)?,
        "notes" => return Ok(with_pictures(&dir, app::notes(&dir)?)),
        "answer_note" => {
            let (id, words) = (word("id").context("`id` is missing")?, word("text").context("`text` is missing")?);
            app::answer_note(&dir, id, words, By::Agent, arguments["done"] != false)?
        }
        "add_note" => {
            let mut note = arguments.clone();
            note.as_object_mut().map(|note| note.remove("project"));
            app::add_note(&dir, note, By::Agent)?
        }
        "remove_note" => app::remove_notes(&dir, &[word("id").context("`id` is missing")?.into()])?,
        _ => unreachable!("every tool is handled"),
    };
    let read = read.entry(dir.clone()).or_default();
    let told = if name == "check" { brief::check(told, read) } else { brief::change(told, &arguments["ops"], read) };
    let mut content = vec![text(&told)];
    if name == "edit" && !arguments["show"].is_null() {
        let shown = Moments { times: numbers(&arguments["show"], "show")?, ..Moments::default() };
        // The change is made, so a picture that fails must not look like a failed edit.
        content.push(match app::picture(&dir, output, &shown, LONGEST, None) {
            Ok(picture) => image(&picture),
            Err(e) => text(&json!(format!("The change is made, but there is no picture: {e:#}"))),
        });
    }
    Ok(content)
}

fn numbers(value: &Value, name: &str) -> Result<Vec<f64>> {
    let all = if value.is_null() { Some(Vec::new()) } else { serde_json::from_value(value.clone()).ok() };
    all.with_context(|| format!("`{name}` is a list of seconds, such as [1, 2.5]"))
}

fn moments(arguments: &Value) -> Result<Moments> {
    let number = |key: &str| arguments[key].as_f64();
    Ok(Moments {
        at: number("at"),
        times: numbers(&arguments["times"], "times")?,
        from: number("from"),
        to: number("to"),
        every: number("every"),
    })
}

fn area(arguments: &Value) -> Result<Option<[f64; 4]>> {
    let area = Some(&arguments["area"]).filter(|area| !area.is_null()).map(|area| serde_json::from_value(area.clone()));
    area.transpose().context("`area` is [x, y, w, h] in shares of the picture")
}

fn listed(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect()
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for part in bytes.chunks(3) {
        let bits = part.iter().chain([&0, &0]).take(3).fold(0u32, |bits, byte| bits << 8 | u32::from(*byte));
        for i in 0..4 {
            let letter = LETTERS[(bits >> (18 - 6 * i) & 63) as usize];
            text.push(if i <= part.len() { letter as char } else { '=' });
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::base64;

    #[test]
    fn base64_of_every_length() {
        assert_eq!(["", "f", "fo", "foo", "foob"].map(|s| base64(s.as_bytes())), ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg=="]);
    }
}
