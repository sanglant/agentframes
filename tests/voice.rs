mod common;

use std::path::Path;

use agentframes::project::format::Voice;
use agentframes::project::voice::{self, Caption, Spoken};
use common::TempDir;
use serde_json::{json, Value};

fn voice_of(json: Value) -> Voice {
    serde_json::from_value(json).unwrap()
}

/// A project folder with a copy of the Polish fixture, because loading writes a cache into it.
fn polish() -> (TempDir, Spoken) {
    let dir = TempDir::new();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/voice/polish.json");
    std::fs::copy(fixture, dir.join("polish.json")).unwrap();
    let spoken = voice::load(dir.path(), &voice_of(json!({ "src": "polish.json" }))).unwrap();
    (dir, spoken)
}

/// Speech of one letter per 0.1 s, without a file.
fn spoken(text: &str) -> Spoken {
    let count = text.chars().count();
    Spoken {
        audio: Some("voice.mp3".into()),
        from: 0.0,
        seconds: count as f64 / 10.0,
        text: text.into(),
        starts: (0..count).map(|i| i as f64 / 10.0).collect(),
        ends: (1..=count).map(|i| i as f64 / 10.0).collect(),
        is_guessed: false,
    }
}

/// An ElevenLabs file with the given letters and the fixture's audio.
fn alignment(dir: &TempDir, name: &str, text: &str) -> Voice {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/voice/polish.json");
    let mut file: Value = serde_json::from_slice(&std::fs::read(fixture).unwrap()).unwrap();
    let count = text.chars().count();
    file["alignment"] = json!({
        "characters": text.chars().map(String::from).collect::<Vec<_>>(),
        "character_start_times_seconds": (0..count).map(|i| i as f64 / 10.0).collect::<Vec<_>>(),
        "character_end_times_seconds": (1..=count).map(|i| i as f64 / 10.0).collect::<Vec<_>>(),
    });
    std::fs::write(dir.join(name), file.to_string()).unwrap();
    voice_of(json!({ "src": name }))
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 0.001
}

fn texts(captions: &[Caption]) -> Vec<&str> {
    captions.iter().map(|c| c.text.as_str()).collect()
}

#[test]
fn linkedin_captions() {
    let film = Path::new(env!("CARGO_MANIFEST_DIR")).join("../grank-videos/global-dashboard-linkedin");
    let Ok(timeline) = std::fs::read(film.join("assets/timeline.json")) else {
        eprintln!("skipped: {} is absent", film.display());
        return;
    };
    let timeline: Value = serde_json::from_slice(&timeline).unwrap();
    let dir = TempDir::new();
    let mut ours = Vec::new();
    let scenes = timeline["scenes"].as_array().unwrap();
    assert_eq!(scenes.len(), 7);
    for scene in scenes {
        let name = format!("{}.json", scene["id"].as_str().unwrap());
        std::fs::copy(film.join("vo").join(&name), dir.join(&name)).unwrap();
        let spoken = voice::load(dir.path(), &voice_of(json!({ "src": name }))).unwrap();
        assert!(close(spoken.seconds, scene["voDuration"].as_f64().unwrap()), "{name}: {} s", spoken.seconds);
        let at = scene["voStart"].as_f64().unwrap();
        ours.extend(voice::captions(&spoken, 44).into_iter().map(|c| Caption { start: at + c.start, end: at + c.end, text: c.text }));
    }
    let theirs = timeline["captions"].as_array().unwrap();
    assert_eq!(texts(&ours), theirs.iter().map(|c| c["text"].as_str().unwrap()).collect::<Vec<_>>());
    for (mine, their) in ours.iter().zip(theirs) {
        let (start, end) = (their["start"].as_f64().unwrap(), their["end"].as_f64().unwrap());
        assert!(close(mine.start, start) && close(mine.end, end), "{mine:?} is not {start}..{end}");
    }
}

