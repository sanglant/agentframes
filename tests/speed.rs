//! Videos and sounds that play faster and slower, measured in the frames and samples that come out.
mod common;

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;

use agentframes::app;
use agentframes::project::check::Severity;
use agentframes::project::history::Author;
use agentframes::project::pace::Frames;
use agentframes::project::ramp::Wish;
use agentframes::project::Project;
use common::filmed::*;
use common::{ffmpeg, write, TempDir};
use serde_json::{json, Value};

const W: usize = 320;
const H: usize = 180;
/// Frames of the recording, at 30 a second.
const COUNT: usize = 96;

/// Where the red mark is in a frame of the recording, also between two of them.
fn way(frame: f64) -> (f64, f64) {
    (26.0 + 2.8 * frame, 110.0)
}

/// Every frame has its number at the top, and a mark goes from left to right. The sound is 500 Hz for a second, then 900, then 1500.
fn numbered(dir: &TempDir) {
    static MADE: LazyLock<PathBuf> = LazyLock::new(|| {
        // Nothing ends a static, so a folder for temporary files would stay behind.
        let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join("speed-numbered.mp4");
        let sound = "aevalsrc='0.3*sin(2*PI*if(lt(t,1),500,if(lt(t,2),900,1500))*t)':s=48000";
        record(&file, COUNT, Some(sound), |n| Picture::textured(W, H).disc(way(n as f64), 14.0, RED).numbered(n));
        file
    });
    std::fs::copy(&*MADE, dir.join("numbered.mp4")).unwrap();
}

fn filled(id: &str, kind: &str, y: usize, more: Value) -> Value {
    let mut element = json!({ "id": id, "kind": kind, "x": 0, "y": y, "w": W, "h": H });
    element.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    element
}

/// A scene with one clip that fills the film.
fn one_clip(dir: &TempDir, seconds: f64, more: Value) -> Project {
    let mut clip = json!({ "id": "c", "slot": "screen", "src": "numbered.mp4" });
    clip.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    let scenes = json!([{ "id": "a", "layout": "main", "length": seconds, "clips": [clip] }]);
    project(dir, (W, H), json!([filled("screen", "clip", 0, json!({}))]), json!({ "scenes": scenes }))
}

/// The second of the file after so many have played, by adding up small steps of what is written: from each point to the next the
/// rate goes in a straight line over the seconds of the file.
fn reached(points: &[(f64, f64)], from: f64, played: f64) -> f64 {
    let rate = |at: f64| {
        let i = points.partition_point(|point| point.0 <= at);
        match (i.checked_sub(1).map(|i| points[i]), points.get(i)) {
            (None, Some(next)) => next.1,
            (Some(last), None) => last.1,
            (Some(a), Some(b)) => a.1 + (b.1 - a.1) * (at - a.0) / (b.0 - a.0),
            (None, None) => 1.0,
        }
    };
    let steps = (played * 20000.0).round() as usize;
    (0..steps).fold(from, |at, _| at + rate(at) / 20000.0)
}

/// Every frame shows that of the recording which belongs to its time; where one is about to change, either will do.
#[track_caller]
fn shows(pictures: &[Picture], what: &str, second: impl Fn(usize) -> f64) {
    for (n, picture) in pictures.iter().enumerate() {
        let (got, wanted) = (picture.number(), second(n) * 30.0);
        let fits = got == (wanted - 0.03).max(0.0) as usize || got == (wanted + 0.03) as usize;
        assert!(fits, "{what}, frame {n}: number {got} instead of {wanted:.2}");
    }
}

// ---------- Pictures

#[test]
fn one_speed_all_the_time() {
    let dir = TempDir::new();
    numbered(&dir);
    // Above a slow clip and one behind it that is as recorded, below a fast video.
    let clips = json!([
        { "id": "slow", "slot": "screen", "src": "numbered.mp4", "in": 1, "out": 1.5, "speed": 0.5 },
        { "id": "plain", "slot": "screen", "src": "numbered.mp4", "in": 0.2 }
    ]);
    let elements = json!([
        filled("screen", "clip", 0, json!({})),
        filled("v", "video", H, json!({ "src": "numbered.mp4", "in": 0.5, "to": 1.3, "speed": 2 }))
    ]);
    let scenes = json!([{ "id": "a", "layout": "main", "length": 1.6, "clips": clips }]);
    let mut p = project(&dir, (W, 2 * H), elements, json!({ "scenes": scenes }));
    let (pictures, found) = export(&p);
    assert_eq!((pictures.len(), found), (48, vec![]));
    let clip: Vec<Picture> = pictures.iter().map(|picture| picture.rows(0, H)).collect();
    let video: Vec<Picture> = pictures.iter().map(|picture| picture.rows(H, 2 * H)).collect();
    shows(&clip[..30], "the slow clip", |n| 1.0 + n as f64 / 60.0);
    shows(&clip[30..], "the clip behind it", |n| 0.2 + n as f64 / 30.0);
    shows(&video[..39], "the fast video", |n| 0.5 + n as f64 / 15.0);
    assert!(video[39].found(RED).is_none(), "it is over at its `to`");

    // At another rate than that of the recording.
    p.script["fps"] = json!(25);
    let (pictures, found) = export(&p);
    assert_eq!((pictures.len(), found), (40, vec![]));
    let clip: Vec<Picture> = pictures[..25].iter().map(|picture| picture.rows(0, H)).collect();
    shows(&clip, "the slow clip at 25 frames", |n| 1.0 + n as f64 / 50.0);
}

