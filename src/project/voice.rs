//! The speech of a scene with the time of every character, and the cues and captions taken from it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{ensure, Context, Result};
use serde::{de::DeserializeOwned, Deserialize};

use super::format::Voice;
use crate::live::Kept;
use crate::system;
use crate::video;

/// Seconds for a character of a planned voice, and for the pause after a sentence.
const PACE: f64 = 1.0 / 15.0;
const PAUSE: f64 = 0.35;

#[derive(Clone, Debug)]
pub struct Spoken {
    /// None while the voice is only planned.
    pub audio: Option<PathBuf>,
    /// Seconds of the audio at which the voice begins.
    pub from: f64,
    /// Length of the audio, or a guess from the text.
    pub seconds: f64,
    pub text: String,
    /// One entry per character of `text`, in seconds from the start of the audio.
    pub starts: Vec<f64>,
    pub ends: Vec<f64>,
    /// The times are spread over the audio, because nobody told when each word is said.
    pub is_guessed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Caption {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Clone)]
struct Letter {
    c: char,
    start: f64,
    end: f64,
}

/// The `with-timestamps` response of ElevenLabs.
#[derive(Deserialize)]
struct Response {
    audio_base64: String,
    alignment: Alignment,
}

#[derive(Deserialize)]
struct Alignment {
    characters: Vec<String>,
    character_start_times_seconds: Vec<f64>,
    character_end_times_seconds: Vec<f64>,
}

/// Reads the voice of a scene; paths in `v` start at the project folder `dir`.
pub fn load(dir: &Path, v: &Voice) -> Result<Spoken> {
    let whole = read(dir, v)?;
    let (from, to) = (v.r#in.unwrap_or(0.0), v.out.unwrap_or(whole.seconds).min(whole.seconds));
    if whole.audio.is_none() || v.r#in.is_none() && v.out.is_none() {
        return Ok(whole);
    }
    ensure!(from >= 0.0 && to > from, "a voice of {} s cannot be used from {from} to {to} s", whole.seconds);
    // A word that is cut in two is left out.
    let is_kept = |i: &usize| whole.starts[*i] >= from - 1e-6 && whole.ends[*i] <= to + 1e-6;
    let kept: Vec<usize> = (0..whole.starts.len()).filter(is_kept).collect();
    let text: Vec<char> = whole.text.chars().collect();
    Ok(Spoken {
        from,
        seconds: to - from,
        text: kept.iter().map(|i| text[*i]).collect(),
        starts: kept.iter().map(|i| whole.starts[*i] - from).collect(),
        ends: kept.iter().map(|i| whole.ends[*i] - from).collect(),
        ..whole
    })
}

fn read(dir: &Path, v: &Voice) -> Result<Spoken> {
    let Some(src) = &v.src else {
        let text = v.text.as_deref().filter(|text| !text.trim().is_empty());
        return Ok(planned(text.context("a voice needs `src`, or `text` while there is no audio yet")?));
    };
    let src = dir.join(src);
    let name = || src.display().to_string();
    let elevenlabs = src.extension().is_some_and(|e| e.eq_ignore_ascii_case("json"));
    let (audio, letters) = if elevenlabs {
        ensure!(v.timings.is_none(), "{}: an ElevenLabs file has its own times, so remove `timings`", name());
        // Every picture in the editor asks for all voices, and such a file is megabytes of text.
        static KNOWN: Kept<(PathBuf, Vec<Letter>)> = Kept::new(64 << 20);
        let take = || {
            let response: Response = read_json(&src)?;
            let letters = aligned(response.alignment).with_context(name)?;
            Ok((cached(dir, &response.audio_base64).with_context(name)?, letters))
        };
        let known =
            KNOWN.get(&src, "", || take().map(|(audio, letters)| ((audio, letters.clone()), letters.len() * size_of::<Letter>())))?;
        // The cache may have been cleared since.
        if known.0.exists() {
            system::touch(&known.0);
            known
        } else {
            take()?
        }
    } else {
        std::fs::metadata(&src).with_context(name)?;
        let letters = match &v.timings {
            Some(timings) => {
                let path = dir.join(timings);
                words(read_json(&path)?).with_context(|| path.display().to_string())?
            }
            None => Vec::new(),
        };
        (src.clone(), letters)
    };
    let media = video::probe(&audio).with_context(name)?;
    ensure!(media.channels > 0 && media.seconds > 0.0, "{}: there is no audio in it", name());
    let timed = v.timings.as_ref().map_or_else(|| src.clone(), |t| dir.join(t));
    within(&letters, media.seconds).with_context(|| timed.display().to_string())?;
    let letters = without_tags(letters);
    if let (true, Some(text)) = (letters.is_empty(), v.text.as_deref().filter(|text| !text.trim().is_empty())) {
        return Ok(spread(text, audio, media.seconds));
    }
    Ok(Spoken {
        audio: Some(audio),
        from: 0.0,
        seconds: media.seconds,
        text: letters.iter().map(|l| l.c).collect(),
        starts: letters.iter().map(|l| l.start).collect(),
        ends: letters.iter().map(|l| l.end).collect(),
        is_guessed: false,
    })
}

