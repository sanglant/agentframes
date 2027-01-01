use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::str::FromStr;
use std::time::{Duration, Instant};

use agentframes::project::film::Export;
use agentframes::project::history::Author;
use agentframes::project::library;
use agentframes::project::notes::By;
use agentframes::render::{self, RenderOptions};
use agentframes::{agents, app, mcp, server, system};
use anyhow::{anyhow, ensure, Context, Result};
use serde_json::{json, Value};

const USAGE: &str = "agentframes [folder] [--port N] [--template NAME]   opens the film in this folder, or begins one there
agentframes new <folder> [--template NAME]
agentframes templates                        your templates: films from which others begin
agentframes save-template <project> <name> [--about TEXT] [--scenes a,b] [--replace]
agentframes get <project> [path]
agentframes edit <project> <ops.json|-> --base REVISION
agentframes check <project> [--output NAME]
agentframes import <project> <file> [--user]   into the film's assets, or into your library for all films
agentframes add-language <project> <name> [--from NAME]
agentframes add-format <project> <name> --size 1080x1920 | --platform tiktok,reels,shorts [--from NAME]
agentframes platforms                        what the apps of each platform lay over the picture
agentframes assets <project>
agentframes describe <project> <file> [text|-]
agentframes suggest <project> <file> <why> [--scene SCENE] [--at SECONDS] [--role effect|music]
agentframes settle <project> <id> add|dismiss|wait
agentframes skills <project> [name] [file]   how an agent should work on a film: all skills, or the text of one
agentframes styles                           your styles: how a film can look and sound
agentframes apply-style <project> <name>
agentframes save-style <project> <name> [--about TEXT] [--output NAME] [--replace]
agentframes listen <project> <file>
agentframes look <project> <file> [--at SECONDS] [--area x,y,w,h] [-o FILE.jpg]
agentframes look <project> <video> --times 1,2.5 | --from S --to S [--every S] [--area x,y,w,h] -o FILE.jpg
agentframes tighten <project> <scene> <clip> [--pause 0.5]
agentframes beats <project> <track> [--every 4] [--output NAME]
agentframes velocity <project> <scene> <clip or video> --track ID [--slow 0.4] [--every 1] [--frames sharp|blend|flow] [--output NAME]
agentframes speech [project]
agentframes effects [word]                   effects, transitions, masks, eases and blend modes, all or those that fit a word
agentframes transcribe <project> <file> | --scene SCENE [--language NAME] [--with tinyasr|whisper|kirinki]
agentframes timeline <project> [--output NAME]
agentframes frame <project> [--output NAME] --at 1,2.5 [-o FOLDER]
agentframes frame <project> [--output NAME|all] [--at 1,2.5 | --from S --to S [--every S]] --sheet FILE.png
agentframes render <project> [--output NAME|all] [-o FOLDER] [--name FILE] [--fps N] [--scale N] [--encoder E] [--surround] [--hdr]
agentframes history <project> [--since REVISION] [--undo NUMBER] [--show NUMBER]
agentframes notes <project> [--wait [--seconds N]]
agentframes note <project> <text> [--scene SCENE] [--element ID | --clip ID] [--at SECONDS] [--to SECONDS]
agentframes note <project> --remove ID
agentframes answer <project> <id> <text> [--open]
agentframes open <project> [--port N]
agentframes mcp [project]
agentframes schema [part ...]                 how to write a film: all of it, or parts such as Motion
Add --json for an answer that a program can read. `agentframes schema` explains how to write a film.

For the engine's own film.json:
agentframes render <film.json> -o out.mp4 [--encoder x264|x264-quick|x264-<preset>|vaapi|lossless|null] [--scale N] [--jobs N] [--threads N] [--chunk FRAMES] [--cache DIR]
agentframes frame <film.json> <seconds> out.png
agentframes measure <film.json> '[{\"font\":..,\"size\":..,\"ls\":..,\"text\":..}]'";

const COMMANDS: &[&str] = &[
    "new",
    "get",
    "edit",
    "check",
    "import",
    "add-language",
    "add-format",
    "assets",
    "describe",
    "suggest",
    "settle",
    "skills",
    "styles",
    "apply-style",
    "save-style",
    "templates",
    "save-template",
    "listen",
    "look",
    "tighten",
    "beats",
    "velocity",
    "speech",
    "effects",
    "platforms",
    "transcribe",
    "timeline",
    "frame",
    "render",
    "history",
    "notes",
    "note",
    "answer",
    "open",
    "mcp",
    "schema",
    "measure",
    "help",
];

