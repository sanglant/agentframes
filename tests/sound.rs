mod common;

use std::path::Path;

use agentframes::project::check::Finding;
use agentframes::project::compile::{self, Compiled};
use agentframes::project::{sound, variant, Project};
use common::{ffmpeg, TempDir};
use serde_json::{json, Value};

const RATE: usize = 48000;

fn tone(dir: &TempDir, name: &str, graph: &str) {
    ffmpeg(&["-f", "lavfi", "-i", graph, "-c:a", "pcm_s24le", dir.join(name).to_str().unwrap()]);
}

fn project(dir: &TempDir, script: Value) -> Project {
    let mut all = json!({ "fps": 30, "languages": ["en"], "outputs": ["en-wide"], "formats": [{ "name": "wide", "w": 320, "h": 180 }] });
    all.as_object_mut().unwrap().extend(script.as_object().unwrap().clone());
    let clip = json!({ "id": "screen", "kind": "clip", "x": 0, "y": 0, "w": 320, "h": 180 });
    let template = json!({ "tokens": {}, "layouts": { "main": { "formats": ["wide"], "elements": [clip] } } });
    Project { dir: dir.path().into(), script: all, template }
}

fn scene(id: &str, length: Value) -> Value {
    json!({ "id": id, "layout": "main", "length": length })
}

fn mix(p: &Project) -> (Option<String>, Vec<Finding>, Compiled) {
    let output = &variant::outputs(&p.script).unwrap()[0];
    let (compiled, found) = compile::compile(p, output);
    assert_eq!(found, []);
    let compiled = compiled.unwrap();
    let (file, found) = sound::mix(p, &p.typed(output).unwrap().0, &compiled).unwrap();
    (file, found, compiled)
}

/// The two sides of the finished sound.
fn heard(p: &Project) -> [Vec<f32>; 2] {
    let (file, found, _) = mix(p);
    assert_eq!(found, []);
    let file = p.dir.join(file.unwrap());
    let raw = ffmpeg(&["-i", file.to_str().unwrap(), "-f", "f32le", "-"]);
    let all: Vec<f32> = raw.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
    [0, 1].map(|side| all.iter().skip(side).step_by(2).copied().collect())
}

/// Level between two times in dB.
fn level(side: &[f32], from: f64, to: f64) -> f64 {
    let part = &side[(from * RATE as f64) as usize..(to * RATE as f64) as usize];
    let mean = part.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / part.len() as f64;
    10.0 * (mean + 1e-12).log10()
}

/// A voice that speaks in the given spans of seconds, with word timings.
fn voice(dir: &TempDir, name: &str, seconds: f64, spans: &[(f64, f64)]) -> Value {
    let on: Vec<String> = spans.iter().map(|(a, b)| format!("between(t,{a},{b})")).collect();
    tone(dir, &format!("{name}.wav"), &format!("aevalsrc='0.2*sin(2*PI*300*t)*({})':d={seconds}:s=48000", on.join("+")));
    let words: Vec<Value> = spans.iter().enumerate().map(|(i, (a, b))| json!([a, b, format!("word{i}")])).collect();
    std::fs::write(dir.join(&format!("{name}.json")), json!(words).to_string()).unwrap();
    json!({ "src": format!("{name}.wav"), "timings": format!("{name}.json"), "lead": 0, "tail": 0 })
}

