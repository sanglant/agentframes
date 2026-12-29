//! The actions of a project as MCP tools: JSON-RPC over standard input and output, one message per line.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::{json, Value};

use crate::app;
use crate::project::film::Export;
use crate::project::history::Author;

/// Newest first. A client that asks for another one gets the first and decides.
const VERSIONS: [&str; 4] = ["2025-06-18", "2025-03-26", "2024-11-05", "2025-11-25"];
/// Wide enough to judge a picture, small enough for a model to take.
const WIDTH: usize = 1280;

const INSTRUCTIONS: &str = "AgentFrames makes videos from two JSON files: a script (scenes, texts, clips, voice, music) and a template (colours, layouts, motion). Read `guide` once before you write or change a film. Then: `get` for the outline and its revision, `edit` with operations for that revision, `check` for problems, `frame` to look at the result, `render` for the MP4. A person may have the same film open in the editor and sees your changes at once; on a conflict read the value again and decide.";

/// Answers until the input ends.
pub fn serve(project: Option<&Path>) -> Result<()> {
    let (input, mut output) = (std::io::stdin().lock(), std::io::stdout().lock());
    for line in input.lines() {
        let line = line.context("standard input")?;
        if line.trim().is_empty() {
            continue;
        }
        let answer = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(all)) => {
                let answers: Vec<Value> = all.iter().filter_map(|message| answer(project, message)).collect();
                (!answers.is_empty()).then_some(Value::Array(answers))
            }
            Ok(message) => answer(project, &message),
            Err(e) => Some(problem(&Value::Null, -32700, &format!("not JSON: {e}"))),
        };
        if let Some(answer) = answer {
            writeln!(output, "{answer}").and_then(|()| output.flush()).context("standard output")?;
        }
    }
    Ok(())
}