#[test]
fn elevenlabs_audio_is_cached_once() {
    let (dir, spoken) = polish();
    let audio = spoken.audio.clone().unwrap();
    assert!(audio.starts_with(dir.join(".agentframes/cache/voice")), "{audio:?}");
    assert_eq!(audio.extension().unwrap(), "mp3");
    // 5.2 s of sound and the padding of the MP3 encoder.
    assert!((5.2..5.5).contains(&spoken.seconds), "{}", spoken.seconds);
    assert_eq!(spoken.text, "Kliknij żółty przycisk. Potem żółty przycisk znowu.");
    assert_eq!((spoken.starts.len(), spoken.ends.len()), (51, 51));
    let written = std::fs::metadata(&audio).unwrap().modified().unwrap();
    // The first answer is kept in memory, but that of a copy is not.
    std::fs::copy(dir.join("polish.json"), dir.join("again.json")).unwrap();
    for name in ["polish.json", "again.json"] {
        let again = voice::load(dir.path(), &voice_of(json!({ "src": name }))).unwrap();
        assert_eq!((again.audio.as_ref(), &again.text), (Some(&audio), &spoken.text));
        assert_eq!(std::fs::metadata(&audio).unwrap().modified().unwrap(), written, "{name}");
        assert_eq!(std::fs::read_dir(audio.parent().unwrap()).unwrap().count(), 1, "no part file is left");
    }
    let sound = std::fs::read(&audio).unwrap();
    std::fs::remove_file(&audio).unwrap();
    let back = voice::load(dir.path(), &voice_of(json!({ "src": "polish.json" }))).unwrap();
    assert_eq!((back.audio.as_ref(), std::fs::read(&audio).unwrap() == sound), (Some(&audio), true), "a removed one comes back");
}

#[test]
fn polish_cue() {
    let (_dir, spoken) = polish();
    assert_eq!(spoken.cue("żółty przycisk", 1), Some(spoken.starts[8]));
    assert_eq!(spoken.cue("ŻÓŁTY Przycisk", 1), Some(spoken.starts[8]));
    assert_eq!(spoken.cue("zielony", 1), None);
    assert_eq!(spoken.cue("", 1), None);
    assert_eq!(spoken.cue("żółty", 0), None);
}

#[test]
fn second_occurrence() {
    let (_dir, spoken) = polish();
    let (first, second) = (spoken.cue("żółty przycisk", 1), spoken.cue("żółty przycisk", 2));
    assert_eq!(second, Some(spoken.starts[30]));
    assert_ne!(first, second);
    assert_eq!(spoken.cue("żółty przycisk", 3), None);
}

#[test]
fn an_exact_cue_comes_before_one_in_another_case() {
    let spoken = spoken("Save it. save it.");
    assert_eq!(spoken.cue("save", 1), Some(0.9));
    assert_eq!(spoken.cue("SAVE", 2), Some(0.9));
}

#[test]
fn a_long_word_stays_on_one_line() {
    let captions = voice::captions(&spoken("Go. Supercalifragilistic. "), 5);
    assert_eq!(texts(&captions), ["Go.", "Supercalifragilistic."]);
    assert_eq!(texts(&voice::captions(&spoken(" Supercalifragilistic"), 5)), ["Supercalifragilistic"]);
}

#[test]
fn caption_length_counts_characters() {
    assert_eq!(texts(&voice::captions(&spoken("żółć żółć"), 9)), ["żółć żółć"]);
    assert_eq!(texts(&voice::captions(&spoken("żółć żółć"), 8)), ["żółć", "żółć"]);
}

