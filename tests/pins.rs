//! Things that lie on a surface in a video, measured against marks that were filmed on that surface.
mod common;

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use agentframes::app;
use agentframes::plane::{Quad, Sheet};
use agentframes::project::ops::{apply, Op, OpError};
use agentframes::project::Project;
use common::filmed::{check, export, near, project, quick, record, told, Picture, Rgb, BLUE, GREEN, MAGENTA, RED, YELLOW};
use common::TempDir;
use serde_json::{json, Value};

const W: usize = 640;
const H: usize = 360;
/// The board in its own pixels, with the middles of its two marks and how large they are.
const BOARD: (f64, f64) = (260.0, 160.0);
const MARKS: [(f64, f64); 2] = [(60.0, 45.0), (200.0, 115.0)];
const ROUND: f64 = 20.0;

/// Where the corners of the board are at a second, in pixels: a camera walks past it and is not held still.
fn hung(t: f64) -> Quad {
    let (across, down, turn) = (0.75 - 0.45 * t, 0.2 * (t * 1.3).cos(), 0.06 * (t * 2.0).sin());
    let wave = |a: f64, b: f64| 3.0 * (t * a).sin() + 2.0 * (t * b).cos();
    let half = (1.0, BOARD.1 / BOARD.0);
    [[-half.0, -half.1], [half.0, -half.1], [half.0, half.1], [-half.0, half.1]].map(|[x, y]| {
        let (x, y) = (x * turn.cos() - y * turn.sin(), x * turn.sin() + y * turn.cos());
        let (x, z) = (x * across.cos(), x * across.sin());
        let (y, z) = (y * down.cos() - z * down.sin(), y * down.sin() + z * down.cos());
        let k = 640.0 / (4.0 - 0.3 * t + z);
        [310.0 + 12.0 * t + wave(17.0, 29.0) + x * k, 180.0 + wave(21.0, 13.0) + y * k]
    })
}

/// Soft spots, always the same for a `kind`.
fn light(kind: f64, x: f64, y: f64) -> f64 {
    let wave = |a: f64, b: f64, c: f64| (x * a + y * b + c * kind).sin();
    0.5 + (wave(0.31, 0.12, 1.0) + wave(0.09, -0.23, 2.0) + wave(0.05, 0.41, 3.0) + wave(-0.17, 0.08, 4.0)) * 0.12
}

/// The recording: 80 frames, made once. Somebody in dark clothes passes the board from the frame `PASSED` on if `is_passed`.
fn filmed(dir: &TempDir, is_passed: bool) {
    static MADE: LazyLock<[PathBuf; 2]> = LazyLock::new(|| [false, true].map(|is_passed| film(is_passed)));
    std::fs::copy(&MADE[usize::from(is_passed)], dir.join("board.mp4")).unwrap();
}

const PASSED: f64 = 12.0;

fn film(is_passed: bool) -> PathBuf {
    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("pins-{is_passed}.mp4"));
    record(&file, 80, None, |n| {
        let t = n as f64 / 30.0;
        let back = Sheet::onto(hung(t)).unwrap().inverse().unwrap();
        let bar = if is_passed { (n as f64 - PASSED) * 14.0 - 200.0 } else { 1e4 };
        let look = |x: f64, y: f64| -> [f64; 3] {
            if x > bar && x < bar + 330.0 {
                return [20.0 + 60.0 * light(3.0, x - bar, y); 3];
            }
            let on = back.at([x, y]).filter(|at| at.iter().all(|n| (0.0..=1.0).contains(n)));
            let Some([u, v]) = on else { return [130.0 * light(1.0, x + 30.0 * t, y); 3] };
            let (u, v) = (u * BOARD.0, v * BOARD.1);
            for ((x, y), color) in MARKS.into_iter().zip([RED, BLUE]) {
                if (u - x).hypot(v - y) < ROUND {
                    return color.map(f64::from);
                }
            }
            [90.0 + 150.0 * light(2.0, u, v); 3]
        };
        let mut rgb = Vec::with_capacity(W * H * 3);
        for i in 0..W * H {
            let (x, y) = ((i % W) as f64, (i / W) as f64);
            let four = [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)].map(|(a, b)| look(x + a, y + b));
            rgb.extend((0..3).map(|c| (four.iter().map(|look| look[c]).sum::<f64>() / 4.0).round() as u8));
        }
        Picture { w: W, h: H, rgb }
    });
    file
}

