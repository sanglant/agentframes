//! The camera over a scene and the cuts, measured in the frames and samples that come out.
mod common;

use std::path::Path;

use agentframes::app;
use agentframes::project::check::Severity;
use agentframes::project::history::Author;
use agentframes::project::Project;
use common::filmed::*;
use common::{write, TempDir};
use serde_json::{json, Value};

const W: usize = 480;
const H: usize = 270;
const MIDDLE: (f64, f64) = (W as f64 / 2.0, H as f64 / 2.0);

fn joined(mut value: Value, more: Value) -> Value {
    value.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    value
}

/// An element with a box, in pixels.
fn element(id: &str, kind: &str, [x, y, w, h]: [i32; 4], more: Value) -> Value {
    joined(json!({ "id": id, "kind": kind, "x": x, "y": y, "w": w, "h": h }), more)
}

fn whole(id: &str, kind: &str, more: Value) -> Value {
    element(id, kind, [0, 0, W as i32, H as i32], more)
}

fn hex([r, g, b]: Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// A disc of 40 pixels around a point.
fn dot(id: &str, (x, y): (f64, f64), color: Rgb) -> Value {
    element(id, "ellipse", [x as i32 - 20, y as i32 - 20, 40, 40], json!({ "fill": hex(color) }))
}

fn back() -> Value {
    whole("back", "rect", json!({ "fill": hex(GREY) }))
}

/// Films the same picture for so many frames.
fn film(dir: &TempDir, name: &str, frames: usize, sound: Option<&str>, picture: Picture) {
    record(&dir.join(name), frames, sound, |_| Picture { rgb: picture.rgb.clone(), ..picture });
}

fn scene(id: &str, seconds: f64, more: Value) -> Value {
    joined(json!({ "id": id, "layout": "main", "length": seconds }), more)
}

fn clip(id: &str, src: &str, more: Value) -> Value {
    joined(json!({ "id": id, "slot": "screen", "src": src }), more)
}

fn frame(seconds: f64) -> usize {
    (seconds * 30.0).round() as usize
}

// ---------- The camera

/// How much closer a camera is that looks at a box, and how far it moves the picture.
fn view([x, y, w, h]: [f64; 4], size: f64) -> (f64, f64, f64) {
    let scale = (size * W as f64 / w).min(size * H as f64 / h).clamp(1.0, 12.0);
    let to = |middle: f64, side: f64| {
        let room = (scale - 1.0) * side / 2.0;
        ((side / 2.0 - middle) * scale).clamp(-room, room)
    };
    (scale, to(x + w / 2.0, W as f64), to(y + h / 2.0, H as f64))
}

/// Where the camera puts a point of the picture.
fn seen((x, y): (f64, f64), (scale, dx, dy): (f64, f64, f64)) -> (f64, f64) {
    ((x - MIDDLE.0) * scale + MIDDLE.0 + dx, (y - MIDDLE.1) * scale + MIDDLE.1 + dy)
}

const NEAR_CORNER: (f64, f64) = (80.0, 60.0);
const INSIDE: (f64, f64) = (300.0, 150.0);

/// Three dots, one of them inside of a group, below captions and an element of the film.
fn filmed(dir: &TempDir, camera: Value) -> Project {
    let group =
        json!({ "id": "group", "kind": "group", "x": 200, "y": 100, "w": 200, "h": 100, "children": [dot("inner", (100.0, 50.0), GREEN)] });
    let pill = json!({ "id": "pill", "kind": "rect", "w": 60, "h": 24, "fill": hex(MAGENTA) });
    // As the guide shows it: in a group that places the line.
    let captions = json!({ "id": "said", "kind": "captions", "x": 10, "y": 0, "w": 60, "h": 24, "item": pill });
    let captions = json!({ "id": "below", "kind": "group", "x": 200, "y": 240, "w": 80, "h": 24, "children": [captions] });
    let elements = json!([back(), dot("red", NEAR_CORNER, RED), group, captions]);
    let voice = json!({ "text": "One two three four five six seven eight nine", "lead": 0.3, "tail": 0.2 });
    let scenes = json!([scene("a", 4.0, json!({ "camera": camera, "voice": voice }))]);
    project(dir, (W, H), elements, json!({ "scenes": scenes, "elements": [dot("logo", (450.0, 24.0), YELLOW)] }))
}

#[test]
fn the_camera_goes_there_and_back() {
    let dir = TempDir::new();
    let camera = json!([
        { "at": 0.5, "look_at": "red", "size": 0.4, "length": 0.5 },
        { "at": 1.5, "look_at": "inner", "size": 0.5, "length": 0.5, "ease": "none" },
        { "at": 2.5, "box": [250, 100, 100, 100], "size": 1, "length": 0 },
        { "at": 3, "length": 0.4 }
    ]);
    let p = filmed(&dir, camera);
    let (pictures, found) = export(&p);
    assert_eq!(told(&found), [("voice-missing", "script/scenes/a/voice".to_string(), true)]);
    let rest = (1.0, 0.0, 0.0);
    let corner = view([60.0, 40.0, 40.0, 40.0], 0.4);
    let inner = view([280.0, 130.0, 40.0, 40.0], 0.5);
    let on_box = view([250.0, 100.0, 100.0, 100.0], 1.0);
    let half_way = ((corner.0 + inner.0) / 2.0, (corner.1 + inner.1) / 2.0, (corner.2 + inner.2) / 2.0);
    for (from, to, view, what) in [
        (0.0, 0.5, rest, "before"),
        (1.0, 1.5, corner, "at the dot in the corner"),
        (1.75, 1.75, half_way, "half way"),
        (2.0, 2.45, inner, "at the dot in the group"),
        (2.5, 2.95, on_box, "at the box"),
        (3.4, 3.95, rest, "back"),
    ] {
        for n in frame(from)..=frame(to) {
            for (color, place) in [(RED, NEAR_CORNER), (GREEN, INSIDE)] {
                let wanted = seen(place, view);
                // Where all of the dot is in the picture.
                let edge = 21.0 * view.0;
                if wanted.0 < edge || wanted.1 < edge || wanted.0 > W as f64 - edge || wanted.1 > H as f64 - edge {
                    continue;
                }
                near(pictures[n].mark(color), wanted, 0.7, &format!("{what}, frame {n}, {color:?}"));
            }
        }
    }
    let apart = |n: usize| pictures[n].found(GREEN).unwrap().2.sqrt();
    assert!((apart(frame(2.2)) / apart(0) - inner.0).abs() < 0.05 * inner.0, "it is as large as it should be");
    for (n, picture) in pictures.iter().enumerate() {
        // Black would be what lies beside the picture.
        let edge = (0..W).flat_map(|x| [(x, 0), (x, H - 1)]).chain((0..H).flat_map(|y| [(0, y), (W - 1, y)]));
        assert!(edge.clone().all(|(x, y)| picture.pixel(x, y).iter().any(|light| *light > 60)), "frame {n}: beside the picture");
        near(picture.mark(YELLOW), (450.0, 24.0), 0.5, &format!("the film's own element, frame {n}"));
        if let Some((x, y, _)) = picture.found(MAGENTA) {
            near((x, y), (240.0, 252.0), 0.5, &format!("the caption, frame {n}"));
        }
    }
    let spoken = |from: f64, to: f64| (frame(from)..frame(to)).all(|n| pictures[n].found(MAGENTA).is_some());
    assert!(spoken(0.4, 2.0), "somebody speaks before, on the way and there");

    // The boxes of the editor lie on what the picture shows.
    write(&p, dir.path());
    for time in [0.2, 0.7, 1.2, 1.7, 2.2, 3.2, 3.8] {
        let told = app::boxes(dir.path(), None, time).unwrap();
        let picture = &pictures[frame(time)];
        for (id, color) in [("red", RED), ("inner", GREEN), ("said", MAGENTA), ("logo", YELLOW)] {
            let own = told["elements"].as_array().unwrap().iter().find(|own| own["id"] == id).unwrap();
            let number = |value: &Value| value.as_f64().unwrap();
            let (x, y) = (number(&own["x"]) + number(&own["w"]) / 2.0, number(&own["y"]) + number(&own["h"]) / 2.0);
            let m: Vec<f64> = own["matrix"].as_array().unwrap().iter().map(number).collect();
            let (x, y) = (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
            let room = 21.0 * m[0];
            // The caption is small, and shows while somebody speaks.
            let is_whole = x > room && y > room && x < W as f64 - room && y < H as f64 - room;
            if id == "said" {
                near((x, y), (240.0, 252.0), 0.5, "the box of the captions");
            } else if is_whole {
                near(picture.mark(color), (x, y), 0.7, &format!("the box of {id} at {time} s"));
            }
        }
    }
}

#[test]
fn two_moves_in_quick_succession() {
    let dir = TempDir::new();
    // The first would take until 1.3, but the second leaves at 0.8.
    let camera = json!([
        { "at": 0.5, "look_at": "inner", "size": 0.4, "length": 0.8, "ease": "none" },
        { "at": 0.8, "look_at": "inner", "size": 0.3, "length": 0.5, "ease": "none" }
    ]);
    let (pictures, _) = export(&filmed(&dir, camera));
    let first = view([280.0, 130.0, 40.0, 40.0], 0.4);
    let second = view([280.0, 130.0, 40.0, 40.0], 0.3);
    near(pictures[frame(0.8)].mark(GREEN), seen(INSIDE, first), 0.7, "it is there when it leaves again");
    near(pictures[frame(1.3)].mark(GREEN), seen(INSIDE, second), 0.7, "and then at the next place");
    let places: Vec<(f64, f64)> = pictures.iter().map(|picture| picture.mark(GREEN)).collect();
    let most = places.windows(2).map(|two| (two[1].0 - two[0].0).hypot(two[1].1 - two[0].1)).fold(0.0, f64::max);
    let way = (seen(INSIDE, first).0 - INSIDE.0).hypot(seen(INSIDE, first).1 - INSIDE.1);
    assert!(most < way / 9.0 + 1.0, "it never jumps: {most} pixels in one frame, of {way} in nine");
}

#[test]
fn names_of_the_camera() {
    let dir = TempDir::new();
    let p = filmed(&dir, json!([{ "at": 0.5, "look_at": "redd" }]));
    let found = check(&p);
    let errors: Vec<_> = found.iter().filter(|one| one.severity == Severity::Error).collect();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].code == "unknown-reference" && errors[0].path.starts_with("script/scenes/a/camera"), "{errors:?}");
    assert!(errors[0].message.contains("redd") && errors[0].fix.as_ref().unwrap().contains("red"), "{errors:?}");

    for (wrong, place) in [
        (json!([{ "at": -1 }]), "script/scenes/a/camera/0"),
        (json!([{ "at": 1 }, { "at": 0.5 }]), "script/scenes/a/camera/1"),
        (json!([{ "at": 1, "look_at": "red", "size": 0 }]), "script/scenes/a/camera/0"),
        (json!([{ "at": 1, "look_at": "red", "box": [0, 0, 10, 10] }]), "script/scenes/a/camera/0"),
        (json!([{ "at": 1, "box": [0, 0, 0, 10] }]), "script/scenes/a/camera/0"),
        (json!([{ "at": 1, "look": "red" }]), "script/scenes/a/camera"),
    ] {
        let errors: Vec<_> = check(&filmed(&dir, wrong.clone())).into_iter().filter(|one| one.severity == Severity::Error).collect();
        assert!(!errors.is_empty() && errors.iter().all(|one| one.path.starts_with(place)), "{wrong}: {errors:?}");
    }

    // Another name for the element, also in the layout, is one for the camera.
    write(&filmed(&dir, json!([{ "at": 0.5, "look_at": "inner" }])), dir.path());
    let base = app::get(dir.path(), None).unwrap()["revision"].as_str().unwrap().to_string();
    let ops = json!([{ "op": "rename", "path": "template/layouts/main/elements/inner", "id": "price" }]);
    app::edit(dir.path(), &base, ops, Author::Agent).unwrap();
    let p = Project::open(dir.path()).unwrap();
    assert_eq!(p.value("script/scenes/a/camera").unwrap(), json!([{ "at": 0.5, "look_at": "price" }]));
    assert!(check(&p).iter().all(|one| one.severity == Severity::Warning));
}

