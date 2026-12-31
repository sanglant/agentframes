mod common;

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, SystemTime};

use agentframes::project::history::{Author, EditError, Entry, Store};
use agentframes::project::ops::{apply, diff, Applied, Op, OpError};
use agentframes::project::Project;
use common::{link, small, write, TempDir};
use serde_json::{json, Value};

const LOGO: &str = "template/layouts/card/elements/label";

fn set(path: &str, value: Value) -> Op {
    Op::Set { path: path.into(), value }
}

fn remove(path: &str) -> Op {
    Op::Remove { path: path.into() }
}

fn insert(path: &str, value: Value, before: Option<&str>) -> Op {
    Op::Insert { path: path.into(), value, before: before.map(String::from) }
}

fn shift(path: &str, before: Option<&str>) -> Op {
    Op::Move { path: path.into(), before: before.map(String::from) }
}

fn rename(path: &str, id: &str) -> Op {
    Op::Rename { path: path.into(), id: id.into() }
}

/// The fixture film after a change, in its own folder.
fn film(change: impl FnOnce(&mut Project)) -> TempDir {
    let dir = TempDir::new();
    let mut project = small();
    change(&mut project);
    write(&project, dir.path());
    dir
}

fn revision(dir: &TempDir) -> String {
    Project::open(dir.path()).unwrap().revision()
}

fn text(project: &Project) -> String {
    format!("{:#}{:#}", project.script, project.template)
}

fn files(dir: &TempDir) -> [Vec<u8>; 2] {
    ["script.json", "template.json"].map(|name| std::fs::read(dir.join(name)).unwrap())
}

/// The value at a JSON pointer of the project on disk.
fn on_disk(dir: &TempDir, file: &str, pointer: &str) -> Value {
    let project = Project::open(dir.path()).unwrap();
    let value = if file == "script" { &project.script } else { &project.template };
    value.pointer(pointer).cloned().unwrap_or(Value::Null)
}