/// The text at an even pace over the whole audio: captions near their words are better than none.
fn spread(text: &str, audio: PathBuf, seconds: f64) -> Spoken {
    let mut spoken = planned(text);
    let share = seconds / spoken.seconds.max(1e-6);
    spoken.starts.iter_mut().chain(&mut spoken.ends).for_each(|time| *time *= share);
    Spoken { audio: Some(audio), seconds, is_guessed: true, ..spoken }
}

/// Speech at a usual pace, so that a film can be planned before its voices are made.
fn planned(text: &str) -> Spoken {
    let (mut now, mut starts, mut ends) = (0.0, Vec::new(), Vec::new());
    let text = plain(text).split_whitespace().collect::<Vec<_>>().join(" ");
    for c in text.chars() {
        starts.push(now);
        now += PACE;
        ends.push(now);
        now += if matches!(c, '.' | '?' | '!') { PAUSE } else { 0.0 };
    }
    let seconds = ends.last().copied().unwrap_or_default();
    Spoken { audio: None, from: 0.0, seconds, text, starts, ends, is_guessed: false }
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let name = || path.display().to_string();
    let text = std::fs::read(path).with_context(name)?;
    serde_json::from_slice(text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&text)).with_context(name)
}

fn aligned(a: Alignment) -> Result<Vec<Letter>> {
    let (starts, ends) = (a.character_start_times_seconds, a.character_end_times_seconds);
    ensure!(
        a.characters.len() == starts.len() && starts.len() == ends.len(),
        "the arrays of `alignment` differ in length: {} characters, {} starts, {} ends",
        a.characters.len(),
        starts.len(),
        ends.len()
    );
    forwards(starts.iter().copied().zip(ends.iter().copied()))?;
    let times = starts.into_iter().zip(ends);
    Ok(a.characters.iter().zip(times).flat_map(|(s, (start, end))| s.chars().map(move |c| Letter { c, start, end })).collect())
}

/// Words joined by single spaces; a space takes the gap between its neighbours.
fn words(timings: Vec<(f64, f64, String)>) -> Result<Vec<Letter>> {
    forwards(timings.iter().map(|(start, end, _)| (*start, *end)))?;
    let mut letters: Vec<Letter> = Vec::new();
    for (start, end, word) in timings.iter().filter(|w| !w.2.trim().is_empty()) {
        if let Some(before) = letters.last() {
            letters.push(Letter { c: ' ', start: before.end.min(*start), end: *start });
        }
        letters.extend(word.trim().chars().map(|c| Letter { c, start: *start, end: *end }));
    }
    Ok(letters)
}

fn forwards(times: impl Iterator<Item = (f64, f64)>) -> Result<()> {
    let mut last = 0.0;
    for (i, (start, end)) in times.enumerate() {
        ensure!(start >= last && end >= start, "the times run backwards at entry {} ({start} to {end} s)", i + 1);
        last = start;
    }
    Ok(())
}

/// Times past the audio would leave captions and cues that never show.
fn within(letters: &[Letter], seconds: f64) -> Result<()> {
    let last = letters.iter().fold(0.0, |last, l| l.end.max(last));
    let limit = seconds + 0.5;
    let hint = if last / 1000.0 <= limit { "; are they in milliseconds instead of seconds?" } else { "" };
    ensure!(last <= limit, "a time of {last} s is past the end of the audio, which is {seconds} s long{hint}");
    Ok(())
}

