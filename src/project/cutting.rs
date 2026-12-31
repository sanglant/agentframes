//! Changes made from what can be heard: pauses cut out of a clip, markers on the beat, and the words of a voice.

use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Map, Value};

use super::listen::Heard;
use super::ops::Op;
use super::pace::{self, Speed};
use super::voice::plain;
use super::Project;
use crate::model::Ease;

/// Seconds of room that stay before and after speech, so that no breath or first letter is cut.
const ROOM: f64 = 0.12;
/// The text of the markers made here, by which they are found again.
const BEAT: &str = "beat";

fn set(path: String, value: Value) -> Op {
    serde_json::from_value(json!({ "op": "set", "path": path, "value": value })).expect("this is an operation")
}

fn find<'a>(list: &'a Value, id: &str) -> Option<&'a Map<String, Value>> {
    list.as_array()?.iter().find(|item| item["id"] == id)?.as_object()
}

/// The operations that cut pauses longer than `pause` out of a clip, and how many seconds go. `fps` is the film's rate.
pub fn tighten(p: &Project, scene: &str, clip: &str, heard: &Heard, pause: f64, fps: f64) -> Result<(Vec<Op>, f64)> {
    ensure!((0.1..=10.0).contains(&pause), "a pause must be from 0.1 to 10 s");
    let own = find(&p.script["scenes"], scene).with_context(|| format!("there is no scene \"{scene}\""))?;
    let clips = own.get("clips").and_then(Value::as_array).with_context(|| format!("the scene \"{scene}\" has no clips"))?;
    let at = clips.iter().position(|item| item["id"] == clip).with_context(|| format!("there is no clip \"{clip}\" in \"{scene}\""))?;
    let old = &clips[at];
    let plain = |key: &str| match &old[key] {
        Value::Null => Ok(None),
        Value::Number(n) => Ok(n.as_f64()),
        _ => bail!("`{key}` of the clip differs by variant; give it one value first"),
    };
    let from = plain("in")?.unwrap_or(0.0);
    let is_last = !clips[at + 1..].iter().any(|other| other["slot"] == old["slot"]);
    let length = own.get("length").and_then(Value::as_f64);
    let before: f64 = clips[..at]
        .iter()
        .filter(|other| other["slot"] == old["slot"])
        .map(|other| pace::takes(Speed::of(other).as_ref(), other["in"].as_f64().unwrap_or(0.0), other["out"].as_f64().unwrap_or(0.0)))
        .sum();
    // A clip that is open at its end shows until the scene ends.
    let speed = Speed::of(old);
    let shown = length.filter(|_| is_last).map_or(heard.seconds, |length| pace::reaches(speed.as_ref(), from, (length - before).max(0.0)));
    let to = plain("out")?.unwrap_or(shown).min(heard.seconds);

    let speech = heard.speech.iter().filter(|(start, end)| *start < to && *end > from);
    let mut kept: Vec<(f64, f64)> = Vec::new();
    for (start, end) in speech {
        let (start, end) = ((start - ROOM).max(from), (end + ROOM).min(to));
        match kept.last_mut() {
            // What stays of a pause is as long as a pause may be.
            Some(last) if start - last.1 + 2.0 * ROOM <= pause => last.1 = end,
            _ => kept.push((start, end)),
        }
    }
    ensure!(!kept.is_empty(), "nobody speaks in this clip");
    // Whole frames, or the pieces would drift against the sound.
    let frame = |t: f64| (((t - from) * fps).round() / fps + from) * 1000.0;
    let kept: Vec<(f64, f64)> =
        kept.iter().map(|(a, b)| (frame(*a).round() / 1000.0, frame(*b).round() / 1000.0)).filter(|(a, b)| b > a).collect();
    let played = |a: f64, b: f64| pace::takes(speed.as_ref(), a, b);
    let gone = played(from, to) - kept.iter().map(|(a, b)| played(*a, *b)).sum::<f64>();
    if gone < 1.0 / fps {
        return Ok((Vec::new(), 0.0));
    }
    let mut taken: Vec<String> = clips.iter().filter_map(|item| Some(item["id"].as_str()?.to_string())).collect();
    let mut pieces = Vec::new();
    for (n, (start, end)) in kept.iter().enumerate() {
        let mut piece = old.clone();
        if n > 0 {
            let id = (2..).map(|n| format!("{clip}-{n}")).find(|id| !taken.contains(id)).expect("the numbers do not end");
            taken.push(id.clone());
            piece["id"] = json!(id);
            // Only the first piece follows another scene or clip.
            piece.as_object_mut().context("a clip is an object")?.remove("transition");
        }
        (piece["in"], piece["out"]) = (json!(start), json!(end));
        pieces.push(piece);
    }
    let mut all = clips.clone();
    all.splice(at..=at, pieces);
    let mut ops = vec![set(format!("script/scenes/{scene}/clips"), json!(all))];
    if let Some(length) = length {
        ops.push(set(format!("script/scenes/{scene}/length"), json!(((length - gone).max(1.0 / fps) * 1000.0).round() / 1000.0)));
    }
    Ok((ops, gone))
}