#[test]
fn hand_lines() {
    let spoken = spoken("Ad a filter, say UK.");
    let lines = |lines: &[&str]| voice::hand_captions(&spoken, &lines.iter().map(ToString::to_string).collect::<Vec<_>>());
    let (captions, outdated) = lines(&["Add a filter –", "say UK."]);
    assert!(!outdated);
    let expected =
        [Caption { start: 0.0, end: 1.2, text: "Add a filter –".into() }, Caption { start: 1.3, end: 2.0, text: "say UK.".into() }];
    assert_eq!(captions, expected);
    let (captions, outdated) = lines(&["Add a filter,", "say the UK."]);
    assert!(outdated);
    assert_eq!((captions[1].start, captions[1].end), (1.3, 2.0));
    assert!(lines(&["Add a filter,"]).1, "a spoken word without a line");
    let (captions, outdated) = lines(&["Add a filter, say UK.", "Now."]);
    assert!(outdated);
    assert_eq!(captions.len(), 1, "a line without spoken words has no time");
}

#[test]
fn stale_voice() {
    let dir = TempDir::new();
    let mut voice = alignment(&dir, "vo.json", "Add a filter");
    let spoken = voice::load(dir.path(), &voice).unwrap();
    let mut outdated = |text: &str, made_from: Option<&str>| {
        (voice.text, voice.made_from) = (Some(text.into()), made_from.map(Into::into));
        voice::outdated(&voice, &spoken)
    };
    assert!(outdated("Add filter", None));
    assert!(!outdated("Add  a\nfilter", None));
    assert!(!outdated("[calm] Add a [short pause] filter", None));
    assert!(outdated("Add a filter.", None));
    assert!(!outdated("Add filter", Some("[calm] Add filter")));
    assert!(outdated("Add a filter", Some("Add filter")));
    voice.text = None;
    assert!(!voice::outdated(&voice, &spoken));
}

#[test]
fn direction_tags_are_not_spoken() {
    let dir = TempDir::new();
    let voice = alignment(&dir, "vo.json", "[calm] Add a [short pause] filter. [sighs]");
    let spoken = voice::load(dir.path(), &voice).unwrap();
    assert_eq!(spoken.text, "Add a filter. ");
    assert_eq!(spoken.starts.len(), spoken.text.chars().count());
    assert_eq!(spoken.cue("a filter", 1), Some(1.1));
    let captions = voice::captions(&spoken, 44);
    assert_eq!(captions, [Caption { start: 0.7, end: 3.4, text: "Add a filter.".into() }]);
}

