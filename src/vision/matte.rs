//! Takes the background out of a picture. Two small networks of Google's MediaPipe (Apache 2.0) say how much each pixel belongs to a
//! person or to the thing in a box, and give the same as Google's own files; what follows makes a clean edge of it.
//!
//! - `selfie.bin` (people, 256 x 256 points) and `touch.bin` (any thing, 512 x 512 points) hold nothing but the numbers, as
//!   `pack-mediapipe.py` wrote them: Google's own, in a new order. What is done with them stands in `PEOPLE` and `THINGS`.
//! - The network for people also takes some other things for people, and misses parts of small ones. So `Cutter::people` looks at each
//!   group of people alone, grows the crop where it cuts them, and drops what is uncertain or was not seen before.
//! - The channels of a point lie beside each other in blocks of 16, so that a loop over one block becomes one or two instructions.
//!   Only functions with `#[multiversion(…)]`, and what is inlined into them, are compiled for wide registers.
//! - Every processor adds up in the same order, nothing is multiplied and added in one go (`mul_add`), and nothing comes from the
//!   system, not even `exp`, so all of them get the same bits.
//! - Every picture is judged alone. `calmed` is what joins it to the one before.

use multiversion::multiversion;

const LANES: usize = 16;

/// So many inputs of a point are added up before the next points follow. Their numbers (16 KB) stay in the fastest memory.
const AT_ONCE: usize = 256;

/// Empty points on both sides of a row, for the widest square of 5 x 5 points.
const MARGIN: usize = 2;

/// A crop leaves so much around the box of a thing, as a part of its longer side.
const AROUND_THING: f32 = 0.25;

/// The same for a person.
const AROUND_PERSON: f32 = 0.12;

/// People this close to the border of their crop, as a part of its sides, go on outside. The crop then grows there by `GROWS` of its
/// longer side, at most `MOST_GROWTHS` times, and only while no more than `LESS_CERTAIN` of the certainty is lost: a larger crop can also
/// bring in a thing that confuses the network.
const AT_BORDER: f32 = 0.02;
const GROWS: f32 = 0.3;
const MOST_GROWTHS: usize = 2;
const LESS_CERTAIN: f32 = 0.05;

/// People who stand apart are looked at a second time, each alone, if that is less than this part of the picture.
const WORTH_A_LOOK: f32 = 0.85;

/// At most so many times, and not for parts with fewer points than this.
const MOST_LOOKS: usize = 6;
const WORTH_POINTS: usize = 40;

/// No crop has shorter sides, in pixels.
const LEAST_CROP: f32 = 16.0;

/// The places inside a box that are marked as the thing. One in the middle would miss a thing with a hole or of many colours. Above the
/// middle there is only one, because beside a head there is background, and whatever is marked there becomes a part of the person.
const MARKS: [(f32, f32); 5] = [(0.5, 0.5), (0.5, 0.3), (0.5, 0.7), (0.3, 0.7), (0.7, 0.7)];

/// Marks for a thing that fills its box but was found only in part, such as a motorcycle or a cup on a saucer.
const WIDE_MARKS: [(f32, f32); 5] = [(0.5, 0.5), (0.5, 0.25), (0.75, 0.5), (0.25, 0.5), (0.5, 0.75)];

/// A box that comes this close to the left or the right edge of the picture, as a part of its own width, holds a thing that goes on
/// outside. Its middle is nearer to that edge, so the second marks are too.
const AT_EDGE: f32 = 0.03;

/// What was found fits its box if both share so much of the area that they cover together, and it is whole if so much of it is certain.
/// If not, other marks are tried, and count if the product of both numbers is larger by `BETTER`.
const FITS: f32 = 0.7;
const WHOLE: f32 = 0.9;
const BETTER: f32 = 0.1;

/// Of what the second look at a person sees, the first one must have seen a part. The network knows people better than things, and a
/// thing that it takes for a person seldom looks like one twice. Below the first number nothing stays, from the second on everything.
const SEEN_BEFORE: (f32, f32) = (0.35, 0.5);

/// If so much of what the second look sees is certain, that is enough. Things stay below the first number.
const SURELY_SOMEBODY: (f32, f32) = (0.88, 0.95);

/// Likely points (above 0.5) that touch each other are one part. A part is real if at least `SURE_PART` of its points are certain, and
/// if these are at least `SURE_POINTS`. Below the first number of each pair it is taken away, and between them it fades, so that
/// nothing appears or disappears from one frame to the next. For the same reason the unlikely points around a real part stay up to the
/// first distance of `HAZE` and fade until the second. It is a part of the side of the mask.
const CERTAIN: f32 = 0.9;
const SURE_PART: (f32, f32) = (0.4, 0.55);
const SURE_POINTS: (f32, f32) = (8.0, 40.0);
const HAZE: (f32, f32) = (0.04, 0.1);

#[derive(Clone, Copy, Default)]
#[repr(align(64))]
struct Lanes([f32; LANES]);

/// What happens to a sum.
#[derive(Clone, Copy, PartialEq)]
enum Bend {
    Not,
    /// `max(0)`.
    Up,
    /// Between 0 and 6.
    Six,
    /// `x * (x + 3) / 6` between -3 and 3, 0 before and `x` after it.
    Swish,
}

/// Makes a point `wide` (or not, if it is so already), then looks around inside every channel at every `apart`-th point, weighs the
/// channels by their mean, if `weighed` is not 0, and makes the point `to` channels deep.
#[derive(Clone, Copy)]
struct Block {
    from: usize,
    wide: usize,
    reach: usize,
    apart: usize,
    bend: Bend,
    weighed: usize,
    to: usize,
    is_added: bool,
}

/// What is done, one after the other. The numbers are channels, first those that go in and last those that come out.
#[derive(Clone, Copy)]
enum Step {
    /// A convolution of 3 x 3 points at every second point.
    First(usize, usize, Bend),
    Block(Block),
    /// What is there now is needed again.
    Keep(usize),
    /// A convolution of the channels of a point.
    Point(usize, usize, Bend),
    /// The same with `max(0)`, times what a convolution makes of the mean of all points.
    Gate(usize, usize),
    /// Every point becomes four, and what was kept in a place, with its number of channels, comes beside it. Then `Point`.
    Join(usize, usize, usize, usize),
    /// The same, but what was kept is weighed by the mean of both and added, and a look around follows.
    Attend(usize, usize, usize),
}

const fn block(from: usize, wide: usize, reach: usize, apart: usize, to: usize) -> Step {
    Step::Block(Block { from, wide, reach, apart, bend: Bend::Six, weighed: 0, to, is_added: false })
}

/// The same with the input added to the result.
const fn again(from: usize, wide: usize, reach: usize) -> Step {
    Step::Block(Block { from, wide, reach, apart: 1, bend: Bend::Six, weighed: 0, to: from, is_added: true })
}

const fn weighed(from: usize, wide: usize, reach: usize, apart: usize, bend: Bend, weighed: usize, to: usize) -> Step {
    Step::Block(Block { from, wide, reach, apart, bend, weighed, to, is_added: from == to && apart == 1 })
}

/// The result has four channels: the 2 x 2 points that each point becomes.
const PEOPLE: [Step; 17] = {
    use Bend::*;
    use Step::*;
    [
        First(3, 16, Swish),
        Keep(0),
        weighed(16, 16, 3, 2, Up, 8, 16),
        Keep(1),
        weighed(16, 72, 3, 2, Up, 0, 24),
        weighed(24, 88, 3, 1, Up, 0, 24),
        Keep(2),
        weighed(24, 96, 5, 2, Swish, 24, 32),
        weighed(32, 128, 5, 1, Swish, 32, 32),
        weighed(32, 128, 5, 1, Swish, 32, 32),
        weighed(32, 96, 5, 1, Swish, 24, 32),
        weighed(32, 96, 5, 1, Swish, 24, 32),
        Gate(32, 128),
        Attend(2, 128, 24),
        Attend(1, 24, 16),
        Attend(0, 16, 16),
        Point(16, 4, Not),
    ]
};

/// The result has one channel. In Google's file every point becomes four before the last step; after it that gives the same and is one
/// channel instead of 16.
const THINGS: [Step; 35] = {
    use Bend::*;
    use Step::*;
    [
        First(4, 24, Six),
        block(24, 24, 3, 1, 16),
        Keep(0),
        block(16, 64, 3, 2, 24),
        again(24, 144, 3),
        Keep(1),
        block(24, 144, 5, 2, 40),
        again(40, 240, 5),
        Keep(2),
        block(40, 240, 3, 2, 80),
        again(80, 480, 3),
        again(80, 480, 3),
        block(80, 480, 5, 1, 112),
        again(112, 672, 5),
        again(112, 672, 5),
        Keep(3),
        block(112, 672, 5, 2, 192),
        again(192, 1152, 5),
        again(192, 1152, 5),
        again(192, 1152, 5),
        block(192, 1152, 3, 1, 320),
        Gate(320, 128),
        Join(3, 112, 128, 112),
        Point(112, 112, Up),
        Point(112, 112, Up),
        Join(2, 40, 112, 40),
        Point(40, 40, Up),
        Point(40, 40, Up),
        Join(1, 24, 40, 24),
        Point(24, 24, Up),
        Point(24, 24, Up),
        Join(0, 16, 24, 16),
        Point(16, 16, Up),
        Point(16, 16, Up),
        Point(16, 1, Not),
    ]
};

impl Block {
    /// Only the first block of `THINGS` is not, because its input has the channels already.
    const fn is_widened(&self) -> bool {
        !(self.from == 24 && self.wide == 24)
    }
}

impl Step {
    /// The results and the inputs of every convolution, in the order of the numbers.
    const fn convolutions(self) -> [(usize, usize); 5] {
        const NONE: (usize, usize) = (0, 0);
        match self {
            Step::First(from, to, _) => [(to, 9 * from), NONE, NONE, NONE, NONE],
            Step::Block(b) => [
                if b.is_widened() { (b.wide, b.from) } else { NONE },
                (b.wide, b.reach * b.reach),
                (b.weighed, b.wide),
                (if b.weighed > 0 { b.wide } else { 0 }, b.weighed),
                (b.to, b.wide),
            ],
            Step::Keep(_) => [NONE; 5],
            Step::Point(from, to, _) => [(to, from), NONE, NONE, NONE, NONE],
            Step::Gate(from, to) => [(to, from), (to, from), NONE, NONE, NONE],
            Step::Join(_, kept, from, to) => [(to, kept), (to, from), NONE, NONE, NONE],
            Step::Attend(_, from, to) => [(to, from), (to, to), (to, to), (to, to), (to, 9)],
        }
    }
}

const fn numbers_of(steps: &[Step]) -> usize {
    let (mut all, mut i) = (0, 0);
    while i < steps.len() {
        let (convolutions, mut c) = (steps[i].convolutions(), 0);
        while c < 5 {
            all += convolutions[c].0 * (1 + convolutions[c].1);
            c += 1;
        }
        i += 1;
    }
    all
}

const PEOPLE_BYTES: &[u8] = include_bytes!("selfie.bin");
const THINGS_BYTES: &[u8] = include_bytes!("touch.bin");

const _: () = {
    assert!(PEOPLE_BYTES.len() == 2 * numbers_of(&PEOPLE), "selfie.bin does not fit the steps");
    assert!(THINGS_BYTES.len() == 2 * numbers_of(&THINGS), "touch.bin does not fit the steps");
};

/// A float of 16 bits. The files have no infinities.
fn widened(half: u16) -> f32 {
    let sign = u32::from(half & 0x8000) << 16;
    let size = f32::from_bits(u32::from(half & 0x7fff) << 13) * f32::from_bits((127 + 112) << 23);
    f32::from_bits(size.to_bits() | sign)
}

