//! Recordings drawn by code, with marks whose place and number are read again in the frames and samples of a finished film.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use agentframes::project::check::{Finding, Severity};
use agentframes::project::film::{self, Export};
use agentframes::project::{compile, review, sound, variant, Project};
use agentframes::video;
use serde_json::{json, Value};

use super::{ffmpeg, TempDir};

pub type Rgb = [u8; 3];

pub const GREY: Rgb = [110, 110, 110];
pub const RED: Rgb = [220, 30, 30];
pub const GREEN: Rgb = [30, 200, 30];
pub const BLUE: Rgb = [30, 30, 220];
pub const YELLOW: Rgb = [230, 220, 20];
pub const MAGENTA: Rgb = [220, 30, 220];

pub const RATE: usize = 48000;

/// Blocks at the top of a numbered recording, and how high they are.
pub const BITS: usize = 8;
pub const BAND: usize = 24;

pub struct Picture {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
}

impl Picture {
    pub fn plain(w: usize, h: usize, color: Rgb) -> Picture {
        Picture { w, h, rgb: color.repeat(w * h) }
    }

    /// Spots of grey by which movement can be seen, always the same.
    pub fn textured(w: usize, h: usize) -> Picture {
        let light = |i: usize| {
            let (x, y) = ((i % w) as f64, (i / w) as f64);
            let waves = (x * 0.31 + y * 0.12).sin() + (x * 0.09 - y * 0.23).sin() + (x * 0.05 + y * 0.41).cos();
            (110.0 + 14.0 * waves).round() as u8
        };
        Picture { w, h, rgb: (0..w * h).flat_map(|i| [light(i); 3]).collect() }
    }

    pub fn read(file: &Path, (w, h): (usize, usize)) -> Picture {
        let raw = ffmpeg(&["-i", file.to_str().unwrap(), "-frames:v", "1", "-pix_fmt", "rgb24", "-f", "rawvideo", "-"]);
        assert_eq!(raw.len(), w * h * 3);
        Picture { w, h, rgb: raw }
    }

