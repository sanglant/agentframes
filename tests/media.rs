mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use agentframes::model::{Ease, Film, Prop, Scene, Tween, VideoLayer};
use agentframes::project::check::{Finding, Severity};
use agentframes::project::compile::{ClipJob, Compiled, Grade};
use agentframes::project::format::Sound;
use agentframes::project::media;
use agentframes::render::{self, RenderOptions};
use agentframes::video::{self, Matrix};
use common::{ffmpeg, pixel, TempDir};

/// An H.264 file without loss from a lavfi graph; `extra` goes before the output.
fn source(dir: &TempDir, name: &str, graph: &str, extra: &[&str]) {
    let out = dir.join(name);
    let mut args = vec!["-f", "lavfi", "-i", graph, "-c:v", "libx264", "-preset", "ultrafast", "-qp", "0"];
    args.extend(extra);
    args.push(out.to_str().unwrap());
    ffmpeg(&args);
}

/// Grey frames whose luma is `lum`, an expression over X, Y and the frame number N.
fn grey(w: usize, h: usize, fps: usize, seconds: f64, lum: &str) -> String {
    format!("color=black:s={w}x{h}:r={fps}:d={seconds},format=yuv420p,geq=lum='{lum}':cb=128:cr=128")
}

fn job(src: &str, from: f64, frames: usize, (w, h): (usize, usize)) -> ClipJob {
    ClipJob {
        index: 0,
        node: None,
        is_loose: false,
        is_held: false,
        path: "script/scenes/a/clips/one".into(),
        scene: "a".into(),
        clip: "one".into(),
        element: "screen".into(),
        src: src.into(),
        from,
        frames,
        x: 0,
        y: 0,
        w,
        h,
        focus: (0.5, 0.5),
        steer: None,
        paced: None,
        rect: Default::default(),
        entry: Default::default(),
        cutout: None,
        is_matte: false,
        scale: Vec::new(),
        sound: None,
        look: None,
        grade: Grade::Full,
    }
}

fn zoom(from: f32, to: f32, at: f64, dur: f64) -> Vec<Tween> {
    vec![Tween { prop: Prop::Scale, from, to, at, dur, ease: Ease::None, through: Vec::new(), again: None }]
}

/// The luma of every frame as the engine's decoder would get it, before any matrix.
fn lumas(file: &Path, w: usize, h: usize) -> Vec<Vec<u8>> {
    let raw = ffmpeg(&["-i", file.to_str().unwrap(), "-f", "rawvideo", "-pix_fmt", "yuv420p", "-"]);
    raw.chunks_exact(w * h * 3 / 2).map(|frame| frame[..w * h].to_vec()).collect()
}

#[track_caller]
fn about(got: u8, want: f64, within: f64) {
    assert!((f64::from(got) - want).abs() <= within, "{got}, wanted {want}");
}

#[track_caller]
fn prepared(dir: &TempDir, job: &ClipJob, fps: f64) -> VideoLayer {
    let layer = media::prepare(dir.path(), job, fps).unwrap();
    assert!(layer.src.starts_with(".agentframes/cache/clips/"), "{}", layer.src);
    assert_eq!((layer.first, layer.x, layer.y, layer.w, layer.h), (0, job.x, job.y, job.w, job.h));
    assert_eq!(layer.matrix, Matrix::Bt709);
    let media = video::probe(&dir.join(&layer.src)).unwrap();
    assert_eq!((media.w, media.h, media.frames), (job.w, job.h, job.frames));
    assert!(media.constant_fps && (media.fps - fps).abs() < 1e-3, "{}", media.fps);
    assert_eq!(media.color_space, "bt709");
    layer
}

/// A film of one scene that holds only the clip of the job.
fn compiled(job: &ClipJob, size: (usize, usize)) -> Compiled {
    let scene = Scene { id: job.scene.clone(), first: 0, frames: job.frames, phase: 0.0, under: Vec::new(), video: None, over: Vec::new() };
    let film = Film { width: size.0, height: size.1, fps: 30.0, fonts: BTreeMap::new(), scenes: vec![scene], audio: Vec::new() };
    Compiled {
        film,
        clips: vec![job.clone()],
        scenes: Vec::new(),
        talk: Vec::new(),
        voices: Vec::new(),
        placed: Vec::new(),
        over: Vec::new(),
        moves: Vec::new(),
        sounds: Vec::new(),
        cameras: Vec::new(),
    }
}

