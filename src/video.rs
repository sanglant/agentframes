use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::SystemTime;

use anyhow::{bail, ensure, Context, Result};
use multiversion::multiversion;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use skia_safe::{images, AlphaType, ColorType, Data, IRect, Image, ImageInfo};

use crate::hdr;
use crate::live;
use crate::model::{Film, Raw, Reel, VideoLayer};
use crate::project::media::part_of;
use crate::system::{self, widen};
use crate::tiles::Tiles;

pub(crate) fn ffmpeg() -> Command {
    let mut c = system::command("ffmpeg");
    c.args(["-y", "-nostats", "-loglevel", "error"]);
    c
}

/// An output path that ffmpeg takes as a file name even if it looks like `protocol:something`.
pub(crate) fn literal(path: &Path) -> OsString {
    let mut name = OsString::from("file:");
    name.push(path);
    name
}

fn run(mut c: Command, what: &str) -> Result<()> {
    ensure!(c.stdin(Stdio::null()).status().context("ffmpeg")?.success(), "{what} failed");
    Ok(())
}

/// How a recording's YUV values stand for colours.
#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Matrix {
    /// Also what an untagged file is taken to be.
    #[default]
    Bt601,
    Bt709,
    /// BT.2020 with the light of HDR, in HLG or PQ. Only an HDR film reads a clip like this.
    Hlg,
    Pq,
}

impl Matrix {
    pub fn is_hdr(self) -> bool {
        matches!(self, Matrix::Hlg | Matrix::Pq)
    }
}

/// What ffprobe says about a file. A file without a picture has `w == 0`.
#[derive(Debug, Clone)]
pub struct Media {
    /// Size as decoded, so after rotation.
    pub w: usize,
    pub h: usize,
    pub fps: f64,
    pub constant_fps: bool,
    pub frames: usize,
    pub seconds: f64,
    pub matrix: Matrix,
    /// The matrix the file is tagged with, as ffprobe names it; empty when untagged.
    pub color_space: String,
    pub primaries: String,
    pub transfer: String,
    /// Profile of Dolby Vision, and what its picture is without it: 0 if nothing that others can show.
    pub dolby: Option<[u64; 2]>,
    pub full_range: bool,
    pub pix_fmt: String,
    /// Width of a pixel over its height, as decoded.
    pub sar: f64,
    /// Seconds from the start of the file to the first picture, and how long the pictures last; 0 if not told.
    pub video_start: f64,
    pub video_seconds: f64,
    /// The container, as ffprobe names it.
    pub format: String,
    pub codec: String,
    /// Of the first sound track; 0 without one.
    pub channels: u32,
    pub alpha: bool,
    pub rotation: i32,
    /// The file also asks to be shown as in a mirror.
    pub mirrored: bool,
}

pub fn probe(path: &Path) -> Result<Media> {
    look(path, true)
}

/// Like `probe`, but quick for long files, because it does not count the frames.
pub fn glance(path: &Path) -> Result<Media> {
    look(path, false)
}

/// The editor asks for the same files again with every picture, so what ffprobe said is kept until a file changes.
fn look(path: &Path, counts: bool) -> Result<Media> {
    type Told = Option<((u64, SystemTime), Media)>;
    static KNOWN: LazyLock<Mutex<HashMap<(PathBuf, bool), Arc<Mutex<Told>>>>> = LazyLock::new(Mutex::default);
    let stamp = std::fs::metadata(path).and_then(|metadata| Ok((metadata.len(), metadata.modified()?)));
    let Ok(stamp) = stamp else { return ask(path, counts) };
    let slot = |counts: bool| KNOWN.lock().unwrap().entry((path.to_path_buf(), counts)).or_default().clone();
    let of = |told: &Told| told.as_ref().filter(|(at, _)| *at == stamp).map(|(_, media)| media.clone());
    // An answer with the frames counted is one for a glance, too, but nobody waits here until a long file is counted.
    if let Some(media) = slot(true).try_lock().ok().and_then(|told| of(&told)) {
        return Ok(media);
    }
    let known = slot(counts);
    // Others that ask for the same file meanwhile wait for this answer, and need no program of their own.
    let mut known = known.lock().unwrap();
    if let Some(media) = of(&known) {
        return Ok(media);
    }
    let media = ask(path, counts)?;
    *known = Some((stamp, media.clone()));
    Ok(media)
}

