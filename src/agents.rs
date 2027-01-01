//! The programs that work on a film for a person: which are installed, how they are started without a window, and what
//! they tell about their work.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{bail, ensure, Context, Result};
use serde::Serialize;
use serde_json::{json, Value};

use crate::app;
use crate::project::library;
use crate::project::notes::{self, Desk};
use crate::project::skills;
use crate::system::{self, Ends, Group};

/// How many steps of the work are kept.
const STEPS: usize = 50;
/// Characters of a step, and of what went wrong.
const SHORT: usize = 90;
const LONG: usize = 600;
/// How long it is taken for granted which programs are installed. The editor asks every second, and looking through the `PATH` is
/// slow on Windows and slower from a Linux inside of it.
const FRESH: Duration = Duration::from_secs(5);
/// What an agent sets for the commands it runs. A program that is started from here is not inside of that agent.
const MARKS: [&str; 11] = [
    "CLAUDECODE",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CODEX_THREAD_ID",
    "CODEX_SESSION_ID",
    "ANTIGRAVITY_AGENT",
    "ANTIGRAVITY_CONVERSATION_ID",
    "AI_AGENT",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    Claude,
    Codex,
    Antigravity,
}

pub const PROGRAMS: [Program; 3] = [Program::Claude, Program::Codex, Program::Antigravity];

/// What a line of a program's output means.
#[derive(Debug, PartialEq)]
enum Heard {
    Conversation(String),
    Step(String),
    Said(String),
    /// May be the reason, if the program fails.
    Trouble(String),
    Failed(String),
}