/// The numbers of all convolutions, each time 16 results beside each other: what is added at the start, then those for each input. The
/// files have no empty places where fewer results are left.
fn unpacked(steps: &[Step], bytes: &[u8]) -> Vec<Lanes> {
    let mut halves = bytes.as_chunks::<2>().0.iter().map(|half| widened(u16::from_le_bytes(*half)));
    let mut numbers = Vec::with_capacity(numbers_of(steps).div_ceil(LANES) * 9 / 8);
    for (results, inputs) in steps.iter().flat_map(|step| step.convolutions()) {
        for start in (0..results).step_by(LANES) {
            for _ in 0..1 + inputs {
                let mut block = Lanes::default();
                block.0[..LANES.min(results - start)].fill_with(|| halves.next().unwrap_or_default());
                numbers.push(block);
            }
        }
    }
    numbers
}

/// Three bytes for each pixel: blue, green, red.
pub struct Picture<'a> {
    pub w: usize,
    pub h: usize,
    pub bgr: &'a [u8],
}

impl Picture<'_> {
    /// It has pixels, and as many bytes as they need.
    fn is_whole(&self) -> bool {
        let bytes = self.w.checked_mul(self.h).and_then(|pixels| pixels.checked_mul(3));
        bytes.is_some_and(|bytes| bytes > 0 && bytes <= self.bgr.len())
    }

    fn row(&self, y: usize) -> &[u8] {
        &self.bgr[y * self.w * 3..][..self.w * 3]
    }
}

/// Points with `deep` blocks of channels each. `points` can be longer than the map.
#[derive(Default)]
struct Map {
    w: usize,
    h: usize,
    deep: usize,
    points: Vec<Lanes>,
}

impl Map {
    fn shape(&mut self, w: usize, h: usize, channels: usize) {
        (self.w, self.h, self.deep) = (w, h, channels.div_ceil(LANES));
        longer(&mut self.points, w * h * self.deep);
    }

    fn row(&self, y: usize) -> &[Lanes] {
        let wide = self.w * self.deep;
        &self.points[y * wide..][..wide]
    }

    fn row_mut(&mut self, y: usize) -> &mut [Lanes] {
        let wide = self.w * self.deep;
        &mut self.points[y * wide..][..wide]
    }

    fn all(&self) -> &[Lanes] {
        &self.points[..self.w * self.h * self.deep]
    }

    fn all_mut(&mut self) -> &mut [Lanes] {
        &mut self.points[..self.w * self.h * self.deep]
    }
}

fn longer<T: Clone + Default>(line: &mut Vec<T>, length: usize) {
    if line.len() < length {
        line.resize(length, T::default());
    }
}

/// Memory that is used again for the next picture.
#[derive(Default)]
struct Room {
    now: Map,
    next: Map,
    kept: [Map; 4],
    rows: Vec<Lanes>,
    line: Vec<Lanes>,
    colors: Vec<f32>,
}

/// Whole pixels of a picture.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Crop {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

impl Crop {
    /// Where left, top, right and bottom in a mask of this crop are in the picture.
    fn place(self, [left, top, right, bottom]: [usize; 4], side: usize) -> Sides {
        let [left, right] = [left, right].map(|x| self.x as f32 + x as f32 / side as f32 * self.w as f32);
        let [top, bottom] = [top, bottom].map(|y| self.y as f32 + y as f32 / side as f32 * self.h as f32);
        [left, top, right, bottom]
    }

    fn touches(self, other: Crop) -> bool {
        let is_near = |a: usize, long: usize, b: usize, long_b: usize| a < b + long_b && b < a + long;
        is_near(self.x, self.w, other.x, other.w) && is_near(self.y, self.h, other.y, other.h)
    }

    /// The smallest one with both in it.
    fn with(self, other: Crop) -> Crop {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        let (right, bottom) = ((self.x + self.w).max(other.x + other.w), (self.y + self.h).max(other.y + other.h));
        Crop { x, y, w: right - x, h: bottom - y }
    }
}

#[derive(Default)]
pub struct Cutter {
    people: Vec<Lanes>,
    /// Read when the first thing is cut: 12 MB, and most films need only people.
    things: Vec<Lanes>,
    room: Room,
}

impl Cutter {
    pub fn new() -> Cutter {
        Cutter { people: unpacked(&PEOPLE, PEOPLE_BYTES), ..Cutter::default() }
    }

    /// How much each pixel belongs to the people in the picture, or to the thing in the box, if one is given (x, y, w, h in pixels),
    /// from 0 to 255, in the size of the picture. A box also works for a person: slower, but with a cleaner and steadier edge.
    /// Nothing comes back for a picture without pixels, or with fewer bytes than it should have.
    pub fn cut(&mut self, picture: &Picture, area: Option<[f32; 4]>) -> Vec<u8> {
        if !picture.is_whole() {
            return vec![];
        }
        match area {
            Some(area) => self.thing(picture, area),
            None => self.people(picture),
        }
    }

    fn people(&mut self, picture: &Picture) -> Vec<u8> {
        let whole = Crop { x: 0, y: 0, w: picture.w, h: picture.h };
        let mut mask = self.look_for_people(picture, whole);
        let mut matte = vec![0; picture.w * picture.h];
        for crop in around_people(&mask, picture) {
            let more = if (crop.w * crop.h) as f32 > WORTH_A_LOOK * (picture.w * picture.h) as f32 {
                without_doubtful(&mut mask, 256);
                laid(&mask, whole, picture)
            } else {
                let mut closer = self.look_for_people(picture, crop);
                let mut sure = certain(&closer);
                without_doubtful(&mut closer, 256);
                let real = ramp(seen_before(&closer, crop, &mask, picture), SEEN_BEFORE).max(ramp(sure, SURELY_SOMEBODY));
                if real == 0.0 {
                    continue;
                }
                let mut crop = crop;
                for _ in 0..MOST_GROWTHS {
                    let Some(larger) = larger(&closer, crop, picture) else { break };
                    let mut more = self.look_for_people(picture, larger);
                    let now = certain(&more);
                    if now < sure - LESS_CERTAIN {
                        break;
                    }
                    without_doubtful(&mut more, 256);
                    (crop, closer, sure) = (larger, more, now);
                }
                closer.iter_mut().for_each(|share| *share *= real);
                laid(&closer, crop, picture)
            };
            matte.iter_mut().zip(more).for_each(|(share, more)| *share = more.max(*share));
        }
        matte
    }

    /// 256 x 256 points.
    fn look_for_people(&mut self, picture: &Picture, crop: Crop) -> Vec<f32> {
        read(picture, crop, 256, 3, &mut self.room.colors);
        let room = &mut self.room;
        run(&PEOPLE, &self.people, 256, room);
        let mut mask = vec![0.0; 256 * 256];
        for (y, rows) in mask.as_chunks_mut::<256>().0.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            for (x, Lanes(point)) in room.now.row(y).iter().enumerate() {
                rows[0][2 * x..][..2].copy_from_slice(&point[..2]);
                rows[1][2 * x..][..2].copy_from_slice(&point[2..4]);
            }
        }
        shares(&mut mask);
        mask
    }

    fn thing(&mut self, picture: &Picture, area: [f32; 4]) -> Vec<u8> {
        let Some(area) = inside_picture(area, picture) else { return vec![0; picture.w * picture.h] };
        if self.things.is_empty() {
            self.things = unpacked(&THINGS, THINGS_BYTES);
        }
        let crop = around_thing(area, picture);
        let fit = |mask: &[f32]| bounds(mask, 512, crop).map_or((0.0, 0.0), |found| (shared(found, area), certain(mask)));
        let mut mask = self.look_for_thing(picture, crop, area, MARKS);
        let (fits, whole) = fit(&mask);
        if fits < FITS || whole < WHOLE {
            let other = self.look_for_thing(picture, crop, area, other_marks(area, picture));
            let (other_fits, other_whole) = fit(&other);
            if other_fits * other_whole > fits * whole + BETTER {
                mask = other;
            }
        }
        without_doubtful(&mut mask, 512);
        laid(&mask, crop, picture)
    }

    /// 512 x 512 points.
    fn look_for_thing(&mut self, picture: &Picture, crop: Crop, area: Sides, marks: [(f32, f32); 5]) -> Vec<f32> {
        read(picture, crop, 512, 4, &mut self.room.colors);
        for (x, y) in marked(marks, area, crop) {
            self.room.colors[(y * 513 + x) * 4 + 3] = 1.0;
        }
        let room = &mut self.room;
        run(&THINGS, &self.things, 512, room);
        grow(&room.now, &mut room.next, &mut room.line);
        let mut mask: Vec<f32> = room.next.all().iter().map(|point| point.0[0]).collect();
        shares(&mut mask);
        mask
    }
}

/// Left, top, right and bottom in pixels.
type Sides = [f32; 4];

/// Where the thing or the people of a square mask are in the picture. Nothing if there are none.
fn bounds(mask: &[f32], side: usize, crop: Crop) -> Option<Sides> {
    let (mut columns, mut rows) = (vec![0; side], vec![0; side]);
    for (row, count) in mask.chunks_exact(side).zip(&mut rows) {
        for (share, column) in row.iter().zip(&mut columns) {
            let is_in = usize::from(*share > 0.5);
            *count += is_in;
            *column += is_in;
        }
    }
    // A few points alone are nobody.
    let range = |counts: &[usize]| Some((counts.iter().position(|n| *n > 1)?, counts.iter().rposition(|n| *n > 1)? + 1));
    let ((left, right), (top, bottom)) = (range(&columns)?, range(&rows)?);
    Some(crop.place([left, top, right, bottom], side))
}

/// How much two boxes share of the area that they cover together, from 0 to 1.
fn shared(a: Sides, b: Sides) -> f32 {
    let area = |[left, top, right, bottom]: Sides| (right - left).max(0.0) * (bottom - top).max(0.0);
    let both = area([a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]);
    both / (area(a) + area(b) - both).max(1e-6)
}

/// From 0 at the first number to 1 at the second.
fn ramp(x: f32, (none, full): (f32, f32)) -> f32 {
    ((x - none) / (full - none)).clamp(0.0, 1.0)
}

/// How much of what is likely in the mask of a crop is so in the mask of the whole picture too, from 0 to 1.
fn seen_before(mask: &[f32], crop: Crop, whole: &[f32], picture: &Picture) -> f32 {
    let (mut all, mut seen) = (0, 0);
    for (at, _) in mask.iter().enumerate().filter(|(_, share)| **share > 0.5) {
        // The middle of a point, as a point of the other mask.
        let place = |at: usize, start: usize, side: usize, all: usize| (start * 512 + (2 * at + 1) * side) * 256 / (all * 512);
        let (x, y) = (place(at % 256, crop.x, crop.w, picture.w), place(at / 256, crop.y, crop.h, picture.h));
        all += 1;
        seen += usize::from(whole[y * 256 + x] > 0.5);
    }
    seen as f32 / all.max(1) as f32
}

/// How much of what is likely is certain, from 0 to 1.
fn certain(mask: &[f32]) -> f32 {
    let count = |least: f32| mask.iter().filter(|share| **share > least).count() as f32;
    count(CERTAIN) / count(0.5).max(1.0)
}

/// Likely points that touch each other.
struct Part {
    points: Vec<usize>,
    /// From 0 to 1.
    real: f32,
}

fn parts(mask: &[f32], side: usize) -> Vec<Part> {
    let mut is_done: Vec<bool> = mask.iter().map(|share| *share <= 0.5).collect();
    let mut parts = vec![];
    for first in 0..mask.len() {
        if is_done[first] {
            continue;
        }
        is_done[first] = true;
        let mut points = vec![first];
        let mut next = 0;
        while let Some(&at) = points.get(next) {
            next += 1;
            let x = at % side;
            let around = [(x > 0, at.wrapping_sub(1)), (x + 1 < side, at + 1), (at >= side, at.wrapping_sub(side)), (true, at + side)];
            for (_, at) in around.into_iter().filter(|(is_inside, at)| *is_inside && *at < mask.len()) {
                if !is_done[at] {
                    is_done[at] = true;
                    points.push(at);
                }
            }
        }
        let certain = points.iter().filter(|at| mask[**at] > CERTAIN).count() as f32;
        let real = ramp(certain, SURE_POINTS) * ramp(certain / points.len() as f32, SURE_PART);
        parts.push(Part { points, real });
    }
    parts
}