/// The film with the clip in it; a film without findings must be one the engine accepts.
#[track_caller]
fn filled(dir: &TempDir, job: &ClipJob) -> (Film, Vec<Finding>) {
    let mut compiled = compiled(job, (job.w, job.h));
    let found = media::fill(dir.path(), &mut compiled, 30.0);
    if found.is_empty() {
        assert_eq!(render::validate(&compiled.film, dir.path()), Vec::<String>::new());
        assert!(compiled.film.scenes[0].video.is_some());
    }
    (compiled.film, found)
}

#[track_caller]
fn refused(dir: &TempDir, job: &ClipJob, code: &str) -> Finding {
    let (film, found) = filled(dir, job);
    assert_eq!(found.iter().map(|f| f.code).collect::<Vec<_>>(), [code], "{found:#?}");
    let finding = found.into_iter().next().unwrap();
    assert_eq!((finding.scene.as_deref(), finding.element.as_deref()), (Some("a"), Some("screen")));
    assert!(finding.message.starts_with("script/scenes/a/clips/one: "), "{}", finding.message);
    assert!(finding.fix.as_ref().is_some_and(|fix| !fix.is_empty()), "{finding:?}");
    assert!(film.scenes[0].video.is_none() || code == "clip-without-sound");
    finding
}

fn cached_files(dir: &TempDir) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir.join(".agentframes/cache/clips")) else { return Vec::new() };
    entries.map(|e| e.unwrap().path()).filter(|p| p.is_file()).collect()
}

#[test]
fn untouched() {
    let dir = TempDir::new();
    let graph = "testsrc2=s=320x180:r=30:d=2,format=yuv420p";
    source(&dir, "plain.mp4", graph, &[]);
    source(&dir, "tagged.mp4", graph, &["-colorspace", "bt709"]);
    for (src, matrix) in [("plain.mp4", Matrix::Bt601), ("tagged.mp4", Matrix::Bt709)] {
        let job = job(src, 1.0, 30, (320, 180));
        let layer = media::prepare(dir.path(), &job, 30.0).unwrap();
        assert_eq!((layer.src.as_str(), layer.first, layer.matrix), (src, 30, matrix));
        assert_eq!(filled(&dir, &job).1, []);
    }
    assert_eq!(cached_files(&dir), Vec::<PathBuf>::new());
    // Each of these needs a copy: between frames, another box, motion.
    prepared(&dir, &job("plain.mp4", 0.51, 30, (320, 180)), 30.0);
    prepared(&dir, &job("plain.mp4", 0.0, 30, (160, 90)), 30.0);
    prepared(&dir, &ClipJob { scale: zoom(1.1, 1.0, 0.0, 0.5), ..job("plain.mp4", 0.0, 30, (320, 180)) }, 30.0);
}

#[test]
fn the_screen_recording_of_the_linkedin_film_is_used_as_it_is() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../grank-videos/global-dashboard-linkedin");
    if !folder.join("assets/screen.mp4").is_file() {
        return eprintln!("skipped: {} is not there", folder.display());
    }
    let layer = media::prepare(&folder, &job("assets/screen.mp4", 591.0 / 30.0, 90, (1600, 900)), 30.0).unwrap();
    assert_eq!((layer.src.as_str(), layer.first, layer.matrix), ("assets/screen.mp4", 591, Matrix::Bt601));
}

#[test]
fn rate_60_to_30() {
    let dir = TempDir::new();
    source(&dir, "fast.mp4", &grey(320, 180, 60, 2.0, "16+N*1.5"), &[]);
    let job = job("fast.mp4", 0.0, 60, (320, 180));
    let layer = prepared(&dir, &job, 30.0);
    let frames = lumas(&dir.join(&layer.src), 320, 180);
    for (n, frame) in frames.iter().enumerate() {
        about(frame[90 * 320 + 160], 16.0 + (2 * n) as f64 * 1.5, 1.5);
    }
    // The second chunk of a render seeks into the prepared file.
    let (film, _) = filled(&dir, &job);
    let options = RenderOptions { encoder: "lossless".into(), scale: 1, jobs: None, threads: None, chunk: Some(20), cache: None };
    let out = dir.join("film.mp4");
    let report = render::render(&film, dir.path(), &out, &options).unwrap();
    assert!(report.scenes[0].chunks > 1);
    let rendered = lumas(&out, 320, 180);
    assert_eq!(rendered.len(), 60);
    for n in [0, 29, 30, 45, 59] {
        about(rendered[n][90 * 320 + 160], 16.0 + (2 * n) as f64 * 1.5, 1.5);
    }
}

