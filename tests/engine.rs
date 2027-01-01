mod common;

use std::path::Path;
use std::process::Command;

use agentframes::render::{self, RenderOptions};
use agentframes::{color, video};
use common::{ffmpeg, film, link, pixel, TempDir, AWKWARD};
use serde_json::{json, Value};

fn options(encoder: &str) -> RenderOptions {
    RenderOptions { encoder: encoder.into(), scale: 1, jobs: None, threads: None, chunk: None, cache: None }
}

fn scene(frames: usize, extra: Value) -> Value {
    let mut scene = json!({"id": "a", "first": 0, "frames": frames, "phase": 0.0, "under": [], "over": []});
    scene.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    scene
}

fn movie(w: usize, h: usize, scene: Value, audio: Value) -> String {
    json!({"width": w, "height": h, "fps": 30, "fonts": {"jost": "Jost.ttf"}, "scenes": [scene], "audio": audio}).to_string()
}

fn red_box() -> Value {
    json!({"over": [{"kind": "rect", "x": 10, "y": 10, "w": 100, "h": 100, "fill": "#f00"}]})
}

fn clip(w: usize, h: usize) -> Value {
    json!({"video": {"src": "clip.mp4", "first": 0, "x": 0, "y": 0, "w": w, "h": h}})
}

fn make_clip(to: &Path, w: usize, h: usize, rate: u32) {
    let source = format!("testsrc=size={w}x{h}:rate={rate}:duration=1");
    let to = to.to_str().unwrap();
    ffmpeg(&["-f", "lavfi", "-i", &source, "-pix_fmt", "yuv420p", "-c:v", "libx264", "-preset", "ultrafast", to]);
}

/// The error of a render that must fail and leave no film behind.
fn refused(json: &str, prepare: impl Fn(&TempDir)) -> String {
    let (film, dir) = film(json);
    prepare(&dir);
    let out = dir.join("out.mp4");
    let error = render::render(&film, dir.path(), &out, &options("x264")).err().expect("the render must fail");
    assert!(!out.exists(), "a refused film left an output file");
    format!("{error:#}")
}

#[test]
fn color_short_hex() {
    assert_eq!(color::parse("#fff").unwrap(), color::parse("#ffffff").unwrap());
    assert_eq!(color::parse("#0f08").unwrap(), color::parse("#00ff0088").unwrap());
    let c = color::parse("#01020304").unwrap();
    assert_eq!((c.r(), c.g(), c.b(), c.a()), (1, 2, 3, 4));
}

#[test]
fn color_names_refused() {
    for text in ["red", "white", "#ggg", "", "#12345", "#+12345", "#żż"] {
        let error = color::parse(text).unwrap_err().to_string();
        assert!(error.contains(&format!("\"{text}\"")), "{error}");
    }
}

#[test]
fn no_audio_renders() {
    let (film, dir) = film(&movie(320, 180, scene(30, red_box()), json!([])));
    let out = dir.join("out.mp4");
    let mut o = options("x264");
    o.chunk = Some(1);
    let report = render::render(&film, dir.path(), &out, &o).unwrap();
    assert_eq!(report.frames, 30);
    let probe = Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "a", "-show_entries", "stream=codec_name,duration", "-of", "csv=p=0"])
        .arg(&out)
        .output()
        .unwrap();
    let text = String::from_utf8(probe.stdout).unwrap();
    let (codec, seconds) = text.trim().split_once(',').expect("an audio stream");
    assert_eq!(codec, "aac");
    assert!((seconds.parse::<f64>().unwrap() - 1.0).abs() < 0.05, "{seconds}");
}

/// `mean_volume` or `max_volume` of one channel, in dB.
fn volume(path: &Path, channel: usize, what: &str) -> f64 {
    let filter = format!("pan=mono|c0=c{channel},volumedetect");
    let out = Command::new("ffmpeg").arg("-i").arg(path).args(["-vn", "-af", &filter, "-f", "null", "-"]).output().unwrap();
    let text = String::from_utf8_lossy(&out.stderr).into_owned();
    let line = text.lines().find_map(|l| l.split_once(&format!("{what}: "))).unwrap_or_else(|| panic!("{text}"));
    line.1.trim_end_matches(" dB").parse().unwrap()
}

