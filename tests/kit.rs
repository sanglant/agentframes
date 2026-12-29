//! What was taken over from youtube-film-kit: sound by role, looks, outlines, pacing, pauses, beats, subtitles and speech.
mod common;

use std::path::Path;
use std::process::Command;

use agentframes::app;
use agentframes::project::history::Author;
use agentframes::project::listen;
use common::{ffmpeg, pixel, TempDir};
use serde_json::{json, Value};

const RATE: usize = 48000;

/// A film with one clip slot over the whole picture and what `script` and `template` add.
fn film(dir: &TempDir, script: Value, template: Value) {
    let mut all = json!({ "fps": 30, "languages": ["en"], "outputs": ["en-wide"], "formats": [{ "name": "wide", "w": 320, "h": 180 }] });
    all.as_object_mut().unwrap().extend(script.as_object().unwrap().clone());
    let clip = json!({ "id": "screen", "kind": "clip", "x": 0, "y": 0, "w": 320, "h": 180 });
    let mut look = json!({ "tokens": {}, "layouts": { "main": { "formats": ["wide"], "elements": [clip] } } });
    look.as_object_mut().unwrap().extend(template.as_object().unwrap().clone());
    std::fs::write(dir.join("script.json"), all.to_string()).unwrap();
    std::fs::write(dir.join("template.json"), look.to_string()).unwrap();
}

fn tone(dir: &TempDir, name: &str, graph: &str) {
    ffmpeg(&["-f", "lavfi", "-i", graph, "-c:a", "pcm_s24le", dir.join(name).to_str().unwrap()]);
}

fn clip(dir: &TempDir, name: &str, picture: &str, sound: &str, seconds: f64) {
    let picture = format!("{picture}:s=320x180:r=30:d={seconds}");
    let args = ["-f", "lavfi", "-i", &picture, "-f", "lavfi", "-i", sound, "-t", &seconds.to_string(), "-pix_fmt", "yuv420p"];
    let tags = ["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-c:a", "pcm_s16le"];
    let scale = ["-vf", "scale=out_color_matrix=bt709", dir.join(name).to_str().unwrap()].map(String::from);
    let all: Vec<String> = args.iter().chain(&tags).map(|s| s.to_string()).chain(scale).collect();
    ffmpeg(&all);
}

fn codes(dir: &TempDir) -> Vec<String> {
    let told = app::check(dir.path(), None).unwrap();
    assert_eq!(told["errors"], 0, "{told:#}");
    told["findings"].as_array().unwrap().iter().map(|finding| finding["code"].as_str().unwrap().into()).collect()
}

/// The sound of the finished film, from its middle channel.
fn heard(dir: &TempDir) -> Vec<f32> {
    let how = agentframes::project::film::Export { encoder: "lossless".into(), ..Default::default() };
    let told = app::render(dir.path(), None, None, &how, &|_| ()).unwrap();
    let raw = ffmpeg(&["-i", told["films"][0]["file"].as_str().unwrap(), "-ac", "1", "-ar", "48000", "-f", "f32le", "-"]);
    raw.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect()
}

/// Level of one frequency between two times in dB.
fn level(sound: &[f32], hz: f64, from: f64, to: f64) -> f64 {
    let part = &sound[(from * RATE as f64) as usize..(to * RATE as f64) as usize];
    let (mut a, mut b) = (0.0, 0.0);
    for (i, s) in part.iter().enumerate() {
        let (sin, cos) = (i as f64 / RATE as f64 * hz * std::f64::consts::TAU).sin_cos();
        (a, b) = (a + sin * f64::from(*s), b + cos * f64::from(*s));
    }
    20.0 * (a.hypot(b) / part.len() as f64 + 1e-9).log10()
}

#[test]
fn speech_in_a_clip_lowers_the_music() {
    let dir = TempDir::new();
    clip(&dir, "talk.mkv", "color=gray", "aevalsrc='0.05*sin(2*PI*300*t)*between(t,6,9)':d=20:s=48000", 20.0);
    tone(&dir, "music.wav", "aevalsrc='0.4*sin(2*PI*2000*t)':d=20:s=48000");
    let scene = |sound: Value| json!([{ "id": "a", "layout": "main", "length": 20, "clips": [{ "id": "c1", "slot": "screen", "src": "talk.mkv", "sound": sound }] }]);
    let music = json!([{ "id": "m", "src": "music.wav", "role": "music" }]);
    film(&dir, json!({ "scenes": scene(json!("speech")), "audio": music }), json!({}));
    let sound = heard(&dir);
    let fall = level(&sound, 2000.0, 1.0, 3.0) - level(&sound, 2000.0, 7.0, 8.5);
    assert!((8.0..12.0).contains(&fall), "the music went down by {fall} dB");
    assert!(level(&sound, 300.0, 7.0, 8.5) > level(&sound, 2000.0, 7.0, 8.5) + 6.0, "a quiet speaker is brought up");

    film(&dir, json!({ "scenes": scene(json!(0)), "audio": music }), json!({}));
    let sound = heard(&dir);
    assert!((level(&sound, 2000.0, 1.0, 3.0) - level(&sound, 2000.0, 7.0, 8.5)).abs() < 1.0, "a plain volume means nothing to the music");
}