/// How to get FFmpeg here.
const INSTALL: &str = if cfg!(windows) { "winget install Gyan.FFmpeg` and then a new terminal" } else { "sudo apt install ffmpeg`" };

/// Options without a value.
const FLAGS: &[&str] = &["--wait", "--open", "--user", "--replace", "--surround", "--hdr"];

/// Used wrongly, as opposed to refused.
#[derive(Debug)]
struct Usage(String);

impl std::fmt::Display for Usage {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}\n{USAGE}", self.0)
    }
}

impl std::error::Error for Usage {}

fn usage<T>(message: impl Into<String>) -> Result<T> {
    Err(Usage(message.into()).into())
}

struct Args {
    plain: Vec<String>,
    named: Vec<(String, String)>,
    json: bool,
}

impl Args {
    fn parse(all: impl Iterator<Item = String>, known: &[&str]) -> Result<Args> {
        let mut args = Args { plain: Vec::new(), named: Vec::new(), json: false };
        let mut all = all.peekable();
        while let Some(arg) = all.next() {
            if arg == "--json" {
                args.json = true;
            } else if known.contains(&arg.as_str()) && FLAGS.contains(&arg.as_str()) {
                args.named.push((arg, String::new()));
            } else if known.contains(&arg.as_str()) {
                let Some(value) = all.next() else { return usage(format!("{arg} needs a value")) };
                args.named.push((arg, value));
            } else if arg.starts_with('-') && arg != "-" && arg.parse::<f64>().is_err() && !arg.contains('\n') {
                return usage(format!("there is no option {arg} here"));
            } else {
                args.plain.push(arg);
            }
        }
        Ok(args)
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.named.iter().find(|(known, _)| known == name).map(|(_, value)| value.as_str())
    }

    fn number<T: FromStr>(&self, name: &str) -> Result<Option<T>> {
        match self.get(name).map(|value| value.parse().map_err(|_| value)) {
            None => Ok(None),
            Some(Ok(number)) => Ok(Some(number)),
            Some(Err(value)) => usage(format!("{name} needs a number, not \"{value}\"")),
        }
    }

    fn nth(&self, i: usize, what: &str) -> Result<&str> {
        self.plain.get(i).map(String::as_str).map_or_else(|| usage(format!("{what} is missing")), Ok)
    }

    fn only(&self, most: usize) -> Result<()> {
        self.plain.get(most).map_or(Ok(()), |extra| usage(format!("\"{extra}\" is one argument too many")))
    }
}

fn main() {
    let mut all = std::env::args().skip(1);
    let command = all.next().unwrap_or_default();
    let json = std::env::args().any(|arg| arg == "--json");
    match run(&command, all) {
        Ok(is_fine) => std::process::exit(if is_fine { 0 } else { 1 }),
        Err(e) => {
            let is_usage = e.downcast_ref::<Usage>().is_some();
            if json && !is_usage {
                println!("{:#}", app::failure(&e));
            } else {
                eprintln!("error: {}", library::shown(&format!("{e:#}")));
            }
            std::process::exit(if is_usage { 2 } else { 1 });
        }
    }
}