fn problem(id: &Value, code: i32, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// The answer to one message; a notification has none.
pub fn answer(project: Option<&Path>, message: &Value) -> Option<Value> {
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
            match call(project, name, &params["arguments"]) {
                Ok(content) => json!({ "content": content }),
                Err(e) => json!({ "content": [text(&app::failure(&e))], "isError": true }),
            }
        }
        _ => return Some(problem(id, -32601, &format!("there is no method \"{method}\""))),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn text(told: &Value) -> Value {
    json!({ "type": "text", "text": told.as_str().map_or_else(|| told.to_string(), String::from) })
}

fn tools(has_project: bool) -> Vec<Value> {
    let folder = json!({ "type": "string", "description": "Folder of the film. Without it, the one the server was started with." });
    let output = json!({ "type": "string", "description": "Name of an output such as \"en-wide\"" });
    let tool = |name: &str, description: &str, properties: Value, required: &[&str], is_read_only: bool| {
        let mut properties = properties;
        let mut required: Vec<&str> = required.to_vec();
        if name != "guide" {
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
        tool("guide", "How to write a film: both files, all elements, operations and findings. Read it before the first edit.", json!({}), &[], true),
        tool("new", "Makes a small film to start from in a new or empty folder.", json!({}), &[], false),
        tool(
            "get",
            "The outline of the film with its revision, scenes and times; or, with a path, one value in full.",
            json!({ "path": { "type": "string", "description": "Such as script/scenes/intro" } }),
            &[],
            true,
        ),
        tool(
            "edit",
            "Changes the film. Answers with the new revision and everything that is wrong with the film afterwards, or with a conflict if someone else changed the same values.",
            json!({ "base": { "type": "string", "description": "The revision your operations were made for" }, "ops": ops }),
            &["base", "ops"],
            false,
        ),
        tool("check", "Everything that is wrong with the film. Errors stop a render.", json!({ "output": output }), &[], true),
        tool(
            "import",
            "Copies a video, picture, sound or font into the film's `assets` and answers with the path to write as `src`, its length and size.",
            json!({ "file": { "type": "string", "description": "Path of the file on this computer" } }),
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
                "from": { "type": "string", "description": "Format to start from; the first one without it" } }),
            &["name", "w", "h"],
            false,
        ),
        tool("assets", "Every video, picture, sound and font the film's folder has.", json!({}), &[], true),
        tool(
            "listen",
            "What can be heard in a file: silence at its ends, where the main part of music begins, stretches of speech, and the beats, in seconds.",
            json!({ "file": { "type": "string", "description": "Path in the film's folder, such as assets/track.mp3" } }),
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
            "Everything over time in seconds of the film: scenes with their elements, clips and voices, the film's own elements, and sound.",
            json!({ "output": output }),
            &[],
            true,
        ),
        tool(
            "frame",
            "A picture of the film at a time in seconds, or one of every scene without a time.",
            json!({ "output": output, "at": { "type": "number", "description": "Seconds from the start of the film" } }),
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
                "encoder": { "type": "string", "enum": ["x264-quick", "x264", "vaapi", "lossless"] },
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
    ]
}

fn call(project: Option<&Path>, name: &str, arguments: &Value) -> Result<Vec<Value>> {
    let word = |key: &str| arguments[key].as_str();
    if name == "guide" {
        return Ok(vec![text(&json!(app::GUIDE))]);
    }
    let given = word("project").map(|given| project.map_or_else(|| PathBuf::from(given), |project| project.join(given)));
    let dir = given.or_else(|| project.map(Path::to_path_buf)).context("`project` is missing: the folder of the film")?;
    let output = word("output");
    let told = match name {
        "new" => app::create(&dir)?,
        "get" => app::get(&dir, word("path"))?,
        "edit" => app::edit(&dir, word("base").context("`base` is missing")?, arguments["ops"].clone(), Author::Agent)?,
        "check" => app::check(&dir, output)?,
        "import" => app::import(&dir, Path::new(word("file").context("`file` is missing")?))?,
        "assets" => app::assets(&dir)?,
        "add_language" => app::add_language(&dir, word("name").context("`name` is missing")?, word("from"), Author::Agent)?,
        "add_format" => {
            let side = |key: &str| arguments[key].as_u64().map(|n| n as usize).with_context(|| format!("`{key}` is missing"));
            app::add_format(&dir, word("name").context("`name` is missing")?, (side("w")?, side("h")?), word("from"), Author::Agent)?
        }
        "listen" => app::listen(&dir, word("file").context("`file` is missing")?)?,
        "tighten" => {
            let (scene, clip) = (word("scene").context("`scene` is missing")?, word("clip").context("`clip` is missing")?);
            app::tighten(&dir, scene, clip, arguments["pause"].as_f64().unwrap_or(app::PAUSE), Author::Agent)?
        }
        "beats" => {
            let every = arguments["every"].as_u64().unwrap_or(1) as usize;
            app::beats(&dir, word("track").context("`track` is missing")?, every, output, Author::Agent)?
        }
        "transcribe" => app::transcribe(&dir, app::spoken(word("file"), word("scene"))?, word("language"), word("with"), Author::Agent)?,
        "speech_programs" => app::programs(Some(&dir))?,
        "timeline" => app::timeline(&dir, output)?,
        "frame" => {
            let picture = app::picture(&dir, output, arguments["at"].as_f64(), WIDTH)?;
            return Ok(vec![json!({ "type": "image", "data": base64(&picture), "mimeType": "image/jpeg" })]);
        }
        "render" => {
            let scale = arguments["scale"].as_u64().unwrap_or(1) as usize;
            let encoder = word("encoder").unwrap_or("x264-quick").into();
            let how = Export { encoder, scale, fps: arguments["fps"].as_f64(), name: word("name").map(String::from) };
            app::render(&dir, output, word("folder").map(Path::new), &how, &|_| ())?
        }
        "history" if arguments["seq"].is_u64() => app::change(&dir, arguments["seq"].as_u64().unwrap_or_default())?,
        "history" => app::history(&dir, word("since"), app::RECENT)?,
        "undo" => app::undo(&dir, arguments["seq"].as_u64().context("`seq` is missing")?, Author::Agent)?,
        _ => unreachable!("every tool is handled"),
    };
    Ok(vec![text(&told)])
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