fn ask(path: &Path, counts: bool) -> Result<Media> {
    let ask = |counts: bool| -> Result<Value> {
        let out = system::command("ffprobe")
            .args(["-v", "error"])
            .args(counts.then_some("-count_packets"))
            .args(["-show_streams", "-show_format", "-of", "json"])
            .arg(path)
            .output()
            .context("ffprobe")?;
        ensure!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr).trim());
        Ok(serde_json::from_slice(&out.stdout)?)
    };
    let mut json = ask(false)?;
    if counts {
        // MP4 and MOV have a table of all frames. In other files they have to be counted, for which all of it is read.
        let has_table = json["format"]["format_name"].as_str().is_some_and(|name| name.contains("mp4"));
        let streams = json["streams"].as_array_mut().into_iter().flatten();
        let is_told = streams.filter(|stream| stream["codec_type"] == "video").all(|stream| {
            stream["nb_read_packets"] = stream["nb_frames"].clone();
            stream["nb_frames"].is_string()
        });
        if !has_table || !is_told {
            json = ask(true)?;
        }
    }
    let streams = json["streams"].as_array().context("no streams")?;
    let of = |kind: &'static str| streams.iter().filter(move |s| s["codec_type"] == kind);
    let number = |v: &Value| v.as_str().and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
    let rate = |v: &Value| {
        let parts = v.as_str().and_then(|s| s.split_once('/'));
        let (n, d) = parts.map_or((0.0, 0.0), |(n, d)| (n.parse().unwrap_or(0.0), d.parse().unwrap_or(0.0)));
        if d > 0.0 {
            n / d
        } else {
            0.0
        }
    };
    let mut media = Media {
        w: 0,
        h: 0,
        fps: 0.0,
        constant_fps: false,
        frames: 0,
        seconds: number(&json["format"]["duration"]),
        matrix: Matrix::Bt601,
        color_space: String::new(),
        primaries: String::new(),
        transfer: String::new(),
        dolby: None,
        full_range: false,
        pix_fmt: String::new(),
        sar: 1.0,
        video_start: 0.0,
        video_seconds: 0.0,
        format: json["format"]["format_name"].as_str().unwrap_or("").into(),
        codec: String::new(),
        channels: of("audio").next().and_then(|s| s["channels"].as_u64()).unwrap_or(0) as u32,
        alpha: false,
        rotation: 0,
        mirrored: false,
    };
    // Cover art in a sound file is listed as a video stream.
    if let Some(s) = of("video").find(|s| s["disposition"]["attached_pic"] != 1) {
        let turned = s["side_data_list"].as_array().into_iter().flatten().find_map(|d| d["rotation"].as_i64());
        media.rotation = turned.unwrap_or_else(|| number(&s["tags"]["rotate"]) as i64) as i32;
        media.dolby = s["side_data_list"]
            .as_array()
            .into_iter()
            .flatten()
            .find_map(|d| Some([d["dv_profile"].as_u64()?, d["dv_bl_signal_compatibility_id"].as_u64().unwrap_or(0)]));
        // Its lines begin with their number and a colon.
        let matrix = s["side_data_list"].as_array().into_iter().flatten().find_map(|d| d["displaymatrix"].as_str()).unwrap_or("");
        let matrix: Vec<f64> = matrix.split_whitespace().filter_map(|word| word.parse().ok()).collect();
        media.mirrored = matrix.len() == 9 && matrix[0] * matrix[4] < matrix[1] * matrix[3];
        media.w = s["width"].as_u64().unwrap_or(0) as usize;
        media.h = s["height"].as_u64().unwrap_or(0) as usize;
        if media.rotation.rem_euclid(180) == 90 {
            std::mem::swap(&mut media.w, &mut media.h);
        }
        media.fps = rate(&s["avg_frame_rate"]);
        media.constant_fps = media.fps > 0.0 && (rate(&s["r_frame_rate"]) - media.fps).abs() <= media.fps * 5e-4;
        media.frames = number(&s["nb_read_packets"]) as usize;
        let tag = |name: &str| s[name].as_str().filter(|c| *c != "unknown").unwrap_or("").to_string();
        media.color_space = tag("color_space");
        media.primaries = tag("color_primaries");
        media.transfer = tag("color_transfer");
        if media.color_space == "bt709" {
            media.matrix = Matrix::Bt709;
        }
        let format = s["pix_fmt"].as_str().unwrap_or("");
        media.pix_fmt = format.into();
        media.codec = s["codec_name"].as_str().unwrap_or("").into();
        media.full_range = s["color_range"] == "pc" || format.starts_with("yuvj");
        let sides = s["sample_aspect_ratio"].as_str().and_then(|r| r.split_once(':'));
        let (wide, high) = sides.map_or((0.0, 0.0), |(w, h)| (w.parse().unwrap_or(0.0), h.parse().unwrap_or(0.0)));
        if wide > 0.0 && high > 0.0 {
            media.sar = if media.rotation.rem_euclid(180) == 90 { high / wide } else { wide / high };
        }
        media.video_start = number(&s["start_time"]) - number(&json["format"]["start_time"]);
        media.video_seconds = number(&s["duration"]);
        let with_alpha = ["yuva", "ya8", "ya16", "rgba", "bgra", "argb", "abgr", "gbrap"];
        media.alpha = with_alpha.iter().any(|p| format.starts_with(p)) || s["tags"]["alpha_mode"] == "1";
    }
    Ok(media)
}