#[test]
fn a_ramp_follows_its_points() {
    let dir = TempDir::new();
    numbered(&dir);
    let points = [(0.6, 1.0), (1.2, 0.2), (1.6, 3.0)];
    let speed: Vec<Value> = points.iter().map(|(at, rate)| json!({ "at": at, "rate": rate, "ease": "none" })).collect();
    let p = one_clip(&dir, 2.0, json!({ "in": 0.3, "speed": speed }));
    let (pictures, found) = export(&p);
    assert_eq!((pictures.len(), found), (60, vec![]));
    shows(&pictures, "the ramp", |n| reached(&points, 0.3, n as f64 / 30.0));
    // The slowest and the fastest part are there at all.
    let steps: Vec<usize> = pictures.windows(2).map(|two| two[1].number() - two[0].number()).collect();
    assert!(steps.windows(3).any(|three| three.iter().all(|step| *step == 0)) && steps.contains(&3), "{steps:?}");

    // The picture in the editor, made in another way.
    for time in [0.0, 0.5, 0.9, 1.3, 1.9] {
        let (quick, exact) = (quick(&p, time), &pictures[(time * 30.0).round() as usize]);
        assert_eq!(quick.number(), exact.number(), "{time} s");
        near(quick.mark(RED), exact.mark(RED), 0.5, "the mark in the quick picture");
    }
}

#[test]
fn what_stands_between_two_frames() {
    let dir = TempDir::new();
    numbered(&dir);
    let of = |rate: f64, frames: &str| {
        let (pictures, found) = export(&one_clip(&dir, 0.8, json!({ "in": 0.5, "speed": { "rate": rate, "frames": frames } })));
        assert_eq!((pictures.len(), found), (24, vec![]));
        pictures
    };
    shows(&of(0.25, "sharp"), "repeated ones", |n| 0.5 + n as f64 / 120.0);

    // How light a block is when both frames are mixed.
    let mixed = |shares: &[(usize, f64)]| {
        let light = |number: usize| Picture::plain(W, BAND, GREY).numbered(number).blocks();
        let all: Vec<_> = shares.iter().map(|(number, share)| (light(*number), share)).collect();
        std::array::from_fn::<f64, BITS, _>(|bit| all.iter().map(|(blocks, share)| blocks[bit] * **share).sum())
    };
    let alike = |picture: &Picture, wanted: [f64; BITS], what: String| {
        let got = picture.blocks();
        assert!(got.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 0.02), "{what}: {got:.3?} instead of {wanted:.3?}");
    };
    for (n, picture) in of(0.25, "blend").iter().enumerate() {
        let (number, share) = (15 + n / 4, (n % 4) as f64 / 4.0);
        alike(picture, mixed(&[(number, 1.0 - share), (number + 1, share)]), format!("mixed ones, frame {n}"));
    }
    // Fast, it is all that passes, and nothing twice.
    for (n, picture) in of(3.0, "blend").iter().enumerate() {
        let first = 15 + 3 * n;
        let last = |number: usize| number.min(COUNT - 1);
        alike(picture, mixed(&[0, 1, 2].map(|more| (last(first + more), 1.0 / 3.0))), format!("the mean, frame {n}"));
    }
    // The mark goes on between the frames of the recording and stays whole.
    let whole = Picture::textured(W, H).disc(way(20.0), 14.0, RED).found(RED).unwrap().2;
    for (n, picture) in of(0.25, "flow").iter().enumerate() {
        let (x, y, size) = picture.found(RED).unwrap();
        near((x, y), way(15.0 + n as f64 / 4.0), 1.2, &format!("new ones, frame {n}"));
        assert!((0.8..1.2).contains(&(size / whole)), "frame {n}: {size} of {whole} pixels");
    }
}

/// A transition draws the clip before on, and cuts a scene into two for the engine; an element of the film shows in all of them.
#[test]
fn it_goes_on_over_cuts() {
    let dir = TempDir::new();
    numbered(&dir);
    let clip = |own: Value| {
        let mut clip = json!({ "id": "c", "slot": "screen", "src": "numbered.mp4" });
        clip.as_object_mut().unwrap().extend(own.as_object().unwrap().clone());
        json!([clip])
    };
    let slide = json!({ "kind": "slide", "length": 0.4, "ease": "none", "direction": "up" });
    let film = filled("over", "video", H, json!({ "src": "numbered.mp4", "in": 0.1, "from": 0.2, "to": 1.8, "speed": 1.5 }));
    let scenes = json!([
        { "id": "a", "layout": "main", "length": 1, "clips": clip(json!({ "in": 0.2, "speed": 0.5 })) },
        { "id": "b", "layout": "main", "length": 1, "clips": clip(json!({ "in": 1, "speed": 2 })), "transition": slide }
    ]);
    let p = project(&dir, (W, 2 * H), json!([filled("screen", "clip", 0, json!({}))]), json!({ "scenes": scenes, "elements": [film] }));
    let (pictures, found) = export(&p);
    assert_eq!((pictures.len(), found), (60, vec![]));
    let part = |n: usize, from: usize| pictures[n].rows(from, from + H);
    let over: Vec<Picture> = (6..54).map(|n| part(n, H)).collect();
    shows(&over, "the film's own video", |n| 0.1 + n as f64 / 20.0);
    let second: Vec<Picture> = (42..60).map(|n| part(n, 0)).collect();
    shows(&second, "the second clip", |n| 1.0 + (n + 12) as f64 / 15.0);
    // Both slide up over all of the film, so the old one shows its lower part and the mark in it.
    let whole = |n: usize| pictures[30 + n].rows(0, H);
    for n in 1..5 {
        let moved = 2.0 * H as f64 * n as f64 / 12.0;
        if 110.0 - moved < 16.0 {
            break;
        }
        let (x, y) = way(((0.2 + (30 + n) as f64 / 60.0) * 30.0 + 0.01).floor());
        near(whole(n).mark(RED), (x, y - moved), 0.6, "the first clip under the transition");
    }
}