/// Every entry on disk, oldest first.
fn history(dir: &TempDir) -> Vec<Entry> {
    let mut entries: Vec<Entry> = std::fs::read_dir(dir.join(".agentframes/history"))
        .unwrap()
        .map(|file| file.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .filter_map(|path| serde_json::from_slice(&std::fs::read(path).unwrap()).ok())
        .collect();
    entries.sort_by_key(|entry| entry.seq);
    entries
}

fn no_part_files(dir: &Path) {
    for file in std::fs::read_dir(dir).unwrap().map(|file| file.unwrap()) {
        assert!(!file.file_name().to_string_lossy().contains(".part"), "{:?} was left behind", file.path());
        if file.file_type().unwrap().is_dir() {
            no_part_files(&file.path());
        }
    }
}

#[track_caller]
fn conflicts(result: Result<Entry, EditError>) -> Vec<(String, Value)> {
    match result {
        Err(EditError::Conflict(found)) => found.into_iter().map(|c| (c.path, c.current)).collect(),
        other => panic!("expected a conflict, got {other:#?}"),
    }
}

/// The codes and messages of a refused edit.
#[track_caller]
fn invalid(result: Result<Entry, EditError>) -> Vec<(String, String)> {
    match result {
        Err(EditError::Invalid(found)) => found.into_iter().map(|f| (f.code.to_string(), f.message)).collect(),
        other => panic!("expected a refusal, got {other:#?}"),
    }
}

/// Applies the operations and takes them back, which has to give the same text.
#[track_caller]
fn there_and_back(project: &Project, ops: &[Op]) -> (Project, Applied) {
    let mut changed = project.clone();
    let applied = apply(&mut changed, ops).unwrap();
    assert_ne!(text(&changed), text(project), "nothing changed");
    let mut back = changed.clone();
    apply(&mut back, &applied.inverse).unwrap();
    assert_eq!(text(&back), text(project), "after {:#?}", applied.inverse);
    let found = diff(project, &changed);
    let mut again = project.clone();
    apply(&mut again, &found).unwrap_or_else(|e| panic!("{e} in {found:#?}"));
    assert_eq!(text(&again), text(&changed), "after {found:#?}");
    (changed, applied)
}

/// A film that uses every kind of reference.
fn rich() -> Project {
    let mut p = small();
    p.script["audio"] = json!([{ "id": "pop", "src": "a.mp3", "role": "effect", "at": { "scene": "outro", "offset": 1 } }]);
    p.script["scenes"] = json!([
        { "id": "intro", "layout": "title", "length": 2, "fields": { "title": "A" } },
        { "id": "one", "layout": "card", "length": 2, "fields": { "label": "B", "rows": [{ "label": "x" }] },
          "cues": { "open": "word" }, "clips": [{ "id": "c1", "slot": "screen", "src": "a.mp4" }],
          "elements": [{ "after": "label", "element": { "id": "badge", "kind": "rect", "fill": "accent" } },
                       { "after": "badge", "element": { "id": "box", "kind": "group", "children": [{ "id": "dot", "kind": "rect" }] } }],
          "overrides": { "label": { "color": { "wide": "ink", "tall": "accent" } }, "badge": { "x": 4 },
                         "chapters": { "states": { "current": { "chapter": { "opacity": 0.5 } } } } } },
        { "id": "outro", "layout": "card", "length": 2, "fields": { "label": "C" }, "cues": { "open": 1 },
          "clips": [{ "id": "c1", "slot": "screen", "src": "b.mp4" }], "overrides": { "label": { "y": 80 } } }
    ]);
    let card = &mut p.template["layouts"]["card"]["elements"];
    card[1]["children"][1]["shadow"] = json!({ "dy": 1, "blur": 2, "color": "ink" });
    card[1]["children"][1]["motion"] = json!([{ "id": "m1", "at": { "cue": "open" }, "preset": "rise" }]);
    let more = json!([
        { "id": "screen", "kind": "clip", "motion": [{ "id": "m1", "at": { "clip": "c1" }, "preset": "rise" }] },
        { "id": "chapters", "kind": "repeat", "items": "scenes", "where": { "layout": "card" },
          "item": { "id": "chapter", "kind": "text", "style": "label", "field": "label",
                    "color": { "linear": { "angle": 0, "stops": [[0, "ink"], [1, "#fff"]] } } },
          "states": { "current": { "chapter": { "color": "accent" } } } },
        { "id": "rows", "kind": "repeat", "items": { "field": "rows" }, "item": { "id": "row", "kind": "text", "field": "label" } }
    ]);
    card.as_array_mut().unwrap().extend(more.as_array().unwrap().iter().cloned());
    p
}

#[test]
fn rich_film_is_accepted() {
    let dir = film(|p| *p = rich());
    let store = Store::open(dir.path()).unwrap();
    store.edit(&revision(&dir), Author::Agent, vec![set("script/scenes/intro/length", json!(3))]).unwrap();
}

#[test]
fn inverse_restores() {
    let p = rich();
    let new_scene = json!({ "id": "new", "layout": "title", "length": 1 });
    let element = |id: &str| json!({ "id": id, "kind": "group", "children": [{ "id": format!("{id}-inner"), "kind": "rect" }] });
    for ops in [
        vec![set("script/scenes/one/fields/label", json!({ "en": "a", "pl": "b" }))],
        vec![set("template/layouts/card/elements/label/x", json!(180))],
        vec![set("script/scenes/one/elements/badge/after", json!("card"))],
        vec![set("script/scenes/one/elements/badge/fill", json!("ink"))],
        // Objects on the way are created, and taken away again.
        vec![set("script/scenes/intro/overrides/heading/shadow/blur", json!(4))],
        vec![set("script/scenes/one/overrides/label/x", json!(1)), set("script/scenes/one/overrides/label/x", json!(2))],
        vec![set("template/layouts/card/elements/chapter", json!({ "id": "chapter", "kind": "group" }))],
        vec![set("template/layouts/card/elements/rows/item", json!({ "id": "other", "kind": "group" }))],
        vec![set("template/layouts/card/elements/card/children", json!([{ "id": "label", "kind": "text" }]))],
        vec![remove("script/scenes/one/overrides")],
        vec![remove("script/scenes/one/elements/badge/after")],
        vec![remove("script/scenes/intro")],
        vec![remove("template/layouts/card/elements/rule")],
        vec![remove("script/scenes/one/elements/dot")],
        vec![insert("script/scenes", new_scene.clone(), Some("one"))],
        vec![insert("script/scenes", new_scene, None)],
        vec![insert("template/layouts/card/elements/card/children", element("new"), Some("label"))],
        vec![insert("script/scenes/intro/clips", json!({ "slot": "s", "src": "a" }), None)],
        vec![insert("script/scenes/intro/overrides/heading/motion", json!({ "preset": "rise" }), None)],
        vec![shift("script/scenes/intro", None)],
        vec![shift("script/scenes/outro", Some("intro"))],
        vec![shift("template/layouts/card/elements/label", Some("rule"))],
        vec![shift("template/tokens/colors/accent", Some("paper"))],
        vec![rename("script/scenes/outro", "last")],
        vec![rename("template/layouts/card", "chapter")],
        vec![rename("template/layouts/card/elements/label", "caption")],
        vec![rename("template/layouts/card/elements/chapter", "part")],
        vec![rename("template/tokens/colors/ink", "black")],
        vec![rename("script/audio/pop", "click")],
        // A whole list of changes goes back as one.
        vec![
            insert("script/scenes", json!({ "id": "x", "layout": "card", "length": 1, "clips": [{ "slot": "screen", "src": "a" }] }), None),
            set("script/scenes/x/fields/label", json!("X")),
            shift("script/scenes/x", Some("one")),
            rename("script/scenes/x", "y"),
            remove("template/layouts/card/elements/rule"),
        ],
        // The name is in use while the list is applied, but not at its end.
        vec![remove("template/tokens/colors/paper"), set("template/tokens/colors/paper", json!("#fff"))],
    ] {
        there_and_back(&p, &ops);
    }
}

#[test]
fn json_form() {
    let ops = json!([
        { "op": "set", "path": "script/fps", "value": 25 },
        { "op": "remove", "path": "script/scenes/intro" },
        { "op": "insert", "path": "script/scenes", "value": { "id": "a" }, "before": "outro" },
        { "op": "move", "path": "script/scenes/a" },
        { "op": "rename", "path": "script/scenes/a", "id": "b" }
    ]);
    let read: Vec<Op> = serde_json::from_value(ops.clone()).unwrap();
    assert_eq!(read[3], shift("script/scenes/a", None));
    assert_eq!(serde_json::to_value(&read).unwrap(), ops);
    for wrong in
        [json!({ "op": "set", "path": "a" }), json!({ "op": "move", "path": "a", "befor": "b" }), json!({ "op": "put", "path": "a" })]
    {
        assert!(serde_json::from_value::<Op>(wrong.clone()).is_err(), "{wrong} was read");
    }
}

#[test]
fn ids_are_guarded() {
    let mut p = rich();
    apply(&mut p, &[insert("script/scenes/one/clips", json!({ "slot": "screen", "src": "z" }), None)]).unwrap();
    assert_eq!(p.script["scenes"][1]["clips"][1]["id"], "c2");
    for ops in [
        set("script/scenes/one/id", json!("two")),
        remove("script/scenes/one/id"),
        remove("template/layouts/card/elements/chapter/id"),
        set("script/scenes/one", json!({ "id": "two" })),
        set("script/scenes/one", json!({ "layout": "card" })),
        set("script/scenes/one/clips/c1", json!({ "id": "c7", "slot": "screen", "src": "z" })),
        insert("script/scenes", json!({ "layout": "card" }), None),
        insert("script/scenes", json!({ "id": "outro" }), None),
        insert("script/scenes", json!({ "id": "a/b" }), None),
        insert("script/scenes", json!({ "id": "x" }), Some("nowhere")),
        insert("script/outputs", json!("x"), None),
        insert("script/outputs", json!({ "id": "x" }), None),
        insert("script/scenes/one/fields", json!({ "id": "x" }), None),
        set("script/scenes/nowhere/length", json!(1)),
        set("script/scenes/one/clips/c9/src", json!("a")),
        set("script/scenes/intro/clips/c9/src", json!("a")),
        set("script/scenes/one/length/en/x", json!(1)),
        set("script/outputs/0", json!("x")),
        set("scenes/one/length", json!(1)),
        set("script//fps", json!(1)),
        set("script", json!(1)),
        remove("script"),
        remove("script/scenes/one/nothing"),
        shift("script/scenes/one", Some("nowhere")),
        rename("script/scenes/one", "outro"),
        rename("script/scenes/one", ""),
        rename("template/layouts/card/elements/label", "rule"),
        rename("template/tokens/colors/ink", "accent"),
        rename("script/scenes/one/length", "x"),
    ] {
        let before = text(&p);
        let error = apply(&mut p, std::slice::from_ref(&ops)).expect_err(&format!("{ops:?} was accepted"));
        assert!(matches!(error, OpError::Place { .. }), "{ops:?}: {error}");
        assert_eq!(text(&p), before);
    }
}

#[test]
fn nested_elements_have_short_paths() {
    let p = rich();
    let long = there_and_back(&p, &[set("template/layouts/card/elements/card/children/label/x", json!(9))]).1;
    let short = there_and_back(&p, &[set("template/layouts/card/elements/label/x", json!(9))]).1;
    assert_eq!(long.touched, short.touched);
    assert_eq!(short.touched, ["template/layouts/card/elements/label/x"]);
    let item = there_and_back(&p, &[set("template/layouts/card/elements/chapters/item/x", json!(9))]).1;
    assert_eq!(item.touched, ["template/layouts/card/elements/chapter/x"]);
}

#[test]
fn same_id_in_two_variants() {
    let mut p = small();
    let elements = &mut p.template["layouts"]["title"]["elements"];
    let list = elements.clone();
    *elements = json!({ "wide": list, "tall": list });
    let error = apply(&mut p, &[set("template/layouts/title/elements/heading/x", json!(1))]).unwrap_err().to_string();
    assert!(error.contains("elements/wide/heading") && error.contains("elements/tall/heading"), "{error}");
    let (changed, _) = there_and_back(&p, &[set("template/layouts/title/elements/tall/heading/x", json!(1))]);
    assert_eq!(changed.template["layouts"]["title"]["elements"]["tall"][1]["x"], 1);
    assert_eq!(changed.template["layouts"]["title"]["elements"]["wide"][1]["x"], 90);

    // One item written per variant.
    let mut p = small();
    p.script["scenes"][0]["clips"] =
        json!([{ "en": { "id": "c1", "slot": "s", "src": "a" }, "pl": { "id": "c1", "slot": "s", "src": "b" } }]);
    there_and_back(&p, &[set("script/scenes/intro/clips/c1/pl/src", json!("c"))]);
}

#[test]
fn rename_updates_refs() {
    let p = rich();
    let renamed = |path: &str, id: &str, old: &str| {
        let (after, applied) = there_and_back(&p, &[rename(path, id)]);
        assert!(applied.touched.contains(&path.to_string()), "{:?}", applied.touched);
        assert!(!text(&after).contains(&format!("\"{old}\"")), "{old} is still in {}", text(&after));
        after
    };
    let after = renamed("template/tokens/colors/ink", "black", "ink");
    assert_eq!(after.template["layouts"]["card"]["elements"][3]["item"]["color"]["linear"]["stops"][0][1], "black");
    assert_eq!(after.script["scenes"][1]["overrides"]["label"]["color"]["wide"], "black");
    renamed("template/tokens/fonts/bold", "strong", "bold");
    renamed("template/presets/rise", "up", "rise");
    renamed("script/scenes/outro", "last", "outro");
    let after = renamed("template/layouts/card", "panel", "none");
    assert_eq!(after.script["scenes"][2]["layout"], "panel");
    assert_eq!(after.template["layouts"]["panel"]["elements"][3]["where"]["layout"], "panel");
    assert_eq!(after.template["layouts"].as_object().unwrap().keys().collect::<Vec<_>>(), ["title", "panel"]);
    assert_eq!(after.template["layouts"]["panel"]["elements"][1]["id"], "card", "an element is not its layout");
    let after = renamed("template/layouts/card/elements/chapter", "part", "chapter");
    assert!(after.script["scenes"][1]["overrides"]["chapters"]["states"]["current"]["part"].is_object());
    let after = renamed("template/layouts/card/elements/screen", "window", "screen");
    assert_eq!(after.script["scenes"][2]["clips"][0]["slot"], "window");
    let after = renamed("script/scenes/one/elements/badge", "sticker", "badge");
    assert_eq!(after.script["scenes"][1]["elements"][1]["after"], "sticker");
    let (after, _) = there_and_back(&p, &[rename("template/tokens/text/label", "small")]);
    assert_eq!(after.template["layouts"]["card"]["elements"][1]["children"][1]["style"], "small");
    assert_eq!(after.template["layouts"]["card"]["elements"][1]["children"][1]["id"], "label");

    // An element with changes in two scenes.
    let (after, _) = there_and_back(&p, &[rename("template/layouts/card/elements/label", "caption")]);
    for scene in [1, 2] {
        let overrides = &after.script["scenes"][scene]["overrides"];
        assert!(overrides["caption"].is_object() && overrides.get("label").is_none(), "{overrides}");
    }
    assert_eq!(after.script["scenes"][1]["elements"][0]["after"], "caption");
    assert_eq!(after.script["scenes"][1]["overrides"].as_object().unwrap().keys().next().unwrap(), "caption", "the order changed");
    assert_eq!(after.script["scenes"][1]["fields"]["label"], "B", "a field is not an element");
    assert_eq!(after.template["tokens"]["text"]["label"]["size"], 56, "a text style is not an element");
}

#[test]
fn renames_across_scenes_of_a_layout() {
    // The layout's motion waits for a cue that both scenes define, so both follow.
    let p = rich();
    let (after, _) = there_and_back(&p, &[rename("script/scenes/one/cues/open", "start")]);
    assert_eq!(after.script["scenes"][1]["cues"], json!({ "start": "word" }));
    assert_eq!(after.script["scenes"][2]["cues"], json!({ "start": 1 }));
    assert_eq!(after.template["layouts"]["card"]["elements"][1]["children"][1]["motion"][0]["at"]["cue"], "start");
    let (after, _) = there_and_back(&p, &[rename("script/scenes/outro/clips/c1", "main")]);
    assert_eq!(after.script["scenes"][1]["clips"][0]["id"], "main");
    assert_eq!(after.template["layouts"]["card"]["elements"][2]["motion"][0]["at"]["clip"], "main");
    let (after, _) = there_and_back(&p, &[rename("script/scenes/one/fields/label", "text")]);
    let elements = &after.template["layouts"]["card"]["elements"];
    assert_eq!((&elements[1]["children"][1]["field"], &elements[3]["item"]["field"]), (&json!("text"), &json!("text")));
    assert_eq!(elements[4]["item"]["field"], "label", "a column of the rows is not a field");
    assert_eq!(after.script["scenes"][2]["fields"], json!({ "text": "C" }));

    // A scene that has the new name already would lose the difference.
    let mut p = rich();
    p.script["scenes"][2]["cues"] = json!({ "start": 1 });
    assert!(matches!(apply(&mut p, &[rename("script/scenes/one/cues/open", "start")]), Err(OpError::Place { .. })));

    // Nothing shared uses this cue, so the other scene keeps its own.
    let mut p = rich();
    p.template["layouts"]["card"]["elements"][1]["children"][1]["motion"] = json!([]);
    let (after, _) = there_and_back(&p, &[rename("script/scenes/one/cues/open", "start")]);
    assert_eq!(after.script["scenes"][2]["cues"], json!({ "open": 1 }));
}

#[test]
fn remove_in_use() {
    let used = |p: &Project, path: &str| match apply(&mut p.clone(), &[remove(path)]) {
        Err(OpError::InUse(uses)) => uses,
        other => panic!("{path}: {other:?}"),
    };
    let mut p = small();
    p.template["tokens"]["colors"]["red"] = json!("#f00");
    p.template["layouts"]["title"]["elements"][0]["fill"] = json!({ "wide": "red", "tall": "paper" });
    p.template["layouts"]["card"]["elements"][1]["children"][0]["fill"] = json!("red");
    let uses = ["template/layouts/card/elements/rule/fill", "template/layouts/title/elements/background/fill/wide"];
    assert_eq!(used(&p, "template/tokens/colors/red"), uses);

    let p = rich();
    let one = "script/scenes/one";
    assert_eq!(used(&p, "script/scenes/outro"), ["script/audio/pop/at/scene"]);
    assert_eq!(used(&p, "template/layouts/title"), ["script/scenes/intro/layout"]);
    assert_eq!(
        used(&p, "template/layouts/card/elements/screen"),
        [format!("{one}/clips/c1/slot"), "script/scenes/outro/clips/c1/slot".into()]
    );
    let label = [format!("{one}/elements/badge/after"), format!("{one}/overrides/label"), "script/scenes/outro/overrides/label".into()];
    assert_eq!(used(&p, "template/layouts/card/elements/label"), label);
    assert_eq!(used(&p, "template/layouts/card/elements/card"), label, "an element inside is in use");
    assert_eq!(used(&p, &format!("{one}/elements/badge")), [format!("{one}/elements/box/after"), format!("{one}/overrides/badge")]);
    assert_eq!(used(&p, &format!("{one}/clips/c1")), ["template/layouts/card/elements/screen/motion/m1/at/clip"]);
    assert_eq!(used(&p, &format!("{one}/cues/open")), ["template/layouts/card/elements/label/motion/m1/at/cue"]);
    assert_eq!(used(&p, "template/presets/rise").len(), 3);
    assert_eq!(used(&p, "template/tokens/fonts/bold").len(), 2);

    let dir = film(|p| *p = rich());
    let store = Store::open(dir.path()).unwrap();
    let before = files(&dir);
    match store.edit(&revision(&dir), Author::Editor, vec![remove("template/layouts/card/elements/label")]) {
        Err(EditError::InUse(uses)) => assert_eq!(uses, label),
        other => panic!("{other:?}"),
    }
    assert_eq!(files(&dir), before);
    // Gone together with its uses.
    let both = vec![remove("script/audio/pop"), remove("script/scenes/outro")];
    store.edit(&revision(&dir), Author::Editor, both.into_iter().rev().collect()).unwrap();
}

#[test]
fn all_or_nothing() {
    let dir = film(|_| {});
    let store = Store::open(dir.path()).unwrap();
    let base = revision(&dir);
    store.edit(&base, Author::Agent, vec![set("script/fps", json!(25))]).unwrap();
    let (before, entries) = (files(&dir), history(&dir).len());
    let good = set("script/fps", json!(50));
    for bad in [
        set("script/scenes/intro/lenght", json!(1)),
        remove("script/scenes/nowhere"),
        remove("template/tokens/colors/ink"),
        set("script/scenes/intro/layout", json!("nowhere")),
    ] {
        store.edit(&revision(&dir), Author::Agent, vec![good.clone(), bad]).unwrap_err();
        assert_eq!((files(&dir), history(&dir).len()), (before.clone(), entries));
    }
    no_part_files(dir.path());
}

#[test]
fn entry_has_everything() {
    let dir = film(|_| {});
    let base = revision(&dir);
    let store = Store::open(dir.path()).unwrap();
    let ops = vec![set("script/fps", json!(25))];
    let entry = store.edit(&base, Author::Agent, ops.clone()).unwrap();
    assert_eq!((entry.seq, entry.author, entry.ops.clone(), entry.undoes), (2, Author::Agent, ops, None));
    assert_eq!((entry.revision.clone(), entry.parent.clone()), (revision(&dir), Some(base.clone())));
    assert_eq!(entry.inverse, [set("script/fps", json!(30))]);
    assert_eq!(entry.touched, ["script/fps"]);
    assert_eq!((&entry.script["fps"], &entry.template), (&json!(25), &small().template));
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
    assert!((now - 60_000..=now).contains(&entry.at), "{}", entry.at);
    assert_eq!(entry.notice, None);

    let entries = history(&dir);
    assert_eq!(entries.iter().map(|e| (e.seq, e.author)).collect::<Vec<_>>(), [(1, Author::Outside), (2, Author::Agent)]);
    assert_eq!((&entries[0].revision, &entries[0].parent), (&base, &None));
    assert_eq!(json!(entries[1]), json!(entry));
    assert_eq!(std::fs::read_to_string(dir.join(".agentframes/.gitignore")).unwrap(), "*\n");
    assert!(!dir.join(".agentframes/pending.json").exists());
    let since: Vec<u64> = store.since(&base).unwrap().iter().map(|e| e.seq).collect();
    assert_eq!(since, [2]);
    assert!(store.since(&entry.revision).unwrap().is_empty());
    assert!(matches!(store.since("0123456789ab").unwrap_err().downcast(), Ok(EditError::UnknownBase)));
    assert!(matches!(store.edit("0123456789ab", Author::Agent, vec![]), Err(EditError::UnknownBase)));
}

#[test]
fn other_property_passes() {
    let dir = film(|_| {});
    let store = Store::open(dir.path()).unwrap();
    let base = revision(&dir);
    store.edit(&base, Author::Editor, vec![set(&format!("{LOGO}/x"), json!(180))]).unwrap();
    store.edit(&base, Author::Agent, vec![set("script/scenes/outro/fields/label/pl", json!("Weź"))]).unwrap();
    store.edit(&base, Author::Agent, vec![set("script/scenes/outro/fields/label/en", json!("Take"))]).unwrap();
    // Both create the same objects around their values.
    store.edit(&base, Author::Agent, vec![set("script/scenes/intro/overrides/heading/x", json!(1))]).unwrap();
    store.edit(&base, Author::Editor, vec![set("script/scenes/intro/overrides/heading/y", json!(2))]).unwrap();
    // Two new items in one list.
    let scene = |id: &str| json!({ "id": id, "layout": "title", "length": 1 });
    store.edit(&base, Author::Agent, vec![insert("script/scenes", scene("a"), None)]).unwrap();
    store.edit(&base, Author::Editor, vec![insert("script/scenes", scene("b"), None)]).unwrap();
    assert_eq!(on_disk(&dir, "template", "/layouts/card/elements/1/children/1/x"), 180);
    assert_eq!(on_disk(&dir, "script", "/scenes/1/fields/label"), json!({ "en": "Take", "pl": "Weź", "pl+social": "Pobierz za darmo" }));
    assert_eq!(on_disk(&dir, "script", "/scenes/0/overrides"), json!({ "heading": { "x": 1, "y": 2 } }));
    assert_eq!((on_disk(&dir, "script", "/scenes/2/id"), on_disk(&dir, "script", "/scenes/3/id")), (json!("a"), json!("b")));
}

#[test]
fn same_property_conflict() {
    let dir = film(|_| {});
    let store = Store::open(dir.path()).unwrap();
    let base = revision(&dir);
    let path = format!("{LOGO}/x");
    store.edit(&base, Author::Editor, vec![set(&path, json!(180))]).unwrap();
    let before = files(&dir);
    assert_eq!(conflicts(store.edit(&base, Author::Agent, vec![set(&path, json!(90))])), [(path.clone(), json!(180))]);
    // The same place under its long name.
    let long = "template/layouts/card/elements/card/children/label/x";
    assert_eq!(conflicts(store.edit(&base, Author::Agent, vec![set(long, json!(90))])), [(path.clone(), json!(180))]);
    // One conflict stops the whole list.
    let both = vec![set("script/fps", json!(25)), set(&path, json!(90))];
    assert_eq!(conflicts(store.edit(&base, Author::Agent, both)).len(), 1);
    assert_eq!(files(&dir), before);
    // Both want the same, so nothing is lost.
    store.edit(&base, Author::Agent, vec![set(&path, json!(180)), set("script/fps", json!(25))]).unwrap();
    store.edit(&revision(&dir), Author::Agent, vec![set(&path, json!(90))]).unwrap();
}

#[test]
fn conflicts_with_a_removed_or_replaced_parent() {
    let scene = "script/scenes/outro";
    let element = "template/layouts/card/elements";
    let extra = json!({ "id": "extra", "kind": "group" });
    for (first, second, path, current) in [
        (remove(scene), set(&format!("{scene}/fields/label/pl"), json!("x")), format!("{scene}/fields/label/pl"), Value::Null),
        (remove(scene), insert(&format!("{scene}/clips"), json!({ "slot": "a", "src": "b" }), None), format!("{scene}/clips"), Value::Null),
        (remove(scene), shift(scene, Some("intro")), scene.into(), Value::Null),
        (remove(scene), remove(scene), scene.into(), Value::Null),
        (remove(scene), rename(scene, "last"), scene.into(), Value::Null),
        (
            remove(scene),
            insert("script/scenes", json!({ "id": "a", "layout": "title", "length": 1 }), Some("outro")),
            scene.into(),
            Value::Null,
        ),
        (
            set(&format!("{scene}/fields"), json!({ "label": "a" })),
            set(&format!("{scene}/fields/label"), json!("b")),
            format!("{scene}/fields/label"),
            json!("a"),
        ),
        (set(&format!("{scene}/fields/label/en"), json!("a")), remove(scene), scene.into(), Value::Null),
        // The label lies inside the card, though its path does not say so.
        (remove(&format!("{element}/card")), set(&format!("{element}/label/x"), json!(1)), format!("{element}/label/x"), Value::Null),
        (
            remove(&format!("{element}/card")),
            insert(&format!("{element}/card/children"), extra.clone(), None),
            format!("{element}/card/children"),
            Value::Null,
        ),
        (
            insert(&format!("{element}/card/children"), extra.clone(), None),
            remove(&format!("{element}/card")),
            format!("{element}/card"),
            Value::Null,
        ),
        (
            insert(&format!("{element}/card/children"), extra.clone(), None),
            set(&format!("{element}/card/children"), json!([])),
            format!("{element}/card/children"),
            Value::Null,
        ),
        (
            insert(element, extra.clone(), None),
            insert(&format!("{element}/card/children"), extra.clone(), None),
            format!("{element}/extra"),
            extra.clone(),
        ),
        (rename(scene, "last"), set(&format!("{scene}/length"), json!(1)), format!("{scene}/length"), Value::Null),
        (rename(scene, "last"), rename(scene, "end"), scene.into(), Value::Null),
        (
            rename(&format!("{element}/label"), "text"),
            set(&format!("{element}/label/x"), json!(1)),
            format!("{element}/label/x"),
            Value::Null,
        ),
        (
            rename(&format!("{element}/label"), "text"),
            set(&format!("{element}/card/children/label/x"), json!(1)),
            format!("{element}/card/children/label/x"),
            Value::Null,
        ),
    ] {
        let dir = film(|p| {
            // Nothing else refers to what is removed here.
            p.script["scenes"][1].as_object_mut().unwrap().shift_remove("overrides");
        });
        let store = Store::open(dir.path()).unwrap();
        let base = revision(&dir);
        store.edit(&base, Author::Editor, vec![first.clone()]).unwrap_or_else(|e| panic!("{first:?}: {e}"));
        let before = files(&dir);
        let found = conflicts(store.edit(&base, Author::Agent, vec![second.clone()]));
        assert_eq!(found[0].0, path, "{first:?} then {second:?}: {found:?}");
        if !matches!(second, Op::Remove { .. }) && current != Value::Null {
            assert_eq!(found[0].1, current);
        }
        assert_eq!(files(&dir), before);
    }
}

#[test]
fn reorder_no_conflict() {
    let dir = film(|p| {
        let third = json!({ "id": "third", "layout": "title", "length": 1 });
        p.script["scenes"].as_array_mut().unwrap().push(third);
    });
    let store = Store::open(dir.path()).unwrap();
    let base = revision(&dir);
    let title = "script/scenes/intro/fields/title/en";
    store.edit(&base, Author::Editor, vec![shift("script/scenes/intro", None)]).unwrap();
    store.edit(&base, Author::Agent, vec![set(title, json!("Fast"))]).unwrap();
    assert_eq!(on_disk(&dir, "script", "/scenes/2/fields/title/en"), "Fast");
    let found = conflicts(store.edit(&base, Author::Agent, vec![shift("script/scenes/third", Some("outro"))]));
    assert_eq!(found, [("script/scenes".to_string(), json!(["outro", "third", "intro"]))]);

    // The other way round, and moving next to an edited item.
    let base = revision(&dir);
    store.edit(&base, Author::Agent, vec![set(title, json!("Faster"))]).unwrap();
    store.edit(&base, Author::Editor, vec![shift("script/scenes/intro", Some("outro"))]).unwrap();
    assert_eq!(on_disk(&dir, "script", "/scenes/0/fields/title/en"), "Faster");
}

#[test]
fn outside_edit_recorded() {
    let dir = film(|_| {});
    let store = Store::open(dir.path()).unwrap();
    let base = revision(&dir);
    store.edit(&base, Author::Agent, vec![set("script/fps", json!(25))]).unwrap();
    let base = revision(&dir);
    let mut project = Project::open(dir.path()).unwrap();
    project.script["scenes"][0]["length"] = json!(7);
    project.script["scenes"].as_array_mut().unwrap().swap(0, 1);
    write(&project, dir.path());
    let length = "script/scenes/intro/length";
    assert_eq!(conflicts(store.edit(&base, Author::Editor, vec![set(length, json!(3))])), [(length.to_string(), json!(7))]);
    let entry = store.edit(&base, Author::Editor, vec![set("script/fps", json!(30))]).unwrap();
    let entries = history(&dir);
    assert_eq!(entries.iter().map(|e| e.author).collect::<Vec<_>>(), [Author::Outside, Author::Agent, Author::Outside, Author::Editor]);
    assert_eq!(entries[2].ops, [set(length, json!(7)), shift("script/scenes/outro", Some("intro"))]);
    assert_eq!((entries[2].parent.as_ref(), &entries[2].revision), (Some(&base), &project.revision()));
    assert_eq!(entry.parent, Some(project.revision()));

    // White space alone is no change.
    let text = std::fs::read_to_string(dir.join("script.json")).unwrap();
    std::fs::write(dir.join("script.json"), text.replace("  ", "    ")).unwrap();
    store.edit(&revision(&dir), Author::Editor, vec![set("script/fps", json!(24))]).unwrap();
    assert_eq!(history(&dir).len(), 5);

    // An edit from outside can be taken back like any other.
    store.undo(3, Author::Editor).unwrap();
    assert_eq!(on_disk(&dir, "script", "/scenes/0/length"), 2);
}

#[test]
fn broken_file_blocks() {
    let dir = film(|_| {});
    let base = revision(&dir);
    let store = Store::open(dir.path()).unwrap();
    let broken = "{\n  \"fps\": 30,\n  oops\n}";
    std::fs::write(dir.join("script.json"), broken).unwrap();
    for result in [store.edit(&base, Author::Agent, vec![set("script/fps", json!(25))]), store.undo(1, Author::Agent)] {
        let error = result.unwrap_err().to_string();
        for part in ["script.json", "line 3", "column 3"] {
            assert!(error.contains(part), "no {part} in {error}");
        }
    }
    assert_eq!(std::fs::read_to_string(dir.join("script.json")).unwrap(), broken);
    assert_eq!(history(&dir).len(), 1);
    // A store opens all the same, so that the history can be read.
    Store::open(dir.path()).unwrap();
    assert!(Store::open(Path::new("/nonexistent")).is_err());
}

#[test]
fn undo_after_change() {
    let dir = film(|_| {});
    let store = Store::open(dir.path()).unwrap();
    let start = files(&dir);
    let edit = |author, ops| store.edit(&revision(&dir), author, ops).unwrap();
    let x = format!("{LOGO}/x");
    let first = edit(Author::Editor, vec![set(&x, json!(1))]);
    let second = edit(Author::Editor, vec![set(&x, json!(2))]);
    assert_eq!(conflicts(store.undo(first.seq, Author::Editor)), [(x.clone(), json!(2))]);
    let undone = store.undo(second.seq, Author::Editor).unwrap();
    assert_eq!((undone.undoes, undone.seq, undone.author), (Some(second.seq), second.seq + 1, Author::Editor));
    assert_eq!(undone.ops, second.inverse);
    // The value is again the one the first edit wrote.
    store.undo(first.seq, Author::Editor).unwrap();
    assert_eq!(files(&dir), start);
    // Taking back an undo makes the change again.
    store.undo(undone.seq + 1, Author::Editor).unwrap();
    assert_eq!(on_disk(&dir, "template", "/layouts/card/elements/1/children/1/x"), 1);

    for (seq, part) in [(1, "nothing"), (99, "99")] {
        let found = invalid(store.undo(seq, Author::Editor));
        assert!(found[0].1.contains(part), "{found:?}");
    }
}

#[test]
fn undo_keeps_what_others_added() {
    let dir = film(|_| {});
    let store = Store::open(dir.path()).unwrap();
    let edit = |ops| store.edit(&revision(&dir), Author::Editor, ops).unwrap().seq;
    let mine = edit(vec![set("script/scenes/intro/overrides/heading/x", json!(1))]);
    edit(vec![set("script/scenes/intro/overrides/background/opacity", json!(0.5))]);
    let undone = store.undo(mine, Author::Editor).unwrap().seq;
    let others = json!({ "heading": {}, "background": { "opacity": 0.5 } });
    let left = on_disk(&dir, "script", "/scenes/0/overrides");
    assert!(left == others || left == json!({ "background": { "opacity": 0.5 } }), "{left}");
    // Redo creates only what is missing.
    store.undo(undone, Author::Editor).unwrap();
    assert_eq!(on_disk(&dir, "script", "/scenes/0/overrides/background/opacity"), 0.5);
    assert_eq!(on_disk(&dir, "script", "/scenes/0/overrides/heading/x"), 1);

    // The list came into being with the first clip; the second one stays.
    let clip = |id: &str| json!({ "id": id, "slot": "screen", "src": "a.mp4" });
    let slot = json!({ "id": "screen", "kind": "clip" });
    edit(vec![insert("template/layouts/title/elements", slot, None)]);
    let first = edit(vec![insert("script/scenes/intro/clips", clip("a"), None)]);
    edit(vec![insert("script/scenes/intro/clips", clip("b"), None)]);
    store.undo(first, Author::Editor).unwrap();
    assert_eq!(on_disk(&dir, "script", "/scenes/0/clips"), json!([clip("b")]));

    // A move can be taken back after another scene was added.
    let scene = json!({ "id": "new", "layout": "title", "length": 1 });
    let moved = edit(vec![shift("script/scenes/outro", Some("intro"))]);
    edit(vec![insert("script/scenes", scene, Some("intro"))]);
    store.undo(moved, Author::Editor).unwrap();
    let ids: Vec<Value> = (0..3).map(|i| on_disk(&dir, "script", &format!("/scenes/{i}/id"))).collect();
    assert_eq!(ids, ["new", "intro", "outro"]);

    // Removing the scene would now lose an edit inside it.
    let scene = json!({ "id": "late", "layout": "title", "length": 1 });
    let added = edit(vec![insert("script/scenes", scene, None)]);
    edit(vec![set("script/scenes/late/length", json!(9))]);
    assert_eq!(conflicts(store.undo(added, Author::Editor))[0].0, "script/scenes/late");

    // A cue may be used before it is defined, so its first definition can go again.
    edit(vec![set("template/layouts/title/elements/heading/motion/m1/at", json!({ "cue": "open" }))]);
    let cue = edit(vec![set("script/scenes/intro/cues/open", json!("fast"))]);
    store.undo(cue, Author::Editor).unwrap();
}

#[test]
fn undo_of_a_rename() {
    let dir = film(|_| {});
    let store = Store::open(dir.path()).unwrap();
    let edit = |ops| store.edit(&revision(&dir), Author::Editor, ops).unwrap().seq;
    let renamed = edit(vec![rename("script/scenes/outro", "last")]);
    edit(vec![set("script/scenes/last/length", json!(9))]);
    store.undo(renamed, Author::Editor).unwrap();
    assert_eq!((on_disk(&dir, "script", "/scenes/1/id"), on_disk(&dir, "script", "/scenes/1/length")), (json!("outro"), json!(9)));
}

#[test]
fn error_level() {
    let dir = film(|_| {});
    let store = Store::open(dir.path()).unwrap();
    let edit = |ops| store.edit(&revision(&dir), Author::Agent, ops);
    let clip = json!({ "id": "c1", "slot": "screen", "src": "nowhere.mp4" });
    let slot = json!({ "id": "screen", "kind": "clip" });
    edit(vec![insert("template/layouts/title/elements", slot, None), insert("script/scenes/intro/clips", clip, None)]).unwrap();
    // While a translation is written, and before a field or a cue exists.
    edit(vec![set("script/scenes/intro/fields/title", json!({ "en": "a" }))]).unwrap();
    edit(vec![set("script/scenes/intro/fields/title", json!({ "pl": "a", "social": "b", "en": "c" }))]).unwrap();
    edit(vec![set("template/layouts/title/elements/heading/field", json!("subtitle"))]).unwrap();
    edit(vec![set("template/layouts/title/elements/heading/motion/m1/at", json!({ "cue": "open" }))]).unwrap();
    edit(vec![set("template/layouts/title/elements/heading/motion/m1/at", json!({ "clip": "later" }))]).unwrap();
    // That clip can come, and go again by undo; a plain removal still names its use.
    let later = json!({ "id": "later", "slot": "screen", "src": "a.mp4" });
    let added = edit(vec![insert("script/scenes/intro/clips", later, None)]).unwrap();
    let refused = edit(vec![remove("script/scenes/intro/clips/later")]);
    assert!(matches!(refused, Err(EditError::InUse(_))), "{refused:?}");
    store.undo(added.seq, Author::Agent).unwrap();

    let heading = "template/layouts/title/elements/heading";
    let before = files(&dir);
    for (op, code, part) in [
        (set("script/scenes/intro/layout", json!("titl")), "unknown-reference", "did you mean title"),
        (set(&format!("{heading}/color"), json!("inc")), "unknown-reference", "inc"),
        (set(&format!("{heading}/color"), json!({ "wide": "ink", "tall": "inc" })), "unknown-reference", "color/tall"),
        (set(&format!("{heading}/style"), json!("none")), "unknown-reference", "style"),
        (set("template/tokens/text/label/font", json!("none")), "unknown-reference", "font"),
        (set(&format!("{heading}/motion/m1/preset"), json!("none")), "unknown-reference", "preset"),
        (
            set("script/scenes/intro/overrides/heading/motion", json!([{ "preset": "rise", "at": { "clip": "none" } }])),
            "unknown-reference",
            "clip",
        ),
        (set("script/scenes/intro/clips/c1/slot", json!("heading")), "unknown-reference", "slot"),
        (set("script/scenes/intro/overrides/hedding/x", json!(1)), "unknown-reference", "hedding"),
        (
            insert("script/scenes/intro/elements", json!({ "after": "none", "element": { "id": "a", "kind": "group" } }), None),
            "unknown-reference",
            "after",
        ),
        (set("script/audio", json!([{ "id": "a", "src": "a", "role": "music", "at": { "scene": "none" } }])), "unknown-reference", "scene"),
        (set(&format!("{heading}/x"), json!("wide")), "invalid-value", "heading/x"),
        (set(&format!("{heading}/opactiy"), json!(1)), "unknown-field", "did you mean opacity"),
        (set(&format!("{heading}/radius"), json!(1)), "kind-mismatch", "radius"),
        (
            insert("script/scenes/intro/elements", json!({ "element": { "id": "heading", "kind": "group" } }), None),
            "duplicate-id",
            "heading",
        ),
        (set("script/outputs", json!(["pl"])), "invalid-variant", "pl"),
        (set("script/scenes/nowhere/length", json!(1)), "invalid-operation", "nowhere"),
        (set("template/layouts/title/elements", json!([])), "unknown-reference", "screen"),
    ] {
        let found = invalid(edit(vec![op.clone()]));
        assert!(found.iter().any(|(c, message)| c == code && message.contains(part)), "{op:?}: {found:#?}");
    }
    assert_eq!(files(&dir), before);
    let refused = edit(vec![set("script/scenes/intro/layout", json!("titl"))]);
    let Err(EditError::Invalid(found)) = refused else { panic!("{refused:?}") };
    assert_eq!((found[0].scene.as_deref(), found[0].outputs.len()), (Some("intro"), 4));
    // A fault in an output that shows it only once is named once, with all its outputs.
    let refused = edit(vec![set(&format!("{heading}/x"), json!({ "wide": "a", "tall": 1 }))]);
    let Err(EditError::Invalid(found)) = refused else { panic!("{refused:?}") };
    assert_eq!((found.len(), found[0].outputs.len()), (1, 3), "{found:#?}");
}

#[test]
fn another_layout_keeps_what_does_not_fit() {
    let dir = film(|_| {});
    let store = Store::open(dir.path()).unwrap();
    let edit = |ops| store.edit(&revision(&dir), Author::Editor, ops);
    edit(vec![set("script/scenes/outro/layout", json!("title"))]).unwrap();
    assert_eq!(on_disk(&dir, "script", "/scenes/1/overrides/label/y/wide"), 60);
    // It stays without blocking other edits, but nobody can write more of it.
    edit(vec![set("script/fps", json!(25))]).unwrap();
    invalid(edit(vec![set("script/scenes/intro/overrides/label/y", json!(1))]));
    invalid(edit(vec![set("script/scenes/outro/layout", json!("card")), set("script/scenes/outro/overrides/none/y", json!(1))]));
    let renamed = edit(vec![rename("script/scenes/outro", "last")]).unwrap();
    store.undo(renamed.seq, Author::Editor).unwrap();
    // It can be removed, and that can be taken back.
    let removed = edit(vec![remove("script/scenes/outro/overrides/label")]).unwrap();
    store.undo(removed.seq, Author::Editor).unwrap();
    assert_eq!(on_disk(&dir, "script", "/scenes/1/overrides/label/y/wide"), 60);
}

#[test]
fn broken_film_is_repaired_step_by_step() {
    let dir = film(|p| {
        p.script["scenes"][0]["lenght"] = json!(1);
        p.script["scenes"][1]["layout"] = json!("nowhere");
        p.script["outputs"] = json!(["pl-wide-play", "pl-wid"]);
        p.template["layouts"]["title"]["elements"][1]["color"] = json!("inc");
        p.template["layouts"]["title"]["elements"][0]["radius"] = json!("a");
    });
    let store = Store::open(dir.path()).unwrap();
    let edit = |ops| store.edit(&revision(&dir), Author::Agent, ops);
    let found = invalid(edit(vec![set("template/tokens/colors/red", json!("#f00"))]));
    assert!(found.iter().any(|(_, message)| message.contains("pl-wid")), "{found:?}");
    // Repairing the outputs brings the faults to light that they hid.
    edit(vec![set("script/outputs", json!(["pl-wide-play"]))]).unwrap();
    invalid(edit(vec![set("script/scenes/0/length", json!(1))]));
    invalid(edit(vec![remove("script/scenes/intro/lenght"), set("script/scenes/intro/lengt", json!(1))]));
    edit(vec![remove("script/scenes/intro/lenght")]).unwrap();
    edit(vec![set("script/scenes/outro/layout", json!("card"))]).unwrap();
    // Defining the missing name is a repair too.
    edit(vec![set("template/tokens/colors/inc", json!("#111"))]).unwrap();
    invalid(edit(vec![set("script/fps", json!(25))]));
    edit(vec![remove("template/layouts/title/elements/background/radius")]).unwrap();
    edit(vec![set("script/fps", json!(25))]).unwrap();
}

#[test]
fn too_deep() {
    let nested = |levels: usize| {
        (1..=levels).rev().fold(Value::Null, |inner, level| {
            let children = if inner.is_null() { json!([]) } else { json!([inner]) };
            json!({ "id": format!("deep{level}"), "kind": "group", "children": children })
        })
    };
    let dir = film(|_| {});
    let store = Store::open(dir.path()).unwrap();
    let edit = |ops| store.edit(&revision(&dir), Author::Agent, ops);
    let before = files(&dir);
    for levels in [33, 60, 500] {
        let found = invalid(edit(vec![insert("template/layouts/title/elements", nested(levels), None)]));
        assert!(found[0].1.contains("deep"), "{found:?}");
    }
    assert_eq!(files(&dir), before);
    edit(vec![insert("template/layouts/title/elements", nested(32), None)]).unwrap();
    let one_more = json!({ "id": "more", "kind": "rect" });
    invalid(edit(vec![insert("template/layouts/title/elements/deep32/children", one_more, None)]));

    // Written by hand, as deep as a file can be read at all.
    for levels in [50, 60] {
        let dir = film(|p| p.template["layouts"]["title"]["elements"] = json!([nested(levels)]));
        let store = Store::open(dir.path()).unwrap();
        let edit = |ops| store.edit(&revision(&dir), Author::Agent, ops);
        let found = invalid(edit(vec![set("script/fps", json!(25))]));
        assert!(found[0].1.contains("nested"), "{found:?}");
        edit(vec![set("script/fps", json!(25)), set("template/layouts/title/elements/deep20/children", json!([]))]).unwrap();
        edit(vec![set("script/fps", json!(24))]).unwrap();
    }
}

#[test]
fn no_change_no_entry() {
    let dir = film(|_| {});
    let store = Store::open(dir.path()).unwrap();
    let base = revision(&dir);
    store.edit(&base, Author::Agent, vec![set("script/fps", json!(25))]).unwrap();
    let (before, now) = (files(&dir), revision(&dir));
    for ops in [
        vec![],
        vec![set("script/fps", json!(25))],
        vec![set("script/fps", json!(1)), set("script/fps", json!(25))],
        vec![shift("script/scenes/outro", None)],
        vec![rename("script/scenes/outro", "outro")],
    ] {
        // Even on an old base: the value is the wanted one already.
        for base in [&base, &now] {
            let entry = store.edit(base, Author::Editor, ops.clone()).unwrap();
            assert_eq!((entry.revision, entry.ops.len(), entry.touched.len()), (now.clone(), 0, 0));
        }
    }
    assert_eq!((files(&dir), history(&dir).len()), (before, 2));
}

#[test]
fn only_edited_places_change() {
    let script = r##"{ "fps": 30, "languages": ["en", "pl"],
	"formats": [{ "name": "wide", "w": 1920, "h": 1080 }],   "outputs": ["en-wide" ,"pl-wide"] ,
	"scenes": [
		{ "id": "a", "layout": "title", "length": 2.50,
		  "fields": { "title": { "en": "A\u0042", "pl": "ż" } } },

		{ "id": "b", "layout": "title", "length": 1e0, "clips": [ {"id":"c1","slot":"s","src":"a"}, {"id":"c2","slot":"s","src":"b"} ] },
		{ "id": "c", "layout": "title", "length": 1, "clips": [{ "id": "c1", "slot": "s", "src": "c" }] }
	] }"##;
    let template = r##"{"tokens": {"colors": {"ink": "#111", "red": "#f00"}},
 "layouts": {"title": {"formats": ["wide"], "elements": [
   {"id": "s", "kind": "clip"}, {"id": "t", "kind": "rect", "fill": "ink", "motion": [{"id": "m1", "tracks": {"x": [[0, 1], [1, 2]]}}]}]}}}
