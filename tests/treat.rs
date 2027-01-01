//! What is done to sounds beside their volume: tone, sides, evenness, room, and where they end.
mod common;

use agentframes::app;
use agentframes::project::compile;
use agentframes::project::{sound, variant, Project};
use common::{ffmpeg, TempDir};
use serde_json::{json, Value};

const RATE: usize = 48000;

fn tone(dir: &TempDir, name: &str, graph: &str) {
    ffmpeg(&["-f", "lavfi", "-i", graph, "-c:a", "pcm_f32le", dir.join(name).to_str().unwrap()]);
}

fn film(dir: &TempDir, script: Value) -> Project {
    let mut all = json!({ "fps": 30, "languages": ["en"], "outputs": ["en-wide"], "formats": [{ "name": "wide", "w": 320, "h": 180 }] });
    all.as_object_mut().unwrap().extend(script.as_object().unwrap().clone());
    let clip = json!({ "id": "screen", "kind": "clip", "x": 0, "y": 0, "w": 320, "h": 180 });
    let template = json!({ "tokens": {}, "layouts": { "main": { "formats": ["wide"], "elements": [clip] } } });
    let p = Project { dir: dir.path().into(), script: all, template };
    common::write(&p, dir.path());
    p
}

fn scene(id: &str, length: f64) -> Value {
    json!({ "id": id, "layout": "main", "length": length })
}

/// The two sides of the finished sound.
fn heard(p: &Project) -> [Vec<f32>; 2] {
    let output = &variant::outputs(&p.script).unwrap()[0];
    let (compiled, found) = compile::compile(p, output);
    assert_eq!(found, []);
    let (file, found) = sound::mix(p, &p.typed(output).unwrap().0, &compiled.unwrap()).unwrap();
    assert!(found.iter().all(|finding| finding.code == "slow-start"), "{found:?}");
    sides(&ffmpeg(&["-i", p.dir.join(file.unwrap()).to_str().unwrap(), "-f", "f32le", "-"]))
}

fn sides(raw: &[u8]) -> [Vec<f32>; 2] {
    let all: Vec<f32> = raw.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
    [0, 1].map(|side| all.iter().skip(side).step_by(2).copied().collect())
}

/// Level of one frequency between two times in dB.
fn level(side: &[f32], hz: f64, from: f64, to: f64) -> f64 {
    let part = &side[(from * RATE as f64) as usize..(to * RATE as f64) as usize];
    let (mut a, mut b) = (0.0, 0.0);
    for (i, s) in part.iter().enumerate() {
        let (sin, cos) = (i as f64 / RATE as f64 * hz * std::f64::consts::TAU).sin_cos();
        (a, b) = (a + sin * f64::from(*s), b + cos * f64::from(*s));
    }
    20.0 * ((a * a + b * b).sqrt() * 2.0 / part.len() as f64 + 1e-9).log10()
}

fn lufs(sides: &[Vec<f32>; 2]) -> f64 {
    let both: Vec<f32> = sides[0].iter().zip(&sides[1]).flat_map(|(l, r)| [*l, *r]).collect();
    sound::loudness(&both).unwrap().unwrap().0
}

fn errors(script: Value) -> Vec<(String, String)> {
    let dir = TempDir::new();
    tone(&dir, "m.wav", "sine=f=300:d=2:r=48000");
    film(&dir, script);
    let told = app::check(dir.path(), None).unwrap();
    let all = told["findings"].as_array().unwrap().iter().filter(|found| found["severity"] == "error");
    all.map(|found| (found["code"].as_str().unwrap().into(), found["message"].as_str().unwrap().into())).collect()
}

#[test]
fn more_bass_at_the_same_loudness() {
    let dir = TempDir::new();
    tone(&dir, "m.wav", "aevalsrc='0.1*sin(2*PI*50*t)+0.1*sin(2*PI*1000*t)+0.1*sin(2*PI*12000*t)':d=6:s=48000");
    let of = |treat: Value, role: &str| {
        let track = json!({ "id": "m", "src": "m.wav", "role": role, "fade_in": 0, "fade_out": 0, "treat": treat });
        heard(&film(&dir, json!({ "scenes": [scene("a", 6.0)], "audio": [track] })))
    };
    let (plain, deep) = (of(json!({}), "music"), of(json!({ "tone": { "low": 8 } }), "music"));
    assert!((lufs(&plain) - lufs(&deep)).abs() < 0.2, "{} and {}", lufs(&plain), lufs(&deep));
    let apart = |sides: &[Vec<f32>; 2]| level(&sides[0], 50.0, 2.0, 5.0) - level(&sides[0], 1000.0, 2.0, 5.0);
    assert!((apart(&deep) - apart(&plain) - 7.5).abs() < 0.8, "{} and {}", apart(&plain), apart(&deep));
    let phone = of(json!({ "tone": "phone" }), "effect");
    assert!(level(&phone[0], 50.0, 2.0, 5.0) < level(&phone[0], 1000.0, 2.0, 5.0) - 30.0);
}