#[test]
fn cover_crop() {
    let dir = TempDir::new();
    source(&dir, "wide.mp4", &grey(1920, 1080, 30, 0.2, "16+X/10"), &[]);
    let luma = |focus: (f32, f32)| {
        let layer = prepared(&dir, &ClipJob { focus, ..job("wide.mp4", 0.0, 6, (1080, 1920)) }, 30.0);
        lumas(&dir.join(&layer.src), 1080, 1920).remove(0)
    };
    let row = 960 * 1080;
    let quarter = luma((0.25, 0.5));
    about(quarter[row + 540], 16.0 + 480.0 / 10.0, 1.5);
    let left = luma((0.0, 0.5));
    about(left[row], 16.0, 1.5);
    // The box shows 1080 / (1920 / 1080) source pixels, so its middle is at 304.
    about(left[row + 540], 16.0 + 303.75 / 10.0, 1.5);
}

#[test]
fn rotated_phone() {
    let dir = TempDir::new();
    source(&dir, "flat.mp4", &grey(320, 180, 30, 0.5, "if(lt(X,160),235,16)"), &[]);
    let (flat, turned) = (dir.join("flat.mp4"), dir.join("phone.mp4"));
    // A quarter turn against the clock: the white left half belongs at the bottom.
    ffmpeg(&["-display_rotation", "90", "-i", flat.to_str().unwrap(), "-c", "copy", turned.to_str().unwrap()]);
    assert_eq!(video::probe(&turned).unwrap().rotation.rem_euclid(180), 90);
    let layer = prepared(&dir, &job("phone.mp4", 0.0, 15, (180, 320)), 30.0);
    let frame = lumas(&dir.join(&layer.src), 180, 320).remove(0);
    about(frame[40 * 180 + 90], 16.0, 2.0);
    about(frame[280 * 180 + 90], 235.0, 2.0);
}

#[test]
fn variable_rate() {
    let dir = TempDir::new();
    let ticks = ["-video_track_timescale", "90000"];
    source(&dir, "slow.mp4", &grey(320, 180, 24, 1.0, "16+N*2"), &ticks);
    source(&dir, "fast.mp4", &grey(320, 180, 60, 1.0, "100+N"), &ticks);
    std::fs::write(dir.join("list.txt"), "file 'slow.mp4'\nfile 'fast.mp4'\n").unwrap();
    let (list, joined) = (dir.join("list.txt"), dir.join("both.mp4"));
    ffmpeg(&["-f", "concat", "-i", list.to_str().unwrap(), "-c", "copy", joined.to_str().unwrap()]);
    assert!(!video::probe(&joined).unwrap().constant_fps);
    let layer = prepared(&dir, &job("both.mp4", 0.0, 60, (320, 180)), 30.0);
    let frames = lumas(&dir.join(&layer.src), 320, 180);
    about(frames[15][0], 16.0 + 12.0 * 2.0, 1.5);
    about(frames[45][0], 100.0 + 30.0, 1.5);
}

#[test]
fn silent_clip() {
    let dir = TempDir::new();
    source(&dir, "mute.mp4", &grey(320, 180, 30, 1.0, "126"), &[]);
    let silent = job("mute.mp4", 0.0, 30, (160, 90));
    prepared(&dir, &silent, 30.0);
    assert_eq!(filled(&dir, &silent).1, []);
    let loud = ClipJob { sound: Some(Sound { volume: -6.0, ..Sound::default() }), ..silent };
    let finding = refused(&dir, &loud, "clip-without-sound");
    assert!(finding.message.contains("mute.mp4"), "{}", finding.message);
    // The picture is there all the same.
    assert!(filled(&dir, &loud).0.scenes[0].video.is_some());
    let talking = dir.join("talking.mp4");
    ffmpeg(&["-i", dir.join("mute.mp4").to_str().unwrap(), "-f", "lavfi", "-i", "sine=d=1", "-c:v", "copy", talking.to_str().unwrap()]);
    assert_eq!(
        filled(&dir, &ClipJob { sound: Some(Sound { volume: -6.0, ..Sound::default() }), ..job("talking.mp4", 0.0, 30, (320, 180)) }).1,
        []
    );
}

