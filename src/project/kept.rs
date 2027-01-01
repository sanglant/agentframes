//! What is worked out from a whole project and asked for again and again between two changes: the editor wants the timeline, the
//! boxes, the findings and a picture after every one of them, and for a film of hours each took a good part of a second to lay out.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use serde_json::Value;

use super::Project;

/// Size and time of change, or nothing for a name that is no file.
pub(super) type Stamp = Option<(u64, SystemTime)>;

pub(super) fn stamp(path: &Path) -> Stamp {
    let data = std::fs::metadata(path).ok().filter(std::fs::Metadata::is_file)?;
    Some((data.len(), data.modified().ok()?))
}

pub(super) fn is_same(stamps: &[(PathBuf, Stamp)]) -> bool {
    stamps.iter().all(|(path, old)| stamp(path) == *old)
}

/// Two numbers that differ for contents that differ, much quicker than writing them down. Not for anything that is kept in a file.
pub(super) fn mark(before: [u64; 2], value: &Value) -> [u64; 2] {
    fn add(to: &mut [u64; 2], n: u64) {
        for (lane, by) in to.iter_mut().zip([0x9e37_79b9_7f4a_7c15, 0xd6e8_feb8_6659_fd93u64]) {
            let wide = u128::from((*lane ^ n).wrapping_add(by)) * u128::from(by | 1);
            *lane = lane.rotate_left(23) ^ (wide as u64) ^ ((wide >> 64) as u64);
        }
    }
    fn text(to: &mut [u64; 2], text: &str) {
        add(to, text.len() as u64);
        for part in text.as_bytes().chunks(8) {
            let mut eight = [0; 8];
            eight[..part.len()].copy_from_slice(part);
            add(to, u64::from_le_bytes(eight));
        }
    }
    fn walk(to: &mut [u64; 2], value: &Value) {
        match value {
            Value::Null => add(to, 1),
            Value::Bool(is_on) => add(to, 2 + u64::from(*is_on)),
            // A number keeps how it was written: 1 and 1.0 are two texts.
            Value::Number(n) => match (n.as_u64(), n.as_i64(), n.as_f64()) {
                (Some(n), ..) => [4, n].into_iter().for_each(|n| add(to, n)),
                (_, Some(n), _) => [5, n as u64].into_iter().for_each(|n| add(to, n)),
                (.., n) => [6, n.unwrap_or_default().to_bits()].into_iter().for_each(|n| add(to, n)),
            },
            Value::String(own) => {
                add(to, 7);
                text(to, own);
            }
            Value::Array(items) => {
                [8, items.len() as u64].into_iter().for_each(|n| add(to, n));
                items.iter().for_each(|item| walk(to, item));
            }
            Value::Object(entries) => {
                [9, entries.len() as u64].into_iter().for_each(|n| add(to, n));
                for (key, value) in entries {
                    text(to, key);
                    walk(to, value);
                }
            }
        }
    }
    let mut mark = before;
    walk(&mut mark, value);
    mark
}

/// The last few answers to one question about projects.
pub(super) struct Last<T> {
    all: Mutex<Vec<Arc<Answer<T>>>>,
    most: usize,
}

struct Answer<T> {
    dir: PathBuf,
    key: String,
    /// The files that it was made from, as they were.
    stamps: Vec<(PathBuf, Stamp)>,
    value: Arc<T>,
}

impl<T> Last<T> {
    pub(super) const fn new(most: usize) -> Self {
        Last { all: Mutex::new(Vec::new()), most }
    }

    /// The answer for a project whose content gives `key`, made now unless it is known. `make` also tells from which files it was
    /// made, or `None` if it should be made again the next time.
    pub(super) fn get(&self, p: &Project, key: String, make: impl FnOnce() -> (T, Option<Vec<(PathBuf, Stamp)>>)) -> Arc<T> {
        // Held meanwhile, so that several who ask at once do not each do the work.
        let mut all = self.all.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(i) = all.iter().position(|known| known.key == key && known.dir == p.dir) {
            let known = all.remove(i);
            if is_same(&known.stamps) {
                all.push(known.clone());
                return known.value.clone();
            }
        }
        let (value, stamps) = make();
        let value = Arc::new(value);
        if let Some(stamps) = stamps {
            if all.len() >= self.most {
                all.remove(0);
            }
            all.push(Arc::new(Answer { dir: p.dir.clone(), key, stamps, value: value.clone() }));
        }
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_difference_has_its_mark() {
        let all = [
            json!(null),
            json!(0),
            json!(false),
            json!(""),
            json!([]),
            json!({}),
            json!(1),
            json!(1.0),
            json!(-1),
            json!("1"),
            json!([1]),
            json!([[], 1]),
            json!([[1]]),
            json!({ "a": 1 }),
            json!({ "a": "1" }),
            json!({ "a": 1, "b": 2 }),
            json!({ "b": 2, "a": 1 }),
            json!(["ab", "c"]),
            json!(["a", "bc"]),
            json!("abcdefgh"),
            json!("abcdefgh\0"),
            json!(["abcdefgh"]),
            json!({ "a": { "b": 1 } }),
        ];
        let marks: std::collections::HashSet<[u64; 2]> = all.iter().map(|value| mark([1, 2], value)).collect();
        assert_eq!(marks.len(), all.len());
        assert_eq!(mark([1, 2], &all[13]), mark([1, 2], &all[13].clone()));
    }

    #[test]
    fn it_is_made_once_until_a_file_changes() {
        static KEPT: Last<usize> = Last::new(2);
        let dir = std::env::temp_dir().join(format!("af-kept-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.txt");
        std::fs::write(&file, "one").unwrap();
        let p = Project { dir: dir.clone(), script: json!({}), template: json!({}) };
        let mut made = 0;
        let mut ask = |key: &str, keeps: bool| {
            *KEPT.get(&p, key.into(), || {
                made += 1;
                (made, keeps.then(|| vec![(file.clone(), stamp(&file))]))
            })
        };
        assert_eq!([ask("a", true), ask("a", true), ask("b", true), ask("a", true)], [1, 1, 2, 1]);
        // The third one takes the place of the one that was not wanted for the longest.
        assert_eq!([ask("c", true), ask("a", true), ask("b", true)], [3, 1, 4]);
        assert_eq!([ask("d", false), ask("d", false)], [5, 6]);
        std::fs::write(&file, "longer").unwrap();
        assert_eq!(ask("b", true), 7);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