impl Part {
    fn bounds(&self, side: usize, crop: Crop) -> Sides {
        let (mut from, mut to) = ((side, side), (0, 0));
        for at in &self.points {
            let (x, y) = (at % side, at / side);
            from = (from.0.min(x), from.1.min(y));
            to = (to.0.max(x + 1), to.1.max(y + 1));
        }
        crop.place([from.0, from.1, to.0, to.1], side)
    }
}

/// Takes away the parts of a mask of which the network is not sure, and the haze that is not near a real part.
fn without_doubtful(mask: &mut [f32], side: usize) {
    let parts = parts(mask, side);
    // How real every point is. Around a part that falls with every step.
    let step = 1.0 / ((HAZE.1 - HAZE.0) * side as f32);
    let mut near = vec![0.0f32; mask.len()];
    let set = |near: &mut [f32], times: f32| {
        parts.iter().for_each(|part| part.points.iter().for_each(|at| near[*at] = part.real * times));
    };
    set(&mut near, HAZE.1 * side as f32 * step);
    fall(&mut near, side, step);
    near.reverse();
    fall(&mut near, side, step);
    near.reverse();
    set(&mut near, 1.0);
    mask.iter_mut().zip(near).for_each(|(share, near)| *share *= near.min(1.0));
}

/// Every number is at least what the ones above it and before it leave after a step.
fn fall(numbers: &mut [f32], side: usize, step: f32) {
    let slanted = step * std::f32::consts::SQRT_2;
    for at in 0..numbers.len() {
        let (x, is_below) = (at % side, at >= side);
        let mut most = numbers[at];
        if x > 0 {
            most = higher(most, numbers[at - 1] - step);
        }
        if is_below {
            most = higher(most, numbers[at - side] - step);
        }
        if is_below && x > 0 {
            most = higher(most, numbers[at - side - 1] - slanted);
        }
        if is_below && x + 1 < side {
            most = higher(most, numbers[at - side + 1] - slanted);
        }
        numbers[at] = most;
    }
}

/// A person with some space around.
fn around_person([left, top, right, bottom]: Sides, picture: &Picture) -> Crop {
    let around = AROUND_PERSON * (right - left).max(bottom - top);
    crop([left - around, top - around, right + around, bottom + around], picture)
}

/// If the people in the mask of a crop reach its border, there is more of them outside, such as a head that the first look missed. Then
/// this is a crop with room for it. The border of the picture does not count.
fn larger(mask: &[f32], now: Crop, picture: &Picture) -> Option<Crop> {
    let [left, top, right, bottom] = bounds(mask, 256, now)?;
    let [from_x, from_y, to_x, to_y] = now.place([0, 0, 256, 256], 256);
    let (across, down) = (now.w as f32 * AT_BORDER, now.h as f32 * AT_BORDER);
    let more = |is_cut: bool| if is_cut { GROWS * now.w.max(now.h) as f32 } else { 0.0 };
    let larger = crop(
        [
            from_x - more(left < from_x + across),
            from_y - more(top < from_y + down),
            to_x + more(right > to_x - across),
            to_y + more(bottom > to_y - down),
        ],
        picture,
    );
    (larger != now).then_some(larger)
}

/// Everybody in a mask of the whole picture with some space around them. Those who are close together get one crop. Nothing if there
/// is nobody.
fn around_people(mask: &[f32], picture: &Picture) -> Vec<Crop> {
    let whole = Crop { x: 0, y: 0, w: picture.w, h: picture.h };
    let Some(all) = bounds(mask, 256, whole) else { return vec![] };
    let mut parts = parts(mask, 256);
    parts.retain(|part| part.points.len() >= WORTH_POINTS);
    // The crops, how many points are in them, and whether one of their parts is real.
    let mut crops: Vec<(Crop, usize, bool)> = vec![];
    for part in &parts {
        let mut new = (around_person(part.bounds(256, whole), picture), part.points.len(), part.real > 0.0);
        // A crop that grew can touch one that it did not touch before.
        while let Some(i) = crops.iter().position(|(crop, ..)| crop.touches(new.0)) {
            let (crop, points, is_real) = crops.swap_remove(i);
            new = (crop.with(new.0), points + new.1, is_real || new.2);
        }
        crops.push(new);
    }
    crops.retain(|(.., is_real)| *is_real);
    crops.sort_by_key(|(_, points, _)| std::cmp::Reverse(*points));
    crops.truncate(MOST_LOOKS);
    if crops.is_empty() {
        // Someone small is often seen without certainty at first.
        return vec![around_person(all, picture)];
    }
    crops.into_iter().map(|(crop, ..)| crop).collect()
}

/// The marks for the second look at a thing.
fn other_marks([left, _, right, _]: Sides, picture: &Picture) -> [(f32, f32); 5] {
    let near = AT_EDGE * (right - left);
    match (left < near, right > picture.w as f32 - near) {
        (true, false) => MARKS.map(|(across, down)| (across / 2.0, down)),
        (false, true) => MARKS.map(|(across, down)| (0.5 + across / 2.0, down)),
        _ => WIDE_MARKS,
    }
}

/// The part of a box (x, y, w, h) that is in the picture. Nothing if there is none.
fn inside_picture([x, y, w, h]: [f32; 4], picture: &Picture) -> Option<Sides> {
    let [wide, high] = [picture.w, picture.h].map(|side| side as f32);
    let (left, right) = (x.max(0.0), (x + w).min(wide));
    let (top, bottom) = (y.max(0.0), (y + h).min(high));
    let is_there = left < right && top < bottom && ![x, y, w, h].iter().any(|x| x.is_nan());
    is_there.then_some([left, top, right, bottom])
}

/// The square around a thing, as far as the picture goes.
fn around_thing([left, top, right, bottom]: Sides, picture: &Picture) -> Crop {
    let half = (right - left).max(bottom - top) * (0.5 + AROUND_THING);
    let (middle, center) = ((left + right) / 2.0, (top + bottom) / 2.0);
    crop([middle - half, center - half, middle + half, center + half], picture)
}

/// Places in a box as points of the input.
fn marked(marks: [(f32, f32); 5], [left, top, right, bottom]: Sides, crop: Crop) -> [(usize, usize); 5] {
    let point = |at: f32, start: usize, side: usize| ((at - start as f32) / side as f32 * 512.0).clamp(0.0, 511.0) as usize;
    marks.map(|(across, down)| {
        let (x, y) = (left + across * (right - left), top + down * (bottom - top));
        (point(x, crop.x, crop.w), point(y, crop.y, crop.h))
    })
}

/// Whole pixels inside the picture, from left, top, right and bottom.
fn crop([left, top, right, bottom]: [f32; 4], picture: &Picture) -> Crop {
    let side = |from: f32, to: f32, all: usize| {
        let more = ((LEAST_CROP - (to - from)) / 2.0).max(0.0);
        let from = ((from - more).max(0.0) as usize).min(all - 1);
        (from, ((to + more).ceil().max(0.0) as usize).clamp(from + 1, all) - from)
    };
    let ((x, w), (y, h)) = (side(left, right, picture.w), side(top, bottom, picture.h));
    Crop { x, y, w, h }
}

/// Which pixels make up each of the new ones, and by how much: a triangle as wide as the step from one to the next, or as two pixels
/// where the result is larger.
struct Taps {
    firsts: Vec<usize>,
    /// So many for each new pixel.
    many: usize,
    parts: Vec<f32>,
}

impl Taps {
    /// `to` new pixels cover `length` old ones from `start` on. There are `all` old ones, and beyond them the last one goes on.
    fn new(all: usize, start: f32, length: f32, to: usize) -> Taps {
        let step = length / to as f32;
        let reach = step.max(1.0);
        let many = ((2.0 * reach) as usize + 2).min(all);
        let (mut firsts, mut parts) = (Vec::with_capacity(to), vec![0.0; to * many]);
        for (i, parts) in parts.chunks_exact_mut(many).enumerate() {
            let middle = start + (i as f32 + 0.5) * step - 0.5;
            let from = (middle - reach).floor() as isize + 1;
            let first = from.clamp(0, (all - many) as isize);
            let mut sum = 0.0;
            for at in from..=(middle + reach).floor() as isize {
                let part = (1.0 - (at as f32 - middle).abs() / reach).max(0.0);
                parts[(at - first).clamp(0, many as isize - 1) as usize] += part;
                sum += part;
            }
            parts.iter_mut().for_each(|part| *part /= sum);
            firsts.push(first as usize);
        }
        Taps { firsts, many, parts }
    }

    fn iter(&self) -> impl Iterator<Item = (usize, &[f32])> {
        self.firsts.iter().copied().zip(self.parts.chunks_exact(self.many))
    }
}

/// `side` x `side` points from a part of the picture: red, green, blue from 0 to 1, and empty channels up to `deep`. An empty point
/// follows on every row and an empty row at the end.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn read(picture: &Picture, crop: Crop, side: usize, deep: usize, to: &mut Vec<f32>) {
    to.clear();
    to.resize((side + 1) * (side + 1) * deep, 0.0);
    let columns = Taps::new(picture.w, crop.x as f32, crop.w as f32, side);
    let rows = Taps::new(picture.h, crop.y as f32, crop.h as f32, side);
    let mut line = vec![0.0f32; picture.w * 3];
    let from = columns.firsts[0] * 3;
    let until = (columns.firsts[side - 1] + columns.many) * 3;
    for ((first, parts), to) in rows.iter().zip(to.chunks_exact_mut((side + 1) * deep)) {
        line[from..until].fill(0.0);
        for (y, part) in parts.iter().enumerate().filter(|(_, part)| **part > 0.0) {
            for (sum, byte) in line[from..until].iter_mut().zip(&picture.row(first + y)[from..until]) {
                *sum += part * f32::from(*byte);
            }
        }
        for ((first, parts), to) in columns.iter().zip(to.chunks_exact_mut(deep)) {
            let mut sums = [0.0; 3];
            for (part, color) in parts.iter().zip(line[first * 3..].as_chunks::<3>().0) {
                for i in 0..3 {
                    sums[i] += part * color[i];
                }
            }
            for i in 0..3 {
                to[i] = sums[2 - i] / 255.0;
            }
        }
    }
}

/// Brings a map of numbers to another size. The new one covers `length` of the old one in both directions.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn spread(from: &[f32], (w, h): (usize, usize), length: (f32, f32), to: (usize, usize)) -> Vec<f32> {
    let columns = Taps::new(w, 0.0, length.0, to.0);
    let mut lines = vec![0.0f32; to.0 * h];
    for (from, line) in from.chunks_exact(w).zip(lines.chunks_exact_mut(to.0)) {
        for ((first, parts), to) in columns.iter().zip(line) {
            *to = parts.iter().zip(&from[first..]).map(|(part, x)| part * x).sum();
        }
    }
    let rows = Taps::new(h, 0.0, length.1, to.1);
    let mut result = vec![0.0f32; to.0 * to.1];
    for ((first, parts), result) in rows.iter().zip(result.chunks_exact_mut(to.0)) {
        for (part, line) in parts.iter().zip(lines[first * to.0..].chunks_exact(to.0)) {
            for (sum, x) in result.iter_mut().zip(line) {
                *sum += part * x;
            }
        }
    }
    result
}