/// Which frame of a file shows at a second, and how to get exactly that one.
pub struct Clock {
    /// When each frame begins, where a rate does not tell it.
    starts: Option<Arc<Vec<f64>>>,
    fps: f64,
    /// When the last picture is over. The sound may go on.
    pub end: f64,
}

impl Clock {
    pub fn of(path: &Path, media: &Media) -> Result<Clock> {
        let fps = if media.fps > 0.0 { media.fps } else { 30.0 };
        // MKV and WebM do not tell how long the pictures last.
        if media.constant_fps && media.video_seconds > 0.0 && media.video_start.abs() * fps < 0.5 {
            return Ok(Clock { starts: None, fps, end: media.video_seconds });
        }
        static KNOWN: crate::live::Kept<Arc<Vec<f64>>> = crate::live::Kept::new(16 << 20);
        let starts = KNOWN.get(path, "", || {
            let entries = ["-v", "error", "-select_streams", "v:0", "-show_entries", "packet=pts_time,flags", "-of", "csv=p=0"];
            let out = system::command("ffprobe").args(entries).arg(path).output().context("ffprobe")?;
            ensure!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr).trim());
            let text = String::from_utf8_lossy(&out.stdout);
            // A frame with a D is cut away at the start and never seen.
            let frames = text.lines().filter_map(|line| line.split_once(',')).filter(|(_, flags)| !flags.contains('D'));
            let mut starts: Vec<f64> = frames.filter_map(|(time, _)| time.parse().ok()).collect();
            starts.sort_by(f64::total_cmp);
            let first = starts.first().copied().unwrap_or(0.0);
            starts.iter_mut().for_each(|time| *time += media.video_start - first);
            let bytes = starts.len() * 8;
            Ok((Arc::new(starts), bytes))
        })?;
        match starts.last() {
            Some(last) => Ok(Clock { end: last + 1.0 / fps, starts: Some(starts), fps }),
            None => Ok(Clock { starts: None, fps, end: media.seconds }),
        }
    }

    /// The steps in which times are counted: frames, or milliseconds where frames have no rate.
    pub fn rate(&self) -> f64 {
        if self.starts.is_some() {
            1000.0
        } else {
            self.fps
        }
    }

    /// The number of the frame at this second. After the end it is the last one.
    pub fn frame(&self, seconds: f64) -> usize {
        match &self.starts {
            // Times are often rounded to milliseconds.
            Some(starts) => starts.partition_point(|start| *start <= seconds + 1e-3).saturating_sub(1),
            None => ((seconds * self.fps).round().max(0.0) as usize).min(((self.end * self.fps).round() as usize).saturating_sub(1)),
        }
    }

    /// The time to give to ffmpeg for a frame. It takes the first one that does not begin before it, so this lies between two.
    pub fn seek(&self, frame: usize) -> f64 {
        match &self.starts {
            _ if frame == 0 => 0.0,
            Some(starts) => ((starts[frame - 1] + starts[frame]) / 2.0).max(0.0),
            None => (frame as f64 - 0.5) / self.fps,
        }
    }
}

/// How many pixels beside and below each other share a colour.
pub fn shared(pix_fmt: &str) -> (usize, usize) {
    let is = |names: &[&str]| names.iter().any(|name| pix_fmt.contains(name));
    match () {
        _ if is(&["420", "nv12", "nv21", "p01"]) => (2, 2),
        _ if is(&["422", "nv16", "nv20", "p21", "y21"]) => (2, 1),
        _ if is(&["440"]) => (1, 2),
        _ if is(&["yuv411", "yuvj411", "yyvyy411"]) => (4, 1),
        _ if is(&["yuv410"]) => (4, 4),
        _ => (1, 1),
    }
}

/// Options for ffmpeg's `scale`: where it finds (`in`) or puts (`out`) the colours of a picture that has fewer of them than pixels.
/// They lie in the middle of the pixels they are for, as `frame::to_yuv` puts them. Every conversion between fewer colours and all
/// of them has to say so, because ffmpeg 9 goes by what a file says, for H.264 the left pixel, and may have lost that on the way
/// back: each time the colours would move by half a pixel. Older versions take the middle by themselves.
/// A picture with a colour for every pixel gets none, or version 6 would move its colours.
pub fn middle(side: &str, pix_fmt: &str) -> String {
    let (across, down) = shared(pix_fmt);
    // In 256ths of a pixel.
    let option = |axis: char, n: usize| if n > 1 { format!(":{side}_{axis}_chr_pos={}", (n - 1) * 128) } else { String::new() };
    option('h', across) + &option('v', down)
}