#[test]
fn an_effect_may_be_held_back_at_the_cut() {
    let dir = TempDir::new();
    tone(&dir, "long.wav", "sine=f=900:d=3:r=48000");
    let film_with = |carry: Value| {
        let mut track = json!({ "id": "e", "src": "long.wav", "role": "effect", "at": 1 });
        if !carry.is_null() {
            track["carry"] = carry;
        }
        let scenes = json!([{ "id": "a", "layout": "main", "length": 2 }, { "id": "b", "layout": "main", "length": 4 }]);
        film(&dir, json!({ "scenes": scenes, "audio": [track], "master": null }), json!({}));
    };
    film_with(Value::Null);
    assert_eq!(codes(&dir), ["sound-over-cut"]);
    film_with(json!(true));
    assert_eq!(codes(&dir), Vec::<String>::new());
    assert!(level(&heard(&dir), 900.0, 2.5, 3.5) > -40.0);
    film_with(json!(false));
    assert_eq!(codes(&dir), Vec::<String>::new());
    let sound = heard(&dir);
    assert!(level(&sound, 900.0, 1.2, 1.7) > -40.0 && level(&sound, 900.0, 2.1, 3.5) < -70.0);
}

#[test]
fn looks_change_colours_but_not_black_and_white() {
    let dir = TempDir::new();
    for (name, colour) in [("red", "0xb04030"), ("white", "white"), ("black", "black")] {
        clip(&dir, &format!("{name}.mkv"), &format!("color={colour}"), "anullsrc=r=48000", 1.0);
    }
    let shown = |name: &str, film_look: Value, own: Value| {
        let mut one = json!({ "id": "c1", "slot": "screen", "src": format!("{name}.mkv") });
        if !own.is_null() {
            one["look"] = own;
        }
        let mut script = json!({ "scenes": [{ "id": "a", "layout": "main", "length": 1, "clips": [one] }] });
        if !film_look.is_null() {
            script["look"] = film_look;
        }
        film(&dir, script, json!({}));
        let told = app::frames(dir.path(), None, &[0.5], &dir.join("frames")).unwrap();
        pixel(Path::new(told["frames"][0]["file"].as_str().unwrap()), 160, 90)
    };
    let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 3);
    let plain = shown("red", Value::Null, Value::Null);
    assert!(near(plain, [0xb0, 0x40, 0x30]), "{plain:?}");
    let grey = shown("red", json!("mono"), Value::Null);
    assert!(grey[0].abs_diff(grey[1]) <= 3 && grey[1].abs_diff(grey[2]) <= 3, "{grey:?}");
    assert_eq!(shown("red", json!("mono"), json!("none")), plain);
    let warm = shown("red", Value::Null, json!({ "warmth": 1 }));
    assert!(warm[2] < plain[2] && warm[0] > plain[0], "{warm:?}");
    for look in ["subtle", "vivid", "mono"] {
        let ends = [shown("white", json!(look), Value::Null), shown("black", json!(look), Value::Null)];
        let near = |a: [u8; 3], b: u8| a.iter().all(|a| a.abs_diff(b) <= 10);
        assert!(near(ends[0], 255) && near(ends[1], 0), "{look}: {ends:?}");
    }
}

