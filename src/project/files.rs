//! The files a film is made from: bringing them into the project, listing them, and small views of them.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use anyhow::{bail, ensure, Context, Result};
use serde::Serialize;

use super::about::{self, About};
use super::library;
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
/// Packs of sounds have thousands.
const MOST_OWN: usize = 20_000;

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
    pub has_sound: bool,
    /// Whose it is: `film`, or `user` for the library.
    pub from: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<About>,
}

/// What lies in a folder of files.
#[derive(Serialize, Debug, Default)]
pub struct Listed {
    pub assets: Vec<Asset>,
    /// Descriptions whose file is not there, such as in a library that somebody shared without its sounds.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<Missing>,
    /// Files that no film can name, and why.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub refused: Vec<(String, String)>,
    /// How many files are not listed, because there are too many.
    #[serde(skip_serializing_if = "is_zero")]
    pub more: usize,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

#[derive(Serialize, Debug)]
pub struct Missing {
    pub src: String,
    pub about: About,
}

pub fn kind_of(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_lowercase();
    KINDS.iter().find(|(_, extensions)| extensions.contains(&extension.as_str())).map(|(kind, _)| *kind)
}

fn describe(dir: &Path, src: String) -> Result<Asset> {
    let path = library::path(dir, &src)?;
    let kind = kind_of(&path).context("a kind of file that a film cannot use")?;
    let from = if library::name(&src).is_some() { "user" } else { "film" };
    let about = about::of(&path).map(About::short);
    let mut asset = Asset { src, kind, bytes: std::fs::metadata(&path)?.len(), seconds: None, size: None, has_sound: false, from, about };
    if ["video", "image", "sound"].contains(&kind) {
        let media = video::glance(&path)?;
        asset.has_sound = media.channels > 0;
        asset.size = (media.w > 0 && kind != "sound").then_some(((media.w as f64 * media.sar).round() as usize, media.h));
        asset.seconds = (kind != "image").then_some(media.seconds);
    }
    Ok(asset)
}

/// Copies a file into the project, or into the library. The same file again is not copied twice; another one of the same name gets a
/// number. `library` is the folder in there, empty for its first one.
pub fn import(dir: &Path, name: &str, mut content: impl Read, library: Option<&str>) -> Result<Asset> {
    let name: String = name.rsplit(['/', '\\']).next().unwrap_or_default().chars().filter(|c| !c.is_control()).collect();
    let name = name.trim_start_matches('.');
    let known = || KINDS.iter().flat_map(|(_, extensions)| extensions.iter().copied()).collect::<Vec<_>>().join(", ");
    ensure!(kind_of(Path::new(name)).is_some(), "\"{name}\" cannot be used in a film; these can: {}", known());
    ensure!(system::is_file_name(name), "\"{name}\" cannot be the name of a file");
    if let Some(fault) = library::fault(name).filter(|_| library.is_some()) {
        bail!("{fault}; give it another name first");
    }
    let folder = library.map_or_else(|| dir.join(FOLDER), |inside| library::assets().join(inside));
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
            return Ok(match library {
                None => format!("{FOLDER}/{name}"),
                Some("") => library::named(&name),
                Some(inside) => library::named(&format!("{inside}/{name}")),
            });
        }
        unreachable!("the names do not end")
    })();
    let src = kept.inspect_err(|_: &anyhow::Error| drop(std::fs::remove_file(&part))).with_context(|| format!("importing \"{name}\""))?;
    describe(dir, src.clone()).with_context(|| format!("\"{src}\" was copied, but cannot be read"))
}

/// Writes word times into the project under a name of their own; a file that someone corrected stays.
pub fn keep_timings(dir: &Path, src: &str, language: &str, words: &[(f64, f64, String)]) -> Result<String> {
    let stem = Path::new(library::name(src).unwrap_or(src)).file_stem().context("the file has no name")?.to_string_lossy().into_owned();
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

/// Every file that the film can use, by name: those of the project, then those of the library.
pub fn list(dir: &Path) -> Listed {
    let mut listed = Listed::default();
    for (folder, is_user) in [(dir.to_path_buf(), false), (library::assets(), true)] {
        let (paths, texts, more) = walk(&folder, !is_user);
        listed.more += more;
        let name_of = |path: &Path| {
            let name = system::as_written(path.strip_prefix(&folder).ok()?)?;
            Some(if is_user { library::named(&name) } else { name })
        };
        let is_refused = |name: &String| library::name(name).and_then(library::fault);
        let names: Vec<String> = paths.iter().filter_map(|path| name_of(path)).collect();
        listed.refused.extend(names.iter().filter_map(|name| Some((name.clone(), is_refused(name)?))));
        let names: Vec<String> = names.into_iter().filter(|name| is_refused(name).is_none()).collect();
        // In several threads, because a program looks at each file.
        listed.assets.extend(each(&names, |src| describe(dir, src.clone())).into_iter().flatten());
        listed.missing.extend(texts.iter().filter_map(|text| {
            let file = text.with_extension("");
            (kind_of(&file).is_some() && !file.exists()).then_some(())?;
            Some(Missing { src: name_of(&file)?, about: about::of(&file)?.short() })
        }));
    }
    listed
}

/// The files in a folder that a film can use, and the texts, each sorted.
fn walk(folder: &Path, is_film: bool) -> (Vec<PathBuf>, Vec<PathBuf>, usize) {
    let (mut paths, mut texts, mut more) = (Vec::new(), Vec::new(), 0);
    let most = if is_film { MOST } else { MOST_OWN };
    let mut folders = vec![folder.to_path_buf()];
    while let Some(inside) = folders.pop() {
        for entry in std::fs::read_dir(&inside).into_iter().flatten().flatten() {
            let (path, name) = (entry.path(), entry.file_name());
            let is_hidden = name.to_string_lossy().starts_with('.') || is_film && inside == folder && name == "out";
            let Ok(kind) = entry.file_type() else { continue };
            if is_hidden {
                continue;
            }
            if kind.is_dir() {
                // What belongs to a skill is no file of the film.
                if !path.join("SKILL.md").is_file() {
                    folders.push(path);
                }
            } else if kind_of(&path).is_some() {
                if paths.len() < most {
                    paths.push(path);
                } else {
                    more += 1;
                }
            } else if path.extension().is_some_and(|extension| extension == "md") {
                texts.push(path);
            }
        }
    }
    paths.sort();
    texts.sort();
    (paths, texts, more)
}

/// The description of a file as it was written, and the file as the list shows it. With `text` it is written first.
pub fn described(dir: &Path, src: &str, text: Option<&str>) -> Result<(Asset, Option<String>)> {
    let path = library::path(dir, src)?;
    let is_own = library::name(src).is_some() || Path::new(src).components().all(|part| matches!(part, std::path::Component::Normal(_)));
    ensure!(is_own && kind_of(&path).is_some() && path.is_file(), "there is no picture, video, sound or font \"{src}\"");
    text.map_or(Ok(()), |text| about::write(&path, text))?;
    Ok((describe(dir, src.into())?, about::text_of(&path)))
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