#[test]
fn zoom_baked() {
    let dir = TempDir::new();
    source(&dir, "bar.mp4", &grey(320, 180, 30, 1.0, "if(between(X,280,289),235,16)"), &[]);
    let job = ClipJob { scale: zoom(1.03, 1.0, 0.0, 0.6), ..job("bar.mp4", 0.0, 30, (320, 180)) };
    let layer = prepared(&dir, &job, 30.0);
    let frames = lumas(&dir.join(&layer.src), 320, 180);
    for (n, scale) in [(0, 1.03), (9, 1.015), (18, 1.0), (29, 1.0)] {
        let row = &frames[n][90 * 320..91 * 320];
        let edge = row.iter().position(|&y| y > 125).unwrap() as f64;
        let want = 160.0 + (280.0 - 160.0) * scale;
        assert!((edge - want).abs() <= 1.0, "frame {n}: {edge}, wanted {want}");
        about(row[320 / 2], 16.0, 2.0);
    }
}

#[test]
fn a_zoom_keeps_the_colours_and_holds_the_last_frame() {
    let dir = TempDir::new();
    source(&dir, "flat.mp4", "color=c=0x2060c0:s=320x180:r=30:d=1,format=yuv420p", &[]);
    let still = job("flat.mp4", 0.01, 30, (320, 180));
    let zoomed = ClipJob { scale: zoom(1.2, 1.2, 0.0, 0.0), ..still.clone() };
    let [a, b] = [still, zoomed].map(|job| {
        let layer = prepared(&dir, &job, 30.0);
        ffmpeg(&["-i", dir.join(&layer.src).to_str().unwrap(), "-f", "rawvideo", "-pix_fmt", "yuv420p", "-"])
    });
    assert_eq!(a.len(), b.len());
    let worst = a.iter().zip(&b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(worst <= 2, "{worst}");
}

#[test]
fn a_prepared_clip_looks_like_the_untouched_one() {
    let dir = TempDir::new();
    // Bars stand still, so the copy from between two frames shows the same picture.
    source(&dir, "bars.mp4", "smptebars=s=320x180:r=30:d=1,format=yuv420p", &[]);
    let [direct, copied] = [0.0, 0.01].map(|from| {
        let (film, found) = filled(&dir, &job("bars.mp4", from, 30, (320, 180)));
        assert_eq!(found, []);
        let png = dir.join(&format!("{from}.png"));
        render::still(&film, dir.path(), 0.0, &png).unwrap();
        (film.scenes[0].video.as_ref().unwrap().src.clone(), png)
    });
    assert_eq!(direct.0, "bars.mp4");
    assert_ne!(copied.0, "bars.mp4");
    for (x, y) in [(20, 40), (70, 40), (110, 40), (160, 40), (210, 40), (250, 40), (300, 40), (30, 160), (130, 160)] {
        let (a, b) = (pixel(&direct.1, x, y), pixel(&copied.1, x, y));
        assert!(a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2), "at {x},{y}: {a:?} and {b:?}");
    }
}

#[test]
fn full_range_becomes_limited() {
    let dir = TempDir::new();
    source(&dir, "full.mp4", "color=white:s=320x180:r=30:d=0.5,scale=out_range=pc,format=yuv420p", &["-color_range", "pc"]);
    assert!(video::probe(&dir.join("full.mp4")).unwrap().full_range);
    let layer = prepared(&dir, &job("full.mp4", 0.0, 15, (320, 180)), 30.0);
    about(lumas(&dir.join(&layer.src), 320, 180)[0][0], 235.0, 1.0);
}

#[test]
fn bt2020_becomes_bt709() {
    let dir = TempDir::new();
    // Old versions of ffmpeg write what the options of the output say, new ones what the picture itself does.
    let tags = "setparams=colorspace=bt2020nc:color_primaries=bt2020:color_trc=bt2020-10";
    let more = ["-colorspace", "bt2020nc", "-color_primaries", "bt2020", "-color_trc", "bt2020-10"];
    source(&dir, "wide.mp4", &format!("color=c=0x808080:s=320x180:r=30:d=0.5,format=yuv420p10le,{tags}"), &more);
    assert_eq!(video::probe(&dir.join("wide.mp4")).unwrap().primaries, "bt2020");
    let layer = prepared(&dir, &job("wide.mp4", 0.0, 15, (320, 180)), 30.0);
    about(lumas(&dir.join(&layer.src), 320, 180)[0][0], 126.0, 3.0);
}