/// What the program writes says that it is BT.709 of limited range. These are for the input and the output of an encoder that reads
/// raw 4:2:0: since ffmpeg 7 a picture that says nothing takes the primaries and the transfer away from the output.
pub const TAGS: [&str; 8] = ["-color_range", "tv", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"];
/// The same at the end of a chain of filters.
pub const TAGGED: &str = "setparams=range=tv:colorspace=bt709:color_primaries=bt709:color_trc=bt709";

/// What a file of this matrix says about itself.
pub fn tags(matrix: Matrix) -> [&'static str; 8] {
    let transfer = match matrix {
        Matrix::Hlg => "arib-std-b67",
        Matrix::Pq => "smpte2084",
        _ => return TAGS,
    };
    ["-color_range", "tv", "-colorspace", "bt2020nc", "-color_primaries", "bt2020", "-color_trc", transfer]
}

/// The filters from a copy of an HDR clip to what `hdr::split` reads.
pub fn to_light(from: &str) -> String {
    let place = middle("in", from);
    format!("scale=in_color_matrix=bt2020:out_color_matrix=bt2020:in_range=tv:out_range=tv:flags=bicubic+accurate_rnd+full_chroma_int{place},format=yuv444p10le")
}

/// The filters from limited-range YUV to pixels.
pub fn to_rgb(matrix: Matrix, from: &str, to: &str) -> String {
    let matrix = if matrix == Matrix::Bt709 { "bt709" } else { "bt601" };
    let place = middle("in", from);
    format!("scale=in_color_matrix={matrix}:in_range=tv:flags=accurate_rnd+full_chroma_int{place},format={to}")
}

/// The filters from pixels to the 4:2:0 that the engine reads.
pub fn from_rgb() -> String {
    let place = middle("out", "yuv420p");
    format!("scale=out_color_matrix=bt709:out_range=tv:flags=accurate_rnd+full_chroma_int{place},format=yuv420p,{TAGGED}")
}

/// Reads a file from one of its frames on as a converted copy of it would be, with more filters behind those.
fn start_raw(src: &Path, raw: &Raw, first: usize, frames: Option<usize>, fps: f64, more: &str) -> Result<(Child, ChildStdout)> {
    let mut c = ffmpeg();
    c.args(&raw.input).args(["-threads", "1", "-noaccurate_seek", "-ss", &format!("{:.6}", raw.from + first as f64 / fps), "-i"]);
    c.arg(literal(src)).args(["-map", "0:V:0", "-filter_threads", "1", "-vf", &format!("{}{more}", raw.filters)]);
    c.args(frames.into_iter().flat_map(|frames| ["-frames:v".into(), frames.to_string()])).args(["-f", "rawvideo", "-"]);
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().context("ffmpeg")?;
    let (pipe, says) = (child.stdout.take().context("no pipe from ffmpeg")?, child.stderr.take().context("no pipe from ffmpeg")?);
    widen(&pipe);
    let src = src.to_path_buf();
    std::thread::spawn(move || {
        // All of it is read, or ffmpeg would wait, but a few lines tell enough.
        for line in BufReader::new(says).split(b'\n').map_while(Result::ok) {
            let line = String::from_utf8_lossy(&line);
            if is_of_output(&line) {
                continue;
            }
            let mut all = SAID.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let said = all.entry(src.clone()).or_default();
            if said.len() < 10_000 {
                *said += line.trim_end();
                said.push('\n');
            }
        }
    });
    Ok((child, pipe))
}

/// Whether ffmpeg complains about where it writes to and not about the file it reads. A reader that has all the frames it wants closes
/// the pipe, and on Windows ffmpeg can still say so before it is ended.
fn is_of_output(line: &str) -> bool {
    let of_old_versions = ["av_interleaved_write_frame()", "pipe:", "Conversion failed!", "Error writing trailer", "Error closing file"];
    ["[vost#", "[out#"].iter().any(|start| line.starts_with(start)) || of_old_versions.iter().any(|part| line.contains(part))
}

/// Why there is no frame where one should be.
const ENDED: &str = "the video ended before the scene does: the file holds less than it says, so end the clip a little earlier";
static SAID: Mutex<BTreeMap<PathBuf, String>> = Mutex::new(BTreeMap::new());

/// What ffmpeg has complained about since somebody asked last, while it read this file for a render.
pub fn said(src: &Path) -> Option<String> {
    SAID.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(src)
}

pub struct Decoder {
    /// None if the only frame that is wanted is there already.
    source: Option<(Child, ChildStdout)>,
    raw: Vec<u8>,
    before: Vec<u8>,
    /// The current frame converted from BT.601.
    frame: Vec<u8>,
    w: usize,
    fresh: bool,
    matrix: Matrix,
}

impl Decoder {
    pub fn open(src: &Path, first: usize, frames: usize, fps: f64, layer: &VideoLayer) -> Result<Self> {
        let source = Some(match &layer.raw {
            Some(raw) => start_raw(src, raw, first, Some(frames), fps, "")?,
            None => Self::start(src, first, Some(frames), fps)?,
        });
        let blank = vec![0; layer.w * layer.h * 3 / 2];
        Ok(Decoder { source, raw: blank.clone(), before: blank.clone(), frame: blank, w: layer.w, fresh: true, matrix: layer.matrix })
    }

    /// For one picture, whose frame may still be in memory.
    pub fn still(src: &Path, n: usize, fps: f64, layer: &VideoLayer) -> Result<Self> {
        let (file, size) = (src.to_path_buf(), layer.w * layer.h * 3 / 2);
        let raw = live::frame(src, &format!("yuv {fps}"), n, size, move |first| Self::start(&file, first, None, fps))?.to_vec();
        Ok(Decoder { source: None, raw, before: Vec::new(), frame: vec![0; size], w: layer.w, fresh: true, matrix: layer.matrix })
    }

    /// Without a number of `frames` it is stopped at any moment, and what it says about that means nothing.
    fn start(src: &Path, first: usize, frames: Option<usize>, fps: f64) -> Result<(Child, ChildStdout)> {
        let mut c = ffmpeg();
        if first > 0 {
            // A quarter frame early, so rounding never skips the wanted frame.
            c.arg("-ss").arg(format!("{:.6}", (first as f64 - 0.25) / fps));
        }
        // One thread: many decoders run side by side.
        c.args(["-threads", "1"]).arg("-i").arg(src);
        c.args(frames.into_iter().flat_map(|frames| ["-frames:v".into(), frames.to_string()]));
        let format = glance(src)?.pix_fmt;
        if format != "yuv420p" {
            // What ffmpeg does by itself for `-pix_fmt`, with the places.
            let places = middle("in", &format) + &middle("out", "yuv420p");
            c.args(["-vf", &format!("scale=flags=bicubic{places},format=yuv420p")]);
        }
        c.args(["-pix_fmt", "yuv420p", "-f", "rawvideo", "-"]);
        if frames.is_none() {
            c.stderr(Stdio::null());
        }
        let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).spawn().context("ffmpeg")?;
        let pipe = child.stdout.take().context("no pipe from ffmpeg")?;
        widen(&pipe);
        Ok((child, pipe))
    }

    /// Reads one frame and marks the squares that differ from the one before.
    pub fn next(&mut self, changed: &mut Tiles) -> Result<()> {
        if let Some((_, pipe)) = &mut self.source {
            std::mem::swap(&mut self.raw, &mut self.before);
            pipe.read_exact(&mut self.raw).context(ENDED)?;
        }
        if std::mem::take(&mut self.fresh) {
            changed.mark(IRect::from_wh(i32::MAX, i32::MAX));
        } else {
            changed.mark_changes(&self.raw, &self.before);
        }
        if self.matrix == Matrix::Bt601 {
            for r in changed.runs() {
                to_bt709(&self.raw, &mut self.frame, self.w, r);
            }
        }
        Ok(())
    }

    /// The current frame in BT.709.
    pub fn frame(&self) -> &[u8] {
        match self.matrix {
            Matrix::Bt601 => &self.frame,
            _ => &self.raw,
        }
    }
}