#[test]
fn outlines_lie_around_letters_and_pictures() {
    let dir = TempDir::new();
    std::fs::copy("tests/fixtures/fonts/Jost-VariableFont_wght.ttf", dir.join("Jost.ttf")).unwrap();
    // A blue square in the middle of a picture that is see-through around it.
    let square = "color=c=blue:s=40x40,format=rgba,pad=100:100:30:30:color=black@0";
    ffmpeg(&["-f", "lavfi", "-i", square, "-frames:v", "1", dir.join("cut.png").to_str().unwrap()]);
    let line = json!({ "width": 6, "color": "#ff0000" });
    let tokens = json!({ "colors": {}, "fonts": { "f": "Jost.ttf" }, "text": { "t": { "font": "f", "size": 80, "color": "#00ff00", "outline": line } } });
    let elements = json!([
        { "id": "back", "kind": "rect", "x": 0, "y": 0, "w": 320, "h": 180, "fill": "#ffffff" },
        { "id": "cut", "kind": "image", "src": "cut.png", "x": 0, "y": 0, "w": 100, "h": 100, "outline": line },
        { "id": "words", "kind": "text", "x": 150, "y": 40, "w": 160, "content": [{ "text": "I" }], "style": "t" }
    ]);
    let layouts = json!({ "main": { "formats": ["wide"], "elements": elements } });
    film(&dir, json!({ "scenes": [{ "id": "a", "layout": "main", "length": 1 }] }), json!({ "tokens": tokens, "layouts": layouts }));
    let told = app::frames(dir.path(), None, &[0.0], &dir.join("frames")).unwrap();
    let png = told["frames"][0]["file"].as_str().unwrap().to_string();
    let at = |x, y| pixel(Path::new(&png), x, y);
    let is = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 40);
    assert!(
        is(at(50, 50), [0, 0, 255]) && is(at(27, 50), [255, 0, 0]) && is(at(20, 50), [255, 255, 255]),
        "{:?}",
        [at(50, 50), at(27, 50), at(20, 50)]
    );
    let row: Vec<[u8; 3]> = (150..200).map(|x| at(x, 95)).collect();
    let first = |colour: [u8; 3]| row.iter().position(|p| is(*p, colour));
    assert!(first([255, 0, 0]).unwrap() < first([0, 255, 0]).unwrap(), "{row:?}");
}

#[test]
fn what_can_be_heard() {
    let dir = TempDir::new();
    // Beats at 120 a minute after a second of silence, each a short knock.
    tone(&dir, "beat.wav", "aevalsrc='gte(t,1)*0.8*sin(2*PI*180*t)*exp(-30*mod(t,0.5))':d=21:s=48000");
    film(
        &dir,
        json!({ "scenes": [{ "id": "a", "layout": "main", "length": 10 }], "audio": [{ "id": "m", "src": "beat.wav", "role": "music", "in": 1, "at": 2 }] }),
        json!({}),
    );
    let told = app::listen(dir.path(), "beat.wav").unwrap();
    assert!((told["tempo"].as_f64().unwrap() - 120.0).abs() < 1.0, "{told}");
    assert!((told["first"].as_f64().unwrap() - 1.0).abs() < 0.05, "{told}");
    let inside: Vec<f64> = told["beats"].as_array().unwrap().iter().filter_map(Value::as_f64).filter(|t| (2.0..19.0).contains(t)).collect();
    assert!(inside.len() >= 32 && inside.iter().all(|t| (t * 2.0 - (t * 2.0).round()).abs() < 0.08), "{inside:?}");

    let marked = app::beats(dir.path(), "m", 4, None, Author::Agent).unwrap();
    assert_eq!(marked["findings"], json!([]));
    let markers = || app::get(dir.path(), Some("script/markers")).unwrap()["value"].as_array().unwrap().clone();
    let times: Vec<f64> = markers().iter().filter_map(|marker| marker["at"].as_f64()).collect();
    assert!(
        times.windows(2).all(|pair| (pair[1] - pair[0] - 2.0).abs() < 0.05) && times.iter().all(|t| (2.0..10.0).contains(t)),
        "{times:?}"
    );
    app::beats(dir.path(), "m", 8, None, Author::Agent).unwrap();
    assert!(markers().len() < times.len(), "the old ones are replaced");

    let silent = listen::hear(&vec![0.0; RATE]);
    assert!(silent.speech.is_empty() && silent.beats.is_empty());
    assert!(listen::hear(&[]).beats.is_empty());
}

