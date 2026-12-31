//! Where the colours of a video lie against its light. A picture of H.264 has one colour for four pixels, and versions of ffmpeg
//! differ in which place they take it for.

mod common;

use std::path::Path;

use agentframes::app;
use agentframes::project::film::{self, Export};
use agentframes::project::{review, variant, Project};
use agentframes::video;
use common::{ffmpeg, TempDir};
use serde_json::{json, Value};

const W: usize = 640;
const H: usize = 360;

/// A red box on grey that is lighter than it, so it can be found by its light and by its colour.
fn source(file: &Path, to: &[&str]) {
    let graph = "color=0xb0b0b0:s=640x360:r=30:d=1,format=rgb24,drawbox=x=200:y=120:w=160:h=100:color=0xc02020:t=fill";
    ffmpeg(&[&["-f", "lavfi", "-i", graph][..], to, &[file.to_str().unwrap()]].concat());
}

/// A second of a box low on the right, with every colour put where it belongs by hand, because ffmpeg misplaces them in odd sizes.
fn by_hand(file: &Path, (w, h): (usize, usize), to: &[&str]) {
    let plane = |w: usize, h: usize, n: usize, back: u8, own: u8| {
        let is_in = |i: usize| (440 / n..600 / n).contains(&(i % w)) && (200 / n..320 / n).contains(&(i / w));
        (0..w * h).map(|i| if is_in(i) { own } else { back }).collect::<Vec<u8>>()
    };
    let (few, low) = (w.div_ceil(2), h.div_ceil(2));
    let frame = [plane(w, h, 1, 167, 98), plane(few, low, 2, 128, 106), plane(few, low, 2, 128, 200)].concat();
    let raw = file.with_extension("raw");
    std::fs::write(&raw, frame.repeat(30)).unwrap();
    let size = format!("{w}x{h}");
    let from = ["-f", "rawvideo", "-pix_fmt", "yuv420p", "-r", "30", "-s", &size, "-i", raw.to_str().unwrap()];
    ffmpeg(&[&from[..], &["-c:v", "ffv1"], to, &[file.to_str().unwrap()]].concat());
}

/// The middle of what differs from the first value, in pixels of the picture.
fn middle(plane: &[u8], w: usize, pixels: f64) -> (f64, f64) {
    let (mut sum, mut x, mut y) = (0.0, 0.0, 0.0);
    for (i, value) in plane.iter().enumerate() {
        let far = f64::from(value.abs_diff(plane[0]));
        // Coding leaves a little noise.
        if far > 6.0 {
            (sum, x, y) = (sum + far, x + far * ((i % w) as f64 + 0.5), y + far * ((i / w) as f64 + 0.5));
        }
    }
    assert!(sum > 0.0, "the box is not in the picture");
    (x / sum * pixels, y / sum * pixels)
}

/// Renders a film that shows this, a clip with its file and its look or elements over the film, and takes a frame as it is stored,
/// without any conversion.
#[track_caller]
fn colours_lie_on_their_light(dir: &TempDir, what: &str, clip: Option<(&str, Value)>, elements: Value) -> (f64, f64) {
    colours_lie_within(0.1, dir, what, clip, elements)
}