fn corners(t: f64) -> Value {
    json!(hung(t).map(|[x, y]| [x / W as f64, y / H as f64]))
}

/// Two marks of other colours that lie on the board exactly over those that were filmed.
fn marks(pin: Value) -> Value {
    let dot = |id: &str, (x, y): (f64, f64), color: Rgb| {
        let fill = format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2]);
        json!({ "id": id, "kind": "ellipse", "x": x - ROUND, "y": y - ROUND, "w": 2.0 * ROUND, "h": 2.0 * ROUND, "fill": fill })
    };
    let children = json!([dot("one", MARKS[0], GREEN), dot("two", MARKS[1], MAGENTA)]);
    // Where it would stand itself does not matter.
    json!({ "id": "marks", "kind": "group", "x": 900, "y": -300, "w": BOARD.0, "h": BOARD.1, "children": children, "pin": pin })
}

fn pin(on: &str, id: &str, t: f64) -> Value {
    json!({ (on): id, "corners": corners(t), "at": t })
}

fn with(mut p: Project, element: Value) -> Project {
    p.template["layouts"]["main"]["elements"].as_array_mut().unwrap().push(element);
    p
}

/// The marks that lie on the board are where the filmed ones are without them, in every frame that shows both.
#[track_caller]
fn lies_on_it(plain: Project, pinned: Project, most: f64) -> usize {
    let ((plain, _), (pinned, found)) = (export(&plain), export(&pinned));
    assert_eq!(told(&found), []);
    assert_eq!(plain.len(), pinned.len());
    let mut count = 0;
    for (n, (before, after)) in plain.iter().zip(&pinned).enumerate() {
        for (filmed, laid) in [(RED, GREEN), (BLUE, MAGENTA)] {
            // One that is cut by the edge of the picture has its middle elsewhere.
            let whole = |picture: &Picture, color| {
                picture.found(color).filter(|(x, y, _)| {
                    let far = 40.0;
                    *x > far && *y > far && *x < picture.w as f64 - far && *y < picture.h as f64 - far
                })
            };
            let Some((x, y, _)) = whole(before, filmed) else { continue };
            near(after.mark(laid), (x, y), most, &format!("frame {n}, {laid:?}"));
            assert!(after.found(filmed).is_none_or(|(.., much)| much < 60.0), "frame {n}: it covers the filmed one");
            count += 1;
        }
    }
    count
}

fn clip(more: Value) -> Value {
    let mut clip = json!({ "id": "c", "slot": "screen", "src": "board.mp4" });
    clip.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    clip
}

fn screen(w: usize, h: usize, more: Value) -> Value {
    let mut screen = json!({ "id": "screen", "kind": "clip", "x": 0, "y": 0, "w": w, "h": h });
    screen.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    json!([screen])
}

#[test]
fn it_goes_along_with_the_surface() {
    let dir = TempDir::new();
    filmed(&dir, false);
    let film = |clips: Value| {
        project(
            &dir,
            (W, H),
            screen(W, H, json!({})),
            json!({ "scenes": [{ "id": "a", "layout": "main", "length": 2.5, "clips": clips }] }),
        )
    };
    // Marked in the middle of the file, so it is followed in both directions.
    let plain = || film(json!([clip(json!({ "in": 0.1 }))]));
    let pinned = with(plain(), marks(pin("clip", "c", 1.2)));
    assert_eq!(told(&check(&pinned)), []);
    // The editor shows the same.
    let (live, still) = (quick(&pinned, 2.0), quick(&plain(), 2.0));
    near(live.mark(GREEN), still.mark(RED), 1.0, "in the editor");
    assert_eq!(lies_on_it(plain(), pinned, 1.0), 150);
}

