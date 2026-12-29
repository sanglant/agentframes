//! Writes a changed value into the text of its file, so that everything that did not change stays as someone wrote it.

use std::ops::Range;

use serde_json::Value;

use super::path::item_id;
use super::same;
use super::variant::Names;

/// The text of a value in the file, by position.
struct Node {
    at: Range<usize>,
    inner: Inner,
}

enum Inner {
    Plain,
    /// Every key with where its text is.
    Object(Vec<(String, Range<usize>, Node)>),
    Array(Vec<Node>),
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

/// Reads text that serde_json has accepted already.
impl Reader<'_> {
    fn peek(&mut self) -> u8 {
        let bytes = self.text.as_bytes();
        while bytes.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
        bytes.get(self.at).copied().unwrap_or_default()
    }

    /// Moves past this character if it is next.
    fn skip(&mut self, c: u8) -> bool {
        let is_next = self.peek() == c;
        self.at += usize::from(is_next);
        is_next
    }

    fn string(&mut self) -> Range<usize> {
        let (start, bytes) = (self.at, self.text.as_bytes());
        self.at += 1;
        while bytes.get(self.at).is_some_and(|c| *c != b'"') {
            self.at += if bytes[self.at] == b'\\' { 2 } else { 1 };
        }
        self.at += 1;
        start..self.at
    }

    fn node(&mut self) -> Option<Node> {
        let first = self.peek();
        let start = self.at;
        let inner = match first {
            b'{' => {
                self.at += 1;
                let mut entries = Vec::new();
                while !self.skip(b'}') {
                    self.skip(b',');
                    if self.peek() != b'"' {
                        return None;
                    }
                    let key = self.string();
                    self.skip(b':');
                    entries.push((serde_json::from_str(self.text.get(key.clone())?).ok()?, key, self.node()?));
                }
                Inner::Object(entries)
            }
            b'[' => {
                self.at += 1;
                let mut items = Vec::new();
                while !self.skip(b']') {
                    self.skip(b',');
                    items.push(self.node()?);
                }
                Inner::Array(items)
            }
            b'"' => {
                self.string();
                Inner::Plain
            }
            _ => {
                let rest = &self.text[start..];
                self.at += rest.find([',', ']', '}', ' ', '\t', '\r', '\n']).unwrap_or(rest.len());
                Inner::Plain
            }
        };
        (self.at > start).then_some(Node { at: start..self.at, inner })
    }
}

/// `old` is what the text says. `None` if the text cannot be followed.
pub fn patch(text: &str, old: &Value, new: &Value, names: &Names) -> Option<String> {
    let node = Reader { text, at: 0 }.node()?;
    let written = Writer { text, names }.write(&node, old, new, &Space::default())?;
    Some(format!("{}{written}{}", &text[..node.at.start], &text[node.at.end..]))
}

struct Writer<'a> {
    text: &'a str,
    names: &'a Names,
}

/// One entry of the new text: white space before it, then its text.
struct Part {
    /// Its position in the old text, if it was there.
    old: Option<usize>,
    text: String,
}