#[test]
fn master_level_and_music_under_speech() {
    let dir = TempDir::new();
    let voice = voice(&dir, "v", 14.0, &[(5.0, 7.0), (9.0, 10.0)]);
    tone(&dir, "music.wav", "aevalsrc='0.4*sin(2*PI*2000*t)':d=20:s=48000");
    let mut a = scene("a", json!("voice"));
    a["voice"] = voice;
    let p = project(&dir, json!({ "scenes": [a], "audio": [{ "id": "m", "src": "music.wav", "role": "music" }] }));
    let sides = heard(&p);
    let both: Vec<f32> = sides[0].iter().zip(&sides[1]).flat_map(|(l, r)| [*l, *r]).collect();
    let (lufs, peak) = sound::loudness(&both).unwrap().unwrap();
    assert!((lufs + 14.0).abs() <= 0.3 && peak <= -1.0 + 0.05, "{lufs} LUFS, {peak} dBTP");

    // Between the two words nobody speaks, but the pause is too short for the music to come back.
    let (alone, pause, after) = (level(&sides[0], 1.0, 3.5), level(&sides[0], 7.3, 8.7), level(&sides[0], 11.5, 13.0));
    assert!((9.0..=11.0).contains(&(alone - pause)), "{alone} alone, {pause} in the pause");
    assert!((level(&sides[0], 7.3, 8.0) - level(&sides[0], 8.0, 8.7)).abs() < 0.2);
    assert!((alone - after).abs() < 0.5, "{alone} before, {after} after");
}

#[test]
fn a_steady_level_in_pauses_between_scenes() {
    let talk = |b: f64| vec![(1.0, 2.0, "a".to_string()), (b, b + 1.0, "b".to_string())];
    let short = sound::music_level(&talk(5.5), 12 * RATE, -10.0);
    let at = |levels: &[f32], t: f64| 20.0 * f64::from(levels[(t * RATE as f64) as usize]).log10();
    assert!((at(&short, 4.0) + 10.0).abs() < 0.01, "a short pause keeps the music down");
    let long = sound::music_level(&talk(7.0), 12 * RATE, -10.0);
    assert!(at(&long, 4.5).abs() < 0.01, "a long one lets it come back");
    assert!(at(&long, 0.1).abs() < 0.01 && at(&long, 9.5).abs() < 0.01);
}

#[test]
fn in_point_fades_and_sides() {
    let dir = TempDir::new();
    // Left is silent, right grows with time.
    tone(&dir, "right.wav", "aevalsrc='0|0.1*floor(t)*sin(2*PI*440*t)':d=8:s=48000");
    let track = json!({ "id": "m", "src": "right.wav", "role": "music", "in": 1.9, "fade_in": 0.05, "fade_out": 0.5 });
    let p = project(&dir, json!({ "scenes": [scene("a", json!(4))], "audio": [track], "master": null }));
    let [left, right] = heard(&p);
    assert_eq!((left.len(), right.len()), (4 * RATE, 4 * RATE));
    assert!(left.iter().all(|s| s.abs() < 1e-4), "the left side stays silent");
    // Source seconds 1 and 2 have amplitudes 0.1 and 0.2; the change comes 0.1 s into the film.
    let db = |amplitude: f64| 20.0 * (amplitude / 2f64.sqrt()).log10();
    assert!((level(&right, 0.06, 0.09) - db(0.1)).abs() < 1.0);
    assert!((level(&right, 0.12, 1.0) - db(0.2)).abs() < 0.5);
    assert!(right[0].abs() < 1e-3 && right[4 * RATE - 1].abs() < 1e-3);
    assert!(level(&right, 3.9, 4.0) < level(&right, 3.2, 3.4) - 6.0, "it fades out before the film ends");
}

#[test]
fn a_loop_has_no_gaps() {
    let dir = TempDir::new();
    tone(&dir, "short.wav", "aevalsrc='0.3*sin(2*PI*500*t)*between(t,0.25,9.5)':d=10:s=48000");
    let track = json!({ "id": "m", "src": "short.wav", "role": "music", "loop": true, "fade_out": 0 });
    let p = project(&dir, json!({ "scenes": [scene("a", json!(25))], "audio": [track], "master": null }));
    let [left, _] = heard(&p);
    let quiet = (0..24 * 20).filter(|i| level(&left, *i as f64 / 20.0, *i as f64 / 20.0 + 0.05) < -50.0).count();
    assert_eq!(quiet, 0);
}