/// `false` if everything ran, but errors were found.
fn run(command: &str, rest: impl Iterator<Item = String>) -> Result<bool> {
    // These only print, so whoever has read enough, such as `head`, may end them. Others write to programs of their own.
    if ["effects", "schema", "get", "history", "help"].contains(&command) {
        system::end_quietly();
    }
    let is_folder =
        command.is_empty() || command == "--port" || command == "--template" || !COMMANDS.contains(&command) && Path::new(command).is_dir();
    if is_folder {
        let first = (!command.is_empty()).then(|| command.to_string());
        return begin(&Args::parse(first.into_iter().chain(rest), &["--port", "--template"])?).map(|()| true);
    }
    let known: &[&str] = match command {
        "edit" => &["--base"],
        "check" | "timeline" => &["--output"],
        "frame" => &["--output", "--at", "--from", "--to", "--every", "-o", "--sheet"],
        "render" => &[
            "--output",
            "-o",
            "--name",
            "--fps",
            "--scale",
            "--encoder",
            "--jobs",
            "--threads",
            "--chunk",
            "--cache",
            "--surround",
            "--hdr",
        ],
        "history" => &["--since", "--undo", "--show"],
        "add-language" => &["--from"],
        "add-format" => &["--from", "--size", "--platform"],
        "notes" => &["--wait", "--seconds"],
        "note" => &["--scene", "--element", "--clip", "--at", "--to", "--remove"],
        "answer" => &["--open"],
        "open" => &["--port"],
        "look" => &["--at", "--times", "--from", "--to", "--every", "--area", "-o"],
        "tighten" => &["--pause"],
        "beats" => &["--every", "--output"],
        "velocity" => &["--track", "--slow", "--every", "--frames", "--output"],
        "transcribe" => &["--scene", "--language", "--with"],
        "import" => &["--user"],
        "suggest" => &["--scene", "--at", "--role"],
        "save-style" => &["--about", "--output", "--replace"],
        "new" => &["--template"],
        "save-template" => &["--about", "--scenes", "--replace"],
        "get" | "templates" | "assets" | "describe" | "settle" | "platforms" | "styles" | "skills" | "apply-style" | "listen"
        | "speech" | "effects" | "mcp" | "schema" | "measure" => &[],
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            return Ok(true);
        }
        _ => return usage(format!("there is no command \"{command}\"")),
    };
    let args = Args::parse(rest, known)?;
    let is_film = args.plain.first().is_some_and(|path| path.ends_with(".json"));
    match command {
        // Scripts that use the engine directly know only the exit codes 0 and 1.
        "render" if is_film => return engine_render(&args).map(|()| true).map_err(|e| anyhow!("{e:#}")),
        "frame" if is_film => return engine_frame(&args).map(|()| true).map_err(|e| anyhow!("{e:#}")),
        "measure" => return measure(&args).map(|()| true),
        "schema" => {
            let parts: Vec<&str> = args.plain.iter().map(String::as_str).collect();
            print!("{}", if parts.is_empty() { app::guide() } else { app::guide_to(&parts)? });
            return Ok(true);
        }
        "speech" => {
            args.only(1)?;
            let told = app::programs(args.plain.first().map(Path::new))?;
            if args.json {
                println!("{told:#}");
            } else {
                programs(&told);
            }
            return Ok(true);
        }
        "effects" => {
            args.only(1)?;
            let told = app::effects(args.plain.first().map(String::as_str));
            if args.json {
                println!("{told:#}");
            } else {
                effects(&told);
            }
            return Ok(true);
        }
        "styles" => {
            args.only(0)?;
            let told = app::styles();
            if args.json {
                println!("{told:#}");
            } else {
                styles(&told);
            }
            return Ok(true);
        }
        "templates" => {
            args.only(0)?;
            let told = app::templates();
            if args.json {
                println!("{told:#}");
            } else {
                templates(&told);
            }
            return Ok(true);
        }
        "platforms" => {
            args.only(0)?;
            let told = app::platforms();
            if args.json {
                println!("{told:#}");
            } else {
                platforms(&told);
            }
            return Ok(true);
        }
        "mcp" => {
            args.only(1)?;
            // An agent that works in the folder of a film means that one.
            let here = std::env::current_dir().ok().filter(|here| app::has_film(here));
            return mcp::serve(args.plain.first().map(Path::new).or(here.as_deref())).map(|()| true);
        }
        _ => {}
    }
    let dir = Path::new(args.nth(0, "the project folder")?);
    let output = args.get("--output");
    args.only(match command {
        "get" | "edit" | "import" | "add-language" | "add-format" | "listen" | "look" | "beats" | "transcribe" | "note" | "apply-style"
        | "save-style" | "save-template" => 2,
        "describe" | "suggest" | "settle" | "skills" | "tighten" | "answer" | "velocity" => 3,
        _ => 1,
    })?;
    let told = match command {
        "new" => app::create_from(dir, args.get("--template"))?,
        "save-template" => {
            let scenes: Vec<String> =
                args.get("--scenes").into_iter().flat_map(|all| all.split(',')).map(|one| one.trim().into()).collect();
            app::save_template(
                dir,
                args.nth(1, "the name of the template")?,
                args.get("--about"),
                &scenes,
                args.get("--replace").is_some(),
            )?
        }
        "get" => app::get(dir, args.plain.get(1).map(String::as_str))?,
        "edit" => {
            let Some(base) = args.get("--base") else { return usage("--base is missing: the revision that `get` showed") };
            app::edit(dir, base, operations(args.nth(1, "the file with the operations, or -")?)?, Author::Agent)?
        }
        "check" => app::check(dir, output)?,
        "import" => app::import(dir, Path::new(args.nth(1, "the file")?), args.get("--user").is_some())?,
        "assets" => app::assets(dir)?,
        "skills" => match args.plain.get(1) {
            None => app::skills(dir, false)?,
            // An agent works here as well, so what is not allowed stays closed.
            Some(name) => app::skill(dir, name, args.plain.get(2).map(String::as_str), false)?,
        },
        "apply-style" => app::apply_style(dir, args.nth(1, "the name of the style")?, Author::Agent)?,
        "save-style" => {
            let name = args.nth(1, "the name of the style")?;
            app::save_style(dir, name, output, args.get("--about"), args.get("--replace").is_some())?
        }
        "describe" => {
            let text = match args.plain.get(2).map(String::as_str) {
                Some("-") => {
                    let mut text = String::new();
                    std::io::stdin().read_to_string(&mut text).context("the description")?;
                    Some(text)
                }
                text => text.map(String::from),
            };
            app::describe(dir, args.nth(1, "the file")?, text.as_deref())?
        }
        "suggest" => {
            let mut what = json!({ "src": args.nth(1, "the file")?, "text": args.nth(2, "the reason")? });
            for (option, key) in [("--scene", "scene"), ("--role", "role")] {
                args.get(option).into_iter().for_each(|value| what[key] = json!(value));
            }
            args.number::<f64>("--at")?.into_iter().for_each(|at| what["from"] = json!(at));
            app::suggest(dir, &what)?
        }
        "settle" => app::settle_suggestion(dir, args.nth(1, "the id")?, args.nth(2, "add, dismiss or wait")?, Author::Agent)?,
        "listen" => app::listen(dir, args.nth(1, "the file")?)?,
        "look" => {
            let (file, at) = (args.nth(1, "the file")?, args.number("--at")?.unwrap_or(0.0));
            let part = args.get("--area").map(|area| serde_json::from_str::<[f64; 4]>(&format!("[{area}]")));
            let Ok(part) = part.transpose() else { return usage("--area is x,y,w,h in shares of the picture, such as 0.3,0.2,0.1,0.1") };
            let moments = app::Moments { times: times(&args, "--times")?.unwrap_or_default(), ..stretch(&args)? };
            if moments.are_several() {
                let Some(out) = args.get("-o") else { return usage("-o is missing: the picture to write") };
                std::fs::write(out, app::looked_through(dir, file, &moments, part)?).with_context(|| out.to_string())?;
                println!("{}", if args.json { json!({ "picture": out }).to_string() } else { out.into() });
                return Ok(true);
            }
            let (mut told, picture) = app::looked(dir, file, at, 1920, part)?;
            if let Some(out) = args.get("-o") {
                std::fs::write(out, picture).with_context(|| out.to_string())?;
                told["picture"] = json!(out);
            }
            told
        }
        "tighten" => {
            let (scene, clip) = (args.nth(1, "the scene")?, args.nth(2, "the clip")?);
            app::tighten(dir, scene, clip, args.number("--pause")?.unwrap_or(app::PAUSE), Author::Agent)?
        }
        "beats" => app::beats(dir, args.nth(1, "the track")?, args.number("--every")?.unwrap_or(1), output, Author::Agent)?,
        "velocity" => {
            let (scene, video) = (args.nth(1, "the scene")?, args.nth(2, "the clip or video")?);
            let Some(track) = args.get("--track") else { return usage("--track is missing: the music") };
            let frames = serde_json::from_value(json!(args.get("--frames").unwrap_or("flow")))
                .or_else(|_| usage("--frames is sharp, blend or flow"))?;
            let how = app::Velocity { slow: args.number("--slow")?.unwrap_or(0.4), every: args.number("--every")?.unwrap_or(1), frames };
            app::velocity(dir, scene, video, track, how, output, Author::Agent)?
        }
        "transcribe" => {
            let Ok(what) = app::spoken(args.plain.get(1).map(String::as_str), args.get("--scene")) else {
                return usage("transcribe needs either a file or --scene");
            };
            app::transcribe(dir, what, args.get("--language"), args.get("--with"), Author::Agent)?
        }
        "add-language" => app::add_language(dir, args.nth(1, "the name of the language")?, args.get("--from"), Author::Agent)?,
        "add-format" => {
            let platforms: Vec<String> =
                args.get("--platform").into_iter().flat_map(|all| all.split(',')).map(|one| one.trim().into()).collect();
            let size = args.get("--size").map(|size| size.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))));
            if size == Some(None) || size.is_none() && platforms.is_empty() {
                return usage("--size needs a size such as 1080x1920");
            }
            app::add_format(dir, args.nth(1, "the name of the format")?, size.flatten(), args.get("--from"), &platforms, Author::Agent)?
        }
        "timeline" => app::timeline(dir, output)?,
        "frame" => {
            let times = match stretch(&args)? {
                moments if moments.are_several() => app::times(dir, output.filter(|name| *name != "all"), &moments)?,
                _ => times(&args, "--at")?,
            };
            match (args.get("--sheet"), times) {
                (Some(file), times) => app::sheet(dir, output, times.as_deref(), Path::new(file))?,
                (None, Some(times)) => app::frames(dir, output, &times, &args.get("-o").map_or_else(|| dir.join("out"), PathBuf::from))?,
                (None, None) => return usage("frame needs --at or --sheet"),
            }
        }
        "render" => {
            let how = Export {
                encoder: Export::encoder(args.get("--encoder"), args.get("--hdr").is_some())?,
                scale: args.number("--scale")?.unwrap_or(1),
                fps: args.number("--fps")?,
                name: args.get("--name").map(String::from),
                surround: args.get("--surround").is_some(),
            };
            let last = std::sync::Mutex::new(String::new());
            let tell = |progress: app::Progress| {
                let mut last = last.lock().unwrap();
                if *last != progress.output {
                    eprintln!("rendering {}", progress.output);
                    *last = progress.output.into();
                }
            };
            app::render(dir, output, args.get("-o").map(Path::new), &how, &tell)?
        }
        "history" if args.get("--show").is_some() => app::change(dir, args.number("--show")?.expect("it is there"))?,
        "history" => match args.number("--undo")? {
            Some(seq) => app::undo(dir, seq, Author::Agent)?,
            None => app::history(dir, args.get("--since"), app::RECENT)?,
        },
        "notes" if args.get("--wait").is_some() => {
            let until = args.number::<f64>("--seconds")?.map(|seconds| Instant::now() + Duration::from_secs_f64(seconds.clamp(0.0, 1e6)));
            let name = agents::around().unwrap_or_else(|| "Your agent".into());
            eprintln!("waiting for notes from the editor");
            app::wait_for_notes(dir, &name, until, &mut || false)?.unwrap_or_else(|| json!({ "waiting": true }))
        }
        "notes" => app::notes(dir)?,
        "note" if args.get("--remove").is_some() => app::remove_notes(dir, &[args.get("--remove").expect("it is there").into()])?,
        "note" => {
            let mut note = json!({ "text": args.nth(1, "the text")? });
            args.get("--scene").into_iter().for_each(|scene| note["scene"] = json!(scene));
            for (option, kind) in [("--element", "element"), ("--clip", "clip")] {
                args.get(option).into_iter().for_each(|id| note["item"] = json!({ "kind": kind, "id": id }));
            }
            for (option, key) in [("--at", "from"), ("--to", "to")] {
                args.number::<f64>(option)?.into_iter().for_each(|time| note[key] = json!(time));
            }
            app::add_note(dir, note, By::Agent)?
        }
        "answer" => {
            let (id, text) = (args.nth(1, "the id of the note")?, args.nth(2, "the text")?);
            app::answer_note(dir, id, text, By::Agent, args.get("--open").is_none())?
        }
        "open" => return server::serve(dir, args.number("--port")?).map(|()| true),
        _ => unreachable!("every command is handled"),
    };
    let is_fine = command != "check" || told["errors"] == 0;
    if args.json || ["get", "assets", "timeline", "listen", "look"].contains(&command) {
        println!("{told:#}");
    } else {
        show(command, &told);
    }
    Ok(is_fine)
}