    pub fn save(&self, file: &Path) {
        let size = format!("{}x{}", self.w, self.h);
        let args = ["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", &size, "-i", "-"];
        let mut child = Command::new("ffmpeg").args(args).arg(file).stdin(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(&self.rgb).unwrap();
        assert!(child.wait().unwrap().success());
    }

    pub fn disc(mut self, (x, y): (f64, f64), radius: f64, color: Rgb) -> Picture {
        for i in 0..self.w * self.h {
            let far = ((i % self.w) as f64 + 0.5 - x).hypot((i / self.w) as f64 + 0.5 - y);
            let share = (radius + 0.5 - far).clamp(0.0, 1.0);
            for (own, new) in self.rgb[i * 3..i * 3 + 3].iter_mut().zip(color) {
                *own = (f64::from(*own) * (1.0 - share) + f64::from(new) * share).round() as u8;
            }
        }
        self
    }

    pub fn boxed(mut self, [x, y, w, h]: [usize; 4], color: Rgb) -> Picture {
        for row in y..y + h {
            for column in x..x + w {
                let i = (row * self.w + column) * 3;
                self.rgb[i..i + 3].copy_from_slice(&color);
            }
        }
        self
    }

    /// Writes a number into the blocks at the top. From one number to the next only one block changes.
    pub fn numbered(self, number: usize) -> Picture {
        let wide = self.w / BITS;
        (0..BITS).fold(self, |picture, bit| {
            let is_on = (number ^ (number >> 1)) >> bit & 1 == 1;
            picture.boxed([bit * wide, 0, wide, BAND], if is_on { [255; 3] } else { [0; 3] })
        })
    }

    pub fn pixel(&self, x: usize, y: usize) -> Rgb {
        let i = (y * self.w + x) * 3;
        [self.rgb[i], self.rgb[i + 1], self.rgb[i + 2]]
    }

    /// The rows from one to another.
    pub fn rows(&self, from: usize, to: usize) -> Picture {
        Picture { w: self.w, h: to - from, rgb: self.rgb[from * self.w * 3..to * self.w * 3].to_vec() }
    }

    /// How light each block at the top is, from 0 to 1.
    pub fn blocks(&self) -> [f64; BITS] {
        let wide = self.w / BITS;
        std::array::from_fn(|bit| {
            let points = (BAND / 3..BAND * 2 / 3).flat_map(|y| (wide / 4..wide * 3 / 4).map(move |x| (bit * wide + x, y)));
            let light: Vec<f64> = points.map(|(x, y)| f64::from(self.pixel(x, y)[1]) / 255.0).collect();
            light.iter().sum::<f64>() / light.len() as f64
        })
    }

    /// The number in the blocks at the top.
    #[track_caller]
    pub fn number(&self) -> usize {
        let blocks = self.blocks();
        assert!(blocks.iter().all(|light| !(0.1..0.9).contains(light)), "no whole number: {blocks:?}");
        let code = (0..BITS).filter(|bit| blocks[*bit] > 0.5).map(|bit| 1 << bit).sum::<usize>();
        (0..BITS).fold(0, |number, shift| number ^ (code >> shift))
    }

    /// The middle of all that has a colour, and how many pixels it has.
    pub fn found(&self, color: Rgb) -> Option<(f64, f64, f64)> {
        let (mut sum, mut x, mut y) = (0.0, 0.0, 0.0);
        for (i, p) in self.rgb.chunks_exact(3).enumerate() {
            let off = (0..3).map(|c| (f64::from(p[c]) - f64::from(color[c])).powi(2)).sum::<f64>().sqrt();
            let share = (2.0 - off / 50.0).clamp(0.0, 1.0);
            (sum, x, y) = (sum + share, x + share * (i % self.w) as f64, y + share * (i / self.w) as f64);
        }
        (sum > 12.0).then(|| (x / sum + 0.5, y / sum + 0.5, sum))
    }

    #[track_caller]
    pub fn mark(&self, color: Rgb) -> (f64, f64) {
        let (x, y, _) = self.found(color).unwrap_or_else(|| panic!("the mark {color:?} is not in the picture"));
        (x, y)
    }

    /// PSNR in dB.
    pub fn likeness(&self, other: &Picture) -> f64 {
        assert_eq!((self.w, self.h), (other.w, other.h));
        let sum: f64 = self.rgb.iter().zip(&other.rgb).map(|(a, b)| (f64::from(*a) - f64::from(*b)).powi(2)).sum();
        10.0 * (65025.0 / (sum / self.rgb.len() as f64 + 1e-9)).log10()
    }
}

/// Two places are the same, up to this many pixels.
#[track_caller]
pub fn near(got: (f64, f64), wanted: (f64, f64), most: f64, what: &str) {
    let off = (got.0 - wanted.0).hypot(got.1 - wanted.1);
    assert!(off < most, "{what}: {:.2}, {:.2} instead of {:.2}, {:.2}", got.0, got.1, wanted.0, wanted.1);
}

/// Films pictures at 30 frames a second, with a sound if there is one, written as ffmpeg makes it: `sine=440`.
pub fn record(file: &Path, count: usize, sound: Option<&str>, picture: impl Fn(usize) -> Picture) {
    let first = picture(0);
    let size = format!("{}x{}", first.w, first.h);
    let mut c = Command::new("ffmpeg");
    c.args(["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", &size, "-r", "30", "-i", "-"]);
    if let Some(sound) = sound {
        c.args(["-f", "lavfi", "-i", sound, "-c:a", "aac", "-b:a", "192k", "-t", &(count as f64 / 30.0).to_string()]);
    }
    c.args(["-vf", "scale=out_color_matrix=bt709:flags=accurate_rnd+full_chroma_int,format=yuv420p", "-c:v", "libx264"]);
    c.args(["-preset", "veryfast", "-crf", "10", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"]);
    let mut child = c.arg(file).stdin(Stdio::piped()).spawn().unwrap();
    let mut pipe = child.stdin.take().unwrap();
    (0..count).for_each(|n| pipe.write_all(&picture(n).rgb).unwrap());
    drop(pipe);
    assert!(child.wait().unwrap().success());
}

/// A project with one format. `more` goes into the script.
pub fn project(dir: &TempDir, (w, h): (usize, usize), elements: Value, more: Value) -> Project {
    let mut script = json!({ "fps": 30, "languages": ["en"], "outputs": ["en-main"], "formats": [{ "name": "main", "w": w, "h": h }] });
    script.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    let template = json!({ "tokens": {}, "layouts": { "main": { "formats": ["main"], "elements": elements } } });
    Project { dir: dir.path().into(), script, template }
}

/// A finding as its code, its path and whether it is only a warning.
pub fn told(found: &[Finding]) -> Vec<(&'static str, String, bool)> {
    found.iter().map(|one| (one.code, one.path.clone(), one.severity == Severity::Warning)).collect()
}

pub fn check(p: &Project) -> Vec<Finding> {
    review::check(p, &variant::outputs(&p.script).unwrap())
}

fn size(p: &Project) -> (usize, usize) {
    let format = &p.script["formats"][0];
    (format["w"].as_u64().unwrap() as usize, format["h"].as_u64().unwrap() as usize)
}

/// The frames of the finished film, and what was found on the way.
pub fn export(p: &Project) -> (Vec<Picture>, Vec<Finding>) {
    let output = variant::outputs(&p.script).unwrap().remove(0);
    let (w, h) = size(p);
    let out = p.dir.join("out.mp4");
    let how = Export { encoder: "lossless".into(), ..Default::default() };
    let (_, found) = film::export(p, &output, &out, &how, &|_| ()).unwrap();
    // The colours lie where the engine puts them, whatever this ffmpeg takes a file for.
    let filter = format!("scale=flags=neighbor+accurate_rnd+full_chroma_int{},format=rgb24", video::middle("in", "yuv420p"));
    let raw = ffmpeg(&["-i", out.to_str().unwrap(), "-vf", &filter, "-f", "rawvideo", "-"]);
    (raw.chunks_exact(w * h * 3).map(|rgb| Picture { w, h, rgb: rgb.to_vec() }).collect(), found)
}

/// The picture that the editor shows at a second.
pub fn quick(p: &Project, time: f64) -> Picture {
    let output = variant::outputs(&p.script).unwrap().remove(0);
    let (w, h) = size(p);
    let file = p.dir.join("quick.jpg");
    std::fs::write(&file, film::quick(p, &output, time, w, None, false).unwrap()).unwrap();
    Picture::read(&file, (w, h))
}

/// The left side of the finished sound, and what was found on the way.
pub fn heard(p: &Project) -> (Vec<f32>, Vec<Finding>) {
    let output = &variant::outputs(&p.script).unwrap()[0];
    let (compiled, mut found) = compile::compile(p, output);
    let compiled = compiled.unwrap();
    let (file, more) = sound::mix(p, &p.typed(output).unwrap().0, &compiled).unwrap();
    found.extend(more);
    (samples(&p.dir.join(file.expect("a film with sound"))), found)
}

/// The left side of a file.
pub fn samples(file: &Path) -> Vec<f32> {
    let raw = ffmpeg(&["-i", file.to_str().unwrap(), "-ar", "48000", "-af", "pan=mono|c0=c0", "-f", "f32le", "-"]);
    raw.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect()
}

/// How loud a tone is between two seconds, as the height of its wave.
pub fn tone(sound: &[f32], hertz: f64, from: f64, to: f64) -> f64 {
    let part = &sound[(from * RATE as f64) as usize..((to * RATE as f64) as usize).min(sound.len())];
    let (mut a, mut b, mut all) = (0.0, 0.0, 0.0);
    for (n, sample) in part.iter().enumerate() {
        let turn = n as f64 / RATE as f64 * hertz * std::f64::consts::TAU;
        // A soft window keeps other tones out.
        let weight = 1.0 - (n as f64 / part.len() as f64 * std::f64::consts::TAU).cos();
        (a, b, all) = (a + f64::from(*sample) * weight * turn.cos(), b + f64::from(*sample) * weight * turn.sin(), all + weight);
    }
    2.0 * a.hypot(b) / all
}