/// A clip that would be copied into the film has to move with the camera too, and the next scene comes over where the camera is.
#[test]
fn a_clip_under_the_camera() {
    let dir = TempDir::new();
    let (red, blue) = ((200.0, 150.0), (280.0, 110.0));
    film(&dir, "one.mp4", 50, None, Picture::textured(W, H).disc(red, 12.0, RED).disc(blue, 12.0, BLUE));
    let clips = json!([clip("c", "one.mp4", json!({}))]);
    let camera = json!([{ "at": 0.2, "box": [160, 80, 160, 90], "size": 1, "length": 0.3 }]);
    let scenes = json!([
        scene("a", 1.0, json!({ "clips": clips, "camera": camera })),
        scene("b", 1.0, json!({ "clips": clips, "transition": { "kind": "crossfade", "length": 0.4 } }))
    ]);
    let p = project(&dir, (W, H), json!([whole("screen", "clip", json!({}))]), json!({ "scenes": scenes }));
    let (pictures, found) = export(&p);
    assert_eq!((pictures.len(), found), (60, vec![]));
    let close = view([160.0, 80.0, 160.0, 90.0], 1.0);
    for (n, picture) in pictures.iter().enumerate() {
        let view = match n {
            0..=6 | 42.. => (1.0, 0.0, 0.0),
            15..=30 => close,
            _ => continue,
        };
        near(picture.mark(RED), seen(red, view), 0.8, &format!("red, frame {n}"));
        near(picture.mark(BLUE), seen(blue, view), 0.8, &format!("blue, frame {n}"));
    }
}