/// Renders one second of film with `src.wav`, made by these ffmpeg arguments, as its sound.
fn with_sound(filter: &[&str]) -> (TempDir, std::path::PathBuf) {
    let (film, dir) = film(&movie(320, 180, scene(30, red_box()), json!([{"src": "src.wav", "at": 0.0}])));
    let wav = dir.join("src.wav");
    let mut args = vec!["-f", "lavfi", "-i", "sine=frequency=440:duration=1"];
    args.extend_from_slice(filter);
    args.push(wav.to_str().unwrap());
    ffmpeg(&args);
    let out = dir.join("out.mp4");
    render::render(&film, dir.path(), &out, &options("x264")).unwrap();
    (dir, out)
}

#[test]
fn stereo_is_kept() {
    let (_dir, out) = with_sound(&["-af", "pan=stereo|c0=0*c0|c1=c0"]);
    assert!(volume(&out, 0, "max_volume") < -80.0, "left is not silent");
    assert!(volume(&out, 1, "max_volume") > -30.0, "right lost the tone");
}

#[test]
fn mono_level_is_kept() {
    let (dir, out) = with_sound(&["-ac", "1"]);
    let source = volume(&dir.join("src.wav"), 0, "mean_volume");
    for side in [0, 1] {
        let got = volume(&out, side, "mean_volume");
        assert!((got - source).abs() <= 0.5, "side {side}: {got} dB, source {source} dB");
    }
}

#[test]
fn bt709_clip() {
    let video = json!({"video": {"src": "clip.mp4", "first": 0, "x": 0, "y": 0, "w": 320, "h": 180, "matrix": "bt709"}});
    let (film, dir) = film(&movie(320, 180, scene(30, video), json!([])));
    let source = dir.join("clip.mp4");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc=size=320x180:rate=30:duration=1",
        "-vf",
        "scale=out_color_matrix=bt709,format=yuv420p",
        "-c:v",
        "libx264",
        "-qp",
        "0",
        "-colorspace",
        "bt709",
        "-color_primaries",
        "bt709",
        "-color_trc",
        "bt709",
        source.to_str().unwrap(),
    ]);
    let media = video::probe(&source).unwrap();
    assert_eq!((media.w, media.h, media.frames, media.matrix), (320, 180, 30, video::Matrix::Bt709));
    assert!(media.constant_fps && !media.alpha && media.channels == 0);
    let out = dir.join("out.mp4");
    render::render(&film, dir.path(), &out, &options("lossless")).unwrap();
    let planes = |p: &Path| ffmpeg(&["-i", p.to_str().unwrap(), "-map", "0:v", "-pix_fmt", "yuv420p", "-f", "rawvideo", "-"]);
    let (want, got) = (planes(&source), planes(&out));
    assert_eq!(want.len(), got.len());
    let luma = 320 * 180;
    for (i, frame) in want.chunks(luma * 3 / 2).zip(got.chunks(luma * 3 / 2)).enumerate() {
        for (plane, range) in [0..luma, luma..luma * 5 / 4, luma * 5 / 4..luma * 3 / 2].into_iter().enumerate() {
            let worst = frame.0[range.clone()].iter().zip(&frame.1[range]).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(worst <= 2, "frame {i} plane {plane}: {worst} levels off");
        }
    }
    // Left undeclared, the clip would be converted as BT.601 and get wrong colours.
    let (mut undeclared, _) = common::film(&movie(320, 180, scene(30, clip(320, 180)), json!([])));
    undeclared.fonts.clear();
    let problems = render::validate(&undeclared, dir.path());
    assert!(problems.iter().any(|p| p.contains("bt709")), "{problems:?}");
}

#[test]
fn wrong_size_refused() {
    for (w, h) in [(640, 360), (1920, 1080)] {
        let error = refused(&movie(1280, 720, scene(30, clip(1280, 720)), json!([])), |d| make_clip(&d.join("clip.mp4"), w, h, 30));
        assert!(error.contains(&format!("{w}x{h}")) && error.contains("1280x720"), "{error}");
    }
}

