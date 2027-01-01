//! What is done to a sound beside its volume: which sides it uses, its tone, how even and how wide it is, and the room around it.
//! Everything goes on from one part of a sound to the next, and every filter is a loop over both sides at once.

use serde::{Deserialize, Deserializer, Serialize};

use super::level::RATE;
use super::read::Loose;

const TAU: f64 = std::f64::consts::TAU;
/// The frames in which filters forget what was before them.
pub(super) const SETTLES: usize = RATE;
/// Below this a wide sound stays in the middle, or the small speakers of a phone would lose it.
const DEEP: f64 = 120.0;
/// Seconds in which the level is followed up and down, and how much louder than its usual level a sound may be before it is held.
const ATTACK: f64 = 0.010;
const RELEASE: f64 = 0.150;
/// Seconds after which the longest room is silent.
const LONGEST: f64 = 2.5;

/// Changes of a sound. What is not given is taken from the film's `sound`, or left as it is in the file.
#[derive(Serialize, Clone, Copy, Default, PartialEq)]
pub struct Treat {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tone: Option<Tone>,
    /// -1 to 1, from the left to the right.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pan: Option<f64>,
    /// 0 is the same on both sides, 1 as it was recorded, 2 is the widest.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channels: Option<Channels>,
    /// 0 to 1: how much quieter loud parts get, and louder the others.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compress: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room: Option<Room>,
    /// dB by which the tones of speech go down in music while someone speaks, on top of what `under` does to all of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub under_tone: Option<f64>,
    /// 0 to 1: how much of it is heard from behind by somebody with six speakers. Stereo knows nothing of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub behind: Option<f64>,
}

/// Goes into the names of mixed blocks, so what does not change them has to stay out, or everybody's sound would be mixed again.
impl std::fmt::Debug for Treat {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let mut told = f.debug_struct("Treat");
        told.field("tone", &self.tone).field("pan", &self.pan).field("width", &self.width).field("channels", &self.channels);
        told.field("compress", &self.compress).field("room", &self.room).field("under_tone", &self.under_tone);
        if let Some(behind) = self.behind {
            told.field("behind", &behind);
        }
        told.finish()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
#[derive(Default)]
pub struct TreatParts {
    tone: Option<Tone>,
    pan: Option<f64>,
    width: Option<f64>,
    channels: Option<Channels>,
    compress: Option<f64>,
    room: Option<Room>,
    under_tone: Option<f64>,
    behind: Option<f64>,
}

impl<'de> Loose<'de> for Treat {
    const EXPECTS: &'static str =
        "an object with any of \"tone\", \"pan\", \"width\", \"channels\", \"compress\", \"room\", \"under_tone\" and \"behind\"";

    fn object<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let TreatParts { tone, pan, width, channels, compress, room, under_tone, behind } = TreatParts::deserialize(d)?;
        for (name, value, least, most) in [
            ("pan", pan, -1.0, 1.0),
            ("width", width, 0.0, 2.0),
            ("compress", compress, 0.0, 1.0),
            ("under_tone", under_tone, -24.0, 0.0),
            ("behind", behind, 0.0, 1.0),
        ] {
            if value.is_some_and(|value| !(least..=most).contains(&value)) {
                return Err(serde::de::Error::custom(format!("`{name}` goes from {least} to {most}")));
            }
        }
        Ok(Treat { tone, pan, width, channels, compress, room, under_tone, behind })
    }
}

impl Treat {
    /// With what it does not say taken from another one.
    pub fn or(self, other: Treat) -> Treat {
        Treat {
            tone: self.tone.or(other.tone),
            pan: self.pan.or(other.pan),
            width: self.width.or(other.width),
            channels: self.channels.or(other.channels),
            compress: self.compress.or(other.compress),
            room: self.room.or(other.room),
            under_tone: self.under_tone.or(other.under_tone),
            behind: self.behind.or(other.behind),
        }
    }