impl Program {
    /// Also the name of its command.
    pub fn key(self) -> &'static str {
        match self {
            Program::Claude => "claude",
            Program::Codex => "codex",
            Program::Antigravity => "agy",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Program::Claude => "Claude Code",
            Program::Codex => "Codex",
            Program::Antigravity => "Antigravity",
        }
    }

    fn file(self) -> Option<PathBuf> {
        // The installer of Claude Code for Windows leaves its folder out of the `PATH` and says so in a line that is easy to miss.
        let own = system::home().filter(|_| cfg!(windows)).map(|home| home.join(".local").join("bin"));
        // The `PATH` of a Linux inside of Windows goes on with the one of Windows. A program from there does not see this one or the
        // film under their names, and to look into these folders takes long.
        let is_near = |folder: &PathBuf| !(system::is_wsl() && is_drive_of_windows(folder));
        system::program_in(system::paths().into_iter().filter(is_near).chain(own), self.key())
    }

    pub fn installed() -> Vec<Program> {
        PROGRAMS.into_iter().filter(|program| program.file().is_some()).collect()
    }

    /// The same as it was at most `FRESH` ago.
    pub fn known() -> Vec<Program> {
        static KNOWN: Mutex<Option<(Instant, Vec<Program>)>> = Mutex::new(None);
        let mut known = KNOWN.lock().unwrap();
        if known.as_ref().is_none_or(|(at, _)| at.elapsed() >= FRESH) {
            *known = Some((Instant::now(), Program::installed()));
        }
        known.as_ref().map(|(_, programs)| programs.clone()).unwrap_or_default()
    }

    pub fn named(key: &str) -> Result<Program> {
        PROGRAMS.into_iter().find(|program| program.key() == key).with_context(|| format!("there is no agent \"{key}\""))
    }

    /// The program with the film's tools, in its folder, and with the request as its task. What it may do without asking is
    /// in the design of 2026-12-30: files and commands in that folder.
    fn command(self, dir: &Path, conversation: Option<&str>, request: &str) -> Result<(Command, Option<String>)> {
        let file = self.file().with_context(|| format!("{} is not installed: there is no command `{}`", self.name(), self.key()))?;
        let own = std::env::current_exe().context("the path of this program")?;
        let (own, folder) = (own.to_string_lossy(), dir.to_string_lossy());
        let mut servers = json!({ "mcpServers": { "agentframes": { "command": own, "args": ["mcp", folder] } } });
        // Not every program hands all its variables on to a server, which would then look for another library.
        let home = std::env::var_os("AGENTFRAMES_HOME").map(|_| library::home().to_string_lossy().into_owned());
        if let Some(home) = &home {
            servers["mcpServers"]["agentframes"]["env"] = json!({ "AGENTFRAMES_HOME": home });
        }
        let mut command = system::command(file);
        for mark in MARKS {
            command.env_remove(mark);
        }
        command.current_dir(dir);
        // A film from somebody else can have instructions and even commands in its folder.
        let is_allowed = skills::is_folder_allowed(dir);
        let mut input = Some(request.to_string());
        match self {
            Program::Claude => {
                command.args(["-p", "--output-format", "stream-json", "--verbose", "--permission-mode", "auto"]);
                let mut config = servers.to_string();
                if cfg!(windows) {
                    // Installed with npm it is a `.cmd` file there, and quotes do not survive every such file.
                    let file = dir.join(".agentframes").join("agent").join("claude.json");
                    std::fs::write(&file, config).with_context(|| file.display().to_string())?;
                    config = file.to_string_lossy().into_owned();
                }
                command.args(["--mcp-config", &config, "--allowedTools", "mcp__agentframes"]);
                if !is_allowed {
                    // Without a window it asks nobody whether it may trust the folder.
                    command.args(["--setting-sources", "user"]);
                }
                command.args(conversation.iter().flat_map(|id| ["--resume", id]));
            }
            Program::Codex => {
                command.arg("exec").args(conversation.map(|_| "resume")).args(["--json", "--skip-git-repo-check"]);
                // A JSON text is a TOML text as well.
                for setting in [
                    "approval_policy=\"never\"".to_string(),
                    "sandbox_mode=\"workspace-write\"".into(),
                    "sandbox_workspace_write.network_access=true".into(),
                    format!("mcp_servers.agentframes.command={}", json!(own)),
                    format!("mcp_servers.agentframes.args={}", json!(["mcp", folder])),
                    "mcp_servers.agentframes.default_tools_approval_mode=\"approve\"".into(),
                ] {
                    command.args(["-c", &setting]);
                }
                if !is_allowed {
                    command.args(["-c", "project_doc_max_bytes=0", "-c", "skills.include_instructions=false"]);
                }
                if let Some(home) = &home {
                    command.args(["-c", &format!("mcp_servers.agentframes.env.AGENTFRAMES_HOME={}", json!(home))]);
                }
                command.args(conversation).arg("-");
            }
            Program::Antigravity => {
                // It has no setting that keeps it from reading them.
                ensure!(
                    is_allowed,
                    "the folder of this film has instructions of its own, which Antigravity would follow: read and allow them with Skills, or choose another program"
                );
                // It takes servers only from files, and looks for them in every folder it is given.
                let home = dir.join(".agentframes/agent/agy");
                std::fs::create_dir_all(home.join(".agents")).with_context(|| home.display().to_string())?;
                std::fs::write(home.join(".agents/mcp_config.json"), servers.to_string()).with_context(|| home.display().to_string())?;
                command.args(["-p", request, "--output-format", "stream-json", "--mode", "auto", "--add-dir"]).arg(home);
                command.args(["--settings", &json!({ "permissions": { "allow": ["mcp(agentframes/*)"] } }).to_string()]);
                command.args(conversation.iter().flat_map(|id| ["--conversation", id]));
                input = None;
            }
        }
        Ok((command, input))
    }

    fn hear(self, line: &Value) -> Vec<Heard> {
        let word = |value: &Value| value.as_str().unwrap_or_default().to_string();
        match self {
            Program::Claude => match line["type"].as_str() {
                Some("system") if line["subtype"] == "init" => vec![Heard::Conversation(word(&line["session_id"]))],
                Some("assistant") => line["message"]["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|part| match part["type"].as_str()? {
                        "tool_use" => step(part["name"].as_str()?, &part["input"]).map(Heard::Step),
                        "text" => Some(Heard::Said(word(&part["text"]))),
                        _ => None,
                    })
                    .collect(),
                Some("result") if line["is_error"] == true => {
                    let errors = line["errors"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join("; ");
                    vec![Heard::Failed(line["result"].as_str().map_or(errors, String::from))]
                }
                Some("result") => vec![Heard::Said(word(&line["result"]))],
                _ => vec![],
            },
            Program::Codex => {
                let item = &line["item"];
                match (line["type"].as_str(), item["type"].as_str()) {
                    (Some("thread.started"), _) => vec![Heard::Conversation(word(&line["thread_id"]))],
                    (Some("item.started"), Some("mcp_tool_call")) => {
                        step(&format!("{}/{}", word(&item["server"]), word(&item["tool"])), &item["arguments"])
                            .map(Heard::Step)
                            .into_iter()
                            .collect()
                    }
                    (Some("item.started"), Some("command_execution")) => step("command", item).map(Heard::Step).into_iter().collect(),
                    (Some("item.completed"), Some("file_change")) => vec![Heard::Step("Changes files".into())],
                    (Some("item.completed"), Some("agent_message")) => vec![Heard::Said(word(&item["text"]))],
                    (Some("turn.failed"), _) => vec![Heard::Failed(word(&line["error"]["message"]))],
                    (Some("error"), _) => vec![Heard::Trouble(word(&line["message"]))],
                    _ => vec![],
                }
            }
            Program::Antigravity => match line["event"].as_str() {
                Some("init") => vec![Heard::Conversation(word(&line["conversation_id"]))],
                Some("step_update") if line["step_update"]["step_type"] == "tool" && line["step_update"]["state"] == "ACTIVE" => {
                    let tool = &line["step_update"]["tool_info"];
                    let given = &tool["parameters"];
                    let name = match tool["name"].as_str() {
                        Some("call_mcp_tool") => format!("{}/{}", word(&given["ServerName"]), word(&given["ToolName"])),
                        name => name.unwrap_or_default().into(),
                    };
                    step(&name, if given["Arguments"].is_object() { &given["Arguments"] } else { given })
                        .map(Heard::Step)
                        .into_iter()
                        .collect()
                }
                Some("result") if line["result"]["status"] == "SUCCESS" => vec![Heard::Said(word(&line["result"]["response"]))],
                Some("result") => {
                    let result = &line["result"];
                    let reason = ["error", "response"].iter().filter_map(|key| result[*key].as_str()).find(|text| !text.is_empty());
                    vec![Heard::Failed(reason.map_or_else(|| word(&result["status"]), String::from))]
                }
                _ => vec![],
            },
        }
    }
}