#[test]
fn hdr_is_tone_mapped_or_refused() {
    let dir = TempDir::new();
    let tags = "setparams=colorspace=bt2020nc:color_primaries=bt2020:color_trc=smpte2084";
    let more = ["-colorspace", "bt2020nc", "-color_primaries", "bt2020", "-color_trc", "smpte2084"];
    source(&dir, "hdr.mp4", &format!("color=c=0x808080:s=320x180:r=30:d=0.5,format=yuv420p10le,{tags}"), &more);
    assert_eq!(video::probe(&dir.join("hdr.mp4")).unwrap().transfer, "smpte2084");
    let filters = std::process::Command::new("ffmpeg").args(["-hide_banner", "-filters"]).output().unwrap().stdout;
    let filters = String::from_utf8(filters).unwrap();
    let has = |name: &str| filters.lines().any(|line| line.split_whitespace().nth(1) == Some(name));
    let job = job("hdr.mp4", 0.0, 15, (320, 180));
    if has("zscale") && has("tonemap") {
        prepared(&dir, &job, 30.0);
        assert_eq!(filled(&dir, &job).1, []);
    } else {
        assert!(refused(&dir, &job, "unsupported").message.contains("HDR"));
    }
}

#[test]
fn cached() {
    let dir = TempDir::new();
    source(&dir, "in.mp4", &grey(320, 180, 30, 1.0, "60"), &[]);
    let job = job("in.mp4", 0.0, 15, (160, 90));
    let first = prepared(&dir, &job, 30.0);
    let file = dir.join(&first.src);
    let stamp = |p: &Path| std::fs::metadata(p).unwrap().modified().unwrap();
    let before = stamp(&file);
    assert_eq!(prepared(&dir, &job, 30.0).src, first.src);
    assert_eq!(stamp(&file), before);
    assert_eq!(cached_files(&dir), std::slice::from_ref(&file));

    // A result that cannot be read is made again.
    std::fs::write(&file, "broken").unwrap();
    assert_eq!(prepared(&dir, &job, 30.0).src, first.src);

    // The source is hashed once per size and time of change.
    let source_file = dir.join("in.mp4");
    let was = std::fs::metadata(&source_file).unwrap();
    let mut bytes = std::fs::read(&source_file).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    std::fs::write(&source_file, bytes).unwrap();
    std::fs::File::options().write(true).open(&source_file).unwrap().set_modified(was.modified().unwrap()).unwrap();
    assert_eq!(prepared(&dir, &job, 30.0).src, first.src);

    source(&dir, "in.mp4", &grey(320, 180, 30, 1.0, "180"), &[]);
    let changed = prepared(&dir, &job, 30.0);
    assert_ne!(changed.src, first.src);
    about(lumas(&dir.join(&changed.src), 160, 90)[0][0], 180.0, 1.0);
}

#[test]
fn what_changes_the_picture_changes_the_file() {
    let dir = TempDir::new();
    source(&dir, "in.mp4", &grey(320, 180, 30, 2.0, "60"), &[]);
    let base = job("in.mp4", 0.0, 15, (160, 160));
    let others = [
        base.clone(),
        ClipJob { from: 0.5, ..base.clone() },
        ClipJob { frames: 16, ..base.clone() },
        ClipJob { w: 162, ..base.clone() },
        ClipJob { focus: (0.0, 0.5), ..base.clone() },
        ClipJob { scale: zoom(1.1, 1.0, 0.0, 0.5), ..base.clone() },
    ];
    let mut names: Vec<String> = others.iter().map(|job| prepared(&dir, job, 30.0).src).collect();
    names.push(prepared(&dir, &base, 25.0).src);
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 7);
}

#[test]
fn several_at_once_also_the_same_clip() {
    let dir = TempDir::new();
    source(&dir, "in.mp4", &grey(320, 180, 30, 1.0, "16+N*4"), &[]);
    let jobs: Vec<ClipJob> = (0..9).map(|i| ClipJob { x: i * 2, ..job("in.mp4", if i < 6 { 0.0 } else { 0.5 }, 15, (160, 90)) }).collect();
    let layers = media::prepare_all(dir.path(), &jobs, 30.0).unwrap();
    assert_eq!(layers.iter().map(|l| l.x).collect::<Vec<_>>(), (0..9).map(|i| i * 2).collect::<Vec<_>>());
    assert!(layers[..6].iter().all(|l| l.src == layers[0].src) && layers[6].src != layers[0].src);
    assert_eq!(cached_files(&dir).len(), 2, "{:?}", cached_files(&dir));
    let failing = [jobs[0].clone(), job("gone.mp4", 0.0, 15, (160, 90))];
    let error = media::prepare_all(dir.path(), &failing, 30.0).err().unwrap().to_string();
    assert!(error.contains("gone.mp4"), "{error}");
}

