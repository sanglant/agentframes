//! What a program that shows the same film again and again keeps in memory: fonts, pictures and frames of videos. An export
//! reads every frame once and needs none of the frames.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::{Duration, SystemTime};

use anyhow::{anyhow, Context, Result};
use std::io::Read;

/// Size and time of change: another file under the same name has others.
type Stamp = (u64, SystemTime);

fn stamp(path: &Path) -> Option<Stamp> {
    std::fs::metadata(path).and_then(|data| Ok((data.len(), data.modified()?))).ok()
}

/// Values made from files, until a file changes or the oldest ones have to go.
pub struct Kept<T> {
    known: LazyLock<Mutex<HashMap<(PathBuf, String), Entry<T>>>>,
    most: usize,
}

struct Entry<T> {
    stamp: Stamp,
    value: T,
    bytes: usize,
    used: u64,
}

impl<T: Clone> Kept<T> {
    pub const fn new(most: usize) -> Self {
        Kept { known: LazyLock::new(Mutex::default), most }
    }

    /// `how` tells apart what is made from one file, and `make` also returns how many bytes the value takes.
    pub fn get(&self, path: &Path, how: &str, make: impl FnOnce() -> Result<(T, usize)>) -> Result<T> {
        let Some(stamp) = stamp(path) else { return Ok(make()?.0) };
        let key = (path.to_path_buf(), how.to_string());
        let next = |known: &HashMap<_, Entry<T>>| known.values().map(|entry| entry.used).max().unwrap_or(0) + 1;
        {
            let mut known = self.known.lock().unwrap();
            let used = next(&known);
            if let Some(entry) = known.get_mut(&key).filter(|entry| entry.stamp == stamp) {
                entry.used = used;
                return Ok(entry.value.clone());
            }
        }
        let (value, bytes) = make()?;
        let mut known = self.known.lock().unwrap();
        let used = next(&known);
        known.insert(key, Entry { stamp, value: value.clone(), bytes, used });
        while known.values().map(|entry| entry.bytes).sum::<usize>() > self.most && known.len() > 1 {
            let Some(oldest) = known.iter().min_by_key(|(_, entry)| entry.used).map(|(key, _)| key.clone()) else { break };
            known.remove(&oldest);
        }
        Ok(value)
    }
}

/// Bytes that the frames of all videos may take together, and one run of frames read ahead.
const FRAMES: usize = 512 << 20;
const AHEAD: usize = 120 << 20;
/// How long a program that is far enough ahead waits for more to be wanted, before it is stopped. On Windows nobody can move or
/// replace the video as long.
const REST: Duration = Duration::from_millis(if cfg!(windows) { 1000 } else { 5000 });
/// Frames read before the wanted one when somebody goes backwards.
const BACK: usize = 20;

/// A video as a program turns it into raw frames.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Reel {
    path: PathBuf,
    stamp: Option<Stamp>,
    how: String,
}

/// The program that reads frames `next..end` at the moment.
struct Reader {
    number: u64,
    next: usize,
    end: usize,
}

#[derive(Default)]
struct Frames {
    kept: HashMap<(Reel, usize), (Arc<Vec<u8>>, u64)>,
    bytes: usize,
    readers: HashMap<Reel, Reader>,
    /// Why the last reader of a video stopped early, and before which frame.
    failed: HashMap<Reel, (usize, String)>,
    asked: HashMap<Reel, usize>,
    clock: u64,
}

static LIVE: LazyLock<(Mutex<Frames>, Condvar)> = LazyLock::new(Default::default);