#[test]
fn audio_with_word_timings() {
    let dir = TempDir::new();
    let wav = dir.join("vo.wav");
    common::ffmpeg(&["-f", "lavfi", "-i", "anullsrc=r=8000:cl=mono", "-t", "2", wav.to_str().unwrap()]);
    std::fs::write(dir.join("words.json"), r#"[[0.1, 0.4, "Add"], [0.5, 0.6, " a "], [0.8, 1.5, "filter"]]"#).unwrap();
    let mut voice = voice_of(json!({ "src": "vo.wav", "timings": "words.json", "text": "Add a filter." }));
    let spoken = voice::load(dir.path(), &voice).unwrap();
    assert_eq!((spoken.audio.as_ref(), spoken.seconds), (Some(&wav), 2.0));
    assert_eq!(spoken.text, "Add a filter");
    assert_eq!(spoken.starts, [0.1, 0.1, 0.1, 0.4, 0.5, 0.6, 0.8, 0.8, 0.8, 0.8, 0.8, 0.8]);
    assert_eq!(spoken.ends, [0.4, 0.4, 0.4, 0.5, 0.6, 0.8, 1.5, 1.5, 1.5, 1.5, 1.5, 1.5]);
    assert!(!voice::outdated(&voice, &spoken), "punctuation that timings lack");
    voice.text = Some("Add the filter".into());
    assert!(voice::outdated(&voice, &spoken));

    voice.timings = None;
    let silent = voice::load(dir.path(), &voice).unwrap();
    assert_eq!((silent.text.as_str(), silent.seconds), ("Add the filter", 2.0));
    assert!(!voice::outdated(&voice, &silent), "nothing to compare with");
    assert!(!dir.join(".agentframes").exists(), "only ElevenLabs audio is cached");
}

#[test]
fn bad_voice_files_are_errors() {
    let dir = TempDir::new();
    common::ffmpeg(&["-f", "lavfi", "-i", "anullsrc=r=8000:cl=mono", "-t", "1", dir.join("vo.wav").to_str().unwrap()]);
    common::ffmpeg(&["-f", "lavfi", "-i", "color=s=16x16:d=1", dir.join("picture.mp4").to_str().unwrap()]);
    let elevenlabs = |audio: &str, starts: &str| {
        format!(
            r#"{{"audio_base64": "{audio}", "alignment": {{"characters": ["a", "b"],
                "character_start_times_seconds": {starts}, "character_end_times_seconds": [0.1, 0.2]}}}}"#
        )
    };
    let files = [
        ("broken.json", "{".to_string()),
        ("lengths.json", elevenlabs("AAAA", "[0]")),
        ("base64.json", elevenlabs("not base64!", "[0, 0.1]")),
        ("noise.json", elevenlabs("AAAA", "[0, 0.1]")),
        ("empty.json", elevenlabs("", "[0, 0.1]")),
        ("backwards.json", elevenlabs("AAAA", "[0.1, 0]")),
        ("overlap.json", r#"[[0.5, 0.6, "a"], [0.1, 0.2, "b"]]"#.to_string()),
        ("inverted.json", r#"[[0.5, 0.1, "a"]]"#.to_string()),
        ("shape.json", r#"[[0.5, "a"]]"#.to_string()),
    ];
    for (name, text) in &files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let error = |voice: Value| format!("{:#}", voice::load(dir.path(), &voice_of(voice)).unwrap_err());
    // In the words of the system, and in its language.
    let gone = std::fs::metadata(dir.join("absent.json")).unwrap_err().to_string();
    let alone = [
        ("absent.json", gone.as_str()),
        ("broken.json", "EOF"),
        ("lengths.json", "differ in length"),
        ("base64.json", "not base64"),
        ("noise.json", "Failed to "),
        ("empty.json", "no audio"),
        ("backwards.json", "backwards"),
        ("absent.wav", &gone),
        ("picture.mp4", "no audio"),
    ];
    for (name, wrong) in alone {
        let message = error(json!({ "src": name }));
        assert!(message.contains(name) && message.contains(wrong), "{name}: {message}");
    }
    let timed = [("absent.json", gone.as_str()), ("overlap.json", "backwards"), ("inverted.json", "backwards"), ("shape.json", "invalid")];
    for (name, wrong) in timed {
        let message = error(json!({ "src": "vo.wav", "timings": name }));
        assert!(message.contains(name) && message.contains(wrong), "{name}: {message}");
    }
    let message = error(json!({ "src": "lengths.json", "timings": "overlap.json" }));
    assert!(message.contains("lengths.json") && message.contains("timings"), "{message}");
}

#[test]
fn times_past_the_end_of_the_audio_are_errors() {
    let dir = TempDir::new();
    common::ffmpeg(&["-f", "lavfi", "-i", "anullsrc=r=8000:cl=mono", "-t", "2", dir.join("vo.wav").to_str().unwrap()]);
    let load = |timings: &str| {
        std::fs::write(dir.join("words.json"), timings).unwrap();
        voice::load(dir.path(), &voice_of(json!({ "src": "vo.wav", "timings": "words.json" }))).map_err(|e| format!("{e:#}"))
    };
    assert!(load(r#"[[0.1, 2.5, "Add"]]"#).is_ok(), "half a second is tolerated");

    let message = load(r#"[[100, 400, "Add"], [500, 1500, "filter"]]"#).unwrap_err();
    for part in ["words.json", "1500 s", "2 s long", "milliseconds"] {
        assert!(message.contains(part), "{part}: {message}");
    }
    let message = load(r#"[[0.1, 9000, "Add"], [0.2, 0.3, "filter"]]"#).unwrap_err();
    assert!(message.contains("9000 s") && !message.contains("milliseconds"), "{message}");

    let long = "a".repeat(70);
    let voice = alignment(&dir, "long.json", &long);
    let message = format!("{:#}", voice::load(dir.path(), &voice).unwrap_err());
    assert!(message.contains("long.json") && message.contains("7 s"), "{message}");
}

#[test]
fn a_comma_in_a_number_keeps_it_whole() {
    let lines = |text: &str, max| voice::captions(&spoken(text), max).into_iter().map(|c| c.text).collect::<Vec<_>>();
    assert_eq!(lines("Now we track 10,000 keywords daily.", 20), ["Now we track 10,000", "keywords daily."]);
    let polish = lines("Widoczność rośnie o 1,5 procent w każdym tygodniu.", 30);
    assert_eq!(polish, ["Widoczność rośnie o 1,5", "procent w każdym tygodniu."]);
    assert_eq!(lines("In 2025, 3 teams joined us here.", 20), ["In 2025,", "3 teams joined", "us here."]);
}

#[test]
fn lines_written_for_other_words_are_outdated() {
    let flag =
        |said: &str, lines: &[&str]| voice::hand_captions(&spoken(said), &lines.iter().map(ToString::to_string).collect::<Vec<_>>()).1;
    let said = "Add a filter, say UK. Now compare your domains.";
    assert!(!flag(said, &["ADD a filter: say U.K.!", "Now compare your domain"]), "single words corrected");
    assert!(flag(said, &["Pick a date range here", "and export the data"]), "another text of the same length");
    assert!(flag(said, &["Add a filter, say UK.", "Then export all reports."]), "one line rewritten");
    // 7 of 10 words is the lowest share that still counts as the same speech.
    let ten = "a b c d e f g h i j";
    assert!(!flag(ten, &["a b", "c d", "e f", "g x", "x x"]));
    assert!(flag(ten, &["a b", "c d", "e f", "x x", "x x"]));
    assert!(flag("Say UK.", &["Say UK.", "♪♪"]), "a line that gets no time");
}

#[test]
fn one_differing_word_is_a_correction() {
    let flag = |said: &str, line: &str| voice::hand_captions(&spoken(said), &[line.to_string()]).1;
    assert!(!flag("Save.", "Store."));
    assert!(!flag("Say UK.", "Say Britain."));
    assert!(!flag("Add a filter.", "Add a sieve."));
    assert!(flag("Say UK.", "Tell Britain."), "two words");
    assert!(flag("Save.", "Save it."), "another number of words");
}

#[test]
fn a_planned_voice() {
    let dir = TempDir::new();
    let spoken = voice::load(dir.path(), &voice_of(json!({ "text": "[calm] Zażółć gęślą jaźń. And one more." }))).unwrap();
    assert_eq!((spoken.audio, spoken.text.as_str()), (None, "Zażółć gęślą jaźń. And one more."));
    assert!((2.0..3.5).contains(&spoken.seconds), "{}", spoken.seconds);
    assert!(voice::load(dir.path(), &voice_of(json!({}))).is_err() && voice::load(dir.path(), &voice_of(json!({ "text": " " }))).is_err());
}

#[test]
fn audio_without_word_times() {
    let dir = TempDir::new();
    let wav = dir.join("vo.wav");
    common::ffmpeg(&["-f", "lavfi", "-i", "sine=d=4", wav.to_str().unwrap()]);
    let spoken = voice::load(dir.path(), &voice_of(json!({ "src": "vo.wav", "text": "One here. Two there." }))).unwrap();
    assert!(spoken.is_guessed && spoken.seconds == 4.0 && (spoken.ends.last().unwrap() - 4.0).abs() < 0.2, "{:?}", spoken.ends.last());
    let lines: Vec<String> = voice::captions(&spoken, 44).into_iter().map(|line| line.text).collect();
    assert_eq!(lines, ["One here.", "Two there."]);
    assert!(voice::load(dir.path(), &voice_of(json!({ "src": "vo.wav" }))).unwrap().text.is_empty());
}