    /// Without what changes nothing, and without what the mixer does itself: `None` if nothing is left.
    pub(super) fn own(self) -> Option<Treat> {
        let own = Treat {
            tone: self.tone.filter(|tone| *tone != Tone::default()),
            pan: self.pan.filter(|pan| *pan != 0.0),
            width: self.width.filter(|width| *width != 1.0),
            channels: self.channels.filter(|channels| *channels != Channels::Stereo),
            compress: self.compress.filter(|compress| *compress > 0.0),
            room: None,
            under_tone: None,
            behind: None,
        };
        (own != Treat::default()).then_some(own)
    }

    pub(super) fn room(self) -> Option<Room> {
        self.room.filter(|room| room.amount > 0.0)
    }
}

/// Which sides of a file are heard.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Channels {
    Stereo,
    /// Only the left side, on both: for a microphone that was on one side.
    Left,
    Right,
    Swap,
    Mono,
}

/// A light equalizer, in dB. What lies below `low_cut` and above `high_cut`, in Hz, goes.
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Tone {
    pub low: f64,
    pub mid: f64,
    pub presence: f64,
    pub high: f64,
    /// 0 to 1: overtones of the bass, by which one hears it on speakers that are too small for it.
    pub body: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub low_cut: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub high_cut: Option<f64>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct ToneParts {
    low: f64,
    mid: f64,
    presence: f64,
    high: f64,
    body: f64,
    low_cut: Option<f64>,
    high_cut: Option<f64>,
}

const fn tone([low, mid, presence, high]: [f64; 4], body: f64, low_cut: Option<f64>, high_cut: Option<f64>) -> Tone {
    Tone { low, mid, presence, high, body, low_cut, high_cut }
}

/// Tones by name. `none` takes the film's tone away from one sound.
pub const TONES: [(&str, Tone, &str); 6] = [
    ("none", tone([0.0; 4], 0.0, None, None), "as it is"),
    ("clear-voice", tone([-1.0, -2.0, 4.0, 2.5], 0.0, Some(80.0), None), "speech that is easy to understand, without rumble"),
    ("warm", tone([2.0, 0.0, -1.5, -2.0], 0.4, Some(30.0), None), "fuller and softer"),
    ("deep", tone([2.0, -1.0, 0.0, 1.0], 0.7, Some(28.0), None), "more bass, also on a phone"),
    ("bright", tone([-1.0, 0.0, 2.0, 4.0], 0.0, None, None), "more air and detail"),
    ("phone", tone([0.0, 4.0, 0.0, 0.0], 0.0, Some(350.0), Some(3200.0)), "as through a telephone"),
];

impl<'de> Loose<'de> for Tone {
    const EXPECTS: &'static str =
        "\"none\", \"clear-voice\", \"warm\", \"deep\", \"bright\", \"phone\" or {\"low\", \"mid\", \"presence\", \"high\", \"body\", \"low_cut\", \"high_cut\"}";

    fn text(s: &str) -> Option<Self> {
        TONES.iter().find(|(name, ..)| *name == s).map(|(_, tone, _)| *tone)
    }

    fn object<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let ToneParts { low, mid, presence, high, body, low_cut, high_cut } = ToneParts::deserialize(d)?;
        let is_fine = [low, mid, presence, high].iter().all(|db| (-12.0..=12.0).contains(db));
        let is_cut = |cut: Option<f64>, least: f64, most: f64| cut.is_none_or(|hz| (least..=most).contains(&hz));
        if !is_fine || !(0.0..=1.0).contains(&body) || !is_cut(low_cut, 10.0, 1000.0) || !is_cut(high_cut, 1000.0, 20_000.0) {
            let limits = "low, mid, presence and high go from -12 to 12 dB, body from 0 to 1, low_cut from 10 to 1000 Hz and high_cut from 1000 to 20000 Hz";
            return Err(serde::de::Error::custom(limits));
        }
        Ok(Tone { low, mid, presence, high, body, low_cut, high_cut })
    }
}

/// How large the room is in which a sound seems to be, and how much of it is heard, both 0 to 1.
#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub size: f64,
    pub amount: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomParts {
    #[serde(default = "RoomParts::usual")]
    size: f64,
    amount: f64,
}

