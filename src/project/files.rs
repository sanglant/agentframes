//! The files a film is made from: bringing them into the project, listing them, and small views of them.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use anyhow::{ensure, Context, Result};
use serde::Serialize;

use super::media::{colours_of, each, part_of, reading};
use crate::live::Kept;
use crate::system;
use crate::video::{self, literal};

const FOLDER: &str = "assets";
const TIMINGS: &str = "timings";
const KINDS: [(&str, &[&str]); 5] = [
    ("video", &["mp4", "mov", "mkv", "webm", "m4v", "avi"]),
    ("image", &["png", "jpg", "jpeg", "webp"]),
    ("svg", &["svg"]),
    ("sound", &["mp3", "wav", "m4a", "aac", "ogg", "flac"]),
    ("font", &["ttf", "otf"]),
];
/// More than anyone looks through, and a guard against a folder that is no project.
const MOST: usize = 1000;

#[derive(Serialize, Debug)]
pub struct Asset {
    /// As it is written in the film: from the project folder.
    pub src: String,
    pub kind: &'static str,
    pub bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<(usize, usize)>,
    /// Pictures a second, of a video.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fps: Option<f64>,
    pub has_sound: bool,
}

pub fn kind_of(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_lowercase();
    KINDS.iter().find(|(_, extensions)| extensions.contains(&extension.as_str())).map(|(kind, _)| *kind)
}

fn describe(dir: &Path, src: String) -> Result<Asset> {
    let path = dir.join(&src);
    let kind = kind_of(&path).context("a kind of file that a film cannot use")?;
    let mut asset = Asset { src, kind, bytes: std::fs::metadata(&path)?.len(), seconds: None, size: None, fps: None, has_sound: false };
    if ["video", "image", "sound"].contains(&kind) {
        let media = video::glance(&path)?;
        asset.has_sound = media.channels > 0;
        asset.size = (media.w > 0 && kind != "sound").then_some(((media.w as f64 * media.sar).round() as usize, media.h));
        asset.fps = (kind == "video" && media.fps > 0.0).then_some((media.fps * 1000.0).round() / 1000.0);
        asset.seconds = (kind != "image").then_some(media.seconds);
    }
    Ok(asset)
}

/// Copies a file into the project. The same file again is not copied twice; another one of the same name gets a number.
pub fn import(dir: &Path, name: &str, mut content: impl Read) -> Result<Asset> {
    let name: String = name.rsplit(['/', '\\']).next().unwrap_or_default().chars().filter(|c| !c.is_control()).collect();
    let name = name.trim_start_matches('.');
    let known = || KINDS.iter().flat_map(|(_, extensions)| extensions.iter().copied()).collect::<Vec<_>>().join(", ");
    ensure!(kind_of(Path::new(name)).is_some(), "\"{name}\" cannot be used in a film; these can: {}", known());
    ensure!(system::is_file_name(name), "\"{name}\" cannot be the name of a file");
    let folder = dir.join(FOLDER);
    std::fs::create_dir_all(&folder).with_context(|| folder.display().to_string())?;
    let part = part_of(&folder.join("import"), "");
    let kept = (|| {
        let mut file = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(&part)?);
        std::io::copy(&mut content, &mut file)?;
        file.flush()?;
        drop(file);
        let hash = |path: &Path| -> Result<blake3::Hash> {
            let mut hasher = blake3::Hasher::new();
            hasher.update_reader(std::fs::File::open(path)?)?;
            Ok(hasher.finalize())
        };
        let own = hash(&part)?;
        let (stem, extension) = name.rsplit_once('.').context("a name with an extension")?;
        let names = std::iter::once(name.to_string()).chain((2..).map(|n| format!("{stem}-{n}.{extension}")));
        for name in names {
            let path = folder.join(&name);
            if path.exists() {
                if hash(&path)? != own {
                    continue;
                }
                system::remove(&part)?;
            } else {
                system::rename(&part, &path)?;
            }
            return Ok(format!("{FOLDER}/{name}"));
        }
        unreachable!("the names do not end")
    })();
    let src = kept.inspect_err(|_: &anyhow::Error| drop(std::fs::remove_file(&part))).with_context(|| format!("importing \"{name}\""))?;
    describe(dir, src.clone()).with_context(|| format!("\"{src}\" is in the project, but cannot be read"))
}