/// The frames of a `Reel` as pictures.
pub struct Player {
    child: Child,
    pipe: ChildStdout,
    size: (usize, usize),
    pixels: Vec<u8>,
}

impl Player {
    pub fn open(src: &Path, reel: &Reel, first: usize, fps: f64) -> Result<Self> {
        let (child, pipe) = match &reel.raw {
            Some(raw) if reel.matrix.is_hdr() => start_raw(src, raw, first, None, fps, "")?,
            Some(raw) => start_raw(src, raw, first, None, fps, &format!(",{}", to_rgb(Matrix::Bt709, "yuv420p", "bgra")))?,
            None => Self::start(src, reel.matrix, first, fps, false)?,
        };
        let bytes = if reel.matrix.is_hdr() { 6 } else { 4 };
        Ok(Player { child, pipe, size: reel.size, pixels: vec![0; reel.size.0 * reel.size.1 * bytes] })
    }

    /// One frame, which may still be in memory.
    pub fn still(src: &Path, reel: &Reel, n: usize, fps: f64) -> Result<Image> {
        let (file, matrix, (w, h)) = (src.to_path_buf(), reel.matrix, reel.size);
        let how = format!("bgra {fps} {}", matrix == Matrix::Bt709);
        picture(&live::frame(src, &how, n, w * h * 4, move |first| Self::start(&file, matrix, first, fps, true))?, (w, h))
    }