impl RoomParts {
    fn usual() -> f64 {
        0.4
    }
}

impl<'de> Loose<'de> for Room {
    const EXPECTS: &'static str = "how much of it is heard from 0 to 1, or {\"size\": 0 to 1, \"amount\": 0 to 1}";

    fn number(n: f64) -> Option<Self> {
        (0.0..=1.0).contains(&n).then_some(Room { size: RoomParts::usual(), amount: n })
    }

    fn object<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let RoomParts { size, amount } = RoomParts::deserialize(d)?;
        if ![size, amount].iter().all(|share| (0.0..=1.0).contains(share)) {
            return Err(serde::de::Error::custom("`size` and `amount` go from 0 to 1"));
        }
        Ok(Room { size, amount })
    }
}

/// Two poles and two zeros for both sides, after the cookbook of Robert Bristow-Johnson.
#[derive(Clone, Copy)]
struct Filter {
    b: [f64; 3],
    a: [f64; 2],
    past: [[f64; 2]; 2],
}

enum Kind {
    LowShelf(f64),
    HighShelf(f64),
    Bell(f64),
    LowCut,
    HighCut,
    /// Only what lies around, as loud as it is in the middle.
    Band,
}

impl Filter {
    fn new(kind: Kind, hz: f64, q: f64) -> Filter {
        let w = TAU * hz.min(0.45 * RATE as f64) / RATE as f64;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * q);
        let (b, a) = match kind {
            Kind::Bell(db) => {
                let a = 10f64.powf(db / 40.0);
                ([1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a], [1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a])
            }
            Kind::LowShelf(db) | Kind::HighShelf(db) => {
                let (a, s) = (10f64.powf(db / 40.0), if matches!(kind, Kind::LowShelf(_)) { 1.0 } else { -1.0 });
                let (root, more, less) = (2.0 * a.sqrt() * alpha, a + 1.0, a - 1.0);
                (
                    [a * (more - s * less * cos + root), s * 2.0 * a * (less - s * more * cos), a * (more - s * less * cos - root)],
                    [more + s * less * cos + root, s * -2.0 * (less + s * more * cos), more + s * less * cos - root],
                )
            }
            Kind::LowCut => ([(1.0 + cos) / 2.0, -1.0 - cos, (1.0 + cos) / 2.0], [1.0 + alpha, -2.0 * cos, 1.0 - alpha]),
            Kind::HighCut => ([(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0], [1.0 + alpha, -2.0 * cos, 1.0 - alpha]),
            Kind::Band => ([alpha, 0.0, -alpha], [1.0 + alpha, -2.0 * cos, 1.0 - alpha]),
        };
        Filter { b: b.map(|n| n / a[0]), a: [a[1] / a[0], a[2] / a[0]], past: [[0.0; 2]; 2] }
    }

    #[inline(always)]
    fn next(&mut self, x: [f64; 2]) -> [f64; 2] {
        let mut y = [0.0; 2];
        for side in 0..2 {
            y[side] = self.b[0] * x[side] + self.past[0][side];
            self.past[0][side] = self.b[1] * x[side] - self.a[0] * y[side] + self.past[1][side];
            self.past[1][side] = self.b[2] * x[side] - self.a[1] * y[side];
        }
        y
    }
}

const FLAT: f64 = std::f64::consts::FRAC_1_SQRT_2;

fn filters(tone: Tone) -> Vec<Filter> {
    let cuts = [(Kind::LowCut, tone.low_cut), (Kind::HighCut, tone.high_cut)];
    let bands = [
        (Kind::LowShelf(tone.low), tone.low, 120.0),
        (Kind::Bell(tone.mid), tone.mid, 1000.0),
        (Kind::Bell(tone.presence), tone.presence, 3500.0),
    ];
    let cuts = cuts.into_iter().filter_map(|(kind, hz)| Some(Filter::new(kind, hz?, FLAT)));
    let bands = bands.into_iter().filter(|(_, db, _)| *db != 0.0).map(|(kind, _, hz)| Filter::new(kind, hz, FLAT));
    let high = (tone.high != 0.0).then(|| Filter::new(Kind::HighShelf(tone.high), 8000.0, FLAT));
    cuts.chain(bands).chain(high).collect()
}

