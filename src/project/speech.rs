//! What is said in a file, as words with their times. The recognizers are programs of their own that a person installs;
//! none is part of this one, and none is ever downloaded from here.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::listen;
use super::media::{content_hash, part_of, CLIPS};
use crate::system;
use crate::video::{self, literal};

const FOLDER: &str = ".agentframes/cache/speech";
/// Goes into every key: raise it when the same file would give other words.
const RECIPE: u32 = 1;
const RATE: usize = 16000;
/// Speech is given to a program without word times in pieces divided by pauses of at least this many seconds.
const BREATH: f64 = 0.5;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Program {
    #[default]
    TinyAsr,
    Whisper,
    Kirinki,
}

/// What a person needs to know to choose a program and to install it.
pub struct About {
    pub name: &'static str,
    pub file: &'static str,
    pub source: &'static str,
    pub models: &'static str,
    pub download: &'static str,
    pub license: &'static str,
    /// Whether it tells when each word is said.
    pub has_times: bool,
}

pub const PROGRAMS: [Program; 3] = [Program::TinyAsr, Program::Whisper, Program::Kirinki];

impl Program {
    pub fn key(self) -> &'static str {
        match self {
            Program::TinyAsr => "tinyasr",
            Program::Whisper => "whisper",
            Program::Kirinki => "kirinki",
        }
    }

    pub fn named(name: &str) -> Result<Program> {
        let known = PROGRAMS.map(Program::key).join(", ");
        PROGRAMS.into_iter().find(|program| program.key() == name).with_context(|| format!("there is no program \"{name}\"; use {known}"))
    }

    pub fn about(self) -> About {
        match self {
            Program::TinyAsr => About {
                name: "TinyASR",
                file: "agentframes-tinyasr",
                source: "https://github.com/dkaraush/tinyasr",
                models: "silero_vad.onnx and a model named by its languages, such as pl-cs-sk.tzf, both unpacked,",
                download: "about 35 MB for each group of languages",
                license: "GPL-3.0",
                has_times: true,
            },
            Program::Whisper => About {
                name: "Whisper",
                file: "whisper-cli",
                source: "https://github.com/ggml-org/whisper.cpp",
                models: "a `ggml-*.bin` model (of several, the largest is used)",
                download: "190 MB (small-q5_1) to 1.6 GB (large-v3-turbo)",
                license: "MIT",
                has_times: true,
            },
            Program::Kirinki => About {
                name: "Kirinki",
                file: "kirinki_cli",
                source: "https://github.com/Feanor-Labs/kirinki",
                models: "the model kirinki-global-v1.kbin",
                download: "133 MB for 12 languages",
                license: "Apache-2.0",
                has_times: false,
            },
        }
    }

    /// Where its files are looked for.
    pub fn folder(self) -> PathBuf {
        let given = std::env::var_os("AGENTFRAMES_SPEECH").map(PathBuf::from);
        given.unwrap_or_else(|| system::data_folder().join("agentframes").join("speech")).join(self.key())
    }

    fn program(self) -> Result<PathBuf> {
        let file = self.about().file;
        let places = std::iter::once(self.folder()).chain(system::paths());
        let file = system::program_in(places, file).with_context(|| format!("there is no program `{file}`"))?;
        // It may work in another folder than this one.
        std::path::absolute(file).context("the path of the program")
    }

    fn models(self) -> Vec<PathBuf> {
        let entries = std::fs::read_dir(self.folder()).into_iter().flatten().flatten();
        let fits = |path: &PathBuf| {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            match self {
                Program::TinyAsr => name.ends_with(".tzf"),
                Program::Whisper => name.starts_with("ggml-") && name.ends_with(".bin"),
                Program::Kirinki => name.ends_with(".kbin"),
            }
        };
        let mut models: Vec<PathBuf> = entries.map(|entry| entry.path()).filter(fits).collect();
        models.sort_by_key(|path| (std::cmp::Reverse(path.metadata().map_or(0, |data| data.len())), path.clone()));
        models
    }

    /// The program and the model for a language.
    fn ready(self, language: &str) -> Result<(PathBuf, PathBuf)> {
        let program = self.program()?;
        let models = self.models();
        ensure!(!models.is_empty(), "there is no model");
        if self == Program::TinyAsr {
            ensure!(self.folder().join("silero_vad.onnx").is_file(), "there is no silero_vad.onnx");
            let knows =
                |path: &&PathBuf| path.file_stem().is_some_and(|stem| stem.to_string_lossy().split('-').any(|part| part == language));
            let model = models.iter().find(knows).with_context(|| format!("no model is named for the language \"{language}\""))?;
            return Ok((program, model.clone()));
        }
        Ok((program, models[0].clone()))
    }

    /// Whether it could be used, for each program, with what is missing.
    pub fn state(self) -> Value {
        let About { name, file, source, models, download, license, has_times } = self.about();
        let found: Vec<String> = self.models().iter().filter_map(|path| Some(path.file_name()?.to_str()?.into())).collect();
        let missing = self.program().err().or_else(|| found.is_empty().then(|| anyhow::anyhow!("there is no model")));
        json!({ "id": self.key(), "name": name, "installed": missing.is_none(), "missing": missing.map(|e| e.to_string()), "models": found,
            "folder": self.folder(), "program": format!("{file}{}", std::env::consts::EXE_SUFFIX), "needs": models, "source": source, "download": download, "license": license,
            "word_times": has_times })
    }
}