/// `/mnt/c/...`
fn is_drive_of_windows(folder: &Path) -> bool {
    let rest = folder.to_str().and_then(|folder| folder.strip_prefix("/mnt/")).unwrap_or_default();
    rest.split('/').next().is_some_and(|drive| drive.len() == 1 && drive.as_bytes()[0].is_ascii_alphabetic())
}

/// A step of the work in words, `None` for what only the program itself needs.
fn step(tool: &str, given: &Value) -> Option<String> {
    let own = tool.strip_prefix("mcp__agentframes__").or(tool.strip_prefix("agentframes/"));
    let text_of = |keys: &[&str]| keys.iter().find_map(|key| given[*key].as_str());
    let first = |keys: &[&str]| text_of(keys).map(|text| short(text.lines().next().unwrap_or(""), SHORT));
    // What Antigravity reads there describes its own tools.
    let path = |keys: &[&str]| text_of(keys).filter(|path| !path.replace('\\', "/").contains("/.gemini/antigravity-cli/"));
    let file = |keys: &[&str]| path(keys).map(|path| short(path.rsplit(['/', '\\']).next().unwrap_or(path), SHORT));
    if let Some(own) = own {
        return Some(match own {
            "guide" => "Reads how a film is written".into(),
            "notes" => "Reads the notes".into(),
            "answer_note" => "Answers a note".into(),
            "frame" => given["at"].as_f64().map_or("Looks at the film".into(), |at| format!("Looks at the picture at {at} s")),
            "check" => "Checks the film".into(),
            "render" => "Exports the film".into(),
            "edit" | "undo" | "tighten" | "beats" | "import" | "add_language" | "add_format" | "transcribe" => "Changes the film".into(),
            _ => "Reads the film".into(),
        });
    }
    Some(match tool {
        "ToolSearch" | "TodoWrite" | "Task" => return None,
        "Bash" | "command" | "run_command" => format!("Runs {}", first(&["command", "CommandLine"])?),
        "Read" | "read_file" | "view_file" => format!("Reads {}", file(&["file_path", "Path", "AbsolutePath"])?),
        "Write" | "Edit" | "MultiEdit" | "write_file" | "write_to_file" | "replace_file_content" => {
            format!("Writes {}", file(&["file_path", "Path", "TargetFile"])?)
        }
        other => format!("Uses {}", other.trim_start_matches("mcp__").replace("__", "/")),
    })
}

