//! What goes beside a film: its captions as SRT, and its chapters as YouTube reads them from a description.

use super::compile::Compiled;
use super::format::Script;
use super::voice::{self, Caption};

const MAX_CHARS: usize = 42;
/// YouTube shows chapters only from this many on, each at least this many seconds long.
pub const CHAPTERS: usize = 3;
pub const CHAPTER: f64 = 10.0;

/// The spoken lines of the film, whether it shows them or not.
fn lines(script: &Script, compiled: &Compiled) -> Vec<Caption> {
    let mut all = Vec::new();
    for time in &compiled.voices {
        let own = script.scenes.iter().find(|scene| scene.id == time.scene).and_then(|scene| scene.voice.as_ref()?.captions.as_ref());
        let lines = match own.filter(|lines| !lines.is_empty()) {
            Some(lines) => voice::hand_captions(&time.spoken, lines).0,
            None => voice::captions(&time.spoken, MAX_CHARS),
        };
        all.extend(lines.into_iter().map(|line| Caption { start: line.start + time.at, end: line.end + time.at, ..line }));
    }
    for i in 1..all.len() {
        all[i - 1].end = all[i - 1].end.min(all[i].start.max(all[i - 1].start));
    }
    all
}

pub fn srt(script: &Script, compiled: &Compiled) -> Option<String> {
    let time = |t: f64| {
        let ms = (t.max(0.0) * 1000.0).round() as u64;
        format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
    };
    let line = |(i, line): (usize, &Caption)| format!("{}\n{} --> {}\n{}\n", i + 1, time(line.start), time(line.end), line.text);
    let text = lines(script, compiled).iter().enumerate().map(line).collect::<Vec<_>>().join("\n");
    (!text.is_empty()).then_some(text)
}

/// The start of every chapter in seconds, with its title.
pub fn chapters(script: &Script, compiled: &Compiled) -> Vec<(f64, String)> {
    let titled = compiled.scenes.iter().filter_map(|time| {
        let scene = script.scenes.iter().find(|scene| scene.id == time.id)?;
        let title = scene.chapter.as_deref()?.split_whitespace().collect::<Vec<_>>().join(" ");
        (!title.is_empty()).then(|| (time.first as f64 / script.fps, title))
    });
    titled.collect()
}

pub fn chapter_list(chapters: &[(f64, String)]) -> Option<String> {
    let line = |(at, title): &(f64, String)| {
        let s = *at as u64;
        let time = if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) };
        format!("{time} {title}\n")
    };
    (!chapters.is_empty()).then(|| chapters.iter().map(line).collect())
}