"##;
    let after = |ops: Vec<Op>| {
        let dir = TempDir::new();
        std::fs::write(dir.join("script.json"), script).unwrap();
        std::fs::write(dir.join("template.json"), template).unwrap();
        Store::open(dir.path()).unwrap().edit(&revision(&dir), Author::Agent, ops).unwrap();
        files(&dir).map(|bytes| String::from_utf8(bytes).unwrap())
    };
    let expect = |ops: Vec<Op>, script_changes: &[(&str, &str)], template_changes: &[(&str, &str)]| {
        let changed = |text: &str, changes: &[(&str, &str)]| {
            changes.iter().fold(text.to_string(), |text, (old, new)| {
                assert_eq!(text.matches(old).count(), 1, "{old}");
                text.replace(old, new)
            })
        };
        assert_eq!(after(ops), [changed(script, script_changes), changed(template, template_changes)]);
    };
    expect(vec![set("script/scenes/a/length", json!(3))], &[("2.50", "3")], &[]);
    expect(vec![set("script/scenes/a/fields/title/pl", json!("źle"))], &[("\"ż\"", "\"źle\"")], &[]);
    expect(vec![remove("script/scenes/a/fields/title/pl")], &[(", \"pl\": \"ż\"", "")], &[]);
    expect(vec![set("template/tokens/colors/red", json!("#e00"))], &[], &[("#f00", "#e00")]);
    expect(vec![set("template/tokens/colors/blue", json!("#00f"))], &[], &[("\"#f00\"", "\"#f00\", \"blue\": \"#00f\"")]);
    expect(
        vec![rename("template/tokens/colors/ink", "black")],
        &[],
        &[("\"ink\": ", "\"black\": "), ("\"fill\": \"ink\"", "\"fill\": \"black\"")],
    );
    expect(
        vec![rename("template/layouts/title", "t")],
        &[
            ("\"a\", \"layout\": \"title\"", "\"a\", \"layout\": \"t\""),
            ("\"b\", \"layout\": \"title\"", "\"b\", \"layout\": \"t\""),
            ("\"c\", \"layout\": \"title\"", "\"c\", \"layout\": \"t\""),
        ],
        &[("\"title\": {", "\"t\": {")],
    );
    expect(vec![remove("script/scenes/b/clips/c1")], &[("{\"id\":\"c1\",\"slot\":\"s\",\"src\":\"a\"}, ", "")], &[]);
    expect(
        vec![remove("script/scenes/c")],
        &[(",\n\t\t{ \"id\": \"c\", \"layout\": \"title\", \"length\": 1, \"clips\": [{ \"id\": \"c1\", \"slot\": \"s\", \"src\": \"c\" }] }", "")],
        &[],
    );
    let [moved, _] = after(vec![shift("script/scenes/c", Some("a"))]);
    assert!(
        moved.contains(
            "{ \"id\": \"c\", \"layout\": \"title\", \"length\": 1, \"clips\": [{ \"id\": \"c1\", \"slot\": \"s\", \"src\": \"c\" }] }"
        ),
        "{moved}"
    );
    assert!(moved.contains("\"length\": 2.50,\n\t\t  \"fields\": { \"title\": { \"en\": \"A\\u0042\""), "{moved}");
}