// ---------- Punch in

/// The place of a point when all is so much closer to another point, which stays.
fn closer((x, y): (f64, f64), (px, py): (f64, f64), scale: f64) -> (f64, f64) {
    ((x - px) * scale + px, (y - py) * scale + py)
}

#[test]
fn a_scene_that_punches_in() {
    let dir = TempDir::new();
    let (red, blue) = ((180.0, 120.0), (300.0, 160.0));
    film(&dir, "one.mp4", 40, None, Picture::textured(W, H).disc(red, 12.0, RED).disc(blue, 12.0, BLUE));
    let clips = json!([clip("c", "one.mp4", json!({}))]);
    let punch = json!({ "kind": "punch-in", "scale": 1.5, "x": 0.4, "y": 0.5 });
    let camera = json!([{ "at": 0.5, "box": [120, 67.5, 240, 135], "size": 0.75, "length": 0 }]);
    // On the first scene there is no cut before it.
    let scenes = json!([
        scene("a", 0.5, json!({ "clips": clips, "transition": punch })),
        scene("b", 1.0, json!({ "clips": clips, "transition": punch, "camera": camera })),
        scene("c", 0.5, json!({ "clips": clips }))
    ]);
    let p = project(&dir, (W, H), json!([whole("screen", "clip", json!({}))]), json!({ "scenes": scenes }));
    let (pictures, found) = export(&p);
    assert_eq!((pictures.len(), found), (60, vec![]));
    let to = (0.4 * W as f64, 0.5 * H as f64);
    let both = view([120.0, 67.5, 240.0, 135.0], 0.75);
    for (n, picture) in pictures.iter().enumerate() {
        let place = |mark| match n {
            0..=14 | 45.. => Some(mark),
            19..=29 => Some(closer(mark, to, 1.5)),
            30..=44 => Some(closer(seen(mark, both), to, 1.5)),
            _ => None,
        };
        for (mark, color) in [(red, RED), (blue, BLUE)] {
            let Some(wanted) = place(mark).filter(|place| place.0 > 30.0 && place.0 < W as f64 - 30.0) else { continue };
            near(picture.mark(color), wanted, 0.8, &format!("frame {n}, {color:?}"));
        }
    }
    let wide = |n: usize| pictures[n].mark(BLUE).0 - pictures[n].mark(RED).0;
    assert!(wide(16) > 125.0 && wide(16) < wide(17) && wide(17) < wide(19), "it jumps closer in a few frames");
}