#[test]
fn a_focus_counts_in_seconds_of_the_file() {
    let dir = TempDir::new();
    let still = |_: usize| Picture::textured(W, H).disc((100.0, 80.0), 10.0, GREEN).disc((130.0, 80.0), 10.0, BLUE);
    record(&dir.join("numbered.mp4"), COUNT, None, still);
    // Twice as large from second 1 to 2 of the file, which are 0.5 to 1 of the film.
    let focus = json!({ "on": { "box": [0.25, 0.25, 0.25, 0.25] }, "size": 0.5, "from": 1, "to": 2, "glide": 0 });
    let (pictures, found) = export(&one_clip(&dir, 1.5, json!({ "speed": 2, "focus": focus })));
    assert_eq!(found, []);
    for (n, picture) in pictures.iter().enumerate() {
        let apart = picture.mark(BLUE).0 - picture.mark(GREEN).0;
        let wanted = match n {
            0..=14 | 31.. => 30.0,
            16..=29 => 60.0,
            _ => continue,
        };
        assert!((apart - wanted).abs() < 1.0, "frame {n}: {apart}");
    }
}

#[test]
fn a_file_that_ends_too_early() {
    let dir = TempDir::new();
    numbered(&dir);
    // The file has 3.2 s, so 1.2 s from its second 2 on.
    assert_eq!(check(&one_clip(&dir, 2.4, json!({ "in": 2, "speed": 0.5 }))), []);
    let found = check(&one_clip(&dir, 2.0, json!({ "in": 2, "speed": 1 })));
    assert_eq!(told(&found), [("clip-too-short", "script/scenes/a/clips/c".to_string(), false)]);
    assert_eq!(check(&one_clip(&dir, 0.6, json!({ "in": 2, "speed": 2 }))), []);
    let found = check(&one_clip(&dir, 1.0, json!({ "in": 2, "speed": 2 })));
    assert_eq!(told(&found), [("clip-too-short", "script/scenes/a/clips/c".to_string(), false)]);
    assert!(found[0].message.contains("0.4 s are missing"), "{}", found[0].message);

    // A video element without an end shows as long as its file lasts.
    let video = filled("v", "video", 0, json!({ "src": "numbered.mp4", "in": 2, "speed": 2 }));
    let p = project(&dir, (W, H), json!([video]), json!({ "scenes": [{ "id": "a", "layout": "main", "length": 1 }] }));
    let (pictures, found) = export(&p);
    assert_eq!(found, []);
    shows(&pictures[..18], "a video without an end", |n| 2.0 + n as f64 / 15.0);
    assert!(pictures[18..].iter().all(|picture| picture.found(RED).is_none()));
}

#[test]
fn wrong_values_are_told_with_their_place() {
    let dir = TempDir::new();
    numbered(&dir);
    let errors = |clip: Value, video: Value, track: Value| {
        let with = |mut own: Value, speed: Value| {
            own["speed"] = speed;
            own
        };
        let clip = with(json!({ "id": "c", "slot": "screen", "src": "numbered.mp4" }), clip);
        let elements = json!([
            filled("screen", "clip", 0, json!({})),
            filled("v", "video", 0, with(json!({ "src": "numbered.mp4", "to": 0.5 }), video))
        ]);
        let track = with(json!({ "id": "m", "src": "numbered.mp4", "role": "music", "in": 0.1 }), track);
        let scenes = json!([{ "id": "a", "layout": "main", "length": 0.5, "clips": [clip] }]);
        let p = project(&dir, (W, H), elements, json!({ "scenes": scenes, "audio": [track] }));
        check(&p).into_iter().filter(|one| one.severity == Severity::Error).map(|one| one.path).collect::<Vec<_>>()
    };
    let none = Value::Null;
    assert_eq!(errors(none.clone(), none.clone(), none.clone()), Vec::<String>::new());
    for wrong in [
        json!(0),
        json!(-1),
        json!(20),
        json!("fast"),
        json!([]),
        json!([{ "at": 1 }]),
        json!([{ "at": 2, "rate": 1 }, { "at": 1, "rate": 2 }]),
        json!([{ "at": 0, "rate": 1 }, { "at": 1, "rate": 2, "ease": "spring(0.5)" }]),
        json!([{ "at": 0, "rate": 1, "speed": 2 }]),
        json!({ "rate": 0.5, "pitch": "high" }),
        json!({ "rate": 0.5, "frames": "smooth" }),
    ] {
        for (found, place) in [
            (errors(wrong.clone(), none.clone(), none.clone()), "script/scenes/a/clips/c"),
            (errors(none.clone(), wrong.clone(), none.clone()), "template/layouts/main/elements/v"),
            (errors(none.clone(), none.clone(), wrong.clone()), "script/audio/m"),
        ] {
            assert!(!found.is_empty() && found.iter().all(|path| path.starts_with(place)), "{wrong} at {place}: {found:?}");
        }
    }
}