#[test]
fn a_microphone_on_one_side_is_heard_on_both() {
    let dir = TempDir::new();
    tone(&dir, "left.wav", "aevalsrc='0.2*sin(2*PI*500*t)|0':d=3:s=48000");
    let of = |treat: Value| {
        let track = json!({ "id": "m", "src": "left.wav", "role": "effect", "fade_in": 0, "treat": treat });
        heard(&film(&dir, json!({ "scenes": [scene("a", 3.0)], "audio": [track], "master": null })))
    };
    let at = |sides: &[Vec<f32>; 2]| [0, 1].map(|i| level(&sides[i], 500.0, 0.5, 1.5).max(-90.0).round());
    assert_eq!(at(&of(json!({}))), [-14.0, -90.0]);
    assert_eq!(at(&of(json!({ "channels": "left" }))), [-14.0, -14.0]);
    assert_eq!(at(&of(json!({ "channels": "swap" }))), [-90.0, -14.0]);
    assert_eq!(at(&of(json!({ "channels": "mono" }))), [-20.0, -20.0]);
    assert_eq!(at(&of(json!({ "channels": "left", "pan": 1 }))), [-90.0, -11.0]);
}

#[test]
fn a_clip_goes_on_over_a_cut_without_a_step() {
    let dir = TempDir::new();
    let picture =
        ["-f", "lavfi", "-i", "color=gray:s=320x180:r=30:d=6", "-f", "lavfi", "-i", "sine=f=90:d=6:r=48000", "-pix_fmt", "yuv420p"];
    let tags = ["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-c:a", "pcm_s16le"];
    ffmpeg(&[&picture[..], &tags[..], &[dir.join("c.mov").to_str().unwrap()]].concat());
    let of = |scenes: Value| heard(&film(&dir, json!({ "scenes": scenes, "master": null })));
    let part = |id: &str, from: f64, to: f64| {
        let sound = json!({ "volume": 0, "treat": { "tone": { "low": 6, "low_cut": 40 } } });
        let mut scene = scene(id, to - from);
        scene["clips"] = json!([{ "id": "c", "slot": "screen", "src": "c.mov", "in": from, "out": to, "sound": sound }]);
        scene
    };
    let (one, two) = (of(json!([part("a", 1.0, 5.0)])), of(json!([part("a", 1.0, 3.0), part("b", 3.0, 5.0)])));
    // At the cut each part has an edge of 10 ms, as without any treatment; around it both are the same.
    let apart = |from: f64, to: f64| {
        let at = |t: f64| (t * RATE as f64) as usize;
        one[0][at(from)..at(to)].iter().zip(&two[0][at(from)..at(to)]).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
    };
    assert!(apart(0.1, 1.98) < 1e-3 && apart(2.02, 3.9) < 1e-3, "{} and {}", apart(0.1, 1.98), apart(2.02, 3.9));
}

#[test]
fn a_loop_turns_where_it_did() {
    let dir = TempDir::new();
    tone(&dir, "loop.wav", "aevalsrc='0.3*sin(2*PI*400*t)*between(t,0.5,4)*(0.3+0.7*lt(mod(t,1),0.1))':d=5:s=48000");
    let of = |treat: Value| {
        let track = json!({ "id": "m", "src": "loop.wav", "role": "music", "loop": true, "treat": treat });
        heard(&film(&dir, json!({ "scenes": [scene("a", 20.0)], "audio": [track] })))
    };
    let (plain, treated) = (of(json!({})), of(json!({ "tone": { "mid": 1 }, "compress": 0.1 })));
    // Loud and quiet at the same moments over several turns.
    let steps =
        |sides: &[Vec<f32>; 2]| (0..190).map(|i| level(&sides[0], 400.0, i as f64 / 10.0, (i + 1) as f64 / 10.0)).collect::<Vec<_>>();
    let (a, b) = (steps(&plain), steps(&treated));
    let worst = a.iter().zip(&b).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
    assert!(worst < 2.5, "{worst}");
}