#[test]
fn a_clip_that_punches_in() {
    let dir = TempDir::new();
    // The slot is a box in the film, and the recording covers it exactly.
    let (left, top, w, h) = (40.0, 30.0, 400.0, 220.0);
    let (red, blue) = ((150.0, 90.0), (240.0, 130.0));
    film(&dir, "one.mp4", 60, None, Picture::textured(400, 220).disc(red, 11.0, RED).disc(blue, 11.0, BLUE));
    film(&dir, "two.mp4", 60, None, Picture::textured(400, 220).disc((50.0, 50.0), 11.0, YELLOW));
    let elements = json!([back(), element("screen", "clip", [40, 30, 400, 220], json!({}))]);
    let punch = json!({ "kind": "punch-in", "scale": 1.6, "x": 0.5, "y": 0.4, "length": 0.4, "ease": "none" });
    let fade = json!({ "kind": "crossfade", "length": 0.5, "ease": "none" });
    // The punch is under way when the transition of the scene ends, and there when the next scene comes over it.
    let scenes = json!([
        scene("a", 0.5, json!({ "clips": [clip("c", "two.mp4", json!({}))] })),
        scene(
            "b",
            1.2,
            json!({ "transition": fade, "clips": [
            clip("c1", "two.mp4", json!({ "out": 0.3 })), clip("c2", "one.mp4", json!({ "in": 0.2, "transition": punch })) ] })
        ),
        scene(
            "c",
            0.8,
            json!({ "transition": fade, "clips": [clip("c", "one.mp4", json!({ "out": 0.6 })), clip("d", "two.mp4", json!({}))] })
        )
    ]);
    let p = project(&dir, (W, H), elements, json!({ "scenes": scenes }));
    let (pictures, found) = export(&p);
    assert_eq!((pictures.len(), found), (75, vec![]));
    let place = |(x, y): (f64, f64), scale: f64| {
        let (x, y) = closer((x, y), (0.5 * w, 0.4 * h), scale);
        (left + x, top + y)
    };
    // The cut is at frame 24, and the scene changes for the engine at 30.
    for (n, picture) in pictures.iter().enumerate().take(52).skip(30) {
        let scale = 1.0 + 0.6 * ((n - 24) as f64 / 12.0).min(1.0);
        near(picture.mark(RED), place(red, scale), 0.9, &format!("frame {n}, red"));
        near(picture.mark(BLUE), place(blue, scale), 0.9, &format!("frame {n}, blue"));
    }
    // After the next cut it is as recorded.
    near(pictures[67].mark(BLUE), place(blue, 1.0), 0.6, "the next scene");
    near(pictures[72].mark(YELLOW), (90.0, 80.0), 0.6, "the clip after it");

    // Under a clip that fades in it stays as close as it is.
    let clips = json!([
        clip("c1", "two.mp4", json!({ "out": 0.2 })),
        clip("c2", "one.mp4", json!({ "out": 0.4, "transition": { "kind": "punch-in", "scale": 1.5 } })),
        clip("c3", "two.mp4", json!({ "transition": { "kind": "slide", "direction": "right", "length": 0.4, "ease": "none" } }))
    ]);
    let elements = json!([back(), element("screen", "clip", [40, 30, 400, 220], json!({}))]);
    let p = project(&dir, (W, H), elements, json!({ "scenes": [scene("a", 1.2, json!({ "clips": clips }))] }));
    let (pictures, found) = export(&p);
    assert_eq!(found, []);
    for n in [17, 18, 20] {
        let (x, y) = closer(red, (0.5 * w, 0.5 * h), 1.5);
        near(pictures[n].mark(RED), (left + x + (n - 18.min(n)) as f64 / 12.0 * w, top + y), 0.9, &format!("frame {n}, under a slide"));
    }

    // Together with a focus that goes to a place, which then is what comes closer.
    let focus = json!({ "on": { "box": [0.25, 0.25, 0.5, 0.5] }, "size": 0.8 });
    let clips = json!([
        clip("c1", "two.mp4", json!({ "out": 0.2 })),
        clip("c2", "one.mp4", json!({ "focus": focus, "transition": { "kind": "punch-in", "scale": 1.25, "x": 0.5, "y": 0.5 } }))
    ]);
    let elements = json!([back(), element("screen", "clip", [40, 30, 400, 220], json!({}))]);
    let p = project(&dir, (W, H), elements, json!({ "scenes": [scene("a", 0.8, json!({ "clips": clips }))] }));
    let (pictures, found) = export(&p);
    assert_eq!(found, []);
    // The box is half of the height and fills 0.8 of it, and all that 1.25 times larger.
    let wanted = |mark| {
        let (x, y) = closer(mark, (0.5 * w, 0.5 * h), 2.0);
        (left + x, top + y)
    };
    for n in [12, 23] {
        near(pictures[n].mark(RED), wanted(red), 1.0, "red, with a focus");
        near(pictures[n].mark(BLUE), wanted(blue), 1.0, "blue, with a focus");
    }
}

// ---------- Match

/// The box around a disc, in shares of the recording.
fn around((x, y): (f64, f64), radius: f64) -> Value {
    let (w, h) = (W as f64, H as f64);
    json!([(x - radius) / w, (y - radius) / h, 2.0 * radius / w, 2.0 * radius / h])
}

const OLD: (f64, f64) = (120.0, 100.0);
const NEW: (f64, f64) = (250.0, 140.0);

/// Two recordings of a disc, large on the left in one and small in the middle of the other.
fn two_discs(dir: &TempDir) {
    film(dir, "one.mp4", 60, None, Picture::textured(W, H).disc(OLD, 24.0, RED));
    film(dir, "two.mp4", 60, None, Picture::textured(W, H).disc(NEW, 15.0, RED).disc((420.0, 60.0), 12.0, BLUE));
}

/// The disc is where it was right before the cut and as large, and at the end where it was recorded.
#[track_caller]
fn is_matched(pictures: &[Picture], cut: usize, length: usize, what: &str) {
    let of = |n: usize| pictures[n].found(RED).unwrap_or_else(|| panic!("{what}: no disc in frame {n}"));
    let (before, after, end) = (of(cut - 1), of(cut), of(cut + length));
    near((after.0, after.1), (before.0, before.1), 1.0, what);
    let larger = (after.2 / before.2).sqrt();
    assert!((larger - 1.0).abs() < 0.04, "{what}: {larger} times the size");
    near((end.0, end.1), NEW, 0.8, &format!("{what}, at the end"));
    let places: Vec<_> = (cut..=cut + length).map(of).collect();
    let most = places.windows(2).map(|two| (two[1].0 - two[0].0).hypot(two[1].1 - two[0].1)).fold(0.0, f64::max);
    let way = (end.0 - after.0).hypot(end.1 - after.1);
    assert!(most < way / length as f64 * 3.0, "{what}: it glides, by up to {most} pixels of {way}");
}