/// Opens the film of a folder in the editor. Where there is none it begins one, but among other files only if a person agrees.
fn begin(args: &Args) -> Result<()> {
    args.only(1)?;
    let dir = Path::new(args.plain.first().map_or(".", String::as_str));
    for program in ["ffmpeg", "ffprobe"] {
        let answer = system::command(program).arg("-version").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        ensure!(answer.is_ok(), "{program} is missing; AgentFrames needs FFmpeg, for example `{INSTALL}");
    }
    if app::has_film(dir) {
        ensure!(
            args.get("--template").is_none(),
            "there is a film in {} already; `agentframes new <folder> --template` begins another",
            dir.display()
        );
    } else {
        let whole = system::full(dir).with_context(|| dir.display().to_string())?;
        if !app::is_empty(dir) {
            ensure!(
                std::io::stdin().is_terminal(),
                "there is no film in {}; `agentframes new <folder>` makes one in a new folder",
                whole.display()
            );
            eprint!("There is no film in {} yet. Begin one here, beside the files that are there? [y/N] ", whole.display());
            let mut answer = String::new();
            std::io::stdin().read_line(&mut answer)?;
            if !["y", "yes", "t", "tak"].contains(&answer.trim().to_lowercase().as_str()) {
                return Ok(());
            }
        }
        app::begin(dir, args.get("--template"))?;
        println!("A new film: script.json, template.json and assets/ in {}", whole.display());
    }
    server::serve(dir, args.number("--port")?)
}

