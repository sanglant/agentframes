//! Finds faces with YuNet (libfacedetection of Shiqi Yu, MIT), a small network of 53 000 numbers, and gives the same places as
//! `cv2.FaceDetectorYN` of OpenCV.
//!
//! - `yunet.bin` holds nothing but the numbers, as `pack-yunet.py` wrote them. What is done with them stands in `STEPS`.
//! - The channels of a point lie beside each other in blocks of 16, so that a loop over one block becomes one or two instructions.
//!   As in `effects/rows.rs`, only functions with `#[multiversion(…)]`, and what is inlined into them, are compiled for wide
//!   registers.
//! - Every processor adds up in the same order, and nothing is multiplied and added in one go (`mul_add`), so all of them get the
//!   same bits. Only `exp` comes from the system.

use multiversion::multiversion;

const LANES: usize = 16;

/// The network halves the picture five times, so its sides have to be a multiple of this.
const COARSEST: usize = 32;

/// Boxes that share more than this part of their area are one face.
const SHARED: f64 = 0.3;

/// No more places than these are compared with each other, as in OpenCV.
const PLACES: usize = 5000;

/// A row of a map is worked on in groups of so many points. More would not fit into the 16 registers of AVX2.
const GROUP: usize = 6;

/// The 3 x 3 points of the picture with 3 colours each that the first step reads.
const FIRST: usize = 27;

#[derive(Clone, Copy, Default)]
#[repr(align(64))]
struct Lanes([f32; LANES]);

/// What is done, one after the other. `Mix` gets how many blocks of channels go in and come out.
#[derive(Clone, Copy)]
enum Step {
    /// A convolution of 3 x 3 points at every second point, then `max(0)`.
    First,
    /// A convolution of all channels of a point, one of 3 x 3 points inside every channel, then `max(0)`.
    Mix(usize, usize),
    /// The highest of 2 x 2 points.
    Halve,
    /// The same, and what was there before is needed again.
    KeepAndHalve(usize),
    /// Every point becomes four, and what was kept is added.
    GrowOnto(usize),
    /// Reads faces from the points, which lie so many points of the picture apart.
    Look(usize),
}

const STEPS: [Step; 24] = {
    use Step::*;
    [
        First,
        Mix(1, 1),
        Halve,
        Mix(1, 1),
        Mix(1, 2),
        Mix(2, 2),
        Mix(2, 4),
        Halve,
        Mix(4, 4),
        Mix(4, 4),
        KeepAndHalve(0),
        Mix(4, 4),
        Mix(4, 4),
        KeepAndHalve(1),
        Mix(4, 4),
        Mix(4, 4),
        Mix(4, 4),
        Look(32),
        GrowOnto(1),
        Mix(4, 4),
        Look(16),
        GrowOnto(0),
        Mix(4, 4),
        Look(8),
    ]
};

impl Step {
    /// How many blocks of numbers it reads: for each block of results one that is added at the start and one for every input.
    const fn numbers(self) -> usize {
        match self {
            Step::First => 1 + FIRST,
            Step::Mix(from, to) => to * (1 + from * LANES + 1 + 9),
            Step::Look(_) => Step::Mix(4, 1).numbers(),
            Step::Halve | Step::KeepAndHalve(_) | Step::GrowOnto(_) => 0,
        }
    }
}

const NUMBERS: &[u8] = include_bytes!("yunet.bin");

const _: () = {
    let (mut blocks, mut i) = (0, 0);
    while i < STEPS.len() {
        blocks += STEPS[i].numbers();
        i += 1;
    }
    assert!(NUMBERS.len() == blocks * LANES * 4, "yunet.bin does not fit the steps");
};

/// Three bytes for each point: blue, green, red.
pub struct Picture<'a> {
    pub w: usize,
    pub h: usize,
    pub bgr: &'a [u8],
}

/// In points of the picture. A face at its edge can reach out of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// The right and the left eye, the nose, the right and the left corner of the mouth. Right is that of the person, so it lies
    /// on the left of the picture.
    pub marks: [(f32, f32); 5],
    /// From 0 to 1.
    pub score: f32,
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
    fn shape(&mut self, w: usize, h: usize, deep: usize) {
        (self.w, self.h, self.deep) = (w, h, deep);
        longer(&mut self.points, w * h * deep);
    }

    fn row(&self, y: usize) -> &[Lanes] {
        let wide = self.w * self.deep;
        &self.points[y * wide..][..wide]
    }
}