impl Writer<'_> {
    /// `around` is the container of the value.
    fn write(&self, node: &Node, old: &Value, new: &Value, around: &Space) -> Option<String> {
        if same(old, new) {
            return Some(self.text[node.at.clone()].to_string());
        }
        match (&node.inner, old, new) {
            (Inner::Object(entries), Value::Object(old), Value::Object(new)) if !entries.is_empty() => {
                let space = self.space(node, entries.iter().map(|(_, key, node)| key.start..node.at.end).collect());
                let mut parts = Vec::new();
                for (i, (key, value)) in new.iter().enumerate() {
                    let found = entries.iter().position(|(k, ..)| k == key);
                    // A key in the place of one that is gone was renamed.
                    let renamed = || entries.get(i).filter(|(k, ..)| old.len() == new.len() && !new.contains_key(k)).map(|_| i);
                    let text = match found.or_else(renamed) {
                        Some(at) => {
                            let (old_key, place, inner) = &entries[at];
                            let name =
                                if old_key == key { self.text[place.clone()].to_string() } else { Value::from(key.as_str()).to_string() };
                            let colon = &self.text[place.end..inner.at.start];
                            format!("{name}{colon}{}", self.write(inner, old.get(old_key)?, value, &space)?)
                        }
                        None => format!("{}: {}", Value::from(key.as_str()), space.fresh(value)),
                    };
                    parts.push(Part { old: found.or_else(renamed), text });
                }
                Some(space.join(parts, '{', '}'))
            }
            (Inner::Array(items), Value::Array(old), Value::Array(new)) if !items.is_empty() && items.len() == old.len() => {
                let space = self.space(node, items.iter().map(|item| item.at.clone()).collect());
                let origins = self.origins(old, new);
                let mut parts = Vec::new();
                for (value, origin) in new.iter().zip(origins) {
                    let text = match origin {
                        Some(at) => self.write(&items[at], &old[at], value, &space)?,
                        None => space.fresh(value),
                    };
                    parts.push(Part { old: origin, text });
                }
                Some(space.join(parts, '[', ']'))
            }
            _ => Some(around.fresh(new)),
        }
    }

    /// Which old item each new one is: by id, then by content, then by position.
    fn origins(&self, old: &[Value], new: &[Value]) -> Vec<Option<usize>> {
        let mut free: Vec<bool> = vec![true; old.len()];
        let mut origins = vec![None; new.len()];
        let by_id = |a: &Value, b: &Value| item_id(a, self.names).is_some_and(|id| item_id(b, self.names) == Some(id));
        for alike in [&by_id as &dyn Fn(&Value, &Value) -> bool, &same] {
            for (i, value) in new.iter().enumerate() {
                if origins[i].is_none() {
                    origins[i] = (0..old.len()).find(|at| free[*at] && alike(&old[*at], value));
                    origins[i].into_iter().for_each(|at: usize| free[at] = false);
                }
            }
        }
        if old.len() == new.len() {
            (0..new.len()).filter(|i| free[*i] && origins[*i].is_none()).collect::<Vec<_>>().into_iter().for_each(|i| origins[i] = Some(i));
        }
        origins
    }

    fn space(&self, node: &Node, entries: Vec<Range<usize>>) -> Space {
        let mut before = Vec::new();
        let mut end = node.at.start + 1;
        for entry in &entries {
            before.push(self.text[end..entry.start].to_string());
            end = entry.end;
        }
        let last = self.text[end..node.at.end - 1].to_string();
        let line = before.iter().rev().find_map(|gap| gap.rfind('\n').map(|at| gap[at..].to_string()));
        let indent = line.as_ref().map(|line| line[1..].to_string()).unwrap_or_default();
        Space { before, last, line, indent }
    }
}

/// The white space of a container. The default is that of a file with a line for everything.
struct Space {
    /// In front of each old entry, from the end of the one before it, so with the comma.
    before: Vec<String>,
    /// In front of the closing bracket.
    last: String,
    /// A line break with the indent, if entries have lines of their own.
    line: Option<String>,
    indent: String,
}

impl Default for Space {
    fn default() -> Self {
        Space { before: Vec::new(), last: String::new(), line: Some("\n".into()), indent: String::new() }
    }
}

impl Space {
    fn fresh(&self, value: &Value) -> String {
        match self.line {
            Some(_) => pretty(value, &self.indent),
            None => value.to_string(),
        }
    }

    fn join(&self, parts: Vec<Part>, open: char, close: char) -> String {
        if parts.is_empty() {
            return format!("{open}{close}");
        }
        let own = |old: usize| self.before[old].split_once(',').map_or("", |(_, space)| space);
        let usual = self.line.clone().unwrap_or_else(|| if self.before.len() > 1 { own(1).to_string() } else { " ".into() });
        let mut text = format!("{open}{}", self.before[0]);
        for (i, part) in parts.iter().enumerate() {
            match part.old {
                _ if i == 0 => {}
                Some(old) if old > 0 && parts[i - 1].old == Some(old - 1) => text.push_str(&self.before[old]),
                Some(old) if old > 0 => text.extend([",", own(old)]),
                _ => text.extend([",", &usual]),
            }
            text.push_str(&part.text);
        }
        format!("{text}{}{close}", self.last)
    }
}

fn pretty(value: &Value, indent: &str) -> String {
    format!("{value:#}").replace('\n', &format!("\n{indent}"))
}