#[track_caller]
fn colours_lie_within(most: f64, dir: &TempDir, what: &str, clip: Option<(&str, Value)>, elements: Value) -> (f64, f64) {
    let back = json!({"id": "back", "kind": "rect", "w": "fill", "h": "fill", "fill": "#b0b0b0"});
    let mut scene = json!({"id": "a", "layout": "main", "length": 1});
    let mut shown = vec![back];
    if let Some((src, look)) = clip {
        scene["clips"] = json!([{"id": "one", "slot": "screen", "src": src}]);
        let mut screen = json!({"id": "screen", "kind": "clip"});
        screen.as_object_mut().unwrap().extend(look.as_object().unwrap().clone());
        shown.push(screen);
    }
    let script = json!({
        "fps": 30, "languages": ["en"], "outputs": ["en-wide"], "formats": [{"name": "wide", "w": W, "h": H}],
        "scenes": [scene], "elements": elements, "master": null,
    });
    let template = json!({"tokens": {}, "layouts": {"main": {"formats": ["wide"], "elements": shown}}});
    let p = Project { dir: dir.path().into(), script, template };
    let output = variant::outputs(&p.script).unwrap().remove(0);
    assert_eq!(review::check(&p, std::slice::from_ref(&output)), [], "{what}");
    let out = p.dir.join("out.mp4");
    film::export(&p, &output, &out, &Export { encoder: "lossless".into(), ..Default::default() }, &|_| ()).unwrap();
    let told = video::probe(&out).unwrap();
    assert_eq!([told.color_space, told.primaries, told.transfer], ["bt709"; 3], "{what}");
    let raw = ffmpeg(&["-ss", "0.5", "-i", out.to_str().unwrap(), "-frames:v", "1", "-f", "rawvideo", "-"]);
    assert_eq!(raw.len(), W * H * 3 / 2);
    let light = middle(&raw[..W * H], W, 1.0);
    let red = middle(&raw[W * H * 5 / 4..], W / 2, 2.0);
    let far = (light.0 - red.0).abs().max((light.1 - red.1).abs());
    assert!(far < most, "{what}: the light is at {light:?}, the colour at {red:?}");
    light
}

#[test]
fn the_colours_of_a_video_stay_on_its_light() {
    let dir = TempDir::new();
    let h264 = ["-c:v", "libx264", "-preset", "ultrafast", "-qp", "4"];
    let to = |format: &'static str, tag: &'static str| {
        let filter = if tag == "bt709" { "scale=out_color_matrix=bt709" } else { "null" };
        [&h264[..], &["-vf", filter, "-pix_fmt", format, "-colorspace", tag]].concat()
    };
    source(&dir.join("plain.mp4"), &to("yuv420p", "unknown"));
    source(&dir.join("tagged.mp4"), &to("yuv420p", "bt709"));
    source(&dir.join("half.mp4"), &to("yuv422p", "bt709"));
    source(&dir.join("bare.mkv"), &["-c:v", "ffv1", "-pix_fmt", "yuva420p"]);
    // Only told about the place now: a new ffmpeg that heard of it before would have put the colours there.
    let [bare, clear] = ["bare.mkv", "clear.mkv"].map(|name| dir.join(name));
    ffmpeg(&["-chroma_sample_location", "left", "-i", bare.to_str().unwrap(), "-c:v", "ffv1", clear.to_str().unwrap()]);
    for src in ["plain.mp4", "tagged.mp4", "half.mp4", "clear.mkv"] {
        let video = |more: Value| {
            let mut all = json!({"id": "v", "kind": "video", "src": src, "x": 40, "y": 30, "w": 400, "h": 225});
            all.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            json!([all])
        };
        colours_lie_on_their_light(&dir, &format!("{src} as it is"), None, video(json!({"w": W, "h": H, "x": 0, "y": 0})));
        colours_lie_on_their_light(&dir, &format!("{src} smaller"), None, video(json!({})));
        colours_lie_on_their_light(&dir, &format!("{src} slower"), None, video(json!({"speed": 0.8})));
        // A clip cannot be seen through.
        if src != "clear.mkv" {
            let whole = json!({"w": "fill", "h": "fill"});
            let small = json!({"x": 40, "y": 30, "w": 400, "h": 225});
            let close = json!({"w": "fill", "h": "fill", "motion": [{"id": "m", "tracks": {"scale": [[0, 1.4]]}}]});
            for (how, look) in [("as a clip", whole), ("as a small clip", small), ("closer", close)] {
                colours_lie_on_their_light(&dir, &format!("{src} {how}"), Some((src, look)), json!([]));
            }
        }
    }
}

fn all_of(src: &str, place: [i32; 4]) -> Value {
    let [x, y, w, h] = place;
    json!([{"id": "v", "kind": "video", "src": src, "x": x, "y": y, "w": w, "h": h}])
}