#[test]
fn effects_of_any_file_are_equally_loud() {
    let dir = TempDir::new();
    for (name, loud, long) in [("quiet.wav", 0.05, 0.3), ("loud.wav", 0.4, 0.6), ("short.wav", 0.1, 0.05)] {
        tone(&dir, name, &format!("aevalsrc='{loud}*sin(2*PI*700*t)':d={long}:s=48000"));
    }
    let track = |id: &str, at: f64, more: Value| {
        let mut track =
            json!({ "id": id, "src": format!("{id}.wav"), "role": "effect", "at": at, "fade_in": 0, "fade_out": 0, "level": "even" });
        track.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        track
    };
    let audio = json!([track("quiet", 1.0, json!({})), track("loud", 2.0, json!({})), track("short", 3.0, json!({}))]);
    let sides = heard(&film(&dir, json!({ "scenes": [scene("a", 4.0)], "audio": audio, "master": null })));
    let all = [1.0, 2.0, 3.0].map(|at| level(&sides[0], 700.0, at, at + 0.05));
    // A sine of -20 dB has an amplitude of -17. The quiet one is raised by 12 dB at most.
    assert!((all[1] + 17.0).abs() < 0.3 && (all[2] + 17.0).abs() < 0.3 && (all[0] + 17.0).abs() < 3.1, "{all:?}");
    let softer = json!([track("loud", 1.0, json!({ "volume": -6 }))]);
    let sides = heard(&film(&dir, json!({ "scenes": [scene("a", 4.0)], "audio": softer, "master": null })));
    assert!((level(&sides[0], 700.0, 1.0, 1.05) + 23.0).abs() < 0.3);
}

#[test]
fn music_stops_at_a_moment_of_a_scene() {
    let dir = TempDir::new();
    tone(&dir, "m.wav", "sine=f=400:d=4:r=48000");
    let of = |first: f64, more: Value| {
        let mut track =
            json!({ "id": "m", "src": "m.wav", "role": "music", "loop": true, "fade_out": 0.1, "until": { "scene": "b", "offset": 1 } });
        track.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let p = film(&dir, json!({ "scenes": [scene("a", first), scene("b", 4.0)], "audio": [track] }));
        let to = app::timeline(dir.path(), None).unwrap()["audio"][0]["to"].as_f64().unwrap();
        (heard(&p), to)
    };
    for first in [5.0, 8.0] {
        let (sides, to) = of(first, json!({}));
        assert!(level(&sides[0], 400.0, first + 0.5, first + 0.9) > -30.0 && level(&sides[0], 400.0, first + 1.01, first + 3.0) < -70.0);
        assert_eq!(to, first + 1.0);
    }
    let (sides, to) = of(1.0, json!({ "loop": false }));
    assert!(to == 2.0 && level(&sides[0], 400.0, 2.01, 3.0) < -70.0);
    let track = json!({ "id": "m", "src": "m.wav", "role": "music", "at": 3, "until": 2 });
    assert_eq!(errors(json!({ "scenes": [scene("a", 5.0)], "audio": [track] }))[0].0, "out-of-range");
}

#[test]
fn a_room_goes_on_after_the_sound_and_over_blocks() {
    let dir = TempDir::new();
    tone(&dir, "hit.wav", "aevalsrc='0.5*sin(2*PI*900*t)*exp(-t*20)':d=0.3:s=48000");
    let of = |at: f64, room: Value| {
        let track =
            json!({ "id": "h", "src": "hit.wav", "role": "effect", "at": at, "fade_in": 0, "fade_out": 0, "treat": { "room": room } });
        heard(&film(&dir, json!({ "scenes": [scene("a", 34.0)], "audio": [track], "master": null })))
    };
    let loud = |sides: &[Vec<f32>; 2], from: f64, to: f64| {
        let part = &sides[0][(from * RATE as f64) as usize..(to * RATE as f64) as usize];
        10.0 * (part.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / part.len() as f64 + 1e-12).log10()
    };
    // It ends just before the second block begins, and for comparison in the middle of the first one.
    let large = json!({ "size": 0.7, "amount": 0.6 });
    let (dry, over, inside) = (of(29.6, json!({ "amount": 0 })), of(29.6, large.clone()), of(14.6, large));
    assert!(loud(&dry, 29.95, 30.5) < -90.0 && loud(&over, 30.0, 30.5) > -50.0 && loud(&over, 33.5, 34.0) < -75.0);
    let at = |t: f64| (t * RATE as f64) as usize;
    for side in 0..2 {
        let pairs = over[side][at(29.5)..at(33.5)].iter().zip(&inside[side][at(14.5)..at(18.5)]);
        let worst = pairs.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(worst < 1e-3, "{worst}");
    }
}