#[test]
fn too_short() {
    let dir = TempDir::new();
    source(&dir, "short.mp4", &grey(320, 180, 30, 1.0, "16+N*4"), &[]);
    let finding = refused(&dir, &job("short.mp4", 0.0, 60, (320, 180)), "clip-too-short");
    assert!(finding.message.contains("1 s are missing"), "{}", finding.message);
    let finding = refused(&dir, &job("short.mp4", 0.5, 30, (160, 90)), "clip-too-short");
    assert!(finding.message.contains("0.5 s are missing"), "{}", finding.message);
    // A whole frame is too much.
    refused(&dir, &job("short.mp4", 0.0, 31, (320, 180)), "clip-too-short");
    refused(&dir, &job("short.mp4", 1.0 / 30.0, 30, (320, 180)), "clip-too-short");
    refused(&dir, &job("short.mp4", 5.0, 1, (320, 180)), "clip-too-short");
    // Less than a frame repeats the last one.
    let job = job("short.mp4", 0.02, 30, (320, 180));
    let layer = prepared(&dir, &job, 30.0);
    let frames = lumas(&dir.join(&layer.src), 320, 180);
    about(frames[28][0], 16.0 + 28.0 * 4.0, 1.0);
    about(frames[29][0], 16.0 + 29.0 * 4.0, 1.0);
}

#[test]
fn a_cut_off_source_is_too_short() {
    let dir = TempDir::new();
    source(&dir, "whole.mp4", &grey(320, 180, 30, 3.0, "mod(N*7+X*Y,200)"), &["-movflags", "+faststart"]);
    let bytes = std::fs::read(dir.join("whole.mp4")).unwrap();
    std::fs::write(dir.join("cut.mp4"), &bytes[..bytes.len() / 2]).unwrap();
    refused(&dir, &job("cut.mp4", 0.0, 90, (160, 90)), "clip-too-short");
}

#[test]
fn what_cannot_be_shown_is_a_finding() {
    let dir = TempDir::new();
    source(&dir, "fine.mp4", &grey(320, 180, 30, 1.0, "60"), &[]);
    let finding = refused(&dir, &job("gone.mp4", 0.0, 30, (320, 180)), "missing-file");
    assert!(finding.message.contains("gone.mp4"), "{}", finding.message);

    let png = dir.join("still.png");
    ffmpeg(&["-f", "lavfi", "-i", "color=red:s=320x180", "-frames:v", "1", png.to_str().unwrap()]);
    assert!(refused(&dir, &job("still.png", 0.0, 30, (320, 180)), "unsupported").message.contains("picture"));

    let see_through = dir.join("alpha.mov");
    ffmpeg(&["-f", "lavfi", "-i", "color=red@0.5:s=320x180:d=1,format=argb", "-c:v", "qtrle", see_through.to_str().unwrap()]);
    assert!(refused(&dir, &job("alpha.mov", 0.0, 30, (320, 180)), "unsupported").message.contains("transparen"));

    let sound = dir.join("only.wav");
    ffmpeg(&["-f", "lavfi", "-i", "sine=d=1", sound.to_str().unwrap()]);
    refused(&dir, &job("only.wav", 0.0, 30, (320, 180)), "unsupported");

    std::fs::write(dir.join("junk.mp4"), "not a film").unwrap();
    refused(&dir, &job("junk.mp4", 0.0, 30, (320, 180)), "unsupported");

    for scale in [zoom(1.0, 0.9, 0.0, 0.5), zoom(0.5, 1.0, 0.0, 0.5), zoom(1.0, 0.99, 0.9, 0.0)] {
        let job = ClipJob { scale, ..job("fine.mp4", 0.0, 30, (320, 180)) };
        assert!(refused(&dir, &job, "out-of-range").message.contains("scale"));
    }
    // An overshoot under 1 on the way down counts too.
    let tween =
        Tween { prop: Prop::Scale, from: 1.5, to: 1.0, at: 0.0, dur: 0.5, ease: Ease::BackOut(3.0), through: Vec::new(), again: None };
    refused(&dir, &ClipJob { scale: vec![tween], ..job("fine.mp4", 0.0, 30, (320, 180)) }, "out-of-range");
}

#[test]
fn an_rgb_source() {
    let dir = TempDir::new();
    let out = dir.join("rgb.mov");
    ffmpeg(&["-f", "lavfi", "-i", "color=white:s=320x180:d=0.5:r=30,format=rgb24", "-c:v", "qtrle", out.to_str().unwrap()]);
    let layer = prepared(&dir, &job("rgb.mov", 0.0, 15, (320, 180)), 30.0);
    about(lumas(&dir.join(&layer.src), 320, 180)[0][0], 235.0, 1.0);
}