/// Writes word times into the project under a name of their own; a file that someone corrected stays.
pub fn keep_timings(dir: &Path, src: &str, language: &str, words: &[(f64, f64, String)]) -> Result<String> {
    let stem = Path::new(src).file_stem().context("the file has no name")?.to_string_lossy().into_owned();
    let lines: Vec<String> = words.iter().map(|word| serde_json::to_string(word)).collect::<Result<_, _>>()?;
    let text = format!("[\n  {}\n]\n", lines.join(",\n  "));
    let folder = dir.join(TIMINGS);
    std::fs::create_dir_all(&folder).with_context(|| folder.display().to_string())?;
    let names = std::iter::once(format!("{stem}-{language}.json")).chain((2..).map(|n| format!("{stem}-{language}-{n}.json")));
    for name in names {
        let path = folder.join(&name);
        match std::fs::read_to_string(&path) {
            // Git may have written the ends of its lines in the way of Windows.
            Ok(known) if known == text || cfg!(windows) && known.replace("\r\n", "\n") == text => {}
            Ok(_) => continue,
            Err(_) => std::fs::write(&path, &text).with_context(|| path.display().to_string())?,
        }
        return Ok(format!("{TIMINGS}/{name}"));
    }
    unreachable!("the names do not end")
}

/// Every file of the project that a film can use, by name.
pub fn list(dir: &Path) -> Vec<Asset> {
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let (path, name) = (entry.path(), entry.file_name());
            let is_hidden = name.to_string_lossy().starts_with('.') || folder == dir && name == "out";
            let Ok(kind) = entry.file_type() else { continue };
            if is_hidden || paths.len() >= MOST {
                continue;
            }
            if kind.is_dir() {
                folders.push(path);
            } else if kind_of(&path).is_some() {
                paths.push(path);
            }
        }
    }
    paths.sort();
    let names = paths.iter().filter_map(|path| system::as_written(path.strip_prefix(dir).ok()?));
    let names: Vec<String> = names.collect();
    // In several threads, because a program looks at each file.
    each(&names, |src| describe(dir, src.clone())).into_iter().flatten().collect()
}

/// How loud a file is over its length: the largest value, from 0 to 1, of each of `count` equal parts.
pub fn peaks(path: &Path, count: usize) -> Result<Vec<f32>> {
    static KNOWN: Kept<Arc<Vec<f32>>> = Kept::new(16 << 20);
    ensure!((1..=20000).contains(&count), "the number of parts must be from 1 to 20000");
    KNOWN.get(path, &count.to_string(), || Ok((Arc::new(listen(path, count)?), count * 4))).map(|peaks| peaks.to_vec())
}

fn listen(path: &Path, count: usize) -> Result<Vec<f32>> {
    let mut c = video::ffmpeg();
    c.arg("-i").arg(literal(path)).args(["-map", "0:a:0", "-ac", "1", "-ar", "8000", "-f", "s16le", "-"]);
    let out = output(c)?;
    let samples: Vec<i32> = out.chunks_exact(2).map(|b| i32::from(i16::from_le_bytes([b[0], b[1]])).abs()).collect();
    let part = |i: usize| samples.len() * i / count;
    let loudest = |i: usize| samples[part(i)..part(i + 1).max(part(i))].iter().max().copied().unwrap_or(0);
    Ok((0..count).map(|i| (loudest(i) as f32 / 32768.0 * 1000.0).round() / 1000.0).collect())
}

/// A small JPEG of a picture, or of a video at this time. What one can see through lies on grey.
pub fn thumb(path: &Path, seconds: f64, width: usize) -> Result<Vec<u8>> {
    static KNOWN: Kept<Arc<Vec<u8>>> = Kept::new(64 << 20);
    let make = || shrink(path, seconds, width).map(|picture| (picture.len(), Arc::new(picture))).map(|(size, picture)| (picture, size));
    KNOWN.get(path, &format!("{seconds:.3} {width}"), make).map(|picture| picture.to_vec())
}

fn shrink(path: &Path, seconds: f64, width: usize) -> Result<Vec<u8>> {
    let mut c = video::ffmpeg();
    let media = video::glance(path)?;
    c.args(reading(&media));
    if kind_of(path) == Some("video") {
        c.args(["-ss", &format!("{:.3}", seconds.max(0.0))]);
    }
    let (before, place) = colours_of(&media);
    let mut size = format!("{before}scale='min({},iw)':-2{place}", width.clamp(16, 1920) / 2 * 2);
    if media.alpha {
        size += ",format=rgba,split[a][b];[a]drawbox=color=0x808080:t=fill:replace=1[grey];[grey][b]overlay=format=rgb";
    }
    // Every pixel keeps its colour, so there is no place for ffmpeg to take differently.
    size += ",format=yuvj444p";
    c.arg("-i").arg(literal(path)).args(["-frames:v", "1", "-vf", &size, "-q:v", "4", "-f", "mjpeg", "-"]);
    let picture = output(c)?;
    ensure!(!picture.is_empty(), "there is no picture at {seconds} s");
    Ok(picture)
}

fn output(mut c: Command) -> Result<Vec<u8>> {
    let out = c.stdin(Stdio::null()).output().context("ffmpeg")?;
    ensure!(out.status.success(), "ffmpeg failed ({}): {}", out.status, String::from_utf8_lossy(&out.stderr).trim());
    Ok(out.stdout)
}