// ---------- Sound

/// A film without pictures of its own, with these tracks and as loud as its files.
fn sounds(dir: &TempDir, seconds: f64, tracks: Value) -> Project {
    let scenes = json!([{ "id": "a", "layout": "main", "length": seconds }]);
    let elements = json!([filled("back", "rect", 0, json!({ "fill": "#444444" }))]);
    project(dir, (W, H), elements, json!({ "scenes": scenes, "audio": tracks, "master": null }))
}

/// 500 Hz for a second, then 900 for a second, then 1500.
fn three_tones(dir: &TempDir) {
    let graph = "aevalsrc='0.3*sin(2*PI*if(lt(t,1),500,if(lt(t,2),900,1500))*t)':d=3:s=48000";
    ffmpeg(&["-f", "lavfi", "-i", graph, "-c:a", "pcm_s24le", dir.join("tones.wav").to_str().unwrap()]);
}

/// Which of the tones is heard in a stretch, and that it is nearly alone and as loud as it was.
#[track_caller]
fn is_tone(sound: &[f32], hertz: f64, from: f64, to: f64) {
    let all = [250.0, 450.0, 500.0, 750.0, 900.0, 1000.0, 1500.0, 1800.0, 3000.0].map(|other| (other, tone(sound, other, from, to)));
    let own = tone(sound, hertz, from, to);
    let others = all.iter().filter(|(other, _)| (other - hertz).abs() > 1.0).map(|(_, high)| *high).fold(0.0, f64::max);
    assert!((0.22..0.38).contains(&own) && others < 0.06, "{hertz} Hz from {from} to {to}: {own:.3}, and {all:.3?}");
}

fn is_silent(sound: &[f32], from: f64, to: f64) -> bool {
    sound[(from * RATE as f64) as usize..(to * RATE as f64) as usize].iter().all(|sample| sample.abs() < 0.003)
}

#[test]
fn a_track_at_another_speed() {
    let dir = TempDir::new();
    three_tones(&dir);
    let track = |more: Value| {
        let mut track = json!({ "id": "m", "src": "tones.wav", "role": "effect", "at": 0.5, "fade_in": 0, "fade_out": 0 });
        track.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!([track])
    };
    // Twice as fast, each second takes half of one, and the pitch stays.
    let (fast, found) = heard(&sounds(&dir, 3.0, track(json!({ "speed": 2 }))));
    assert_eq!((fast.len(), found), (3 * RATE, vec![]));
    assert!(is_silent(&fast, 0.0, 0.49) && is_silent(&fast, 2.02, 3.0), "it lasts for 1.5 s");
    for (hertz, from) in [(500.0, 0.5), (900.0, 1.0), (1500.0, 1.5)] {
        is_tone(&fast, hertz, from + 0.06, from + 0.44);
    }
    // As on tape it goes up with the speed.
    let (tape, _) = heard(&sounds(&dir, 3.0, track(json!({ "speed": { "rate": 2, "pitch": "follow" } }))));
    assert!(is_silent(&tape, 0.0, 0.49) && is_silent(&tape, 2.02, 3.0));
    for (hertz, from) in [(1000.0, 0.5), (1800.0, 1.0), (3000.0, 1.5)] {
        is_tone(&tape, hertz, from + 0.02, from + 0.48);
    }
    // Slow, and only a part of the file.
    let (slow, _) = heard(&sounds(&dir, 3.0, track(json!({ "speed": 0.5, "in": 0.5, "out": 1.25 }))));
    is_tone(&slow, 500.0, 0.56, 1.44);
    is_tone(&slow, 900.0, 1.56, 1.94);
    assert!(is_silent(&slow, 2.02, 3.0), "it ends at its `out`");
    // A ramp from 1 to 2: a second at 1, then one of the file at 2.
    let points = json!([{ "at": 1, "rate": 1 }, { "at": 1, "rate": 2 }]);
    let (ramp, _) = heard(&sounds(&dir, 3.0, track(json!({ "speed": points }))));
    is_tone(&ramp, 500.0, 0.56, 1.44);
    is_tone(&ramp, 900.0, 1.56, 1.94);
    is_tone(&ramp, 1500.0, 2.06, 2.44);
    assert!(is_silent(&ramp, 2.52, 3.0));

    // Before the film begins some of it is over already, in seconds of the film.
    let (early, _) = heard(&sounds(&dir, 3.0, track(json!({ "speed": 2, "at": -0.75 }))));
    is_tone(&early, 900.0, 0.03, 0.22);
    is_tone(&early, 1500.0, 0.28, 0.72);
    assert!(is_silent(&early, 0.78, 3.0));
}