fn longer<T: Clone + Default>(line: &mut Vec<T>, length: usize) {
    if line.len() < length {
        line.resize(length, T::default());
    }
}

pub struct Finder {
    numbers: Vec<Lanes>,
    now: Map,
    next: Map,
    kept: [Map; 2],
    rows: Vec<Lanes>,
    colors: Vec<f32>,
    places: Vec<Face>,
}

impl Default for Finder {
    fn default() -> Finder {
        Finder::new()
    }
}

impl Finder {
    pub fn new() -> Finder {
        let numbers = NUMBERS.as_chunks::<4>().0.as_chunks::<LANES>().0;
        Finder {
            numbers: numbers.iter().map(|block| Lanes(block.map(f32::from_le_bytes))).collect(),
            now: Map::default(),
            next: Map::default(),
            kept: Default::default(),
            rows: vec![],
            colors: vec![],
            places: vec![],
        }
    }

    /// The faces with a score of `least` or more, the best first. A picture without points, or with fewer bytes than it should have,
    /// has none.
    pub fn find(&mut self, picture: &Picture, least: f32) -> Vec<Face> {
        let bytes = picture.w.checked_mul(picture.h).and_then(|points| points.checked_mul(3));
        if bytes.is_none_or(|bytes| bytes == 0 || bytes > picture.bgr.len()) {
            return vec![];
        }
        self.places.clear();
        let mut numbers = &self.numbers[..];
        for step in STEPS {
            let (own, rest) = numbers.split_at(step.numbers());
            numbers = rest;
            match step {
                Step::First => {
                    let [w, h] = [picture.w, picture.h].map(|side| side.div_ceil(COARSEST) * COARSEST / 2);
                    self.next.shape(w, h, 1);
                    longer(&mut self.colors, 3 * line(w));
                    first(picture, &mut self.next, own, &mut self.colors);
                }
                Step::Mix(_, deep) => {
                    self.next.shape(self.now.w, self.now.h, deep);
                    longer(&mut self.rows, 4 * (self.now.w + 2) * deep);
                    mix(&self.now, &mut self.next, own, &mut self.rows, true);
                }
                Step::Halve => halve(&self.now, &mut self.next),
                Step::KeepAndHalve(place) => {
                    let kept = &mut self.kept[place];
                    kept.shape(self.now.w, self.now.h, self.now.deep);
                    let long = kept.w * kept.h * kept.deep;
                    kept.points[..long].copy_from_slice(&self.now.points[..long]);
                    halve(&self.now, &mut self.next);
                }
                Step::GrowOnto(place) => grow(&self.now, &self.kept[place], &mut self.next),
                Step::Look(apart) => {
                    self.next.shape(self.now.w, self.now.h, 1);
                    longer(&mut self.rows, 4 * (self.now.w + 2));
                    mix(&self.now, &mut self.next, own, &mut self.rows, false);
                    look(&self.next, apart as f32, least, &mut self.places);
                    continue;
                }
            }
            std::mem::swap(&mut self.now, &mut self.next);
        }
        best(&mut self.places)
    }
}

/// How many colours a row of `2 * w` points has, with an empty point before it and enough after it for the last group.
const fn line(w: usize) -> usize {
    (2 * w.next_multiple_of(GROUP) + 1) * 3
}