/// A file as serde_json writes it stays one, whatever is edited.
#[test]
fn standard_files_stay_standard() {
    let dir = film(|p| *p = rich());
    let store = Store::open(dir.path()).unwrap();
    for op in [
        set("script/scenes/one/overrides/label/y", json!({ "wide": 1, "tall": 2 })),
        remove("script/scenes/one/overrides/label"),
        remove("script/scenes/one/overrides/badge"),
        remove("script/scenes/one/overrides/chapters"),
        set("script/scenes/one/overrides/label/x", json!(1)),
        insert("script/scenes", json!({ "id": "n", "layout": "title", "length": 1 }), Some("one")),
        shift("script/scenes/outro", Some("intro")),
        shift("template/layouts/card/elements/label", Some("rule")),
        rename("template/layouts/card/elements/label", "caption"),
        remove("template/layouts/card/elements/rows"),
        remove("script/audio/pop"),
        insert("script/audio", json!({ "id": "a", "src": "a", "role": "music" }), None),
    ] {
        store.edit(&revision(&dir), Author::Agent, vec![op.clone()]).unwrap_or_else(|e| panic!("{op:?}: {e}"));
        let project = Project::open(dir.path()).unwrap();
        let standard = [&project.script, &project.template].map(|value| format!("{value:#}\n").into_bytes());
        assert!(files(&dir) == standard, "after {op:?}: {}", String::from_utf8_lossy(&files(&dir)[0]));
    }
}