type Word = (f64, f64, String);

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Said {
    pub program: Program,
    pub model: String,
    pub language: String,
    pub words: Vec<Word>,
    /// Length of the file, the time the program took and the most memory it had, in seconds and MB.
    pub seconds: f64,
    pub took: f64,
    pub memory: Option<f64>,
}

impl Said {
    pub fn text(&self) -> String {
        self.words.iter().map(|(_, _, word)| word.as_str()).collect::<Vec<_>>().join(" ")
    }
}

/// The words of a file of the project, once per content, program and model.
pub fn said(dir: &Path, path: &Path, language: &str, with: Program) -> Result<Said> {
    let language = language.split(['-', '_']).next().unwrap_or_default().to_lowercase();
    ensure!(language.len() >= 2 && language.bytes().all(|b| b.is_ascii_lowercase()), "\"{language}\" is not a language such as \"en\"");
    let About { name, .. } = with.about();
    let (program, model) = with.ready(&language).map_err(|e| {
        let folder = with.folder();
        anyhow::anyhow!("{name} cannot be used: {e}; `agentframes speech` tells what belongs into {}", folder.display())
    })?;
    let model_name = model.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let folder = dir.join(FOLDER);
    std::fs::create_dir_all(&folder).with_context(|| folder.display().to_string())?;
    let hash = content_hash(&dir.join(CLIPS), path).with_context(|| path.display().to_string())?;
    let size = model.metadata().map_or(0, |data| data.len());
    let known = folder.join(format!(
        "{hash}-{}.json",
        &blake3::hash(format!("{RECIPE} {with:?} {model_name} {size} {language}").as_bytes()).to_hex()[..16]
    ));
    if let Some(said) = std::fs::read(&known).ok().and_then(|text| serde_json::from_slice(&text).ok()) {
        system::touch(&known);
        return Ok(said);
    }

    let sound = decode(path)?;
    let seconds = sound.len() as f64 / RATE as f64;
    let work = Work { program: &program, model: &model, language: &language, sound: &sound, folder: &folder };
    let (words, took, memory) = match with {
        Program::TinyAsr => work.tinyasr(&with.folder().join("silero_vad.onnx")),
        Program::Whisper => work.whisper(),
        Program::Kirinki => work.kirinki(&listen::heard(dir, path)?.speech),
    }
    .with_context(|| name.to_string())?;
    let said =
        Said { program: with, model: model_name, language, words: ordered(words, seconds), seconds, took: took.as_secs_f64(), memory };
    let part = part_of(&known, "");
    std::fs::write(&part, serde_json::to_string(&said)?)
        .and_then(|()| system::settle(&part, &known))
        .with_context(|| known.display().to_string())?;
    Ok(said)
}

/// The programs overlap words by a few milliseconds; `timings` have to run forwards.
fn ordered(words: Vec<Word>, seconds: f64) -> Vec<Word> {
    let mut last = 0.0f64;
    let words = words.into_iter().filter(|(_, _, word)| !word.trim().is_empty());
    words
        .map(|(start, end, word)| {
            let start = start.clamp(last.min(seconds), seconds);
            last = start;
            let round = |t: f64| (t * 1000.0).round() / 1000.0;
            (round(start), round(end.clamp(start, seconds)), word.trim().to_string())
        })
        .collect()
}