/// The square mask of a crop as bytes in the size of the picture. Beside the crop there is nothing.
fn laid(mask: &[f32], crop: Crop, picture: &Picture) -> Vec<u8> {
    let side = mask.len().isqrt();
    let inside = spread(mask, (side, side), (side as f32, side as f32), (crop.w, crop.h));
    let mut matte = vec![0; picture.w * picture.h];
    let rows = matte.chunks_exact_mut(picture.w).skip(crop.y);
    for (to, from) in rows.zip(inside.chunks_exact(crop.w)) {
        to_bytes(from, &mut to[crop.x..][..crop.w]);
    }
    matte
}

/// From 0 to 1 to 0 to 255.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn to_bytes(from: &[f32], to: &mut [u8]) {
    for (to, x) in to.iter_mut().zip(from) {
        *to = byte(x * 255.0);
    }
}

#[inline(always)]
fn byte(x: f32) -> u8 {
    // `as u8` cuts off what does not fit, but over an `i32` it takes fewer instructions.
    let x = higher(lower(x, 255.0), 0.0) + 0.5;
    x as i32 as u8
}

/// `f32::max` and `f32::min` also look for what is no number, which takes longer.
#[inline(always)]
fn higher(a: f32, b: f32) -> f32 {
    if a > b {
        a
    } else {
        b
    }
}

#[inline(always)]
fn lower(a: f32, b: f32) -> f32 {
    if a < b {
        a
    } else {
        b
    }
}

/// `1 / (1 + exp(-x))`. The result of the system's `exp` depends on the system and the processor.
#[inline(always)]
fn share(x: f32) -> f32 {
    const ROUND: f32 = 12_582_912.0;
    let x = -higher(lower(x, 80.0), -80.0);
    // `x` is `whole * ln(2) + rest`, and `exp(rest)` is a short sum. The lowest bits of `rounded` are `whole`.
    let rounded = x * std::f32::consts::LOG2_E + ROUND;
    let whole = rounded - ROUND;
    let rest = x - whole * 0.693_359_4 + whole * 2.121_944_4e-4;
    let sum = 1.0 + rest * (1.0 + rest * (0.5 + rest * (0.166_665_8 + rest * (0.041_662_8 + rest * (0.008_369_1 + rest * 0.001_390_4)))));
    let power = f32::from_bits(rounded.to_bits().wrapping_add(127) << 23);
    1.0 / (1.0 + sum * power)
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn shares(numbers: &mut [f32]) {
    numbers.iter_mut().for_each(|x| *x = share(*x));
}

#[inline(always)]
fn bent(block: [f32; LANES], bend: Bend) -> [f32; LANES] {
    match bend {
        Bend::Not => block,
        Bend::Up => block.map(|x| higher(x, 0.0)),
        Bend::Six => block.map(|x| lower(higher(x, 0.0), 6.0)),
        Bend::Swish => block.map(|x| x * lower(higher(x + 3.0, 0.0), 6.0) / 6.0),
    }
}

/// The numbers of the convolutions, one after the other.
struct Numbers<'a>(&'a [Lanes]);

impl<'a> Numbers<'a> {
    fn next(&mut self, (results, inputs): (usize, usize)) -> Convolution<'a> {
        let (own, rest) = self.0.split_at(results.div_ceil(LANES) * (1 + inputs));
        self.0 = rest;
        Convolution { inputs, numbers: own }
    }
}

#[derive(Clone, Copy)]
struct Convolution<'a> {
    inputs: usize,
    numbers: &'a [Lanes],
}

/// From `room.colors`, `side` x `side` points, to `room.now`.
fn run(steps: &[Step], numbers: &[Lanes], side: usize, room: &mut Room) {
    let mut numbers = Numbers(numbers);
    for step in steps {
        let [a, b, c, d, e] = step.convolutions().map(|shape| numbers.next(shape));
        let Room { now, next, kept, rows, line, colors } = room;
        match *step {
            Step::First(from, to, bend) => {
                next.shape(side / 2, side / 2, to);
                first(colors, from, next, a, bend, line);
            }
            Step::Block(block) => {
                let widen = block.is_widened().then_some(a);
                let shape = |to: &mut Map, deep| to.shape(now.w / block.apart, now.h / block.apart, deep);
                if block.weighed == 0 {
                    shape(next, block.to);
                    look_around(now, next, block, widen, b, Some(e), rows, line);
                    if block.is_added {
                        add_map(next, now, Bend::Not);
                    }
                } else {
                    // The input is still needed, and what is wide goes to a place that no step has kept.
                    let [.., wide] = kept;
                    shape(wide, block.wide);
                    look_around(now, wide, block, widen, b, None, rows, line);
                    let weights = weights_of(&mean(wide), &[(c, Bend::Up), (d, Bend::Not)]);
                    weigh(wide, &weights);
                    shape(next, block.to);
                    points(wide, next, e, Bend::Not);
                    if block.is_added {
                        add_map(next, now, Bend::Not);
                    }
                }
            }
            Step::Keep(place) => {
                let kept = &mut kept[place];
                (kept.w, kept.h, kept.deep) = (now.w, now.h, now.deep);
                longer(&mut kept.points, now.all().len());
                kept.all_mut().copy_from_slice(now.all());
                continue;
            }
            Step::Point(_, to, bend) => {
                next.shape(now.w, now.h, to);
                points(now, next, a, bend);
            }
            Step::Gate(_, to) => {
                next.shape(now.w, now.h, to);
                points(now, next, a, Bend::Up);
                weigh(next, &weights_of(&mean(now), &[(b, Bend::Not)]));
            }
            Step::Join(place, _, _, to) => {
                next.shape(now.w, now.h, to);
                points(now, next, b, Bend::Not);
                grow(next, now, line);
                next.shape(now.w, now.h, to);
                points(&kept[place], next, a, Bend::Not);
                add_map(next, now, Bend::Up);
            }
            Step::Attend(place, _, to) => {
                let kept = &mut kept[place];
                next.shape(now.w, now.h, to);
                points(now, next, a, Bend::Not);
                grow(next, now, line);
                let mut means = mean(now);
                for (mean, more) in means.iter_mut().zip(mean(kept)) {
                    for i in 0..LANES {
                        mean.0[i] += more.0[i];
                    }
                }
                weigh(kept, &weights_of(&means, &[(b, Bend::Up), (c, Bend::Not)]));
                add_map(kept, now, Bend::Not);
                next.shape(now.w, now.h, to);
                points(kept, next, d, Bend::Up);
                let around = Block { from: to, wide: to, reach: 3, apart: 1, bend: Bend::Up, weighed: 0, to, is_added: false };
                look_around(next, now, around, None, e, None, rows, line);
                add_map(next, now, Bend::Not);
            }
        }
        std::mem::swap(&mut room.now, &mut room.next);
    }
}