/// Makes overtones of the deep tones. A small speaker gives none of a tone of 60 Hz, but from 120, 180 and 240 Hz the ear makes up the
/// one that is missing.
struct Body {
    amount: f64,
    deep: [Filter; 2],
    heard: [Filter; 3],
    level: f64,
    up: f64,
    down: f64,
}

/// At their loudest the overtones lie about 6 dB below the bass that they stand for.
const LOUD: f64 = 5.5;

impl Body {
    fn new(amount: f64) -> Body {
        let share = |seconds: f64| 1.0 - (-1.0 / (seconds * RATE as f64)).exp();
        let deep = [Filter::new(Kind::HighCut, 130.0, FLAT); 2];
        let heard =
            [Filter::new(Kind::LowCut, 160.0, FLAT), Filter::new(Kind::LowCut, 160.0, FLAT), Filter::new(Kind::HighCut, 1100.0, FLAT)];
        Body { amount: amount * LOUD, deep, heard, level: 0.0, up: share(0.003), down: share(0.060) }
    }

    #[inline(always)]
    fn next(&mut self, x: [f64; 2]) -> [f64; 2] {
        // The bass is in the middle, and so is what is made of it.
        let mut low = [(x[0] + x[1]) / 2.0; 2];
        for filter in &mut self.deep {
            low = filter.next(low);
        }
        let high = low[0].abs();
        self.level += (high - self.level) * if high > self.level { self.up } else { self.down };
        // Measured by its own level, a quiet bass gets the same overtones as a loud one.
        let share = (low[0] / (self.level + 1e-6)).clamp(-1.5, 1.5);
        let bent = (share * 2.5).clamp(-1.0, 1.0) + 0.6 * share * share;
        let mut made = [bent * self.level; 2];
        for filter in &mut self.heard {
            made = filter.next(made);
        }
        x.map(|x| x + made[0] * self.amount)
    }
}

/// Holds what is louder than a threshold, so that loud and quiet come closer.
struct Press {
    threshold: f64,
    /// By how much less it rises above the threshold than it did.
    less: f64,
    level: f64,
    up: f64,
    down: f64,
    /// The gain now, what is added to it with each frame, and the frames until it is worked out again.
    gain: f64,
    step: f64,
    left: usize,
}

/// Frames for which a gain goes straight on: far shorter than it takes to follow a sound.
const STRAIGHT: usize = 24;

impl Press {
    /// `loudness` is how loud the sound is as a whole, in LUFS. The threshold follows it, so the same number does the same to each sound.
    fn new(amount: f64, loudness: f64) -> Press {
        let share = |seconds: f64| 1.0 - (-1.0 / (seconds * RATE as f64)).exp();
        let (threshold, less) = (loudness + 3.0 - 9.0 * amount, 1.0 - 1.0 / (1.0 + 4.0 * amount));
        Press { threshold, less, level: 0.0, up: share(ATTACK), down: share(RELEASE), gain: 1.0, step: 0.0, left: 0 }
    }

    fn wanted(&self) -> f64 {
        let over = 10.0 * (self.level + 1e-12).log10() + 3.0 - self.threshold;
        // The corner is round over 6 dB.
        let over = if over <= -3.0 {
            return 1.0;
        } else if over < 3.0 {
            (over + 3.0).powi(2) / 12.0
        } else {
            over
        };
        10f64.powf(-over * self.less / 20.0)
    }