#[test]
fn pauses_go() {
    let dir = TempDir::new();
    let speech = "aevalsrc='0.3*sin(2*PI*300*t)*(between(t,1,3)+between(t,3.3,4)+between(t,7,9))':d=12:s=48000";
    clip(&dir, "talk.mkv", "color=gray", speech, 12.0);
    let own =
        json!({ "id": "c1", "slot": "screen", "src": "talk.mkv", "sound": "speech", "transition": { "kind": "crossfade", "length": 0.2 } });
    film(&dir, json!({ "scenes": [{ "id": "a", "layout": "main", "length": 12, "clips": [own] }] }), json!({}));
    let told = app::tighten(dir.path(), "a", "c1", 0.5, Author::Agent).unwrap();
    let scene = app::get(dir.path(), Some("script/scenes/a")).unwrap()["value"].clone();
    let clips = scene["clips"].as_array().unwrap();
    assert_eq!(clips.iter().map(|clip| clip["id"].as_str().unwrap()).collect::<Vec<_>>(), ["c1", "c1-2"], "{scene:#}");
    let time = |i: usize, key: &str| clips[i][key].as_f64().unwrap();
    for (told, wanted) in [(time(0, "in"), 0.88), (time(0, "out"), 4.12), (time(1, "in"), 6.88), (time(1, "out"), 9.12)] {
        assert!((told - wanted).abs() < 0.08, "{told} instead of {wanted}");
    }
    assert!(clips[0]["transition"].is_object() && clips[1]["transition"].is_null() && clips[1]["sound"] == "speech");
    let shown = time(0, "out") - time(0, "in") + time(1, "out") - time(1, "in");
    assert!((scene["length"].as_f64().unwrap() - shown).abs() < 0.01 && (told["removed"].as_f64().unwrap() - (12.0 - shown)).abs() < 0.01);
    assert_eq!(told["findings"], json!([]));
    assert_eq!(app::tighten(dir.path(), "a", "c1", 0.5, Author::Agent).unwrap()["removed"], 0);
}

#[test]
fn pace_and_chapters() {
    let dir = TempDir::new();
    let scene = |id: &str, length: f64, chapter: Value| {
        let mut scene = json!({ "id": id, "layout": "main", "length": length });
        if !chapter.is_null() {
            scene["chapter"] = chapter;
        }
        scene
    };
    let scenes = |last: f64| {
        json!([
            scene("a", 10.0, json!("Start")),
            scene("b", 1.0, Value::Null),
            scene("c", 11.0, json!("Middle")),
            scene("d", last, json!("End"))
        ])
    };
    film(&dir, json!({ "scenes": scenes(12.0) }), json!({}));
    assert_eq!(codes(&dir), Vec::<String>::new(), "without rules nothing is asked");
    let rules = json!({ "rules": { "min_shot": 1.5, "max_shot": 11.5 } });
    film(&dir, json!({ "scenes": scenes(12.0) }), rules);
    assert_eq!(codes(&dir), ["shot-too-short", "shot-too-long"]);
    film(&dir, json!({ "scenes": scenes(5.0) }), json!({}));
    assert_eq!(codes(&dir), ["chapters-unusable"]);

    film(&dir, json!({ "scenes": scenes(12.0) }), json!({}));
    let how = agentframes::project::film::Export::default();
    let told = app::render(dir.path(), None, None, &how, &|_| ()).unwrap();
    let list = std::fs::read_to_string(told["films"][0]["chapters"].as_str().unwrap()).unwrap();
    assert_eq!(list, "0:00 Start\n0:11 Middle\n0:22 End\n");
    assert!(told["films"][0]["subtitles"].is_null() && !dir.join("out/en-wide.srt").exists());
}

/// A stand-in for a program, which answers as its documentation says.
fn program(folder: &Path, name: &str, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(folder.join(name), format!("#!/bin/sh\n{text}\n")).unwrap();
    std::fs::set_permissions(folder.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn speech_becomes_words() {
    let dir = TempDir::new();
    let speech = "aevalsrc='0.3*sin(2*PI*300*t)*(between(t,1,2)+between(t,3,4))':d=5:s=48000";
    tone(&dir, "talk.wav", speech);
    let voice = json!({ "src": "talk.wav", "text": "Meet AccuRanker, right now.", "lead": 0, "tail": 0 });
    film(&dir, json!({ "scenes": [{ "id": "a", "layout": "main", "length": "voice", "voice": voice }] }), json!({}));
    let programs = dir.join("programs");
    let run = |args: &[&str]| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_agentframes"));
        let out =
            c.args(args).arg("--json").env("AGENTFRAMES_SPEECH", &programs).env("PATH", std::env::var("PATH").unwrap()).output().unwrap();
        (
            out.status.code(),
            serde_json::from_slice::<Value>(&out.stdout).unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stderr))),
        )
    };
    let project = dir.path().to_str().unwrap();

    let (code, told) = run(&["transcribe", project, "talk.wav"]);
    assert!(code == Some(1) && told["message"].as_str().unwrap().contains("agentframes speech"), "{told}");
    let (_, told) = run(&["speech", project]);
    assert_eq!((&told["chosen"], &told["programs"][0]["installed"]), (&json!("tinyasr"), &json!(false)));

    // TinyASR hears a name wrongly; the text that is known keeps it right.
    let answer = r#"test "$3" = en || exit 3