#[test]
fn a_match_cut_keeps_the_thing_in_its_place() {
    let dir = TempDir::new();
    two_discs(&dir);
    let how = json!({ "kind": "match", "old": around(OLD, 24.0), "new": around(NEW, 15.0), "length": 0.5 });
    let screen = json!([whole("screen", "clip", json!({}))]);
    let scenes = json!([
        scene("a", 0.5, json!({ "clips": [clip("c", "one.mp4", json!({}))] })),
        scene("b", 1.0, json!({ "clips": [clip("c", "two.mp4", json!({}))], "transition": how }))
    ]);
    let (pictures, found) = export(&project(&dir, (W, H), screen.clone(), json!({ "scenes": scenes })));
    assert_eq!((pictures.len(), found), (45, vec![]));
    is_matched(&pictures, 15, 16, "scenes");

    let clips = json!([
        clip("c1", "one.mp4", json!({ "out": 0.4, "speed": 0.5 })),
        clip("c2", "two.mp4", json!({ "transition": how, "speed": 1.5 }))
    ]);
    let p = project(&dir, (W, H), screen.clone(), json!({ "scenes": [scene("a", 1.6, json!({ "clips": clips }))] }));
    let (pictures, found) = export(&p);
    assert_eq!(found, []);
    is_matched(&pictures, 24, 16, "clips at other speeds");

    // What the last picture shows counts, also when a cut before has come closer to it.
    let punch = json!({ "kind": "punch-in", "scale": 1.2, "x": 0.3, "y": 0.4 });
    let clips = json!([
        clip("c0", "two.mp4", json!({ "out": 0.2 })),
        clip("c1", "one.mp4", json!({ "out": 0.4, "transition": punch })),
        clip("c2", "two.mp4", json!({ "transition": how }))
    ]);
    let p = project(&dir, (W, H), screen.clone(), json!({ "scenes": [scene("a", 1.4, json!({ "clips": clips }))] }));
    is_matched(&export(&p).0, 18, 16, "after a punch in");
    let scenes = json!([
        scene("z", 0.2, json!({ "clips": [clip("c", "two.mp4", json!({}))] })),
        scene("a", 0.4, json!({ "clips": [clip("c", "one.mp4", json!({}))], "transition": punch })),
        scene("b", 0.8, json!({ "clips": [clip("c", "two.mp4", json!({}))], "transition": how }))
    ]);
    is_matched(&export(&project(&dir, (W, H), screen, json!({ "scenes": scenes }))).0, 18, 16, "after a scene that punches in");
}

#[test]
fn a_match_cut_with_nothing_to_match() {
    let dir = TempDir::new();
    two_discs(&dir);
    let lost = |place: &str| ("match-lost", place.to_string(), true);
    let scenes = |second: Value| {
        json!([
            scene("a", 0.4, json!({ "clips": [clip("c", "one.mp4", json!({}))] })),
            joined(scene("b", 0.6, json!({ "transition": { "kind": "match" } })), second)
        ])
    };
    // Nobody shows their face, so it is a plain cut.
    let elements = json!([back(), whole("screen", "clip", json!({}))]);
    let p = project(&dir, (W, H), elements, json!({ "scenes": scenes(json!({ "clips": [clip("c", "two.mp4", json!({}))] })) }));
    assert_eq!(told(&check(&p)), [lost("script/scenes/b/clips/c")], "it is told before a render");
    let (pictures, found) = export(&p);
    assert_eq!(told(&found), [lost("script/scenes/b/clips/c")]);
    near(pictures[11].mark(RED), OLD, 0.6, "before the cut");
    near(pictures[12].mark(RED), NEW, 0.6, "after the cut");
    // Nothing is recorded on one side.
    let p = project(&dir, (W, H), json!([back(), whole("screen", "clip", json!({}))]), json!({ "scenes": scenes(json!({})) }));
    assert_eq!(told(&check(&p)), [lost("script/scenes/b/transition")]);
}

// ---------- Sound before and after a cut

/// Two recordings whose tones tell the second of the file: 500, 900 and 1500 Hz in one, 700, 1100 and 1900 in the other.
fn two_voices(dir: &TempDir) {
    let tones = |[a, b, c]: [u32; 3]| format!("aevalsrc='0.3*sin(2*PI*if(lt(t,1),{a},if(lt(t,2),{b},{c}))*t)':s=48000");
    film(dir, "one.mp4", 90, Some(&tones([500, 900, 1500])), Picture::plain(W, H, RED));
    film(dir, "two.mp4", 90, Some(&tones([700, 1100, 1900])), Picture::plain(W, H, BLUE));
}

fn talking(dir: &TempDir, first: Value, second: Value, how: Value) -> Project {
    let scenes = json!([
        scene("a", 1.0, json!({ "clips": [clip("c", "one.mp4", first)] })),
        scene("b", 1.0, json!({ "clips": [clip("c", "two.mp4", second)], "transition": how }))
    ]);
    project(dir, (W, H), json!([back(), whole("screen", "clip", json!({}))]), json!({ "scenes": scenes, "master": null }))
}

/// Which tones are heard in a stretch, of all that are in the recordings.
fn tones(sound: &[f32], from: f64, to: f64) -> Vec<u32> {
    [500, 700, 900, 1100, 1500, 1900].into_iter().filter(|hertz| tone(sound, f64::from(*hertz), from, to) > 0.05).collect()
}