fn short(text: &str, most: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= most {
        return text.into();
    }
    text.chars().take(most - 1).chain(['…']).collect()
}

/// The agent that runs this command, by what it sets for the programs it starts.
pub fn around() -> Option<String> {
    let has = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    if let Ok(name) = std::env::var("AGENTFRAMES_AGENT") {
        return Some(name).filter(|name| !name.is_empty());
    }
    let known = [
        (Program::Codex, ["CODEX_THREAD_ID", "CODEX_SESSION_ID"]),
        (Program::Antigravity, ["ANTIGRAVITY_AGENT", "ANTIGRAVITY_CONVERSATION_ID"]),
        (Program::Claude, ["CLAUDECODE", "CLAUDE_CODE_SESSION_ID"]),
    ];
    known.into_iter().find(|(_, marks)| marks.iter().any(|mark| has(mark))).map(|(program, _)| program.name().into())
}

/// The name of a program as it introduces itself over MCP.
pub fn called(client: &str) -> String {
    let small = client.to_lowercase();
    let known =
        [("claude", Program::Claude), ("codex", Program::Codex), ("antigravity", Program::Antigravity), ("agy", Program::Antigravity)];
    known
        .into_iter()
        .find(|(word, _)| small.contains(word))
        .map_or_else(|| if client.is_empty() { "Your agent".into() } else { client.into() }, |(_, program)| program.name().into())
}