    #[inline(always)]
    fn next(&mut self, x: [f64; 2]) -> [f64; 2] {
        // Both sides together, or a sound on one side would pull the picture over.
        let power = (x[0] * x[0] + x[1] * x[1]) / 2.0;
        self.level += (power - self.level) * if power > self.level { self.up } else { self.down };
        if self.left == 0 {
            (self.left, self.step) = (STRAIGHT, (self.wanted() - self.gain) / STRAIGHT as f64);
        }
        self.left -= 1;
        self.gain += self.step;
        [x[0] * self.gain, x[1] * self.gain]
    }
}

/// Everything that one sound goes through, in order.
pub(super) struct Chain {
    channels: Channels,
    filters: Vec<Filter>,
    body: Option<Body>,
    press: Option<Press>,
    pan: [f64; 2],
    width: f64,
    deep: Option<Filter>,
    gain: f64,
}

impl Chain {
    /// `loudness` is that of the sound after its tone, and `gain` what brings it back to that after it was pressed, in dB.
    pub(super) fn new(treat: Treat, loudness: f64, gain: f64) -> Chain {
        let (pan, width) = (treat.pan.unwrap_or(0.0), treat.width.unwrap_or(1.0));
        Chain {
            channels: treat.channels.unwrap_or(Channels::Stereo),
            filters: filters(treat.tone.unwrap_or_default()),
            body: treat.tone.map(|tone| tone.body).filter(|body| *body > 0.0).map(Body::new),
            press: treat.compress.filter(|amount| *amount > 0.0).map(|amount| Press::new(amount, loudness)),
            pan: [(1.0 - pan).sqrt(), (1.0 + pan).sqrt()],
            width,
            deep: (width > 1.0).then(|| Filter::new(Kind::LowCut, DEEP, FLAT)),
            gain: 10f64.powf(gain / 20.0),
        }
    }

    pub(super) fn run(&mut self, sound: &mut [f32]) {
        self.run_with(sound, []);
    }

    /// What is in `others` is a part of the sound and goes along: it gets the same tone and is held by the same gain, but makes no
    /// overtones of its own. Sides and channels are left to the sound.
    pub(super) fn run_with<const N: usize>(&mut self, sound: &mut [f32], mut others: [&mut [f32]; N]) {
        let mut filters = [(); N].map(|()| self.filters.clone());
        for (n, frame) in sound.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let [left, right] = frame.map(f64::from);
            let mut x = match self.channels {
                Channels::Stereo => [left, right],
                Channels::Left => [left; 2],
                Channels::Right => [right; 2],
                Channels::Swap => [right, left],
                Channels::Mono => [(left + right) / 2.0; 2],
            };
            for filter in &mut self.filters {
                x = filter.next(x);
            }
            if let Some(body) = &mut self.body {
                x = body.next(x);
            }
            if let Some(press) = &mut self.press {
                x = press.next(x);
            }
            if self.width != 1.0 {
                let (middle, side) = ((x[0] + x[1]) / 2.0, (x[0] - x[1]) / 2.0);
                let more = side * (self.width - 1.0);
                let more = self.deep.as_mut().map_or(more, |deep| deep.next([more; 2])[0]);
                x = [middle + side + more, middle - side - more];
            }
            *frame = [x[0] * self.pan[0] * self.gain, x[1] * self.pan[1] * self.gain].map(|s| s as f32);
            for (other, filters) in others.iter_mut().zip(&mut filters) {
                let frame = &mut other.as_chunks_mut::<2>().0[n];
                let gain = self.gain * self.press.as_ref().map_or(1.0, |press| press.gain);
                *frame = filters.iter_mut().fold(frame.map(f64::from), |x, filter| filter.next(x)).map(|s| (s * gain) as f32);
            }
        }
    }
}

/// The tones in which speech is understood go down by as many dB as `levels` says, and come back; all others stay.
pub(super) fn clear_for_speech(sound: &mut [f32], levels: &[f32]) {
    let mut band = Filter::new(Kind::Band, 2000.0, 0.6);
    for (frame, level) in sound.as_chunks_mut::<2>().0.iter_mut().zip(levels) {
        let speech = band.next(frame.map(f64::from));
        for side in 0..2 {
            frame[side] += (speech[side] * f64::from(*level - 1.0)) as f32;
        }
    }
}