#[test]
fn a_loop_at_another_speed() {
    let dir = TempDir::new();
    three_tones(&dir);
    let track = json!([{ "id": "m", "src": "tones.wav", "role": "music", "loop": true, "speed": 2, "fade_in": 0, "fade_out": 0 }]);
    let (sound, _) = heard(&sounds(&dir, 6.0, track));
    // It lasts 1.5 s, of which a third is mixed with the start of the next round, so one begins every second.
    for round in 0..5 {
        let begin = f64::from(round);
        is_tone(&sound, 900.0, begin + 0.56, begin + 0.94);
    }
    assert!((0..120).all(|n| !is_silent(&sound, f64::from(n) * 0.05, f64::from(n) * 0.05 + 0.05)), "without gaps");
}

#[test]
fn the_sound_of_a_clip_goes_with_its_picture() {
    let dir = TempDir::new();
    numbered(&dir);
    let speed = json!([{ "at": 1, "rate": 1 }, { "at": 1, "rate": 0.5 }, { "at": 2, "rate": 0.5 }, { "at": 2, "rate": 2 }]);
    let mut p = one_clip(&dir, 3.0, json!({ "in": 0.5, "speed": speed, "sound": 0 }));
    p.script["master"] = Value::Null;
    let (pictures, found) = export(&p);
    assert_eq!(found, []);
    let sound = samples(&dir.join("out.mp4"));
    // Half a second at 1, two seconds for the next one, and then the rest twice as fast.
    for (hertz, frames, from, to) in [(500.0, 15..30, 0.04, 0.46), (900.0, 30..60, 0.56, 2.44), (1500.0, 60..96, 2.56, 2.96)] {
        is_tone(&sound, hertz, from, to);
        let seen = (((from + 0.02) * 30.0) as usize..(to * 30.0) as usize).map(|n| pictures[n].number()).collect::<Vec<_>>();
        assert!(seen.iter().all(|number| frames.contains(number)), "{hertz} Hz with {seen:?}");
    }
}

// ---------- Slow on the beat

/// A film with a slow walk through the recording and a click track, written to the folder.
fn to_music(dir: &TempDir) -> Project {
    numbered(dir);
    let file = |name: &str| dir.join(name).to_str().unwrap().to_string();
    // A click and a low hit every half second, from 0.25 on.
    let clicks = "aevalsrc='(0.7*sin(2*PI*70*t)+0.3*sin(2*PI*1800*t))*exp(-30*mod(t+0.25,0.5))*gte(t,0.25)':d=20:s=48000";
    ffmpeg(&["-f", "lavfi", "-i", clicks, "-c:a", "pcm_s16le", &file("clicks.wav")]);
    ffmpeg(&["-f", "lavfi", "-i", "sine=300:d=6:sample_rate=48000", "-c:a", "pcm_s16le", &file("flat.wav")]);
    let own = filled("v", "video", H, json!({ "src": "numbered.mp4", "in": 0.2, "from": 0.6, "to": 2.8 }));
    let scenes = json!([
        { "id": "first", "layout": "main", "length": 0.6, "clips": [{ "id": "c", "slot": "screen", "src": "numbered.mp4" }] },
        { "id": "a", "layout": "main", "length": 2.8, "elements": [{ "element": own }],
          "clips": [{ "id": "c", "slot": "screen", "src": "numbered.mp4", "in": 0.3 }] }
    ]);
    let tracks = json!([
        { "id": "beat", "src": "clicks.wav", "role": "music", "in": 0.2, "at": 0.05 },
        { "id": "flat", "src": "flat.wav", "role": "music", "in": 0.1, "volume": -60 }
    ]);
    let elements =
        json!([filled("screen", "clip", 0, json!({})), filled("fixed", "video", H, json!({ "src": "numbered.mp4", "to": 0.2 }))]);
    let p = project(dir, (W, 2 * H), elements, json!({ "scenes": scenes, "audio": tracks }));
    write(&p, dir.path());
    p
}