/// The 3 x 3 points around every second one become the inputs of a point.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn first(colors: &[f32], deep: usize, to: &mut Map, convolution: Convolution, bend: Bend, line: &mut Vec<Lanes>) {
    let wide = convolution.inputs.div_ceil(LANES);
    longer(line, to.w * wide);
    let long = (2 * to.w + 1) * deep;
    for y in 0..to.h {
        for (row, colors) in colors[2 * y * long..].chunks_exact(long).take(3).enumerate() {
            for (x, point) in line.chunks_exact_mut(wide).take(to.w).enumerate() {
                for (i, color) in colors[2 * x * deep..][..3 * deep].iter().enumerate() {
                    let input = row * 3 * deep + i;
                    point[input / LANES].0[input % LANES] = *color;
                }
            }
        }
        combine(&line[..to.w * wide], to.row_mut(y), convolution, bend);
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn points(from: &Map, to: &mut Map, convolution: Convolution, bend: Bend) {
    for y in 0..from.h {
        combine(from.row(y), to.row_mut(y), convolution, bend);
    }
}

/// Every block of results is the sum of all channels of its point, each times 16 numbers.
#[inline(always)]
fn combine(from: &[Lanes], to: &mut [Lanes], convolution: Convolution, bend: Bend) {
    let Convolution { inputs, numbers } = convolution;
    let (wide, deep) = (inputs.div_ceil(LANES), numbers.len() / (1 + inputs));
    let points = from.len() / wide;
    for (block, numbers) in numbers.chunks_exact(1 + inputs).enumerate() {
        let parts = inputs.div_ceil(AT_ONCE);
        for (part, some) in numbers[1..].chunks(AT_ONCE).enumerate() {
            let start = if part == 0 { Some(numbers[0].0) } else { None };
            let bend = if part + 1 == parts { bend } else { Bend::Not };
            let from = &from[part * AT_ONCE / LANES..];
            let mut point = 0;
            // 6 points at a time fill the 16 registers of AVX2. As few as possible of the rest are done alone.
            while point < points {
                let (from, to) = (&from[point * wide..], &mut to[point * deep + block..]);
                point += match points - point {
                    1..4 => group::<1>(from, wide, to, deep, some, start, bend),
                    4 | 5 | 8 => group::<4>(from, wide, to, deep, some, start, bend),
                    _ => group::<6>(from, wide, to, deep, some, start, bend),
                };
            }
        }
    }
}

/// `N` points at once. Without a `start` the sums go on from what is there.
#[inline(always)]
fn group<const N: usize>(
    from: &[Lanes],
    wide: usize,
    to: &mut [Lanes],
    deep: usize,
    numbers: &[Lanes],
    start: Option<[f32; LANES]>,
    bend: Bend,
) -> usize {
    let mut sums: [[f32; LANES]; N] = std::array::from_fn(|point| start.unwrap_or(to[point * deep].0));
    let from: [&[Lanes]; N] = std::array::from_fn(|point| &from[point * wide..][..numbers.len().div_ceil(LANES)]);
    let (whole, rest) = numbers.as_chunks::<LANES>();
    for (i, numbers) in whole.iter().enumerate() {
        let from: [&Lanes; N] = std::array::from_fn(|point| &from[point][i]);
        for (input, numbers) in numbers.iter().enumerate() {
            add_all(&mut sums, |point| from[point].0[input], numbers);
        }
    }
    for (input, numbers) in rest.iter().enumerate() {
        add_all(&mut sums, |point| from[point][whole.len()].0[input % LANES], numbers);
    }
    for (point, sum) in sums.into_iter().enumerate() {
        to[point * deep].0 = bent(sum, bend);
    }
    N
}

/// The points are written one by one, because from a loop the compiler would make vectors of one channel of all of them.
#[inline(always)]
fn add_all<const N: usize>(sums: &mut [[f32; LANES]; N], x: impl Fn(usize) -> f32, numbers: &Lanes) {
    add(&mut sums[0], x(0), numbers);
    if N >= 4 {
        add(&mut sums[1], x(1), numbers);
        add(&mut sums[2], x(2), numbers);
        add(&mut sums[3], x(3), numbers);
    }
    if N >= 6 {
        add(&mut sums[4], x(4), numbers);
        add(&mut sums[5], x(5), numbers);
    }
}

#[inline(always)]
fn add(sum: &mut [f32; LANES], x: f32, numbers: &Lanes) {
    for (sum, number) in sum.iter_mut().zip(&numbers.0) {
        *sum += x * number;
    }
}

/// Makes the points wide, looks around inside every channel, and combines them again, if there is a convolution for it. Only so many
/// wide rows are kept as are looked at.
#[allow(clippy::too_many_arguments)]
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn look_around(
    from: &Map,
    to: &mut Map,
    block: Block,
    widen: Option<Convolution>,
    around: Convolution,
    combined: Option<Convolution>,
    rows: &mut Vec<Lanes>,
    line: &mut Vec<Lanes>,
) {
    let Block { reach, apart, bend, .. } = block;
    let deep = block.wide.div_ceil(LANES);
    let long = (from.w + 2 * MARGIN) * deep;
    // The last row stays empty, and so do the points on both sides.
    longer(rows, (reach + 1) * long);
    rows[..(reach + 1) * long].fill(Lanes::default());
    longer(line, to.w * deep);
    let before = (reach - apart) / 2;
    let mut made = 0;
    for y in 0..to.h {
        let until = (y * apart + reach - before).min(from.h);
        for row in made..until {
            let wide = &mut rows[row % reach * long + MARGIN * deep..][..from.w * deep];
            match widen {
                Some(widen) => combine(from.row(row), wide, widen, bend),
                None => wide.copy_from_slice(from.row(row)),
            }
        }
        made = until;
        let row = |i: usize| match (y * apart + i).checked_sub(before) {
            Some(row) if row < from.h => &rows[row % reach * long..][..long],
            _ => &rows[reach * long..][..long],
        };
        let start = (MARGIN - before) * deep;
        let around = |to: &mut [Lanes]| match reach {
            3 => inside([0, 1, 2].map(|i| &row(i)[start..]), to, deep, apart, around.numbers, bend),
            _ => inside([0, 1, 2, 3, 4].map(|i| &row(i)[start..]), to, deep, apart, around.numbers, bend),
        };
        let Some(combined) = combined else {
            around(to.row_mut(y));
            continue;
        };
        let line = &mut line[..to.w * deep];
        around(line);
        combine(line, to.row_mut(y), combined, Bend::Not);
    }
}

/// Every channel of a point is a sum of `R` x `R` points around it, each times a number of its own.
#[inline(always)]
fn inside<const R: usize>(rows: [&[Lanes]; R], to: &mut [Lanes], deep: usize, apart: usize, numbers: &[Lanes], bend: Bend) {
    for (x, to) in to.chunks_exact_mut(deep).enumerate() {
        for (block, (to, numbers)) in to.iter_mut().zip(numbers.chunks_exact(1 + R * R)).enumerate() {
            let mut sum = numbers[0].0;
            for (row, numbers) in rows.iter().zip(numbers[1..].as_chunks::<R>().0) {
                for (point, numbers) in row[x * apart * deep + block..].iter().step_by(deep).zip(numbers) {
                    for i in 0..LANES {
                        sum[i] += point.0[i] * numbers.0[i];
                    }
                }
            }
            to.0 = bent(sum, bend);
        }
    }
}

/// Every point becomes four, each three quarters of the nearest one in both directions and a quarter of the next.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn grow(from: &Map, to: &mut Map, line: &mut Vec<Lanes>) {
    let deep = from.deep;
    to.shape(2 * from.w, 2 * from.h, deep * LANES);
    longer(line, from.w * deep);
    let line = &mut line[..from.w * deep];
    let other = |i: usize, all: usize| if i.is_multiple_of(2) { (i / 2).saturating_sub(1) } else { (i / 2 + 1).min(all - 1) };
    for y in 0..to.h {
        for (line, (near, far)) in line.iter_mut().zip(from.row(y / 2).iter().zip(from.row(other(y, from.h)))) {
            for i in 0..LANES {
                line.0[i] = near.0[i] * 0.75 + far.0[i] * 0.25;
            }
        }
        for (x, to) in to.row_mut(y).chunks_exact_mut(deep).enumerate() {
            let [near, far] = [x / 2, other(x, from.w)].map(|x| &line[x * deep..][..deep]);
            for (to, (near, far)) in to.iter_mut().zip(near.iter().zip(far)) {
                for i in 0..LANES {
                    to.0[i] = near.0[i] * 0.75 + far.0[i] * 0.25;
                }
            }
        }
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn add_map(to: &mut Map, more: &Map, bend: Bend) {
    for (to, more) in to.all_mut().iter_mut().zip(more.all()) {
        let sum = std::array::from_fn(|i| to.0[i] + more.0[i]);
        to.0 = bent(sum, bend);
    }
}

/// The mean of every channel. Rows are added up for themselves first, or small numbers would get lost in a large sum.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn mean(map: &Map) -> Vec<Lanes> {
    let mut all = vec![Lanes::default(); map.deep];
    let mut row = all.clone();
    for y in 0..map.h {
        row.fill(Lanes::default());
        for point in map.row(y).chunks_exact(map.deep) {
            for (sum, point) in row.iter_mut().zip(point) {
                for i in 0..LANES {
                    sum.0[i] += point.0[i];
                }
            }
        }
        for (all, row) in all.iter_mut().zip(&row) {
            for i in 0..LANES {
                all.0[i] += row.0[i] / (map.w * map.h) as f32;
            }
        }
    }
    all
}

/// What the convolutions make of the means, from 0 to 1.
fn weights_of(means: &[Lanes], convolutions: &[(Convolution, Bend)]) -> Vec<Lanes> {
    let mut now = means.to_vec();
    for (convolution, bend) in convolutions {
        let mut next = vec![Lanes::default(); convolution.numbers.len() / (1 + convolution.inputs)];
        combine(&now, &mut next, *convolution, *bend);
        now = next;
    }
    now.iter().map(|block| Lanes(block.0.map(share))).collect()
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn weigh(map: &mut Map, weights: &[Lanes]) {
    let deep = map.deep;
    for point in map.all_mut().chunks_exact_mut(deep) {
        for (block, weights) in point.iter_mut().zip(weights) {
            for i in 0..LANES {
                block.0[i] *= weights.0[i];
            }
        }
    }
}

/// Whether pixels moved is judged in squares of so many pixels.
const SQUARE: usize = 8;

/// So much of a new matte is taken over with every frame where nothing moves. Something that was wrong at first gets right in half a
/// second.
const DRIFT: f32 = 0.15;

/// No more than this counts as noise: the mean square of the difference of two pictures.
const MOST_NOISE: f32 = 40.0;

/// Calms the edge over time. `before` is the matte of the frame before (after it was calmed itself), `picture` and `last` are the two
/// frames. Where the picture stands still the matte stays almost as it was, and where it moved the new one is taken at once. Does
/// nothing if the sizes do not fit.
pub fn calmed(now: &mut [u8], before: &[u8], picture: &Picture, last: &Picture) {
    let (w, h) = (picture.w, picture.h);
    let fits = picture.is_whole() && last.is_whole() && (last.w, last.h) == (w, h);
    if !fits || now.len() != w * h || before.len() != w * h {
        return;
    }
    let (across, down) = (w.div_ceil(SQUARE), h.div_ceil(SQUARE));
    let mut moved = differences(picture, last, across);
    // The quietest quarter of the picture shows how much noise there is.
    let mut sorted = moved.clone();
    let (_, quiet, _) = sorted.select_nth_unstable_by(across * down / 4, f32::total_cmp);
    let noise = quiet.min(MOST_NOISE);
    let (least, most) = (2.0 * noise + 6.0, 5.0 * noise + 24.0);
    moved.iter_mut().for_each(|x| *x = ((*x - least) / (most - least)).clamp(0.0, 1.0));
    // What moves in a square also moves the matte beside it.
    let moved = with_neighbors(&moved, across, |a, b, c| higher(higher(a, b), c));
    let parts: Vec<f32> = moved.iter().map(|x| DRIFT + (1.0 - DRIFT) * x).collect();
    blend(now, before, w, &parts, across);
}

/// The mean square of the difference of two pictures in every square.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn differences(a: &Picture, b: &Picture, across: usize) -> Vec<f32> {
    let mut result = Vec::with_capacity(across * a.h.div_ceil(SQUARE));
    let mut sums = vec![0i32; across];
    for top in (0..a.h).step_by(SQUARE) {
        sums.fill(0);
        let rows = top..(top + SQUARE).min(a.h);
        let high = rows.len();
        for y in rows {
            let squares = a.row(y).chunks(3 * SQUARE).zip(b.row(y).chunks(3 * SQUARE));
            for (sum, (a, b)) in sums.iter_mut().zip(squares) {
                let square = |(a, b): (&u8, &u8)| {
                    let apart = i16::from(*a) - i16::from(*b);
                    i32::from(apart) * i32::from(apart)
                };
                *sum += match (a.first_chunk::<{ 3 * SQUARE }>(), b.first_chunk::<{ 3 * SQUARE }>()) {
                    (Some(a), Some(b)) => a.iter().zip(b).map(square).sum::<i32>(),
                    _ => a.iter().zip(b).map(square).sum(),
                };
            }
        }
        result.extend(sums.iter().enumerate().map(|(i, sum)| *sum as f32 / ((a.w - i * SQUARE).min(SQUARE) * high * 3) as f32));
    }
    result
}

/// Joins every number with the eight around it, first those beside each other and then those above and below. At an edge the number
/// itself stands for the one that is missing.
#[inline(always)]
fn with_neighbors(numbers: &[f32], w: usize, join: impl Fn(f32, f32, f32) -> f32) -> Vec<f32> {
    let h = numbers.len() / w;
    let mut lines = vec![0.0; numbers.len()];
    for (from, to) in numbers.chunks_exact(w).zip(lines.chunks_exact_mut(w)) {
        for (to, three) in to[1..].iter_mut().zip(from.array_windows::<3>()) {
            *to = join(three[0], three[1], three[2]);
        }
        for x in [0, w - 1] {
            to[x] = join(from[x.saturating_sub(1)], from[x], from[(x + 1).min(w - 1)]);
        }
    }
    let mut result = vec![0.0; numbers.len()];
    for (y, to) in result.chunks_exact_mut(w).enumerate() {
        let [above, here, below] = [y.saturating_sub(1), y, (y + 1).min(h - 1)].map(|y| &lines[y * w..][..w]);
        for (to, (a, (b, c))) in to.iter_mut().zip(above.iter().zip(here.iter().zip(below))) {
            *to = join(*a, *b, *c);
        }
    }
    result
}

/// `now` gets as large a part as `parts` says at the middle of each square, and between them something in between.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn blend(now: &mut [u8], before: &[u8], w: usize, parts: &[f32], across: usize) {
    let (mut line, mut wide) = (vec![0.0; across], vec![0.0; across * SQUARE]);
    for (y, (now, before)) in now.chunks_exact_mut(w).zip(before.chunks_exact(w)).enumerate() {
        between::<SQUARE>(parts, across, y, &mut line, &mut wide);
        for ((now, before), part) in now.iter_mut().zip(before).zip(&wide) {
            let (new, old) = (f32::from(*now), f32::from(*before));
            *now = byte(old + (new - old) * part);
        }
    }
}

/// Row `y` of a map that was made `F` times smaller, in full width.
#[inline(always)]
fn between<const F: usize>(map: &[f32], w: usize, y: usize, line: &mut [f32], wide: &mut [f32]) {
    let (above, below, part) = rows_at::<F>(y, map.len() / w);
    for (to, (a, b)) in line.iter_mut().zip(map[above * w..][..w].iter().zip(&map[below * w..][..w])) {
        *to = a + (b - a) * part;
    }
    let parts: [f32; F] = std::array::from_fn(|i| (i as f32 + 0.5) / F as f32 - 0.5);
    for (x, to) in wide.as_chunks_mut::<F>().0.iter_mut().enumerate().take(w) {
        // The left half lies between the number before and this one, the right half between this one and the next.
        let (here, before, next) = (line[x], line[x.saturating_sub(1)], line[(x + 1).min(w - 1)]);
        let (left, right) = (here - before, next - here);
        for (i, to) in to.iter_mut().enumerate() {
            *to = here + parts[i] * if i < F / 2 { left } else { right };
        }
    }
}

/// The rows of a map `F` times smaller above and below row `y`, and how far it is from the first to the second.
#[inline(always)]
fn rows_at<const F: usize>(y: usize, h: usize) -> (usize, usize, f32) {
    let at = (2 * y + 1 + F) as f32 / (2 * F) as f32;
    // One too much, so that it is never below 0.
    let whole = at as usize;
    (whole.saturating_sub(1).min(h - 1), whole.min(h - 1), at - whole as f32)
}

/// How far around a point the colours are compared, in points of the small picture.
const REACH: usize = 5;