#[test]
fn it_goes_along_with_all_that_happens_to_the_clip() {
    let dir = TempDir::new();
    filmed(&dir, false);
    // Cropped to a tall film, held still, enlarged and turned by a motion, slowed down, and under a camera that comes closer.
    let motion = json!([{ "id": "m", "at": 0.2, "tracks": { "scale": [[0, 1], [1.5, 1.2]], "rotation": [[0, 0], [1.5, 6]] } }]);
    let clip = clip(json!({ "in": 0.3, "speed": 0.7, "stabilize": 0.6, "focus": [0.45, 0.5] }));
    let scene = json!({ "id": "a", "layout": "main", "length": 2, "clips": [clip],
        "camera": [{ "at": 0.8, "box": [80, 40, 260, 320], "size": 0.9, "length": 0.6 }] });
    let film = || project(&dir, (420, 400), screen(420, 400, json!({ "motion": motion, "radius": 20 })), json!({ "scenes": [scene] }));
    let count = lies_on_it(film(), with(film(), marks(pin("clip", "c", 0.4))), 1.6);
    assert!(count > 60, "{count}");
}

#[test]
fn it_stays_while_a_transition_leads_to_another_clip() {
    let dir = TempDir::new();
    filmed(&dir, false);
    Picture::textured(W, H).save(&dir.join("other.png"));
    record(&dir.join("other.mp4"), 60, None, |_| Picture::textured(W, H));
    let slide =
        json!({ "id": "d", "slot": "screen", "src": "other.mp4", "transition": { "kind": "slide", "length": 0.6, "ease": "none" } });
    let scenes = json!({ "scenes": [{ "id": "a", "layout": "main", "length": 2, "clips": [clip(json!({ "out": 1 })), slide] }] });
    let film = || project(&dir, (W, H), screen(W, H, json!({})), scenes.clone());
    // 30 frames, and some of the slide until the board touches the edge.
    let count = lies_on_it(film(), with(film(), marks(pin("clip", "c", 0.5))), 1.2);
    assert!(count > 70, "{count}");
}

#[test]
fn a_text_keeps_its_shape_and_something_that_passes_hides_it() {
    let dir = TempDir::new();
    filmed(&dir, true);
    let video = json!([{ "id": "wall", "kind": "video", "src": "board.mp4", "x": 0, "y": 0, "w": W, "h": H, "to": 2.6 }]);
    let film = |element: Value| {
        with(project(&dir, (W, H), video.clone(), json!({ "scenes": [{ "id": "a", "layout": "main", "length": 2.6 }] })), element)
    };
    let cover = |fit: &str| {
        let mut pin = pin("video", "wall", 0.1);
        pin["fit"] = json!(fit);
        json!({ "id": "sheet", "kind": "rect", "x": 0, "y": 0, "w": 100, "h": 100, "fill": "#e6dc14", "pin": pin })
    };
    let (pictures, found) = export(&film(cover("fill")));
    let found = told(&found);
    assert!(matches!(&found[..], [("surface-lost", path, true)] if path == "script/scenes/a/elements/sheet"), "{found:?}");
    let twice = |t: f64| agentframes::plane::area(&hung(t));
    for n in [0, 10, 70] {
        let (.., seen) = pictures[n].found(YELLOW).unwrap();
        let wanted = twice(n as f64 / 30.0) / 2.0;
        assert!((seen / wanted - 1.0).abs() < 0.04, "frame {n}: it covers {seen} of {wanted}");
    }
    // Where the board is behind somebody, nothing of it shines through for longer than a moment.
    let hidden = (0..pictures.len()).filter(|n| pictures[*n].found(YELLOW).is_none()).count();
    assert!((3..30).contains(&hidden), "{hidden}");
    let (pictures, _) = export(&film(cover("contain")));
    let (.., seen) = pictures[10].found(YELLOW).unwrap();
    // A square on a board that is 1.625 times as wide as high.
    assert!((seen / (twice(10.0 / 30.0) / 2.0) / (BOARD.1 / BOARD.0) - 1.0).abs() < 0.15, "{seen}");
}

