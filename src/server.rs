//! The editor's local server: one page, and the actions of the project as JSON over HTTP. Only this computer can reach it.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, ensure, Context, Result};
use serde_json::{json, Value};

use crate::agents::{self, Program, Runs};
use crate::app;
use crate::project::film::{Export, PREVIEW};
use crate::project::history::{self, Author, EditError, Store};
use crate::project::notes::{self, By, Desk};
use crate::project::sound;
use crate::system;

const PORT: u16 = 7878;
const PAGE: &str = include_str!("editor/index.html");
macro_rules! parts {
    ($($name:literal)*) => { &[$(($name, include_str!(concat!("editor/", $name)))),*] };
}
/// What the page loads from `/editor/`.
const PARTS: &[(&str, &str)] = parts!(
    "style.css" "base.js" "film.js" "save.js" "play.js" "items.js" "timeline.js" "canvas.js" "zones.js" "styles.js" "skills.js" "treat.js" "library.js" "media.js" "script.js" "panel.js" "page.js" "motion.js" "live.js" "view.js" "player.js" "layers.js" "graph.js" "props.js" "frame.js" "tools.js" "insert.js" "export.js" "compose.js"
    "speed.js" "focus.js" "cutout.js" "pins.js" "camera.js" "masks.js" "cuts.js" "many.js" "outs.js" "notes.js" "eases.js" "loops.js" "entrances.js" "effects.js" "gallery.js"
);
const LARGEST_HEAD: u64 = 64 << 10;
const LARGEST_BODY: usize = 16 << 20;
const LARGEST_REFUSED: u64 = 1 << 30;
const PREVIEWS: &str = ".agentframes/cache/preview";
const SOUNDS: &str = ".agentframes/cache/sound";

/// What the last render came to. One runs at a time.
#[derive(Default)]
struct Job {
    is_running: bool,
    told: Value,
    /// What was asked for, and the frames done and in all.
    asked: Value,
    done: usize,
    total: usize,
}

struct Editor {
    dir: PathBuf,
    port: u16,
    job: Mutex<Job>,
    /// The agent that opened this editor, if it was not a person.
    opener: Option<String>,
    runs: Runs,
    /// Work that takes long, by what was asked for: none until it is done.
    slow: Mutex<HashMap<String, Option<Result<Value>>>>,
}

struct Request {
    method: String,
    path: String,
    query: BTreeMap<String, String>,
    head: BTreeMap<String, String>,
    /// Length of the body, and the body unless it is a file.
    length: usize,
    body: Vec<u8>,
}

struct Answer {
    status: &'static str,
    kind: &'static str,
    body: Vec<u8>,
}

fn json_answer(status: &'static str, told: &Value) -> Answer {
    Answer { status, kind: "application/json", body: told.to_string().into_bytes() }
}

/// Serves the editor until the program is stopped, and opens it in the browser.
pub fn serve(dir: &Path, port: Option<u16>) -> Result<()> {
    Store::open(dir)?;
    system::give_back_memory();
    let listener = match port {
        Some(port) => TcpListener::bind((Ipv4Addr::LOCALHOST, port)).with_context(|| format!("port {port}"))?,
        None => (PORT..PORT + 20)
            // Windows can keep whole ranges for itself; then any other will do.
            .chain([0])
            .find_map(|port| TcpListener::bind((Ipv4Addr::LOCALHOST, port)).ok())
            .with_context(|| format!("no free port from {PORT} on"))?,
    };
    let port = listener.local_addr()?.port();
    let url = format!("http://127.0.0.1:{port}/");
    let dir = system::full(dir)?;
    let opener = agents::around();
    // Before the address is told, or another one could be opened for the same film.
    notes::mark_editor(&dir, port)?;
    // Whoever started this may read only the address and close the pipe, which is no reason to stop.
    let mut output = std::io::stdout();
    let _ = writeln!(output, "The editor is at {url} - stop it with Ctrl+C.");
    if let Some(name) = &opener {
        // Every shell of Windows takes `/`, and some read `\` as a sign of their own.
        let place = if cfg!(windows) { format!("\"{}\"", system::as_written(&dir).unwrap_or_default()) } else { format!("{dir:?}") };
        let _ = writeln!(
            output,
            "{name}: there the person can write notes to you. Wait for them with `agentframes notes {place} --wait`, in the background: \
             it ends when they send some. Do them, answer each, and wait again."
        );
    }
    if std::env::var_os("AGENTFRAMES_NO_BROWSER").is_none() {
        let _ = system::show(url.as_ref());
    }
    let editor = Arc::new(Editor { dir, port, job: Mutex::default(), opener, runs: Runs::default(), slow: Mutex::default() });
    for stream in listener.incoming().flatten() {
        let editor = editor.clone();
        std::thread::spawn(move || {
            // The browser went away; there is nobody to tell.
            let _ = editor.connection(&stream).and_then(|()| finish(stream));
        });
    }
    Ok(())
}