#[test]
fn speech_is_clear_and_the_bass_stays() {
    let dir = TempDir::new();
    tone(&dir, "m.wav", "aevalsrc='0.1*sin(2*PI*60*t)+0.1*sin(2*PI*2000*t)':d=16:s=48000");
    tone(&dir, "v.wav", "aevalsrc='0.2*sin(2*PI*500*t)*between(t,4,8)':d=12:s=48000");
    std::fs::write(dir.join("v.json"), "[[4, 8, \"word\"]]").unwrap();
    let mut a = scene("a", 16.0);
    a["voice"] = json!({ "src": "v.wav", "timings": "v.json", "lead": 0, "tail": 0 });
    let of = |sound: Value| {
        heard(&film(
            &dir,
            json!({ "scenes": [a.clone()], "audio": [{ "id": "m", "src": "m.wav", "role": "music", "fade_out": 0 }], "sound": sound }),
        ))
    };
    let falls = |sides: &[Vec<f32>; 2], hz: f64| level(&sides[0], hz, 1.0, 3.0) - level(&sides[0], hz, 5.0, 7.0);
    let usual = of(json!({}));
    assert!((falls(&usual, 60.0) - 10.0).abs() < 0.5 && (falls(&usual, 2000.0) - 10.0).abs() < 0.5);
    let clear = of(json!({ "music": { "under_tone": -9 }, "under": -3 }));
    assert!(
        (falls(&clear, 60.0) - 3.2).abs() < 0.6 && (falls(&clear, 2000.0) - 12.0).abs() < 0.6,
        "{} {}",
        falls(&clear, 60.0),
        falls(&clear, 2000.0)
    );
}

#[test]
fn the_film_has_usual_values_and_each_sound_its_own() {
    let dir = TempDir::new();
    tone(&dir, "m.wav", "aevalsrc='0.1*sin(2*PI*50*t)+0.1*sin(2*PI*1000*t)':d=4:s=48000");
    let of = |treat: Value| {
        let track = json!({ "id": "m", "src": "m.wav", "role": "music", "treat": treat });
        let sides =
            heard(&film(&dir, json!({ "scenes": [scene("a", 4.0)], "audio": [track], "sound": { "music": { "tone": { "low": 7 } } } })));
        level(&sides[0], 50.0, 1.0, 3.0) - level(&sides[0], 1000.0, 1.0, 3.0)
    };
    let (usual, none, own) = (of(json!({})), of(json!({ "tone": "none" })), of(json!({ "tone": { "low": -6 }, "pan": 0.1 })));
    assert!(none.abs() < 0.3 && usual > 5.0 && own < -5.0, "{usual}, {none}, {own}");
}

#[test]
fn the_whole_film_keeps_its_loudness_with_a_tone_of_its_own() {
    let dir = TempDir::new();
    tone(&dir, "m.wav", "aevalsrc='0.3*sin(2*PI*50*t)*lt(mod(t,2),1)+0.1*sin(2*PI*1000*t)':d=40:s=48000");
    let track = json!({ "id": "m", "src": "m.wav", "role": "music" });
    let master = json!({ "lufs": -16, "peak": -1.5, "tone": { "low": 6 }, "compress": 0.5 });
    let script = json!({ "scenes": [scene("a", 40.0)], "audio": [track], "master": master });
    let p = film(&dir, script);
    let sides = heard(&p);
    let both: Vec<f32> = sides[0].iter().zip(&sides[1]).flat_map(|(l, r)| [*l, *r]).collect();
    let (lufs, peak) = sound::loudness(&both).unwrap().unwrap();
    assert!((lufs + 16.0).abs() < 0.3 && peak <= -1.45, "{lufs} LUFS, {peak} dBTP");
}