/// Markers on every `every`-th beat of a track, in place of those made before. Others stay.
pub fn beats(p: &Project, track: &str, heard: &Heard, every: usize, starts: f64, length: f64) -> Result<Vec<Op>> {
    ensure!((1..=64).contains(&every), "`every` must be from 1 to 64");
    let own = find(&p.script["audio"], track).with_context(|| format!("there is no track \"{track}\""))?;
    ensure!(!heard.beats.is_empty(), "no beat can be heard in \"{track}\"");
    let from = own.get("in").and_then(Value::as_f64).unwrap_or(0.0);
    let to = own.get("out").and_then(Value::as_f64).unwrap_or(heard.seconds);
    let beats = heard.beats.iter().filter(|beat| **beat >= from && **beat < to);
    let speed = Speed::of(&Value::Object(own.clone()));
    let times = beats.step_by(every).map(|beat| starts + pace::takes(speed.as_ref(), from, *beat)).filter(|at| (0.0..length).contains(at));
    let is_other = |marker: &&Value| marker["text"] != BEAT;
    let mut markers: Vec<Value> = p.script["markers"].as_array().into_iter().flatten().filter(is_other).cloned().collect();
    markers.extend(times.map(|at| json!({ "at": (at * 1000.0).round() / 1000.0, "text": BEAT })));
    markers.sort_by(|a, b| a["at"].as_f64().unwrap_or(0.0).total_cmp(&b["at"].as_f64().unwrap_or(0.0)));
    Ok(vec![set("script/markers".into(), json!(markers))])
}

/// Points of speed for a video that shows from one second of the film to another: slow on every beat and fast between, so that it is
/// over at the same second of its file as before, `whole` seconds after `from`. `beats` are seconds of the film. One that `is_open` has no
/// end of its own in the file, so it may show less of it if it was too fast for that.
pub fn velocity(from: f64, (begin, end): (f64, f64), whole: f64, is_open: bool, beats: &[f64], slow: f64) -> Result<Value> {
    ensure!((0.1..=0.95).contains(&slow), "`slow` must be from 0.1 to 0.95: how fast it is on the beat");
    let inside: Vec<f64> = beats.iter().copied().filter(|beat| *beat > begin + 0.05 && *beat < end - 0.05).collect();
    ensure!(!inside.is_empty(), "no beat falls into this video");
    // Seconds that have played, and whether it is slow there: on the beats, and at both ends as if there were one.
    let mut stops = vec![0.0];
    stops.extend(inside.iter().map(|beat| beat - begin));
    stops.push(end - begin);
    let ease = Ease::Power1InOut;
    // Seconds of the file for one that plays on the way from one rate to another.
    let passes = |a: f64, b: f64| {
        let slowness = |n: usize| 1.0 / (a + (b - a) * f64::from(ease.apply((n as f32 + 0.5) / 64.0)));
        64.0 / (0..64).map(slowness).sum::<f64>()
    };
    let used = |fast: f64| 2.0 * passes(slow, fast) * (end - begin) / 2.0;
    let (mut least, mut most) = (slow, 10.0);
    let whole = if is_open { whole.min(used(most)) } else { whole };
    let hint = if used(least) > whole { "a lower `slow`" } else { "a higher `slow`, or let it play slower first" };
    ensure!(used(least) <= whole && used(most) >= whole, "with `slow` at {slow} it cannot show the same part of its file: take {hint}");
    for _ in 0..50 {
        let middle = (least + most) / 2.0;
        if used(middle) < whole {
            least = middle;
        } else {
            most = middle;
        }
    }
    let fast = (least + most) / 2.0;
    let round = |n: f64| (n * 1000.0).round() / 1000.0;
    let mut at = from;
    let mut points = vec![json!({ "at": round(at), "rate": round(slow) })];
    for two in stops.windows(2) {
        let half = (two[1] - two[0]) / 2.0;
        for (a, b) in [(slow, fast), (fast, slow)] {
            at += half * passes(a, b);
            points.push(json!({ "at": round(at), "rate": round(b), "ease": "power1InOut" }));
        }
    }
    Ok(json!(points))
}

/// The operations that give the voice of a scene its word times, and its text if it has none.
pub fn timed(path: &str, voice: &Value, timings: &str, text: &str) -> Vec<Op> {
    let mut ops = vec![set(format!("{path}/timings"), json!(timings))];
    if known_text(voice).is_none() {
        ops.push(set(format!("{path}/text"), json!(text)));
    }
    ops
}

/// What a voice should say, if that is written down.
pub fn known_text(voice: &Value) -> Option<&str> {
    voice["text"].as_str().filter(|text| !text.trim().is_empty())
}

