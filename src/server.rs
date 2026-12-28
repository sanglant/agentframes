//! The editor's local server: one page, and the actions of the project as JSON over HTTP. Only this computer can reach it.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, ensure, Context, Result};
use serde_json::{json, Value};

use crate::app;
use crate::project::film::Export;
use crate::project::history::{Author, EditError, Store};

const PORT: u16 = 7878;
const PAGE: &str = include_str!("editor/index.html");
const LARGEST_HEAD: u64 = 64 << 10;
const LARGEST_BODY: usize = 16 << 20;
const PREVIEWS: &str = ".agentframes/cache/preview";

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
}

struct Request {
    method: String,
    path: String,
    query: BTreeMap<String, String>,
    head: BTreeMap<String, String>,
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
    let listener = match port {
        Some(port) => TcpListener::bind((Ipv4Addr::LOCALHOST, port)).with_context(|| format!("port {port}"))?,
        None => (PORT..PORT + 20)
            .find_map(|port| TcpListener::bind((Ipv4Addr::LOCALHOST, port)).ok())
            .with_context(|| format!("no free port from {PORT} on"))?,
    };
    let port = listener.local_addr()?.port();
    let url = format!("http://127.0.0.1:{port}/");
    println!("The editor is at {url} - stop it with Ctrl+C.");
    if std::env::var_os("AGENTFRAMES_NO_BROWSER").is_none() {
        let _ = Command::new("xdg-open").arg(&url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    }
    let editor = Arc::new(Editor { dir: dir.canonicalize()?, port, job: Mutex::default() });
    for stream in listener.incoming().flatten() {
        let editor = editor.clone();
        std::thread::spawn(move || {
            // The browser went away; there is nobody to tell.
            let _ = editor.connection(stream);
        });
    }
    Ok(())
}

impl Editor {
    fn connection(self: &Arc<Self>, mut stream: TcpStream) -> Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        let request = match read(&stream) {
            Ok(request) => request,
            Err(e) => return send(&mut stream, json_answer("400 Bad Request", &app::failure(&e))),
        };
        if let Err(e) = self.is_own(&request) {
            return send(&mut stream, json_answer("403 Forbidden", &app::failure(&e)));
        }
        if let ("GET", Some(name)) = (request.method.as_str(), request.path.strip_prefix("/films/")) {
            return self.film(&mut stream, name, request.head.get("range").map(String::as_str));
        }
        let answer = self.answer(&request).unwrap_or_else(|e| {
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
            return Ok(());
        }
        let origin = request.head.get("origin");
        ensure!(
            origin.is_none_or(|origin| names.iter().any(|name| *origin == format!("http://{name}"))),
            "this page may not change the film"
        );
        ensure!(request.head.get("content-type").is_some_and(|kind| kind.starts_with("application/json")), "the body must be JSON");
        Ok(())
    }

    fn answer(self: &Arc<Self>, request: &Request) -> Result<Answer> {
        let dir = &self.dir;
        let word = |key: &str| request.query.get(key).map(String::as_str);
        let body = || serde_json::from_slice::<Value>(&request.body).context("the body is not JSON");
        let told = match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/") => return Ok(Answer { status: "200 OK", kind: "text/html; charset=utf-8", body: PAGE.into() }),
            ("GET", "/api/revision") => json!({ "revision": Store::open(dir)?.project()?.revision() }),
            ("GET", "/api/film") => {
                let mut told = app::get(dir, None)?;
                told["template"] = app::get(dir, Some("template"))?["value"].take();
                told["script"] = app::get(dir, Some("script"))?["value"].take();
                told
            }
            ("GET", "/api/check") => app::check(dir, word("output"))?,
            ("GET", "/api/boxes") => app::boxes(dir, word("output"), word("scene").context("`scene` is missing")?)?,
            ("GET", "/api/history") => app::history(dir, None)?,
            ("GET", "/api/frame") => {
                let time = word("t").and_then(|t| t.parse().ok()).context("`t` is missing: seconds of the film")?;
                let width = word("w").and_then(|w| w.parse().ok()).unwrap_or(1280);
                let body = app::picture(dir, word("output"), Some(time), width)?;
                return Ok(Answer { status: "200 OK", kind: "image/jpeg", body });
            }
            ("POST", "/api/edit") => {
                let body = body()?;
                app::edit(dir, body["base"].as_str().context("`base` is missing")?, body["ops"].clone(), Author::Editor)?
            }
            ("POST", "/api/undo") => app::undo(dir, body()?["seq"].as_u64().context("`seq` is missing")?, Author::Editor)?,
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

    /// Starts a render: a preview into the cache, or an export into the film's `out` folder.
    fn render(self: &Arc<Self>, asked: &Value) -> Result<Value> {
        let is_export = asked["export"] == true;
        let output = asked["output"].as_str().map(String::from);
        let how = Export { scale: asked["scale"].as_u64().unwrap_or(1) as usize, ..Export::default() };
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
            let into = editor.dir.join(if is_export { "out" } else { PREVIEWS });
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
    fn film(&self, stream: &mut TcpStream, name: &str, range: Option<&str>) -> Result<()> {
        let (folder, file) = name.split_once('/').unwrap_or_default();
        let folder = match folder {
            "preview" => PREVIEWS,
            "out" => "out",
            _ => return send(stream, json_answer("404 Not Found", &json!({ "error": "not_found" }))),
        };
        let is_plain = file.ends_with(".mp4") && !file.contains(['/', '\\']);
        let opened = std::fs::File::open(self.dir.join(folder).join(file)).ok().filter(|_| is_plain);
        let Some(mut file) = opened else { return send(stream, json_answer("404 Not Found", &json!({ "error": "not_found" }))) };
        let length = file.metadata()?.len();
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
        let status = if asked.is_some() { "206 Partial Content" } else { "200 OK" };
        let size = last - first + 1;
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: video/mp4\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {first}-{last}/{length}\r\nContent-Length: {size}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
        )?;
        file.seek(SeekFrom::Start(first))?;
        std::io::copy(&mut file.take(size), stream)?;
        Ok(())
    }
}

fn read(stream: &TcpStream) -> Result<Request> {
    let mut reader = BufReader::new(stream.take(LARGEST_HEAD + LARGEST_BODY as u64));
    let mut lines = Vec::new();
    let mut size = 0;
    loop {
        let mut line = String::new();
        size += reader.read_line(&mut line)? as u64;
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
    ensure!(length <= LARGEST_BODY, "the request is too large");
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    Ok(Request { method, path: decoded(path), query, head, body })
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

fn send(stream: &mut TcpStream, answer: Answer) -> Result<()> {
    let Answer { status, kind, body } = answer;
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    Ok(stream.write_all(&body)?)
}

#[cfg(test)]
mod tests {
    use super::decoded;

    #[test]
    fn addresses() {
        assert_eq!(decoded("Za%C5%BC%C3%B3%C5%82%C4%87+a%2Fb%"), "Zażółć a/b%");
    }
}