#[test]
fn wrong_fps_refused() {
    let error = refused(&movie(320, 180, scene(30, clip(320, 180)), json!([])), |d| make_clip(&d.join("clip.mp4"), 320, 180, 60));
    assert!(error.contains("60 fps") && error.contains("30 fps"), "{error}");
}

#[test]
fn clip_too_short() {
    let error = refused(&movie(320, 180, scene(45, clip(320, 180)), json!([])), |d| make_clip(&d.join("clip.mp4"), 320, 180, 30));
    assert!(error.contains("scene `a`") && error.contains("15 frames short"), "{error}");
}

#[test]
fn every_fault_is_named() {
    let faults = json!({
        "video": {"src": "clip.mp4", "first": 0, "x": 1, "y": 200, "w": 320, "h": 180},
        "under": [
            {"kind": "rect", "w": 10, "h": 10, "fill": "red"},
            {"kind": "image", "w": 10, "h": 10, "src": "broken.png"},
            {"kind": "svg", "w": 10, "h": 10, "src": "broken.svg"},
            {"kind": "path", "d": "no path", "fill": "#000"},
            {"kind": "text", "font": "jost", "size": 20, "w": 10, "h": 20, "spans": []},
            {"kind": "text", "font": "nofont", "size": 20, "w": 10, "h": 20, "spans": [{"text": "x", "color": "#000"}]},
            {"kind": "radials", "w": 10, "h": 10, "fill": "#000", "layers": [{"cx": 0, "cy": 0, "rx": 0, "ry": 1, "stops": []}]},
            {"kind": "group", "children": [{"kind": "rect", "fill": "#000", "shadow": {"dy": 1, "blur": -1, "color": "#000"}}]}
        ]
    });
    let (film, dir) = film(&movie(321, 180, scene(30, faults), json!([{"src": "gone.wav", "at": -1.0}])));
    make_clip(&dir.join("clip.mp4"), 320, 180, 30);
    std::fs::write(dir.join("broken.png"), "not a picture").unwrap();
    std::fs::write(dir.join("broken.svg"), "not a picture").unwrap();
    let all = render::validate(&film, dir.path()).join("\n");
    for expected in [
        "321x180",
        "\"red\"",
        "broken.png",
        "broken.svg",
        "path data",
        "no text",
        "`nofont`",
        "rx and ry",
        "no stops",
        "blur",
        "even",
        "outside the film",
        "gone.wav",
        "before the film",
    ] {
        assert!(all.contains(expected), "missing {expected:?} in:\n{all}");
    }
}

#[test]
fn awkward_path() {
    let (film, fonts) = film(&movie(320, 180, scene(30, red_box()), json!([])));
    let dir = fonts.join(AWKWARD);
    std::fs::create_dir(&dir).unwrap();
    std::fs::rename(fonts.join("Jost.ttf"), dir.join("Jost.ttf")).unwrap();
    let out = dir.join("out.mp4");
    let mut o = options("x264");
    // The cache puts the list of segments, and so the apostrophe, into ffmpeg's concat file.
    o.cache = Some(dir.join("cache"));
    render::render(&film, &dir, &out, &o).unwrap();
    assert!(out.exists());
    let png = dir.join("still.png");
    render::still(&film, &dir, 0.5, &png).unwrap();
    let [r, g, b] = pixel(&png, 50, 50);
    assert!(r > 240 && g < 15 && b < 15, "{r} {g} {b}");
}