type Word = (f64, f64, String);

/// The words of a known text with the times at which they were heard, so that captions keep its spelling. None if the audio says
/// something else.
pub fn aligned(text: &str, heard: &[Word]) -> Option<Vec<Word>> {
    let key = |word: &str| word.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let text = plain(text);
    let words: Vec<&str> = text.split_whitespace().collect();
    let (own, theirs): (Vec<String>, Vec<String>) = (words.iter().map(|w| key(w)).collect(), heard.iter().map(|w| key(&w.2)).collect());
    let (n, m) = (own.len(), theirs.len());
    let mut costs = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..=n).rev() {
        for j in (0..=m).rev() {
            costs[i][j] = match (i == n, j == m) {
                (true, _) => m - j,
                (_, true) => n - i,
                _ => (costs[i + 1][j + 1] + usize::from(own[i] != theirs[j])).min(costs[i + 1][j] + 1).min(costs[i][j + 1] + 1),
            };
        }
    }
    let (mut i, mut j, mut same) = (0, 0, 0);
    let mut times: Vec<Option<(f64, f64)>> = vec![None; n];
    while i < n && j < m {
        if costs[i][j] == costs[i + 1][j + 1] + usize::from(own[i] != theirs[j]) {
            same += usize::from(own[i] == theirs[j]);
            times[i] = Some((heard[j].0, heard[j].1));
            (i, j) = (i + 1, j + 1);
        } else if costs[i][j] == costs[i + 1][j] + 1 {
            i += 1;
        } else {
            j += 1;
        }
    }
    if n == 0 || same * 10 < n * 6 {
        return None;
    }
    // Words that were not heard share the time between their neighbours.
    let mut all: Vec<Word> = Vec::new();
    let mut i = 0;
    while i < n {
        if let Some((start, end)) = times[i] {
            all.push((start, end, words[i].into()));
            i += 1;
            continue;
        }
        let next = (i..n).find(|k| times[*k].is_some()).unwrap_or(n);
        let from = all.last().map_or(0.0, |last| last.1);
        let to = times.get(next).copied().flatten().map_or_else(|| heard.last().map_or(from, |last| last.1), |time| time.0).max(from);
        let step = (to - from) / (next - i) as f64;
        all.extend((i..next).enumerate().map(|(k, w)| (from + step * k as f64, from + step * (k + 1) as f64, words[w].into())));
        i = next;
    }
    Some(all)
}

/// The voice of a scene in the script with its path: the value itself, or its variant for a language.
pub fn voice<'a>(p: &'a Project, scene: &str, language: &str) -> Result<(String, &'a Value)> {
    let own = find(&p.script["scenes"], scene).with_context(|| format!("there is no scene \"{scene}\""))?;
    let voice = own.get("voice").with_context(|| format!("the scene \"{scene}\" has no voice"))?;
    let path = format!("script/scenes/{scene}/voice");
    if voice["src"].is_string() {
        return Ok((path, voice));
    }
    let variant = voice.as_object().and_then(|all| [language, "*"].into_iter().find_map(|key| Some((key, all.get(key)?))));
    let (key, voice) =
        variant.filter(|(_, voice)| voice["src"].is_string()).with_context(|| format!("the voice of \"{scene}\" has no audio yet"))?;
    Ok((format!("{path}/{key}"), voice))
}

#[cfg(test)]
mod tests {
    use super::super::pace::Pace;
    use super::*;

    #[test]
    fn it_is_slow_on_the_beat_and_ends_where_it_would() {
        let beats: Vec<f64> = (0..20).map(|n| 0.3 + f64::from(n) * 0.6).collect();
        let points = velocity(5.0, (2.0, 8.0), 6.0, false, &beats, 0.4).unwrap();
        let speed: Speed = serde_json::from_value(points).unwrap();
        assert!(speed.faults().is_empty());
        let pace = Pace::new(&speed, 5.0);
        assert!((pace.file_at(6.0) - 11.0).abs() < 0.02, "{}", pace.file_at(6.0));
        let rate = |t: f64| (pace.file_at(t + 0.005) - pace.file_at(t - 0.005)) / 0.01;
        for beat in beats.iter().filter(|beat| (2.1..7.9).contains(*beat)) {
            assert!((rate(beat - 2.0) - 0.4).abs() < 0.03, "{beat}: {}", rate(beat - 2.0));
        }
        assert!(rate(1.0) > 1.3, "{}", rate(1.0));
        assert!(velocity(0.0, (0.0, 1.0), 1.0, false, &[], 0.5).is_err());
        // Four times as fast is too much to be slow on every beat.
        assert!(velocity(5.0, (2.0, 8.0), 24.0, false, &beats, 0.4).is_err());
        assert!(velocity(5.0, (2.0, 8.0), 24.0, true, &beats, 0.4).is_ok());
    }
}
