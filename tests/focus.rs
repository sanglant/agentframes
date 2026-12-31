//! A crop that follows something, and pictures that are held still, measured in the pictures that come out.
mod common;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;

use agentframes::project::check::{Finding, Severity};
use agentframes::project::film::{self, Export};
use agentframes::project::{review, variant, Project};
use agentframes::video;
use common::{ffmpeg, TempDir};
use serde_json::{json, Value};

const W: usize = 640;
const H: usize = 360;
/// The thing is a square of this many pixels.
const SIDE: f64 = 110.0;
/// From the red mark in its middle up to the blue one.
const APART: f64 = 32.0;
/// Where the green mark of the background would be without the shaking.
const GREEN: (f64, f64) = (90.0, 60.0);

// ---------- What is filmed

/// A picture in colour whose points can be asked for between its pixels.
struct Canvas {
    w: usize,
    h: usize,
    rgb: Vec<[f32; 3]>,
}

impl Canvas {
    /// Soft spots of grey in two sizes, always the same for a seed.
    fn textured(w: usize, h: usize, seed: u32) -> Canvas {
        let spot = |x: usize, y: usize, kind: u32| {
            let mut n = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77) ^ seed.wrapping_mul(77 + kind);
            n = (n ^ (n >> 15)).wrapping_mul(0x2c1b_3c6d);
            n = (n ^ (n >> 12)).wrapping_mul(0x297a_2d39);
            ((n ^ (n >> 15)) & 0xffff) as f64 / 65535.0
        };
        let soft = |x: usize, y: usize, cell: usize, kind: u32| {
            let ease = |i: usize| (1.0 - ((i % cell) as f64 / cell as f64 * std::f64::consts::PI).cos()) / 2.0;
            let (cx, cy, u, v) = (x / cell, y / cell, ease(x), ease(y));
            let row = |cy: usize| spot(cx, cy, kind) * (1.0 - u) + spot(cx + 1, cy, kind) * u;
            row(cy) * (1.0 - v) + row(cy + 1) * v
        };
        let light = |i: usize| (30.0 + 110.0 * soft(i % w, i / w, 26, 1) + 80.0 * soft(i % w, i / w, 9, 2)) as f32;
        Canvas { w, h, rgb: (0..w * h).map(|i| [light(i); 3]).collect() }
    }

    fn disc(mut self, (x, y): (f64, f64), radius: f64, color: [f32; 3]) -> Canvas {
        for i in 0..self.w * self.h {
            let far = ((i % self.w) as f64 - x).hypot((i / self.w) as f64 - y);
            let share = (radius + 0.5 - far).clamp(0.0, 1.0) as f32;
            self.rgb[i] = std::array::from_fn(|c| self.rgb[i][c] * (1.0 - share) + color[c] * share);
        }
        self
    }

    fn at(&self, x: f64, y: f64) -> Option<[f32; 3]> {
        let (left, top) = (x.floor(), y.floor());
        if left < 0.0 || top < 0.0 || left as usize + 1 >= self.w || top as usize + 1 >= self.h {
            return None;
        }
        let (u, v, i) = ((x - left) as f32, (y - top) as f32, top as usize * self.w + left as usize);
        let of = |c: usize| {
            let row = |i: usize| self.rgb[i][c] * (1.0 - u) + self.rgb[i + 1][c] * u;
            row(i) * (1.0 - v) + row(i + self.w) * v
        };
        Some([of(0), of(1), of(2)])
    }
}

/// Where the middle of a thing is, how large it is, and how far it is turned, in radians and clockwise.
#[derive(Clone, Copy)]
struct Pose {
    x: f64,
    y: f64,
    size: f64,
    turn: f64,
}

fn wave(t: f64, seconds: f64) -> f64 {
    (t / seconds * std::f64::consts::TAU).sin()
}