/// The film is kept in memory for the next picture, but never longer than its files stay as they were.
#[test]
fn a_film_in_memory_follows_its_files() {
    let dir = film(|_| {});
    let read = || agentframes::project::history::read(dir.path()).unwrap();
    let file = dir.join("script.json");
    let date = |file: &Path, time: SystemTime| std::fs::File::options().write(true).open(file).unwrap().set_modified(time).unwrap();
    let all = |time: SystemTime| ["script.json", "template.json"].iter().for_each(|name| date(&dir.join(name), time));
    let since = |seconds: u64| all(SystemTime::now() - Duration::from_secs(seconds));
    since(100);
    let (first, own) = read();
    assert_eq!((&read().1, &own), (&own, &revision(&dir)));
    let entry = Store::open(dir.path()).unwrap().edit(&own, Author::Agent, vec![set("script/fps", json!(25))]).unwrap();
    assert_eq!((read().1, &read().0.script["fps"]), (entry.revision, &json!(25)));
    // As long as before, and written by hand at once after it.
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("25", "24")).unwrap();
    assert_eq!(read().0.script["fps"], 24);
    std::fs::write(&file, text.replace("25", "50")).unwrap();
    assert_eq!(read().0.script["fps"], 50);
    since(50);
    assert_eq!(read().0.script["fps"], 50);
    let template = std::fs::read_to_string(dir.join("template.json")).unwrap();
    std::fs::write(dir.join("template.json"), template.replace("#1b1f2a", "#2b1f2a")).unwrap();
    assert_eq!(read().0.template["tokens"]["colors"]["ink"], "#2b1f2a", "the template alone has changed");
    // A clock that stands still for both writes, as a coarse one does, and is ahead of ours, as that of a network drive can be.
    let ahead = SystemTime::now() + Duration::from_secs(1000);
    for (written, fps) in [("24", 24), ("50", 50)] {
        std::fs::write(&file, text.replace("25", written)).unwrap();
        all(ahead);
        assert_eq!(read().0.script["fps"], fps);
    }
    std::fs::write(&file, "{").unwrap();
    assert!(agentframes::project::history::read(dir.path()).is_err(), "a broken file is told and not hidden");
    write(&first, dir.path());
    assert_eq!(read().1, own);

    let store = Store::open(dir.path()).unwrap();
    let seen = |count| store.briefs(count).unwrap().iter().map(|brief| (brief.seq, brief.revision.clone())).collect::<Vec<_>>();
    let whole: Vec<_> = store.recent(100).unwrap().into_iter().map(|entry| (entry.seq, entry.revision)).collect();
    // Only entries that have rested are kept in memory.
    let long_ago = SystemTime::now() - Duration::from_secs(100);
    let entries: Vec<_> = whole.iter().map(|(seq, _)| dir.join(&format!(".agentframes/history/{seq}.json"))).collect();
    entries.iter().for_each(|file| date(file, long_ago));
    assert_eq!((seen(100), seen(100), seen(2)), (whole.clone(), whole.clone(), whole[whole.len() - 2..].to_vec()));
    // Nobody reads them again while they look the same, and everybody does when they do not.
    let last = entries.last().unwrap();
    let long = std::fs::metadata(last).unwrap().len() as usize;
    std::fs::write(last, " ".repeat(long)).unwrap();
    date(last, long_ago);
    assert_eq!(seen(100), whole, "from memory");
    date(last, long_ago + Duration::from_secs(10));
    assert_eq!(seen(100), whole[..whole.len() - 1], "from the file");
}

/// Programs on Windows begin a text with a mark that is no part of it.
#[test]
fn a_mark_before_the_text_is_no_part_of_it() {
    let dir = film(|_| {});
    let file = dir.join("script.json");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("\u{feff}{text}")).unwrap();
    let entry = Store::open(dir.path()).unwrap().edit(&revision(&dir), Author::Agent, vec![set("script/fps", json!(25))]).unwrap();
    assert_eq!(revision(&dir), entry.revision);
}

#[test]
fn links_stay_links() {
    let dir = film(|_| {});
    let elsewhere = TempDir::new();
    std::fs::rename(dir.join("template.json"), elsewhere.join("shared.json")).unwrap();
    if !link(&elsewhere.join("shared.json"), &dir.join("template.json")) {
        return;
    }
    let store = Store::open(dir.path()).unwrap();
    store
        .edit(&revision(&dir), Author::Agent, vec![set("template/tokens/colors/ink", json!("#000")), set("script/fps", json!(25))])
        .unwrap();
    assert!(dir.join("template.json").is_symlink());
    assert!(std::fs::read_to_string(elsewhere.join("shared.json")).unwrap().contains("\"#000\""));
    no_part_files(dir.path());
    no_part_files(elsewhere.path());
}

#[test]
fn damaged_history_starts_again() {
    let edited = |damage: &dyn Fn(&TempDir)| {
        let dir = film(|_| {});
        let store = Store::open(dir.path()).unwrap();
        for fps in [24, 25] {
            store.edit(&revision(&dir), Author::Agent, vec![set("script/fps", json!(fps))]).unwrap();
        }
        damage(&dir);
        let entry = store.edit(&revision(&dir), Author::Agent, vec![set("script/fps", json!(50))]).unwrap();
        assert_eq!(on_disk(&dir, "script", "/fps"), 50);
        assert_eq!(entry.seq, 5, "numbers never repeat");
        assert!(entry.notice.as_ref().is_some_and(|notice| notice.contains("history")), "{:?}", entry.notice);
        let next = store.edit(&revision(&dir), Author::Agent, vec![set("script/fps", json!(60))]).unwrap();
        assert_eq!((next.seq, next.notice), (6, None));
        let outside = history(&dir).into_iter().find(|entry| entry.seq == 4).unwrap();
        assert_eq!((outside.author, outside.parent), (Author::Outside, None));
        assert_eq!(on_disk(&dir, "script", "/fps"), 60);
        (dir, store)
    };
    let last = |dir: &TempDir| dir.join(".agentframes/history/3.json");
    edited(&|dir| std::fs::write(last(dir), "{").unwrap());
    edited(&|dir| std::fs::write(last(dir), "").unwrap());
    edited(&|dir| {
        let text = std::fs::read_to_string(last(dir)).unwrap();
        std::fs::write(last(dir), text.replace("\"fps\":25", "\"fps\":26")).unwrap();
    });
    edited(&|dir| std::fs::remove_dir_all(dir.join(".agentframes/history")).unwrap());
    edited(&|dir| {
        std::fs::remove_dir_all(dir.join(".agentframes/history")).unwrap();
        std::fs::write(dir.join(".agentframes/history"), "a file").unwrap();
    });

    // A hole further back only ends what can be compared.
    let dir = film(|_| {});
    let store = Store::open(dir.path()).unwrap();
    let base = revision(&dir);
    for fps in [24, 25, 50] {
        store.edit(&revision(&dir), Author::Agent, vec![set("script/fps", json!(fps))]).unwrap();
    }
    std::fs::remove_file(dir.join(".agentframes/history/2.json")).unwrap();
    assert!(matches!(store.edit(&base, Author::Agent, vec![set("script/fps", json!(1))]), Err(EditError::UnknownBase)));
    let entry = store.edit(&revision(&dir), Author::Agent, vec![set("script/fps", json!(1))]).unwrap();
    assert_eq!((entry.seq, entry.notice), (5, None));
}