/// Seconds after an option, such as `1,2.5`.
fn times(args: &Args, option: &str) -> Result<Option<Vec<f64>>> {
    let read = |time: &str| time.trim().parse::<f64>().or_else(|_| usage(format!("\"{time}\" is not a time in seconds")));
    args.get(option).map(|times| times.split(',').map(read).collect()).transpose()
}

fn stretch(args: &Args) -> Result<app::Moments> {
    Ok(app::Moments { from: args.number("--from")?, to: args.number("--to")?, every: args.number("--every")?, ..app::Moments::default() })
}

fn operations(file: &str) -> Result<Value> {
    let mut text = String::new();
    if file == "-" {
        std::io::stdin().read_to_string(&mut text).context("the operations")?;
    } else {
        text = std::fs::read_to_string(file).with_context(|| file.to_string())?;
    }
    serde_json::from_str(system::unmarked(&text)).context("the operations are not JSON")
}

/// The answer in words.
fn show(command: &str, told: &Value) {
    let word = |value: &Value| value.as_str().map_or_else(|| value.to_string(), String::from);
    match command {
        "new" => println!("{} is ready. Look at it with `agentframes open`, or change it with `agentframes edit`.", word(&told["dir"])),
        "edit" | "add-language" | "add-format" => println!("revision {}", word(&told["revision"])),
        "import" => println!("{}", word(&told["src"])),
        "describe" => println!("{}", told["text"].as_str().unwrap_or("there is no description yet").trim_end()),
        "skills" if told.get("text").is_some() => println!("{}", told["text"].as_str().unwrap_or("this file is no text").trim_end()),
        "skills" => {
            for skill in told["skills"].as_array().into_iter().flatten() {
                let is_chosen = told["chosen"].as_array().into_iter().flatten().any(|name| *name == skill["name"]);
                let state = if skill["state"] == "asks" { ", not allowed yet" } else { "" };
                println!(
                    "{} {} ({}{state}): {}",
                    if is_chosen { "*" } else { " " },
                    word(&skill["name"]),
                    word(&skill["from"]),
                    word(&skill["description"])
                );
            }
            println!("Yours lie in {}", word(&told["folder"]));
        }
        "save-style" => println!("the style {} is in your library", word(&told["name"])),
        "save-template" => println!("the template {} is in your library: {}", word(&told["name"]), word(&told["folder"])),
        "suggest" => println!("{} is {}", word(&told["id"]), word(&told["state"])),
        "notes" if told["waiting"] == true => println!("nothing was sent yet"),
        "notes" => print!("{}", agents::request(told, false)),
        "note" if told.get("removed").is_some() => println!("removed"),
        "note" | "answer" => println!("{} is {}", word(&told["id"]), word(&told["state"])),
        "tighten" => println!("revision {}, {} s of pauses are gone", word(&told["revision"]), told["removed"]),
        "transcribe" => println!("{}\nword times: {}", word(&told["text"]), word(&told["timings"])),
        "frame" => {
            let files = told["frames"].as_array().map_or_else(|| vec![&told["file"]], |frames| frames.iter().map(|f| &f["file"]).collect());
            files.into_iter().for_each(|file| println!("{}", word(file)));
        }
        "render" => {
            for film in told["films"].as_array().into_iter().flatten() {
                println!("{}: {} frames in {} s", word(&film["file"]), film["frames"], film["took"]);
                ["surround", "subtitles", "chapters"].iter().filter_map(|key| film[key].as_str()).for_each(|file| println!("{file}"));
            }
        }
        "history" if told.get("inverse").is_some() => println!("{told:#}"),
        "history" if told.get("changes").is_some() => {
            for change in told["changes"].as_array().into_iter().flatten() {
                let paths: Vec<String> = change["touched"].as_array().into_iter().flatten().map(word).collect();
                println!("{:>5}  {}  {:<7}  {}", change["seq"], word(&change["revision"]), word(&change["author"]), paths.join(", "));
            }
        }
        _ => println!("revision {}", word(&told["revision"])),
    }
    if let Some(notice) = told["notice"].as_str() {
        println!("note: {notice}");
    }
    for moved in told["slipped"].as_array().into_iter().flatten() {
        println!("note: {}; to keep it there, set its time to {} s", word(&moved["message"]), moved["keep"]);
    }
    let errors = told["findings"].as_array().into_iter().flatten().filter(|finding| finding["severity"] == "error").count();
    if errors > 0 && command != "check" {
        println!("THE FILM CANNOT BE RENDERED until this is corrected:");
    }
    for finding in told["findings"].as_array().into_iter().flatten() {
        println!("{} {}: {}", word(&finding["severity"]), word(&finding["code"]), word(&finding["message"]));
        if let Some(fix) = finding["fix"].as_str() {
            println!("    {fix}");
        }
    }
    if command == "check" {
        println!("{} errors, {} warnings", told["errors"], told["warnings"]);
    }
}