#[test]
fn velocity_is_slow_on_every_beat() {
    let dir = TempDir::new();
    to_music(&dir);
    let how = |slow: f64, every: usize| app::Velocity { slow, every, frames: Frames::Sharp };
    let plain = export(&Project::open(dir.path()).unwrap()).0;
    app::velocity(dir.path(), "a", "c", "beat", how(0.3, 1), None, Author::Agent).unwrap();
    app::velocity(dir.path(), "a", "v", "beat", how(0.3, 2), None, Author::Agent).unwrap();
    let p = Project::open(dir.path()).unwrap();
    let (pictures, found) = export(&p);
    assert_eq!(found.iter().filter(|one| one.severity == Severity::Error).count(), 0, "{found:?}");
    let numbers =
        |pictures: &[Picture], from: usize| pictures[18..].iter().map(|one| one.rows(from, from + H).number()).collect::<Vec<_>>();
    let (clip, before) = (numbers(&pictures, 0), numbers(&plain, 0));
    assert!(clip[0] == before[0] && clip.last().unwrap().abs_diff(*before.last().unwrap()) <= 1, "{clip:?} and {before:?}");
    // Frames of the recording that go by in 5 of the film. The beats are at 0.1, 0.6, 1.1 ... of the film.
    let passed = |numbers: &[usize], film: f64| {
        let middle = ((film - 0.6) * 30.0).round() as usize;
        numbers[middle + 2] - numbers[middle - 2]
    };
    for beat in [1.1, 1.6, 2.1, 2.6, 3.1] {
        assert!(passed(&clip, beat) <= 2, "on the beat at {beat} s it is slow: {clip:?}");
        assert!(passed(&clip, beat + 0.25 - 0.5) >= 5, "before it, it is fast: {clip:?}");
    }

    // The video shows from second 1.2 to 3.4 of the film, and is slow on every second beat of the music: 0.1, 1.1, 2.1 and 3.1.
    let video: Vec<usize> = pictures[36..].iter().take(66).map(|one| one.rows(H, 2 * H).number()).collect();
    let old: Vec<usize> = plain[36..].iter().take(66).map(|one| one.rows(H, 2 * H).number()).collect();
    assert!(video[0] == old[0] && video[65].abs_diff(old[65]) <= 1, "{video:?} and {old:?}");
    let passed = |film: f64| {
        let middle = ((film - 1.2) * 30.0).round() as usize;
        video[middle + 2] - video[middle - 2]
    };
    for (beat, is_slow) in [(1.6, false), (2.1, true), (2.6, false), (3.1, true)] {
        assert_eq!(passed(beat) <= 2, is_slow, "{beat} s: {video:?}");
    }
    // Once more changes nothing: it ends where it did.
    let speed = p.value("script/scenes/a/clips/c/speed").unwrap();
    app::velocity(dir.path(), "a", "c", "beat", how(0.3, 1), None, Author::Agent).unwrap();
    assert_eq!(Project::open(dir.path()).unwrap().value("script/scenes/a/clips/c/speed").unwrap(), speed);
}

#[test]
fn velocity_shows_as_much_of_a_fast_video_as_before() {
    let dir = TempDir::new();
    to_music(&dir);
    let end = |rate: Value, at: f64| {
        let points: Vec<(f64, f64)> =
            rate.as_array().unwrap().iter().map(|point| (point["at"].as_f64().unwrap(), point["rate"].as_f64().unwrap())).collect();
        // Rounded to a thousandth, so the last point can miss the end by a little.
        assert!((points.last().unwrap().0 - at).abs() < 0.01, "{points:?} should end at {at}");
    };
    // In at 0.2, twice as fast for 0.8 s of the film: up to second 1.8 of the file, and not to 1.0 as at its own speed.
    let v = "script/scenes/a/elements/v";
    let how = || app::Velocity { slow: 0.6, every: 1, frames: Frames::Sharp };
    let edit = |ops: Value| {
        let base = Project::open(dir.path()).unwrap().revision();
        app::edit(dir.path(), &base, ops, Author::Agent).unwrap()
    };
    edit(json!([{ "op": "set", "path": format!("{v}/speed"), "value": 2 }, { "op": "set", "path": format!("{v}/to"), "value": 1.4 }]));
    app::velocity(dir.path(), "a", "v", "beat", how(), None, Author::Agent).unwrap();
    end(Project::open(dir.path()).unwrap().value(&format!("{v}/speed/rate")).unwrap(), 1.8);
    // A clip that ends at a second of its file cannot show less of it, or what follows would move.
    let c = "script/scenes/a/clips/c";
    edit(json!([{ "op": "set", "path": format!("{c}/speed"), "value": 4 }, { "op": "set", "path": format!("{c}/out"), "value": 3.1 }]));
    let refused = app::velocity(dir.path(), "a", "c", "beat", how(), None, Author::Agent).unwrap_err();
    assert!(format!("{refused:#}").contains("a higher `slow`"), "{refused:#}");
}

#[test]
fn velocity_tells_what_is_missing() {
    let dir = TempDir::new();
    to_music(&dir);
    let refused = |scene: &str, video: &str, track: &str, slow: f64, every: usize| {
        let how = app::Velocity { slow, every, frames: Frames::Flow };
        format!("{:#}", app::velocity(dir.path(), scene, video, track, how, None, Author::Agent).unwrap_err())
    };
    for (message, words) in [
        (refused("a", "fixed", "beat", 0.4, 1), "belongs to the layout"),
        (refused("a", "c", "flat", 0.4, 1), "no beat can be heard"),
        (refused("a", "c", "drums", 0.4, 1), "no track \"drums\""),
        (refused("b", "c", "beat", 0.4, 1), "no scene \"b\""),
        (refused("a", "x", "beat", 0.4, 1), "no clip or video \"x\""),
        (refused("a", "c", "beat", 2.0, 1), "`slow` must be"),
        (refused("a", "c", "beat", 0.4, 0), "`every` must be"),
        (refused("a", "c", "beat", 0.4, 60), "no beat falls into this video"),
    ] {
        assert!(message.contains(words), "{message}");
    }
}