impl Editor {
    fn connection(self: &Arc<Self>, mut stream: &TcpStream) -> Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        let mut reader = BufReader::new(stream);
        // A browser connects before it has something to ask, and would take an answer to nothing for that to its next request.
        if reader.fill_buf().map_or(true, |begun| begun.is_empty()) {
            return Ok(());
        }
        let request = match read(&mut reader) {
            Ok(request) => request,
            Err(e) => return send(&mut stream, json_answer("400 Bad Request", &app::failure(&e))),
        };
        if let Err(e) = self.is_own(&request) {
            return send(&mut stream, json_answer("403 Forbidden", &app::failure(&e)));
        }
        if let ("GET", Some(name)) = (request.method.as_str(), request.path.strip_prefix("/films/")) {
            return self.film(&mut stream, name, request.head.get("range").map(String::as_str));
        }
        let answer = match (request.method.as_str(), request.path.as_str()) {
            ("POST", "/api/import") => self.import(&request, &mut reader),
            _ => self.answer(&request),
        };
        let answer = answer.unwrap_or_else(|e| {
            let is_conflict = matches!(e.downcast_ref::<EditError>(), Some(EditError::Conflict(_) | EditError::UnknownBase));
            json_answer(if is_conflict { "409 Conflict" } else { "400 Bad Request" }, &app::failure(&e))
        });
        send(&mut stream, answer)
    }

    /// Other pages in the same browser must not read or change the film: not through a name that leads here, and not by
    /// sending a form.
    fn is_own(&self, request: &Request) -> Result<()> {
        let names = [format!("127.0.0.1:{}", self.port), format!("localhost:{}", self.port)];
        let host = request.head.get("host").map(String::as_str).unwrap_or_default();
        ensure!(names.iter().any(|name| name == host), "this server is not \"{host}\"");
        if request.method == "GET" {
            // They cannot read the answer, but on Windows even a look at `//host/folder` sends the login of the person there.
            let is_foreign = request.path != "/" && request.head.get("sec-fetch-site").is_some_and(|site| site == "cross-site");
            ensure!(!is_foreign, "this page may not ask for the film");
            return Ok(());
        }
        let origin = request.head.get("origin");
        ensure!(
            origin.is_none_or(|origin| names.iter().any(|name| *origin == format!("http://{name}"))),
            "this page may not change the film"
        );
        // Neither kind can be sent by a form, so a browser asks this server first, which does not answer.
        let wanted = if request.path == "/api/import" { "application/octet-stream" } else { "application/json" };
        ensure!(request.head.get("content-type").is_some_and(|kind| kind.starts_with(wanted)), "the body must be {wanted}");
        Ok(())
    }

    /// Takes a file, which can be too large to hold, straight from the connection.
    fn import(&self, request: &Request, content: &mut impl Read) -> Result<Answer> {
        let name = request.query.get("name").context("`name` is missing")?;
        let length = request.length as u64;
        let mut content = content.take(length);
        let told = app::receive(&self.dir, name, &mut content, request.query.contains_key("user"))?;
        ensure!(content.limit() == 0, "the file did not arrive whole");
        Ok(json_answer("200 OK", &told))
    }

    fn answer(self: &Arc<Self>, request: &Request) -> Result<Answer> {
        let dir = &self.dir;
        let word = |key: &str| request.query.get(key).map(String::as_str);
        let number = |key: &str| word(key).and_then(|n| n.parse::<f64>().ok());
        let body = || serde_json::from_slice::<Value>(&request.body).context("the body is not JSON");
        let told = match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/") => return Ok(Answer { status: "200 OK", kind: "text/html; charset=utf-8", body: PAGE.into() }),
            ("GET", path) if path.starts_with("/editor/") => {
                let Some((name, text)) = PARTS.iter().find(|(name, _)| path.strip_prefix("/editor/") == Some(name)) else {
                    return Ok(json_answer("404 Not Found", &json!({ "error": "not_found", "message": "there is nothing here" })));
                };
                let kind = if name.ends_with(".css") { "text/css; charset=utf-8" } else { "text/javascript; charset=utf-8" };
                return Ok(Answer { status: "200 OK", kind, body: (*text).into() });
            }
            ("GET", "/api/revision") => {
                let revision = history::read(dir)?.1;
                json!({ "notes": self.trace(&revision), "revision": revision })
            }
            ("GET", "/api/film") => app::film(dir)?,
            ("GET", "/api/check") => app::check(dir, word("output"))?,
            ("GET", "/api/boxes") => app::boxes(dir, word("output"), number("t").context("`t` is missing: seconds of the film")?)?,
            ("GET", "/api/timeline") => app::timeline(dir, word("output"))?,
            ("GET", "/api/assets") => app::assets(dir)?,
            ("GET", "/api/describe") => app::describe(dir, word("src").context("`src` is missing")?, None)?,
            ("POST", "/api/describe") => {
                let body = body()?;
                let text = body["text"].as_str().context("`text` is missing")?;
                app::describe(dir, body["src"].as_str().context("`src` is missing")?, Some(text))?
            }
            ("POST", "/api/library") => app::show_library()?,
            ("POST", "/api/suggestion") => {
                let body = body()?;
                let word = |key: &str| body[key].as_str().with_context(|| format!("`{key}` is missing"));
                app::settle_suggestion(dir, word("id")?, word("do")?, Author::Editor)?
            }
            ("GET", "/api/peaks") => app::peaks(dir, word("src").context("`src` is missing")?, number("n").unwrap_or(1000.0) as usize)?,
            ("GET", "/api/font") => {
                let body = app::font(dir, word("name").or(word("src")).context("`name` is missing")?)?;
                let kind = if body.starts_with(b"OTTO") { "font/otf" } else { "font/ttf" };
                return Ok(Answer { status: "200 OK", kind, body });
            }
            ("GET", "/api/sound") => {
                let mut told = match number("now") {
                    Some(second) => app::sound_now(dir, word("output"), second, json!([]))?,
                    None => match self.later(request, app::sound)? {
                        Some(told) => told,
                        None => return Ok(json_answer("200 OK", &json!({ "working": true }))),
                    },
                };
                heard_at(&mut told);
                told
            }
            ("POST", "/api/sound") => {
                let body = body()?;
                let mut told = app::sound_now(dir, body["output"].as_str(), body["now"].as_f64().unwrap_or(0.0), body["ops"].clone())?;
                heard_at(&mut told);
                told
            }
            ("GET", "/api/copies") => {
                let told = self.later(request, app::copies)?;
                told.unwrap_or_else(|| json!({ "working": true }))
            }
            ("GET", "/api/folders") => app::folders(dir, word("path"))?,
            ("POST", "/api/reveal") => self.reveal()?,
            ("GET", "/api/listen") => app::listen(dir, word("src").context("`src` is missing")?)?,
            ("GET", "/api/look") => app::look(dir, word("src").context("`src` is missing")?, number("t").unwrap_or(0.0))?,
            ("GET", "/api/effects") => app::effects(None),
            ("GET", "/api/platforms") => app::platforms(),
            ("GET", "/api/styles") => app::styles(),
            ("GET", "/api/templates") => app::templates(),
            ("POST", "/api/template") => {
                let body = body()?;
                let name = body["name"].as_str().context("`name` is missing")?;
                app::save_template(dir, name, body["about"].as_str(), &[], body["replace"] == true)?
            }
            ("GET", "/api/skills") => app::skills(dir, true)?,
            ("GET", "/api/skill") => app::skill(dir, word("name").context("`name` is missing")?, word("file"), true)?,
            ("POST", "/api/skill") => {
                let body = body()?;
                let word = |key: &str| body[key].as_str().with_context(|| format!("`{key}` is missing"));
                app::allow_skill(dir, word("allow")?, word("hash")?)?
            }
            ("GET", "/api/style") => app::try_style(dir, word("name").context("`name` is missing")?)?,
            ("POST", "/api/style") => {
                let body = body()?;
                let name = body["name"].as_str().context("`name` is missing")?;
                match body["do"].as_str() {
                    Some("save") => app::save_style(dir, name, body["output"].as_str(), body["about"].as_str(), body["replace"] == true)?,
                    _ => app::apply_style(dir, name, Author::Editor)?,
                }
            }
            ("GET", "/api/ease") => app::curve(word("name").context("`name` is missing")?)?,
            ("GET", "/api/speech") => app::programs(Some(dir))?,
            ("GET", "/api/thumb") => {
                let width = number("w").unwrap_or(320.0) as usize;
                let body = app::thumb(dir, word("src").context("`src` is missing")?, number("t").unwrap_or(0.0), width)?;
                return Ok(Answer { status: "200 OK", kind: "image/jpeg", body });
            }
            ("GET", "/api/history") if word("seq").is_some() => app::change(dir, number("seq").context("`seq` must be a number")? as u64)?,
            ("GET", "/api/history") => app::history(dir, None, number("count").map_or(app::RECENT, |n| n as usize))?,
            ("GET", "/api/frame") => {
                let time = number("t").context("`t` is missing: seconds of the film")?;
                let width = number("w").unwrap_or(1280.0) as usize;
                let body = match word("play") {
                    Some(_) => app::playing(dir, word("output"), time, width)?,
                    None => app::draft(dir, word("output"), time, width, word("area").map(area).transpose()?, false, json!([]))?,
                };
                return Ok(Answer { status: "200 OK", kind: "image/jpeg", body });
            }
            ("POST", "/api/edit") => {
                let body = body()?;
                app::edit(dir, body["base"].as_str().context("`base` is missing")?, body["ops"].clone(), Author::Editor)?
            }
            ("POST", "/api/draft") => {
                let body = body()?;
                return self.draft(&body).or_else(|e| match body["base"].as_str() {
                    // Tried on a film that has changed meanwhile, it is late and not wrong.
                    Some(base) if history::read(dir)?.1 != base => {
                        Ok(Answer { status: "204 No Content", kind: "text/plain", body: Vec::new() })
                    }
                    _ => Err(e),
                });
            }
            ("POST", "/api/undo") => app::undo(dir, body()?["seq"].as_u64().context("`seq` is missing")?, Author::Editor)?,
            ("POST", "/api/part") => {
                let body = body()?;
                let time = |key: &str| body[key].as_f64().with_context(|| format!("`{key}` is missing: seconds of the film"));
                app::part(dir, body["output"].as_str(), time("from")?, time("to")?)?
            }
            ("POST", "/api/tighten") => {
                let body = body()?;
                let name = |key: &str| body[key].as_str().with_context(|| format!("`{key}` is missing"));
                app::tighten(dir, name("scene")?, name("clip")?, body["pause"].as_f64().unwrap_or(app::PAUSE), Author::Editor)?
            }
            ("POST", "/api/beats") => {
                let body = body()?;
                let every = body["every"].as_u64().unwrap_or(1) as usize;
                app::beats(dir, body["track"].as_str().context("`track` is missing")?, every, body["output"].as_str(), Author::Editor)?
            }
            ("POST", "/api/velocity") => {
                let body = body()?;
                let name = |key: &str| body[key].as_str().with_context(|| format!("`{key}` is missing"));
                let frames =
                    serde_json::from_value(json!(body["frames"].as_str().unwrap_or("flow"))).context("`frames` is sharp, blend or flow")?;
                let every = body["every"].as_u64().unwrap_or(1) as usize;
                let how = app::Velocity { slow: body["slow"].as_f64().unwrap_or(0.4), every, frames };
                app::velocity(dir, name("scene")?, name("video")?, name("track")?, how, body["output"].as_str(), Author::Editor)?
            }
            ("POST", "/api/transcribe") => {
                let body = body()?;
                let what = app::spoken(body["file"].as_str(), body["scene"].as_str())?;
                app::transcribe(dir, what, body["language"].as_str(), body["with"].as_str(), Author::Editor)?
            }
            ("GET", "/api/notes") => self.notes()?,
            ("POST", "/api/notes") => {
                self.write_note(body()?)?;
                self.notes()?
            }
            ("POST", "/api/send") => {
                self.send(&body()?)?;
                self.notes()?
            }
            ("POST", "/api/agent/stop") => {
                agents::stop(&self.runs);
                self.notes()?
            }
            ("POST", "/api/language") => {
                let body = body()?;
                app::add_language(dir, body["name"].as_str().context("`name` is missing")?, body["from"].as_str(), Author::Editor)?
            }
            ("POST", "/api/format") => {
                let body = body()?;
                let side = |key: &str| body[key].as_u64().map(|n| n as usize).with_context(|| format!("`{key}` is missing"));
                let name = body["name"].as_str().context("`name` is missing")?;
                let platforms = names(body["platforms"].as_array().map_or(&[], Vec::as_slice));
                let size = if body["w"].is_null() && !platforms.is_empty() { None } else { Some((side("w")?, side("h")?)) };
                app::add_format(dir, name, size, body["from"].as_str(), &platforms, Author::Editor)?
            }
            ("POST", "/api/render") => self.render(&body()?)?,
            ("GET", "/api/render") => {
                let job = self.job.lock().unwrap();
                let mut told = json!({ "running": job.is_running, "result": job.told, "done": job.done, "total": job.total });
                for key in ["export", "output", "scale"] {
                    told[key] = job.asked[key].clone();
                }
                told
            }
            _ => return Ok(json_answer("404 Not Found", &json!({ "error": "not_found", "message": "there is nothing here" }))),
        };
        Ok(json_answer("200 OK", &told))
    }

    /// The film with operations that are not written: its picture, or where its boxes are.
    fn draft(&self, asked: &Value) -> Result<Answer> {
        let (dir, output) = (&self.dir, asked["output"].as_str());
        let time = asked["t"].as_f64().context("`t` is missing: seconds of the film")?;
        let ops = if asked["ops"].is_null() { json!([]) } else { asked["ops"].clone() };
        if asked["boxes"] == true {
            return Ok(json_answer("200 OK", &app::draft_boxes(dir, output, time, ops)?));
        }
        let width = asked["w"].as_u64().unwrap_or(1280) as usize;
        let is_clear = asked["clear"] == true;
        let body = app::draft(dir, output, time, width, asked["area"].as_str().map(area).transpose()?, is_clear, ops)?;
        Ok(Answer { status: "200 OK", kind: if is_clear { "image/png" } else { "image/jpeg" }, body })
    }

    /// The notes, and who can be sent some.
    fn notes(&self) -> Result<Value> {
        let past = Desk::open(&self.dir)?.past();
        let listeners = notes::listeners(&self.dir);
        let mut targets = Vec::new();
        if let Some(name) = listeners.first().or(self.opener.as_ref()) {
            targets.push(json!({ "id": app::OPEN, "name": name, "listening": !listeners.is_empty() }));
        }
        targets.extend(Program::installed().iter().map(|program| json!({ "id": program.key(), "name": program.name() })));
        let is_there = |id: &str| targets.iter().any(|target| target["id"] == id);
        let last = past.agent.filter(|id| is_there(id));
        let usual =
            if is_there(app::OPEN) { Some(app::OPEN.into()) } else { last.or_else(|| targets.first()?["id"].as_str().map(String::from)) };
        let letter = notes::letter(&self.dir)?.map(|letter| json!({ "name": letter.name, "notes": letter.notes, "at": letter.at }));
        let run = self.runs.lock().unwrap().clone();
        let changes = app::changes_since(&self.dir)?.map(|changes| changes.len());
        let agent = json!({ "targets": targets, "usual": usual, "changes": changes, "letter": letter, "run": run });
        Ok(json!({ "notes": app::plain_notes(&self.dir)?, "suggestions": app::suggestions(&self.dir)?, "agent": agent }))
    }

    /// Differs whenever `notes` would answer something else. A change of the film can take a note its scene.
    fn trace(&self, revision: &str) -> String {
        let run = json!(*self.runs.lock().unwrap()).to_string();
        let programs: Vec<&str> = Program::known().into_iter().map(Program::key).collect();
        let whole = format!("{revision} {} {} {run}", notes::trace(&self.dir), programs.join(" "));
        blake3::hash(whole.as_bytes()).to_hex()[..12].into()
    }

    fn write_note(&self, asked: Value) -> Result<Value> {
        let dir = &self.dir;
        if let Some(ids) = asked["remove"].as_array() {
            return app::remove_notes(dir, &names(ids));
        }
        match (asked["id"].as_str(), asked["reply"].as_str(), asked["text"].as_str()) {
            (Some(id), Some(reply), _) => app::answer_note(dir, id, reply, By::Person, false),
            (Some(id), None, Some(text)) => app::change_note(dir, id, text),
            _ => app::add_note(dir, asked, By::Person),
        }
    }

    /// Takes notes to the agent that is open already, or starts one for them.
    fn send(&self, asked: &Value) -> Result<()> {
        let to = asked["to"].as_str().context("`to` is missing: the agent")?;
        let (ids, message) = (names(asked["notes"].as_array().map_or(&[], Vec::as_slice)), asked["message"].as_str());
        if to != app::OPEN {
            return agents::start(&self.dir, Program::named(to)?, &ids, message, &self.runs);
        }
        let run = self.runs.lock().unwrap();
        ensure!(!agents::is_running(&run), "another agent is still working; stop it first, or send these when it is done");
        let name = notes::listeners(&self.dir).into_iter().next().or_else(|| self.opener.clone());
        app::leave_letter(&self.dir, &name.context("no agent has opened this editor or waits for notes")?, &ids, message)
    }

    /// Opens the folder of the last export in the file manager of this computer.
    fn reveal(&self) -> Result<Value> {
        let file = {
            let job = self.job.lock().unwrap();
            job.told["films"][0]["file"].as_str().map(PathBuf::from).filter(|_| job.told["export"] == true)
        };
        let file = file.context("nothing has been exported since the editor was started")?;
        let folder = file.parent().context("the file has no folder")?;
        system::show(folder.as_os_str()).with_context(|| folder.display().to_string())?;
        Ok(json!({ "folder": folder }))
    }

    /// Does what takes long on a thread of its own, and steps back for the picture, which has to be drawn meanwhile. Nothing is told
    /// until it is done: the page asks again, because a browser has only six connections, and frames need them.
    fn later(self: &Arc<Self>, request: &Request, work: fn(&Path, Option<&str>) -> Result<Value>) -> Result<Option<Value>> {
        let output = request.query.get("output").cloned();
        if !request.query.contains_key("later") {
            system::step_back();
            return work(&self.dir, output.as_deref()).map(Some);
        }
        let key = format!("{} {output:?} {}", request.path, history::read(&self.dir)?.1);
        let mut slow = self.slow.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match slow.get(&key) {
            Some(None) => return Ok(None),
            Some(Some(_)) => return slow.remove(&key).flatten().transpose(),
            None => {}
        }
        // What nobody came back for.
        slow.retain(|_, told| told.is_none());
        slow.insert(key.clone(), None);
        drop(slow);
        let editor = self.clone();
        let (done, soon) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            system::step_back();
            let told = catch_unwind(AssertUnwindSafe(|| work(&editor.dir, output.as_deref())));
            let told = told.unwrap_or_else(|_| Err(anyhow!("the program failed at this; its window tells more")));
            editor.slow.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(key.clone(), Some(told));
            let _ = done.send(key);
        });
        // Mostly everything is there already.
        match soon.recv_timeout(Duration::from_millis(300)) {
            Ok(key) => self.slow.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(&key).flatten().transpose(),
            Err(_) => Ok(None),
        }
    }

    /// Starts a render: a preview into the cache, or an export into the film's `out` folder.
    fn render(self: &Arc<Self>, asked: &Value) -> Result<Value> {
        let is_export = asked["export"] == true;
        let output = asked["output"].as_str().map(String::from);
        let text = |key: &str| asked[key].as_str().map(str::trim).filter(|text| !text.is_empty()).map(String::from);
        let how = Export {
            scale: asked["scale"].as_u64().unwrap_or(1) as usize,
            fps: asked["fps"].as_f64(),
            name: text("name").filter(|_| is_export),
            surround: is_export && asked["surround"] == true,
            encoder: match text("encoder") {
                None if !is_export => PREVIEW.into(),
                encoder => Export::encoder(encoder.as_deref(), is_export && asked["hdr"] == true)?,
            },
        };
        let into = if is_export { app::place(&self.dir, &text("folder").unwrap_or_else(|| "out".into())) } else { self.dir.join(PREVIEWS) };
        {
            let mut job = self.job.lock().unwrap();
            if job.is_running {
                bail!("a render is running already");
            }
            let asked = json!({ "export": is_export, "output": output, "scale": how.scale });
            *job = Job { is_running: true, asked, ..Job::default() };
        }
        let editor = self.clone();
        std::thread::spawn(move || {
            if !is_export {
                // Nobody waits for a preview, and the editor has to answer meanwhile.
                system::step_back();
            }
            let tell = |progress: app::Progress| {
                let mut job = editor.job.lock().unwrap();
                // Threads tell in any order.
                (job.done, job.total) = (job.done.max(progress.done), progress.total);
            };
            let work = || app::render(&editor.dir, output.as_deref(), Some(&into), &how, &tell);
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
            let done = done.unwrap_or_else(|_| Err(anyhow!("the render stopped unexpectedly; the terminal shows why")));
            let mut told = done.unwrap_or_else(|e| app::failure(&e));
            told["export"] = json!(is_export);
            let mut job = editor.job.lock().unwrap();
            (job.is_running, job.told) = (false, told);
        });
        Ok(json!({ "running": true }))
    }

    /// `preview/<output>.mp4` or `out/<output>.mp4`, whole or in part, as a player asks for it.
    fn film(&self, stream: &mut &TcpStream, name: &str, range: Option<&str>) -> Result<()> {
        let (folder, file) = name.split_once('/').unwrap_or_default();
        // A sound to be listened to by itself, from the film's folder or the library.
        let asset = (folder == "asset").then(|| app::sound_file(&self.dir, file).ok()).flatten();
        let folder = match folder {
            "preview" => PREVIEWS,
            "out" => "out",
            "sound" => SOUNDS,
            "asset" if asset.is_some() => "",
            _ => return send(stream, json_answer("404 Not Found", &json!({ "error": "not_found" }))),
        };
        let is_plain = [".mp4", ".wav"].iter().any(|end| file.ends_with(end)) && !file.contains(['/', '\\']) && system::is_file_name(file);
        enum Found {
            File(std::fs::File, u64),
            /// The sound of a film lies in blocks, which are one file only for the player.
            Sound(sound::Blocks),
            /// Made while it is read.
            Rough(Arc<sound::Rough>, usize),
        }
        let blocks = |_| {
            let made = || sound::blocks(&self.dir, file).map(Found::Sound);
            (folder == SOUNDS)
                .then(|| app::rough_sound(&self.dir, file).map(|(rough, first)| Found::Rough(rough, first)).or_else(made))
                .flatten()
        };
        let open = || {
            std::fs::File::open(asset.as_ref().map_or_else(|| self.dir.join(folder).join(file), |(path, _)| path.clone()))
                .and_then(|file| Ok(Found::File(file.try_clone()?, file.metadata()?.len())))
        };
        let found = (is_plain || asset.is_some()).then(|| open().map_or_else(blocks, Some)).flatten();
        let Some(found) = found else { return send(stream, json_answer("404 Not Found", &json!({ "error": "not_found" }))) };
        let length = match &found {
            Found::File(_, length) => *length,
            Found::Sound(blocks) => blocks.size(),
            Found::Rough(rough, first) => rough.size(*first),
        };
        let asked = range.and_then(|range| range.strip_prefix("bytes=")?.split_once('-'));
        let number = |text: &str| text.trim().parse::<u64>().ok();
        let (first, last) = match asked.map(|(first, last)| (number(first), number(last))) {
            Some((Some(first), last)) => (first, last.unwrap_or(u64::MAX)),
            Some((None, Some(end))) => (length.saturating_sub(end), u64::MAX),
            _ => (0, u64::MAX),
        };
        let last = last.min(length.saturating_sub(1));
        if first > last {
            let head = format!(
                "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{length}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            return Ok(stream.write_all(head.as_bytes())?);
        }
        let kind = match &asset {
            Some((_, kind)) => kind,
            None if name.ends_with(".wav") => "audio/wav",
            None => "video/mp4",
        };
        let status = if asked.is_some() { "206 Partial Content" } else { "200 OK" };
        let size = last - first + 1;
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {first}-{last}/{length}\r\nContent-Length: {size}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(head.as_bytes())?;
        match found {
            Found::File(mut file, _) => {
                file.seek(SeekFrom::Start(first))?;
                std::io::copy(&mut BufReader::with_capacity(256 << 10, file.take(size)), stream)?;
                Ok(())
            }
            Found::Sound(blocks) => blocks.send(&self.dir.join(SOUNDS), first, size, stream),
            Found::Rough(rough, block) => rough.send(block, first, size, stream),
        }
    }
}