fn decode(path: &Path) -> Result<Vec<i16>> {
    let mut c = video::ffmpeg();
    c.arg("-i").arg(literal(path)).args(["-map", "0:a:0", "-ac", "1", "-ar", "16000", "-f", "s16le", "-"]);
    let out = c.stdin(Stdio::null()).output().context("ffmpeg")?;
    ensure!(out.status.success(), "{} has no sound that can be read", path.display());
    Ok(out.stdout.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect())
}

struct Work<'a> {
    program: &'a Path,
    model: &'a Path,
    language: &'a str,
    sound: &'a [i16],
    folder: &'a Path,
}

type Heard = (Vec<Word>, Duration, Option<f64>);

impl Work<'_> {
    fn tinyasr(&self, voices: &Path) -> Result<Heard> {
        #[derive(Deserialize)]
        struct Unit {
            text: String,
            start: f64,
            end: f64,
        }
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
        let mut c = system::command(self.program);
        // Programs in C get their arguments in an old encoding on Windows, but any folder to work in.
        let (model, voices) = (near(&mut c, self.model), near(&mut c, voices));
        c.arg(model).arg(voices).args([self.language, &threads.to_string()]);
        let input: Vec<u8> = self.sound.iter().flat_map(|s| (f32::from(*s) / 32768.0).to_le_bytes()).collect();
        let (told, took, memory) = run(c, &input)?;
        let mut words = Vec::new();
        for line in told.lines().filter(|line| !line.trim().is_empty()) {
            let units: Vec<Unit> = serde_json::from_str(line).context("its answer cannot be read")?;
            words.extend(units.into_iter().map(|unit| (unit.start, unit.end, unit.text)));
        }
        Ok((words, took, memory))
    }

    fn whisper(&self) -> Result<Heard> {
        #[derive(Deserialize)]
        struct Answer {
            transcription: Vec<Unit>,
        }
        #[derive(Deserialize)]
        struct Unit {
            text: String,
            offsets: Offsets,
        }
        #[derive(Deserialize)]
        struct Offsets {
            from: f64,
            to: f64,
        }
        let files = Files::new(self.folder, &[self.sound])?;
        let answer = files.0[0].with_extension("json");
        let mut c = system::command(self.program);
        // One word per piece, which gives every word a time.
        c.args(["-l", self.language, "-ml", "1", "-sow", "-np", "-oj", "-of"]).arg(files.0[0].with_extension(""));
        let model = near(&mut c, self.model);
        c.arg("-m").arg(model).arg("-f").arg(&files.0[0]);
        let (_, took, memory) = run(c, &[])?;
        let text = std::fs::read(&answer).context("it wrote no answer")?;
        let answer: Answer = serde_json::from_str(&String::from_utf8_lossy(&text)).context("its answer cannot be read")?;
        let words = answer.transcription.into_iter().map(|unit| (unit.offsets.from / 1000.0, unit.offsets.to / 1000.0, unit.text));
        Ok((words.collect(), took, memory))
    }

    /// It tells no times, so every stretch of speech is heard on its own and its words are spread over it.
    fn kirinki(&self, speech: &[(f64, f64)]) -> Result<Heard> {
        #[derive(Deserialize)]
        struct Answer {
            text: String,
        }
        let mut stretches: Vec<(f64, f64)> = Vec::new();
        for (from, to) in speech {
            match stretches.last_mut() {
                Some(last) if from - last.1 < BREATH => last.1 = *to,
                _ => stretches.push((*from, *to)),
            }
        }
        if stretches.is_empty() {
            return Ok((Vec::new(), Duration::ZERO, None));
        }
        let at = |t: f64| ((t * RATE as f64) as usize).min(self.sound.len());
        let pieces: Vec<&[i16]> = stretches.iter().map(|(from, to)| &self.sound[at((from - 0.15).max(0.0))..at(to + 0.15)]).collect();
        let files = Files::new(self.folder, &pieces)?;
        let mut c = system::command(self.program);
        c.args(["--model", "global", "--mode", "verbatim", "--json", "--lang", self.language, "--kbin"]).arg(self.model);
        for file in &files.0 {
            c.arg("--wav").arg(file);
        }
        let (told, took, memory) = run(c, &[])?;
        let answers: Vec<Answer> = told
            .lines()
            .filter(|line| line.starts_with('{'))
            .map(serde_json::from_str)
            .collect::<Result<_, _>>()
            .context("its answer cannot be read")?;
        ensure!(answers.len() == stretches.len(), "it answered {} of {} pieces", answers.len(), stretches.len());
        let words = answers.iter().zip(&stretches).flat_map(|(answer, stretch)| spread(&answer.text, *stretch));
        Ok((words.collect(), took, memory))
    }
}