// ---------- A room

/// Frames of the eight ways a sound takes around the smallest room, and of those that spread it. No two have a common beat.
const WAYS: [usize; 8] = [1123, 1301, 1481, 1609, 1777, 1933, 2089, 2251];
const SPREADS: [usize; 4] = [241, 347, 557, 709];

impl Room {
    fn seconds(self) -> f64 {
        0.25 + (LONGEST - 0.25) * self.size
    }

    /// Frames for which it is heard after the sound has ended.
    pub(super) fn tail(self) -> usize {
        (self.seconds() * 1.1 * RATE as f64) as usize
    }

    /// The room alone, for a sound that begins with the first of these frames.
    pub(super) fn around(self, sound: &[f32]) -> Vec<f32> {
        let large = 0.6 + 0.8 * self.size;
        let ways = WAYS.map(|frames| (frames as f64 * large) as usize);
        // What goes around once is so much quieter that the last of it is 60 dB down after all the seconds.
        let back = ways.map(|frames| 10f64.powf(-3.0 * frames as f64 / (self.seconds() * RATE as f64)));
        // Walls take the high tones first. In a large room more of them.
        let dull = 0.25 + 0.3 * self.size;
        let mut lines = ways.map(|frames| vec![0.0f64; frames]);
        let mut spreads =
            SPREADS.map(|frames| (frames as f64 * large) as usize).map(|frames| [vec![0.0f64; frames], vec![0.0f64; frames + 23]]);
        let (mut soft, mut at) = ([0.0f64; 8], [0usize; 8]);
        let mut thin = Filter::new(Kind::LowCut, 180.0, FLAT);
        let mut out = Vec::with_capacity(sound.len());
        for (n, frame) in sound.as_chunks::<2>().0.iter().enumerate() {
            // A deep tone in a room only booms.
            let mut x = thin.next(frame.map(f64::from));
            for both in &mut spreads {
                for (line, x) in both.iter_mut().zip(&mut x) {
                    let i = n % line.len();
                    let old = line[i];
                    let new = *x + old * 0.6;
                    line[i] = new;
                    *x = old - new * 0.6;
                }
            }
            let mut all = [0.0; 8];
            for i in 0..8 {
                let new = lines[i][at[i]];
                soft[i] += (new - soft[i]) * (1.0 - dull);
                all[i] = soft[i] * back[i];
            }
            let sum = all.iter().sum::<f64>() / 4.0;
            for i in 0..8 {
                // Each way goes on into all others, and none is lost: a mirror of Householder.
                lines[i][at[i]] = all[i] - sum + x[i % 2];
                at[i] = if at[i] + 1 == lines[i].len() { 0 } else { at[i] + 1 };
            }
            let side = |from: usize| (0..4).map(|i| all[from + 2 * i] * if i % 2 == 0 { 1.0 } else { -1.0 }).sum::<f64>();
            out.extend([side(0), side(1)].map(|s| (s * 0.5 * self.amount) as f32));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone_of(hz: f64, seconds: f64, loud: f64) -> Vec<f32> {
        (0..(seconds * RATE as f64) as usize).flat_map(|n| [(loud * (TAU * hz * n as f64 / RATE as f64).sin()) as f32; 2]).collect()
    }

    fn level(sound: &[f32], side: usize) -> f64 {
        let all: Vec<f64> = sound.iter().skip(side).step_by(2).map(|s| f64::from(*s).powi(2)).collect();
        10.0 * (all.iter().sum::<f64>() / all.len() as f64 + 1e-15).log10()
    }

    /// By how many dB a treatment changes a tone that lasts.
    fn change(treat: Treat, hz: f64) -> f64 {
        let before = tone_of(hz, 1.5, 0.1);
        let mut after = before.clone();
        Chain::new(treat, -20.0, 0.0).run(&mut after);
        level(&after[RATE..], 0) - level(&before[RATE..], 0)
    }

    fn with(tone: Tone) -> Treat {
        Treat { tone: Some(tone), ..Treat::default() }
    }

    #[test]
    fn each_band_moves_its_own_tones() {
        let only = |low, mid, presence, high| with(Tone { low, mid, presence, high, ..Tone::default() });
        for (treat, hz, db) in [
            (only(6.0, 0.0, 0.0, 0.0), 30.0, 6.0),
            (only(6.0, 0.0, 0.0, 0.0), 3000.0, 0.0),
            (only(0.0, -9.0, 0.0, 0.0), 1000.0, -9.0),
            (only(0.0, -9.0, 0.0, 0.0), 40.0, 0.0),
            (only(0.0, 0.0, 4.0, 0.0), 3500.0, 4.0),
            (only(0.0, 0.0, 0.0, 5.0), 17000.0, 5.0),
            (only(0.0, 0.0, 0.0, 5.0), 200.0, 0.0),
        ] {
            let got = change(treat, hz);
            assert!((got - db).abs() < 0.5, "{hz} Hz: {got} instead of {db} dB");
        }
        let cut = with(Tone { low_cut: Some(100.0), high_cut: Some(4000.0), ..Tone::default() });
        assert!(change(cut, 25.0) < -20.0 && change(cut, 15000.0) < -18.0 && change(cut, 700.0).abs() < 0.3);
    }

    #[test]
    fn a_small_speaker_lets_one_hear_the_bass() {
        let of = |body: f64, loud: f64| {
            let mut sound = tone_of(60.0, 2.0, loud);
            Chain::new(with(Tone { body, ..Tone::default() }), -20.0, 0.0).run(&mut sound);
            // What a speaker of a phone leaves.
            let mut small = [Filter::new(Kind::LowCut, 200.0, FLAT), Filter::new(Kind::LowCut, 200.0, FLAT)];
            sound
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .for_each(|frame| *frame = small.iter_mut().fold(frame.map(f64::from), |x, filter| filter.next(x)).map(|s| s as f32));
            level(&sound[RATE..], 0)
        };
        for loud in [0.3, 0.03] {
            assert!(of(0.7, loud) > of(0.0, loud) + 18.0, "{} instead of {} dB", of(0.7, loud), of(0.0, loud));
        }
        assert!((of(0.7, 0.3) - of(0.7, 0.03) - 20.0).abs() < 1.0);
        // High tones get nothing.
        assert!(change(with(Tone { body: 1.0, ..Tone::default() }), 3000.0).abs() < 0.1);
    }

    #[test]
    fn nothing_to_do_changes_no_sample() {
        let none = Treat {
            tone: Some(TONES[0].1),
            pan: Some(0.0),
            width: Some(1.0),
            channels: Some(Channels::Stereo),
            compress: Some(0.0),
            ..Treat::default()
        };
        assert!(none.own().is_none());
        let before = tone_of(333.0, 0.2, 0.4);
        let mut after = before.clone();
        Chain::new(none, -20.0, 0.0).run(&mut after);
        assert_eq!(before, after);
    }

    #[test]
    fn parts_of_any_length_give_the_same() {
        let treat = Treat { compress: Some(0.5), width: Some(1.5), pan: Some(0.3), ..with(TONES[1].1) };
        let mut whole = tone_of(200.0, 0.5, 0.3);
        let mut parts = whole.clone();
        Chain::new(treat, -20.0, 1.0).run(&mut whole);
        let mut chain = Chain::new(treat, -20.0, 1.0);
        parts.chunks_mut(2 * 777).for_each(|part| chain.run(part));
        assert_eq!(whole, parts);
    }

    #[test]
    fn sides_are_chosen_and_moved() {
        let both = [0.5f32, -0.25];
        let run = |treat: Treat| {
            let mut sound = both;
            Chain::new(treat, -20.0, 0.0).run(&mut sound);
            sound
        };
        let of = |channels| run(Treat { channels: Some(channels), ..Treat::default() });
        assert_eq!(
            [of(Channels::Left), of(Channels::Right), of(Channels::Swap), of(Channels::Mono)],
            [[0.5; 2], [-0.25; 2], [-0.25, 0.5], [0.125; 2]]
        );
        assert_eq!(run(Treat { pan: Some(-1.0), ..Treat::default() })[1], 0.0);
        assert_eq!(run(Treat { width: Some(0.0), ..Treat::default() }), [0.125; 2]);
        // As loud as in the middle, and the deep tones of a wide sound stay where they are.
        let panned = Treat { pan: Some(0.6), ..Treat::default() };
        let mut sound = tone_of(500.0, 0.5, 0.2);
        let before = level(&sound, 0);
        Chain::new(panned, -20.0, 0.0).run(&mut sound);
        let power = |side: usize| 10f64.powf(level(&sound, side) / 10.0);
        assert!((10.0 * ((power(0) + power(1)) / 2.0).log10() - before).abs() < 0.01);
        for (hz, more) in [(30.0, 0.0), (2000.0, 6.02)] {
            let mut sound: Vec<f32> = tone_of(hz, 1.5, 0.2).as_chunks::<2>().0.iter().flat_map(|[left, _]| [*left, -left]).collect();
            let before = level(&sound[RATE..], 0);
            Chain::new(Treat { width: Some(2.0), ..Treat::default() }, -20.0, 0.0).run(&mut sound);
            let got = level(&sound[RATE..], 0) - before;
            assert!((got - more).abs() < 0.8, "{hz} Hz: {got} dB more on the sides");
        }
    }

    #[test]
    fn loud_and_quiet_come_closer() {
        let mut sound = [tone_of(400.0, 1.0, 0.5), tone_of(400.0, 1.0, 0.05)].concat();
        let apart = |sound: &[f32]| level(&sound[RATE..2 * RATE], 0) - level(&sound[3 * RATE..], 0);
        let before = apart(&sound);
        Chain::new(Treat { compress: Some(0.6), ..Treat::default() }, -12.0, 0.0).run(&mut sound);
        let after = apart(&sound);
        assert!((before - 20.0).abs() < 0.1 && after < 15.0 && after > 5.0, "{before} dB before, {after} after");
    }

    #[test]
    fn music_keeps_its_bass_under_speech() {
        for (hz, db) in [(60.0, -0.5), (2000.0, -9.0), (14000.0, 0.0)] {
            let before = tone_of(hz, 1.0, 0.2);
            let mut after = before.clone();
            clear_for_speech(&mut after, &vec![10f32.powf(-9.0 / 20.0); RATE]);
            let got = level(&after[RATE..], 0) - level(&before[RATE..], 0);
            assert!((got - db).abs() < 0.6, "{hz} Hz: {got} dB");
        }
        let before = tone_of(2000.0, 0.1, 0.2);
        let mut after = before.clone();
        clear_for_speech(&mut after, &vec![1.0; RATE / 10]);
        assert_eq!(before, after, "nobody speaks");
    }

    #[test]
    fn a_room_fades_and_is_gone_after_its_tail() {
        for size in [0.0, 0.5, 1.0] {
            let room = Room { size, amount: 1.0 };
            let mut click = vec![0.0f32; (room.tail() + RATE / 2) * 2];
            click[..2 * 480].copy_from_slice(&tone_of(700.0, 0.01, 0.8));
            let heard = room.around(&click);
            let part = |from: f64, to: f64| {
                let at = |share: f64| (share * room.tail() as f64) as usize * 2;
                level(&heard[at(from)..at(to)], 0).max(level(&heard[at(from)..at(to)], 1))
            };
            let (early, middle, late) = (part(0.05, 0.2), part(0.4, 0.55), level(&heard[room.tail() * 2..], 0));
            assert!(early > middle + 5.0 && middle > late + 12.0 && late < early - 45.0, "{size}: {early}, {middle}, {late}");
            assert!(heard.iter().all(|s| s.abs() < 1.0));
            // Both sides differ, or it would not be around anybody.
            assert!(heard.as_chunks::<2>().0.iter().any(|[left, right]| (left - right).abs() > 1e-3));
        }
    }
}