/// What a crash leaves: both files changed, and any of them written already.
#[test]
fn crash_recovery() {
    let ops = vec![set("script/fps", json!(25)), set("template/tokens/colors/ink", json!("#000"))];
    let source = film(|_| {});
    let old = files(&source).map(|bytes| String::from_utf8(bytes).unwrap());
    let entry = Store::open(source.path()).unwrap().edit(&revision(&source), Author::Agent, ops).unwrap();
    let new = files(&source).map(|bytes| String::from_utf8(bytes).unwrap());
    for renamed in 0..=2 {
        let dir = film(|_| {});
        Store::open(dir.path()).unwrap();
        let pending = json!({
            "entry": entry,
            "script": { "old": old[0], "new": new[0] },
            "template": { "old": old[1], "new": new[1] },
        });
        std::fs::write(dir.join(".agentframes/pending.json"), pending.to_string()).unwrap();
        for (i, name) in ["script.json", "template.json"].iter().enumerate().take(renamed) {
            std::fs::write(dir.join(name), &new[i]).unwrap();
        }
        let store = Store::open(dir.path()).unwrap();
        let now = files(&dir).map(|bytes| String::from_utf8(bytes).unwrap());
        assert!(now == old || now == new, "a mix after {renamed} files");
        assert!(renamed == 0 || now == new);
        assert!(!dir.join(".agentframes/pending.json").exists());
        let entries = history(&dir);
        assert_eq!((entries.last().unwrap().revision.clone(), entries.len()), (revision(&dir), if now == new { 2 } else { 1 }));
        store.edit(&revision(&dir), Author::Agent, vec![set("script/fps", json!(50))]).unwrap();
        no_part_files(dir.path());
    }

    // A journal that was cut off belongs to a write that never started.
    let dir = film(|_| {});
    Store::open(dir.path()).unwrap();
    std::fs::write(dir.join(".agentframes/pending.json"), "{\"entry\": {").unwrap();
    Store::open(dir.path()).unwrap();
    assert_eq!(files(&dir).map(|bytes| String::from_utf8(bytes).unwrap()), old);
    assert!(!dir.join(".agentframes/pending.json").exists());
}

/// Clips and motion entries at every kind of place: the file, the pointer to the list, its path, and a property of its items.
const LISTS: [(&str, &str, &str, &str); 4] = [
    ("script", "/scenes/0/clips", "script/scenes/intro/clips", "in"),
    ("template", "/layouts/title/elements/1/motion", "template/layouts/title/elements/heading/motion", "at"),
    ("template", "/layouts/card/elements/1/children/1/motion", "template/layouts/card/elements/label/motion", "at"),
    ("script", "/scenes/0/overrides/heading/motion", "script/scenes/intro/overrides/heading/motion", "at"),
];

/// An item that says in its content which one it is.
fn item(path: &str, mark: u32) -> Value {
    if path.ends_with("clips") {
        json!({ "slot": "screen", "src": mark.to_string(), "in": 3 })
    } else {
        json!({ "at": 3, "tracks": { "x": [[0, mark]] } })
    }
}

fn with_id(mut item: Value, id: &str) -> Value {
    item.as_object_mut().unwrap().shift_insert(0, "id".into(), json!(id));
    item
}

/// Three items with written ids, `c1` to `c3` or `m1` to `m3`.
fn three(path: &str) -> [Value; 3] {
    let prefix = if path.ends_with("clips") { "c" } else { "m" };
    [1, 2, 3].map(|i| with_id(item(path, i), &format!("{prefix}{i}")))
}

fn film_with(file: &str, pointer: &str, list: Value) -> TempDir {
    film(|p| {
        let slot = json!({ "id": "screen", "kind": "clip" });
        p.template["layouts"]["title"]["elements"].as_array_mut().unwrap().push(slot);
        p.script["scenes"][0]["overrides"] = json!({ "heading": {} });
        let (around, key) = pointer.rsplit_once('/').unwrap();
        let root = if file == "script" { &mut p.script } else { &mut p.template };
        root.pointer_mut(around).unwrap()[key] = list;
    })
}

fn by_hand(dir: &TempDir, file: &str, change: impl FnOnce(&mut Value)) {
    let name = dir.join(&format!("{file}.json"));
    let mut root: Value = serde_json::from_slice(&std::fs::read(&name).unwrap()).unwrap();
    change(&mut root);
    std::fs::write(&name, format!("{root:#}\n")).unwrap();
}

fn list_by_hand(dir: &TempDir, file: &str, pointer: &str, list: Value) {
    by_hand(dir, file, |root| *root.pointer_mut(pointer).unwrap() = list);
}

fn id_of(item: &Value) -> &str {
    item["id"].as_str().unwrap()
}