#[test]
fn an_effect_follows_its_scene_and_clip_sound_needs_asking() {
    let dir = TempDir::new();
    tone(&dir, "ping.wav", "sine=f=900:d=0.2:r=48000");
    let clip = dir.join("clip.mp4");
    ffmpeg(&["-f", "lavfi", "-i", "color=red:s=320x180:r=30:d=3", "-f", "lavfi", "-i", "sine=f=200:d=3", clip.to_str().unwrap()]);
    let film = |length: f64, sound: Value| {
        let mut b = scene("b", json!(2));
        b["clips"] = json!([{ "id": "c1", "slot": "screen", "src": "clip.mp4" }]);
        if !sound.is_null() {
            b["clips"][0]["sound"] = sound;
        }
        let ping = json!({ "id": "p", "src": "ping.wav", "role": "effect", "at": { "scene": "b", "offset": 0.5 } });
        project(&dir, json!({ "scenes": [scene("a", json!(length)), b], "audio": [ping], "master": null }))
    };
    for length in [1.0, 2.0] {
        let [left, _] = heard(&film(length, Value::Null));
        assert!(level(&left, length + 0.3, length + 0.48) < -80.0 && level(&left, length + 0.52, length + 0.68) > -40.0);
        assert!(level(&left, length + 1.0, length + 1.8) < -80.0, "a clip is silent unless `sound` is set");
    }
    let [left, _] = heard(&film(1.0, json!(-6)));
    let [full, _] = heard(&film(1.0, json!(0)));
    let (quiet, loud) = (level(&left, 2.0, 2.9), level(&full, 2.0, 2.9));
    assert!((loud - quiet - 6.0).abs() < 0.2, "{loud} and {quiet}");
}

#[test]
fn tracks_that_cannot_be_used() {
    let dir = TempDir::new();
    tone(&dir, "ping.wav", "sine=d=1:r=48000");
    std::fs::write(dir.join("junk.wav"), "no sound").unwrap();
    let tracks = json!([
        { "id": "gone", "src": "gone.wav", "role": "music" },
        { "id": "junk", "src": "junk.wav", "role": "music" },
        { "id": "late", "src": "ping.wav", "role": "effect", "in": 5 },
        { "id": "lost", "src": "ping.wav", "role": "effect", "at": { "scene": "nowhere" } },
    ]);
    let (file, found, _) = mix(&project(&dir, json!({ "scenes": [scene("a", json!(1))], "audio": tracks })));
    let codes: Vec<_> = found.iter().map(|f| (f.code, f.path.as_str())).collect();
    let at = ["gone", "junk", "late", "lost"].map(|id| format!("script/audio/{id}"));
    let want = ["missing-file", "invalid-value", "out-of-range", "unknown-reference"];
    assert_eq!(codes, want.iter().copied().zip(at.iter().map(String::as_str)).collect::<Vec<_>>());
    assert!(file.is_none() && found.iter().all(|f| f.fix.is_some()));
}

#[test]
fn made_once() {
    let dir = TempDir::new();
    tone(&dir, "ping.wav", "sine=d=1:r=48000");
    let film = |volume: f64| {
        let track = json!({ "id": "p", "src": "ping.wav", "role": "effect", "volume": volume });
        project(&dir, json!({ "scenes": [scene("a", json!(1))], "audio": [track] }))
    };
    let changed = |file: &str| std::fs::metadata(dir.path().join(Path::new(file))).unwrap().modified().unwrap();
    let first = mix(&film(0.0)).0.unwrap();
    let time = changed(&first);
    assert_eq!(mix(&film(0.0)).0.as_ref(), Some(&first));
    assert_eq!(changed(&first), time);
    assert_ne!(mix(&film(-3.0)).0.unwrap(), first);
    assert_eq!(mix(&project(&dir, json!({ "scenes": [scene("a", json!(1))] }))).0, None);
}

