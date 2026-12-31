//! The same person twice: takes that are drawn by code, joined, and looked at in the finished film.
mod common;

use std::path::Path;
use std::sync::LazyLock;

use agentframes::app;
use agentframes::project::clone::{By, Wish};
use agentframes::project::history::Author;
use agentframes::project::Project;
use common::filmed::{export, project, record, Picture, Rgb};
use common::{ffmpeg, TempDir};
use serde_json::{json, Value};

const W: usize = 960;
const H: usize = 540;
/// 0.3 seconds.
const FRAMES: usize = 9;

/// How a take was filmed: where its camera stands, as the way from its pixels to those of the first one, and its light.
#[derive(Clone, Copy)]
struct Camera {
    x: f64,
    y: f64,
    turn: f64,
    size: f64,
    light: f64,
}

const FIRST: Camera = Camera { x: 0.0, y: 0.0, turn: 0.0, size: 1.0, light: 1.0 };
/// Somebody touched it, and it chose another exposure.
const TOUCHED: Camera = Camera { x: 6.0, y: -4.0, turn: 0.3, size: 1.01, light: 0.86 };

impl Camera {
    /// The place in the first camera's picture that a point of this one shows.
    fn sees(&self, x: f64, y: f64) -> (f64, f64) {
        let (sin, cos) = self.turn.to_radians().sin_cos();
        let (dx, dy) = ((x - W as f64 / 2.0) * self.size, (y - H as f64 / 2.0) * self.size);
        (W as f64 / 2.0 + dx * cos - dy * sin + self.x, H as f64 / 2.0 + dx * sin + dy * cos + self.y)
    }
}

/// A room with a wall, a floor and things on both. `other` is another room.
fn room(x: f64, y: f64, other: f64) -> [f64; 3] {
    let wave = |a: f64, b: f64, c: f64| ((x * a + y * b) * (1.0 + other) + c + other * 5.0).sin();
    let light = 118.0
        + 13.0 * wave(0.031, 0.012, 0.0)
        + 11.0 * wave(0.009, -0.023, 1.0)
        + 9.0 * wave(0.083, 0.061, 2.0)
        + 7.0 * wave(-0.11, 0.15, 0.5);
    let (tile_x, tile_y) = ((x / (90.0 + other * 47.0)).floor(), (y / (70.0 + other * 31.0)).floor());
    let tile = ((tile_x * 12.9898 + tile_y * 78.233 + other).sin() * 43758.5453).fract().abs() * 46.0 - 23.0;
    let floor = if y > 400.0 { -18.0 } else { 0.0 };
    [light + tile + floor + 12.0, light + tile * 0.8 + floor, light + tile * 0.5 - 10.0]
}