#[test]
fn stale_edits_after_a_hand_edit() {
    for (file, pointer, path, property) in LISTS {
        let [a, b, c] = three(path);
        let second = id_of(&b).to_string();
        let new = with_id(item(path, 9), "new");
        let hands = [
            ("delete the first", json!([b, c])),
            ("delete the second", json!([a, c])),
            ("insert in front", json!([new, a, b, c])),
            ("reverse", json!([c, b, a])),
            ("reorder", json!([b, a, c])),
            ("replace the second", json!([a, new, c])),
        ];
        for (hand, list) in hands {
            let target = format!("{path}/{second}");
            for op in [
                set(&format!("{target}/{property}"), json!(19.7)),
                remove(&target),
                shift(&target, None),
                rename(&target, "main"),
                insert(path, with_id(item(path, 8), "late"), Some(&second)),
            ] {
                let dir = film_with(file, pointer, json!([a, b, c]));
                let base = revision(&dir);
                let store = Store::open(dir.path()).unwrap();
                list_by_hand(&dir, file, pointer, list.clone());
                let before = files(&dir);
                let left = list.as_array().unwrap();
                let position = left.iter().position(|item| *item == b);
                let result = store.edit(&base, Author::Agent, vec![op.clone()]);
                let Some(position) = position else {
                    let found = conflicts(result);
                    assert!(found[0].0.starts_with(&target) && found[0].1.is_null(), "{hand} in {path}, then {op:?}: {found:?}");
                    assert_eq!(files(&dir), before);
                    continue;
                };
                match result {
                    // The person moved the same item, or both changed the order.
                    Err(EditError::Conflict(_)) => {
                        assert!(!matches!(op, Op::Set { .. } | Op::Insert { .. }) && files(&dir) == before, "{hand}, {op:?}")
                    }
                    result => {
                        result.unwrap_or_else(|e| panic!("{hand} in {path}, then {op:?}: {e}"));
                        let mut wanted = left.clone();
                        match &op {
                            Op::Set { .. } => wanted[position][property] = json!(19.7),
                            Op::Remove { .. } => drop(wanted.remove(position)),
                            Op::Rename { .. } => wanted[position]["id"] = json!("main"),
                            Op::Insert { value, .. } => wanted.insert(position, value.clone()),
                            Op::Move { .. } => {
                                let item = wanted.remove(position);
                                wanted.push(item);
                            }
                        }
                        assert_eq!(on_disk(&dir, file, pointer), json!(wanted), "{hand} in {path}, then {op:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn undo_after_a_hand_edit() {
    for (file, pointer, path, property) in LISTS {
        let [a, b, c] = three(path);
        let value = format!("{path}/{}/{property}", id_of(&b));
        let start = || {
            let dir = film_with(file, pointer, json!([a, b, c]));
            let store = Store::open(dir.path()).unwrap();
            (dir, store)
        };
        // An edit is taken back after the list was put in another order.
        let (dir, store) = start();
        let edit = store.edit(&revision(&dir), Author::Agent, vec![set(&value, json!(5))]).unwrap();
        by_hand(&dir, file, |root| root.pointer_mut(pointer).unwrap().as_array_mut().unwrap().reverse());
        store.undo(edit.seq, Author::Agent).unwrap();
        assert_eq!(on_disk(&dir, file, pointer), json!([c, b, a]));

        let mut edited = c.clone();
        edited[property] = json!(3.5);
        // A hand edit is taken back after someone moved an item, or put one in.
        let new = with_id(item(path, 9), "new");
        for (op, wanted) in [
            (shift(&format!("{path}/{}", id_of(&c)), Some(id_of(&b))), json!([c, a, b])),
            (insert(path, new.clone(), Some(id_of(&c))), json!([a, b, new, c])),
            (set(&format!("{path}/{}/{property}", id_of(&c)), json!(3.5)), json!([a, b, edited])),
        ] {
            let (dir, store) = start();
            list_by_hand(&dir, file, pointer, json!([b, c]));
            store.edit(&revision(&dir), Author::Agent, vec![op]).unwrap();
            store.undo(2, Author::Editor).unwrap();
            assert_eq!(on_disk(&dir, file, pointer), wanted);
        }

        // A reorder is taken back while someone still works from the state after it.
        let (dir, store) = start();
        list_by_hand(&dir, file, pointer, json!([c, b, a]));
        let base = revision(&dir);
        store.since(&base).unwrap();
        store.undo(2, Author::Editor).unwrap();
        store.edit(&base, Author::Agent, vec![set(&value, json!(19.7))]).unwrap();
        let list = on_disk(&dir, file, pointer);
        assert_eq!((id_of(&list[1]), &list[1][property]), (id_of(&b), &json!(19.7)));
        assert_eq!((&list[0], &list[2]), (&a, &c));
    }
}

/// A motion names a clip by its id, also if the scene is written per variant.
#[test]
fn stale_references_after_a_hand_edit() {
    let [a, b, c] = three("clips");
    let at = "template/layouts/title/elements/heading/motion/m1/at";
    let new = with_id(item("clips", 9), "new");
    for per_variant in [false, true] {
        let clips = |root: &Value| {
            let scene = &root["scenes"][0];
            let scenes = if per_variant { vec![&scene["play"], &scene["social"]] } else { vec![scene] };
            scenes.into_iter().map(|scene| scene["clips"].clone()).collect::<Vec<_>>()
        };
        for list in [json!([b, c]), json!([c, b, a]), json!([new, a, b, c]), json!([a, c])] {
            let dir = film(|p| {
                let slot = json!({ "id": "screen", "kind": "clip" });
                p.template["layouts"]["title"]["elements"].as_array_mut().unwrap().push(slot);
                let mut scene = p.script["scenes"][0].clone();
                scene["clips"] = json!([a, b, c]);
                p.script["scenes"][0] = if per_variant { json!({ "play": scene, "social": scene }) } else { scene };
            });
            let base = revision(&dir);
            let store = Store::open(dir.path()).unwrap();
            by_hand(&dir, "script", |root| {
                let scene = &mut root["scenes"][0];
                let scenes = if per_variant { scene.as_object_mut().unwrap().values_mut().collect() } else { vec![scene] };
                scenes.into_iter().for_each(|scene| scene["clips"] = list.clone());
            });
            store.edit(&base, Author::Agent, vec![set(at, json!({ "clip": "c2" }))]).unwrap();
            let project = Project::open(dir.path()).unwrap();
            assert_eq!(project.template["layouts"]["title"]["elements"][1]["motion"][0]["at"], json!({ "clip": "c2" }));
            for clips in clips(&project.script) {
                assert_eq!(clips, list, "the clips are as the person left them, so c2 is the same one or gone");
            }
            if per_variant && list.as_array().unwrap().contains(&b) {
                store.edit(&base, Author::Agent, vec![set("script/scenes/intro/play/clips/c2/in", json!(19.7))]).unwrap();
                let [play, social] = ["play", "social"].map(|cut| on_disk(&dir, "script", &format!("/scenes/0/{cut}/clips")));
                let hit = play.as_array().unwrap().iter().find(|clip| clip["in"] == 19.7).unwrap();
                assert_eq!((&hit["src"], social), (&b["src"], list));
            }
        }
    }
}

#[test]
fn operations_write_the_ids_that_are_missing() {
    let clip = |src: &str| json!({ "slot": "screen", "src": src });
    let rise = json!({ "preset": "rise" });
    let clips = "script/scenes/intro/clips";
    let heading = "template/layouts/title/elements/heading";
    let over = "script/scenes/intro/overrides/heading";
    let element =
        |motion: &Value| json!({ "id": "outer", "kind": "group", "children": [{ "id": "inner", "kind": "rect", "motion": motion }] });
    let repeat = |motion: &Value| {
        json!({ "id": "r", "kind": "repeat", "items": "scenes", "item": { "id": "i", "kind": "rect", "motion": motion },
                "states": { "current": { "i": { "motion": motion } } } })
    };
    let (plain, named) = (json!([rise, rise]), json!([with_id(rise.clone(), "m1"), with_id(rise.clone(), "m2")]));
    // The list has `c1` to `c3` and the heading `m1`; those numbers belong to others.
    for (op, wanted) in [
        (insert(clips, clip("x"), Some("c2")), with_id(clip("x"), "c4")),
        (
            insert(clips, json!({ "en": clip("x"), "pl": clip("y") }), None),
            json!({ "en": with_id(clip("x"), "c4"), "pl": with_id(clip("y"), "c4") }),
        ),
        (
            set(clips, json!([clip("x"), with_id(clip("y"), "c5"), clip("z")])),
            json!([with_id(clip("x"), "c4"), with_id(clip("y"), "c5"), with_id(clip("z"), "c6")]),
        ),
        (
            set(clips, json!({ "play": [clip("x")], "social": [clip("y")] })),
            json!({ "play": [with_id(clip("x"), "c4")], "social": [with_id(clip("y"), "c4")] }),
        ),
        // One item keeps the id that the path says.
        (set(&format!("{clips}/c2"), clip("x")), with_id(clip("x"), "c2")),
        (insert(&format!("{heading}/motion"), rise.clone(), None), with_id(rise.clone(), "m2")),
        (insert(&format!("{over}/motion"), rise.clone(), None), with_id(rise.clone(), "m1")),
        (set(over, json!({ "motion": plain })), json!({ "motion": named })),
        (insert("template/layouts/title/elements", element(&plain), None), element(&named)),
        (insert("template/layouts/title/elements", repeat(&plain), None), repeat(&named)),
        (
            insert("script/scenes/intro/elements", json!({ "after": "heading", "element": element(&plain) }), None),
            json!({ "after": "heading", "element": element(&named) }),
        ),
        (
            insert("script/scenes", json!({ "id": "new", "layout": "title", "length": 1, "clips": [clip("x")] }), None),
            json!({ "id": "new", "layout": "title", "length": 1, "clips": [with_id(clip("x"), "c1")] }),
        ),
    ] {
        let dir = film_with("script", "/scenes/0/clips", json!(three("clips")));
        let store = Store::open(dir.path()).unwrap();
        let start = Project::open(dir.path()).unwrap();
        let entry = store.edit(&revision(&dir), Author::Agent, vec![op.clone()]).unwrap_or_else(|e| panic!("{op:?}: {e}"));
        let written = match &entry.ops[..] {
            [Op::Set { value, .. } | Op::Insert { value, .. }] => value,
            other => panic!("{other:?}"),
        };
        assert_eq!(*written, wanted, "{op:?}");
        assert_eq!(entry.script, Project::open(dir.path()).unwrap().script);
        let mut again = start.clone();
        apply(&mut again, &entry.ops).unwrap();
        assert_eq!((again.script, again.template), (entry.script.clone(), entry.template.clone()));
        store.undo(entry.seq, Author::Agent).unwrap();
        assert_eq!(revision(&dir), start.revision());
    }
}

#[test]
fn a_used_number_is_not_given_again() {
    let clips = "script/scenes/intro/clips";
    let clip = |src: &str| json!({ "slot": "screen", "src": src });
    let dir = film_with("script", "/scenes/0/clips", json!(three("clips")));
    let store = Store::open(dir.path()).unwrap();
    let base = revision(&dir);
    let id = |entry: Entry| match &entry.ops[0] {
        Op::Insert { value, .. } => id_of(value).to_string(),
        other => panic!("{other:?}"),
    };
    store.edit(&base, Author::Editor, vec![remove(&format!("{clips}/c3"))]).unwrap();
    // The removed clip is still `c3` to whoever works from the state before, whatever this edit is based on.
    let entry = store.edit(&revision(&dir), Author::Editor, vec![insert(clips, clip("x"), None)]).unwrap();
    assert_eq!(id(entry), "c4");
    assert_eq!(id(store.edit(&base, Author::Agent, vec![insert(clips, clip("y"), None)]).unwrap()), "c5");
    conflicts(store.edit(&base, Author::Agent, vec![set(&format!("{clips}/c3/in"), json!(1))]));
    // Within one edit too.
    let both = vec![remove(&format!("{clips}/c5")), insert(clips, clip("z"), None)];
    let entry = store.edit(&revision(&dir), Author::Agent, both).unwrap();
    assert!(matches!(&entry.ops[1], Op::Insert { value, .. } if id_of(value) == "c6"), "{:?}", entry.ops);
}

/// The id that `missing-id` proposes is written by hand, so no history guards it.
#[test]
fn a_proposed_id_is_not_that_of_a_removed_item() {
    let [first, second, _] = three("clips");
    let clips = "script/scenes/intro/clips";
    let at = "template/layouts/title/elements/heading/motion/m1/at";
    let dir = film_with("script", "/scenes/0/clips", json!([first, second]));
    let store = Store::open(dir.path()).unwrap();
    let base = revision(&dir);
    store.edit(&base, Author::Editor, vec![remove(&format!("{clips}/c2"))]).unwrap();
    list_by_hand(&dir, "script", "/scenes/0/clips", json!([first, item(clips, 9)]));
    let refused = store.edit(&revision(&dir), Author::Agent, vec![set("script/fps", json!(25))]);
    let Err(EditError::Invalid(found)) = refused else { panic!("{refused:?}") };
    let proposed = found[0].fix.as_ref().unwrap().split('"').nth(3).unwrap();
    let new = with_id(item(clips, 9), proposed);
    list_by_hand(&dir, "script", "/scenes/0/clips", json!([first, new]));

    conflicts(store.edit(&base, Author::Agent, vec![set(&format!("{clips}/c2/in"), json!(19.7))]));
    conflicts(store.edit(&base, Author::Agent, vec![set(&format!("{clips}/c2/in"), json!(3))]));
    // A layout may name a clip that is not there; a scene's own motion may not.
    let own = json!([{ "preset": "rise", "at": { "clip": "c2" } }]);
    invalid(store.edit(&base, Author::Agent, vec![set("script/scenes/intro/overrides/heading/motion", own)]));
    let result = store.edit(&base, Author::Agent, vec![set(at, json!({ "clip": "c2" }))]);
    let is_saved = result.is_ok();
    assert!(is_saved || matches!(result, Err(EditError::Conflict(_) | EditError::Invalid(_))), "{result:?}");
    assert_eq!(on_disk(&dir, "script", "/scenes/0/clips"), json!([first, new]));
    assert_ne!(proposed, "c2", "the reference would follow the new clip");
}

#[test]
fn an_item_without_an_id_is_a_fault() {
    for (file, pointer, path, property) in LISTS {
        let [a, b, _] = three(path);
        let dir = film_with(file, pointer, json!([a, b]));
        let base = revision(&dir);
        let store = Store::open(dir.path()).unwrap();
        list_by_hand(&dir, file, pointer, json!([a, item(path, 9), b]));
        assert_eq!(on_disk(&dir, file, &format!("{pointer}/1")), item(path, 9), "opening fills nothing in");
        let found = invalid(store.edit(&revision(&dir), Author::Agent, vec![set("script/fps", json!(25))]));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].0 == "missing-id" && found[0].1.starts_with(&format!("{path}/1: ")), "{found:?}");
        // Until it is repaired, the list is one value.
        conflicts(store.edit(&base, Author::Agent, vec![set(&format!("{path}/{}/{property}", id_of(&b)), json!(1))]));
        let id = id_of(&b).replace('2', "3");
        let entry = store.edit(&revision(&dir), Author::Agent, vec![set(path, json!([a, item(path, 9), b]))]).unwrap();
        assert_eq!(on_disk(&dir, file, pointer), json!([a, with_id(item(path, 9), &id), b]));
        assert_eq!(entry.ops, [set(path, json!([a, with_id(item(path, 9), &id), b]))]);
        store.edit(&revision(&dir), Author::Agent, vec![set("script/fps", json!(25))]).unwrap();
    }
}

#[test]
fn undo_without_the_neighbour() {
    let scene = |id: &str| json!({ "id": id, "layout": "title", "length": 1 });
    let undone = |first: Op, others: Vec<Op>| {
        let dir = film(|p| p.script["scenes"] = json!([scene("a"), scene("b"), scene("c"), scene("d")]));
        let store = Store::open(dir.path()).unwrap();
        let first = store.edit(&revision(&dir), Author::Editor, vec![first]).unwrap();
        for op in others {
            store.edit(&revision(&dir), Author::Agent, vec![op]).unwrap();
        }
        store.undo(first.seq, Author::Editor).unwrap_or_else(|e| panic!("{e}"));
        let scenes = on_disk(&dir, "script", "/scenes");
        scenes.as_array().unwrap().iter().map(|scene| scene["id"].as_str().unwrap()).collect::<Vec<_>>().join(" ")
    };
    let at = |id: &str| format!("script/scenes/{id}");
    // `a` was in front of `b`, whether it was removed or moved away.
    for first in [remove(&at("a")), shift(&at("a"), None)] {
        assert_eq!(undone(first.clone(), vec![remove(&at("b"))]), "a c d");
        assert_eq!(undone(first.clone(), vec![rename(&at("b"), "x")]), "a x c d");
        assert_eq!(undone(first.clone(), vec![rename(&at("b"), "x"), rename(&at("x"), "y"), shift(&at("y"), None)]), "c d a y");
        assert_eq!(undone(first.clone(), vec![remove(&at("b")), rename(&at("c"), "b")]), "a b d");
        assert_eq!(undone(first.clone(), vec![insert("script/scenes", scene("new"), Some("b"))]), "new a b c d");
    }
    let new_b = vec![remove(&at("b")), rename(&at("d"), "b")];
    assert_eq!(undone(remove(&at("a")), new_b), "a c b", "another item took the name of the neighbour");
    assert_eq!(undone(remove(&at("c")), vec![remove(&at("d"))]), "a b c");
    assert_eq!(undone(shift(&at("c"), Some("a")), vec![remove(&at("d")), insert("script/scenes", scene("new"), None)]), "a b new c");

    // Two at once, and an element inside another one.
    let dir = film(|p| p.script["scenes"] = json!([scene("a"), scene("b"), scene("c"), scene("d")]));
    let store = Store::open(dir.path()).unwrap();
    let edit = |ops| store.edit(&revision(&dir), Author::Editor, ops).unwrap().seq;
    let both = edit(vec![remove(&at("a")), remove(&at("b"))]);
    edit(vec![remove(&at("c"))]);
    store.undo(both, Author::Editor).unwrap();
    let ids: Vec<Value> = (0..3).map(|i| on_disk(&dir, "script", &format!("/scenes/{i}/id"))).collect();
    assert_eq!(ids, ["a", "b", "d"]);
    let rule = edit(vec![remove("template/layouts/card/elements/rule")]);
    edit(vec![rename("template/layouts/card/elements/card/children/label", "text")]);
    store.undo(rule, Author::Editor).unwrap();
    assert_eq!(on_disk(&dir, "template", "/layouts/card/elements/1/children/0/id"), "rule");
}

/// Next to an item that has another id in each variant, only the whole list can be put back.
#[test]
fn undo_next_to_an_item_without_one_id() {
    let clip = |id: &str| json!({ "id": id, "slot": "screen", "src": id });
    let (file, pointer, path, _) = LISTS[0];
    let dir = film_with(file, pointer, json!([clip("a"), { "en": clip("b"), "pl": clip("c") }]));
    let store = Store::open(dir.path()).unwrap();
    let start = files(&dir);
    let removed = store.edit(&revision(&dir), Author::Editor, vec![remove(&format!("{path}/a"))]).unwrap();
    store.undo(removed.seq, Author::Editor).unwrap();
    assert_eq!(files(&dir), start);
}

/// Does nothing on its own: `killed_process_frees_the_lock` starts it.
#[test]
fn holder() {
    let Ok(dir) = std::env::var("AF_LOCK_HOLDER") else { return };
    let dir = Path::new(&dir);
    let file = std::fs::File::options().write(true).open(dir.join(".agentframes/lock")).unwrap();
    file.lock().unwrap();
    std::fs::write(dir.join("locked"), "").unwrap();
    std::thread::sleep(std::time::Duration::from_secs(60));
}

#[test]
fn killed_process_frees_the_lock() {
    let dir = film(|_| {});
    let store = Store::open(dir.path()).unwrap();
    let mut holder = Command::new(std::env::current_exe().unwrap())
        .args(["holder", "--exact"])
        .env("AF_LOCK_HOLDER", dir.path())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let started = std::time::Instant::now();
    while !dir.join("locked").exists() {
        assert!(started.elapsed().as_secs() < 30 && holder.try_wait().unwrap().is_none(), "the lock was not taken");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    std::thread::scope(|scope| {
        let edit = scope.spawn(|| store.edit(&revision(&dir), Author::Agent, vec![set("script/fps", json!(25))]));
        std::thread::sleep(std::time::Duration::from_millis(200));
        let waited = !edit.is_finished();
        holder.kill().unwrap();
        holder.wait().unwrap();
        edit.join().unwrap().unwrap();
        assert!(waited, "the edit did not wait for the lock");
    });
    assert_eq!(on_disk(&dir, "script", "/fps"), 25);
}

const PROCESSES: usize = 8;
const EDITS: usize = 20;

/// Does nothing on its own: `two_processes` starts it in processes of their own.
#[test]
fn worker() {
    let Ok(worker) = std::env::var("AF_EDIT_WORKER") else { return };
    let (dir, number) = worker.rsplit_once(':').unwrap();
    let store = Store::open(Path::new(dir)).unwrap();
    // Every edit names the state this worker saw last, so nearly all of them start from an old one.
    let mut base = std::env::var("AF_EDIT_BASE").unwrap();
    for i in 0..EDITS {
        let field = set(&format!("script/scenes/intro/fields/p{number}_{i}"), json!(format!("{number}/{i}")));
        base = store.edit(&base, Author::Agent, vec![field]).unwrap().revision;
    }
}

#[test]
fn two_processes() {
    let dir = film(|_| {});
    let base = revision(&dir);
    let start = |number: usize| {
        Command::new(std::env::current_exe().unwrap())
            .args(["worker", "--exact"])
            .env("AF_EDIT_WORKER", format!("{}:{number}", dir.path().display()))
            .env("AF_EDIT_BASE", &base)
            .output()
    };
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..PROCESSES).map(|number| scope.spawn(move || start(number).unwrap())).collect();
        for worker in workers {
            let output = worker.join().unwrap();
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
        }
    });
    let entries = history(&dir);
    assert_eq!(entries.iter().filter(|e| e.author == Author::Agent).count(), PROCESSES * EDITS);
    assert_eq!(entries.iter().map(|e| e.seq).collect::<BTreeSet<_>>().len(), PROCESSES * EDITS + 1);
    assert!(entries.windows(2).all(|pair| pair[1].parent.as_ref() == Some(&pair[0].revision)), "the chain is broken");
    let fields = on_disk(&dir, "script", "/scenes/0/fields");
    for (number, i) in (0..PROCESSES).flat_map(|number| (0..EDITS).map(move |i| (number, i))) {
        assert_eq!(fields[format!("p{number}_{i}")], format!("{number}/{i}"));
    }
    no_part_files(dir.path());
}

/// `rich` with a repeat over scenes and one over rows, whose items are groups, captions with an item and captions without.
fn repeating() -> Project {
    let mut p = rich();
    let item = |id: &str, inner: &str| json!({ "id": id, "kind": "group", "children": [{ "id": inner, "kind": "text", "style": "label", "content": [{ "text": "x" }] }] });
    let more = json!([
        { "id": "bar", "kind": "repeat", "items": "scenes", "where": { "layout": "card" }, "item": item("part", "name") },
        { "id": "list", "kind": "repeat", "items": { "field": "rows" }, "item": item("line", "words") },
        { "id": "speech", "kind": "captions", "item": item("pill", "said") },
        { "id": "plain", "kind": "captions", "style": "label" },
        { "id": "outer", "kind": "repeat", "items": "scenes", "item":
            { "id": "inner", "kind": "repeat", "items": { "field": "rows" }, "item": item("deep", "deepest") } },
    ]);
    p.template["layouts"]["card"]["elements"].as_array_mut().unwrap().extend(more.as_array().unwrap().iter().cloned());
    p
}

#[test]
fn overrides_by_path_into_a_repeat() {
    let edit = |key: &str| {
        let dir = film(|p| *p = repeating());
        let store = Store::open(dir.path()).unwrap();
        let path = format!("script/scenes/one/overrides/{key}");
        let done = store.edit(&revision(&dir), Author::Agent, vec![set(&path, json!({ "x": 9 }))]);
        (done, on_disk(&dir, "script", "/scenes/1/overrides"))
    };
    for key in
        ["bar/outro/name", "bar/one/part", "list/1/words", "speech/7/said", "plain/2", "outer/one/inner/1/deepest", "outer/intro/inner"]
    {
        let (done, overrides) = edit(key);
        done.unwrap_or_else(|e| panic!("{key}: {e:?}"));
        assert_eq!(overrides[key], json!({ "x": 9 }), "{overrides}");
    }
    let wrong = [
        "nope/outro/name",
        "bar/nope/name",
        "bar/intro/name",
        "bar/outro/words",
        "bar/outro/label",
        "bar/outro",
        "list/2/words",
        "list/0/words",
        "list/one/words",
        "speech/0/said",
        "speech/1",
        "plain/1/said",
        "outer/outro/inner/1/deepest",
        "inner/1/deepest",
        "card/one/label",
    ];
    for key in wrong {
        let (done, overrides) = edit(key);
        invalid(done);
        assert_eq!(overrides.as_object().unwrap().len(), 3, "{key}");
    }
    let found = invalid(edit("bar/nope/name").0);
    assert!(found[0].0 == "unknown-reference" && found[0].1.contains("\"bar/nope/name\""), "{found:?}");
}

#[test]
fn a_property_of_an_override_by_path() {
    let dir = film(|p| *p = repeating());
    let store = Store::open(dir.path()).unwrap();
    let at = "script/scenes/one/overrides/bar/outro/name";
    let start = revision(&dir);
    let first = store
        .edit(
            &start,
            Author::Agent,
            vec![
                set(&format!("{at}/shadow/blur"), json!(4)),
                set(&format!("{at}/shadow/dy"), json!(1)),
                set(&format!("{at}/shadow/color"), json!("ink")),
            ],
        )
        .unwrap();
    store.edit(&revision(&dir), Author::Editor, vec![set(&format!("{at}/x"), json!(5))]).unwrap();
    let key = "/scenes/1/overrides/bar~1outro~1name";
    assert_eq!(on_disk(&dir, "script", key), json!({ "shadow": { "blur": 4, "dy": 1, "color": "ink" }, "x": 5 }));
    // Another property changed since does not matter, the same one does.
    let again = |property: &str| store.edit(&first.revision, Author::Agent, vec![set(&format!("{at}/{property}"), json!(6))]);
    again("y").unwrap();
    assert_eq!(conflicts(again("x")), [(format!("{at}/x"), json!(5))]);
    store.edit(&revision(&dir), Author::Agent, vec![remove(at)]).unwrap();
    assert_eq!(on_disk(&dir, "script", key), Value::Null);

    let mut p = repeating();
    p.script["scenes"][1].as_object_mut().unwrap().remove("overrides");
    let (after, _) = there_and_back(&p, &[set(&format!("{at}/x"), json!(1))]);
    assert_eq!(after.script["scenes"][1]["overrides"], json!({ "bar/outro/name": { "x": 1 } }), "the objects around it are made");
}

#[test]
fn renames_reach_overrides_by_path() {
    let mut p = repeating();
    let changes = json!({ "bar/outro/name": { "x": 1 }, "outer/outro/inner": { "x": 2 }, "list/1/words": { "x": 3 }, "name": { "y": 4 } });
    p.script["scenes"][1]["overrides"] = changes;
    let keys = |path: &str, id: &str| -> Vec<String> {
        let (after, _) = there_and_back(&p, &[rename(path, id)]);
        after.script["scenes"][1]["overrides"].as_object().unwrap().keys().cloned().collect()
    };
    let elements = "template/layouts/card/elements";
    assert_eq!(keys("script/scenes/outro", "last"), ["bar/last/name", "outer/last/inner", "list/1/words", "name"]);
    assert_eq!(keys(&format!("{elements}/bar"), "tabs"), ["tabs/outro/name", "outer/outro/inner", "list/1/words", "name"]);
    assert_eq!(keys(&format!("{elements}/name"), "title"), ["bar/outro/title", "outer/outro/inner", "list/1/words", "title"]);
    assert_eq!(keys(&format!("{elements}/inner"), "in"), ["bar/outro/name", "outer/outro/in", "list/1/words", "name"]);
    // What a path leads to is in use.
    assert!(matches!(apply(&mut p.clone(), &[remove("script/scenes/outro")]), Err(OpError::InUse(_))));
}

#[test]
fn the_caption_is_no_field_of_the_scene() {
    let mut p = repeating();
    p.script["scenes"][1]["fields"]["caption"] = json!("A");
    p.script["scenes"][1]["fields"]["who"] = json!("Ann");
    let elements = p.template["layouts"]["card"]["elements"].as_array_mut().unwrap();
    let speech = elements.iter_mut().find(|element| element["id"] == "speech").unwrap();
    speech["item"]["children"][0]["content"] = json!([{ "field": "caption" }, { "field": "who" }]);
    let fields = "script/scenes/one/fields";
    assert!(matches!(apply(&mut p.clone(), &[remove(&format!("{fields}/who"))]), Err(OpError::InUse(_))));
    let (after, _) = there_and_back(&p, &[rename(&format!("{fields}/caption"), "subtitle")]);
    assert!(text(&after).contains("\"field\": \"caption\""), "the item still shows the spoken line");
    there_and_back(&p, &[remove(&format!("{fields}/caption"))]);
}

#[test]
fn another_scene_may_leave_a_repeat() {
    let dir = film(|p| {
        *p = repeating();
        p.script["scenes"][1]["overrides"] = json!({ "bar/outro/name": { "x": 1 }, "outer/outro/inner": { "x": 2 } });
    });
    let store = Store::open(dir.path()).unwrap();
    let edit = |ops: Vec<Op>| store.edit(&revision(&dir), Author::Editor, ops);
    let bare = json!({ "id": "outro", "layout": "title", "length": 2, "fields": { "title": "C" } });
    let (one, outro) = ("script/scenes/one", "script/scenes/outro");
    // A new path to an item that is not there stays a mistake.
    invalid(edit(vec![set(outro, bare.clone()), set(&format!("{one}/overrides/bar/outro/part"), json!({ "x": 1 }))]));
    edit(vec![set(outro, bare)]).unwrap();
    let kept = json!({ "bar/outro/name": { "x": 1 }, "outer/outro/inner": { "x": 2 } });
    assert_eq!(on_disk(&dir, "script", "/scenes/1/overrides"), kept);

    edit(vec![set(&format!("{one}/length"), json!(4))]).unwrap();
    edit(vec![set(&format!("{one}/overrides/label"), json!({ "y": 4 }))]).unwrap();
    edit(vec![set(&format!("{outro}/layout"), json!("card"))]).unwrap();
    edit(vec![set(&format!("{outro}/layout"), json!("title"))]).unwrap();
    edit(vec![remove(&format!("{one}/overrides/bar/outro/name"))]).unwrap();
}

#[test]
fn one_property_of_an_item_that_has_no_changes_yet() {
    let mut project = repeating();
    let nested =
        json!({ "id": "talks", "kind": "repeat", "items": "scenes", "item": { "id": "talk", "kind": "captions", "style": "label" } });
    project.template["layouts"]["card"]["elements"].as_array_mut().unwrap().push(nested);
    let edit = |path: &str, value: Value| {
        let dir = film(|p| *p = project.clone());
        let store = Store::open(dir.path()).unwrap();
        let done = store.edit(&revision(&dir), Author::Agent, vec![set(&format!("script/scenes/one/overrides/{path}"), value)]);
        (done, on_disk(&dir, "script", "/scenes/1/overrides"))
    };
    for (key, property) in [("plain/2", "x"), ("list/1/words", "x"), ("speech/3/said", "x"), ("talks/one/talk/2", "x"), ("rows/1/row", "x")]
    {
        let (done, overrides) = edit(&format!("{key}/{property}"), json!(5));
        done.unwrap_or_else(|e| panic!("{key}: {e:?}"));
        assert_eq!(overrides[key], json!({ "x": 5 }), "{overrides}");
    }
    let (done, overrides) = edit("plain/2/shadow", json!({ "dy": 1, "blur": 2, "color": "ink" }));
    done.unwrap();
    assert!(overrides["plain/2"]["shadow"].is_object(), "{overrides}");
    // `row` is a property and here also an element.
    let (done, overrides) = edit("rows/1/row", json!({ "x": 5 }));
    done.unwrap();
    assert_eq!(overrides["rows/1/row"], json!({ "x": 5 }), "{overrides}");
    invalid(edit("nope/2/x", json!(5)).0);
}
