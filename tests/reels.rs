mod common;

use std::path::Path;

use agentframes::render::{self, RenderOptions};
use common::{ffmpeg, film, pixel, TempDir};
use serde_json::{json, Value};

/// Grey pictures whose brightness grows by 3 a frame.
fn ramp(dir: &TempDir, name: &str, (w, h): (usize, usize), frames: usize) {
    let graph = format!("color=black:s={w}x{h}:r=30:d={},format=yuv420p,geq=lum='40+N*3':cb=128:cr=128", frames as f64 / 30.0);
    let tags = ["-colorspace", "bt709", "-color_range", "tv", "-c:v", "libx264", "-qp", "0", "-bf", "0"];
    ffmpeg(&[&["-f", "lavfi", "-i", &graph][..], &tags, &[dir.join(name).to_str().unwrap()]].concat());
}

fn movie(frames: usize, nodes: Value) -> String {
    let scene = json!({"id": "a", "first": 0, "frames": frames, "phase": 0.0, "under": nodes, "over": []});
    json!({"width": 320, "height": 180, "fps": 30, "fonts": {}, "scenes": [scene], "audio": []}).to_string()
}

fn lumas(file: &Path, x: usize, y: usize) -> Vec<u8> {
    let raw = ffmpeg(&["-i", file.to_str().unwrap(), "-f", "rawvideo", "-pix_fmt", "yuv420p", "-"]);
    raw.chunks_exact(320 * 180 * 3 / 2).map(|frame| frame[y * 320 + x]).collect()
}

fn render(json: &str, prepare: impl Fn(&TempDir)) -> (std::path::PathBuf, TempDir) {
    let (film, dir) = film(json);
    prepare(&dir);
    let options = RenderOptions { encoder: "lossless".into(), scale: 1, jobs: None, threads: None, chunk: Some(14), cache: None };
    let out = dir.join("out.mp4");
    render::render(&film, dir.path(), &out, &options).unwrap();
    (out, dir)
}

#[test]
fn two_videos_over_each_other_at_their_own_times() {
    let nodes = json!([
        {"kind": "video", "src": "a.mp4", "at": 0.0, "seconds": 1.0, "size": [320, 180], "w": 320, "h": 180},
        {"kind": "video", "src": "b.mp4", "at": 0.5, "seconds": 0.5, "size": [160, 90], "x": 160, "y": 0, "w": 160, "h": 90, "base": {"opacity": 0.5}},
    ]);
    let (out, _dir) = render(&movie(40, nodes), |dir| {
        ramp(dir, "a.mp4", (320, 180), 30);
        ramp(dir, "b.mp4", (160, 90), 15);
    });
    let (alone, both) = (lumas(&out, 80, 150), lumas(&out, 240, 40));
    for n in 0..40 {
        let a = 40.0 + n as f64 * 3.0;
        let b = 40.0 + (n as f64 - 15.0) * 3.0;
        let (want, mixed) = match n {
            0..15 => (a, a),
            15..30 => (a, (a + b) / 2.0),
            // After both have ended the picture is black.
            _ => (16.0, 16.0),
        };
        assert!((f64::from(alone[n]) - want).abs() <= 1.5, "frame {n}: {} alone, wanted {want}", alone[n]);
        assert!((f64::from(both[n]) - mixed).abs() <= 2.0, "frame {n}: {} over each other, wanted {mixed}", both[n]);
    }
}

#[test]
fn turned_and_see_through() {
    let nodes = json!([
        {"kind": "rect", "w": 320, "h": 180, "fill": "#0000ff"},
        {"kind": "video", "src": "cut.mkv", "at": 0.0, "seconds": 0.5, "size": [100, 60], "x": 100, "y": 60, "w": 100, "h": 60,
         "origin": [150, 90], "base": {"rotation": 90}},
    ]);
    let (film, dir) = film(&movie(15, nodes));
    // Red with a hole in the left half.
    let graph = "color=red:s=100x60:r=30:d=0.5,format=bgra,geq=r=255:g=0:b=0:a='if(lt(X,50),0,255)'";
    ffmpeg(&["-f", "lavfi", "-i", graph, "-c:v", "ffv1", "-pix_fmt", "bgra", dir.join("cut.mkv").to_str().unwrap()]);
    let png = dir.join("out.png");
    render::still(&film, dir.path(), 0.2, &png).unwrap();
    let near = |x, y, want: [u8; 3]| {
        let got = pixel(&png, x, y);
        assert!(got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 6), "{x},{y}: {got:?}, wanted {want:?}");
    };
    // Turned by 90 degrees the box is 60 wide and 100 high, and its right half points down.
    near(150, 60, [0, 0, 255]);
    near(150, 120, [255, 0, 0]);
    near(105, 90, [0, 0, 255]);
}

#[test]
fn a_video_that_does_not_fit_is_refused() {
    for (change, want) in
        [(json!({"size": [320, 90]}), "declares"), (json!({"seconds": 2.0}), "are shown"), (json!({"src": "no.mp4"}), "no.mp4")]
    {
        let mut node = json!({"kind": "video", "src": "a.mp4", "at": 0.0, "seconds": 0.5, "size": [320, 180], "w": 320, "h": 180});
        node.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        let (film, dir) = film(&movie(30, json!([{"kind": "group", "children": [node]}])));
        ramp(&dir, "a.mp4", (320, 180), 15);
        let found = render::validate(&film, dir.path());
        assert!(found.len() == 1 && found[0].contains(want), "{found:?}");
    }
}