#[test]
fn a_slider_is_heard_before_it_is_kept() {
    let dir = TempDir::new();
    tone(&dir, "m.wav", "aevalsrc='0.1*sin(2*PI*50*t)+0.1*sin(2*PI*1000*t)':d=5:s=48000");
    let track = json!({ "id": "m", "src": "m.wav", "role": "music" });
    film(&dir, json!({ "scenes": [scene("a", 5.0)], "audio": [track] }));
    let before = std::fs::read(dir.join("script.json")).unwrap();
    let of = |ops: Value| {
        let told = app::sound_now(dir.path(), None, 0.0, ops).unwrap();
        let (rough, first) = app::rough_sound(dir.path(), told["src"].as_str().unwrap().rsplit('/').next().unwrap()).unwrap();
        let mut wav = Vec::new();
        rough.send(first, 0, rough.size(first), &mut wav).unwrap();
        let all: Vec<f32> = wav[44..].chunks_exact(4).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0).collect();
        level(&all, 50.0, 1.0, 4.0) - level(&all, 1000.0, 1.0, 4.0)
    };
    let plain = of(json!([]));
    let deep = of(json!([{ "op": "set", "path": "script/audio/m/treat", "value": { "tone": { "low": 9 } } }]));
    assert!(plain.abs() < 0.5 && (deep - 8.5).abs() < 1.0, "{plain} and {deep}");
    assert_eq!(std::fs::read(dir.join("script.json")).unwrap(), before);
    assert!(app::sound_now(dir.path(), None, 0.0, json!([{ "op": "set", "path": "script/audio/m/treat", "value": { "pan": 4 } }])).is_err());
}

#[test]
fn what_makes_no_sense_is_refused() {
    let with =
        |treat: Value| json!({ "scenes": [scene("a", 2.0)], "audio": [{ "id": "m", "src": "m.wav", "role": "music", "treat": treat }] });
    for (treat, says) in [
        (json!({ "pan": 2 }), "-1 to 1"),
        (json!({ "width": -1 }), "0 to 2"),
        (json!({ "compress": 3 }), "0 to 1"),
        (json!({ "tone": { "low": 40 } }), "-12 to 12"),
        (json!({ "tone": "loud" }), "clear-voice"),
        (json!({ "room": { "amount": 2 } }), "0 to 1"),
        (json!({ "channels": "both" }), "channels"),
        (json!({ "bass": 2 }), "bass"),
        (json!({ "under_tone": 3 }), "-24 to 0"),
    ] {
        let found = errors(with(treat.clone()));
        assert!(found.len() == 1 && found[0].1.contains(says), "{treat}: {found:?}");
    }
    assert_eq!(errors(with(json!({ "tone": "warm", "room": 0.2, "channels": "mono" }))), []);
}

#[test]
fn a_loop_from_a_longer_file_ends_when_it_is_told() {
    let dir = TempDir::new();
    tone(&dir, "m.wav", "sine=f=300:d=12:r=48000");
    let track = json!({ "id": "m", "src": "m.wav", "role": "music", "loop": true, "until": 3, "fade_out": 0.5 });
    let all = heard(&film(&dir, json!({ "scenes": [scene("a", 8.0)], "audio": [track] })));
    assert!(level(&all[0], 300.0, 1.0, 2.0) > -40.0 && level(&all[0], 300.0, 3.1, 7.5) < -90.0);
}

#[test]
fn a_short_hit_stays_as_loud_as_it_was() {
    let dir = TempDir::new();
    // Shorter than what a meter of loudness listens to at once.
    tone(&dir, "hit.wav", "aevalsrc='0.4*sin(2*PI*80*t)+0.1*sin(2*PI*1500*t)':d=0.3:s=48000");
    let of = |treat: Value| {
        let track = json!({ "id": "m", "src": "hit.wav", "role": "effect", "at": 0.5, "fade_in": 0, "fade_out": 0, "treat": treat });
        lufs(&heard(&film(&dir, json!({ "scenes": [scene("a", 2.0)], "audio": [track], "master": null }))))
    };
    let plain = of(json!({}));
    for treat in
        [json!({ "compress": 1 }), json!({ "tone": "deep" }), json!({ "tone": "deep", "compress": 0.5 }), json!({ "tone": "bright" })]
    {
        let own = of(treat.clone());
        assert!((own - plain).abs() < 1.0, "{treat}: {own} and {plain}");
    }
}
