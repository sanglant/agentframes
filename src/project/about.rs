//! The description of a file, in `<file>.md` beside it: what it is, and when to suggest it or not. Everything in it is optional.

use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};
use serde::Serialize;

use super::media::save;
use crate::system;

/// Characters of the free text that a list of files shows. When to use a file is never shortened.
const SHORT: usize = 400;
const LONGEST: usize = 20_000;

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct About {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub use_when: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub not_when: String,
    /// What a sound is to a film: `music` or `effect`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// The second of the sound that belongs on a cut or a word.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hit: Option<f64>,
    /// How often one film may have it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub most: Option<usize>,
    /// What could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trouble: Option<String>,
}

/// Names and values above a text, between two lines of `---`, and the text. A value may go on in indented lines.
pub(super) fn front(text: &str) -> Result<(Vec<(String, String)>, &str)> {
    let text = system::unmarked(text);
    let Some(rest) = text.strip_prefix("---").filter(|rest| rest.starts_with(['\n', '\r'])) else { return Ok((Vec::new(), text)) };
    let (mut values, mut at) = (Vec::<(String, String)>::new(), 0);
    for line in rest.split_inclusive('\n') {
        at += line.len();
        let line = line.trim_end();
        if line == "---" {
            for (_, value) in &mut values {
                let quoted = ['"', '\''].into_iter().find_map(|sign| value.strip_prefix(sign)?.strip_suffix(sign));
                *value = quoted.map(String::from).unwrap_or_else(|| std::mem::take(value));
            }
            return Ok((values, &rest[at..]));
        }
        match (values.last_mut(), line.split_once(':')) {
            (Some((_, value)), _) if line.starts_with([' ', '\t']) => {
                // `>` and `|` say that the value is in the next lines.
                let before = std::mem::take(value);
                *value = format!("{} {}", before.trim_start_matches(['>', '|']), line.trim()).trim().into();
            }
            (_, Some((name, value))) => values.push((name.trim().to_lowercase(), value.trim().into())),
            _ => ensure!(line.trim().is_empty() || line.starts_with('#'), "\"{}\" is no `name: value`", line.trim()),
        }
    }
    anyhow::bail!("the values at the top have no end: a line with `---` is missing")
}

pub(super) fn read(text: &str) -> About {
    let mut about = About::default();
    let (values, text) = front(text).unwrap_or_else(|e| {
        about.trouble = Some(format!("{e:#}"));
        (Vec::new(), system::unmarked(text))
    });
    for (name, value) in values {
        let is_read = match name.as_str() {
            "role" => ["music", "effect"].contains(&value.as_str()).then(|| about.role = Some(value.clone())),
            "hit" => value.parse().ok().filter(|hit: &f64| (0.0..3600.0).contains(hit)).map(|hit| about.hit = Some(hit)),
            "most" => value.parse().ok().filter(|most| *most > 0).map(|most| about.most = Some(most)),
            _ => Some(()),
        };
        if is_read.is_none() {
            about.trouble = Some(format!("`{name}` cannot be \"{value}\""));
        }
    }
    let mut part = &mut about.text;
    for line in text.lines() {
        let heading = line.trim().strip_prefix('#').map(|rest| rest.trim_start_matches('#').trim().trim_end_matches(':').to_lowercase());
        match heading.as_deref() {
            Some("use when") => part = &mut about.use_when,
            Some("not when") => part = &mut about.not_when,
            _ => {
                part.push_str(line.trim_end());
                part.push('\n');
            }
        }
    }
    for part in [&mut about.text, &mut about.use_when, &mut about.not_when] {
        *part = part.trim().into();
    }
    about
}

impl About {
    /// As a list of files shows it.
    pub(super) fn short(mut self) -> About {
        if self.text.chars().count() > SHORT {
            self.text = self.text.chars().take(SHORT - 1).chain(['…']).collect();
        }
        self
    }
}

/// Where the description of a file lies.
pub(super) fn beside(file: &Path) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(".md");
    name.into()
}

/// The text as it was written, or none.
pub(super) fn text_of(file: &Path) -> Option<String> {
    let beside = beside(file);
    let is_small = std::fs::metadata(&beside).is_ok_and(|data| data.is_file() && data.len() <= 4 * LONGEST as u64);
    let bytes = std::fs::read(&beside).ok().filter(|_| is_small)?;
    Some(system::unmarked(&String::from_utf8_lossy(&bytes)).replace("\r\n", "\n"))
}

pub(super) fn of(file: &Path) -> Option<About> {
    text_of(file).map(|text| read(&text))
}

/// Writes a description, or takes it away with an empty text.
pub(super) fn write(file: &Path, text: &str) -> Result<()> {
    let (beside, text) = (beside(file), text.trim());
    ensure!(text.chars().count() <= LONGEST, "a description has at most {LONGEST} characters");
    if text.is_empty() {
        return match system::remove(&beside) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e).with_context(|| beside.display().to_string()),
            _ => Ok(()),
        };
    }
    if let Some(trouble) = read(text).trouble {
        anyhow::bail!("the description cannot be read: {trouble}");
    }
    save(&beside, &format!("{text}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOOSH: &str =
        "---\nrole: effect\nhit: 0.085\nmost: 1\n---\nShort whoosh, dark.\n\n## Use when\nA card flies in.\n\n## Not when\nSomeone is speaking.\n";

    #[test]
    fn a_description_from_any_system() {
        let wanted = About {
            text: "Short whoosh, dark.".into(),
            use_when: "A card flies in.".into(),
            not_when: "Someone is speaking.".into(),
            role: Some("effect".into()),
            hit: Some(0.085),
            most: Some(1),
            trouble: None,
        };
        assert_eq!(read(WHOOSH), wanted);
        assert_eq!(read(&format!("\u{feff}{}", WHOOSH.replace('\n', "\r\n"))), wanted);
        let plain = About { text: "Only a text.\n\n## More\nof it".into(), ..About::default() };
        assert_eq!(read("Only a text.\n\n## More\nof it\n"), plain);
        assert_eq!(read(""), About::default());
    }

    #[test]
    fn what_cannot_be_read_is_told_and_the_rest_stays() {
        for (text, trouble) in [
            ("---\nrole: effect\nA whoosh.", "no `name: value`"),
            ("---\nrole: effect\n", "no end"),
            ("---\nrole: noise\n---\nA whoosh.", "`role`"),
            ("---\nhit: soon\n---\nA whoosh.", "`hit`"),
            ("---\nmost: 0\n---\nA whoosh.", "`most`"),
        ] {
            assert!(read(text).trouble.is_some_and(|told| told.contains(trouble)), "{text}");
        }
        assert_eq!(read("---\nhit: soon\n---\nA whoosh.").text, "A whoosh.");
    }

    #[test]
    fn values_in_quotes_and_in_several_lines() {
        let (values, text) = front("---\nname: \"yt\"\ndescription: >\n  Plans videos\n  for YouTube.\n# a remark\n---\nDo it.\n").unwrap();
        let value = |name: &str| values.iter().find(|(known, _)| known == name).map(|(_, value)| value.as_str());
        assert_eq!((value("name"), value("description"), text), (Some("yt"), Some("Plans videos for YouTube."), "Do it.\n"));
    }
}