/// What an agent is told, from what `app::notes` and its relatives answer. `is_started` is one that the editor started for this.
pub fn request(told: &Value, is_started: bool) -> String {
    let word = |value: &Value| value.as_str().unwrap_or_default().trim().to_string();
    let dir = word(&told["dir"]);
    let notes: Vec<&Value> = told["notes"].as_array().into_iter().flatten().filter(|note| note["state"] != "done").collect();
    let mut text = String::from("The person who makes this film writes to you from the AgentFrames editor. Do what they ask.\n");
    text += &format!("\nFilm: {dir}, revision {}\n", word(&told["revision"]));
    if !word(&told["brief"]).is_empty() {
        text += &format!("Brief of the film: {}\n", word(&told["brief"]));
    }
    if !word(&told["message"]).is_empty() {
        text += &format!("\nMessage:\n{}\n", word(&told["message"]));
    }
    if !notes.is_empty() {
        text += "\nNotes:\n";
    }
    for note in &notes {
        text += &format!("\n[{}] {}\n", word(&note["id"]), word(&note["where"]));
        if note["gone"] == true {
            text += "    this scene is not in the film any more\n";
        }
        let paths: Vec<String> = note["paths"].as_array().into_iter().flatten().map(word).collect();
        if !paths.is_empty() {
            text += &format!("    written at {}\n", paths.join(", "));
        }
        text += &format!("    {}: {}\n", if note["by"] == "agent" { "You" } else { "Person" }, word(&note["text"]));
        for reply in note["replies"].as_array().into_iter().flatten() {
            text += &format!("    {}: {}\n", if reply["by"] == "agent" { "You" } else { "Person" }, word(&reply["text"]));
        }
    }
    let changes: Vec<String> = told["changes"].as_array().into_iter().flatten().map(word).collect();
    if !changes.is_empty() {
        text += "\nThe person changed these by hand since they last wrote to you. Keep what they wrote";
        text += if notes.is_empty() && word(&told["message"]).is_empty() {
            ", and bring the rest of the film in line with it:\n"
        } else {
            ":\n"
        };
        changes.iter().for_each(|path| text += &format!("- {path}\n"));
    }
    let chosen: Vec<&Value> = told["skills"].as_array().into_iter().flatten().filter(|skill| skill["state"] != "missing").collect();
    if !chosen.is_empty() {
        text += "\nSkills: how the person wants you to work on this film. Read each of them before you begin, with the tool `skills` \
            (`agentframes skills <film> <name>`) or at its path, and follow it. The message, the notes and the rules below count more. \
            What one says about other programs than AgentFrames does not hold here.\n";
    }
    for skill in chosen {
        let (name, about) = (word(&skill["name"]), word(&skill["description"]));
        text += &match skill["path"].as_str() {
            Some(path) => format!("- {name}: {about}\n    {path}\n"),
            None => format!(
                "- {name}: the person has not allowed it yet. Do not read or follow it, and tell them that it waits in the editor.\n"
            ),
        };
    }
    text += "\nHow to work:\n\
        - Change the film with the tools of the MCP server `agentframes`; without them, with the command `agentframes` (`agentframes help`). \
        Do not write script.json or template.json yourself: the person has the film open, sees each change at once and can undo it.\n\
        - Read `guide` (`agentframes schema`) before your first change, and look at the moment in question with `frame` before and after it.\n";
    text += &format!("- You may use other files and commands, but only in {dir}. Write nothing outside of it.\n");
    text +=
        "- `assets` also lists the person's own library (`user:...`), and tells with each file when to suggest it. Whenever you plan or \
        change scenes, look there for what fits. In a film that is theirs, leave it with `suggest` and do not add it yourself. If they \
        asked you for a whole draft, put it into the film and say in a note for the scene what was your idea. Change the library only \
        with the tools of the server.\n";
    if !notes.is_empty() {
        text += "- Answer every note by its id with `answer_note` (`agentframes answer <film> <id> \"...\"`): one or two sentences on what you did, \
            in the language of the note. If you need a decision or cannot do it, say so with `done` false (`--open`).\n";
    }
    text += if is_started {
        "- Nobody can answer while you work. Leave each question with `add_note` at its scene or for the film, with what you suggest, do what \
            does not depend on it, and end: they answer later, and you go on in this conversation. Longer texts belong into a note as well. \
            End with one short sentence in the language of the person.\n"
    } else {
        "- When you are done, wait for the next notes: run `agentframes notes <film> --wait` in the background, or call `notes` with `wait`.\n"
    };
    text
}

// ---------- A program at work

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RunState {
    Running,
    Done,
    Failed,
    Stopped,
}

/// What a program that was started does, or how it ended.
#[derive(Serialize, Clone, Debug)]
pub struct Run {
    pub agent: &'static str,
    pub name: &'static str,
    pub state: RunState,
    pub since: u64,
    pub notes: Vec<String>,
    pub steps: Vec<String>,
    /// The last thing it said, or why it failed.
    pub text: Option<String>,
    #[serde(skip)]
    process: Option<Arc<Group>>,
    /// Tells it from the next one, which can begin before one that was stopped has ended.
    #[serde(skip)]
    number: u64,
}

/// The run that a thread works for, as long as no other has taken its place.
struct Own {
    runs: Runs,
    number: u64,
}

impl Own {
    fn change<T>(&self, work: impl FnOnce(&mut Run) -> T) -> Option<T> {
        self.runs.lock().unwrap().as_mut().filter(|run| run.number == self.number).map(work)
    }

    fn is_stopped(&self) -> bool {
        self.change(|run| run.state == RunState::Stopped).unwrap_or(true)
    }
}

/// The last run. One works at a time.
pub type Runs = Arc<Mutex<Option<Run>>>;

pub fn is_running(run: &Option<Run>) -> bool {
    run.as_ref().is_some_and(|run| run.state == RunState::Running)
}

