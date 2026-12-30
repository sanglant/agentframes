//! Notes that a person and an agent leave each other about a film, and how they reach an agent.
mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use agentframes::app;
use agentframes::project::history::Author;
use agentframes::project::notes::{self, By};
use common::TempDir;
use serde_json::{json, Value};

fn film() -> TempDir {
    let dir = TempDir::new();
    app::create(&dir.join("film")).unwrap();
    dir
}

fn edit(dir: &Path, ops: Value, author: Author) -> Value {
    let base = app::get(dir, None).unwrap()["revision"].as_str().unwrap().to_string();
    app::edit(dir, &base, ops, author).unwrap()
}

fn add(dir: &Path, note: Value) -> String {
    app::add_note(dir, note, By::Person).unwrap()["id"].as_str().unwrap().into()
}

fn states(dir: &Path) -> Vec<(String, String)> {
    let told = app::notes(dir).unwrap();
    let word = |value: &Value| value.as_str().unwrap().to_string();
    told["notes"].as_array().unwrap().iter().map(|note| (word(&note["id"]), word(&note["state"]))).collect()
}

fn state(id: &str, state: &str) -> (String, String) {
    (id.into(), state.into())
}

#[test]
fn a_note_lives_beside_the_film_and_not_in_its_revision() {
    let dir = film();
    let film = dir.join("film");
    let before = app::get(&film, None).unwrap()["revision"].clone();
    assert_eq!(app::notes(&film).unwrap()["notes"], json!([]));
    let title = json!({ "text": "  Too linear ", "scene": "opening", "item": { "kind": "element", "id": "title" }, "from": 0.4, "to": 1.2, "point": [0.4, 0.5], "output": "en-wide" });
    assert_eq!(add(&film, title), "n1");
    assert_eq!(add(&film, json!({ "text": "Warmer colours" })), "n2");
    assert_eq!(app::get(&film, None).unwrap()["revision"], before);

    let told = app::notes(&film).unwrap();
    let note = &told["notes"][0];
    assert_eq!(
        (&note["text"], &note["by"], &note["state"], &note["revision"]),
        (&json!("Too linear"), &json!("person"), &json!("open"), &before)
    );
    // An agent gets the moment in seconds of the film and the paths it can change.
    assert_eq!(note["time"], 0.4);
    assert_eq!(note["paths"], json!(["template/layouts/title/elements/title", "script/scenes/opening/overrides/title"]));
    let place =
        "element \"title\" in scene \"opening\", 0.4 to 1.2 s of the film, at 40% of the width and 50% of the height, output en-wide";
    assert_eq!(note["where"], place);
    assert_eq!(told["notes"][1]["where"], "the whole film");
    let file: Value = serde_json::from_slice(&std::fs::read(film.join("notes.json")).unwrap()).unwrap();
    assert_eq!(file["notes"].as_array().unwrap().len(), 2);
    assert!(file["notes"][0].get("where").is_none(), "what follows from the film is not written down");

    app::change_note(&film, "n2", "Colder colours").unwrap();
    app::remove_notes(&film, &["n1".into()]).unwrap();
    assert_eq!(app::notes(&film).unwrap()["notes"][0]["text"], "Colder colours");
    assert_eq!(add(&film, json!({ "text": "Next" })), "n3", "a number is not given twice while a later one is there");
}

#[test]
fn what_cannot_be_a_note_is_refused() {
    let dir = film();
    let film = dir.join("film");
    for (wrong, about) in [
        (json!({ "text": " " }), "empty"),
        (json!({ "text": "a", "scene": "nope" }), "nope"),
        (json!({ "text": "a", "item": { "kind": "sofa", "id": "x" } }), "sofa"),
        (json!({ "text": "a", "from": -1 }), "from"),
        (json!({ "text": "a", "from": 2, "to": 1 }), "to"),
        (json!({ "text": "a", "point": [0.5, 1.5] }), "point"),
        (json!({ "text": "a", "colour": "red" }), "colour"),
        (json!({ "text": "a", "id": "n9" }), "id"),
    ] {
        let message = format!("{:#}", app::add_note(&film, wrong.clone(), By::Person).unwrap_err());
        assert!(message.contains(about), "{wrong}: {message}");
    }
    assert!(!film.join("notes.json").exists());
    assert!(app::answer_note(&film, "n1", "Done", By::Agent, true).is_err());

    // A file that somebody broke by hand is reported and left alone.
    std::fs::write(film.join("notes.json"), "{ \"notes\": [").unwrap();
    assert!(format!("{:#}", app::notes(&film).unwrap_err()).contains("notes.json"));
    assert!(app::add_note(&film, json!({ "text": "a" }), By::Person).is_err());
    assert_eq!(std::fs::read_to_string(film.join("notes.json")).unwrap(), "{ \"notes\": [");
}