test "$(wc -c)" = 320000 || exit 4
echo '[{"text":"Meet","start":1.0,"end":1.4},{"text":"accurate","start":1.4,"end":2.0}]'
echo '[{"text":"right","start":3.0,"end":3.5},{"text":"now.","start":3.5,"end":4.0}]'"#;
    program(&programs.join("tinyasr"), "agentframes-tinyasr", answer);
    std::fs::write(programs.join("tinyasr/silero_vad.onnx"), "").unwrap();
    std::fs::write(programs.join("tinyasr/en-ru-uk.tzf"), "").unwrap();
    let (code, told) = run(&["transcribe", project, "--scene", "a"]);
    assert_eq!((code, &told["text"], &told["findings"]), (Some(0), &json!("Meet accurate right now."), &json!([])), "{told:#}");
    let timings: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(told["timings"].as_str().unwrap())).unwrap()).unwrap();
    assert_eq!(timings, json!([[1.0, 1.4, "Meet"], [1.4, 2.0, "AccuRanker,"], [3.0, 3.5, "right"], [3.5, 4.0, "now."]]));
    let how = agentframes::project::film::Export::default();
    let film = app::render(dir.path(), None, None, &how, &|_| ()).unwrap();
    let srt = std::fs::read_to_string(film["films"][0]["subtitles"].as_str().unwrap()).unwrap();
    assert_eq!(srt, "1\n00:00:01,000 --> 00:00:04,000\nMeet AccuRanker, right now.\n");
    let (code, told) = run(&["transcribe", project, "talk.wav", "--language", "pl"]);
    assert!(code == Some(1) && told["message"].as_str().unwrap().contains("\"pl\""), "{told}");

    let answer = r#"while [ $# -gt 0 ]; do case "$1" in -of) of="$2";; -f) test -s "$2" || exit 3;; esac; shift; done
echo '{"transcription":[{"offsets":{"from":1000,"to":1500},"text":" Meet"},{"offsets":{"from":1490,"to":2000},"text":" Bob."}]}' > "$of.json""#;
    program(&programs.join("whisper"), "whisper-cli", answer);
    std::fs::write(programs.join("whisper/ggml-small.bin"), "").unwrap();
    let (code, told) = run(&["transcribe", project, "talk.wav", "--with", "whisper"]);
    assert_eq!((code, &told["words"]), (Some(0), &json!([[1.0, 1.5, "Meet"], [1.49, 2.0, "Bob."]])), "{told:#}");

    // Kirinki tells no times: one answer for each stretch of speech.
    let answer = r#"n=0; for a in "$@"; do test "$a" = --wav && n=$((n+1)) && echo "{\"text\":\"part $n\"}"; done; true"#;
    program(&programs.join("kirinki"), "kirinki_cli", answer);
    std::fs::write(programs.join("kirinki/kirinki-global-v1.kbin"), "").unwrap();
    let (code, told) = run(&["transcribe", project, "talk.wav", "--with", "kirinki"]);
    assert_eq!((code, &told["text"]), (Some(0), &json!("part 1 part 2")), "{told:#}");
    assert!((told["words"][2][0].as_f64().unwrap() - 3.0).abs() < 0.05, "{told:#}");
    assert_eq!(std::fs::read_dir(dir.join(".agentframes/cache/speech")).unwrap().count(), 3, "only the answers stay");
}

#[test]
fn a_part_of_a_recording_as_voice() {
    let dir = TempDir::new();
    tone(&dir, "talk.wav", "sine=f=300:d=10:r=48000");
    std::fs::write(dir.join("t.json"), r#"[[1,2,"one"],[4,5,"two"],[5,6,"three"],[8,9,"four"]]"#).unwrap();
    let voice = json!({ "src": "talk.wav", "timings": "t.json", "in": 3.5, "out": 7, "lead": 1, "tail": 0.5 });
    film(&dir, json!({ "scenes": [{ "id": "a", "layout": "main", "length": "voice", "voice": voice }] }), json!({}));
    let told = app::timeline(dir.path(), None).unwrap();
    assert_eq!(
        (&told["seconds"], &told["scenes"][0]["voice"]["text"]),
        (&json!(5.0), &json!("two three")),
        "{:#}",
        told["scenes"][0]["voice"]
    );
    let sound = heard(&dir);
    assert!(level(&sound, 300.0, 0.2, 0.8) < -70.0 && level(&sound, 300.0, 2.0, 4.0) > -40.0 && level(&sound, 300.0, 4.6, 4.95) < -70.0);
}