#[test]
fn velocity_over_the_command_line_and_mcp() {
    let dir = TempDir::new();
    to_music(&dir);
    let place = dir.path().to_str().unwrap();
    let run = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_agentframes")).args(args).output().unwrap();
    let speed = |id: &str| Project::open(dir.path()).unwrap().value(&format!("script/scenes/a/{id}/speed")).unwrap_or_default();
    assert_eq!(run(&["velocity", place, "a", "c"]).status.code(), Some(2), "without a track");
    assert_eq!(run(&["velocity", place, "a", "c", "--track", "beat", "--frames", "soft"]).status.code(), Some(2));
    assert_eq!(run(&["velocity", place, "a", "fixed", "--track", "beat"]).status.code(), Some(1));
    assert_eq!(speed("clips/c"), Value::Null);
    let out = run(&["velocity", place, "a", "c", "--track", "beat", "--slow", "0.5", "--frames", "blend"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let made = speed("clips/c");
    assert_eq!((&made["frames"], &made["rate"][0]["rate"], &made["rate"][0]["at"]), (&json!("blend"), &json!(0.5), &json!(0.3)));

    let mut child =
        Command::new(env!("CARGO_BIN_EXE_agentframes")).args(["mcp", place]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let (mut input, mut output) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
    let mut ask = |arguments: Value| {
        let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "velocity", "arguments": arguments } });
        writeln!(input, "{call}").unwrap();
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        let answer: Value = serde_json::from_str(&line).unwrap();
        (answer["result"]["isError"] == true, answer["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string())
    };
    let (is_wrong, message) = ask(json!({ "scene": "a", "video": "v" }));
    assert!(is_wrong && message.contains("`track` is missing"), "{message}");
    let (is_wrong, message) = ask(json!({ "scene": "a", "video": "v", "track": "beat", "every": 2 }));
    assert!(!is_wrong, "{message}");
    let made = speed("elements/v");
    assert_eq!((&made["frames"], &made["rate"][0]["rate"], &made["rate"][0]["at"]), (&json!("flow"), &json!(0.4), &json!(0.2)));
    drop(input);
    assert!(child.wait().unwrap().success());
}

// ---------- Ready curves, and a part at another speed

fn value(dir: &TempDir, path: &str) -> Value {
    Project::open(dir.path()).unwrap().value(path).unwrap_or_default()
}

#[test]
fn a_part_of_a_clip_is_slow_and_the_rest_as_before() {
    let dir = TempDir::new();
    numbered(&dir);
    let clips = json!([{ "id": "c", "slot": "screen", "src": "numbered.mp4", "in": 0.2, "out": 2.2 }, { "id": "d", "slot": "screen", "src": "numbered.mp4" }]);
    let scenes = json!([{ "id": "a", "layout": "main", "length": 3, "clips": clips }]);
    let p = project(&dir, (W, H), json!([filled("screen", "clip", 0, json!({}))]), json!({ "scenes": scenes }));
    write(&p, dir.path());
    let part = |after: &str| Wish::of(&json!({ "from": 1.2, "to": 1.5, "rate": 0.5, "soft": 0, "after": after })).unwrap();

    // The part takes 0.6 s instead of 0.3, so the clip behind it begins later, and the scene is longer.
    let told = app::speed(dir.path(), "c", None, &part("moves"), None, None, Author::Agent).unwrap();
    assert_eq!((&told["played"], &told["plays"], &told["frames"]), (&json!(2.0), &json!(2.3), &json!("flow")));
    assert_eq!((value(&dir, "script/scenes/a/length"), value(&dir, "script/scenes/a/clips/c/out")), (json!(3.3), json!(2.2)));
    let second = |n: usize| match n as f64 / 30.0 {
        t if t < 1.0 => 0.2 + t,
        t if t < 1.6 => 1.2 + (t - 1.0) / 2.0,
        t if t < 2.3 => 1.5 + t - 1.6,
        t => t - 2.3,
    };
    let told = app::speed(dir.path(), "c", Some("a"), &part("moves"), Some(Frames::Sharp), None, Author::Agent).unwrap();
    assert_eq!((&told["plays"], value(&dir, "script/scenes/a/length")), (&json!(2.3), json!(3.3)), "once more changes nothing");
    let (pictures, found) = export(&Project::open(dir.path()).unwrap());
    assert_eq!((pictures.len(), found), (99, vec![]));
    shows(&pictures, "the scene", second);

    // As long as before: it is over earlier in its file.
    write(&p, dir.path());
    app::speed(dir.path(), "c", None, &part("stays"), None, None, Author::Agent).unwrap();
    assert_eq!((value(&dir, "script/scenes/a/length"), value(&dir, "script/scenes/a/clips/c/out")), (json!(3), json!(1.9)));

    // Where the film shows more pictures than the recording has even at its own speed, a slow part gets new ones as well.
    let mut p = p;
    p.script["fps"] = json!(60);
    write(&p, dir.path());
    let frames = |rate: f64| {
        let wish = Wish::of(&json!({ "from": 1.2, "to": 1.5, "rate": rate })).unwrap();
        app::speed(dir.path(), "c", None, &wish, None, None, Author::Agent).unwrap()["frames"].clone()
    };
    assert_eq!((frames(2.0), frames(0.5)), (json!("sharp"), json!("flow")));
}

#[test]
fn what_follows_a_slow_part_moves() {
    let dir = TempDir::new();
    let p = to_music(&dir);
    let part = |from: f64, to: f64, rate: f64| Wish::of(&json!({ "from": from, "to": to, "rate": rate, "soft": 0 })).unwrap();
    let speed = |id: &str, scene: Option<&str>, wish: &Wish| app::speed(dir.path(), id, scene, wish, None, None, Author::Agent);
    // The video plays from 0.6 to 2.8 s of a scene of 2.8 s: it ends later, and so does the scene.
    speed("v", None, &part(1.0, 1.2, 0.5)).unwrap();
    assert_eq!((value(&dir, "script/scenes/a/elements/v/to"), value(&dir, "script/scenes/a/length")), (json!(3.0), json!(3.0)));
    // One that ends before its scene pushes nothing.
    write(&p, dir.path());
    speed("v", None, &part(1.0, 1.2, 2.0)).unwrap();
    assert_eq!((value(&dir, "script/scenes/a/elements/v/to"), value(&dir, "script/scenes/a/length")), (json!(2.7), json!(2.8)));
    // A track, which needs no scene and has no pictures.
    let told = speed("flat", None, &Wish::of(&json!({ "from": 2, "to": 3, "rate": 2, "soft": 0, "after": "stays" })).unwrap()).unwrap();
    assert_eq!((&told["frames"], value(&dir, "script/audio/flat/speed")[0]["at"].clone()), (&json!("sharp"), json!(2.0)));

    for (refused, words) in [
        (speed("c", None, &part(1.0, 1.2, 0.5)), "more than one \"c\""),
        (speed("x", None, &part(1.0, 1.2, 0.5)), "no clip, video or track \"x\""),
        (speed("c", Some("b"), &part(1.0, 1.2, 0.5)), "no scene \"b\""),
        (speed("fixed", Some("a"), &part(0.1, 0.2, 0.5)), "belongs to the layout"),
        (speed("c", Some("a"), &part(0.1, 0.2, 0.5)), "from second 0.3 to"),
    ] {
        let refused = format!("{:#}", refused.unwrap_err());
        assert!(refused.contains(words), "{refused}");
    }
}

#[test]
fn a_curve_ends_where_it_did() {
    let dir = TempDir::new();
    to_music(&dir);
    let plain = export(&Project::open(dir.path()).unwrap()).0;
    for curve in app::effects(None)["curves"].as_array().unwrap() {
        let wish = Wish::of(&json!({ "curve": curve["name"] })).unwrap();
        let told = app::speed(dir.path(), "c", Some("a"), &wish, Some(Frames::Sharp), None, Author::Agent).unwrap();
        assert_eq!(told["played"], told["plays"], "{curve}");
        let pictures = export(&Project::open(dir.path()).unwrap()).0;
        let (now, before) = (pictures.last().unwrap().rows(0, H).number(), plain.last().unwrap().rows(0, H).number());
        // A fast end goes over several frames of the recording in one of the film.
        assert!(pictures.len() == plain.len() && now.abs_diff(before) <= 6, "{curve}: {now} and {before}");
    }
}

#[test]
fn speed_over_the_command_line_and_mcp() {
    let dir = TempDir::new();
    to_music(&dir);
    let place = dir.path().to_str().unwrap();
    let run = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_agentframes")).args(args).output().unwrap();
    let code = |args: &[&str]| run(&[&["speed", place], args].concat()).status.code();
    assert_eq!(code(&["c"]), Some(2), "without a wish");
    assert_eq!(code(&["c", "--curve", "her", "--scene", "a"]), Some(2));
    assert_eq!(code(&["c", "--curve", "hero", "--frames", "soft", "--scene", "a"]), Some(2));
    assert_eq!(code(&["c", "--curve", "hero"]), Some(1), "two scenes have it");
    assert_eq!(code(&["c", "--curve", "hero", "--scene", "a", "--frames", "blend"]), Some(0));
    let made = value(&dir, "script/scenes/a/clips/c/speed");
    assert_eq!((&made["frames"], made["rate"].as_array().unwrap().len()), (&json!("blend"), 6));
    assert_eq!(code(&["v", "--curve", "[[0, 1], [1, 3, \"none\"]]", "--after", "stays"]), Some(0));
    assert_eq!(value(&dir, "script/scenes/a/elements/v/speed")["rate"][1]["ease"], "none");

    let mut child =
        Command::new(env!("CARGO_BIN_EXE_agentframes")).args(["mcp", place]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let (mut input, mut output) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
    let mut ask = |arguments: Value| {
        let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "speed", "arguments": arguments } });
        writeln!(input, "{call}").unwrap();
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        let answer: Value = serde_json::from_str(&line).unwrap();
        (answer["result"]["isError"] == true, answer["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string())
    };
    let (is_wrong, message) = ask(json!({ "id": "v", "from": 1 }));
    assert!(is_wrong && message.contains("`to` is missing"), "{message}");
    let (is_wrong, message) = ask(json!({ "id": "flat", "from": 1, "to": 2, "rate": 0.5 }));
    assert!(!is_wrong, "{message}");
    assert_eq!(value(&dir, "script/audio/flat/speed")[1], json!({ "at": 1.0, "rate": 0.5 }));
    drop(input);
    assert!(child.wait().unwrap().success());
}