#[test]
fn notes_follow_their_scene_and_element() {
    let dir = film();
    let film = dir.join("film");
    add(&film, json!({ "text": "a", "scene": "opening", "item": { "kind": "element", "id": "title" }, "from": 1 }));
    let renamed = edit(
        &film,
        json!([{ "op": "rename", "path": "script/scenes/opening", "id": "start" }, { "op": "rename", "path": "template/layouts/title/elements/title", "id": "headline" }]),
        Author::Agent,
    );
    let note = app::notes(&film).unwrap()["notes"][0].clone();
    assert_eq!((&note["scene"], &note["item"]["id"]), (&json!("start"), &json!("headline")));
    app::undo(&film, renamed["seq"].as_u64().unwrap(), Author::Editor).unwrap();
    assert_eq!(app::notes(&film).unwrap()["notes"][0]["scene"], "opening");

    // A scene that comes before moves the moment.
    let new = json!({ "id": "first", "layout": "title", "length": 2, "fields": { "title": "A", "subtitle": "B" } });
    edit(&film, json!([{ "op": "insert", "path": "script/scenes", "value": new, "before": "opening" }]), Author::Agent);
    assert_eq!(app::notes(&film).unwrap()["notes"][0]["time"], 3.0);
    edit(&film, json!([{ "op": "remove", "path": "script/scenes/opening" }]), Author::Agent);
    let note = app::notes(&film).unwrap()["notes"][0].clone();
    assert_eq!((&note["gone"], &note["time"]), (&json!(true), &Value::Null));
}

#[test]
fn a_letter_waits_for_the_open_agent() {
    let dir = film();
    let film = dir.join("film");
    let (one, two) = (add(&film, json!({ "text": "Too linear", "scene": "opening" })), add(&film, json!({ "text": "Later" })));
    assert_eq!(notes::letter(&film).unwrap(), None);
    assert!(app::wait_for_notes(&film, "Codex", Some(Instant::now()), &mut || false).unwrap().is_none(), "nothing was sent");

    edit(&film, json!([{ "op": "set", "path": "script/scenes/opening/fields/title", "value": "By an agent" }]), Author::Agent);
    app::leave_letter(&film, "Codex", std::slice::from_ref(&one), Some("Be quick")).unwrap();
    assert_eq!(states(&film), [state("n1", "sent"), state("n2", "open")]);
    // Whoever only reads leaves the letter where it is.
    assert_eq!(app::notes(&film).unwrap()["message"], "Be quick");
    let got = app::wait_for_notes(&film, "Codex", None, &mut || false).unwrap().unwrap();
    assert_eq!((&got["message"], got["notes"].as_array().unwrap().len(), &got["notes"][0]["id"]), (&json!("Be quick"), 1, &json!("n1")));
    assert_eq!(notes::letter(&film).unwrap(), None);
    assert_eq!(states(&film)[0], state("n1", "sent"));

    app::answer_note(&film, "n1", "It overshoots now.", By::Agent, true).unwrap();
    assert_eq!(states(&film)[0], state("n1", "done"));
    // A reply of the person asks again; what the agent cannot do without an answer is open as well.
    app::answer_note(&film, "n1", "A little less", By::Person, false).unwrap();
    app::answer_note(&film, &two, "Which one?", By::Agent, false).unwrap();
    assert_eq!(states(&film), [state("n1", "open"), state("n2", "open")]);
    let replies = app::notes(&film).unwrap()["notes"][0]["replies"].clone();
    assert_eq!((&replies[0]["by"], &replies[1]["text"]), (&json!("agent"), &json!("A little less")));

    // Only what the person changed since the last letter is told, once for each place.
    for text in ["By hand", "By hand again"] {
        edit(&film, json!([{ "op": "set", "path": "script/scenes/opening/fields/title", "value": text }]), Author::Editor);
    }
    assert_eq!(app::changes_since(&film).unwrap(), Some(vec!["script/scenes/opening/fields/title".to_string()]));
    app::leave_letter(&film, "Codex", &[], None).unwrap();
    let got = app::wait_for_notes(&film, "Codex", None, &mut || false).unwrap().unwrap();
    assert_eq!((&got["changes"], &got["notes"]), (&json!(["script/scenes/opening/fields/title"]), &json!([])));
    assert!(app::leave_letter(&film, "Codex", &[], Some("  ")).is_err(), "there is nothing to say");
}