/// What the brightness of a point may change without a meaning, from 0 to 1 and squared.
const GRAIN: f32 = 1e-4;

/// If the colours explain less than this part of the edge, the matte stays as it was, and from `TOLD` on they decide as far as `COLORS_SAY`.
const UNTOLD: f32 = 0.3;
const TOLD: f32 = 0.6;
const STEEPER: f32 = 1.2;

/// The colours never decide alone: hair and background often share some, and the network knows better there.
const COLORS_SAY: f32 = 0.75;

/// The longer side of the small picture has at most so many points.
const SMALL: usize = 512;

/// Brings a small matte to the size of the picture, with its edge on the edge that the picture has. Around every point, the pixels
/// whose place is sure say which colours belong to the thing and which do not, and the pixels between them are judged by their
/// colour. Nothing comes back if the sizes do not fit.
pub fn refined(matte: &[u8], small: (usize, usize), picture: &Picture) -> Vec<u8> {
    if !picture.is_whole() || matte.is_empty() || small.0.checked_mul(small.1) != Some(matte.len()) {
        return vec![];
    }
    match smaller(picture) {
        1 => refined_by::<1>(matte, small, picture),
        2 => refined_by::<2>(matte, small, picture),
        4 => refined_by::<4>(matte, small, picture),
        8 => refined_by::<8>(matte, small, picture),
        _ => refined_by::<16>(matte, small, picture),
    }
}

/// How many times smaller the picture is made.
fn smaller(picture: &Picture) -> usize {
    [1, 2, 4, 8].into_iter().find(|times| picture.w.max(picture.h) <= times * SMALL).unwrap_or(16)
}

fn refined_by<const F: usize>(matte: &[u8], small: (usize, usize), picture: &Picture) -> Vec<u8> {
    let (w, h) = (picture.w.div_ceil(F), picture.h.div_ceil(F));
    let shares: Vec<f32> = matte.iter().map(|x| f32::from(*x) / 255.0).collect();
    let length = |old: usize, new: usize, side: usize| (new * F) as f32 / side as f32 * old as f32;
    let shares = spread(&shares, small, (length(small.0, w, picture.w), length(small.1, h, picture.h)), (w, h));
    let rules = rules(&small_picture::<F>(picture), &shares, w);
    judged::<F>(picture, &rules, w)
}

/// The mean colours of `F` x `F` pixels, from 0 to 1.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn small_picture<const F: usize>(picture: &Picture) -> Vec<[f32; 3]> {
    let w = picture.w.div_ceil(F);
    let mut points = Vec::with_capacity(w * picture.h.div_ceil(F));
    let mut sums = vec![[0u32; 3]; w];
    for top in (0..picture.h).step_by(F) {
        sums.fill([0; 3]);
        let rows = top..(top + F).min(picture.h);
        let high = rows.len();
        for y in rows {
            let pixels = picture.row(y).as_chunks::<3>().0;
            let (whole, rest) = pixels.as_chunks::<F>();
            for (sum, pixels) in sums.iter_mut().zip(whole.iter().map(|pixels| &pixels[..]).chain([rest])) {
                for pixel in pixels {
                    for i in 0..3 {
                        sum[i] += u32::from(pixel[i]);
                    }
                }
            }
        }
        for (x, sum) in sums.iter().enumerate() {
            let part = 1.0 / (((picture.w - x * F).min(F) * high) as f32 * 255.0);
            points.push(sum.map(|x| x as f32 * part));
        }
    }
    points
}

/// Adds up the blocks of all points up to `reach` away in both directions, and gives every sum with the place of its point.
/// What comes in is added and what goes out is taken away, which leaves nothing behind only if every sum fits into the 24 bits of a
/// float: the numbers have to be multiples of a step that is large enough.
#[inline(always)]
fn sums_around(w: usize, h: usize, reach: usize, point: impl Fn(usize) -> Lanes, mut give: impl FnMut(usize, &Lanes)) {
    let many = 2 * reach + 1;
    // The rows that are in the sums now, every point already with those beside it.
    let mut rows = vec![Lanes::default(); many * w];
    let mut sums = vec![Lanes::default(); w];
    // The points of one row with empty ones on both sides.
    let mut line = vec![Lanes::default(); many + w + reach];
    for y in 0..h + reach {
        let row = &mut rows[y % many * w..][..w];
        for (sum, old) in sums.iter_mut().zip(row.iter()) {
            for i in 0..LANES {
                sum.0[i] -= old.0[i];
            }
        }
        if y < h {
            line[many..][..w].iter_mut().enumerate().for_each(|(x, to)| *to = point(y * w + x));
            let mut sum = Lanes::default();
            for (x, (new, old)) in line[many..].iter().zip(&line).enumerate() {
                for i in 0..LANES {
                    sum.0[i] += new.0[i] - old.0[i];
                }
                if x >= reach {
                    row[x - reach] = sum;
                }
            }
        } else {
            row.fill(Lanes::default());
        }
        for (sum, new) in sums.iter_mut().zip(row.iter()) {
            for i in 0..LANES {
                sum.0[i] += new.0[i];
            }
        }
        if y >= reach {
            sums.iter().enumerate().for_each(|(x, sum)| give((y - reach) * w + x, sum));
        }
    }
}

/// For every point the four numbers that make the matte out of a colour: `blue * a + green * b + red * c + d`, one map after the
/// other. They are those of the plane that fits the sure pixels around the point best. Far from every edge they give what the matte
/// said before.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn rules(colors: &[[f32; 3]], shares: &[f32], w: usize) -> [Vec<f32>; 4] {
    let h = shares.len() / w;
    let point = |at: usize| {
        let ([b, g, r], m) = (colors[at], shares[at]);
        let sure = (2.0 * m - 1.0) * (2.0 * m - 1.0);
        let n = sure * sure + 4e-3;
        let [nb, ng, nr] = [n * b, n * g, n * r];
        let block = [n, nb, ng, nr, n * m, nb * b, nb * g, nb * r, ng * g, ng * r, nr * r, nb * m, ng * m, nr * m, m, 1.0];
        // Multiples of 1 / 65536. The sum of 121 of them is exact.
        Lanes(block.map(|x| (x + 128.0) - 128.0))
    };
    let mut maps = [(); 4].map(|()| vec![0.0; shares.len()]);
    sums_around(w, h, REACH, point, |at, sums| {
        let [n, b, g, r, m, bb, bg, br, gg, gr, rr, bm, gm, rm, all, count] = sums.0;
        let part = 1.0 / n;
        let [b, g, r, m] = [b * part, g * part, r * part, m * part];
        // How the colours change together, and how the matte changes with each.
        let [bb, gg, rr] = [bb * part - b * b + GRAIN, gg * part - g * g + GRAIN, rr * part - r * r + GRAIN];
        let [bg, br, gr] = [bg * part - b * g, br * part - b * r, gr * part - g * r];
        let [bm, gm, rm] = [bm * part - b * m, gm * part - g * m, rm * part - r * m];
        let (x, y, z) = (gg * rr - gr * gr, br * gr - bg * rr, bg * gr - br * gg);
        let (u, v, t) = (bb * rr - br * br, bg * br - bb * gr, bb * gg - bg * bg);
        let whole = 1.0 / higher(bb * x + bg * y + br * z, 1e-12);
        let across = (x * bm + y * gm + z * rm) * whole;
        let down = (y * bm + u * gm + v * rm) * whole;
        let deep = (z * bm + v * gm + t * rm) * whole;
        // The edge is looked for only where both sides are near, and only as far as their colours really tell them apart. That is the
        // part of the change of the matte (which is `m - m * m`, as sure pixels are 0 or 1) that the plane explains.
        let mean = all / count;
        let near = lower(mean * (1.0 - mean) * 12.0, 1.0);
        let told = (across * bm + down * gm + deep * rm) / higher(m - m * m, 1e-3);
        let near = near * lower(higher((told - UNTOLD) / (TOLD - UNTOLD), 0.0), 1.0) * COLORS_SAY;
        // A little steeper than the plane, so that noise in the colours leaves no veil on either side.
        let [across, down, deep] = [across, down, deep].map(|x| x * STEEPER);
        let start = (0.5 + (m - 0.5) * STEEPER - across * b - down * g - deep * r) * near + shares[at] * (1.0 - near);
        for (map, x) in maps.iter_mut().zip([across * near, down * near, deep * near, start]) {
            map[at] = x;
        }
    });
    maps.map(|map| with_neighbors(&map, w, |a, b, c| (a + b + c) / 3.0))
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn judged<const F: usize>(picture: &Picture, rules: &[Vec<f32>; 4], w: usize) -> Vec<u8> {
    let mut matte = vec![0; picture.w * picture.h];
    let mut line = vec![0.0; w];
    let mut wide = [(); 4].map(|()| vec![0.0; w * F]);
    for (y, to) in matte.chunks_exact_mut(picture.w).enumerate() {
        for (map, wide) in rules.iter().zip(&mut wide) {
            between::<F>(map, w, y, &mut line, wide);
        }
        let [across, down, deep, start] = &wide;
        let rules = across.iter().zip(down).zip(deep.iter().zip(start));
        for ((to, [b, g, r]), ((across, down), (deep, start))) in to.iter_mut().zip(picture.row(y).as_chunks::<3>().0).zip(rules) {
            *to = byte(f32::from(*b) * across + f32::from(*g) * down + f32::from(*r) * deep + start * 255.0);
        }
    }
    matte
}

/// How far around a pixel the colours of the thing and of the background are looked for, in points of the small picture.
const FAR: usize = 6;

/// Colours of the thing and of the background that are not farther apart than this, of 255, tell little.
const ALIKE: f32 = 10.0;

/// The colours of the thing alone: from pixels that are partly see-through, the background that shines through is taken away, so that no
/// old background rims the thing. The other pixels stay as they are, and so does the whole picture if the sizes do not fit.
pub fn cleaned(picture: &Picture, matte: &[u8]) -> Vec<u8> {
    let mut bgr = picture.bgr.to_vec();
    if picture.is_whole() && matte.len() == picture.w * picture.h {
        match smaller(picture) {
            1 => clean::<1>(picture, matte, &mut bgr),
            2 => clean::<2>(picture, matte, &mut bgr),
            4 => clean::<4>(picture, matte, &mut bgr),
            8 => clean::<8>(picture, matte, &mut bgr),
            _ => clean::<16>(picture, matte, &mut bgr),
        }
    }
    bgr
}