#[test]
fn pixels_that_are_not_square() {
    let dir = TempDir::new();
    // 160 wide pixels of two to one show a 320x180 picture.
    source(&dir, "squeezed.mp4", &(grey(160, 180, 30, 0.5, "16+X") + ",setsar=2"), &[]);
    let layer = prepared(&dir, &job("squeezed.mp4", 0.0, 15, (320, 180)), 30.0);
    let frame = lumas(&dir.join(&layer.src), 320, 180).remove(0);
    about(frame[90 * 320 + 40], 16.0 + 20.0, 1.5);
    about(frame[90 * 320 + 280], 16.0 + 140.0, 1.5);
}

#[test]
fn times_in_whole_milliseconds() {
    let dir = TempDir::new();
    source(&dir, "in.mkv", &grey(320, 180, 30, 2.0, "16+N*3"), &[]);
    for from in [0.0, 1.0 / 3.0] {
        let layer = prepared(&dir, &job("in.mkv", from, 45, (160, 90)), 30.0);
        for (n, frame) in lumas(&dir.join(&layer.src), 160, 90).iter().enumerate() {
            about(frame[0], 16.0 + (from * 30.0 + n as f64) * 3.0, 1.0);
        }
    }
    // Up to the last frame, and one more than there is.
    prepared(&dir, &job("in.mkv", 0.0, 60, (160, 90)), 30.0);
    prepared(&dir, &job("in.mkv", 0.02, 60, (160, 90)), 30.0);
    refused(&dir, &job("in.mkv", 0.0, 61, (160, 90)), "clip-too-short");
}

#[test]
fn formats_without_exact_seeking() {
    let dir = TempDir::new();
    for (name, extra) in [("in.ts", vec![]), ("in.mpg", vec!["-c:v", "mpeg2video"]), ("in.h264", vec![])] {
        source(&dir, name, &grey(320, 180, 30, 2.0, "16+N*3"), &extra);
        for size in [(320, 180), (160, 90)] {
            let finding = refused(&dir, &job(name, 1.0, 15, size), "unsupported");
            assert!(finding.fix.unwrap().contains("MP4"), "{}", finding.message);
        }
    }
}

#[test]
fn a_zoom_is_exact_at_the_edges_and_rests_on_the_plain_picture() {
    let dir = TempDir::new();
    let bars = "if(between(X,40,1879)*between(Y,20,1059),200,40)";
    source(&dir, "same.mp4", &grey(1920, 1080, 30, 0.4, bars), &[]);
    source(&dir, "finer.mp4", &grey(3840, 2160, 30, 0.4, "if(between(X,80,3759)*between(Y,40,2119),200,40)"), &[]);
    // Where a row or column first passes the middle between the two greys, in fractions of a pixel.
    let edge = |line: Vec<u8>| {
        let i = line.iter().position(|&v| v > 120).unwrap();
        i as f64 - (f64::from(line[i]) - 120.0) / (f64::from(line[i]) - f64::from(line[i - 1]))
    };
    for (src, scale) in [("same.mp4", 1.03), ("same.mp4", 1.01), ("finer.mp4", 1.03), ("finer.mp4", 1.4)] {
        let frames = |job: &ClipJob| lumas(&dir.join(&prepared(&dir, job, 30.0).src), 1920, 1080);
        let zoomed = frames(&ClipJob { scale: zoom(scale, 1.0, 0.0, 0.2), ..job(src, 0.0, 10, (1920, 1080)) });
        let plain = frames(&job(src, 0.01, 10, (1920, 1080)));
        for (picture, scale) in [(&zoomed[0], f64::from(scale)), (&zoomed[9], 1.0), (&plain[9], 1.0)] {
            let left = 960.0 + (39.5 - 960.0) * scale;
            if left > 1.0 {
                let row = &picture[540 * 1920..541 * 1920];
                let (from_left, from_right) = (edge(row.to_vec()), edge(row.iter().rev().copied().collect()));
                assert!(
                    (from_left - left).abs() < 0.2 && (from_right - left).abs() < 0.2,
                    "{src} {scale}: {from_left} {from_right}, {left}"
                );
            }
        }
        let off = zoomed[9].iter().zip(&plain[9]).map(|(a, b)| f64::from(a.abs_diff(*b)).powi(2)).sum::<f64>() / plain[9].len() as f64;
        // A close zoom shrinks a finer copy with another filter, which differs a little along sharp edges.
        assert!(off < 3.0, "{src} {scale}: {off}");
    }
}