static FACE: LazyLock<Vec<u8>> =
    LazyLock::new(|| std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/face.bgr")).unwrap());

/// How much of a point belongs to somebody whose face is at `x`, `y`, and its colour.
fn person((x, y): (f64, f64), (px, py): (f64, f64)) -> Option<[f64; 3]> {
    let (dx, dy) = (px - x, py - y);
    let (fx, fy) = (dx / 78.0 + 0.5, dy / 90.0 + 0.5);
    if (dx / 36.0).powi(2) + (dy / 44.0).powi(2) < 1.0 {
        let i = ((fy * 111.0) as usize * 112 + (fx * 111.0) as usize) * 3;
        return Some([2, 1, 0].map(|c| f64::from(FACE[i + c])));
    }
    let neck = dx.abs() < 15.0 && (30.0..60.0).contains(&dy);
    let wide = 22.0 + ((dy - 48.0) / 14.0).clamp(0.0, 1.0) * 44.0;
    let trunk = (48.0..210.0).contains(&dy) && dx.abs() < wide;
    let legs = (210.0..420.0).contains(&dy) && (8.0..52.0).contains(&dx.abs());
    let shade = 10.0 * (dx * 0.13).sin();
    match (neck, trunk, legs) {
        (true, ..) => Some([196.0, 150.0, 128.0]),
        (_, true, _) => Some([COAT[0] as f64 + shade, COAT[1] as f64 + shade, COAT[2] as f64 + shade]),
        (.., true) => Some([40.0 + shade, 42.0 + shade, 50.0 + shade]),
        _ => None,
    }
}

const COAT: Rgb = [150, 34, 46];

/// Films somebody at this place, given in the picture of the first camera, who sways a little.
fn film(file: &Path, camera: Camera, other: f64, place: impl Fn(usize) -> Option<(f64, f64)>) {
    film_in(file, camera, other, [1.0; 3], |_| 1.0, place);
}

/// The same, in light of another colour that changes with every frame.
fn film_in(
    file: &Path,
    camera: Camera,
    other: f64,
    shade: [f64; 3],
    light: impl Fn(usize) -> f64,
    place: impl Fn(usize) -> Option<(f64, f64)>,
) {
    let empty: Vec<[f64; 3]> = (0..W * H)
        .map(|i| {
            let (x, y) = camera.sees((i % W) as f64 + 0.5, (i / W) as f64 + 0.5);
            room(x, y, other)
        })
        .collect();
    record(file, FRAMES, None, |n| {
        let (at, light) = (place(n), camera.light * light(n));
        let point = |i: usize| {
            let p = camera.sees((i % W) as f64 + 0.5, (i / W) as f64 + 0.5);
            let color = at.and_then(|at| person(at, p)).unwrap_or(empty[i]);
            [0, 1, 2].map(|c| (color[c] * light * shade[c]).round().clamp(0.0, 255.0) as u8)
        };
        Picture { w: W, h: H, rgb: (0..W * H).flat_map(point).collect() }
    });
}

fn standing(x: f64) -> impl Fn(usize) -> Option<(f64, f64)> {
    move |n| Some((x + 3.0 * (n as f64 / 5.0).sin(), 130.0))
}

/// A scene with the first take in a slot that fills the film.
fn scene(dir: &TempDir) {
    let whole = json!([{ "id": "screen", "kind": "clip", "x": 0, "y": 0, "w": W, "h": H }]);
    let clips = json!([{ "id": "first", "slot": "screen", "src": "one.mp4" }]);
    common::write(
        &project(dir, (W, H), whole, json!({ "scenes": [{ "id": "a", "layout": "main", "length": 0.3, "clips": clips }] })),
        dir.path(),
    );
}

fn clone(dir: &TempDir, src: &str, by: By) -> Value {
    let wish = Wish { scene: "a", video: "first", src: Some(src), from: None, by, output: None };
    app::clone(dir.path(), &wish, Author::Agent).unwrap()
}

fn pictures(dir: &TempDir) -> Vec<Picture> {
    let (pictures, found) = export(&Project::open(dir.path()).unwrap());
    assert_eq!((pictures.len(), found), (FRAMES, vec![]));
    if let Some(keep) = std::env::var_os("KEEP_PICTURES") {
        let name = std::thread::current().name().unwrap_or("test").replace(':', "-");
        pictures[FRAMES / 2].save(&Path::new(&keep).join(format!("{name}.png")));
    }
    pictures
}

/// The mean difference to what should be there, over points of a part of the picture.
fn off(picture: &Picture, area: [usize; 4], wanted: impl Fn(f64, f64) -> [f64; 3]) -> f64 {
    let [x, y, w, h] = area;
    let mut sum = 0.0;
    for (x, y) in (y..y + h).flat_map(|y| (x..x + w).map(move |x| (x, y))) {
        let (seen, wanted) = (picture.pixel(x, y), wanted(x as f64 + 0.5, y as f64 + 0.5));
        sum += (0..3).map(|c| (f64::from(seen[c]) - wanted[c]).abs()).sum::<f64>() / 3.0;
    }
    sum / (w * h) as f64
}

/// Whoever stands there is seen from head to foot.
#[track_caller]
fn is_whole(picture: &Picture, (x, y): (f64, f64)) {
    let shown = |dx: f64, dy: f64| picture.pixel((x + dx) as usize, (y + dy) as usize);
    let of = |p: (f64, f64)| person((x, y), p).unwrap();
    for (dx, dy) in [
        (0.0, 0.0),
        (-24.0, 0.0),
        (24.0, 0.0),
        (0.0, 30.0),
        (-58.0, 100.0),
        (58.0, 100.0),
        (0.0, 180.0),
        (-46.0, 300.0),
        (46.0, 300.0),
        (30.0, 395.0),
    ] {
        let (seen, wanted) = (shown(dx, dy), of((x + dx, y + dy)));
        // A hand's breadth of the light may differ, but not a wall for a coat.
        let far = (0..3).map(|c| (f64::from(seen[c]) - wanted[c]).abs()).fold(0.0, f64::max);
        assert!(far < 48.0, "{seen:?} instead of {wanted:?} at {dx}, {dy} of the person at {x}");
    }
}

#[test]
fn a_second_take_is_joined_without_a_seam() {
    let dir = TempDir::new();
    film(&dir.join("one.mp4"), FIRST, 0.0, standing(230.0));
    film(&dir.join("two.mp4"), TOUCHED, 0.0, standing(720.0));
    film(&dir.join("three.mp4"), Camera { x: -3.0, light: 1.08, ..FIRST }, 0.0, standing(470.0));
    scene(&dir);
    let before = std::fs::read(dir.join("script.json")).unwrap();
    let told = clone(&dir, "two.mp4", By::Auto);
    assert_eq!((&told["written"], &told["clone"]["by"]), (&json!(true), &json!("line")), "{told:#}");
    let first = told;
    let own = &first["clone"];
    assert!((own["shift"]["rotation"].as_f64().unwrap() - 0.3).abs() < 0.02, "{own:#}");
    assert!((own["shift"]["scale"].as_f64().unwrap() - 1.01).abs() < 0.0008, "{own:#}");
    assert!((own["shift"]["x"].as_f64().unwrap() - 6.0).abs() < 0.3 && (own["shift"]["y"].as_f64().unwrap() + 4.0).abs() < 0.3, "{own:#}");
    let light = |key: &str| own["light"][key].as_f64().unwrap();
    assert!(light("difference") > 10.0 && light("left") < 2.0, "{own:#}");

    let mask = app::get(dir.path(), Some("script/scenes/a/elements/first-take-2/mask")).unwrap()["value"].clone();
    let seam = (mask["x"].as_f64().unwrap() * W as f64) as usize;
    let n = FRAMES / 2;
    let sway = 3.0 * (n as f64 / 5.0).sin();
    let picture = &pictures(&dir)[n];
    is_whole(picture, (230.0 + sway, 130.0));
    is_whole(picture, (720.0 + sway, 130.0));
    // The wall goes on over the seam, and on both sides of it.
    for area in [[340, 20, 60, 480], [seam - 30, 20, 60, 480], [560, 20, 60, 480], [840, 20, 100, 480]] {
        let off = off(picture, area, |x, y| room(x, y, 0.0));
        assert!(off < 5.0, "{off} levels off at {area:?}");
    }

    // One more between the two, by the clone and not by the clip.
    let wish = Wish { scene: "a", video: "first-take-2", src: Some("three.mp4"), from: Some(0.0), by: By::Auto, output: None };
    let told = app::clone(dir.path(), &wish, Author::Agent).unwrap();
    assert_eq!((&told["clone"]["id"], &told["clone"]["take"]), (&json!("first-take-3"), &json!(3)), "{told:#}");
    let picture = &pictures(&dir)[n];
    for x in [230.0, 470.0, 720.0] {
        is_whole(picture, (x + sway, 130.0));
    }
    let off = off(picture, [840, 20, 100, 480], |x, y| room(x, y, 0.0));
    assert!(off < 5.0, "{off} levels off");

    // Each of them is one change.
    for told in [&told, &first] {
        app::undo(dir.path(), told["seq"].as_u64().unwrap(), Author::Agent).unwrap();
    }
    let read = |text: &[u8]| serde_json::from_slice::<Value>(text).unwrap();
    assert_eq!(read(&std::fs::read(dir.join("script.json")).unwrap()), read(&before));
}

/// A cloud comes in the first take, goes in the second one, and the camera took the wall for greener.
#[test]
fn light_that_changes_is_followed() {
    let dir = TempDir::new();
    let first = |n: usize| 1.0 - 0.006 * n as f64;
    film_in(&dir.join("one.mp4"), FIRST, 0.0, [1.0; 3], first, standing(230.0));
    film_in(&dir.join("two.mp4"), FIRST, 0.0, [0.96, 1.0, 0.93], |n| 0.86 + 0.006 * n as f64, standing(720.0));
    scene(&dir);
    let told = clone(&dir, "two.mp4", By::Auto);
    let light = &told["clone"]["light"];
    assert!(light["corrected"] == true && light["changes"] == true && light["left"].as_f64().unwrap() < 2.0, "{told:#}");
    for (n, picture) in pictures(&dir).iter().enumerate() {
        // Each colour by itself: a wall that is greener on one side is seen at once.
        for (c, name) in ["red", "green", "blue"].iter().enumerate() {
            let mean = |x: usize| {
                let points = (20..380).flat_map(|y| (x..x + 60).map(move |x| (x, y)));
                let off =
                    |(x, y): (usize, usize)| f64::from(picture.pixel(x, y)[c]) - room(x as f64 + 0.5, y as f64 + 0.5, 0.0)[c] * first(n);
                points.map(off).sum::<f64>() / (360.0 * 60.0)
            };
            let step = mean(560) - mean(330);
            assert!(step.abs() < 3.0, "{step} levels of {name} from one side of the seam to the other in frame {n}");
        }
    }
}

/// The first goes away to the left, and the second comes to where the first one was. Nobody is cut out, so shadows and legs stay.
#[test]
fn a_seam_goes_along_with_people_whose_ways_cross() {
    let dir = TempDir::new();
    let (first, second) = (|n: usize| 520.0 - 45.0 * n.min(8) as f64, |n: usize| 900.0 - 42.0 * n as f64);
    film(&dir.join("one.mp4"), FIRST, 0.0, move |n| Some((first(n), 130.0)));
    film(&dir.join("two.mp4"), Camera { x: 3.0, ..FIRST }, 0.0, move |n| Some((second(n), 130.0)));
    scene(&dir);
    let told = clone(&dir, "two.mp4", By::Auto);
    assert_eq!((&told["clone"]["by"], &told["clone"]["seam"]["moves"]), (&json!("line"), &json!(true)), "{told:#}");
    for (n, picture) in pictures(&dir).iter().enumerate().step_by(2) {
        is_whole(picture, (first(n), 130.0));
        is_whole(picture, (second(n), 130.0));
    }

    // Somebody between a wall and them is judged by where the seam is at that moment.
    film(&dir.join("three.mp4"), FIRST, 0.0, move |_| Some((890.0, 130.0)));
    let wish = Wish { scene: "a", video: "first", src: Some("three.mp4"), from: None, by: By::Auto, output: None };
    let told = app::clone(dir.path(), &wish, Author::Agent).unwrap();
    assert_eq!(told["clone"]["take"], json!(3), "{told:#}");
    let last = &pictures(&dir)[FRAMES - 1];
    for x in [first(FRAMES - 1), second(FRAMES - 1), 890.0] {
        is_whole(last, (x, 130.0));
    }
}

/// A box that is smaller than the film: what reaches beyond it is told, and so is the edge at which somebody is missing a strip.
#[test]
fn edges_are_told_for_every_format() {
    let dir = TempDir::new();
    film(&dir.join("one.mp4"), FIRST, 0.0, standing(230.0));
    film(&dir.join("two.mp4"), Camera { x: -9.0, y: 7.0, ..FIRST }, 0.0, standing(930.0));
    let slot = json!([{ "id": "screen", "kind": "clip", "x": 0, "y": { "wide": 0, "tall": 200 }, "w": "fill", "h": 540 }]);
    let clips = json!([{ "id": "first", "slot": "screen", "src": "one.mp4", "focus": { "wide": [0.5, 0.5], "tall": [0.85, 0.5] } }]);
    let formats = json!([{ "name": "wide", "w": 960, "h": 540 }, { "name": "tall", "w": 540, "h": 960 }]);
    let scenes = json!([{ "id": "a", "layout": "main", "length": 0.3, "clips": clips }]);
    let mut p = project(&dir, (W, H), slot, json!({ "formats": formats, "outputs": ["en-wide", "en-tall"], "scenes": scenes }));
    p.template["layouts"]["main"]["formats"] = json!(["wide", "tall"]);
    common::write(&p, dir.path());
    let told = clone(&dir, "two.mp4", By::Auto);
    let notices = told["notices"].to_string();
    for words in [
        "in the format \\\"wide\\\" the person reaches the right edge",
        "in the format \\\"tall\\\" the second take reaches up to 7 pixels beyond",
    ] {
        assert!(notices.contains(words), "{words}: {told:#}");
    }
}

#[test]
fn people_who_cross_are_cut_out() {
    let dir = TempDir::new();
    film(&dir.join("one.mp4"), FIRST, 0.0, standing(400.0));
    film(&dir.join("two.mp4"), Camera { x: 5.0, y: 2.0, ..FIRST }, 0.0, standing(490.0));
    scene(&dir);
    let told = clone(&dir, "two.mp4", By::Auto);
    assert_eq!((&told["written"], &told["clone"]["by"]), (&json!(true), &json!("cutout")), "{told:#}");
    let element = app::get(dir.path(), Some("script/scenes/a/elements/first-take-2")).unwrap()["value"]["element"].clone();
    // By the box around all of them, because what is found by a face ends at the hips.
    let area = |i: usize| element["cutout"]["on"]["box"][i].as_f64().unwrap();
    assert!(element.get("mask").is_none() && (area(0) - 0.47).abs() < 0.04 && area(1) + area(3) > 0.95, "{element:#}");
    let picture = &pictures(&dir)[FRAMES / 2];
    let face = |x: f64| off(picture, [x as usize - 14, 110, 28, 40], |px, py| person((x, 130.0), (px, py)).unwrap());
    let sway = 3.0 * ((FRAMES / 2) as f64 / 5.0).sin();
    // Both faces are there although they stand in each other's place, and the wall beside them is the first one's.
    assert!(face(400.0 + sway) < 14.0 && face(490.0 + sway) < 14.0, "{} {}", face(400.0 + sway), face(490.0 + sway));
    assert!(off(picture, [700, 20, 200, 480], |x, y| room(x, y, 0.0)) < 4.0);
    for (dx, dy) in [(-30.0, 260.0), (30.0, 260.0), (30.0, 330.0), (-30.0, 395.0), (30.0, 395.0)] {
        let seen = picture.pixel((490.0 + sway + dx) as usize, (130.0 + dy) as usize);
        assert!(seen.iter().all(|c| *c < 90), "{seen:?} instead of a leg at {dx}, {dy}");
    }

    // Asked for a mask, it tells that somebody is cut.
    app::undo(dir.path(), told["seq"].as_u64().unwrap(), Author::Agent).unwrap();
    let told = clone(&dir, "two.mp4", By::Mask);
    assert!(told["clone"]["by"] == "line" && told["notices"].to_string().contains("goes through a person"), "{told:#}");
}

#[test]
fn what_does_not_fit_is_refused() {
    let dir = TempDir::new();
    film(&dir.join("one.mp4"), FIRST, 0.0, standing(230.0));
    film(&dir.join("other.mp4"), FIRST, 1.0, standing(720.0));
    film(&dir.join("empty.mp4"), FIRST, 0.0, |_| None);
    scene(&dir);
    let before = std::fs::read(dir.join("script.json")).unwrap();
    for (src, words) in [("other.mp4", "another place"), ("empty.mp4", "nobody was found"), ("one.mp4", "the same moment")] {
        let wish = Wish { scene: "a", video: "first", src: Some(src), from: Some(0.0), by: By::Auto, output: None };
        let told = app::clone(dir.path(), &wish, Author::Agent).unwrap();
        let found = &told["findings"][0];
        assert_eq!(
            (&told["written"], &found["code"], &found["severity"]),
            (&json!(false), &json!("clone-unfit"), &json!("error")),
            "{told:#}"
        );
        assert!(found["message"].as_str().unwrap().contains(words) && found["fix"].is_string(), "{src}: {told:#}");
    }
    let told = std::process::Command::new(env!("CARGO_BIN_EXE_agentframes"))
        .args(["clone", dir.path().to_str().unwrap(), "a", "first", "--src", "one.mp4", "--in", "0"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&told.stdout);
    assert!(
        told.status.code() == Some(1) && text.contains("nothing was written") && text.contains("clone-unfit") && !text.contains("CANNOT"),
        "{text}"
    );
    let set = json!([{ "op": "set", "path": "script/scenes/a/clips/first/focus", "value": "face" }]);
    let base = app::get(dir.path(), None).unwrap()["revision"].as_str().unwrap().to_string();
    assert_eq!(std::fs::read(dir.join("script.json")).unwrap(), before);
    app::edit(dir.path(), &base, set, Author::Agent).unwrap();
    assert!(clone(&dir, "other.mp4", By::Auto)["findings"][0]["message"].as_str().unwrap().contains("follows something"));
    let wish = Wish { scene: "a", video: "nobody", src: None, from: None, by: By::Auto, output: None };
    assert!(app::clone(dir.path(), &wish, Author::Agent).is_err());
}

/// Two moments of one file, in a film with two formats, on a video that is turned and shows late.
#[test]
fn a_video_of_two_formats_with_two_moments_of_one_file() {
    let dir = TempDir::new();
    film(&dir.join("a.mp4"), FIRST, 0.0, standing(230.0));
    film(&dir.join("b.mp4"), Camera { x: 4.0, ..FIRST }, 0.0, standing(720.0));
    let [a, b, one] = ["a.mp4", "b.mp4", "one.mp4"].map(|name| dir.join(name).to_str().unwrap().to_string());
    ffmpeg(&[
        "-i",
        &a,
        "-i",
        &b,
        "-filter_complex",
        "concat=n=2",
        "-crf",
        "10",
        "-colorspace",
        "bt709",
        "-color_primaries",
        "bt709",
        "-color_trc",
        "bt709",
        &one,
    ]);
    let video = json!({ "id": "v", "kind": "video", "src": "one.mp4", "x": { "wide": 0, "tall": 20 }, "y": 0, "w": { "wide": 960, "tall": 500 }, "h": { "wide": 540, "tall": 540 },
        "from": 0.1, "to": 0.3, "in": 0, "rotation": 5, "look": "warm" });
    let formats = json!([{ "name": "wide", "w": 960, "h": 540 }, { "name": "tall", "w": 540, "h": 960 }]);
    let scenes = json!([{ "id": "a", "layout": "main", "length": 0.3, "elements": [{ "element": video }] }]);
    let back = json!([{ "id": "back", "kind": "rect", "x": 0, "y": 0, "w": "fill", "h": "fill", "fill": "#000000" }]);
    let mut p = project(&dir, (W, H), back, json!({ "formats": formats, "outputs": ["en-wide", "en-tall"], "scenes": scenes }));
    p.template["layouts"]["main"]["formats"] = json!(["wide", "tall"]);
    common::write(&p, dir.path());
    let wish = Wish { scene: "a", video: "v", src: None, from: Some(0.3), by: By::Auto, output: None };
    let told = app::clone(dir.path(), &wish, Author::Agent).unwrap();
    assert_eq!((&told["written"], told["findings"].as_array().unwrap().len()), (&json!(true), 0), "{told:#}");
    let own = app::get(dir.path(), Some("script/scenes/a/elements/v-take-2")).unwrap()["value"]["element"].clone();
    assert_eq!(
        (&own["rotation"], &own["from"], &own["in"], &own["look"]),
        (&json!(5.0), &json!(0.1), &json!(0.3), &json!("warm")),
        "{own:#}"
    );
    // In the tall one 500 of 960 pixels show, in the same size, so the take moves by as much.
    let x = |format: &str| own["x"][format].as_f64().unwrap();
    assert!((x("wide") - 4.0).abs() < 0.3 && (x("tall") - 24.0).abs() < 0.3, "{own:#}");
    let place = |format: &str, wide: f64| (own["mask"][format]["x"].as_f64().unwrap() - 0.5) * wide;
    assert!((place("wide", 960.0) - place("tall", 500.0)).abs() < 1.0, "{own:#}");
}