fn effects(told: &Value) {
    let word = |value: &Value| value.as_str().map_or_else(|| value.to_string(), String::from);
    let params = |of: &Value| {
        for param in of["params"].as_array().into_iter().flatten() {
            let limits = match param["takes"].as_str() {
                Some("number") => format!("{}, {} to {}{}", param["usual"], param["least"], param["most"], word(&param["unit"])),
                Some("choice") => param["words"].as_array().into_iter().flatten().map(word).collect::<Vec<_>>().join(" | "),
                _ => word(&param["usual"]),
            };
            // One without a usual value follows from the others.
            let limits = limits.trim_start_matches("null, ");
            println!("      {:<12} {limits:<28} {}", word(&param["name"]), word(&param["about"]));
        }
    };
    for (title, all) in [("EFFECTS", &told["effects"]), ("TRANSITIONS", &told["transitions"]), ("MASKS", &told["masks"])] {
        for (i, one) in all.as_array().into_iter().flatten().enumerate() {
            if i == 0 {
                println!("{title}");
            }
            let section = one["section"].as_str().map(|section| format!(" ({section})")).unwrap_or_default();
            println!("  {}{section}: {}", word(&one["name"]), word(&one["about"]));
            params(one);
        }
    }
    for (i, ease) in told["eases"].as_array().into_iter().flatten().flat_map(|family| family["eases"].as_array()).flatten().enumerate() {
        if i == 0 {
            println!("EASES");
        }
        println!("  {:<22} {}", word(&ease["name"]), word(&ease["about"]));
    }
    let blends: Vec<String> = told["blends"].as_array().into_iter().flatten().map(|blend| word(&blend["name"])).collect();
    if !blends.is_empty() {
        println!("BLEND\n  {}", blends.join(", "));
    }
}