#[test]
fn what_cannot_be_pinned_is_told() {
    let dir = TempDir::new();
    filmed(&dir, false);
    let film = |element: Value| {
        let scenes = json!({ "scenes": [{ "id": "a", "layout": "main", "length": 1, "clips": [clip(json!({}))] }] });
        with(project(&dir, (W, H), screen(W, H, json!({})), scenes), element)
    };
    let codes = |element: Value| told(&check(&film(element))).into_iter().map(|(code, ..)| code).collect::<Vec<_>>();
    assert_eq!(codes(marks(pin("clip", "c", 0.5))), [] as [&str; 0]);
    assert_eq!(codes(marks(pin("clip", "nobody", 0.5))), ["unknown-reference"]);
    assert_eq!(codes(marks(pin("video", "screen", 0.5))), ["kind-mismatch"]);
    let mut late = pin("clip", "c", 0.5);
    late["at"] = json!(9);
    assert_eq!(codes(marks(late)), ["surface-lost"]);
    let mut turned = pin("clip", "c", 0.5);
    turned["corners"].as_array_mut().unwrap().reverse();
    assert_eq!(codes(marks(turned)), ["out-of-range"]);
    let inside = json!({ "id": "around", "kind": "group", "w": 200, "h": 200, "children": [marks(pin("clip", "c", 0.5))] });
    assert_eq!(codes(inside), ["unsupported"]);
}

#[test]
fn a_pin_knows_its_clip_by_name() {
    let dir = TempDir::new();
    filmed(&dir, false);
    let scenes = json!({ "scenes": [{ "id": "a", "layout": "main", "length": 1, "clips": [clip(json!({}))],
        "elements": [{ "element": marks(pin("clip", "c", 0.5)) }] }] });
    let mut p = project(&dir, (W, H), screen(W, H, json!({})), scenes);
    let refused = apply(&mut p.clone(), &[Op::Remove { path: "script/scenes/a/clips/c".into() }]);
    assert!(matches!(refused, Err(OpError::InUse(_))));
    apply(&mut p, &[Op::Rename { path: "script/scenes/a/clips/c".into(), id: "street".into() }]).unwrap();
    assert_eq!(p.script["scenes"][0]["elements"][0]["element"]["pin"]["clip"], "street");
    assert_eq!(told(&check(&p)), []);
}

#[test]
fn a_corner_can_be_looked_at_closely() {
    let dir = TempDir::new();
    filmed(&dir, false);
    let look = |part| app::looked(dir.path(), "board.mp4", 0.5, 640, part);
    let size = |picture: &[u8]| {
        let file = dir.join("look.jpg");
        std::fs::write(&file, picture).unwrap();
        let media = agentframes::video::probe(&file).unwrap();
        (media.w, media.h)
    };
    assert_eq!(size(&look(None).unwrap().1), (W, H));
    let (told, picture) = look(Some([0.2, 0.3, 0.1, 0.1])).unwrap();
    assert_eq!((size(&picture), &told["area"]), ((W, H), &json!([0.2, 0.3, 0.1, 0.1])));
    for wrong in [[0.95, 0.0, 0.1, 0.1], [0.1, 0.1, 0.0, 0.1], [-0.1, 0.0, 0.5, 0.5]] {
        assert!(look(Some(wrong)).is_err(), "{wrong:?}");
    }
}

#[test]
fn what_moves_is_painted_as_large_as_what_rests() {
    let dir = TempDir::new();
    filmed(&dir, false);
    let film = |motion: Value| {
        let mut own = marks(pin("clip", "c", 1.2));
        own["motion"] = motion;
        let scenes = json!({ "scenes": [{ "id": "a", "layout": "main", "length": 2.5, "clips": [clip(json!({}))] }] });
        with(project(&dir, (W, H), screen(W, H, json!({})), scenes), own)
    };
    // Painted in another size with every frame, letters and edges would tremble while the camera comes closer.
    let shines = json!([{ "id": "m", "at": 0, "tracks": { "opacity": [[0, 0.9], [0.1, 1]], "x": [[0, 5], [0.1, 0]] } }]);
    let (moving, still) = (film(shines), film(json!([])));
    for time in [0.5, 1.3, 2.2] {
        let likeness = quick(&moving, time).likeness(&quick(&still, time));
        assert!(likeness > 60.0, "at {time} s: {likeness:.1} dB");
    }
}