#[test]
fn the_last_colour_of_an_odd_size_is_for_fewer_pixels() {
    let dir = TempDir::new();
    by_hand(&dir.join("odd.mkv"), (641, 361), &["-colorspace", "bt709"]);
    // Its edges fall between the pixels, which is harder to measure. The colours were more than 0.6 off.
    colours_lie_within(0.3, &dir, "an odd video", None, all_of("odd.mkv", [0, 0, 642, 362]));
    colours_lie_within(0.3, &dir, "an odd clip", Some(("odd.mkv", json!({"w": "fill", "h": "fill"}))), json!([]));
}

#[test]
fn a_video_that_was_filmed_upright_keeps_them_too() {
    let dir = TempDir::new();
    let half = ["-vf", "scale=out_color_matrix=bt709", "-pix_fmt", "yuv422p", "-colorspace", "bt709"];
    source(&dir.join("flat.mp4"), &[&["-c:v", "libx264", "-preset", "ultrafast", "-qp", "4"][..], &half].concat());
    let [flat, turned] = ["flat.mp4", "turned.mp4"].map(|name| dir.join(name));
    ffmpeg(&["-display_rotation", "90", "-i", flat.to_str().unwrap(), "-c", "copy", turned.to_str().unwrap()]);
    colours_lie_on_their_light(&dir, "a turned video", None, all_of("turned.mp4", [100, -200, 360, 640]));
}

#[test]
fn hdr_keeps_them_too() {
    let filters = std::process::Command::new("ffmpeg").args(["-hide_banner", "-filters"]).output().unwrap().stdout;
    // `tests/media.rs` sees that it is refused without.
    if !String::from_utf8(filters).unwrap().contains(" zscale ") {
        return;
    }
    let dir = TempDir::new();
    let tags = "setparams=range=tv:colorspace=bt2020nc:color_primaries=bt2020:color_trc=smpte2084";
    let more = ["-colorspace", "bt2020nc", "-color_primaries", "bt2020", "-color_trc", "smpte2084"];
    // H.264 names a place, which zscale would take.
    by_hand(&dir.join("hdr.mp4"), (W, H), &[&["-c:v", "libx264", "-qp", "4", "-vf", tags][..], &more].concat());
    assert_eq!(video::probe(&dir.join("hdr.mp4")).unwrap().transfer, "smpte2084");
    let light = colours_lie_on_their_light(&dir, "HDR", None, all_of("hdr.mp4", [0, 0, 640, 360]));
    // The light of HDR is made darker by its strongest colour, so it goes along with colours that lie wrong.
    assert!((light.0 - 520.0).abs() < 0.1 && (light.1 - 260.0).abs() < 0.1, "{light:?}");
}

#[test]
fn a_small_picture_of_a_video_has_them_in_place() {
    let dir = TempDir::new();
    let h264 = ["-c:v", "libx264", "-preset", "ultrafast", "-qp", "4", "-pix_fmt", "yuv420p"];
    source(&dir.join("even.mp4"), &h264);
    by_hand(&dir.join("odd.mkv"), (641, 361), &["-colorspace", "bt709"]);
    std::fs::write(dir.join("script.json"), "{}").unwrap();
    std::fs::write(dir.join("template.json"), "{}").unwrap();
    for (src, width, high) in [("even.mp4", 320, 180), ("odd.mkv", 320, 180), ("odd.mkv", 640, 360)] {
        let file = dir.join("small.jpg");
        std::fs::write(&file, app::thumb(dir.path(), src, 0.5, width).unwrap()).unwrap();
        // Every pixel has its colour, so nothing is converted here.
        let raw = ffmpeg(&["-i", file.to_str().unwrap(), "-f", "rawvideo", "-"]);
        assert_eq!(raw.len(), width * high * 3);
        let [light, red] = [0, 2].map(|n| middle(&raw[width * high * n..width * high * (n + 1)], width, 1.0));
        let far = (light.0 - red.0).abs().max((light.1 - red.1).abs());
        assert!(far < 0.2, "{src}, {width} wide: the light is at {light:?}, the colour at {red:?}");
    }
}