/// Row `y` of the picture; what lies beyond its edges is black.
#[inline(always)]
fn read(picture: &Picture, y: usize, line: &mut [f32]) {
    let bytes = if y < picture.h { &picture.bgr[y * picture.w * 3..][..picture.w * 3] } else { &[] };
    let (inside, beyond) = line[3..].split_at_mut(bytes.len());
    for (color, byte) in inside.iter_mut().zip(bytes) {
        *color = f32::from(*byte);
    }
    beyond.fill(0.0);
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn first(picture: &Picture, to: &mut Map, numbers: &[Lanes], colors: &mut [f32]) {
    let long = line(to.w);
    colors[..3 * long].fill(0.0);
    read(picture, 0, &mut colors[..long]);
    for (y, row) in to.points.chunks_exact_mut(to.w).take(to.h).enumerate() {
        // The row above is still there from the last round, and above the first one it is black.
        if y > 0 {
            read(picture, 2 * y, &mut colors[2 * y % 3 * long..][..long]);
        }
        read(picture, 2 * y + 1, &mut colors[(2 * y + 1) % 3 * long..][..long]);
        let [above, here, below] = [2, 3, 4].map(|row| &colors[(2 * y + row) % 3 * long..][..long]);
        for (group, results) in row.chunks_mut(GROUP).enumerate() {
            let around = [above, here, below].map(|row| row[group * 6 * GROUP..].first_chunk::<{ 6 * GROUP + 3 }>());
            let [Some(above), Some(here), Some(below)] = around else { break };
            let around = [above, here, below];
            let sums = sums::<FIRST>(numbers, |point, input| around[input / 9][6 * point + input % 9]);
            results.iter_mut().zip(sums).for_each(|(result, sum)| result.0 = positive(sum));
        }
    }
}

#[inline(always)]
fn positive(block: [f32; LANES]) -> [f32; LANES] {
    block.map(|x| if x > 0.0 { x } else { 0.0 })
}

/// Every block of results is the sum of the first `INPUTS` channels of its point, each times 16 numbers.
#[inline(always)]
fn combine<const FROM: usize, const INPUTS: usize, const TO: usize>(from: &[[Lanes; FROM]], to: &mut [[Lanes; TO]], numbers: &[Lanes]) {
    for (from, to) in from.chunks(GROUP).zip(to.chunks_mut(GROUP)) {
        if let (Some(from), Some(to)) = (from.first_chunk(), to.first_chunk_mut()) {
            combine_group::<FROM, INPUTS, TO>(from, to, numbers);
            continue;
        }
        let mut points = [[Lanes::default(); FROM]; GROUP];
        let mut results = [[Lanes::default(); TO]; GROUP];
        points[..from.len()].copy_from_slice(from);
        combine_group::<FROM, INPUTS, TO>(&points, &mut results, numbers);
        to.copy_from_slice(&results[..to.len()]);
    }
}

#[inline(always)]
fn combine_group<const FROM: usize, const INPUTS: usize, const TO: usize>(
    from: &[[Lanes; FROM]; GROUP],
    to: &mut [[Lanes; TO]; GROUP],
    numbers: &[Lanes],
) {
    for (block, numbers) in numbers.chunks_exact(1 + INPUTS).take(TO).enumerate() {
        let sums = sums::<INPUTS>(numbers, |point, input| from[point][input / LANES % FROM].0[input % LANES]);
        for (to, sum) in to.iter_mut().zip(sums) {
            to[block].0 = sum;
        }
    }
}

/// The points are written one by one, because from a loop the compiler would make vectors of one channel of all of them.
#[inline(always)]
fn sums<const INPUTS: usize>(numbers: &[Lanes], x: impl Fn(usize, usize) -> f32) -> [[f32; LANES]; GROUP] {
    let start = numbers[0].0;
    let [mut a, mut b, mut c, mut d, mut e, mut f] = [start; GROUP];
    for (input, numbers) in numbers[1..].iter().enumerate().take(INPUTS) {
        add(&mut a, x(0, input), numbers);
        add(&mut b, x(1, input), numbers);
        add(&mut c, x(2, input), numbers);
        add(&mut d, x(3, input), numbers);
        add(&mut e, x(4, input), numbers);
        add(&mut f, x(5, input), numbers);
    }
    [a, b, c, d, e, f]
}

#[inline(always)]
fn add(sum: &mut [f32; LANES], x: f32, numbers: &Lanes) {
    for (sum, number) in sum.iter_mut().zip(&numbers.0) {
        *sum += x * number;
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn mix(from: &Map, to: &mut Map, numbers: &[Lanes], rows: &mut [Lanes], is_positive: bool) {
    match (from.deep, to.deep) {
        (1, 1) => mix_blocks::<1, 16, 1>(from, to, numbers, rows, is_positive),
        (1, 2) => mix_blocks::<1, 16, 2>(from, to, numbers, rows, is_positive),
        (2, 2) => mix_blocks::<2, 32, 2>(from, to, numbers, rows, is_positive),
        (2, 4) => mix_blocks::<2, 32, 4>(from, to, numbers, rows, is_positive),
        (4, 1) => mix_blocks::<4, 64, 1>(from, to, numbers, rows, is_positive),
        _ => mix_blocks::<4, 64, 4>(from, to, numbers, rows, is_positive),
    }
}

/// Only three rows of what the first convolution gives are kept, for the second one to read.
#[inline(always)]
fn mix_blocks<const FROM: usize, const INPUTS: usize, const TO: usize>(
    from: &Map,
    to: &mut Map,
    numbers: &[Lanes],
    rows: &mut [Lanes],
    is_positive: bool,
) {
    let (w, h, long) = (from.w, from.h, from.w + 2);
    let (points, inside) = numbers.split_at(TO * (1 + INPUTS));
    let inside = inside.as_chunks::<10>().0;
    // An empty point on both sides of every row, and a fourth row that stays empty.
    let rows = &mut rows.as_chunks_mut::<TO>().0[..4 * long];
    rows.fill([Lanes::default(); TO]);
    combine::<FROM, INPUTS, TO>(from.row(0).as_chunks().0, &mut rows[1..][..w], points);
    for (y, to) in to.points.as_chunks_mut::<TO>().0.chunks_exact_mut(w).take(h).enumerate() {
        if y + 1 < h {
            combine::<FROM, INPUTS, TO>(from.row(y + 1).as_chunks().0, &mut rows[(y + 1) % 3 * long + 1..][..w], points);
        }
        let above = if y > 0 { (y - 1) % 3 } else { 3 };
        let below = if y + 1 < h { (y + 1) % 3 } else { 3 };
        // The compiler has to know the length: with `windows(3)` alone finding faces takes a fifth longer.
        let [above, here, below] =
            [above, y % 3, below].map(|row| rows[row * long..][..long].windows(3).map(|three| three.first_chunk::<3>().unwrap()));
        for (to, ((above, here), below)) in to.iter_mut().zip(above.zip(here).zip(below)) {
            for (block, (to, numbers)) in to.iter_mut().zip(inside).enumerate() {
                let mut sum = numbers[0].0;
                for (points, numbers) in [above, here, below].into_iter().zip(numbers[1..].as_chunks::<3>().0) {
                    for (point, numbers) in points.iter().zip(numbers) {
                        for i in 0..LANES {
                            sum[i] += point[block].0[i] * numbers.0[i];
                        }
                    }
                }
                to.0 = if is_positive { positive(sum) } else { sum };
            }
        }
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn halve(from: &Map, to: &mut Map) {
    to.shape(from.w / 2, from.h / 2, from.deep);
    let deep = from.deep;
    for (y, to) in to.points.chunks_exact_mut(to.w * deep).take(to.h).enumerate() {
        let above = from.row(2 * y).chunks_exact(2 * deep);
        let below = from.row(2 * y + 1).chunks_exact(2 * deep);
        for (to, (above, below)) in to.chunks_exact_mut(deep).zip(above.zip(below)) {
            let (above, below) = (above.split_at(deep), below.split_at(deep));
            let four = above.0.iter().zip(above.1).zip(below.0.iter().zip(below.1));
            for (to, ((a, b), (c, d))) in to.iter_mut().zip(four) {
                for i in 0..LANES {
                    to.0[i] = higher(higher(a.0[i], b.0[i]), higher(c.0[i], d.0[i]));
                }
            }
        }
    }
}

/// `f32::max` also looks for what is no number, which takes longer.
#[inline(always)]
fn higher(a: f32, b: f32) -> f32 {
    if a > b {
        a
    } else {
        b
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn grow(from: &Map, kept: &Map, to: &mut Map) {
    to.shape(kept.w, kept.h, kept.deep);
    let deep = from.deep;
    for (y, to) in to.points.chunks_exact_mut(kept.w * deep).take(kept.h).enumerate() {
        let kept = kept.row(y).chunks_exact(2 * deep);
        for (to, (kept, from)) in to.chunks_exact_mut(2 * deep).zip(kept.zip(from.row(y / 2).chunks_exact(deep))) {
            for (to, (kept, from)) in to.iter_mut().zip(kept.iter().zip(from.iter().chain(from))) {
                for i in 0..LANES {
                    to.0[i] = kept.0[i] + from.0[i];
                }
            }
        }
    }
}

/// Every point of the map may be a face. Its 16 channels are: is it a face, is it a thing, the middle and the size of its box, and
/// the five marks.
fn look(map: &Map, apart: f32, least: f32, places: &mut Vec<Face>) {
    let share = |x: f32| 1.0 / (1.0 + (-x).exp());
    for row in 0..map.h {
        for (column, Lanes(point)) in map.row(row).iter().enumerate() {
            let score = (share(point[0]) * share(point[1])).sqrt();
            if score >= least {
                let place = |x: f32, y: f32| ((x + column as f32) * apart, (y + row as f32) * apart);
                let (x, y) = place(point[2], point[3]);
                let [w, h] = [point[4], point[5]].map(|side| side.exp() * apart);
                let marks = std::array::from_fn(|i| place(point[6 + 2 * i], point[7 + 2 * i]));
                places.push(Face { x: x - w / 2.0, y: y - h / 2.0, w, h, marks, score });
            }
        }
    }
}

/// The best place of every face, the best face first.
fn best(places: &mut Vec<Face>) -> Vec<Face> {
    places.sort_by(|a, b| b.score.total_cmp(&a.score));
    places.truncate(PLACES);
    let mut faces: Vec<Face> = vec![];
    for place in places {
        if faces.iter().all(|face| shared(face, place) <= SHARED) {
            faces.push(*place);
        }
    }
    faces
}

/// The part of the area of both boxes that they have in common. As in OpenCV, boxes are cut to whole points for this.
fn shared(a: &Face, b: &Face) -> f64 {
    let [a, b] = [a, b].map(|face| [face.x, face.y, face.w, face.h].map(|x| f64::from(x as i32)));
    let common = |i: usize| ((a[i] + a[i + 2]).min(b[i] + b[i + 2]) - a[i].max(b[i])).max(0.0);
    let both = common(0) * common(1);
    let all = a[2] * a[3] + b[2] * b[3] - both;
    if all > 0.0 {
        both / all
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 112 x 112 points of a portrait of Eileen Collins by NASA, which is in the public domain.
    const FACE: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/face.bgr"));
    const SIDE: usize = 112;

    /// A grey picture with the face in it, each time with its left upper corner, every how many points, and whether it is mirrored.
    fn picture(w: usize, h: usize, faces: &[(usize, usize, usize, bool)]) -> Vec<u8> {
        let mut bgr = vec![90; w * h * 3];
        for (left, top, step, is_mirrored) in faces {
            for (y, x) in (0..SIDE / step).flat_map(|y| (0..SIDE / step).map(move |x| (y, x))) {
                let column = if *is_mirrored { SIDE - 1 - x } else { x * step };
                let from = (y * step * SIDE + column) * 3;
                let to = ((top + y) * w + left + x) * 3;
                bgr[to..to + 3].copy_from_slice(&FACE[from..from + 3]);
            }
        }
        bgr
    }

    /// `known` is what OpenCV 5.1 says: the box, the marks and the score.
    fn compare(faces: &[Face], known: &[[f32; 15]]) {
        assert_eq!(faces.len(), known.len(), "{faces:?}");
        for (face, known) in faces.iter().zip(known) {
            let numbers = [face.x, face.y, face.w, face.h].into_iter().chain(face.marks.iter().flat_map(|(x, y)| [*x, *y]));
            for (number, known) in numbers.zip(known) {
                assert!((number - known).abs() < 0.02, "{face:?}, not {known}");
            }
            assert!((face.score - known[14]).abs() < 0.001, "{face:?}");
        }
    }

    const ALONE: [f32; 15] =
        [13.263, -3.081, 86.922, 108.664, 34.385, 35.432, 76.434, 35.554, 54.815, 57.801, 36.525, 72.557, 73.221, 72.652, 0.933];

    #[test]
    fn a_face_is_where_opencv_finds_it() {
        compare(&Finder::new().find(&Picture { w: SIDE, h: SIDE, bgr: FACE }, 0.6), &[ALONE]);
    }

    #[test]
    fn a_dark_face_is_found() {
        let bgr: Vec<u8> = FACE.iter().map(|x| x / 5).collect();
        let known = [12.984, 0.068, 85.905, 104.603, 33.777, 32.410, 75.442, 32.895, 53.716, 54.349, 36.047, 72.141, 71.365, 71.782, 0.930];
        compare(&Finder::new().find(&Picture { w: SIDE, h: SIDE, bgr: &bgr }, 0.6), &[known]);
    }

    #[test]
    fn several_faces_come_best_first() {
        let (w, h) = (333, 203);
        let bgr = picture(w, h, &[(3, 7, 1, false), (200, 90, 1, true), (60, 130, 2, false)]);
        let known = [
            [
                207.348, 86.382, 92.465, 109.206, 230.658, 120.975, 277.525, 121.201, 254.833, 144.951, 234.385, 164.055, 274.255, 162.522,
                0.935,
            ],
            [11.888, 3.653, 93.267, 108.730, 37.191, 39.808, 79.695, 40.499, 55.022, 62.181, 36.946, 76.726, 73.056, 80.858, 0.935],
            [65.436, 128.787, 45.913, 55.028, 76.766, 147.081, 100.622, 147.339, 87.277, 158.061, 76.767, 167.139, 96.618, 167.544, 0.920],
        ];
        compare(&Finder::new().find(&Picture { w, h, bgr: &bgr }, 0.6), &known);
    }

    #[test]
    fn a_picture_without_a_face_has_none() {
        let (w, h) = (320, 180);
        let slope: Vec<u8> = (0..w * h * 3).map(|i| (i / 3 % w * 255 / w) as u8).collect();
        let noise: Vec<u8> = (0..(w * h * 3) as u32).map(|i| (i.wrapping_mul(2_654_435_761).rotate_left(13) ^ i) as u8).collect();
        for bgr in [vec![0; w * h * 3], vec![255; w * h * 3], slope, noise] {
            assert_eq!(Finder::new().find(&Picture { w, h, bgr: &bgr }, 0.6), []);
        }
    }

    #[test]
    fn no_size_and_no_number_stops_it() {
        let mut finder = Finder::new();
        let sides = [1, 2, 3, 31, 32, 33, 64, 97];
        for (w, h) in sides.into_iter().flat_map(|w| sides.map(|h| (w, h))) {
            finder.find(&Picture { w, h, bgr: &FACE[..w * h * 3] }, 0.0);
        }
        for (w, h) in [(0, 0), (0, 5), (5, 0), (SIDE, SIDE + 1), (usize::MAX, usize::MAX), (usize::MAX, 1), (usize::MAX / 2 + 1, 2)] {
            assert_eq!(finder.find(&Picture { w, h, bgr: FACE }, 0.0), []);
        }
        let picture = Picture { w: SIDE, h: SIDE, bgr: FACE };
        for least in [f32::NAN, f32::INFINITY, 1.1] {
            assert_eq!(finder.find(&picture, least), []);
        }
        assert_eq!(finder.find(&picture, f32::NEG_INFINITY)[0], finder.find(&picture, 0.9)[0]);
    }

    #[test]
    fn what_was_seen_before_changes_nothing_and_the_buffers_stay() {
        let mut finder = Finder::new();
        let large = picture(500, 300, &[(100, 50, 1, false)]);
        finder.find(&Picture { w: 500, h: 300, bgr: &large }, 0.0);
        compare(&finder.find(&Picture { w: SIDE, h: SIDE, bgr: FACE }, 0.6), &[ALONE]);

        let places = |finder: &Finder| {
            let mut maps = [&finder.now, &finder.next, &finder.kept[0], &finder.kept[1]].map(|map| map.points.as_ptr());
            maps.sort();
            (maps, finder.rows.as_ptr(), finder.colors.as_ptr(), finder.places.as_ptr())
        };
        let mut finder = Finder::new();
        let once = finder.find(&Picture { w: 500, h: 300, bgr: &large }, 0.6);
        let before = places(&finder);
        for _ in 0..3 {
            assert_eq!(finder.find(&Picture { w: 500, h: 300, bgr: &large }, 0.6), once);
        }
        assert_eq!(places(&finder), before);
    }

    #[test]
    fn boxes_of_any_size_can_be_compared() {
        let face = |x: f32, w: f32, score: f32| Face { x, y: 0.0, w, h: 10.0, marks: [(0.0, 0.0); 5], score };
        let mut places = vec![
            face(0.0, 10.0, 0.5),
            face(2.0, 10.0, 0.9),
            face(8.0, 10.0, 0.7),
            face(f32::NEG_INFINITY, f32::INFINITY, 0.6),
            face(f32::NAN, f32::MAX, 0.4),
        ];
        let scores: Vec<f32> = best(&mut places).iter().map(|face| face.score).collect();
        assert_eq!(scores, [0.9, 0.7, 0.6, 0.4]);
    }
}