#[test]
fn a_j_cut_is_heard_before_it_is_seen() {
    let dir = TempDir::new();
    two_voices(&dir);
    let how = json!({ "kind": "j-cut", "length": 0.4 });
    let with = |own: Value| joined(json!({ "sound": 0 }), own);
    let p = talking(&dir, with(json!({ "in": 0.2 })), with(json!({ "in": 1 })), how.clone());
    let (sound, found) = heard(&p);
    assert_eq!((sound.len(), found), (2 * RATE, vec![]));
    assert_eq!(tones(&sound, 0.05, 0.55), [500]);
    // From 0.6 to 1.0 what the new recording has before its second 1.
    assert_eq!(tones(&sound, 0.62, 0.78), [500, 700]);
    assert_eq!(tones(&sound, 1.05, 1.95), [1100]);
    assert!(tone(&sound, 900.0, 0.92, 0.99) < 0.1, "the old one goes away until the cut");
    assert!((tone(&sound, 700.0, 0.85, 0.98) - 0.3).abs() < 0.05 && (tone(&sound, 1100.0, 1.02, 1.2) - 0.3).abs() < 0.05);
    let pictures = export(&p).0;
    assert!(pictures[29].found(RED).is_some() && pictures[30].found(BLUE).is_some(), "the picture changes on the cut");

    // Twice as fast it takes twice as much of the file: from second 0.2 to 1.
    let (sound, found) = heard(&talking(&dir, with(json!({})), with(json!({ "in": 1, "speed": 2 })), how.clone()));
    assert_eq!(found, []);
    assert_eq!(tones(&sound, 0.05, 0.55), [500]);
    assert_eq!(tones(&sound, 0.65, 0.85), [500, 700]);
    assert_eq!((tones(&sound, 1.06, 1.45), tones(&sound, 1.56, 1.95)), (vec![1100], vec![1900]));

    // As much as there is before the first picture, which is 0.2 s here and nothing there.
    let (sound, found) = heard(&talking(&dir, with(json!({})), with(json!({ "in": 0.2 })), how.clone()));
    assert_eq!(found, []);
    assert_eq!((tones(&sound, 0.62, 0.78), tones(&sound, 0.84, 0.97).contains(&700)), (vec![500], true));
    let late = [("cut-without-sound", "script/scenes/b/transition".to_string(), true)];
    let p = talking(&dir, with(json!({})), with(json!({})), how.clone());
    assert_eq!((told(&heard(&p).1), told(&check(&p))), (late.to_vec(), late.to_vec()));
    let p = talking(&dir, with(json!({})), json!({ "in": 1 }), how);
    assert_eq!(told(&check(&p)), late, "the new picture is silent");
}

#[test]
fn an_l_cut_is_heard_after_it_is_seen() {
    let dir = TempDir::new();
    two_voices(&dir);
    let how = json!({ "kind": "l-cut", "length": 0.5 });
    let with = |own: Value| joined(json!({ "sound": 0 }), own);
    let (sound, found) = heard(&talking(&dir, with(json!({ "in": 0.2 })), with(json!({ "in": 1 })), how.clone()));
    assert_eq!(found, []);
    assert_eq!((tones(&sound, 0.05, 0.75), tones(&sound, 0.82, 0.98)), (vec![500], vec![900]));
    assert_eq!(tones(&sound, 1.02, 1.25), [900, 1100]);
    assert_eq!(tones(&sound, 1.55, 1.95), [1100]);
    let (early, late) = (tone(&sound, 900.0, 1.0, 1.1), tone(&sound, 900.0, 1.38, 1.48));
    assert!(early > 0.22 && late < 0.08, "it goes away over the length: {early}, {late}");

    // Half as fast: the scene ends at second 0.7 of the file, and 0.25 s of it follow.
    let (sound, found) = heard(&talking(&dir, with(json!({ "in": 0.2, "speed": 0.5 })), json!({}), how.clone()));
    assert_eq!(found, []);
    assert_eq!((tones(&sound, 0.1, 0.95), tones(&sound, 1.02, 1.3)), (vec![500], vec![500]));
    assert!(tones(&sound, 1.55, 1.95).is_empty());
    let late = [("cut-without-sound", "script/scenes/b/transition".to_string(), true)];
    assert_eq!(told(&check(&talking(&dir, with(json!({ "in": 2 })), json!({}), how.clone()))), late, "the old file is over");
    assert_eq!(told(&check(&talking(&dir, json!({}), with(json!({})), how))), late, "the old picture is silent");
}

#[test]
fn clips_of_one_scene_with_sound_cuts() {
    let dir = TempDir::new();
    two_voices(&dir);
    let clips = json!([
        clip("c1", "one.mp4", json!({ "in": 0.1, "out": 0.9, "sound": 0 })),
        clip("c2", "two.mp4", json!({ "in": 1, "out": 1.8, "sound": 0, "transition": { "kind": "j-cut", "length": 0.3 } })),
        clip("c3", "one.mp4", json!({ "in": 2, "sound": 0, "transition": { "kind": "l-cut", "length": 0.3 } }))
    ]);
    let scenes = json!([scene("a", 2.4, json!({ "clips": clips }))]);
    let p = project(&dir, (W, H), json!([whole("screen", "clip", json!({}))]), json!({ "scenes": scenes, "master": null }));
    let (sound, found) = heard(&p);
    assert_eq!(found, []);
    assert_eq!((tones(&sound, 0.05, 0.45), tones(&sound, 0.52, 0.68)), (vec![500], vec![500, 700]));
    assert_eq!((tones(&sound, 0.85, 1.55), tones(&sound, 1.62, 1.75)), (vec![1100], vec![1100, 1500]));
    assert_eq!(tones(&sound, 1.95, 2.35), [1500]);
    let pictures = export(&p).0;
    let is_red = |n: usize| pictures[n].found(RED).is_some();
    assert_eq!([23, 24, 47, 48].map(is_red), [true, false, false, true]);
}