fn cli(args: &[&str], tmp: &Path) -> (Option<i32>, String) {
    let out =
        Command::new(env!("CARGO_BIN_EXE_agentframes")).args(args).env("TMPDIR", tmp).env("TMP", tmp).env("TEMP", tmp).output().unwrap();
    (out.status.code(), String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn bad_json_exit() {
    let (_, dir) = film(&movie(320, 180, scene(30, red_box()), json!([])));
    std::fs::write(dir.join("film.json"), movie(320, 180, scene(30, red_box()), json!([]))).unwrap();
    std::fs::write(dir.join("broken.json"), "{\"width\": ").unwrap();
    let path = |name: &str| dir.join(name).to_str().unwrap().to_string();
    let (good, broken, gone, png) = (path("film.json"), path("broken.json"), path("gone.json"), path("still.png"));
    let cases: [&[&str]; 6] = [
        &["render", &broken, "-o", "x.mp4"],
        &["render", &gone, "-o", "x.mp4"],
        &["frame", &good, "99", &png],
        &["frame", &good, "-1", &png],
        &["frame", &good],
        &["render", &good, "-o", "x.mp4", "--scale", "two"],
    ];
    for args in cases {
        let (code, stderr) = cli(args, dir.path());
        assert_eq!(code, Some(1), "{args:?}: {stderr}");
        assert!(!stderr.trim().is_empty() && !stderr.contains("panicked"), "{args:?}: {stderr}");
    }
}

#[test]
fn no_temp_left() {
    let (_, dir) = film(&movie(320, 180, scene(30, red_box()), json!([])));
    std::fs::write(dir.join("film.json"), movie(320, 180, scene(30, red_box()), json!([]))).unwrap();
    let tmp = TempDir::new();
    let film = dir.join("film.json");
    let out = dir.join("out.mp4");
    // A preset that does not exist passes every check and fails once the work folder is in use.
    let args = ["render", film.to_str().unwrap(), "-o", out.to_str().unwrap(), "--encoder", "x264-nosuchpreset"];
    let (code, stderr) = cli(&args, tmp.path());
    assert_eq!(code, Some(1), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
    let left: Vec<_> = std::fs::read_dir(tmp.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert!(left.is_empty(), "{left:?}");
}

fn frames_of(path: &Path) -> usize {
    video::probe(path).unwrap().frames
}

#[test]
fn repeated_scenes_render() {
    let again = |first: usize| {
        let mut s = scene(30, red_box());
        s["first"] = json!(first);
        s["id"] = json!(format!("s{first}"));
        s
    };
    let json = json!({"width": 320, "height": 180, "fps": 30, "fonts": {}, "scenes": [again(0), again(30), again(60)], "audio": []});
    let (film, dir) = film(&json.to_string());
    let out = dir.join("out.mp4");
    let mut o = options("x264");
    o.jobs = Some(4);
    // Half of this is the longest chunk of a scene without a clip: two per scene.
    o.chunk = Some(40);
    for cache in [None, Some(dir.join("cache"))] {
        o.cache = cache;
        let report = render::render(&film, dir.path(), &out, &o).unwrap();
        assert_eq!((report.frames, frames_of(&out)), (90, 90));
        assert!(report.scenes.iter().all(|s| s.chunks == 2), "every scene lists its chunks");
    }
}

/// In one long scene a change makes only those frames again in which it can be seen, and the film is the same as one drawn as a whole.
#[test]
fn a_change_is_drawn_where_it_shows() {
    let hidden = |at: f64, to: f64| json!({"prop": "opacity", "from": 1.0 - to, "to": to, "at": at, "dur": 0.0, "ease": "none"});
    let shown = |x: f64, from: f64, to: f64| json!({"kind": "rect", "x": x, "y": 20, "w": 60, "h": 60, "fill": "#0f0", "base": {"opacity": 0.0}, "tweens": [hidden(from, 1.0), hidden(to, 0.0)]});
    // Ten seconds in ten chunks; the camera's group holds what is in the scene.
    let of = |x: f64| {
        let held = json!({"kind": "group", "children": [shown(x, 4.2, 4.8), shown(200.0, 7.2, 7.4)], "tweens": [{"prop": "x", "from": 0.0, "to": 9.0, "at": 0.0, "dur": 10.0, "ease": "none"}]});
        film(&movie(
            320,
            180,
            scene(300, json!({"under": [{"kind": "rect", "w": 320, "h": 180, "fill": "#223"}], "over": [held]})),
            json!([]),
        ))
    };
    let (before, dir) = of(30.0);
    let (after, _own) = of(90.0);
    let mut o = options("x264");
    (o.chunk, o.cache) = (Some(60), Some(dir.join("cache")));
    let render = |film: &agentframes::model::Film, name: &str, o: &RenderOptions| {
        render::render(film, dir.path(), &dir.join(name), o).unwrap().scenes[0].drawn
    };
    assert_eq!(render(&before, "before.mp4", &o), 10);
    assert_eq!(render(&before, "before.mp4", &o), 0);
    assert_eq!(render(&after, "after.mp4", &o), 1, "only the fifth second has changed");
    o.cache = None;
    render(&after, "whole.mp4", &o);
    let raw = |name: &str| ffmpeg(&["-i", dir.join(name).to_str().unwrap(), "-map", "0:v", "-f", "rawvideo", "-"]);
    assert!(raw("after.mp4") == raw("whole.mp4"), "the film differs from one that is drawn as a whole");
    assert!(raw("after.mp4") != raw("before.mp4"));
}

fn picture_of(colour: &str, to: &Path) {
    let source = format!("color=c={colour}:size=320x180");
    ffmpeg(&["-f", "lavfi", "-i", &source, "-frames:v", "1", "-update", "1", to.to_str().unwrap()]);
}

/// Renders one frame of `node` at `scale` and returns a pixel of it.
fn drawn(node: Value, scale: usize) -> [u8; 3] {
    let (film, dir) = film(&movie(320, 180, scene(1, json!({"over": [node]})), json!([])));
    picture_of("0x00ff00", &dir.join("pic.png"));
    let out = dir.join("out.mp4");
    let mut o = options("lossless");
    o.scale = scale;
    render::render(&film, dir.path(), &out, &o).unwrap();
    let png = dir.join("out.png");
    ffmpeg(&[
        "-i",
        out.to_str().unwrap(),
        "-vf",
        "scale=in_color_matrix=bt709:in_range=tv",
        "-frames:v",
        "1",
        "-update",
        "1",
        png.to_str().unwrap(),
    ]);
    pixel(&png, 100, 100)
}

#[test]
fn huge_picture_by_node_scale() {
    let [r, g, b] = drawn(json!({"kind": "image", "src": "pic.png", "w": 320, "h": 180, "base": {"scale": 200}}), 1);
    assert!(r < 10 && g > 245 && b < 10, "{r} {g} {b}");
}

#[test]
fn huge_picture_by_film_scale() {
    let [r, g, b] = drawn(json!({"kind": "image", "src": "pic.png", "w": 12000, "h": 12000}), 2);
    assert!(r < 10 && g > 245 && b < 10, "{r} {g} {b}");
}

#[test]
fn huge_shadowed_rectangle() {
    let shadow = json!({"dy": 4, "blur": 8, "color": "#000"});
    let [r, g, b] = drawn(json!({"kind": "rect", "w": 16000, "h": 16000, "fill": "#f00", "shadow": shadow}), 2);
    assert!(r > 245 && g < 10 && b < 10, "{r} {g} {b}");
}

#[test]
fn huge_film_scale_refused() {
    let (film, dir) = film(&movie(320, 180, scene(1, red_box()), json!([])));
    for scale in [200, usize::MAX] {
        let mut o = options("x264");
        o.scale = scale;
        let error = render::render(&film, dir.path(), &dir.join("out.mp4"), &o).err().expect("refused");
        assert!(error.to_string().contains("16384"), "{error}");
    }
}

/// A red clip tagged with `space`, and the pixel it renders to when the film declares `matrix`.
fn clip_colour(space: Option<&str>, encode: &[&str], matrix: &str) -> Result<[u8; 3], String> {
    let video = json!({"video": {"src": "clip.mp4", "first": 0, "x": 0, "y": 0, "w": 320, "h": 180, "matrix": matrix}});
    let (film, dir) = film(&movie(320, 180, scene(1, video), json!([])));
    let clip = dir.join("clip.mp4");
    let mut args = vec!["-f", "lavfi", "-i", "color=c=0xc02020:size=320x180:rate=30:duration=1"];
    args.extend_from_slice(encode);
    if let Some(space) = space {
        args.extend_from_slice(&["-colorspace", space]);
    }
    args.push(clip.to_str().unwrap());
    ffmpeg(&args);
    let png = dir.join("still.png");
    render::still(&film, dir.path(), 0.0, &png).map_err(|e| e.to_string())?;
    Ok(pixel(&png, 100, 100))
}

#[test]
fn unsupported_or_contradicting_matrix_refused() {
    let yuv = ["-vf", "format=yuv420p", "-c:v", "libx264", "-qp", "0"];
    for (space, matrix) in
        [("bt2020nc", "bt601"), ("bt2020nc", "bt709"), ("smpte240m", "bt601"), ("smpte170m", "bt709"), ("bt470bg", "bt709")]
    {
        let got = clip_colour(Some(space), &yuv, matrix);
        let error = got.expect_err(&format!("{space} declared {matrix}"));
        assert!(error.contains(space), "{error}");
    }
}

#[test]
fn matching_matrix_keeps_colours() {
    let yuv = |filter: &'static str| ["-vf", filter, "-c:v", "libx264", "-qp", "0"];
    let bt601 = yuv("scale=out_color_matrix=bt601,format=yuv420p");
    let bt709 = yuv("scale=out_color_matrix=bt709,format=yuv420p");
    let rgb = ["-c:v", "libx264rgb", "-qp", "0"];
    for (space, encode, matrix) in [
        (Some("smpte170m"), &bt601[..], "bt601"),
        (Some("bt470bg"), &bt601[..], "bt601"),
        (None, &bt601[..], "bt601"),
        (None, &bt709[..], "bt709"),
        (None, &rgb[..], "bt601"),
    ] {
        let [r, g, b] = clip_colour(space, encode, matrix).unwrap();
        let off = r.abs_diff(0xc0).max(g.abs_diff(0x20)).max(b.abs_diff(0x20));
        assert!(off <= 5, "{space:?} {encode:?}: {r} {g} {b}");
    }
}

#[test]
fn output_over_a_source_refused() {
    let layers = json!({
        "video": {"src": "clip.mp4", "first": 0, "x": 0, "y": 0, "w": 320, "h": 180},
        "over": [{"kind": "image", "src": "pic.png", "w": 32, "h": 18}]
    });
    let (film, dir) = film(&movie(320, 180, scene(30, layers), json!([])));
    make_clip(&dir.join("clip.mp4"), 320, 180, 30);
    picture_of("0x00ff00", &dir.join("pic.png"));
    let has_link = link(&dir.join("clip.mp4"), &dir.join("soft.mp4"));
    let is_there = |name: &&str| has_link || *name != "soft.mp4";
    std::fs::hard_link(dir.join("clip.mp4"), dir.join("hard.mp4")).unwrap();
    std::fs::create_dir(dir.join("sub")).unwrap();
    let before = |name: &str| std::fs::read(dir.join(name)).unwrap();
    let (clip, picture, font) = (before("clip.mp4"), before("pic.png"), before("Jost.ttf"));
    let mut o = options("x264");
    o.cache = Some(dir.join("cache"));
    for name in ["clip.mp4", "sub/../clip.mp4", "soft.mp4", "hard.mp4", "pic.png", "Jost.ttf"].into_iter().filter(is_there) {
        let error = render::render(&film, dir.path(), &dir.join(name), &o).err().unwrap_or_else(|| panic!("{name} was overwritten"));
        assert!(error.to_string().contains("overwrite"), "{name}: {error}");
    }
    for name in ["pic.png", "soft.mp4"].into_iter().filter(is_there) {
        let error = render::still(&film, dir.path(), 0.0, &dir.join(name)).err().unwrap_or_else(|| panic!("{name} was overwritten"));
        assert!(error.to_string().contains("overwrite"), "{name}: {error}");
    }
    assert!(!dir.join("cache").exists(), "something was written before the refusal");
    // ffmpeg reads `file:x` as the file `x`, so it must not be a way around the check.
    let tricked = format!("file:{}", dir.join("clip.mp4").display());
    let _ = render::render(&film, dir.path(), Path::new(&tricked), &o);
    assert!(before("clip.mp4") == clip && before("pic.png") == picture && before("Jost.ttf") == font, "a source changed");
}