#[test]
fn letters_that_nobody_took_are_joined_or_taken_back() {
    let dir = film();
    let film = dir.join("film");
    let ids = ["a", "b", "c"].map(|text| add(&film, json!({ "text": text })));
    app::leave_letter(&film, "Codex", &ids[..2], Some("First")).unwrap();
    app::leave_letter(&film, "Codex", &ids[1..], Some("Second")).unwrap();
    let letter = notes::letter(&film).unwrap().unwrap();
    assert_eq!((letter.notes, letter.message.as_deref()), (ids.to_vec(), Some("First\nSecond")));
    // Another agent gets only what it is sent; the rest can be sent again.
    let told = app::send_notes(&film, "Codex", "codex", &ids[2..], None).unwrap();
    assert_eq!((told["notes"].as_array().unwrap().len(), &told["message"]), (1, &Value::Null));
    assert_eq!(states(&film), [state("n1", "open"), state("n2", "open"), state("n3", "sent")]);
    assert_eq!(notes::letter(&film).unwrap(), None);

    // An answer shows that the agent has read the letter.
    app::leave_letter(&film, "Codex", &ids, None).unwrap();
    app::answer_note(&film, "n2", "Done.", By::Agent, true).unwrap();
    assert_eq!(notes::letter(&film).unwrap(), None);
    app::unsent(&film, &ids).unwrap();
    assert_eq!(states(&film), [state("n1", "open"), state("n2", "done"), state("n3", "open")]);
    assert!(app::leave_letter(&film, "Codex", &ids[1..2], None).is_err(), "what is done needs a reply first");
}

#[test]
fn a_letter_loses_the_notes_that_the_person_takes_up_again() {
    let dir = film();
    let film = dir.join("film");
    let ids = ["a", "b"].map(|text| add(&film, json!({ "text": text })));
    let waiting = || notes::letter(&film).unwrap().map(|letter| letter.notes);
    app::leave_letter(&film, "Codex", &ids, None).unwrap();
    app::remove_notes(&film, &ids[..1]).unwrap();
    assert_eq!(waiting(), Some(vec!["n2".to_string()]));
    app::answer_note(&film, "n2", "No, wait", By::Person, false).unwrap();
    assert_eq!(waiting(), None, "nothing is left to say");
    // A message is worth taking without its notes.
    app::leave_letter(&film, "Codex", &ids[1..], Some("Hello")).unwrap();
    app::remove_notes(&film, &ids[1..]).unwrap();
    assert_eq!(waiting(), Some(vec![]));
    assert_eq!(app::wait_for_notes(&film, "Codex", None, &mut || false).unwrap().unwrap()["message"], "Hello");
}

#[test]
fn who_waits_is_known_and_gets_it_at_once() {
    let dir = film();
    let film = dir.join("film");
    let id = add(&film, json!({ "text": "a" }));
    assert_eq!(notes::listeners(&film), Vec::<String>::new());
    let waiting = {
        let film = film.clone();
        std::thread::spawn(move || app::wait_for_notes(&film, "Claude Code", Some(Instant::now() + Duration::from_secs(20)), &mut || false))
    };
    let began = Instant::now();
    while notes::listeners(&film).is_empty() {
        assert!(began.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(notes::listeners(&film), ["Claude Code"]);
    app::leave_letter(&film, "Claude Code", &[id], None).unwrap();
    assert_eq!(waiting.join().unwrap().unwrap().unwrap()["notes"][0]["id"], "n1");
    assert_eq!(notes::listeners(&film), Vec::<String>::new());
    // One that was killed left its mark, which counts for nothing.
    std::fs::write(film.join(".agentframes/agent/listener-999999999.json"), r#"{"name":"Ghost","born":"1"}"#).unwrap();
    assert_eq!(notes::listeners(&film), Vec::<String>::new());
    // Somebody who gives up stops waiting.
    assert!(app::wait_for_notes(&film, "Codex", None, &mut || true).unwrap().is_none());
}

#[test]
fn the_brief_is_a_text_of_the_film() {
    let dir = film();
    let film = dir.join("film");
    let answer =
        edit(&film, json!([{ "op": "set", "path": "script/brief", "value": "For people who never edited a film." }]), Author::Editor);
    assert_eq!(answer["findings"], json!([]));
    assert_eq!(app::get(&film, None).unwrap()["brief"], "For people who never edited a film.");
    assert_eq!(app::notes(&film).unwrap()["brief"], "For people who never edited a film.");
}