/// The MP3 of an ElevenLabs file, written once under the name of its content.
fn cached(dir: &Path, encoded: &str) -> Result<PathBuf> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let bytes = base64(encoded).context("`audio_base64` is not base64")?;
    ensure!(!bytes.is_empty(), "there is no audio in it");
    let folder = dir.join(".agentframes/cache/voice");
    let hash = blake3::hash(&bytes).to_hex();
    let mp3 = folder.join(format!("{hash}.mp3"));
    if !mp3.exists() {
        std::fs::create_dir_all(&folder).with_context(|| folder.display().to_string())?;
        let part = folder.join(format!("{hash}.{}.{}.part", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let written = std::fs::write(&part, bytes).and_then(|()| system::settle(&part, &mp3));
        written.inspect_err(|_| drop(std::fs::remove_file(&part))).with_context(|| mp3.display().to_string())?;
    }
    Ok(mp3)
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let body = text.trim_end_matches('=');
    if body.len() % 4 == 1 || text.len() - body.len() > 2 {
        return None;
    }
    let mut bytes = Vec::with_capacity(body.len() * 3 / 4);
    let (mut buffer, mut bits) = (0u32, 0);
    for c in body.bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((buffer >> bits) as u8);
        }
    }
    Some(bytes)
}

/// Drops direction tags such as `[calm]`, which are not spoken, and the space that would be left doubled.
fn without_tags(letters: Vec<Letter>) -> Vec<Letter> {
    let mut kept: Vec<Letter> = Vec::with_capacity(letters.len());
    let mut rest = letters.into_iter();
    let mut after_tag = false;
    while let Some(letter) = rest.next() {
        if letter.c == '[' && rest.as_slice().iter().any(|l| l.c == ']') {
            rest.by_ref().find(|l| l.c == ']');
            after_tag = true;
        } else if !(after_tag && letter.c.is_whitespace() && kept.last().is_none_or(|l| l.c.is_whitespace())) {
            after_tag = false;
            kept.push(letter);
        }
    }
    kept
}

/// The text without direction tags.
pub(super) fn plain(text: &str) -> String {
    without_tags(text.chars().map(|c| Letter { c, start: 0.0, end: 0.0 }).collect()).iter().map(|l| l.c).collect()
}

impl Spoken {
    /// When the `nth` (from 1) occurrence of `phrase` starts. Another case counts only if the exact one is nowhere.
    pub fn cue(&self, phrase: &str, nth: usize) -> Option<f64> {
        let text: Vec<char> = self.text.chars().collect();
        let phrase: Vec<char> = plain(phrase).trim().chars().collect();
        if phrase.is_empty() {
            return None;
        }
        let found = |same: fn(char, char) -> bool| -> Vec<usize> {
            let windows = text.windows(phrase.len()).enumerate();
            windows.filter(|(_, w)| w.iter().zip(&phrase).all(|(&a, &b)| same(a, b))).map(|(i, _)| i).collect()
        };
        let mut at = found(|a, b| a == b);
        if at.is_empty() {
            at = found(|a, b| a.to_lowercase().eq(b.to_lowercase()));
        }
        self.starts.get(*at.get(nth.checked_sub(1)?)?).copied()
    }
}

/// Lines of at most `max_chars` characters: sentences, then clauses, then a split at the space nearest the middle.
/// A word longer than that stays whole. The same rule as `build-timeline.mjs` in `grank-videos`.
pub fn captions(s: &Spoken, max_chars: usize) -> Vec<Caption> {
    let text: Vec<char> = s.text.chars().collect();
    let ends_sentence = |i: usize| matches!(text[i], '.' | '?' | '!') && text.get(i + 1).is_none_or(|c| c.is_whitespace());
    let mut lines = Vec::new();
    for (from, to) in split_at((0, text.len()), ends_sentence) {
        let mut clauses: Vec<(usize, usize)> = Vec::new();
        let digit = |i: usize| text.get(i).is_some_and(char::is_ascii_digit);
        let ends_clause = |i: usize| text[i] == ',' && !(i > 0 && digit(i - 1) && digit(i + 1));
        for clause in split_at((from, to), ends_clause) {
            match clauses.last_mut() {
                Some(last) if fits(&text[last.0..clause.1], max_chars) => last.1 = clause.1,
                _ => clauses.push(clause),
            }
        }
        clauses.into_iter().for_each(|clause| halve(&text, clause, max_chars, &mut lines));
    }
    let line = |(from, to): (usize, usize)| {
        let first = from + text[from..to].iter().position(|c| !c.is_whitespace())?;
        let last = from + text[from..to].iter().rposition(|c| !c.is_whitespace())?;
        Some(Caption { start: s.starts[first], end: s.ends[last], text: text[first..=last].iter().collect() })
    };
    lines.into_iter().filter_map(line).collect()
}