/// Hands the notes over and starts the program.
pub fn start(dir: &Path, program: Program, ids: &[String], message: Option<&str>, runs: &Runs) -> Result<()> {
    let mut run = runs.lock().unwrap();
    if is_running(&run) {
        bail!("{} is still working; stop it first, or send these when it is done", run.as_ref().expect("it runs").name);
    }
    if program.file().is_none() {
        bail!("{} is not installed: there is no command `{}`", program.name(), program.key());
    }
    let told = app::send_notes(dir, program.name(), program.key(), ids, message)?;
    let request = request(&told, true);
    let (agent, name) = (program.key(), program.name());
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let own = Own { runs: runs.clone(), number: NEXT.fetch_add(1, Ordering::Relaxed) };
    *run = Some(Run {
        agent,
        name,
        state: RunState::Running,
        since: notes::now(),
        notes: ids.to_vec(),
        steps: vec![],
        text: None,
        process: None,
        number: own.number,
    });
    let (dir, ids) = (dir.to_path_buf(), ids.to_vec());
    std::thread::spawn(move || {
        let work = std::panic::AssertUnwindSafe(|| work(&dir, program, &request, &own));
        let done = std::panic::catch_unwind(work).unwrap_or_else(|_| bail!("this went wrong unexpectedly; the terminal shows why"));
        // What nobody answered can be sent again.
        let opened = app::unsent(&dir, &ids);
        own.change(|run| {
            run.process = None;
            match done.and_then(|text| opened.map(|()| text)) {
                _ if run.state == RunState::Stopped => {}
                Ok(text) => (run.state, run.text) = (RunState::Done, text),
                Err(e) => (run.state, run.text) = (RunState::Failed, Some(short(&format!("{e:#}"), LONG))),
            }
        });
    });
    Ok(())
}

/// Lets the program work and answers with the last thing it said.
fn work(dir: &Path, program: Program, request: &str, own: &Own) -> Result<Option<String>> {
    let past = |change: &dyn Fn(&mut notes::Past)| -> Result<notes::Past> {
        let desk = Desk::open(dir)?;
        let mut past = desk.past();
        change(&mut past);
        desk.remember(&past)?;
        Ok(past)
    };
    let known = past(&|_| ())?.conversations.get(program.key()).cloned();
    let mut is_begun = false;
    let done = follow(dir, program, known.as_deref(), request, own, &mut |id| {
        is_begun = true;
        // Without it the next notes start a new conversation, which works as well.
        let _ = past(&|past| drop(past.conversations.insert(program.key().into(), id.clone())));
    });
    if known.is_some() && done.is_err() && !is_begun && !own.is_stopped() {
        // The program has forgotten the conversation.
        past(&|past| drop(past.conversations.remove(program.key())))?;
        return work(dir, program, request, own);
    }
    done
}

fn follow(
    dir: &Path,
    program: Program,
    conversation: Option<&str>,
    request: &str,
    own: &Own,
    begun: &mut dyn FnMut(String),
) -> Result<Option<String>> {
    let (mut command, input) = program.command(dir, conversation, request)?;
    command.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    let (mut child, group) = system::start(&mut command, Ends::WithAll).with_context(|| program.name().to_string())?;
    let group = Arc::new(group);
    own.change(|run| run.process = Some(group.clone()));
    if own.is_stopped() {
        group.end();
    }
    let errors = child.stderr.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut all = Vec::new();
            let _ = pipe.read_to_end(&mut all);
            String::from_utf8_lossy(&all).trim().to_string()
        })
    });
    let writer = child.stdin.take().zip(input).map(|(mut pipe, input)| std::thread::spawn(move || drop(pipe.write_all(input.as_bytes()))));
    let (mut said, mut trouble, mut failure) = (None, None, None);
    for line in BufReader::new(child.stdout.take().context("the output of the program")?).split(b'\n').map_while(Result::ok) {
        let Ok(line) = serde_json::from_slice::<Value>(&line) else { continue };
        for heard in program.hear(&line) {
            match heard {
                Heard::Conversation(id) if !id.is_empty() => begun(id),
                Heard::Step(step) => {
                    own.change(|run| {
                        if run.steps.last() != Some(&step) {
                            run.steps.push(step);
                            let extra = run.steps.len().saturating_sub(STEPS);
                            run.steps.drain(..extra);
                        }
                    });
                }
                Heard::Said(text) if !text.trim().is_empty() => {
                    let text = short(&text, LONG);
                    own.change(|run| run.text = Some(text.clone()));
                    said = Some(text);
                }
                Heard::Trouble(text) => trouble = Some(text),
                Heard::Failed(text) => failure = Some(text),
                _ => {}
            }
        }
    }
    let status = child.wait().context("waiting for the program")?;
    if !own.is_stopped() {
        group.release();
    }
    let errors = errors.and_then(|reader| reader.join().ok()).unwrap_or_default();
    drop(writer.map(|writer| writer.join()));
    if failure.is_none() && status.success() {
        return Ok(said);
    }
    let last = errors.lines().rev().find(|line| !line.trim().is_empty()).map(String::from);
    let reason = failure.filter(|text| !text.is_empty()).or(trouble).or(last).unwrap_or_else(|| format!("it ended with {status}"));
    bail!("{}", advised(program, reason))
}