// ---------- Names, and the cutout

#[test]
fn other_names_for_the_same_cuts() {
    let dir = TempDir::new();
    two_discs(&dir);
    let boxes = json!({ "old": around(OLD, 24.0), "new": around(NEW, 15.0), "length": 0.2 });
    let frames = |names: [&str; 3]| {
        let how = |name: &str, more: Value| joined(json!({ "kind": name }), more);
        let scenes = json!([
            scene("a", 0.3, json!({ "clips": [clip("c", "one.mp4", json!({}))] })),
            scene("b", 0.3, json!({ "clips": [clip("c", "two.mp4", json!({ "in": 1 }))], "transition": how(names[0], json!({})) })),
            scene("c", 0.4, json!({ "clips": [clip("c", "one.mp4", json!({}))], "transition": how(names[1], json!({ "length": 0.3 })) })),
            scene("d", 0.3, json!({ "clips": [clip("c", "two.mp4", json!({}))], "transition": how(names[2], boxes.clone()) }))
        ]);
        let (pictures, found) = export(&project(&dir, (W, H), json!([whole("screen", "clip", json!({}))]), json!({ "scenes": scenes })));
        assert_eq!(found, []);
        pictures.into_iter().map(|picture| picture.rgb).collect::<Vec<_>>()
    };
    let (usual, other) = (frames(["cut", "whip", "match"]), frames(["hard-cut", "whip-pan", "match-cut"]));
    assert!(usual.len() == 39 && usual == other);
}

#[test]
fn wrong_values_of_cuts_are_told_with_their_place() {
    let dir = TempDir::new();
    two_discs(&dir);
    let errors = |how: Value| {
        let clips = |how: Option<&Value>| {
            let mut second = clip("d", "two.mp4", json!({}));
            how.into_iter().for_each(|how| second["transition"] = how.clone());
            json!([clip("c", "one.mp4", json!({ "out": 0.2 })), second])
        };
        let scenes = json!([
            scene("a", 0.4, json!({ "clips": clips(Some(&how)) })),
            scene("b", 1.0, json!({ "clips": clips(None), "transition": how }))
        ]);
        let p = project(&dir, (W, H), json!([whole("screen", "clip", json!({}))]), json!({ "scenes": scenes }));
        check(&p).into_iter().filter(|one| one.severity == Severity::Error).map(|one| (one.path, one.message)).collect::<Vec<_>>()
    };
    for (wrong, name) in [
        (json!({ "kind": "punch-in", "scale": "big" }), "scale"),
        (json!({ "kind": "punch-in", "scale": 0.5 }), "scale"),
        (json!({ "kind": "punch-in", "x": 3 }), "x"),
        (json!({ "kind": "punch-in", "zoom": 2 }), "zoom"),
        (json!({ "kind": "punch-in", "length": -1 }), "length"),
        (json!({ "kind": "j-cut", "length": "long" }), "length"),
        (json!({ "kind": "match", "old": [2, 0, 0.1, 0.1], "new": [0, 0, 0.1, 0.1] }), "old"),
        (json!({ "kind": "match", "old": [0, 0, 0.1, 0.1], "new": [0, 0, 0, 0] }), "new"),
        (json!({ "kind": "match", "old": [0, 0.1] }), "old"),
        (json!({ "kind": "cutout", "on": { "box": [0.9, 0.9, 0.5, 0.5] } }), "box"),
        (json!({ "kind": "cutout", "on": "cat" }), "on"),
        (json!({ "kind": "cutout", "outline": -5 }), "outline"),
        (json!({ "kind": "cutout", "outline_color": "nocolour" }), "nocolour"),
    ] {
        let found = errors(wrong.clone());
        for place in ["script/scenes/a/clips/d", "script/scenes/b"] {
            let own = found.iter().filter(|(path, message)| path.starts_with(place) && message.contains(name)).count();
            assert_eq!(own, 1, "{wrong} at {place}: {found:?}");
        }
    }
}

/// A picture with a thing that stands out: a dark red vase with a stripe, before a plain wall.
fn thing(dir: &Path) -> Picture {
    let mut picture = Picture::plain(W, H, [176, 190, 196]);
    for y in 60..230 {
        let t = (y - 60) as f64 / 170.0;
        let half = 34.0 + 26.0 * (t * std::f64::consts::PI).sin();
        for x in 0..W {
            if (x as f64 + 0.5 - 300.0).abs() < half {
                let i = (y * W + x) * 3;
                let light = 1.0 - 0.5 * ((x as f64 - 285.0) / half).abs();
                let color = if (130..150).contains(&y) { [230.0, 190.0, 60.0] } else { [190.0, 40.0, 40.0] };
                (0..3).for_each(|c| picture.rgb[i + c] = (color[c] * light) as u8);
            }
        }
    }
    picture.save(&dir.join("thing.png"));
    picture
}