/// How far the shaking camera moves the picture.
fn shake(t: f64) -> (f64, f64) {
    (9.0 * wave(t, 0.48) + 4.0 * wave(t + 0.05, 0.21), 6.0 * wave(t + 0.1, 0.37) + 3.0 * wave(t, 0.19))
}

/// The thing walks through the picture, comes nearer and leans a little.
fn walk(t: f64) -> Pose {
    let (x, y) = shake(t);
    Pose {
        x: 320.0 + 70.0 * wave(t, 5.0) + x,
        y: 180.0 + 30.0 * wave(t, 2.9) + y,
        size: 1.0 + 0.15 * wave(t, 3.3),
        turn: 0.14 * wave(t, 4.0),
    }
}

/// Films a background that shakes, with things before it, at 30 frames a second.
fn record(file: &Path, seconds: f64, back: &Canvas, things: &[(&Canvas, &(dyn Fn(f64) -> Pose + Sync))]) {
    let size = format!("{W}x{H}");
    let mut child = Command::new("ffmpeg")
        .args(["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", &size, "-r", "30", "-i", "-"])
        .args(["-vf", "scale=out_color_matrix=bt709:flags=accurate_rnd+full_chroma_int,format=yuv420p", "-c:v", "libx264"])
        .args(["-preset", "veryfast", "-crf", "12", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"])
        .arg(file)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    let picture = |n: usize| {
        let t = n as f64 / 30.0;
        let (dx, dy) = shake(t);
        let poses: Vec<(&Canvas, Pose, (f64, f64))> =
            things.iter().map(|(canvas, pose)| (*canvas, pose(t), pose(t).turn.sin_cos())).collect();
        let mut frame = Vec::with_capacity(W * H * 3);
        for i in 0..W * H {
            let (x, y) = ((i % W) as f64, (i / W) as f64);
            let thing = poses.iter().find_map(|(canvas, pose, (sin, cos))| {
                let (u, v) = ((x - pose.x) / pose.size, (y - pose.y) / pose.size);
                let half = ((canvas.w - 1) as f64 / 2.0, (canvas.h - 1) as f64 / 2.0);
                canvas.at(u * cos + v * sin + half.0, v * cos - u * sin + half.1)
            });
            let color = thing.or_else(|| back.at(x - dx + 40.0, y - dy + 40.0)).unwrap();
            frame.extend(color.map(|part| part.round() as u8));
        }
        frame
    };
    // Every test waits for it, so all cores work on it.
    for some in (0..(seconds * 30.0).round() as usize).collect::<Vec<_>>().chunks(4) {
        std::thread::scope(|scope| {
            let made: Vec<_> = some.iter().map(|n| scope.spawn(|| picture(*n))).collect();
            made.into_iter().for_each(|frame| pipe.write_all(&frame.join().unwrap()).unwrap());
        });
    }
    drop(pipe);
    assert!(child.wait().unwrap().success());
}

fn background() -> Canvas {
    Canvas::textured(W + 80, H + 80, 5).disc((GREEN.0 + 40.0, GREEN.1 + 40.0), 11.0, [10.0, 220.0, 10.0])
}

/// A thing with a red mark in its middle and a blue one above, before a background with a green one. Four seconds, made once.
fn walking(dir: &TempDir) {
    static MADE: LazyLock<PathBuf> = LazyLock::new(|| {
        let side = SIDE as usize;
        let middle = (SIDE - 1.0) / 2.0;
        let thing = Canvas::textured(side, side, 9).disc((middle, middle), 11.0, [230.0, 10.0, 10.0]).disc(
            (middle, middle - APART),
            9.0,
            [10.0, 10.0, 230.0],
        );
        // Nothing ends a static, so a folder for temporary files would stay behind.
        let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join("focus-walking.mp4");
        record(&file, 4.0, &background(), &[(&thing, &walk)]);
        file
    });
    std::fs::copy(&*MADE, dir.join("walking.mp4")).unwrap();
}

/// The box around the thing at a second, in shares of the picture.
fn around(t: f64) -> Value {
    let pose = walk(t);
    let side = SIDE * pose.size;
    let shares = [(pose.x + 0.5 - side / 2.0) / W as f64, (pose.y + 0.5 - side / 2.0) / H as f64, side / W as f64, side / H as f64];
    json!({ "box": shares, "at": t })
}

// ---------- The film

/// One scene with these elements and clips in a format of this size.
fn project(dir: &TempDir, (w, h): (usize, usize), seconds: f64, elements: Value, clips: Value) -> Project {
    let script = json!({
        "fps": 30, "languages": ["en"], "outputs": ["en-main"], "formats": [{ "name": "main", "w": w, "h": h }],
        "scenes": [{ "id": "a", "layout": "main", "length": seconds, "clips": clips }],
    });
    let template = json!({ "tokens": {}, "layouts": { "main": { "formats": ["main"], "elements": elements } } });
    Project { dir: dir.path().into(), script, template }
}

/// An element that fills the width of the film, with more properties.
fn filled(id: &str, kind: &str, y: usize, more: Value) -> Value {
    let mut element = json!({ "id": id, "kind": kind, "x": 0, "y": y, "w": W, "h": H });
    element.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    element
}

/// A film with one video that fills it.
fn one_video(dir: &TempDir, seconds: f64, more: Value) -> Project {
    let mut own = json!({ "src": "walking.mp4", "to": seconds });
    own.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    project(dir, (W, H), seconds, json!([filled("v", "video", 0, own)]), json!([]))
}

struct Picture {
    w: usize,
    rgb: Vec<u8>,
}

/// The film, decoded, and what was found on the way.
fn export(p: &Project) -> (Vec<Picture>, Vec<Finding>) {
    let output = variant::outputs(&p.script).unwrap().remove(0);
    let format = &p.script["formats"][0];
    let (w, h) = (format["w"].as_u64().unwrap() as usize, format["h"].as_u64().unwrap() as usize);
    let out = p.dir.join("out.mp4");
    let how = Export { encoder: "lossless".into(), ..Default::default() };
    let (_, found) = film::export(p, &output, &out, &how, &|_| ()).unwrap();
    // The colours lie where the engine puts them, whatever this ffmpeg takes a file for.
    let filter = format!("scale=flags=neighbor+accurate_rnd+full_chroma_int{},format=rgb24", video::middle("in", "yuv420p"));
    let raw = ffmpeg(&["-i", out.to_str().unwrap(), "-vf", &filter, "-f", "rawvideo", "-"]);
    (raw.chunks_exact(w * h * 3).map(|rgb| Picture { w, rgb: rgb.to_vec() }).collect(), found)
}

const RED: usize = 0;
const GREEN_ONE: usize = 1;
const BLUE: usize = 2;

impl Picture {
    fn read(file: &Path, w: usize) -> Picture {
        Picture { w, rgb: ffmpeg(&["-i", file.to_str().unwrap(), "-pix_fmt", "rgb24", "-f", "rawvideo", "-"]) }
    }

    /// The middle of the mark of a colour in some rows, counted from the first of them, and how many pixels it has.
    #[track_caller]
    fn mark(&self, color: usize, rows: std::ops::Range<usize>) -> (f64, f64, f64) {
        let much = |p: &[u8]| f64::from(p[color]) - f64::from(p[(color + 1) % 3].max(p[(color + 2) % 3]));
        let own = &self.rgb[rows.start * self.w * 3..rows.end * self.w * 3];
        // While it comes in, it is weaker.
        let least = own.chunks_exact(3).map(much).fold(0.0, f64::max) * 0.5;
        assert!(least > 15.0, "the mark {color} is not in the picture");
        let (mut sum, mut x, mut y) = (0.0, 0.0, 0.0);
        for (i, p) in own.chunks_exact(3).enumerate().filter(|(_, p)| much(p) > least) {
            let share = (much(p) - least).min(least);
            (sum, x, y) = (sum + share, x + share * (i % self.w) as f64, y + share * (i / self.w) as f64);
        }
        (x / sum + 0.5, y / sum + 0.5, sum / least)
    }

    fn light(&self, x: usize, y: usize) -> f64 {
        f64::from(self.rgb[(y * self.w + x) * 3 + 1])
    }
}

fn spread(values: impl Iterator<Item = f64>) -> f64 {
    let (least, most) = values.fold((f64::MAX, f64::MIN), |(a, b), n| (a.min(n), b.max(n)));
    most - least
}

/// The red mark stays at a place, and the blue one above it, equally far: one place, one size, and upright.
#[track_caller]
fn is_locked(pictures: &[Picture], first_row: usize, place: (f64, f64)) {
    let marks: Vec<_> = pictures
        .iter()
        .map(|picture| (picture.mark(RED, first_row..first_row + H), picture.mark(BLUE, first_row..first_row + H)))
        .collect();
    for (n, (red, _)) in marks.iter().enumerate() {
        let off = (red.0 - place.0 * W as f64).hypot(red.1 - place.1 * H as f64);
        assert!(off < 1.5, "frame {n}: the thing is at {:.1}, {:.1}, {off:.2} pixels off", red.0, red.1);
    }
    let apart = |red: &(f64, f64, f64), blue: &(f64, f64, f64)| (red.0 - blue.0, red.1 - blue.1);
    let lean = marks.iter().map(|(red, blue)| apart(red, blue)).map(|(x, y)| x.atan2(y).to_degrees());
    assert!(lean.clone().all(|lean| lean.abs() < 1.5), "it is upright: {:?}", lean.fold(0.0, |most: f64, lean| most.max(lean.abs())));
    let sizes: Vec<f64> = marks.iter().map(|(red, blue)| apart(red, blue)).map(|(x, y)| x.hypot(y)).collect();
    let mean = sizes.iter().sum::<f64>() / sizes.len() as f64;
    assert!(spread(sizes.iter().copied()) < 0.05 * mean, "it has one size: {} of {mean}", spread(sizes.iter().copied()));
}

// ---------- The tests

#[test]
fn a_thing_stays_in_its_place() {
    let dir = TempDir::new();
    walking(&dir);
    // Above a clip that begins between two frames, below a video with a place and a size of its own.
    let clip = json!([{ "id": "c", "slot": "screen", "src": "walking.mp4", "in": 0.37, "focus": { "on": around(2.0), "hold": "lock" } }]);
    let focus = json!({ "on": around(2.0), "hold": "lock", "size": 0.55, "place": [0.55, 0.6] });
    let elements =
        json!([filled("screen", "clip", 0, json!({})), filled("v", "video", H, json!({ "src": "walking.mp4", "to": 3, "focus": focus }))]);
    let mut p = project(&dir, (W, 2 * H), 3.0, elements, clip);
    // Not the rate of the recording.
    p.script["fps"] = json!(25);
    let (pictures, found) = export(&p);
    assert_eq!((pictures.len(), found), (75, vec![]));
    is_locked(&pictures, 0, (0.5, 0.5));
    is_locked(&pictures, H, (0.55, 0.6));
    let (red, blue) = (pictures[40].mark(RED, H..2 * H), pictures[40].mark(BLUE, H..2 * H));
    let wanted = APART * 0.55 * H as f64 / SIDE;
    assert!((red.1 - blue.1 - wanted).abs() < 0.05 * wanted, "it is as large as wanted: {} of {wanted}", red.1 - blue.1);
}

#[test]
fn a_shaking_picture_is_held_still() {
    let dir = TempDir::new();
    walking(&dir);
    let elements = json!([
        filled("screen", "clip", 0, json!({})),
        filled("v", "video", H, json!({ "src": "walking.mp4", "to": 3, "stabilize": true }))
    ]);
    let clip = json!([{ "id": "c", "slot": "screen", "src": "walking.mp4", "in": 0.5, "stabilize": "lock" }]);
    let (pictures, found) = export(&project(&dir, (W, 2 * H), 3.0, elements, clip));
    assert_eq!((pictures.len(), found), (90, vec![]));
    let moves = |first_row: usize| {
        let marks: Vec<_> = pictures.iter().map(|picture| picture.mark(GREEN_ONE, first_row..first_row + H)).collect();
        (spread(marks.iter().map(|mark| mark.0)), spread(marks.iter().map(|mark| mark.1)))
    };
    let ((x, y), (calm_x, calm_y)) = (moves(0), moves(H));
    // In the recording it moves by 25 and 17 pixels.
    assert!(x < 1.5 && y < 1.5, "as on a tripod: {x:.2} {y:.2}");
    assert!(calm_x < 6.0 && calm_y < 5.0, "calmer: {calm_x:.2} {calm_y:.2}");
}

#[test]
fn it_goes_to_a_place_and_back() {
    let dir = TempDir::new();
    walking(&dir);
    let focus = json!({ "on": { "box": [0.05, 0.05, 0.25, 0.25] }, "from": 1, "to": 2.5, "glide": 0.5 });
    let (pictures, found) = export(&one_video(&dir, 3.4, json!({ "focus": focus })));
    assert_eq!(found, []);
    // The place fills 0.8 of the height, so 112.5 rows and 200 columns show around its middle.
    let marks: Vec<_> = pictures.iter().map(|picture| picture.mark(GREEN_ONE, 0..H)).collect();
    for (n, mark) in marks.iter().enumerate() {
        let (dx, dy) = shake(n as f64 / 30.0);
        let (x, y) = (GREEN.0 + dx + 0.5, GREEN.1 + dy + 0.5);
        let (x, y) = match n {
            0..=30 | 90.. => (x, y),
            45..=75 => ((x - 12.0) * 3.2, (y - 6.75) * 3.2),
            _ => continue,
        };
        assert!((mark.0 - x).hypot(mark.1 - y) < 1.5, "frame {n}: {mark:?} instead of {x}, {y}");
    }
    let jump = marks.windows(2).map(|two| (two[1].2 / two[0].2).ln().abs()).fold(0.0, f64::max);
    assert!(jump < 0.4, "it glides there: {jump}");
}

#[test]
fn beyond_the_edge_it_is_mirrored() {
    let dir = TempDir::new();
    walking(&dir);
    let focus = json!({ "on": around(0.0), "hold": "lock", "size": 0.36, "place": [0.5, 0.7], "level": false, "edges": "mirror" });
    let (pictures, found) = export(&one_video(&dir, 3.0, json!({ "focus": focus })));
    assert_eq!(found, []);
    let mut compared = 0;
    for (n, picture) in pictures.iter().enumerate() {
        let (red, blue, pose) = (picture.mark(RED, 0..H), picture.mark(BLUE, 0..H), walk(n as f64 / 30.0));
        assert!((red.0 - 320.0).hypot(red.1 - 252.0) < 1.5, "frame {n}: {red:?}");
        // One size, and not upright.
        let (dx, dy) = (red.0 - blue.0, red.1 - blue.1);
        let wanted = APART * 0.36 * H as f64 / SIDE;
        let lean = -dx.atan2(dy) - pose.turn;
        assert!((dx.hypot(dy) - wanted).abs() < 0.05 * wanted && lean.abs() < 0.05, "frame {n}: {} of {wanted}, {lean}", dx.hypot(dy));
        // Above the upper edge of the recording the rows are those below it.
        let edge = 252.0 - (pose.y + 0.5) * 0.36 * H as f64 / (SIDE * pose.size);
        if edge < 20.0 {
            continue;
        }
        let differ = |edge: f64| {
            let pairs = (0..W).step_by(3).flat_map(|x| (4..14).map(move |d| (x, d as f64)));
            let off = pairs.map(|(x, d)| (picture.light(x, (edge - d) as usize) - picture.light(x, (edge + d) as usize)).abs());
            off.sum::<f64>() / (W.div_ceil(3) * 10) as f64
        };
        assert!(differ(edge) < 0.5 * differ(edge + 12.0), "frame {n}: {} and {}", differ(edge), differ(edge + 12.0));
        compared += 1;
    }
    assert!(compared > 45, "{compared}");
}

/// A transition cuts a scene into two engine scenes, and lets the clip before go on under the new one.
#[test]
fn parts_of_a_clip_go_on_without_a_jump() {
    let dir = TempDir::new();
    walking(&dir);
    let follow = json!({ "on": around(1.0), "size": 0.45 });
    let clip = |own: Value| {
        let mut clip = json!({ "id": "c", "slot": "screen", "src": "walking.mp4", "stabilize": true });
        clip.as_object_mut().unwrap().extend(own.as_object().unwrap().clone());
        json!([clip])
    };
    let second = clip(json!({ "in": 0.8, "focus": follow }));
    let mut p = project(&dir, (W, H), 1.5, json!([filled("screen", "clip", 0, json!({}))]), second);
    let marks = |pictures: &[Picture]| pictures.iter().map(|picture| picture.mark(RED, 0..H)).collect::<Vec<_>>();
    let alone = marks(&export(&p).0);

    let transition = json!({ "kind": "crossfade", "length": 0.5, "ease": "none" });
    p.template["layouts"]["black"] = json!({ "formats": ["main"], "elements": [filled("back", "rect", 0, json!({ "fill": "#000000" }))] });
    let last = p.script["scenes"][0].clone();
    p.script["scenes"] = json!([
        { "id": "first", "layout": "main", "length": 1, "clips": clip(json!({ "in": 0.5, "focus": { "on": around(1.0), "hold": "lock" } })) },
        { "id": "black", "layout": "black", "length": 1, "transition": transition },
        last
    ]);
    p.script["scenes"][2]["transition"] = transition;
    let (pictures, found) = export(&p);
    assert_eq!((pictures.len(), found), (105, vec![]));
    for (n, mark) in marks(&pictures[..42]).iter().enumerate() {
        assert!((mark.0 - 320.0).hypot(mark.1 - 180.0) < 1.5, "frame {n}: the first clip goes on: {mark:?}");
    }
    for (n, (mark, alone)) in marks(&pictures[63..]).iter().zip(&alone[3..]).enumerate() {
        assert!((mark.0 - alone.0).hypot(mark.1 - alone.1) < 0.4, "frame {}: {mark:?}, and {alone:?} without a transition", n + 3);
    }
}

/// A video over the whole film is drawn anew in every scene.
#[test]
fn a_video_over_two_scenes_goes_on_without_a_jump() {
    let dir = TempDir::new();
    walking(&dir);
    let back = filled("back", "rect", 0, json!({ "fill": "#000000" }));
    let mut p = project(&dir, (W, H), 2.0, json!([back]), json!([]));
    let focus = json!({ "on": around(1.0), "size": 0.45 });
    let video =
        filled("v", "video", 0, json!({ "src": "walking.mp4", "in": 0.5, "from": 0.2, "to": 1.9, "stabilize": true, "focus": focus }));
    p.script["elements"] = json!([video]);
    let marks = |p: &Project| export(p).0[6..57].iter().map(|picture| picture.mark(RED, 0..H)).collect::<Vec<_>>();
    let whole = marks(&p);
    p.script["scenes"] = json!([{ "id": "a", "layout": "main", "length": 1 }, { "id": "b", "layout": "main", "length": 1 }]);
    for (n, (part, whole)) in marks(&p).iter().zip(&whole).enumerate() {
        assert!((part.0 - whole.0).hypot(part.1 - whole.1) < 0.4, "frame {n}: {part:?}, and {whole:?} in one scene");
    }
}

#[test]
fn without_a_face_it_says_so_and_renders() {
    let dir = TempDir::new();
    walking(&dir);
    let elements = json!([filled("screen", "clip", 0, json!({}))]);
    let clip = json!([{ "id": "c", "slot": "screen", "src": "walking.mp4", "focus": "face" }]);
    let p = project(&dir, (W, H), 1.0, elements, clip);
    let told = |found: &[Finding]| -> Vec<(String, String, bool)> {
        found.iter().map(|one| (one.code.into(), one.path.clone(), one.severity == Severity::Warning)).collect()
    };
    let lost = ("focus-lost".to_string(), "script/scenes/a/clips/c".to_string(), true);
    assert_eq!(told(&review::check(&p, &variant::outputs(&p.script).unwrap())), [lost.clone()]);
    let (pictures, found) = export(&p);
    assert!(told(&found).contains(&lost));
    // The middle shows, which here is all of it.
    let (mark, pose) = (pictures[20].mark(RED, 0..H), walk(20.0 / 30.0));
    assert!(pictures.len() == 30 && (mark.0 - pose.x - 0.5).hypot(mark.1 - pose.y - 0.5) < 1.0, "{mark:?}");
}

#[test]
fn a_lost_focus_is_told_once() {
    let dir = TempDir::new();
    walking(&dir);
    let found = export(&one_video(&dir, 0.5, json!({ "focus": "face" }))).1;
    assert_eq!(found.iter().filter(|one| one.code == "focus-lost").count(), 1, "{found:?}");
}

/// The picture that the editor shows, made in another way.
#[test]
fn the_quick_picture_is_the_same() {
    let dir = TempDir::new();
    walking(&dir);
    let p = one_video(&dir, 3.0, json!({ "in": 0.5, "stabilize": true, "focus": { "on": around(1.0), "size": 0.6 } }));
    let output = variant::outputs(&p.script).unwrap().remove(0);
    let (png, jpg) = (dir.join("exact.png"), dir.join("quick.jpg"));
    for time in [0.0, 0.7, 2.9] {
        film::frame(&p, &output, time, &png).unwrap();
        std::fs::write(&jpg, film::quick(&p, &output, time, W, None, false).unwrap()).unwrap();
        let (exact, quick) = (Picture::read(&png, W), Picture::read(&jpg, W));
        let (a, b) = (exact.mark(RED, 0..H), quick.mark(RED, 0..H));
        assert!((a.0 - b.0).hypot(a.1 - b.1) < 0.4, "{time} s: {a:?} and {b:?}");
        let off: f64 = exact.rgb.iter().zip(&quick.rgb).map(|(a, b)| (f64::from(*a) - f64::from(*b)).powi(2)).sum();
        let likeness = 10.0 * (65025.0 / (off / exact.rgb.len() as f64 + 1e-9)).log10();
        assert!(likeness > 40.0, "{time} s: {likeness} dB");
    }
}

#[test]
fn wrong_values_are_told_with_their_place() {
    let dir = TempDir::new();
    walking(&dir);
    let told = |of_clip: Value, of_video: Value| {
        let mut clip = json!({ "id": "c", "slot": "screen", "src": "walking.mp4" });
        clip.as_object_mut().unwrap().extend(of_clip.as_object().unwrap().clone());
        let mut video = json!({ "src": "walking.mp4", "to": 1 });
        video.as_object_mut().unwrap().extend(of_video.as_object().unwrap().clone());
        let elements = json!([filled("screen", "clip", 0, json!({})), filled("v", "video", 0, video)]);
        let p = project(&dir, (W, H), 1.0, elements, json!([clip]));
        let found = review::check(&p, &variant::outputs(&p.script).unwrap());
        found.into_iter().filter(|one| one.severity == Severity::Error).map(|one| (one.path, one.message)).collect::<Vec<_>>()
    };
    assert_eq!(told(json!({}), json!({})), []);
    let (clip, video) = ("script/scenes/a/clips/c", "template/layouts/main/elements/v");
    for wrong in [
        json!({ "focus": "cat" }),
        json!({ "focus": [1.5, 0.5] }),
        json!({ "focus": { "on": "face", "size": 0 } }),
        json!({ "focus": { "on": { "box": [0.9, 0.1, 0.2, 0.2], "at": 1 } } }),
        json!({ "focus": { "on": { "box": [0.1, 0.1, 0.2, 0.2] }, "hold": "lock" } }),
        json!({ "focus": [{ "on": "face", "from": 3, "to": 2 }] }),
        json!({ "focus": { "on": "face", "hold": "tight" } }),
        json!({ "stabilize": 3 }),
        json!({ "stabilize": "much" }),
    ] {
        for (found, place) in [(told(wrong.clone(), json!({})), clip), (told(json!({}), wrong.clone()), video)] {
            assert!(!found.is_empty() && found.iter().all(|(path, _)| path.starts_with(place)), "{wrong}: {found:?}");
        }
    }
}

/// 112 x 112 points of a portrait, a red mark below it, and the same face mirrored and without a mark at another place.
#[test]
fn a_face_is_found_and_followed() {
    let dir = TempDir::new();
    let bgr = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/face.bgr")).unwrap();
    let portrait = |is_mirrored: bool| {
        let point = |i: usize| {
            let (x, y) = (i % 112, (i / 112).min(111));
            let from = (y * 112 + if is_mirrored { 111 - x } else { x }) * 3;
            [bgr[from + 2], bgr[from + 1], bgr[from]].map(f32::from)
        };
        Canvas { w: 112, h: 150, rgb: (0..112 * 150).map(point).collect() }
    };
    let face = portrait(false).disc((55.5, 132.0), 10.0, [230.0, 10.0, 10.0]);
    let other = portrait(true);
    let way =
        |t: f64| Pose { x: 260.0 + 40.0 * wave(t, 4.0) + shake(t).0, y: 170.0 + 25.0 * wave(t, 2.5) + shake(t).1, size: 1.0, turn: 0.0 };
    let still = |t: f64| Pose { x: 540.0 + shake(t).0, y: 190.0 + shake(t).1, size: 0.8, turn: 0.0 };
    record(&dir.join("walking.mp4"), 3.0, &background(), &[(&face, &way), (&other, &still)]);

    // The larger one by itself, and the one that is meant. What is taken as its middle lies in the 112 points at 55, 55, and in
    // the mirrored ones at 57, 55.
    let lock = json!({ "on": "face", "hold": "lock", "size": 0.5, "place": [0.5, 0.4], "level": false });
    let (pictures, found) = export(&one_video(&dir, 3.0, json!({ "focus": lock })));
    assert_eq!(found, []);
    let marks: Vec<_> = pictures.iter().map(|picture| picture.mark(RED, 0..H)).collect();
    let red = marks[10];
    assert!((red.0 - 320.0).abs() < 4.0, "{red:?}");
    // The face is about 109 points high.
    let size = (red.1 - 0.4 * H as f64) / (132.0 - 54.8) * 108.7 / H as f64;
    assert!((size - 0.5).abs() < 0.05, "a face of {size} of the height");
    let (wide, high) = (spread(marks.iter().map(|mark| mark.0)), spread(marks.iter().map(|mark| mark.1)));
    assert!(wide < 2.0 && high < 2.0, "it stays there: {wide:.2} {high:.2}");

    let near = json!({ "on": { "face": [540.0 / 640.0, 0.45], "at": 1 }, "size": 0.6 });
    let (pictures, found) = export(&one_video(&dir, 1.0, json!({ "focus": near })));
    assert_eq!(found, []);
    // Three times 77 columns to the left of the other face there is nothing red.
    let red = pictures.iter().flat_map(|picture| picture.rgb.chunks_exact(3)).filter(|p| p[0] > 180 && p[1] < 60).count();
    assert_eq!(red, 0, "the other face shows");
}