/// Frame `n` of a video as `size` raw bytes. `open` starts a program that writes the frames from a given one on. The frames after
/// it are read ahead, so that the next ones are there when they are asked for.
pub fn frame<O>(path: &Path, how: &str, n: usize, size: usize, open: O) -> Result<Arc<Vec<u8>>>
where
    O: Fn(usize) -> Result<(Child, ChildStdout)> + Send + Clone + 'static,
{
    let reel = Reel { path: path.to_path_buf(), stamp: stamp(path), how: how.into() };
    let ahead = (AHEAD / size.max(1)).clamp(2, 45);
    let (live, told) = &*LIVE;
    let mut all = live.lock().unwrap();
    all.clock += 1;
    let clock = all.clock;
    all.failed.remove(&reel);
    let before = all.asked.insert(reel.clone(), n);
    // Somebody who plays the film asks for one frame after the other, and the same program goes on.
    if let Some(reader) = all.readers.get_mut(&reel).filter(|reader| (reader.next..=reader.end).contains(&n) || n < reader.next) {
        if n + ahead > reader.end && n + ahead >= reader.next {
            reader.end = n + ahead;
            told.notify_all();
        }
    }
    loop {
        if let Some((frame, used)) = all.kept.get_mut(&(reel.clone(), n)) {
            *used = clock;
            return Ok(frame.clone());
        }
        if let Some((_, why)) = all.failed.get(&reel).filter(|(at, _)| *at <= n) {
            return Err(anyhow!("{why}"));
        }
        if !all.readers.get(&reel).is_some_and(|reader| (reader.next..reader.end).contains(&n)) {
            let is_back = before.is_some_and(|before| before > n && before - n < 2 * BACK);
            let from = if is_back { n.saturating_sub(BACK) } else { n };
            // Another reader may have taken the place of one that had begun here.
            let from = (from..n).find(|at| !all.kept.contains_key(&(reel.clone(), *at))).unwrap_or(n);
            let reader = Reader { number: clock, next: from, end: n + ahead };
            all.readers.insert(reel.clone(), reader);
            // Starting a program takes long on Windows, and others want frames meanwhile that are there already.
            let (reel, open) = (reel.clone(), open.clone());
            std::thread::spawn(move || match open(from) {
                Ok((child, pipe)) => read(&reel, clock, child, pipe, size),
                Err(e) => {
                    let mut all = LIVE.0.lock().unwrap();
                    if all.readers.get(&reel).is_some_and(|reader| reader.number == clock) {
                        all.readers.remove(&reel);
                        all.failed.insert(reel, (from, format!("{e:#}")));
                    }
                    LIVE.1.notify_all();
                }
            });
        }
        all = told.wait(all).unwrap();
    }
}

/// Keeps the frames of one reader until it is done or another one took its place.
fn read(reel: &Reel, number: u64, mut child: Child, mut pipe: ChildStdout, size: usize) {
    let (live, told) = &*LIVE;
    loop {
        let mut pixels = vec![0; size];
        let done = pipe.read_exact(&mut pixels).context("a video ended before the scene");
        let mut all = live.lock().unwrap();
        let Some(reader) = all.readers.get_mut(reel).filter(|reader| reader.number == number) else { break };
        let at = reader.next;
        reader.next += 1;
        let is_last = done.is_err();
        match done {
            Ok(()) => {
                all.clock += 1;
                let clock = all.clock;
                if all.kept.insert((reel.clone(), at), (Arc::new(pixels), clock)).is_none() {
                    all.bytes += size;
                }
                all.thin(at, reel);
            }
            Err(e) => {
                all.failed.insert(reel.clone(), (at, format!("{e:#}")));
            }
        }
        if is_last {
            all.readers.remove(reel);
        }
        told.notify_all();
        if is_last {
            break;
        }
        let is_ahead = |all: &mut Frames| all.readers.get(reel).is_some_and(|reader| reader.number == number && reader.next >= reader.end);
        let (mut all, rest) = told.wait_timeout_while(all, REST, is_ahead).unwrap();
        if rest.timed_out() {
            all.readers.retain(|_, reader| reader.number != number);
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

impl Frames {
    /// The frames that nobody asked for the longest go first, but never the one that just came.
    fn thin(&mut self, at: usize, reel: &Reel) {
        while self.bytes > FRAMES {
            let others = self.kept.iter().filter(|((other, n), _)| *n != at || other != reel);
            let Some(oldest) = others.min_by_key(|(_, (_, used))| *used).map(|(key, _)| key.clone()) else { return };
            self.bytes -= self.kept.remove(&oldest).map_or(0, |(frame, _)| frame.len());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    /// Whoever waits for a frame that never comes would hang without a word.
    #[test]
    fn everyone_hears_that_a_program_cannot_start() {
        let path = std::env::temp_dir().join(format!("af-no-video-{}", std::process::id()));
        // Asked again, it is tried again and fails again.
        for time in 0..2 {
            let (told, hears) = channel();
            for n in 0..4 {
                let (told, path) = (told.clone(), path.clone());
                std::thread::spawn(move || {
                    let open = |_| {
                        // So that the others wait by then.
                        std::thread::sleep(Duration::from_millis(100));
                        Err(anyhow!("no such program"))
                    };
                    let _ = told.send(frame(&path, "", n, 16, open).map(|_| ()).map_err(|e| format!("{e:#}")));
                });
            }
            for _ in 0..4 {
                let answer = hears.recv_timeout(Duration::from_secs(20)).unwrap_or_else(|_| panic!("somebody still waits, time {time}"));
                assert_eq!(answer, Err("no such program".into()));
            }
        }
    }
}