#[test]
fn a_cutout_comes_before_the_rest_of_its_picture() {
    let dir = TempDir::new();
    let new = thing(dir.path());
    let old = Picture::plain(W, H, [40, 90, 60]).disc((80.0, 80.0), 40.0, YELLOW);
    old.save(&dir.join("old.png"));
    let image = |src: &str| json!([{ "element": whole("picture", "image", json!({ "src": src })) }]);
    let on = json!({ "box": [235.0 / W as f64, 55.0 / H as f64, 130.0 / W as f64, 180.0 / H as f64] });
    let how = json!({ "kind": "cutout", "length": 1, "on": on, "outline": 6, "outline_color": "#ffffff" });
    let scenes = json!([
        scene("a", 0.3, json!({ "elements": image("old.png") })),
        scene("b", 1.3, json!({ "elements": image("thing.png"), "transition": how }))
    ]);
    let mut p = project(&dir, (W, H), json!([back()]), json!({ "scenes": scenes }));
    let (pictures, found) = export(&p);
    assert_eq!((pictures.len(), found), (48, vec![]));
    assert!(pictures[9].likeness(&pictures[8]) > 50.0, "it begins with the picture before: {}", pictures[9].likeness(&pictures[8]));
    // The thing stands over the old picture, in its place and with a line around it.
    let middle = &pictures[9 + 15];
    let is_like = |(x, y): (usize, usize), other: &Picture| {
        middle.pixel(x, y).iter().zip(other.pixel(x, y)).all(|(a, b)| (i32::from(*a) - i32::from(b)).abs() < 14)
    };
    for point in [(300, 80), (300, 140), (300, 200), (270, 140), (330, 160)] {
        assert!(is_like(point, &new), "{point:?} of the thing: {:?} and {:?}", middle.pixel(point.0, point.1), new.pixel(point.0, point.1));
    }
    for point in [(80, 80), (20, 20), (180, 140), (440, 140), (300, 20), (300, 258)] {
        assert!(is_like(point, &old), "{point:?} of the old picture: {:?}", middle.pixel(point.0, point.1));
    }
    let white = (180..300).filter(|x| middle.pixel(*x, 145).iter().all(|light| *light > 225)).count();
    assert!((3..=9).contains(&white), "a line of {white} pixels");

    // The first frame after it is that of the scene alone, and the last of it nearly so.
    p.script["scenes"].as_array_mut().unwrap().remove(0);
    let alone = export(&p).0;
    let likeness = |n: usize| pictures[9 + n].likeness(&alone[n]);
    assert!(likeness(30) > 60.0 && likeness(29) > 28.0, "{} and {}", likeness(30), likeness(29));

    // Nothing to cut out, or nobody in the picture: told, and a plain fade.
    let scenes = json!([
        scene("a", 0.3, json!({ "elements": image("old.png") })),
        scene(
            "b",
            0.5,
            json!({ "elements": [{ "element": dot("dot", (300.0, 100.0), RED) }], "transition": { "kind": "cutout", "length": 0.4 } })
        )
    ]);
    let (pictures, found) = export(&project(&dir, (W, H), json!([back()]), json!({ "scenes": scenes })));
    assert_eq!(told(&found), [("cutout-lost", "script/scenes/b/transition".to_string(), true)]);
    let [red, green, blue] = pictures[9 + 6].pixel(20, 200);
    assert!((60..95).contains(&red) && (90..110).contains(&green) && (75..100).contains(&blue), "half of both: {red} {green} {blue}");
    let scenes = json!([
        scene("a", 0.3, json!({ "elements": image("old.png") })),
        scene("b", 0.5, json!({ "elements": image("old.png"), "transition": { "kind": "cutout", "length": 0.4 } }))
    ]);
    let found = check(&project(&dir, (W, H), json!([back()]), json!({ "scenes": scenes })));
    assert_eq!(told(&found), [("cutout-lost", "script/scenes/b/transition".to_string(), true)], "nobody in the picture");
}

/// Each one goes on from where the last one was. Going back to the whole picture for a frame looks like a fault.
#[test]
fn one_punch_after_another() {
    let dir = TempDir::new();
    let (red, blue) = ((180.0, 120.0), (300.0, 160.0));
    film(&dir, "one.mp4", 70, None, Picture::textured(W, H).disc(red, 12.0, RED).disc(blue, 12.0, BLUE));
    let punch = |scale: f64, x: f64| json!({ "kind": "punch-in", "scale": scale, "x": x, "y": 0.5 });
    let own = |id: &str, r#in: f64, more: Value| {
        let mut own = clip(id, "one.mp4", more);
        own["in"] = json!(r#in);
        own
    };
    let scenes = [
        json!([
            scene("a", 0.5, json!({ "clips": [own("c", 0.0, json!({}))] })),
            scene("b", 0.5, json!({ "clips": [own("c", 0.5, json!({}))], "transition": punch(1.3, 0.4) })),
            scene("c", 0.5, json!({ "clips": [own("c", 1.0, json!({}))], "transition": punch(1.6, 0.5) })),
        ]),
        json!([scene(
            "a",
            1.5,
            json!({ "clips": [
            own("c1", 0.0, json!({ "out": 0.5 })),
            own("c2", 0.5, json!({ "out": 1.0, "transition": punch(1.3, 0.4) })),
            own("c3", 1.0, json!({ "transition": punch(1.6, 0.5) })),
        ] })
        )]),
    ];
    for (what, scenes) in ["scenes", "clips"].into_iter().zip(scenes) {
        let p = project(&dir, (W, H), json!([whole("screen", "clip", json!({}))]), json!({ "scenes": scenes }));
        let (pictures, found) = export(&p);
        assert_eq!((pictures.len(), found), (45, vec![]), "{what}");
        let wide: Vec<f64> = pictures.iter().map(|picture| picture.mark(BLUE).0 - picture.mark(RED).0).collect();
        assert!(wide.windows(2).all(|two| two[1] > two[0] - 1.0), "{what}: it goes back, {wide:.0?}");
        assert!((wide[28] - 120.0 * 1.3).abs() < 1.5 && (wide[44] - 120.0 * 1.6).abs() < 1.5, "{what}: {wide:.0?}");
    }
}