/// Puts the address of a sound in place of its name in the cache.
fn heard_at(told: &mut Value) {
    let name = told["src"].as_str().and_then(|src| src.rsplit('/').next()).map(|name| format!("/films/sound/{name}"));
    told["src"] = json!(name);
}

fn names(ids: &[Value]) -> Vec<String> {
    ids.iter().filter_map(Value::as_str).map(String::from).collect()
}

/// Four numbers such as `0,0,640,360`.
fn area(text: &str) -> Result<[f32; 4]> {
    let numbers: Vec<f32> = text.split(',').filter_map(|n| n.trim().parse().ok()).filter(|n: &f32| n.is_finite()).collect();
    numbers.try_into().ok().context("`area` must be x,y,w,h in pixels of the film")
}

fn read(reader: &mut impl BufRead) -> Result<Request> {
    let mut lines = Vec::new();
    let mut size = 0;
    loop {
        let mut line = String::new();
        size += reader.by_ref().take(LARGEST_HEAD).read_line(&mut line)? as u64;
        ensure!(size <= LARGEST_HEAD && !line.is_empty(), "the request is not complete");
        if line.trim_end().is_empty() {
            break;
        }
        lines.push(line.trim_end().to_string());
    }
    let first = lines.first().context("the request is empty")?;
    let mut words = first.split(' ');
    let (method, target) = (words.next().unwrap_or_default().to_string(), words.next().unwrap_or("/"));
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let query = query.split('&').filter_map(|pair| pair.split_once('=')).map(|(key, value)| (decoded(key), decoded(value))).collect();
    let head: BTreeMap<String, String> =
        lines[1..].iter().filter_map(|line| line.split_once(':')).map(|(key, value)| (key.to_lowercase(), value.trim().into())).collect();
    let length = head.get("content-length").and_then(|length| length.parse().ok()).unwrap_or(0);
    let mut body = Vec::new();
    if path != "/api/import" {
        ensure!(length <= LARGEST_BODY, "the request is too large");
        body = vec![0; length];
        reader.read_exact(&mut body)?;
    }
    Ok(Request { method, path: decoded(path), query, head, length, body })
}

