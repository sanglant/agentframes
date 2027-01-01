//! The film with sound for six speakers that an export can write beside the usual one.
mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use agentframes::app;
use agentframes::project::film::Export;
use common::{ffmpeg, TempDir};
use serde_json::{json, Value};

const RATE: usize = 48000;

fn tone(dir: &TempDir, name: &str, graph: &str) {
    ffmpeg(&["-f", "lavfi", "-i", graph, "-c:a", "pcm_f32le", dir.join(name).to_str().unwrap()]);
}

fn film(dir: &TempDir, more: Value) {
    let mut all = json!({ "fps": 10, "languages": ["en"], "outputs": ["en-wide"], "formats": [{ "name": "wide", "w": 160, "h": 90 }],
        "scenes": [{ "id": "a", "layout": "main", "length": 6 }] });
    all.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    let ground = json!({ "id": "ground", "kind": "rect", "x": 0, "y": 0, "w": 160, "h": 90, "fill": "#224466" });
    let template = json!({ "tokens": {}, "layouts": { "main": { "formats": ["wide"], "elements": [ground] } } });
    std::fs::write(dir.join("script.json"), all.to_string()).unwrap();
    std::fs::write(dir.join("template.json"), template.to_string()).unwrap();
}

fn render(dir: &TempDir, surround: bool) -> Value {
    app::render(dir.path(), Some("all"), None, &Export { surround, ..Export::default() }, &|_| ()).unwrap()
}

fn probe(file: &Path, what: &str) -> String {
    let out = Command::new("ffprobe").args(["-v", "error", "-show_entries", what, "-of", "csv=p=0"]).arg(file).output().unwrap();
    String::from_utf8(out.stdout).unwrap().trim().into()
}

/// The md5 of what lies in a file, as it was written.
fn packets(file: &Path, kind: &str) -> Vec<u8> {
    ffmpeg(&["-i", file.to_str().unwrap(), "-map", kind, "-c", "copy", "-f", "md5", "-"])
}

fn channels(file: &Path, count: usize) -> Vec<Vec<f32>> {
    let raw = ffmpeg(&["-i", file.to_str().unwrap(), "-map", "0:a", "-f", "f32le", "-"]);
    let all: Vec<f32> = raw.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
    (0..count).map(|own| all.iter().skip(own).step_by(count).copied().collect()).collect()
}

/// Level of one frequency in the middle of a sound in dB.
fn level(side: &[f32], hz: f64) -> f64 {
    let part = &side[2 * RATE..4 * RATE];
    let (mut a, mut b) = (0.0, 0.0);
    for (i, s) in part.iter().enumerate() {
        let (sin, cos) = (i as f64 / RATE as f64 * hz * std::f64::consts::TAU).sin_cos();
        (a, b) = (a + sin * f64::from(*s), b + cos * f64::from(*s));
    }
    20.0 * ((a * a + b * b).sqrt() * 2.0 / part.len() as f64 + 1e-9).log10()
}