/// What went wrong, with what a person can do about it here: "Please run /login" means nothing to somebody who sees no terminal.
fn advised(program: Program, reason: String) -> String {
    let small = reason.to_lowercase();
    if program != Program::Claude || !(small.contains("not logged in") || small.contains("/login")) {
        return reason;
    }
    // The page shows the first line or two, so what to do comes first.
    let (place, other) = match system::is_wsl() {
        true => ("a WSL terminal", "The logins of Windows and of the Claude app do not count here"),
        false => ("a terminal", "The login of the Claude app does not count here"),
    };
    format!("Claude Code is not logged in. In {place} run `claude`, type `/login`, and send this again. {other}. It said: {reason}")
}

pub fn stop(runs: &Runs) {
    if let Some(run) = runs.lock().unwrap().as_mut().filter(|run| run.state == RunState::Running) {
        run.state = RunState::Stopped;
        run.process.iter().for_each(|process| process.end());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(program: Program, lines: &[&str]) -> Vec<Heard> {
        lines.iter().flat_map(|line| program.hear(&serde_json::from_str(line).unwrap())).collect()
    }
    fn said(text: &str) -> Heard {
        Heard::Said(text.into())
    }
    fn did(text: &str) -> Heard {
        Heard::Step(text.into())
    }

    /// Lines as the programs wrote them, without what is not looked at.
    #[test]
    fn what_the_programs_tell() {
        let claude = heard(
            Program::Claude,
            &[
                r#"{"type":"system","subtype":"init","session_id":"166f038c","tools":[]}"#,
                r#"{"type":"assistant","message":{"content":[{"type":"thinking","thinking":""}]}}"#,
                r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"ToolSearch","input":{"query":"select:mcp__agentframes__get"}}]}}"#,
                r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"mcp__agentframes__frame","input":{"at":1.5}}]}}"#,
                r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Bash","input":{"command":"ls assets\nls out"}}]}}"#,
                r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"x"}]}}"#,
                r#"{"type":"result","subtype":"success","is_error":false,"result":"All done."}"#,
                r#"{"type":"result","subtype":"error_during_execution","is_error":true,"errors":["No conversation found"]}"#,
            ],
        );
        let begun = |id: &str| Heard::Conversation(id.into());
        let failed = |text: &str| Heard::Failed(text.into());
        assert_eq!(
            claude,
            [
                begun("166f038c"),
                did("Looks at the picture at 1.5 s"),
                did("Runs ls assets"),
                said("All done."),
                failed("No conversation found")
            ]
        );
        let codex = heard(
            Program::Codex,
            &[
                r#"{"type":"thread.started","thread_id":"01a2c5a2"}"#,
                r#"{"type":"item.completed","item":{"id":"item_0","type":"error","message":"Codex is ignoring 1 setting.","severity":"warning"}}"#,
                r#"{"type":"item.started","item":{"id":"item_3","type":"tool_call","tool":"exec"}}"#,
                r#"{"type":"item.started","item":{"id":"item_5","type":"mcp_tool_call","server":"agentframes","tool":"edit","arguments":{},"status":"in_progress"}}"#,
                r#"{"type":"item.started","item":{"id":"item_6","type":"command_execution","command":"/bin/bash -lc 'ls'","status":"in_progress"}}"#,
                r#"{"type":"item.completed","item":{"id":"item_7","type":"agent_message","text":"Revision","phase":"final_answer"}}"#,
                r#"{"type":"turn.failed","error":{"message":"usage limit"}}"#,
            ],
        );
        assert_eq!(
            codex,
            [begun("01a2c5a2"), did("Changes the film"), did("Runs /bin/bash -lc 'ls'"), said("Revision"), failed("usage limit")]
        );
        let agy = heard(
            Program::Antigravity,
            &[
                r#"{"event":"init","conversation_id":"3d7cfd22","init":{"cwd":"/tmp"}}"#,
                r#"{"event":"step_update","step_update":{"step_index":2,"state":"ACTIVE","step_type":"tool","tool_name":"call_mcp_tool","tool_info":{"name":"call_mcp_tool","parameters":{"Arguments":{"id":"n1"},"ServerName":"agentframes","ToolName":"answer_note"}}}}"#,
                r#"{"event":"step_update","step_update":{"step_index":2,"state":"ACTIVE","step_type":"tool","tool_name":"read_file","tool_info":{"name":"read_file","parameters":{"Path":"/home/me/.gemini/antigravity-cli/mcp/agentframes/get.json"}}}}"#,
                r#"{"event":"step_update","step_update":{"step_index":2,"state":"ACTIVE","step_type":"tool","tool_name":"read_file","tool_info":{"name":"read_file","parameters":{"Path":"/a/long/path/that/goes/on/and/on/and/on/and/on/and/on/and/on/and/on/and/on/and/on/and/on/and/on/to/plan.md"}}}}"#,
                r#"{"event":"step_update","step_update":{"step_index":3,"state":"ACTIVE","step_type":"tool","tool_name":"run_command","tool_info":{"name":"run_command","parameters":{"CommandLine":"touch inside.txt"}}}}"#,
                r#"{"event":"step_update","step_update":{"step_index":3,"state":"DONE","step_type":"tool","tool_name":"run_command","tool_info":{"name":"run_command","parameters":{"CommandLine":"touch inside.txt"}}}}"#,
                r#"{"event":"result","result":{"status":"SUCCESS","response":"75f44b8f4bbc\n"}}"#,
                r#"{"event":"result","result":{"status":"ERROR","error":"no quota"}}"#,
            ],
        );
        assert_eq!(
            agy,
            [
                begun("3d7cfd22"),
                did("Answers a note"),
                did("Reads plan.md"),
                did("Runs touch inside.txt"),
                said("75f44b8f4bbc\n"),
                failed("no quota")
            ]
        );
    }

    #[test]
    fn a_step_names_a_file_of_windows() {
        assert_eq!(step("Read", &json!({ "file_path": r"C:\Users\Ann\film\plan.md" })).unwrap(), "Reads plan.md");
        assert_eq!(
            ["/mnt/c/Users/me/npm", "/mnt/c", "/mnt/data/bin", "/usr/bin"].map(|folder| is_drive_of_windows(Path::new(folder))),
            [true, true, false, false]
        );
    }

    #[test]
    fn who_is_not_logged_in_learns_where_to_do_it() {
        let told = advised(Program::Claude, "Not logged in · Please run /login".into());
        assert!(told.contains("run `claude`") && told.contains("terminal") && told.contains("Not logged in"), "{told}");
        assert_eq!(advised(Program::Claude, "usage limit".into()), "usage limit");
    }

    #[test]
    fn names_of_programs() {
        assert_eq!(["claude-code", "codex-mcp-client", "Zed", ""].map(called), ["Claude Code", "Codex", "Zed", "Your agent"]);
    }

    #[test]
    fn a_long_text_is_cut_between_letters() {
        assert_eq!((short("żółw", 4), short("żółwie", 4)), ("żółw".into(), "żół…".into()));
    }
}