/// Text from an address, where `%C4%85` stands for a letter.
fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let (mut all, mut i) = (Vec::with_capacity(bytes.len()), 0);
    while i < bytes.len() {
        let hex = bytes.get(i + 1..i + 3).and_then(|hex| std::str::from_utf8(hex).ok()).and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(byte)) => {
                all.push(byte);
                i += 2;
            }
            (b'+', _) => all.push(b' '),
            (byte, _) => all.push(byte),
        }
        i += 1;
    }
    String::from_utf8_lossy(&all).into_owned()
}

/// Reads what is left of a refused request. Closed with unread data, the connection would break before the answer arrives.
fn finish(stream: TcpStream) -> Result<()> {
    stream.shutdown(Shutdown::Write)?;
    stream.set_read_timeout(Some(Duration::from_secs(1)))?;
    std::io::copy(&mut (&stream).take(LARGEST_REFUSED), &mut std::io::sink())?;
    Ok(())
}

fn send(stream: &mut &TcpStream, answer: Answer) -> Result<()> {
    let Answer { status, kind, body } = answer;
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nConnection: close\r\n\r\n",
        body.len()
    );
    // At once: a second small piece could wait until the first one is confirmed.
    Ok(stream.write_all(&[head.as_bytes(), &body].concat())?)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{decoded, PARTS};

    #[test]
    fn addresses() {
        assert_eq!(decoded("Za%C5%BC%C3%B3%C5%82%C4%87+a%2Fb%"), "Zażółć a/b%");
    }

    /// The scripts of the page share their names. One that is declared twice keeps the whole second script from loading.
    #[test]
    fn names_of_the_page_are_its_own() {
        let mut known: HashMap<&str, &str> = HashMap::new();
        for (file, text) in PARTS.iter().filter(|(file, _)| file.ends_with(".js")) {
            for line in text.lines() {
                let line = line.strip_prefix("async ").unwrap_or(line);
                let Some(rest) = ["const ", "let ", "class ", "function "].iter().find_map(|word| line.strip_prefix(word)) else {
                    continue;
                };
                let name = rest.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '$').next().unwrap_or_default();
                let before = (!name.is_empty()).then(|| known.insert(name, file)).flatten();
                assert!(before.is_none(), "{name} is declared in {} and in {file}", before.unwrap_or_default());
            }
        }
        assert!(known.len() > 500);
    }
}