/// Ranges `[from, to)`, each ending after a character that breaks.
fn split_at((from, to): (usize, usize), breaks: impl Fn(usize) -> bool) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut start = from;
    for i in (from..to).filter(|&i| breaks(i)) {
        ranges.push((start, i + 1));
        start = i + 1;
    }
    if start < to {
        ranges.push((start, to));
    }
    ranges
}

fn fits(line: &[char], max_chars: usize) -> bool {
    line.iter().collect::<String>().trim().chars().count() <= max_chars
}

fn halve(text: &[char], (from, to): (usize, usize), max_chars: usize, lines: &mut Vec<(usize, usize)>) {
    let word = |c: &char| !c.is_whitespace();
    // Only a space with words on both sides makes both halves shorter.
    let spaces = (from..to).filter(|&i| text[i].is_whitespace() && text[from..i].iter().any(word) && text[i..to].iter().any(word));
    let cut = spaces.min_by_key(|&i| (2 * i).abs_diff(from + to));
    match cut {
        Some(cut) if !fits(&text[from..to], max_chars) => {
            halve(text, (from, cut), max_chars, lines);
            halve(text, (cut, to), max_chars, lines);
        }
        _ => lines.push((from, to)),
    }
}

/// A word as it is compared: letters and digits in lower case. A dash on its own leaves none.
fn key(token: &[char]) -> String {
    token.iter().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// Captions from lines corrected by hand: each takes as many spoken words as it has. The flag says that the lines were
/// written for other speech: the number of words differs, too few are the spoken word at their place, or a line gets no time.
pub fn hand_captions(s: &Spoken, lines: &[String]) -> (Vec<Caption>, bool) {
    let text: Vec<char> = s.text.chars().collect();
    let mut spoken: Vec<(String, f64, f64)> = Vec::new();
    let mut from = 0;
    for token in text.split(|c| c.is_whitespace()) {
        let word = key(token);
        if !word.is_empty() {
            spoken.push((word, s.starts[from], s.ends[from + token.len() - 1]));
        }
        from += token.len() + 1;
    }
    let (mut captions, mut used, mut matched, mut outdated) = (Vec::new(), 0, 0, false);
    for line in lines {
        let words: Vec<String> = plain(line).split_whitespace().map(|w| key(&w.chars().collect::<Vec<_>>())).collect();
        let words: Vec<String> = words.into_iter().filter(|w| !w.is_empty()).collect();
        let taken = &spoken[used.min(spoken.len())..(used + words.len()).min(spoken.len())];
        if let (Some(first), Some(last)) = (taken.first(), taken.last()) {
            captions.push(Caption { start: first.1, end: last.2, text: line.trim().into() });
        }
        let same = words.iter().zip(taken).filter(|(word, spoken)| **word == spoken.0).count();
        outdated |= words.len() >= 3 && same * 2 < words.len();
        outdated |= words.is_empty() && !line.trim().is_empty();
        matched += same;
        used += words.len();
    }
    // One differing word is a correction, also where it is a large share of a short voice.
    outdated |= used != spoken.len() || (matched + 1 < used && matched * 10 < used * 7);
    (captions, outdated)
}

/// Whether the voice says something else than `text`. Word timings often lack punctuation, so it is ignored for them.
pub fn outdated(v: &Voice, s: &Spoken) -> bool {
    let Some(text) = &v.text else { return false };
    let said = v.made_from.as_ref().unwrap_or(&s.text);
    if said.is_empty() {
        return false;
    }
    let loose = v.made_from.is_none() && v.timings.is_some();
    let compared =
        |t: &str| -> String { plain(t).chars().filter(|c| if loose { c.is_alphanumeric() } else { !c.is_whitespace() }).collect() };
    compared(text) != compared(said)
}