#[test]
fn a_track_that_is_written_as_notes() {
    let dir = TempDir::new();
    // Beat 0 lies at 1 s, so the blows are at 0.5, 1 and 2 s of the track, which begins at 0.25 s.
    let synth = json!({ "bpm": 120, "zero": 1, "length": 3, "parts": [{ "sound": "kick", "at": -1, "step": 1, "notes": "xx.x" }] });
    let track = |synth: Value| json!({ "id": "beat", "role": "effect", "at": 0.25, "synth": synth });
    let film = |audio: Value| project(&dir, json!({ "master": null, "scenes": [scene("a", json!(4))], "audio": [audio] }));
    let [left, right] = heard(&film(track(synth.clone())));
    for at in [0.75, 1.25, 2.25] {
        assert!(level(&left, at, at + 0.1) > -20.0 && level(&right, at - 0.06, at - 0.01) < -60.0, "{at}");
    }
    // A track has one of the two, and a fault in the notes names its place.
    let told = |audio: Value| {
        let p = film(audio);
        let found = p.typed(&variant::outputs(&p.script).unwrap()[0]).err().unwrap_or_default();
        found.into_iter().map(|finding| (finding.code, finding.path)).collect::<Vec<_>>()
    };
    let mut both = track(synth);
    both["src"] = json!("a.wav");
    assert_eq!(told(both), [("invalid-value", "script/audio/beat".to_string())]);
    assert_eq!(told(json!({ "id": "beat", "role": "effect" })), [("invalid-value", "script/audio/beat".to_string())]);
    let wrong = json!({ "parts": [{ "sound": "gong" }] });
    assert_eq!(told(track(wrong)), [("out-of-range", "script/audio/beat/synth".to_string())]);
}

/// Somebody who plays a long film before all of it is mixed hears nearly the same, from the block on in which they are.
#[test]
fn a_rough_mix_sounds_like_the_careful_one() {
    let dir = TempDir::new();
    let voice = voice(&dir, "v", 80.0, &[(5.0, 9.0), (33.0, 41.0), (62.0, 70.0)]);
    tone(&dir, "music.wav", "aevalsrc='0.4*sin(2*PI*900*t)|0.3*sin(2*PI*700*t)':d=17:s=48000");
    tone(&dir, "ping.wav", "sine=f=1500:d=2:r=48000");
    let mut a = scene("a", json!("voice"));
    a["voice"] = voice;
    let music = json!({ "id": "m", "src": "music.wav", "role": "music", "loop": true });
    let ping = json!({ "id": "p", "src": "ping.wav", "role": "effect", "at": 59 });
    let p = project(&dir, json!({ "scenes": [a], "audio": [music, ping] }));
    let output = &variant::outputs(&p.script).unwrap()[0];
    let compiled = compile::compile(&p, output).0.unwrap();
    let script = p.typed(output).unwrap().0;
    let rough = || {
        let rough = sound::rough(&p, &script, &compiled, 45.0).unwrap().unwrap();
        assert_eq!(rough.ready(45.0).unwrap(), 1, "it begins with the second block");
        let mut wav = Vec::new();
        rough.send(1, 0, u64::MAX / 2, &mut wav).unwrap();
        assert_eq!((wav.len() as u64, wav.len()), (rough.size(1), 44 + 50 * RATE * 4));
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize, wav.len() - 44);
        wav[44..].chunks_exact(4).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0).collect::<Vec<f32>>()
    };
    let first = rough();
    let [careful, _] = heard(&p);
    let careful = &careful[30 * RATE..];
    for second in 0..49 {
        let [a, b] = [&first, careful].map(|side| level(side, f64::from(second), f64::from(second) + 1.0));
        assert!((a - b).abs() < 3.0, "second {}: {a} dB at once, {b} dB in the end", 30 + second);
    }
    // Now the levels of the film are known, and only the files have been read less exactly.
    let apart: Vec<f32> = rough().iter().zip(careful).map(|(a, b)| a - b).collect();
    assert!(level(&apart, 0.0, 49.9) < level(careful, 0.0, 49.9) - 40.0, "{} dB apart", level(&apart, 0.0, 49.9));
}
