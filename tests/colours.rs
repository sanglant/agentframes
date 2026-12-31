//! Where the colours of a video lie against its light. A picture of H.264 has one colour for four pixels, and versions of ffmpeg
//! differ in which place they take it for.

mod common;

use std::path::Path;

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
fn colours_lie_on_their_light(dir: &TempDir, what: &str, clip: Option<(&str, Value)>, elements: Value) {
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
    assert!((light.0 - red.0).abs() < 0.1 && (light.1 - red.1).abs() < 0.1, "{what}: the light is at {light:?}, the colour at {red:?}");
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