/// A wall with two marks that a camera in the hand goes along, and for some frames a palm right before it.
fn room_filmed(dir: &TempDir) {
    static MADE: LazyLock<PathBuf> = LazyLock::new(|| {
        let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pins-room.mp4");
        // Pictures of all sizes on it, so that no part looks like another one.
        let chance = |n: u64| {
            (n.wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29).wrapping_mul(0xbf58_476d_1ce4_e5b9) >> 40) as f64 / (1u64 << 24) as f64
        };
        let pictures: Vec<[f64; 5]> = (0..90u64)
            .map(|i| {
                let one = |k: u64| chance(i * 8 + k + 1);
                [one(0) * 760.0 - 60.0, one(1) * 480.0 - 60.0, 14.0 + 70.0 * one(2), 14.0 + 50.0 * one(3), 40.0 + 170.0 * one(4)]
            })
            .collect();
        record(&file, 75, None, |n| {
            let (place, is_hidden) = (wall(n as f64 / 30.0), (30..36).contains(&n));
            let look = |x: f64, y: f64| -> [f64; 3] {
                if is_hidden {
                    return [240.0, 225.0, 225.0];
                }
                let (u, v) = (x - place.0, y - place.1);
                match [(200.0, 120.0, RED), (420.0, 200.0, BLUE)].into_iter().find(|(x, y, _)| (u - x).hypot(v - y) < ROUND) {
                    Some((.., color)) => color.map(f64::from),
                    None => {
                        let on = pictures.iter().rev().find(|[x, y, w, h, _]| u >= *x && v >= *y && u < x + w && v < y + h);
                        [on.map_or(110.0, |picture| picture[4]); 3]
                    }
                }
            };
            let mut rgb = Vec::with_capacity(W * H * 3);
            for i in 0..W * H {
                let (x, y) = ((i % W) as f64, (i / W) as f64);
                let four = [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)].map(|(a, b)| look(x + a, y + b));
                rgb.extend((0..3).map(|c| (four.iter().map(|look| look[c]).sum::<f64>() / 4.0).round() as u8));
            }
            Picture { w: W, h: H, rgb }
        });
        file
    });
    std::fs::copy(&*MADE, dir.join("board.mp4")).unwrap();
}

/// How far the wall has gone.
fn wall(t: f64) -> (f64, f64) {
    (20.0 * t + 4.0 * (t * 9.0).sin(), 6.0 * (t * 5.0).cos() - 8.0 * t)
}

#[test]
fn without_corners_it_hangs_in_the_room() {
    let dir = TempDir::new();
    room_filmed(&dir);
    let at = wall(0.5);
    let hanging = |more: Value| {
        // Over the filmed marks as they are at second 0.5.
        let dot = |id: &str, x: f64, y: f64, fill: &str| json!({ "id": id, "kind": "ellipse", "x": x, "y": y, "w": 2.0 * ROUND, "h": 2.0 * ROUND, "fill": fill });
        let children = json!([dot("one", 0.0, 0.0, "#00ff00"), dot("two", 220.0, 80.0, "#ff00ff")]);
        let mut pin = json!({ "clip": "c", "at": 0.5 });
        pin.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({ "id": "marks", "kind": "group", "x": 180.0 + at.0, "y": 100.0 + at.1, "w": 260, "h": 120, "children": children, "pin": pin })
    };
    let scenes = json!({ "scenes": [{ "id": "a", "layout": "main", "length": 2.5, "clips": [clip(json!({}))] }] });
    for more in [json!({}), json!({ "by": [0.1, 0.1, 0.8, 0.8] })] {
        let film = with(project(&dir, (W, H), screen(W, H, json!({})), scenes.clone()), hanging(more));
        let (frames, found) = export(&film);
        assert_eq!(told(&found), []);
        for (n, frame) in frames.iter().enumerate().filter(|(n, _)| !(29..37).contains(n)) {
            let now = wall(n as f64 / 30.0);
            near(frame.mark(GREEN), (200.0 + now.0, 120.0 + now.1), 1.5, &format!("frame {n}"));
            near(frame.mark(MAGENTA), (420.0 + now.0, 200.0 + now.1), 1.5, &format!("frame {n}"));
        }
        // It may be a little off, but it does not tremble.
        let off = |n: usize| {
            let (at, now) = (frames[n].mark(GREEN), wall(n as f64 / 30.0));
            (at.0 - now.0, at.1 - now.1)
        };
        for n in (1..29).chain(38..frames.len()) {
            near(off(n), off(n - 1), 0.7, &format!("frame {n} after the one before"));
        }
    }
}
