//! Takes the place of an agent or of a speech program in tests, on every system. A file beside it, `<name>.do`, says as what, and
//! which program `agentframes` is. It needs nothing but the standard library, because the tests compile it on their own.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{exit, Command};
use std::time::Duration;

fn add(file: PathBuf, text: String) {
    std::fs::File::options().create(true).append(true).open(file).unwrap().write_all(text.as_bytes()).unwrap();
}

fn input() -> Vec<u8> {
    let mut all = Vec::new();
    std::io::stdin().read_to_end(&mut all).unwrap();
    all
}

fn rest() -> ! {
    std::thread::sleep(Duration::from_secs(300));
    exit(0)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["rest"] {
        rest();
    }
    let me = std::env::current_exe().unwrap();
    // On Windows a `.cmd` of the plain name can start `<name>-own.exe`, as npm does it.
    let name = me.file_stem().unwrap().to_str().unwrap().trim_end_matches("-own").to_string();
    let folder = me.parent().unwrap();
    let beside = |end: &str| folder.join(format!("{name}.{end}"));
    let order = std::fs::read_to_string(beside("do")).unwrap();
    let (what, program) = order.split_once('\n').unwrap();
    let after = |option: &str| args.iter().position(|arg| arg == option).map(|i| args[i + 1].as_str());

    if what.starts_with("agent") {
        let seen = |end: &str| folder.parent().unwrap().join(format!("{name}.{end}"));
        add(seen("args"), args.iter().map(|arg| format!("{arg}\n")).collect());
        let here = std::env::current_dir().unwrap();
        std::fs::write(seen("pwd"), here.to_str().unwrap()).unwrap();
        if what != "agent-refuses" {
            agent(what, &args, &here, program, &beside, &me);
        }
        exit(1);
    }
    match what {
        "tinyasr" => {
            assert_eq!(args[2], "en");
            assert!(Path::new(&args[0]).is_file() && Path::new(&args[1]).is_file(), "{args:?}");
            assert_eq!(input().len(), 320000);
            println!(r#"[{{"text":"Meet","start":1.0,"end":1.4}},{{"text":"accurate","start":1.4,"end":2.0}}]"#);
            println!(r#"[{{"text":"right","start":3.0,"end":3.5}},{{"text":"now.","start":3.5,"end":4.0}}]"#);
        }
        "whisper" => {
            assert!(Path::new(after("-m").unwrap()).is_file() && std::fs::metadata(after("-f").unwrap()).unwrap().len() > 0);
            let words = r#"{"offsets":{"from":1000,"to":1500},"text":" Meet"},{"offsets":{"from":1490,"to":2000},"text":" Bob."}"#;
            std::fs::write(format!("{}.json", after("-of").unwrap()), format!(r#"{{"transcription":[{words}]}}"#)).unwrap();
        }
        "kirinki" => {
            let pieces = args.iter().filter(|arg| *arg == "--wav").count();
            (1..=pieces).for_each(|n| println!(r#"{{"text":"part {n}"}}"#));
        }
        other => panic!("{other} is nothing to stand in for"),
    }
}

fn agent(what: &str, args: &[String], here: &Path, program: &str, beside: &dyn Fn(&str) -> PathBuf, me: &Path) {
    match what {
        // It answers the first note, changes nothing else, and has forgotten one conversation.
        "agent-answers" => {
            std::fs::write(beside("input"), input()).unwrap();
            if args.windows(2).any(|two| two == ["--resume", "gone"]) {
                eprintln!("No conversation found");
                return;
            }
            println!(r#"{{"type":"system","subtype":"init","session_id":"s-1"}}"#);
            let used = r#"{"type":"tool_use","name":"mcp__agentframes__edit","input":{}}"#;
            println!(r#"{{"type":"assistant","message":{{"content":[{used}]}}}}"#);
            let answer = Command::new(program).arg("answer").arg(here).args(["n1", "Teraz przyspiesza."]).output().unwrap();
            assert!(answer.status.success(), "{}", String::from_utf8_lossy(&answer.stderr));
            println!(r#"{{"type":"result","subtype":"success","is_error":false,"result":"One of two is done."}}"#);
            exit(0);
        }
        "agent-is-signed-out" => {
            let request = args.iter().find(|arg| arg.contains("writes to you")).unwrap();
            std::fs::write(beside("input"), request).unwrap();
            println!(r#"{{"event":"init","conversation_id":"c-1"}}"#);
            eprintln!("You are not signed in.");
        }
        "agent-is-logged-out" => {
            input();
            println!(r#"{{"type":"result","subtype":"success","is_error":true,"result":"Not logged in · Please run /login"}}"#);
        }
        "agent-rests" => {
            std::fs::write(beside("part"), std::process::id().to_string()).unwrap();
            std::fs::rename(beside("part"), beside("own")).unwrap();
            rest();
        }
        // It starts something of its own, which has to end with it.
        "agent-works" => {
            println!(r#"{{"type":"thread.started","thread_id":"t-1"}}"#);
            let mut child = Command::new(me).arg("rest").spawn().unwrap();
            std::fs::write(beside("part"), child.id().to_string()).unwrap();
            std::fs::rename(beside("part"), beside("child")).unwrap();
            child.wait().unwrap();
        }
        other => panic!("{other} is no agent"),
    }
}