fn styles(told: &Value) {
    let word = |value: &Value| value.as_str().unwrap_or_default().to_string();
    for style in told["styles"].as_array().into_iter().flatten() {
        let about = if style["trouble"].is_string() { &style["trouble"] } else { &style["about"] };
        let colors: Vec<String> =
            style["colors"].as_object().into_iter().flatten().map(|(name, color)| format!("{name} {}", word(color))).collect();
        println!("{}: {}\n    {}", word(&style["name"]), word(about), colors.join(", "));
    }
    println!("They lie in {}", word(&told["folder"]));
}

fn templates(told: &Value) {
    let word = |value: &Value| value.as_str().unwrap_or_default().to_string();
    let all = |value: &Value| value.as_array().into_iter().flatten().map(word).collect::<Vec<_>>().join(", ");
    for one in told["templates"].as_array().into_iter().flatten() {
        let about = if one["trouble"].is_string() { &one["trouble"] } else { &one["about"] };
        println!("{}: {}\n    {}; layouts {}", word(&one["name"]), word(about), all(&one["formats"]), all(&one["layouts"]));
    }
    println!("They lie in {}", word(&told["folder"]));
}

fn platforms(told: &Value) {
    let size = [&told["size"][0], &told["size"][1]].map(|side| side.as_f64().unwrap_or_default());
    let pixels = |area: &Value| [0, 1, 2, 3].map(|i| (area[i].as_f64().unwrap_or_default() * size[i % 2]).round());
    println!("In pixels of {}x{}", size[0], size[1]);
    for one in told["platforms"].as_array().into_iter().flatten() {
        let word = |key: &str| one[key].as_str().unwrap_or_default();
        let [x, y, w, h] = pixels(&one["free"]);
        println!("{:<10} {}: free is x {x} to {}, y {y} to {}", word("key"), word("name"), x + w, y + h);
        for zone in one["zones"].as_array().into_iter().flatten().filter(|zone| zone["what"] != "edge") {
            let [x, y, w, h] = pixels(&zone["box"]);
            println!("    {:<8} x {x} to {}, y {y} to {}", zone["what"].as_str().unwrap_or_default(), x + w, y + h);
        }
        println!("    {}", word("source"));
    }
}

