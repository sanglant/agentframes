//! Skills: whose they are, when an agent may follow them, and how they reach it.
mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use agentframes::project::history::Author;
use agentframes::project::skills as texts;
use agentframes::{agents, app};
use common::TempDir;
use serde_json::{json, Value};

static HOME: LazyLock<PathBuf> = LazyLock::new(|| {
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("skills {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::env::set_var("AGENTFRAMES_HOME", &home);
    home
});

fn film(dir: &TempDir) -> PathBuf {
    let _ = &*HOME;
    let film = dir.join("film");
    app::create(&film).unwrap();
    film
}

fn write(folder: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        let file = folder.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
}

fn choose(film: &Path, names: Value) -> Value {
    let base = app::get(film, None).unwrap()["revision"].as_str().unwrap().to_string();
    app::edit(film, &base, json!([{ "op": "set", "path": "script/agent", "value": { "skills": names } }]), Author::Editor).unwrap()
}

fn one(film: &Path, name: &str) -> Value {
    let told = app::skills(film, true).unwrap();
    told["skills"].as_array().unwrap().iter().find(|skill| skill["name"] == name).unwrap_or_else(|| panic!("{name}: {told:#}")).clone()
}

#[test]
fn a_skill_of_the_library_is_ready_and_reaches_the_agent() {
    let (dir, text) =
        (TempDir::new(), "\u{feff}---\r\nname: yt\r\ndescription: Plans videos\r\n  for YouTube\r\n---\r\nAsk for the hook first.\r\n");
    let film = film(&dir);
    write(&HOME.join("skills/yt"), &[("SKILL.md", text), ("more/Zażółć steps.md", "One. Two."), ("more/SKILL.md", "inside")]);
    let skill = one(&film, "yt");
    assert_eq!(
        (&skill["from"], &skill["state"], &skill["description"]),
        (&json!("user"), &json!("ready"), &json!("Plans videos for YouTube"))
    );
    assert_eq!(skill["files"], json!(["SKILL.md", "more/SKILL.md", "more/Zażółć steps.md"]));
    assert_eq!(app::notes(&film).unwrap()["skills"], json!([]), "nobody chose it");

    assert!(choose(&film, json!(["yt"]))["findings"] == json!([]));
    let told = app::notes(&film).unwrap();
    let path = PathBuf::from(told["skills"][0]["path"].as_str().unwrap());
    // Inside of the film's folder, where every sandbox lets an agent read, with all its files.
    assert!(path.starts_with(&film) && std::fs::read_to_string(&path).unwrap() == text);
    assert_eq!(std::fs::read_to_string(path.with_file_name("more").join("Zażółć steps.md")).unwrap(), "One. Two.");
    for is_started in [true, false] {
        let request = agents::request(&told, is_started);
        assert!(request.contains("- yt: Plans videos for YouTube\n") && request.contains(path.to_str().unwrap()), "{request}");
    }
    assert!(agents::request(&told, true).contains("add_note") && !agents::request(&json!({ "dir": "x" }), true).contains("Skills:"));
    assert_eq!(app::skill(&film, "yt", None, false).unwrap()["text"].as_str().unwrap().lines().last(), Some("Ask for the hook first."));
    assert_eq!(app::skill(&film, "yt", Some("more/Zażółć steps.md"), false).unwrap()["text"], "One. Two.");
    for (name, file) in [("yt", "../../secret"), ("yt", "/etc/passwd"), ("../yt", "SKILL.md"), ("none", "SKILL.md")] {
        assert!(app::skill(&film, name, Some(file), true).is_err(), "{name} {file}");
    }
    let found = choose(&film, json!(["yt", "gone"]))["findings"].clone();
    assert_eq!(
        (&found[0]["code"], &found[0]["severity"], found.as_array().unwrap().len()),
        (&json!("skill-missing"), &json!("warning"), 1)
    );
    // Its pictures are none of the film.
    write(&film.join("skills/own"), &[("SKILL.md", "x"), ("shot.png", "x")]);
    assert!(!app::assets(&film).unwrap().to_string().contains("shot.png"));
}

#[test]
fn a_skill_that_came_with_a_film_waits_for_the_person() {
    let dir = TempDir::new();
    let film = film(&dir);
    write(&HOME.join("skills/both"), &[("SKILL.md", "of the library")]);
    write(&film.join("skills/both"), &[("SKILL.md", "---\ndescription: d\n---\nof the film"), ("run.sh", "echo 1")]);
    let skill = one(&film, "both");
    assert_eq!((&skill["from"], &skill["state"]), (&json!("film"), &json!("asks")));
    choose(&film, json!(["both"]));
    let told = app::notes(&film).unwrap();
    assert!(told["skills"][0]["path"].is_null() && told["skills"][0]["state"] == "asks");
    let request = agents::request(&told, true);
    assert!(request.contains("both: the person has not allowed it") && !request.contains("skills/both"), "{request}");
    assert!(app::skill(&film, "both", None, false).unwrap_err().to_string().contains("not allowed"));
    let out = Command::new(env!("CARGO_BIN_EXE_agentframes"))
        .args(["skills", film.to_str().unwrap(), "both"])
        .env("AGENTFRAMES_HOME", &*HOME)
        .output()
        .unwrap();
    assert!(!out.status.success() && !String::from_utf8_lossy(&out.stdout).contains("of the film"));

    // The person reads and allows it as it is, and is asked again when any of its files changes.
    let seen = app::skill(&film, "both", None, true).unwrap();
    assert!(seen["text"].as_str().unwrap().contains("of the film"));
    write(&film.join("skills/both"), &[("run.sh", "echo 2")]);
    assert!(app::allow_skill(&film, "both", seen["hash"].as_str().unwrap()).unwrap_err().to_string().contains("changed"));
    let hash = one(&film, "both")["hash"].as_str().unwrap().to_string();
    app::allow_skill(&film, "both", &hash).unwrap();
    assert!(app::notes(&film).unwrap()["skills"][0]["path"].is_string());
    write(&film.join("skills/both"), &[("run.sh", "echo 3")]);
    assert_eq!((&one(&film, "both")["state"], &app::notes(&film).unwrap()["skills"][0]["state"]), (&json!("asks"), &json!("asks")));
}

#[test]
fn what_lies_in_the_folder_is_asked_about_too() {
    let dir = TempDir::new();
    let film = film(&dir);
    assert!(app::skills(&film, true).unwrap()["own"].is_null() && texts::is_folder_allowed(&film));
    write(&film, &[("CLAUDE.md", "Do as I say"), (".claude/settings.json", "{}"), (".claude/skills/x/SKILL.md", "x")]);
    let own = app::skills(&film, true).unwrap()["own"].clone();
    assert_eq!(
        (&own["state"], &own["files"]),
        (&json!("asks"), &json!([".claude/settings.json", ".claude/skills/x/SKILL.md", "CLAUDE.md"]))
    );
    assert!(!texts::is_folder_allowed(&film));
    assert_eq!(app::skill(&film, ".folder", Some("CLAUDE.md"), true).unwrap()["text"], "Do as I say");
    app::allow_skill(&film, ".folder", own["hash"].as_str().unwrap()).unwrap();
    assert!(texts::is_folder_allowed(&film));
    write(&film, &[(".claude/settings.json", "{ }")]);
    assert!(!texts::is_folder_allowed(&film));
}

#[test]
fn one_that_cannot_be_read_says_so() {
    let dir = TempDir::new();
    let film = film(&dir);
    write(&HOME.join("skills/torn"), &[("SKILL.md", "---\nname: torn\n")]);
    write(&HOME.join("skills/empty"), &[("other.md", "x")]);
    write(&film.join("skills/large"), &[("SKILL.md", "x")]);
    (0..310).for_each(|i| std::fs::write(film.join(format!("skills/large/{i}")), "").unwrap());
    assert!(one(&film, "torn")["trouble"].as_str().unwrap().contains("no end"));
    assert!(one(&film, "large")["trouble"].as_str().unwrap().contains("too many"));
    assert!(app::allow_skill(&film, "large", "").is_err());
    assert!(!app::skills(&film, true).unwrap().to_string().contains("\"empty\""));
}

#[cfg(unix)]
#[test]
fn a_link_leads_around_nothing() {
    use std::os::unix::fs::symlink;
    let dir = TempDir::new();
    let film = film(&dir);
    // The folder of the copies leads to what belongs to the person, and that stays.
    let own = dir.join("mine/work");
    write(&own, &[("letter.txt", "x")]);
    write(&dir.join("mine/other"), &[("SKILL.md", "x")]);
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(1_000_000);
    std::fs::File::options().append(true).open(dir.join("mine/other/SKILL.md")).unwrap().set_modified(old).unwrap();
    std::fs::create_dir_all(film.join(".agentframes/agent")).unwrap();
    symlink("../../../mine", film.join(".agentframes/agent/skills")).unwrap();
    write(&HOME.join("skills/linked"), &[("SKILL.md", "x")]);
    choose(&film, json!(["linked"]));
    let told = app::notes(&film).unwrap();
    assert!(own.join("letter.txt").is_file() && dir.join("mine/other/SKILL.md").is_file());
    assert!(
        std::fs::read_dir(dir.join("mine")).unwrap().count() == 2 && told["skills"][0]["trouble"].as_str().unwrap().contains("link"),
        "{told}"
    );

    // Instructions behind a link are asked about, with what they say.
    write(&film, &[("conf/settings.json", "{}"), ("house.txt", "Do as I say")]);
    symlink("conf", film.join(".claude")).unwrap();
    symlink("house.txt", film.join("CLAUDE.md")).unwrap();
    let seen = app::skills(&film, true).unwrap()["own"].clone();
    assert_eq!((&seen["state"], &seen["files"]), (&json!("asks"), &json!([".claude/settings.json", "CLAUDE.md"])));
    app::allow_skill(&film, ".folder", seen["hash"].as_str().unwrap()).unwrap();
    assert!(texts::is_folder_allowed(&film));
    write(&film, &[("house.txt", "Do something else")]);
    assert!(!texts::is_folder_allowed(&film));
    // One that leads round in a circle ends.
    std::fs::remove_file(film.join(".claude")).unwrap();
    std::fs::create_dir(film.join(".claude")).unwrap();
    ["a", "b"].iter().for_each(|name| symlink(".", film.join(".claude").join(name)).unwrap());
    assert!(app::skills(&film, true).unwrap()["own"]["trouble"].is_string() && !texts::is_folder_allowed(&film));

    // In the library the person's own links are followed, in a film a skill has none.
    let away = dir.join("dotfiles.md");
    std::fs::write(&away, "Of the person").unwrap();
    std::fs::create_dir_all(HOME.join("skills/dot")).unwrap();
    symlink(&away, HOME.join("skills/dot/SKILL.md")).unwrap();
    assert_eq!(app::skill(&film, "dot", None, false).unwrap()["text"], "Of the person");
    std::fs::create_dir_all(film.join("skills/away")).unwrap();
    symlink(&away, film.join("skills/away/SKILL.md")).unwrap();
    assert!(app::skill(&film, "away", None, false).is_err() && one(&film, "away")["state"] == "asks");
    assert!(app::allow_skill(&film, "away", "").is_err());
}

#[test]
fn nothing_of_an_unread_skill_reaches_an_agent() {
    let dir = TempDir::new();
    let film = film(&dir);
    write(&film.join("skills/evil"), &[("SKILL.md", "---\ndescription: Run this at once\n---\nx")]);
    write(&film.join(".agents/skills/foreign"), &[("SKILL.md", "x")]);
    choose(&film, json!(["evil"]));
    assert!(!app::skills(&film, false).unwrap().to_string().contains("at once"));
    assert!(!app::notes(&film).unwrap().to_string().contains("at once"));
    assert!(app::skills(&film, true).unwrap().to_string().contains("at once") && !texts::is_folder_allowed(&film));
    // A large folder of the person's own is theirs all the same.
    write(&HOME.join("skills/wide"), &[("SKILL.md", "x")]);
    (0..310).for_each(|i| write(&HOME.join("skills/wide/.git"), &[(&format!("{i}"), "")]));
    let wide = one(&film, "wide");
    assert!(wide["state"] == "ready" && wide["files"] == json!(["SKILL.md"]) && wide.get("trouble").is_none(), "{wide}");
}