fn codes(told: &Value) -> Vec<&str> {
    told["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|found| found["code"].as_str())
        .filter(|code| code.starts_with("surround"))
        .collect()
}

#[test]
fn a_second_film_has_six_channels_and_the_first_stays_as_it_was() {
    let script = json!({
        "scenes": [{ "id": "a", "layout": "main", "length": 6, "voice": { "src": "v.wav", "timings": "v.json", "lead": 0, "tail": 0 } }],
        "audio": [
            { "id": "m", "src": "m.wav", "role": "music", "fade_out": 0, "under": 0 },
            { "id": "rain", "src": "r.wav", "role": "effect", "fade_out": 0, "treat": { "behind": 1 } },
        ],
    });
    let made = |surround: bool| {
        let dir = TempDir::new();
        tone(&dir, "v.wav", "aevalsrc='0.2*sin(2*PI*500*t)':d=6:s=48000");
        tone(&dir, "m.wav", "aevalsrc='0.1*sin(2*PI*100*t)+0.1*sin(2*PI*900*t)|0.1*sin(2*PI*100*t)-0.1*sin(2*PI*900*t)':d=7:s=48000");
        tone(&dir, "r.wav", "aevalsrc='0.05*sin(2*PI*1700*t)|0.05*sin(2*PI*2300*t)':d=7:s=48000");
        std::fs::write(dir.join("v.json"), "[[0, 6, \"word\"]]").unwrap();
        film(&dir, script.clone());
        let told = render(&dir, surround);
        (dir, told)
    };
    let ((plain, _), (dir, told)) = (made(false), made(true));
    let (usual, first) = (plain.join("out/en-wide.mp4"), dir.join("out/en-wide.mp4"));
    for kind in ["0:v", "0:a"] {
        assert_eq!(packets(&usual, kind), packets(&first, kind), "{kind}");
    }
    assert!(!plain.join("out/en-wide-5.1.mp4").exists());

    let second = PathBuf::from(told["films"][0]["surround"].as_str().unwrap());
    assert!(second.ends_with("en-wide-5.1.mp4") && codes(&told).is_empty(), "{told:#}");
    assert_eq!(packets(&first, "0:v"), packets(&second, "0:v"));
    let sound = probe(&second, "stream=codec_name,profile,channels,channel_layout");
    assert!(sound.contains("aac,LC,6,5.1") && !sound.contains("side"), "{sound}");
    let length = |file: &Path| probe(file, "format=duration").parse::<f64>().unwrap();
    assert!((length(&first) - length(&second)).abs() < 0.05);

    let (two, six) = (channels(&first, 2), channels(&second, 6));
    let loud = |own: usize, hz: f64| level(&six[own], hz);
    // Left, right, middle, deep, and the two behind.
    assert!((loud(2, 500.0) - level(&two[0], 500.0) - 3.0).abs() < 0.3 && loud(0, 500.0) < loud(2, 500.0) - 35.0, "speech in the middle");
    assert!(six[3].iter().all(|s| s.abs() < 1e-4), "nothing deep alone");
    assert!((loud(0, 100.0) - level(&two[0], 100.0)).abs() < 0.3 && loud(4, 100.0) < loud(0, 100.0) - 35.0, "the bass in front");
    assert!(loud(4, 900.0) > loud(0, 900.0), "what differs also behind");
    assert!((loud(4, 1700.0) - level(&two[0], 1700.0) - 3.0).abs() < 0.3 && loud(0, 1700.0) < loud(4, 1700.0) - 30.0, "rain behind");
    assert!(loud(5, 2300.0) > loud(4, 2300.0) + 30.0, "left is left");
    for (side, hz) in [(0, 500.0), (0, 100.0), (0, 900.0), (0, 1700.0), (1, 2300.0), (1, 900.0)] {
        let share = 0.5f32.sqrt();
        let fold: Vec<f32> = (0..six[0].len()).map(|n| six[side][n] + share * (six[2][n] + six[4 + side][n])).collect();
        assert!((level(&fold, hz) - level(&two[side], hz)).abs() < 0.15, "folded it is the stereo mix: {hz}");
    }

    // Made once; another place is another track, and no other stereo mix.
    let sounds = |ending: &str| {
        let files = std::fs::read_dir(dir.join(".agentframes/cache/sound")).unwrap().flatten();
        let mut all: Vec<_> =
            files.map(|file| (file.file_name().into_string().unwrap(), file.metadata().unwrap().modified().unwrap())).collect();
        all.retain(|(name, _)| name.ends_with(ending));
        all.sort();
        all.into_iter().map(|(name, _)| name).collect::<Vec<_>>()
    };
    let blocks = sounds(".pcm");
    render(&dir, true);
    assert_eq!(sounds(".m4a").len(), 1);
    let revision = app::get(dir.path(), None).unwrap()["revision"].as_str().unwrap().to_string();
    let less = json!([{ "op": "set", "path": "script/audio/rain/treat/behind", "value": 0.4 }]);
    app::edit(dir.path(), &revision, less, agentframes::project::history::Author::Editor).unwrap();
    render(&dir, true);
    assert_eq!((sounds(".m4a").len(), sounds(".pcm")), (2, blocks));
}

#[test]
fn what_it_cannot_do_is_told() {
    let dir = TempDir::new();
    film(&dir, json!({}));
    let told = render(&dir, true);
    assert!(codes(&told) == ["surround-silent"] && told["films"][0].get("surround").is_none(), "{told:#}");

    // Two people, one on each side, stay there.
    tone(&dir, "two.wav", "aevalsrc='0.2*sin(2*PI*500*t)|0.2*sin(2*PI*700*t)':d=6:s=48000");
    std::fs::write(dir.join("v.json"), "[[0, 6, \"word\"]]").unwrap();
    let scene =
        json!({ "id": "a", "layout": "main", "length": 6, "voice": { "src": "two.wav", "timings": "v.json", "lead": 0, "tail": 0 } });
    film(&dir, json!({ "scenes": [scene] }));
    let told = render(&dir, true);
    assert_eq!(codes(&told), ["surround-front"]);
    let six = channels(Path::new(told["films"][0]["surround"].as_str().unwrap()), 6);
    assert!(level(&six[2], 500.0) < -60.0 && level(&six[0], 500.0) > -30.0 && level(&six[1], 500.0) < -60.0);

    // A source with six channels is folded and placed anew. The film stands although its second one cannot be written.
    ffmpeg(&["-f", "lavfi", "-i", "aevalsrc='0|0|0.1*sin(2*PI*500*t)|0|0|0':d=6:s=48000:c=5.1", dir.join("six.wav").to_str().unwrap()]);
    film(&dir, json!({ "audio": [{ "id": "s", "src": "six.wav", "role": "effect", "treat": { "room": 0.5 } }] }));
    assert_eq!(codes(&render(&dir, true)), ["surround-folded"]);
    std::fs::remove_file(dir.join("out/en-wide-5.1.mp4")).unwrap();
    std::fs::create_dir_all(dir.join("out/en-wide-5.1.mp4/x")).unwrap();
    let told = render(&dir, true);
    assert!(codes(&told).contains(&"surround-failed") && told["films"][0]["frames"] == 60, "{told:#}");
}

#[test]
fn a_file_that_the_film_uses_is_not_written_over() {
    let dir = TempDir::new();
    std::fs::create_dir(dir.join("out")).unwrap();
    tone(&dir, "out/x-5.1.wav", "sine=d=6");
    ffmpeg(&["-i", dir.join("out/x-5.1.wav").to_str().unwrap(), dir.join("out/x-5.1.mp4").to_str().unwrap()]);
    film(&dir, json!({ "audio": [{ "id": "s", "src": "out/x-5.1.mp4", "role": "effect" }] }));
    let how = |surround| Export { surround, name: Some("x".into()), ..Export::default() };
    let refused = app::render(dir.path(), None, None, &how(true), &|_| ()).unwrap_err().to_string();
    assert!(refused.contains("which the film uses"), "{refused}");
    app::render(dir.path(), None, None, &how(false), &|_| ()).unwrap();
}

#[test]
fn six_channels_are_as_loud_from_every_kind_of_file() {
    let dir = TempDir::new();
    let graph = "aevalsrc='0.1*sin(2*PI*400*t)|0|0.1*sin(2*PI*600*t)|0|0.1*sin(2*PI*800*t)|0':d=6:s=48000:c=5.1";
    for name in ["six.wav", "six.ac3", "six.mkv"] {
        let codec: &[&str] = if name == "six.mkv" { &["-c:a", "flac"] } else { &[] };
        ffmpeg(&[&["-f", "lavfi", "-i", graph][..], codec, &[dir.join(name).to_str().unwrap()]].concat());
    }
    let of = |name: &str| {
        film(&dir, json!({ "master": null, "audio": [{ "id": "s", "src": name, "role": "effect" }] }));
        render(&dir, false);
        let two = channels(&dir.join("out/en-wide.mp4"), 2);
        [400.0, 600.0, 800.0].map(|hz| level(&two[0], hz))
    };
    let usual = of("six.wav");
    assert!((usual[0] + 20.0).abs() < 0.2 && (usual[1] + 23.0).abs() < 0.2 && (usual[2] + 23.0).abs() < 0.2, "{usual:?}");
    for name in ["six.ac3", "six.mkv"] {
        let own = of(name);
        // An AC-3 file says itself how much of the middle and of the back belongs into two sides, and since version 8 ffmpeg follows
        // that: 1.5 and 3 dB less in this one.
        let less = if name == "six.ac3" { [0.0, 1.5, 3.0] } else { [0.0; 3] };
        let fits = |i: usize| (own[i] - usual[i]).abs() < 0.3 || (own[i] + less[i] - usual[i]).abs() < 0.3;
        assert!((0..3).all(fits), "{name}: {own:?} and {usual:?}");
    }
}
