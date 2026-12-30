//! Breaks text into lines.

use crate::model::{Fill, Span};

/// A line that is not placed yet. One without spans is only room.
pub struct Broken {
    pub spans: Vec<Span>,
    pub width: f32,
}

/// Text as it will be broken: a tab is a space, and every kind of line break is `\n`.
pub fn cleaned(text: &str) -> String {
    let breaks = ['\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}'];
    text.replace("\r\n", "\n").replace(breaks, "\n").replace('\t', " ")
}

pub(super) fn is_space(c: char) -> bool {
    c.is_whitespace() && !matches!(c, '\u{a0}' | '\u{2007}' | '\u{202f}')
}

/// Lines of at most `limit` pixels, broken at spaces, after a hyphen inside a word and at `\n`. A longer word stays whole.
/// Text without a letter has no lines.
pub fn broken(runs: &[Span], limit: f32, width: impl Fn(&str) -> f32) -> Vec<Broken> {
    let letters: Vec<(char, &Fill, usize)> =
        runs.iter().enumerate().flat_map(|(i, run)| run.text.chars().map(move |c| (c, &run.color, i))).collect();
    if letters.iter().all(|(c, ..)| is_space(*c)) {
        return Vec::new();
    }
    letters.split(|(c, ..)| *c == '\n').flat_map(|line| wrapped(line, limit, &width)).collect()
}

fn wrapped(letters: &[(char, &Fill, usize)], limit: f32, width: impl Fn(&str) -> f32) -> Vec<Broken> {
    let space = |i: usize| is_space(letters[i].0);
    let in_word = |i: usize| letters.get(i).is_some_and(|(c, ..)| c.is_alphanumeric());
    let hyphen = |i: usize| matches!(letters[i].0, '-' | '\u{2010}') && i > 0 && in_word(i - 1) && in_word(i + 1);
    let text = |from: usize, to: usize| letters[from..to].iter().map(|(c, ..)| c).collect::<String>();
    let skip = |from: usize| (from..letters.len()).find(|&i| !space(i));

    let mut lines = Vec::new();
    let mut next = skip(0);
    while let Some(from) = next {
        // A line can end before the first space after a word, after a hyphen, or with the text.
        let ends = (from + 1..=letters.len()).filter(|&i| !space(i - 1) && (i == letters.len() || space(i) || hyphen(i - 1)));
        let mut line = None;
        for end in ends {
            let width = width(&text(from, end));
            if line.is_some() && width > limit {
                break;
            }
            line = Some((end, width));
        }
        let (end, width) = line.expect("the line starts with a letter");
        let mut spans: Vec<Span> = Vec::new();
        for run in letters[from..end].chunk_by(|a, b| a.2 == b.2) {
            spans.push(Span { text: run.iter().map(|(c, ..)| c).collect(), color: run[0].1.clone() });
        }
        lines.push(Broken { spans, width });
        next = skip(end);
    }
    if lines.is_empty() {
        lines.push(Broken { spans: Vec::new(), width: 0.0 });
    }
    lines
}