/// The colours of the thing and those of the background around every point: blue, green, red, and an empty number, for both.
type Colors = [f32; 8];

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn sides<const F: usize>(picture: &Picture, matte: &[u8]) -> Vec<Colors> {
    let (w, h) = (picture.w.div_ceil(F), picture.h.div_ceil(F));
    let mut points = vec![Lanes::default(); w * h];
    // Two pixels in both directions stand for all of a point.
    let step = (F / 2).max(1);
    for y in (step / 2..picture.h).step_by(step) {
        let pixels = picture.row(y).as_chunks::<3>().0.iter().zip(&matte[y * picture.w..][..picture.w]);
        for (x, (pixel, m)) in pixels.enumerate().skip(step / 2).step_by(step) {
            // Sure pixels count most. The others help only where there are no sure ones. With whole numbers up to 63 the sums stay exact.
            let part = |m: u8| f32::from(m.saturating_sub(224) * 2 + u8::from(m >= 128));
            let (thing, ground) = (part(*m), part(255 - *m));
            let [b, g, r] = pixel.map(f32::from);
            let sum = &mut points[y / F * w + x / F].0;
            let more = [b * thing, g * thing, r * thing, thing, b * ground, g * ground, r * ground, ground];
            for i in 0..8 {
                sum[i] += more[i];
            }
        }
    }
    let mut result = vec![[0.0; 8]; w * h];
    sums_around(
        w,
        h,
        FAR,
        |at| points[at],
        |at, sums| {
            // Where one side is nowhere near, the other one stands for it.
            let [thing, ground] = [(0, 3, 4), (4, 7, 0)].map(|(own, all, other)| {
                let from = if sums.0[all] > 0.0 { own } else { other };
                let part = 1.0 / higher(sums.0[from + 3], 1.0);
                [0, 1, 2].map(|i| sums.0[from + i] * part)
            });
            result[at] = [thing[0], thing[1], thing[2], 0.0, ground[0], ground[1], ground[2], 0.0];
        },
    );
    result
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn clean<const F: usize>(picture: &Picture, matte: &[u8], bgr: &mut [u8]) {
    let is_partial = |m: &u8| *m != 0 && *m != 255;
    if !matte.iter().any(is_partial) {
        return;
    }
    let sides = sides::<F>(picture, matte);
    let (w, h) = (picture.w.div_ceil(F), picture.h.div_ceil(F));
    let mut line = vec![[0.0; 8]; w];
    for (y, (matte, pixels)) in matte.chunks_exact(picture.w).zip(bgr.chunks_exact_mut(picture.w * 3)).enumerate() {
        if !matte.iter().any(is_partial) {
            continue;
        }
        let (above, below, part) = rows_at::<F>(y, h);
        for (to, (a, b)) in line.iter_mut().zip(sides[above * w..][..w].iter().zip(&sides[below * w..][..w])) {
            *to = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * part);
        }
        for (x, (m, pixel)) in matte.iter().zip(pixels.as_chunks_mut::<3>().0).enumerate() {
            if is_partial(m) {
                let (left, right, part) = rows_at::<F>(x, w);
                let (left, right) = (&line[left], &line[right]);
                let sides: Colors = std::array::from_fn(|i| left[i] + (right[i] - left[i]) * part);
                let m = f32::from(*m) / 255.0;
                // The matte is soft where the network was not sure, too. If the colour says that there is less background in the pixel than
                // the matte thinks, it is right.
                let apart: [f32; 3] = std::array::from_fn(|i| sides[i] - sides[i + 4]);
                let mut along = 0.0;
                let mut length = ALIKE * ALIKE;
                for i in 0..3 {
                    along += (f32::from(pixel[i]) - sides[i + 4]) * apart[i];
                    length += apart[i] * apart[i];
                }
                let ground = 1.0 - lower(higher(along / length, m), 1.0);
                for i in 0..3 {
                    pixel[i] = byte(f32::from(pixel[i]) + apart[i] * ground);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 112 x 112 points of a portrait of Eileen Collins by NASA, which is in the public domain.
    const FACE: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/face.bgr"));
    const SIDE: usize = 112;

    /// A grey picture of 300 x 200 with the portrait in it, 150 from the left and 60 from the top.
    fn portrait() -> Vec<u8> {
        let mut bgr = vec![90; 300 * 200 * 3];
        for (row, face) in bgr.as_chunks_mut::<900>().0.iter_mut().skip(60).zip(FACE.as_chunks::<{ SIDE * 3 }>().0) {
            row[450..][..SIDE * 3].copy_from_slice(face);
        }
        bgr
    }

    /// Numbers that look like chance, the same every time.
    fn chance() -> impl Iterator<Item = u8> {
        (1u32..).map(|i| (i.wrapping_mul(2_654_435_761).rotate_left(13).wrapping_mul(i | 1) >> 24) as u8)
    }

    /// `known` is what a second program says with Google's own files (read by OpenCV), at the middles of 8 x 8 parts.
    fn compare(matte: &[u8], known: [[u8; 8]; 8]) {
        for (i, known) in known.iter().flatten().enumerate() {
            let (x, y) = (300 / 16 + i % 8 * (300 / 8), 200 / 16 + i / 8 * (200 / 8));
            assert!(matte[y * 300 + x].abs_diff(*known) <= 2, "{} instead of {known} at {x}, {y}", matte[y * 300 + x]);
        }
    }

    #[test]
    fn a_person_is_where_the_original_network_sees_it() {
        let bgr = portrait();
        let matte = Cutter::new().cut(&Picture { w: 300, h: 200, bgr: &bgr }, None);
        let known = [
            [0, 0, 0, 0, 0, 0, 0, 0],
            [0, 0, 0, 0, 108, 255, 118, 0],
            [0, 0, 0, 0, 255, 255, 255, 0],
            [0, 0, 0, 0, 255, 255, 255, 0],
            [0, 0, 0, 0, 255, 255, 255, 0],
            [0, 0, 0, 0, 244, 255, 255, 0],
            [0, 0, 0, 0, 59, 255, 75, 0],
            [0, 0, 50, 245, 255, 255, 255, 255],
        ];
        compare(&matte, known);
    }

    #[test]
    fn a_thing_is_where_the_original_network_sees_it() {
        let (bgr, mut cutter) = (portrait(), Cutter::new());
        let picture = Picture { w: 300, h: 200, bgr: &bgr };
        let known = [
            [0, 0, 0, 0, 0, 0, 0, 0],
            [0, 0, 0, 0, 0, 0, 0, 0],
            [0, 0, 0, 0, 255, 255, 255, 0],
            [0, 0, 0, 0, 255, 255, 255, 0],
            [0, 0, 0, 0, 255, 255, 255, 0],
            [0, 0, 0, 0, 251, 255, 255, 0],
            [0, 0, 0, 0, 0, 255, 0, 0],
            [0, 0, 0, 0, 0, 0, 0, 0],
        ];
        let matte = cutter.cut(&picture, Some([170.0, 60.0, 80.0, 112.0]));
        compare(&matte, known);
        // What was seen in between changes nothing.
        cutter.cut(&picture, None);
        assert!(cutter.cut(&picture, Some([170.0, 60.0, 80.0, 112.0])) == matte);
    }

    /// Two rows of a mask of 64 x 64 points for each part: how many points are certain and how many only likely.
    fn parts(parts: &[(usize, usize)]) -> Vec<f32> {
        let mut mask = vec![0.0; 64 * 64];
        for (i, (certain, likely)) in parts.iter().enumerate() {
            let row = &mut mask[i * 4 * 64..][..128];
            row[..*certain].fill(0.99);
            row[*certain..certain + likely].fill(0.6);
        }
        mask
    }

    #[test]
    fn only_parts_that_are_certain_stay() {
        // A person, something doubtful, a speck, and a haze far from the person.
        let mut mask = parts(&[(100, 28), (10, 100), (5, 0)]);
        mask[30 * 64..].fill(0.3);
        without_doubtful(&mut mask, 64);
        assert!(mask == parts(&[(100, 28)]));
        // Between the two, a part fades.
        let mut mask = parts(&[(50, 50)]);
        without_doubtful(&mut mask, 64);
        assert!(mask[0] > 0.3 && mask[0] < 0.9, "{}", mask[0]);
        // Haze stays beside a person and fades farther away.
        let mut mask = parts(&[(128, 0)]);
        mask[128..].fill(0.3);
        without_doubtful(&mut mask, 64);
        let column: Vec<f32> = mask.iter().skip(20).step_by(64).copied().collect();
        assert!(column[3] == 0.3 && column[5] > 0.1 && column[5] < 0.3 && column[9..].iter().all(|x| *x == 0.0), "{column:?}");
        assert!(column[2..].is_sorted_by(|a, b| a >= b));
        // Points that touch only over the end of a row do not belong together.
        let mut mask = vec![0.0; 64 * 64];
        mask[..63].fill(0.99);
        mask[127] = 0.99;
        without_doubtful(&mut mask, 64);
        assert!(mask[0] == 0.99 && mask[127] == 0.0);
    }

    #[test]
    fn people_who_stand_apart_get_a_look_each() {
        let picture = Picture { w: 1024, h: 512, bgr: &[] };
        // Squares of 20 x 20 points, one for each place and share.
        let mask = |squares: &[(usize, usize, f32)]| {
            let mut mask = vec![0.0; 256 * 256];
            for (x, y, share) in squares {
                mask.as_chunks_mut::<256>().0.iter_mut().skip(*y).take(20).for_each(|row| row[*x..x + 20].fill(*share));
            }
            around_people(&mask, &picture)
        };
        assert_eq!(mask(&[]), []);
        assert_eq!(mask(&[(10, 100, 1.0), (200, 100, 1.0)]).len(), 2);
        // The space around them overlaps.
        assert_eq!(mask(&[(10, 100, 1.0), (32, 100, 1.0)]), [Crop { x: 30, y: 190, w: 188, h: 60 }]);
        // Something doubtful is left out, unless it is close to a person or there is nobody else.
        assert_eq!(mask(&[(10, 100, 1.0), (200, 100, 0.6)]).len(), 1);
        assert_eq!(mask(&[(10, 100, 1.0), (32, 100, 0.6)]), mask(&[(10, 100, 1.0), (32, 100, 1.0)]));
        assert_eq!(mask(&[(200, 100, 0.6)]).len(), 1);
        // The third one joins the first two.
        assert_eq!(mask(&[(10, 100, 1.0), (54, 101, 1.0), (32, 102, 1.0)]).len(), 1);
        let many: Vec<_> = (0..16).map(|i| (i % 4 * 64, i / 4 * 64, 1.0)).collect();
        assert_eq!(mask(&many).len(), MOST_LOOKS);
    }

    #[test]
    fn a_crop_grows_if_it_cuts_somebody() {
        let picture = Picture { w: 1000, h: 500, bgr: &[] };
        let crop = Crop { x: 200, y: 100, w: 256, h: 256 };
        let mask = |x: std::ops::Range<usize>, y: std::ops::Range<usize>| {
            let mut mask = vec![0.0; 256 * 256];
            mask.as_chunks_mut::<256>().0[y].iter_mut().for_each(|row| row[x.clone()].fill(1.0));
            mask
        };
        assert_eq!(larger(&mask(0..0, 0..0), crop, &picture), None);
        assert_eq!(larger(&mask(30..220, 30..220), crop, &picture), None);
        // They reach the top, and 76.8 more pixels are added there.
        assert_eq!(larger(&mask(30..230, 0..200), crop, &picture), Some(Crop { x: 200, y: 23, w: 256, h: 333 }));
        // The lower border is also that of the picture.
        assert_eq!(larger(&mask(30..230, 56..256), Crop { y: 244, ..crop }, &picture), None);
    }

    #[test]
    fn a_second_look_is_compared_with_the_first() {
        let picture = Picture { w: 1000, h: 500, bgr: &[] };
        let crop = Crop { x: 500, y: 0, w: 500, h: 500 };
        let mut whole = vec![0.0; 256 * 256];
        assert_eq!(seen_before(&vec![0.0; 256 * 256], crop, &whole, &picture), 0.0);
        // The right quarter of the picture is the right half of the crop.
        whole.as_chunks_mut::<256>().0.iter_mut().for_each(|row| row[192..].fill(1.0));
        assert_eq!(seen_before(&vec![1.0; 256 * 256], crop, &whole, &picture), 0.5);
        assert_eq!(seen_before(&vec![1.0; 256 * 256], Crop { x: 999, y: 499, w: 1, h: 1 }, &whole, &picture), 1.0);
    }

    #[test]
    fn the_second_marks_follow_a_thing_out_of_the_picture() {
        let picture = Picture { w: 1000, h: 600, bgr: &[] };
        assert_eq!(other_marks([300.0, 0.0, 600.0, 600.0], &picture), WIDE_MARKS);
        assert_eq!(other_marks([0.0, 0.0, 1000.0, 600.0], &picture), WIDE_MARKS);
        assert_eq!(other_marks([2.0, 0.0, 300.0, 600.0], &picture)[0], (0.25, 0.5));
        assert_eq!(other_marks([700.0, 0.0, 999.0, 600.0], &picture)[0], (0.75, 0.5));
    }

    #[test]
    fn nobody_is_seen_where_nobody_is() {
        let (w, h) = (320, 180);
        let waves = (0..w * h * 3).map(|i| (128.0 + 90.0 * ((i / 3 % w) as f32 / 9.0).sin() * ((i / 3 / w) as f32 / 14.0).cos()) as u8);
        let slope = (0..w * h * 3).map(|i| (i / 3 % w * 255 / w) as u8);
        for bgr in [vec![0; w * h * 3], vec![255; w * h * 3], chance().take(w * h * 3).collect(), waves.collect(), slope.collect()] {
            assert!(Cutter::new().cut(&Picture { w, h, bgr: &bgr }, None).iter().all(|m| *m == 0));
        }
    }

    #[test]
    fn a_box_tells_how_much_of_it_was_found() {
        let crop = Crop { x: 100, y: 50, w: 640, h: 320 };
        let mut mask = vec![0.0; 64 * 64];
        assert_eq!(bounds(&mask, 64, crop), None);
        for row in mask.as_chunks_mut::<64>().0.iter_mut().skip(16).take(32) {
            row[8..24].fill(0.9);
        }
        let found = bounds(&mask, 64, crop).unwrap();
        assert_eq!(found, [180.0, 130.0, 340.0, 290.0]);
        assert_eq!((shared(found, found), certain(&mask)), (1.0, 0.0));
        mask[16 * 64..32 * 64].iter_mut().filter(|share| **share > 0.0).for_each(|share| *share = 1.0);
        assert_eq!((certain(&mask), certain(&[0.0; 9])), (0.5, 0.0));
        assert_eq!(shared(found, [180.0, 130.0, 500.0, 290.0]), 0.5);
        assert_eq!(shared(found, [400.0, 130.0, 500.0, 290.0]), 0.0);
    }

    #[test]
    fn no_size_stops_a_cut() {
        let mut cutter = Cutter::new();
        for (w, h) in [(1, 1), (1, 2), (2, 1), (3, 500), (500, 3), (17, 31), (257, 255)] {
            let bgr: Vec<u8> = chance().take(w * h * 3).collect();
            assert_eq!(cutter.cut(&Picture { w, h, bgr: &bgr }, None).len(), w * h);
        }
        assert_eq!(cutter.cut(&Picture { w: 1, h: 1, bgr: FACE }, Some([0.0, 0.0, 1.0, 1.0])).len(), 1);
        for (w, h) in [(0, 0), (0, 5), (5, 0), (SIDE, SIDE + 1), (usize::MAX, usize::MAX), (usize::MAX, 1), (usize::MAX / 2 + 1, 2)] {
            assert_eq!(cutter.cut(&Picture { w, h, bgr: FACE }, None), [0u8; 0]);
            assert_eq!(cutter.cut(&Picture { w, h, bgr: FACE }, Some([0.0, 0.0, 9.0, 9.0])), [0u8; 0]);
        }
    }

    #[test]
    fn every_box_gives_a_crop_inside_the_picture() {
        let numbers = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX, f32::MIN, -7.5, 0.0, 1e-30, 0.4, 3.0, 99.9, 100.0, 1e9];
        for (w, h) in [(1, 1), (1, 100), (100, 1), (100, 70), (4000, 3000)] {
            let picture = Picture { w, h, bgr: &[] };
            for i in 0..numbers.len().pow(4) {
                let area = [0, 1, 2, 3].map(|place| numbers[i / numbers.len().pow(place) % numbers.len()]);
                if let Some(area) = inside_picture(area, &picture) {
                    let crop = around_thing(area, &picture);
                    let marks = [MARKS, WIDE_MARKS].map(|marks| marked(marks, area, crop)).concat();
                    assert!(crop.w > 0 && crop.h > 0 && crop.x + crop.w <= w && crop.y + crop.h <= h, "{area:?} {crop:?}");
                    assert!(marks.iter().all(|(x, y)| *x < 512 && *y < 512), "{area:?} {marks:?}");
                }
            }
        }
        let picture = Picture { w: 1000, h: 600, bgr: &[] };
        let area = inside_picture([400.0, 200.0, 200.0, 100.0], &picture).unwrap();
        let crop = around_thing(area, &picture);
        assert_eq!(crop, Crop { x: 350, y: 100, w: 300, h: 300 });
        assert_eq!(marked(MARKS, area, crop)[0], (256, 256));
        for area in [[1000.0, 0.0, 5.0, 5.0], [0.0, -9.0, 5.0, 9.0], [5.0, 5.0, 0.0, 9.0], [5.0, 5.0, -3.0, 9.0], [f32::NAN; 4]] {
            assert!(inside_picture(area, &picture).is_none(), "{area:?}");
        }
    }

    #[test]
    fn numbers_are_read_and_bent_as_they_should_be() {
        let halves = [(0x3c00, 1.0), (0xc000, -2.0), (0x3555, 0.333_251_95), (0x0001, 5.960_464_5e-8), (0x7bff, 65504.0), (0, 0.0)];
        halves.iter().for_each(|(half, number)| assert_eq!(widened(*half), *number));
        for x in (-1000..=1000).map(|x| x as f32 / 10.0) {
            assert!((f64::from(share(x)) - 1.0 / (1.0 + f64::from(-x).exp())).abs() < 3e-7, "{x}");
        }
        assert_eq!([-9.0, 0.0, 0.5, 1.0, 9.0].map(|x| byte(x * 255.0)), [0, 0, 128, 255, 255]);
    }

    /// A bright thing in front of something dark with a slanted edge and thin hairs: its picture and its true matte.
    fn hairy(w: usize, h: usize) -> (Vec<u8>, Vec<u8>) {
        let is_hair = |x: usize, y: usize| x < w / 3 + y / 9 + 9 && (y + x / 4).is_multiple_of(12);
        let matte: Vec<u8> =
            (0..w * h).map(|i| (i % w, i / w)).map(|(x, y)| if x < w / 3 + y / 9 || is_hair(x, y) { 255 } else { 0 }).collect();
        let noise = chance();
        let colors = matte.iter().zip(noise).flat_map(|(m, n)| if *m > 0 { [190, 200, 220 + n / 16] } else { [70, 50 + n / 16, 30] });
        (colors.collect(), matte)
    }

    fn apart(a: &[u8], b: &[u8]) -> f64 {
        a.iter().zip(b).map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / a.len() as f64
    }

    #[test]
    fn a_coarse_edge_moves_to_that_of_the_picture() {
        let (w, h) = (640, 360);
        let (bgr, truth) = hairy(w, h);
        let share: Vec<f32> = truth.iter().map(|x| f32::from(*x) / 255.0).collect();
        // What a network says: a fortieth of the points.
        let coarse = |(w2, h2): (usize, usize)| {
            let small = spread(&share, (w, h), (w as f32, h as f32), (w2, h2));
            small.iter().map(|x| byte(x * 255.0)).collect::<Vec<u8>>()
        };
        let picture = Picture { w, h, bgr: &bgr };
        let rough = refined(&coarse((100, 56)), (100, 56), &Picture { w, h, bgr: &vec![9; w * h * 3] });
        let fine = refined(&coarse((100, 56)), (100, 56), &picture);
        assert!(apart(&rough, &truth) > 1.5, "{}", apart(&rough, &truth));
        assert!(apart(&fine, &truth) < 0.4, "{}", apart(&fine, &truth));
    }

    #[test]
    fn a_matte_without_an_edge_stays() {
        let bgr: Vec<u8> = chance().take(333 * 77 * 3).collect();
        for x in [0, 255] {
            assert!(refined(&[x; 20 * 10], (20, 10), &Picture { w: 333, h: 77, bgr: &bgr }).iter().all(|m| *m == x));
        }
        let all = cleaned(&Picture { w: 333, h: 77, bgr: &bgr }, &vec![255; 333 * 77]);
        assert!(all == bgr);
    }

    #[test]
    fn little_of_the_background_still_shines_through() {
        let (w, h) = (200, 80);
        let (thing, ground) = ([40.0, 180.0, 230.0], [240.0, 60.0, 20.0]);
        let matte: Vec<u8> = (0..w * h).map(|i: usize| (255 - ((i % w).saturating_sub(90) * 32).min(255)) as u8).collect();
        let mixed = matte.iter().flat_map(|m| [0, 1, 2].map(|i| byte(ground[i] + (thing[i] - ground[i]) * f32::from(*m) / 255.0)));
        let bgr: Vec<u8> = mixed.collect();
        let clean = cleaned(&Picture { w, h, bgr: &bgr }, &matte);
        for (i, m) in matte.iter().enumerate() {
            for (color, (is, was)) in thing.iter().zip(clean[i * 3..].iter().zip(&bgr[i * 3..])).take(3) {
                // As it is seen, because the pixel covers only a part of what is behind it.
                let [left, before] = [is, was].map(|x| (f32::from(*x) - color).abs() * f32::from(*m) / 255.0);
                assert!(if *m == 0 { is == was } else { left <= 3.0 + before / 4.0 }, "{is} after {was} instead of {color} at {m}");
            }
        }
    }

    #[test]
    fn a_matte_is_calm_where_nothing_moves_and_quick_where_something_does() {
        let (w, h) = (160, 90);
        // Noise of a camera on both frames, and on the right half another picture.
        let frame = |skip: usize, moved: usize| -> Vec<u8> {
            let noise = chance().skip(skip);
            (0..w * h * 3)
                .zip(noise)
                .map(|(i, n)| 100 + n / 32 + if i / 3 % w >= 80 { ((i / 3 + moved) % 16 * 8) as u8 } else { 0 })
                .collect()
        };
        let (last, picture) = (frame(0, 0), frame(99_999, 5));
        let mut now = vec![200; w * h];
        calmed(&mut now, &vec![100; w * h], &Picture { w, h, bgr: &picture }, &Picture { w, h, bgr: &last });
        for (i, m) in now.iter().enumerate() {
            match i % w {
                0..60 => assert!(*m <= 116, "{m} at {i}"),
                80.. => assert_eq!(*m, 200, "at {i}"),
                _ => {}
            }
        }
    }

    #[test]
    fn no_size_stops_what_follows_a_cut() {
        let sides = [1, 2, 3, 7, 8, 9, 33];
        let sizes = sides.into_iter().flat_map(|w| sides.map(|h| (w, h))).chain([(513, 2), (3, 1030), (2050, 1), (1, 4100), (9000, 2)]);
        for (w, h) in sizes {
            let bgr: Vec<u8> = chance().take(w * h * 3).collect();
            let picture = Picture { w, h, bgr: &bgr };
            for (w2, h2) in [(1, 1), (5, 2), (w, h)] {
                let small: Vec<u8> = chance().skip(7).take(w2 * h2).collect();
                let matte = refined(&small, (w2, h2), &picture);
                assert_eq!(matte.len(), w * h);
                assert_eq!(cleaned(&picture, &matte).len(), w * h * 3);
                let mut now = matte.clone();
                calmed(&mut now, &matte, &picture, &picture);
                assert!(now == matte);
            }
        }
        let picture = Picture { w: SIDE, h: SIDE, bgr: FACE };
        let broken = Picture { w: SIDE, h: SIDE + 1, bgr: FACE };
        assert_eq!(refined(&[1; 6], (2, 3), &broken), [0u8; 0]);
        assert_eq!(refined(&[1; 6], (2, 2), &picture), [0u8; 0]);
        assert_eq!(refined(&[], (0, 0), &picture), [0u8; 0]);
        assert_eq!(refined(&[1; 4], (usize::MAX / 2 + 3, 2), &picture), [0u8; 0]);
        assert!(cleaned(&picture, &[7; 5]) == FACE && cleaned(&broken, &[7; SIDE * (SIDE + 1)]) == FACE);
        let mut now = [5; 4];
        calmed(&mut now, &[9; 4], &picture, &picture);
        assert_eq!(now, [5; 4]);
    }
}