#[test]
fn a_length_beyond_any_file() {
    let dir = TempDir::new();
    source(&dir, "in.mp4", &grey(320, 180, 30, 1.0, "60"), &[]);
    for frames in [30_000_000_000_000, usize::MAX] {
        let still = job("in.mp4", 0.0, frames, (320, 180));
        refused(&dir, &still, "clip-too-short");
        refused(&dir, &ClipJob { scale: zoom(1.1, 1.0, 0.0, 0.5), ..still }, "clip-too-short");
    }
}

#[test]
fn a_damaged_source_is_shown_with_a_warning() {
    let dir = TempDir::new();
    source(&dir, "whole.mp4", &grey(320, 180, 30, 3.0, "mod(N*7+X*Y,200)"), &["-movflags", "+faststart"]);
    let mut bytes = std::fs::read(dir.join("whole.mp4")).unwrap();
    let third = bytes.len() / 3;
    bytes[third..2 * third].iter_mut().enumerate().for_each(|(i, byte)| *byte = ((i * 7919) >> 3) as u8);
    std::fs::write(dir.join("damaged.mp4"), bytes).unwrap();
    let still = job("damaged.mp4", 0.0, 90, (160, 90));
    for job in [still.clone(), ClipJob { scale: zoom(1.1, 1.0, 0.0, 0.5), ..still }] {
        // The second time the result comes from the cache.
        for _ in 0..2 {
            let (film, found) = filled(&dir, &job);
            assert_eq!(found.iter().map(|f| (f.code, f.severity)).collect::<Vec<_>>(), [("clip-damaged", Severity::Warning)], "{found:#?}");
            assert!(found[0].message.contains("damaged.mp4") && found[0].message.len() < 500, "{}", found[0].message);
            assert!(film.scenes[0].video.is_some());
        }
    }
    let intact = job("whole.mp4", 0.0, 90, (160, 90));
    assert_eq!(filled(&dir, &intact).1, []);
    // Starting inside an open group of frames makes ffmpeg complain about a picture that is right.
    source(
        &dir,
        "open.mp4",
        &grey(320, 180, 30, 3.0, "16+N*2"),
        &["-preset", "medium", "-bf", "3", "-g", "24", "-x264-params", "open-gop=1"],
    );
    for from in [0.5, 1.0, 1.7] {
        assert_eq!(filled(&dir, &job("open.mp4", from, 15, (160, 90))).1, []);
    }
}

#[test]
fn starts_on_the_picture_shown_at_that_time() {
    let dir = TempDir::new();
    source(&dir, "keyed.mp4", &grey(320, 180, 30, 3.0, "16+N*2"), &["-g", "20"]);
    let layer = prepared(&dir, &job("keyed.mp4", 2.25, 15, (160, 90)), 30.0);
    // Frame 67 is still shown at 2.25 s.
    about(lumas(&dir.join(&layer.src), 160, 90)[0][0], 16.0 + 67.0 * 2.0, 1.0);

    // A screen recorder writes no frames while nothing moves: here none between 0 and 2 s.
    let held = ["-vf", "select=eq(n\\,0)+gte(n\\,60)", "-fps_mode", "vfr"];
    source(&dir, "held.mp4", &grey(320, 180, 30, 3.0, "16+N*2"), &held);
    let layer = prepared(&dir, &job("held.mp4", 1.0, 45, (320, 180)), 30.0);
    let frames = lumas(&dir.join(&layer.src), 320, 180);
    about(frames[0][0], 16.0, 1.0);
    about(frames[29][0], 16.0, 1.0);
    about(frames[30][0], 16.0 + 60.0 * 2.0, 1.0);
}

/// Four requests for the frames of a new clip each converted it, and all four took four times as long.
#[test]
fn those_who_want_one_clip_wait_for_one_conversion() {
    let dir = TempDir::new();
    source(&dir, "long.mp4", "testsrc2=s=1280x720:r=30:d=4", &[]);
    let job = job("long.mp4", 0.0, 120, (640, 360));
    let writers = || {
        let files = std::fs::read_dir(dir.join(".agentframes/cache/clips")).into_iter().flatten().flatten();
        files.filter(|file| file.file_name().to_string_lossy().contains(".part.")).count()
    };
    let most = std::thread::scope(|scope| {
        let running: Vec<_> = (0..4).map(|_| scope.spawn(|| media::prepare(dir.path(), &job, 30.0).unwrap().src)).collect();
        let mut most = 0;
        while running.iter().any(|one| !one.is_finished()) {
            most = most.max(writers());
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let names: Vec<String> = running.into_iter().map(|one| one.join().unwrap()).collect();
        assert!(names.iter().all(|name| *name == names[0]), "{names:?}");
        most
    });
    assert_eq!(most, 1);
}