/// A file as a program is told it: on Windows by its name alone, from the folder where it lies.
fn near(c: &mut Command, file: &Path) -> PathBuf {
    let (Some(folder), Some(name)) = (file.parent().filter(|_| cfg!(windows)), file.file_name()) else { return file.into() };
    c.current_dir(folder);
    name.into()
}

/// Words over a time, each for as long as its letters are many.
fn spread(text: &str, (from, to): (f64, f64)) -> Vec<Word> {
    let letters = |word: &str| word.chars().count() as f64 + 1.0;
    let all: f64 = text.split_whitespace().map(letters).sum();
    let mut now = from;
    let word = |word: &str| {
        let start = now;
        now += letters(word) / all * (to - from);
        (start, now, word.to_string())
    };
    text.split_whitespace().map(word).collect()
}

/// Sound files for a program to read, gone when it is done, together with its answers.
struct Files(Vec<PathBuf>);

impl Files {
    fn new(folder: &Path, pieces: &[&[i16]]) -> Result<Files> {
        let mut files = Files(Vec::new());
        let base = part_of(&folder.join("sound"), "");
        for (n, piece) in pieces.iter().enumerate() {
            let file = base.with_extension(format!("{n}.wav"));
            files.0.push(file.clone());
            let bytes = piece.len() as u32 * 2;
            let mut wav = Vec::with_capacity(44 + piece.len() * 2);
            wav.extend(b"RIFF");
            wav.extend((36 + bytes).to_le_bytes());
            wav.extend(b"WAVEfmt ");
            wav.extend(16u32.to_le_bytes());
            [1u16, 1].iter().for_each(|n| wav.extend(n.to_le_bytes()));
            [RATE as u32, RATE as u32 * 2].iter().for_each(|n| wav.extend(n.to_le_bytes()));
            [2u16, 16].iter().for_each(|n| wav.extend(n.to_le_bytes()));
            wav.extend(b"data");
            wav.extend(bytes.to_le_bytes());
            wav.extend(piece.iter().flat_map(|s| s.to_le_bytes()));
            std::fs::write(&file, wav).with_context(|| file.display().to_string())?;
        }
        Ok(files)
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        for file in &self.0 {
            let _ = std::fs::remove_file(file);
            let _ = std::fs::remove_file(file.with_extension("json"));
        }
    }
}

/// Runs a program to its end: what it wrote, how long it took, and the most memory it had in MB.
fn run(mut c: Command, input: &[u8]) -> Result<(String, Duration, Option<f64>)> {
    let begun = Instant::now();
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().context("it does not start")?;
    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    std::thread::scope(|scope| {
        scope.spawn(move || {
            // A program that stops early says why itself.
            stdin.map(|mut stdin| stdin.write_all(input))
        });
        let told = scope.spawn(move || read(stdout));
        let said = scope.spawn(move || read(stderr));
        let mut memory = None;
        let ended = loop {
            memory = system::most_memory(&child).or(memory);
            if let Some(ended) = child.try_wait()? {
                break ended;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let took = begun.elapsed();
        let (told, said) = (told.join().expect("reading does not panic"), said.join().expect("reading does not panic"));
        if !ended.success() {
            let why: Vec<&str> = said.lines().rev().filter(|line| !line.trim().is_empty()).take(3).collect();
            bail!("it failed ({ended}): {}", why.into_iter().rev().collect::<Vec<_>>().join("; "));
        }
        Ok((told, took, memory))
    })
}

fn read(from: Option<impl Read>) -> String {
    let mut all = Vec::new();
    // What came before a failure is still worth telling.
    let _ = from.map(|mut from| from.read_to_end(&mut all));
    String::from_utf8_lossy(&all).into_owned()
}