    fn start(src: &Path, matrix: Matrix, first: usize, fps: f64, is_live: bool) -> Result<(Child, ChildStdout)> {
        let mut c = ffmpeg();
        if first > 0 {
            c.arg("-ss").arg(format!("{:.6}", (first as f64 - 0.25) / fps));
        }
        c.args(["-threads", "1"]).arg("-i").arg(src);
        let format = glance(src)?.pix_fmt;
        // Single pictures are those of an SDR film.
        let filters = if matrix.is_hdr() && !is_live { to_light(&format) } else { to_rgb(matrix, &format, "bgra") };
        c.args(["-vf", &filters, "-f", "rawvideo", "-"]);
        if is_live {
            c.stderr(Stdio::null());
        }
        let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).spawn().context("ffmpeg")?;
        let pipe = child.stdout.take().context("no pipe from ffmpeg")?;
        widen(&pipe);
        Ok((child, pipe))
    }

    /// The next frame, and for an HDR clip its light.
    pub fn frame(&mut self, reel: &Reel) -> Result<(Image, Option<Image>)> {
        self.pipe.read_exact(&mut self.pixels).context(ENDED)?;
        if !reel.matrix.is_hdr() {
            return Ok((picture(&self.pixels, self.size)?, None));
        }
        let [own, light] = hdr::split(&self.pixels, self.size, reel.matrix, reel.look).context("a frame cannot be drawn")?;
        Ok((own, Some(light)))
    }
}