fn programs(told: &Value) {
    let word = |value: &Value| value.as_str().unwrap_or_default().to_string();
    let used = if told["chosen"].is_null() { &told["usual"] } else { &told["chosen"] };
    for program in told["programs"].as_array().into_iter().flatten() {
        let state = if program["installed"] == true { "installed".into() } else { format!("not installed: {}", word(&program["missing"])) };
        println!("{} {:<8} {state}", if program["id"] == *used { "*" } else { " " }, word(&program["id"]));
        println!("    {}, {}, {}", word(&program["source"]), word(&program["license"]), word(&program["download"]));
        println!("    put `{}` and {} into {}", word(&program["program"]), word(&program["needs"]), word(&program["folder"]));
    }
}

fn measure(args: &Args) -> Result<()> {
    let widths = render::measure(Path::new(args.nth(0, "the film")?), args.nth(1, "the list of texts")?)?;
    println!("{}", serde_json::to_string(&widths)?);
    Ok(())
}

fn engine_frame(args: &Args) -> Result<()> {
    let (film, base) = render::load(Path::new(args.nth(0, "the film")?))?;
    let time = args.nth(1, "the time")?;
    let seconds = time.parse().ok().with_context(|| format!("\"{time}\" is not a time in seconds"))?;
    render::still(&film, &base, seconds, Path::new(args.nth(2, "the picture's name")?))
}

fn engine_render(args: &Args) -> Result<()> {
    let (film, base) = render::load(Path::new(args.nth(0, "the film")?))?;
    let Some(out) = args.get("-o") else { return usage("-o out.mp4 is missing") };
    if args.get("--surround").is_some() {
        return usage("--surround needs the folder of a project: a film of the engine has only its finished sound");
    }
    if args.get("--hdr").is_some() {
        return usage("--hdr needs the folder of a project");
    }
    let options = RenderOptions {
        encoder: args.get("--encoder").unwrap_or("x264").into(),
        scale: args.number("--scale")?.unwrap_or(1),
        jobs: args.number("--jobs")?,
        threads: args.number("--threads")?,
        chunk: args.number("--chunk")?,
        cache: args.get("--cache").map(PathBuf::from),
    };
    let report = render::render(&film, &base, Path::new(out), &options)?;
    for s in &report.scenes {
        if s.cached {
            println!("  {:<10} {:>4} frames  cached", s.id, s.frames);
        } else {
            println!(
                "  {:<10} {:>4} frames in {} chunks, longest {:.2}s, repainted {:.1}% of pixels",
                s.id, s.frames, s.chunks, s.longest, s.repainted
            );
        }
    }
    println!("{out}: {} frames in {:.2}s", report.frames, report.seconds);
    Ok(())
}