fn picture(pixels: &[u8], (w, h): (usize, usize)) -> Result<Image> {
    let info = ImageInfo::new((w as i32, h as i32), ColorType::BGRA8888, AlphaType::Unpremul, None);
    images::raster_from_data(&info, Data::new_copy(pixels), w * 4).context("a frame cannot be drawn")
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// x11grab recordings are untagged BT.601 and the film is BT.709: a 3x3 matrix on YUV, in 16.16 fixed point.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn to_bt709(src: &[u8], dst: &mut [u8], w: usize, r: IRect) {
    let luma = src.len() * 2 / 3;
    let (l, right) = (r.left as usize, r.right as usize);
    let mut shift = vec![0i32; right - l];
    for y in (r.top as usize..r.bottom as usize).step_by(2) {
        for (x, d) in (l / 2..right / 2).zip(shift.chunks_exact_mut(2)) {
            let (u, v) = (luma + y / 2 * (w / 2) + x, luma * 5 / 4 + y / 2 * (w / 2) + x);
            let (cu, cv) = (src[u] as i32 - 128, src[v] as i32 - 128);
            d.fill((-7573 * cu - 13628 * cv + 32768) >> 16);
            dst[u] = (((66758 * cu + 7512 * cv + 32768) >> 16) + 128).clamp(0, 255) as u8;
            dst[v] = (((4918 * cu + 67196 * cv + 32768) >> 16) + 128).clamp(0, 255) as u8;
        }
        for y in [y, y + 1] {
            let row = y * w + l..y * w + right;
            for ((o, i), d) in dst[row.clone()].iter_mut().zip(&src[row]).zip(&shift) {
                *o = (*i as i32 + d).clamp(0, 255) as u8;
            }
        }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        if let Some((child, _)) = &mut self.source {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub enum Encoder {
    /// With the preset's name.
    X264(String),
    /// `ultrafast` plus the cheap tools that matter for mostly still pictures: the quality of `veryfast` for a
    /// third less CPU, in a larger file.
    Quick,
    /// For the preview in the editor: a small file that any browser plays with little work.
    Preview,
    Vaapi,
    /// The drawn frames without loss, to judge the other encoders.
    Lossless,
    /// Throws the frames away, to time the drawing alone.
    Null,
    /// HEVC in 10 bits, which makes the film an HDR one. Without loss only to judge it.
    Hdr {
        is_lossless: bool,
    },
}

pub struct Sink {
    child: Child,
    pipe: Option<ChildStdin>,
    discard: bool,
    sent: bool,
}

impl Encoder {
    pub fn parse(name: &str) -> Result<Self> {
        Ok(match name {
            "x264" => Encoder::X264("medium".into()),
            "x264-quick" => Encoder::Quick,
            "x264-preview" => Encoder::Preview,
            "vaapi" if cfg!(windows) => bail!("vaapi exists only on Linux; use x264-quick"),
            "vaapi" => Encoder::Vaapi,
            "lossless" => Encoder::Lossless,
            "null" => Encoder::Null,
            "x265" => Encoder::Hdr { is_lossless: false },
            "x265-lossless" => Encoder::Hdr { is_lossless: true },
            _ => match name.strip_prefix("x264-") {
                Some(preset) => Encoder::X264(preset.into()),
                None => bail!("unknown encoder {name}"),
            },
        })
    }

    pub fn is_hdr(&self) -> bool {
        matches!(self, Encoder::Hdr { .. })
    }

    /// Whether the installed ffmpeg can encode like this: a build without the encoder, or with one for 8 bits alone, is found before
    /// anything is prepared.
    pub fn works(&self) -> bool {
        let mut c = ffmpeg();
        c.args(["-f", "lavfi", "-i", "color=s=64x64:r=30:d=0.1,format=yuv420p10le"]).args(self.args());
        c.args(["-f", "null", "-"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        c.status().is_ok_and(|status| status.success())
    }

    pub fn id(&self) -> String {
        self.args().join(" ")
    }

    /// x264 settings are the ones HyperFrames 0.9.65 writes into its files at the default quality.
    fn args(&self) -> Vec<&str> {
        match self {
            Encoder::X264(preset) => {
                vec![
                    "-c:v",
                    "libx264",
                    "-preset",
                    preset,
                    "-crf",
                    "16",
                    "-bf",
                    "0",
                    "-x264-params",
                    "aq-mode=3:aq-strength=0.8",
                    "-pix_fmt",
                    "yuv420p",
                ]
            }
            Encoder::Quick => {
                let more = "aq-mode=3:aq-strength=0.8:mbtree=1:rc-lookahead=10:cabac=1:no-deblock=0:deblock=0,0";
                vec!["-c:v", "libx264", "-preset", "ultrafast", "-crf", "15", "-bf", "0", "-x264-params", more, "-pix_fmt", "yuv420p"]
            }
            Encoder::Preview => {
                let more = "aq-mode=3:aq-strength=0.8:no-deblock=0:deblock=0,0";
                vec![
                    "-c:v",
                    "libx264",
                    "-preset",
                    "ultrafast",
                    "-crf",
                    "28",
                    "-g",
                    "30",
                    "-bf",
                    "0",
                    "-x264-params",
                    more,
                    "-pix_fmt",
                    "yuv420p",
                ]
            }
            Encoder::Vaapi => vec!["-vf", "format=nv12,hwupload", "-c:v", "h264_vaapi", "-qp", "16", "-bf", "0"],
            Encoder::Lossless => vec!["-c:v", "libx264", "-preset", "ultrafast", "-qp", "0"],
            Encoder::Null => vec!["-c:v", "libx264", "-preset", "ultrafast", "-crf", "51"],
            // Apple's players open HEVC only with this tag.
            Encoder::Hdr { is_lossless } => {
                let more = if *is_lossless { "lossless=1" } else { "open-gop=0" };
                let quality = ["-preset", "ultrafast", "-crf", "16", "-bf", "0", "-x265-params", more];
                [&["-c:v", "libx265", "-tag:v", "hvc1", "-pix_fmt", "yuv420p10le"][..], &quality].concat()
            }
        }
    }

    pub fn open(&self, out: &Path, w: usize, h: usize, fps: f64, threads: usize) -> Result<Sink> {
        let mut c = ffmpeg();
        if let Encoder::Vaapi = self {
            c.args(["-vaapi_device", "/dev/dri/renderD128"]);
        }
        let (format, tags) = if self.is_hdr() { ("yuv420p10le", tags(Matrix::Hlg)) } else { ("yuv420p", TAGS) };
        c.args(["-f", "rawvideo", "-pix_fmt", format, "-s", &format!("{w}x{h}"), "-r", &fps.to_string()]);
        c.args(tags).args(["-i", "-"]);
        c.args(self.args()).args(["-threads", &threads.to_string()]).args(tags);
        if let Encoder::Hdr { is_lossless } = self {
            // Every chunk starts anew, and it takes no more threads than it is given.
            let lossless = if *is_lossless { ":lossless=1" } else { "" };
            c.args(["-x265-params", &format!("log-level=error:open-gop=0:frame-threads=1:pools={threads}{lossless}")]);
        }
        c.arg(out);
        // Keep the 12 MB frame buffers instead of returning them to the kernel after each frame.
        c.env("MALLOC_MMAP_THRESHOLD_", "1000000000").env("MALLOC_TRIM_THRESHOLD_", "1000000000");
        let mut child = c.stdin(Stdio::piped()).spawn().context("ffmpeg")?;
        let pipe = child.stdin.take();
        pipe.iter().for_each(widen);
        Ok(Sink { pipe, child, discard: matches!(self, Encoder::Null), sent: false })
    }
}

impl Sink {
    pub fn write(&mut self, frame: &[u8]) -> Result<()> {
        if self.discard && self.sent {
            return Ok(());
        }
        self.sent = true;
        self.pipe.as_mut().context("the encoder is closed")?.write_all(frame).context("the encoder stopped")
    }

    pub fn finish(mut self) -> Result<()> {
        drop(self.pipe.take());
        ensure!(self.child.wait()?.success(), "encoding failed");
        Ok(())
    }
}

/// An abandoned render must not leave its encoder writing.
impl Drop for Sink {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn mix_audio(film: &Film, base: &Path, out: &Path) -> Result<()> {
    let seconds = film.scenes.iter().map(|s| s.frames).sum::<usize>() as f64 / film.fps;
    let mut c = ffmpeg();
    let mut graph = String::new();
    for (i, clip) in film.audio.iter().enumerate() {
        let src = base.join(&clip.src);
        let channels = probe(&src).with_context(|| clip.src.clone())?.channels;
        // Narration is mono; `pan` copies it to both sides, where a plain stereo conversion lowers it by 3 dB.
        let stereo = if channels == 1 { "pan=stereo|c0=c0|c1=c0" } else { "aformat=channel_layouts=stereo" };
        c.arg("-i").arg(src);
        graph += &format!("[{i}]aresample=48000,{stereo},adelay={}:all=1[a{i}];", (clip.at * 1000.0).round());
    }
    if film.audio.is_empty() {
        graph += &format!("anullsrc=r=48000:cl=stereo,atrim=end={seconds}");
    } else {
        let inputs: String = (0..film.audio.len()).map(|i| format!("[a{i}]")).collect();
        graph += &format!("{inputs}amix=inputs={}:normalize=0,apad,atrim=end={seconds}", film.audio.len());
    }
    let part = part_of(out, ".m4a");
    c.args(["-filter_complex", &graph, "-c:a", "aac", "-b:a", "320k"]).arg(&part);
    run(c, "audio mix").inspect_err(|_| drop(std::fs::remove_file(&part)))?;
    system::settle(&part, out)?;
    Ok(())
}

/// The film with another sound, which is as long, in a new file.
pub fn with_sound(film: &Path, sound: &Path, out: &Path) -> Result<()> {
    let mut c = ffmpeg();
    c.arg("-i").arg(literal(film)).arg("-i").arg(literal(sound));
    c.args(["-map", "0:v", "-map", "1:a", "-c", "copy", "-movflags", "+faststart"]).arg(literal(out));
    run(c, "writing the film with the other sound")
}

pub fn concat(segments: &[PathBuf], audio: &Path, out: &Path) -> Result<()> {
    let list = segments.first().context("no segments to join")?;
    let list = part_of(list, ".txt");
    let mut lines = String::new();
    for segment in segments {
        // Inside the list's quotes, an apostrophe has to close them, stand escaped and open them again.
        lines += &format!("file '{}'\n", system::full(segment)?.to_string_lossy().replace('\'', r"'\''"));
    }
    std::fs::write(&list, lines)?;
    let mut c = ffmpeg();
    c.args(["-f", "concat", "-safe", "0", "-i"]).arg(&list).arg("-i").arg(audio);
    c.args(["-map", "0:v", "-map", "1:a", "-c", "copy", "-movflags", "+faststart"]).arg(literal(out));
    let joined = run(c, "concat");
    // One that stays is cleared away later and is no reason to lose the film.
    let _ = system::remove(&list);
    joined
}

/// Saves a BT.709 4:2:0 frame as a picture.
pub fn write_png(pixels: &[u8], png: &Path, w: usize, h: usize) -> Result<()> {
    let mut c = ffmpeg();
    c.args(["-f", "rawvideo", "-pix_fmt", "yuv420p", "-s", &format!("{w}x{h}"), "-i", "-"]);
    // `-update` keeps a `%` in the name from being read as a frame number.
    let to_rgb = "scale=in_color_matrix=bt709:in_range=tv:flags=neighbor+accurate_rnd+full_chroma_int";
    let to_rgb = format!("{to_rgb}{},format=rgb24", middle("in", "yuv420p"));
    c.args(["-vf", &to_rgb, "-frames:v", "1", "-update", "1"]).arg(literal(png));
    let mut child = c.stdin(Stdio::piped()).spawn().context("ffmpeg")?;
    let sent = child.stdin.take().context("no pipe to ffmpeg")?.write_all(pixels);
    ensure!(child.wait()?.success(), "writing {} failed", png.display());
    sent.context("ffmpeg stopped reading")
}

#[cfg(test)]
mod tests {
    use super::is_of_output;

    /// As ffmpeg 9 says it on Windows, and older ones elsewhere, when the engine has all its frames.
    #[test]
    fn a_closed_pipe_is_no_damage() {
        for line in [
            "[vost#0:0/rawvideo @ 0000028d14f20940] Error submitting a packet to the muxer: Invalid argument",
            "[out#0/rawvideo @ 000001d3] Error muxing a packet",
            "[out#0/rawvideo @ 000001d3] Error closing file: Invalid argument",
            "av_interleaved_write_frame(): Broken pipe",
            "Error writing trailer of pipe:: Broken pipe",
        ] {
            assert!(is_of_output(line), "{line}");
        }
        for line in [
            "[h264 @ 0x55c9] error while decoding MB 12 7, bytestream -5",
            "[vist#0:0/h264 @ 0x55c9] Error submitting packet to decoder: Invalid data found when processing input",
            "[in#0/mov,mp4 @ 0x55c9] corrupt input packet in stream 0",
        ] {
            assert!(!is_of_output(line), "{line}");
        }
    }
}
