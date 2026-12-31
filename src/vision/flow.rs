//! Pictures between two frames of a video, made by the movement in it, for slow motion.
//!
//! - `way` finds how everything moves from one frame to the other and back. It lays patches of 8 x 8 pixels of one frame over the
//!   other one, first in small copies, then in larger ones up to half the size (Fast Optical Flow using Dense Inverse Search). A
//!   patch starts at what its neighbours and the smaller copy found, and staying close to the neighbours costs less, so that flat
//!   places and patterns that repeat go with what is around them.
//! - Where the way there and the way back do not meet, something is hidden in one of the frames, or nothing fits. Such places take
//!   the move of the nearest place that is sure, and a step over an edge of the picture counts as a long way.
//! - `between` carries the moves of both frames to the moment that is wanted, fills what stays empty from around it, and looks up each
//!   pixel in both frames. What is seen in only one of them is taken from that one.
//! - Between two frames that do not belong together (a cut) nothing is made: the nearer one is shown.
//! - A picture of half the size has the mean of 2 x 2 pixels, so a move there is just half the move.
//! - Every processor adds up in the same order and nothing is multiplied and added in one go (`mul_add`), so all of them get the same
//!   bits. Only functions with `#[multiversion(…)]`, and what is inlined into them, are compiled for wide registers.

use std::array::from_fn;

use multiversion::multiversion;

/// How far a small copy goes on beyond its edges, with the values of the edge.
const PAD: usize = 16;
/// The smallest copy has more than half of this many pixels on its shorter side.
const LEAST: usize = 20;
const LEVELS: usize = 7;

/// Every cell of 4 x 4 pixels has a move. Its patch goes 2 pixels beyond it on each side.
const CELL: usize = 4;
const PATCH: usize = 8;
const BEYOND: usize = 2;
const AREA: f32 = (PATCH * PATCH) as f32;

/// So much of a difference that is the same in the whole patch is taken for a change of light.
const LIGHT: f32 = 0.75;
/// Holds a patch back that gives no reason to move, as one of a clear sky.
const STIFF: f32 = 16.0;
/// What a pixel of difference to a neighbour costs, in levels of grey, and the difference from which on it costs no more: things
/// may move apart.
const APART: f32 = 0.3;
const APART_MOST: f32 = 4.0;

/// A step over an edge of so many levels of grey is twice as long.
const EDGE: f32 = 14.0;
/// So many cells away a sure move is preferred to one that is not.
const DOUBT: f32 = 30.0;

/// Moves are kept in parts of a pixel of the whole picture, and how much is seen in parts of one.
const PARTS: f32 = 32.0;
const SEEN: usize = 256;

/// Two frames of which less than this part fits together are from different shots.
const TOGETHER: f32 = 0.12;

type Vector = [f32; 2];
type Patch = [[f32; PATCH]; PATCH];
/// x, y, how much of the second frame is in the mix, and the weight of all that.
type Sum = [f32; 4];

/// How everything moves between two frames, both ways.
pub struct Way {
    size: (usize, usize),
    /// For each 2 x 2 pixels of the first frame: x, y, and how much of it is seen in the second one too.
    there: Vec<[i16; 4]>,
    back: Vec<[i16; 4]>,
    /// The part of the picture that fits together.
    fits: f32,
}

impl Way {
    /// Whether the two frames are from one shot.
    pub fn is_together(&self) -> bool {
        self.fits >= TOGETHER
    }

    /// The part of the picture that fits together: 0.4 and more in one shot, 0.05 at most over a cut.
    pub fn fits(&self) -> f32 {
        self.fits
    }
}

/// The length of a yuv420p frame of this size, if there is such a frame.
fn length((w, h): (usize, usize)) -> Option<usize> {
    let is_right = w > 0 && h > 0 && w % 2 == 0 && h % 2 == 0;
    w.checked_mul(h).filter(|_| is_right)?.checked_mul(3).map(|n| n / 2)
}

/// Finds the way from frame `a` to frame `b`. Frames hold w * h bytes of Y, then U and V with a quarter of that each; w and h are even.
pub fn way(a: &[u8], b: &[u8], size: (usize, usize)) -> Way {
    if length(size).is_none_or(|n| a.len() != n || b.len() != n) {
        return Way { size: (0, 0), there: Vec::new(), back: Vec::new(), fits: 0.0 };
    }
    let (one, two) = (copies(a, size), copies(b, size));
    let (mut there, mut back) = (moves(&one, &two), moves(&two, &one));
    let (sure, sure_back) = (meeting(&there, &back), meeting(&back, &there));
    let fits = fitting(&there, &sure).min(fitting(&back, &sure_back));
    let small = 2.min(one.len() - 1);
    settle(&one[small], &mut there, &sure);
    settle(&two[small], &mut back, &sure_back);
    let (there, back) = (spread(&one[0], &two[0], &there), spread(&two[0], &one[0], &back));
    let half = (size.0 / 2, size.1 / 2);
    Way { size, there: seen(&there, &back, half), back: seen(&back, &there, half), fits }
}

/// Writes the frame at `share` between `a` (0) and `b` (1) to `out`.
pub fn between(way: &Way, a: &[u8], b: &[u8], size: (usize, usize), share: f32, out: &mut [u8]) {
    let is_right = way.size == size && length(size).is_some_and(|n| a.len() == n && b.len() == n && out.len() == n);
    let is_inside = share > 0.0 && share < 1.0;
    if !is_right || !is_inside || !way.is_together() {
        let near = if share >= 0.5 { b } else { a };
        let n = near.len().min(out.len());
        out[..n].copy_from_slice(&near[..n]);
        return;
    }
    let (w, h) = (size.0 / 2, size.1 / 2);
    let sums = carried(way, (w, h), share);
    let planes = |frame| {
        let (y, rest) = <[u8]>::split_at(frame, 4 * w * h);
        let (u, v) = rest.split_at(w * h);
        [Plane { px: y, w: 2 * w, h: 2 * h }, Plane { px: u, w, h }, Plane { px: v, w, h }]
    };
    let ([y, u, v], [next_y, next_u, next_v]) = (planes(a), planes(b));
    let (out_y, rest) = out.split_at_mut(4 * w * h);
    let (out_u, out_v) = rest.split_at_mut(w * h);
    large(&sums, [y, next_y], share, out_y);
    little(&sums, [[u, next_u], [v, next_v]], share, out_u, out_v);
}

// Small copies of the frames

/// The light of a frame, with `PAD` pixels more on each side.
struct Copy {
    w: usize,
    h: usize,
    long: usize,
    px: Vec<f32>,
}

impl Copy {
    fn new(w: usize, h: usize) -> Copy {
        let long = w + 2 * PAD;
        Copy { w, h, long, px: vec![0.0; long * (h + 2 * PAD)] }
    }

    /// The place in `px` of the pixel at `x`, `y`.
    #[inline(always)]
    fn at(&self, x: usize, y: usize) -> usize {
        (y + PAD) * self.long + x + PAD
    }

    #[inline(always)]
    fn row_mut(&mut self, y: usize) -> &mut [f32] {
        let at = self.at(0, y);
        &mut self.px[at..][..self.w]
    }

    /// Fills the pixels beyond the edges.
    fn extend(&mut self) {
        let (w, h, long) = (self.w, self.h, self.long);
        for row in self.px.chunks_exact_mut(long).skip(PAD).take(h) {
            let (first, last) = (row[PAD], row[PAD + w - 1]);
            row[..PAD].fill(first);
            row[PAD + w..].fill(last);
        }
        for y in 0..PAD {
            self.px.copy_within(PAD * long..(PAD + 1) * long, y * long);
            self.px.copy_within((PAD + h - 1) * long..(PAD + h) * long, (PAD + h + y) * long);
        }
    }

    /// The patch that begins at `x`, `y`, which may lie between the pixels. One that is far outside is moved to the edge.
    #[inline(always)]
    fn patch(&self, x: f32, y: f32) -> Patch {
        let x = (x + PAD as f32).max(0.0).min((self.w + 2 * PAD - PATCH - 2) as f32);
        let y = (y + PAD as f32).max(0.0).min((self.h + 2 * PAD - PATCH - 2) as f32);
        let (col, row) = (x as usize, y as usize);
        let (fx, fy) = (x - col as f32, y - row as f32);
        let [a, b, c, d] = [(1.0 - fx) * (1.0 - fy), fx * (1.0 - fy), (1.0 - fx) * fy, fx * fy];
        let part = &self.px[row * self.long + col..][..PATCH * self.long + PATCH + 1];
        let mut out = [[0.0; PATCH]; PATCH];
        for (i, out) in out.iter_mut().enumerate() {
            let (here, below) = (&part[i * self.long..][..PATCH + 1], &part[(i + 1) * self.long..][..PATCH + 1]);
            for j in 0..PATCH {
                out[j] = here[j] * a + here[j + 1] * b + below[j] * c + below[j + 1] * d;
            }
        }
        out
    }
}

/// Copies of half the size, a quarter and so on.
fn copies(frame: &[u8], (w, h): (usize, usize)) -> Vec<Copy> {
    let mut last = Copy::new(w / 2, h / 2);
    first_copy(frame, w, &mut last);
    last.extend();
    let mut copies = Vec::with_capacity(LEVELS);
    while copies.len() + 1 < LEVELS && last.w.min(last.h) > LEAST {
        let mut next = Copy::new(last.w.div_ceil(2), last.h.div_ceil(2));
        halve(&last, &mut next);
        next.extend();
        copies.push(std::mem::replace(&mut last, next));
    }
    copies.push(last);
    copies
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn first_copy(frame: &[u8], w: usize, to: &mut Copy) {
    for y in 0..to.h {
        let (one, two) = (&frame[2 * y * w..][..w], &frame[(2 * y + 1) * w..][..w]);
        for ((out, a), b) in to.row_mut(y).iter_mut().zip(one.as_chunks::<2>().0).zip(two.as_chunks::<2>().0) {
            *out = (a[0] as u16 + a[1] as u16 + b[0] as u16 + b[1] as u16) as f32 * 0.25;
        }
    }
}

/// A pixel is made of 4 x 4 with the weights 1 3 3 1.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn halve(from: &Copy, to: &mut Copy) {
    let mut sums = vec![0.0f32; from.long];
    for y in 0..to.h {
        let row = |i: usize| &from.px[(2 * y + PAD - 1 + i) * from.long..][..from.long];
        for (((sum, a), b), (c, d)) in sums.iter_mut().zip(row(0)).zip(row(1)).zip(row(2).iter().zip(row(3))) {
            *sum = (*a + *d) + 3.0 * (*b + *c);
        }
        let (left, right) = (sums[PAD - 1..].as_chunks::<2>().0, sums[PAD + 1..].as_chunks::<2>().0);
        for ((out, a), b) in to.row_mut(y).iter_mut().zip(left).zip(right) {
            *out = ((a[0] + b[1]) + 3.0 * (a[1] + b[0])) * (1.0 / 64.0);
        }
    }
}

// Moves

/// A move for each cell of a copy, in its pixels, and how badly its patch fits.
struct Field {
    cols: usize,
    rows: usize,
    moves: Vec<Vector>,
    error: Vec<f32>,
}

/// The patch that is looked for, with its slopes less their mean, and what makes a step of the differences.
struct Wanted {
    px: Patch,
    across: Patch,
    down: Patch,
    step: [f32; 3],
}

#[inline(always)]
fn total(lanes: [f32; PATCH]) -> f32 {
    let [a, b, c, d, e, f, g, h] = lanes;
    ((a + e) + (c + g)) + ((b + f) + (d + h))
}

/// How far apart two moves are.
#[inline(always)]
fn apart(a: Vector, b: Vector) -> f32 {
    (a[0] - b[0]).abs() + (a[1] - b[1]).abs()
}

impl Wanted {
    #[inline(always)]
    fn new(copy: &Copy, col: usize, row: usize) -> Wanted {
        let first = copy.at(col * CELL, row * CELL) - (BEYOND + 1) * (copy.long + 1);
        let row = |i: usize| &copy.px[first + i * copy.long..][..PATCH + 2];
        let none = [[0.0; PATCH]; PATCH];
        let mut wanted = Wanted { px: none, across: none, down: none, step: [0.0; 3] };
        let mut sums = [[0.0f32; PATCH]; 5];
        for i in 0..PATCH {
            let (above, here, below) = (row(i), row(i + 1), row(i + 2));
            for j in 0..PATCH {
                let across = (here[j + 2] - here[j]) * 0.5;
                let down = (below[j + 1] - above[j + 1]) * 0.5;
                wanted.px[i][j] = here[j + 1];
                wanted.across[i][j] = across;
                wanted.down[i][j] = down;
                sums[0][j] += across;
                sums[1][j] += down;
                sums[2][j] += across * across;
                sums[3][j] += across * down;
                sums[4][j] += down * down;
            }
        }
        let [x, y, xx, xy, yy] = sums.map(total);
        let (mean_x, mean_y) = (x / AREA, y / AREA);
        for i in 0..PATCH {
            for j in 0..PATCH {
                wanted.across[i][j] -= mean_x;
                wanted.down[i][j] -= mean_y;
            }
        }
        let (xx, xy, yy) = (xx - x * mean_x + STIFF, xy - x * mean_y, yy - y * mean_y + STIFF);
        let part = 1.0 / (xx * yy - xy * xy).max(STIFF);
        wanted.step = [yy * part, -xy * part, xx * part];
        wanted
    }

    /// How badly this patch fits, in levels of grey, and the step to where it might fit better.
    #[inline(always)]
    fn compare(&self, patch: &Patch) -> (f32, Vector) {
        let mut sums = [[0.0f32; PATCH]; 4];
        for i in 0..PATCH {
            for j in 0..PATCH {
                let off = patch[i][j] - self.px[i][j];
                sums[0][j] += off;
                sums[1][j] += off * off;
                sums[2][j] += off * self.across[i][j];
                sums[3][j] += off * self.down[i][j];
            }
        }
        let [off, square, x, y] = sums.map(total);
        let error = ((square - LIGHT * off * off / AREA) / AREA).max(0.0).sqrt();
        (error, [-(self.step[0] * x + self.step[1] * y), -(self.step[1] * x + self.step[2] * y)])
    }
}

/// The moves from one frame to the other, for the cells of the largest copy.
fn moves(one: &[Copy], two: &[Copy]) -> Field {
    let mut field = Field { cols: 1, rows: 1, moves: vec![[0.0; 2]], error: vec![0.0] };
    for (n, (one, two)) in one.iter().zip(two).enumerate().rev() {
        // The small copies cost next to nothing.
        let (passes, steps) = if n > 1 { (4, 10) } else { (2, 5) };
        field = search(one, two, &field, passes, steps);
    }
    field
}

/// Goes over all cells and back, `passes` times in all, and takes for each of them the best of the moves that are found around it.
/// This one is then improved in up to `steps` steps.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn search(one: &Copy, two: &Copy, coarse: &Field, passes: usize, steps: usize) -> Field {
    let (cols, rows) = (one.w.div_ceil(CELL), one.h.div_ceil(CELL));
    let mut field = Field { cols, rows, moves: vec![[0.0; 2]; cols * rows], error: vec![0.0; cols * rows] };
    for pass in 0..passes {
        for n in 0..cols * rows {
            let n = if pass % 2 == 0 { n } else { cols * rows - 1 - n };
            let (col, row) = (n % cols, n / cols);
            let (around, starts) = if pass == 0 { first_look(&field, coarse, col, row) } else { next_look(&field, col, row) };
            let cost = |to: Vector| {
                let [a, b, c, d] = around.map(|other| apart(to, other).min(APART_MOST));
                ((a + b) + (c + d)) * APART
            };
            let wanted = Wanted::new(one, col, row);
            let (x, y) = ((col * CELL) as f32 - BEYOND as f32, (row * CELL) as f32 - BEYOND as f32);
            let look = |to: Vector| wanted.compare(&two.patch(x + to[0], y + to[1]));

            let (mut best, mut least, mut error, mut step) = ([0.0; 2], f32::INFINITY, 0.0, [0.0; 2]);
            for (i, &start) in starts.iter().enumerate() {
                let fixed = cost(start);
                if fixed >= least || starts[..i].iter().any(|&other| apart(start, other) < 0.1) {
                    continue;
                }
                let (off, next) = look(start);
                if off + fixed < least {
                    (best, least, error, step) = (start, off + fixed, off, next);
                }
            }
            for _ in 0..steps {
                if step[0].abs() + step[1].abs() < 0.02 {
                    break;
                }
                let to = [best[0] + step[0].clamp(-2.0, 2.0), best[1] + step[1].clamp(-2.0, 2.0)];
                let (off, next) = look(to);
                let sum = off + cost(to);
                if sum >= least {
                    break;
                }
                (best, least, error, step) = (to, sum, off, next);
            }
            (field.moves[n], field.error[n]) = (best, error);
        }
    }
    field
}

/// The moves of the four neighbours that count, and those that are tried. In the first pass only the cells to the left and above are
/// known, and the smaller copy speaks for the others.
#[inline(always)]
fn first_look(field: &Field, coarse: &Field, col: usize, row: usize) -> ([Vector; 4], [Vector; 8]) {
    let n = row * field.cols + col;
    // The cell that holds this one, and the next one on the side on which this one lies.
    let sides = |at: usize, all: usize| {
        let own = (at / 2).min(all - 1);
        (own, if at % 2 == 1 { (own + 1).min(all - 1) } else { own.saturating_sub(1) })
    };
    let ((own_col, next_col), (own_row, next_row)) = (sides(col, coarse.cols), sides(row, coarse.rows));
    let at = |col: usize, row: usize| {
        let [x, y] = coarse.moves[row * coarse.cols + col];
        [x * 2.0, y * 2.0]
    };
    let own = at(own_col, own_row);
    let left = if col > 0 { field.moves[n - 1] } else { own };
    let above = if row > 0 { field.moves[n - field.cols] } else { own };
    let corner = if row > 0 && col + 1 < field.cols { field.moves[n - field.cols + 1] } else { own };
    let starts = [[0.0; 2], own, at(next_col, own_row), at(own_col, next_row), at(next_col, next_row), left, above, corner];
    ([left, above, own, own], starts)
}

#[inline(always)]
fn next_look(field: &Field, col: usize, row: usize) -> ([Vector; 4], [Vector; 8]) {
    let n = row * field.cols + col;
    let own = field.moves[n];
    let left = if col > 0 { field.moves[n - 1] } else { own };
    let above = if row > 0 { field.moves[n - field.cols] } else { own };
    let right = if col + 1 < field.cols { field.moves[n + 1] } else { own };
    let below = if row + 1 < field.rows { field.moves[n + field.cols] } else { own };
    ([left, above, right, below], [[0.0; 2], own, left, above, right, below, own, own])
}

/// How sure each cell is (0 to 1): the way back from where it went has to lead to it again.
fn meeting(there: &Field, back: &Field) -> Vec<f32> {
    let (cols, rows) = (there.cols, there.rows);
    let one = |(n, to): (usize, &Vector)| {
        let x = (n % cols) as f32 + to[0] / CELL as f32 + 0.5;
        let y = (n / cols) as f32 + to[1] / CELL as f32 + 0.5;
        if !(x >= 0.0 && y >= 0.0 && x < cols as f32 && y < rows as f32) {
            return 0.0;
        }
        let from = back.moves[y as usize * cols + x as usize];
        let slack = 0.5 + 0.05 * (to[0].abs() + to[1].abs());
        (2.0 - apart(*to, [-from[0], -from[1]]) / slack).clamp(0.0, 1.0)
    };
    there.moves.iter().enumerate().map(one).collect()
}

/// The part of the cells that are sure and also look the same.
fn fitting(field: &Field, sure: &[f32]) -> f32 {
    let good = |(sure, error): (&f32, &f32)| sure / (1.0 + (error / 12.0).powi(4));
    sure.iter().zip(&field.error).map(good).sum::<f32>() / sure.len() as f32
}

/// Gives cells that are not sure the move of the nearest sure one, and evens out what comes from different sides.
fn settle(light: &Copy, field: &mut Field, sure: &[f32]) {
    let (cols, rows) = (field.cols, field.rows);
    let longer = |a: usize, b: usize| {
        let off = light.px[light.at(a % cols, a / cols)] - light.px[light.at(b % cols, b / cols)];
        1.0 + off * off * (1.0 / (EDGE * EDGE))
    };
    let mut far: Vec<f32> = sure.iter().map(|sure| (1.0 - sure) * DOUBT).collect();
    for pass in 0..4 {
        let is_forward = pass % 2 == 0;
        for n in 0..cols * rows {
            let n = if is_forward { n } else { cols * rows - 1 - n };
            if far[n] == 0.0 {
                continue;
            }
            let (col, row) = (n % cols, n / cols);
            for (x, y, long) in [(-1, 0, 1.0), (0, -1, 1.0), (-1, -1, 1.4), (1, -1, 1.4)] {
                let (x, y) = if is_forward { (x, y) } else { (-x, -y) };
                let Some(m) = beside(col, row, (x, y), (cols, rows)) else { continue };
                let through = far[m] + long * longer(m, n);
                if through < far[n] {
                    far[n] = through;
                    field.moves[n] = field.moves[m];
                }
            }
        }
    }
    let unsure: Vec<usize> = (0..cols * rows).filter(|&n| sure[n] < 1.0).collect();
    for _ in 0..4 {
        let evened = unsure.iter().map(|&n| {
            let mut sums = [0.0f32; 3];
            for (x, y) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (0, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                let Some(m) = beside(n % cols, n / cols, (x, y), (cols, rows)) else { continue };
                let weight = 1.0 / longer(m, n);
                let [x, y] = field.moves[m];
                sums = [sums[0] + x * weight, sums[1] + y * weight, sums[2] + weight];
            }
            let own = field.moves[n];
            let part = (1.0 - sure[n]) / sums[2];
            [own[0] * sure[n] + sums[0] * part, own[1] * sure[n] + sums[1] * part]
        });
        let evened: Vec<Vector> = evened.collect();
        for (&n, to) in unsure.iter().zip(evened) {
            field.moves[n] = to;
        }
    }
}

/// The number of a cell beside another one.
#[inline(always)]
fn beside(col: usize, row: usize, (x, y): (isize, isize), (cols, rows): (usize, usize)) -> Option<usize> {
    let (col, row) = (col.checked_add_signed(x)?, row.checked_add_signed(y)?);
    (col < cols && row < rows).then(|| row * cols + col)
}

/// The weights of a patch, which make one from cell to cell.
const TENT: [f32; PATCH] = [0.125, 0.375, 0.625, 0.875, 0.875, 0.625, 0.375, 0.125];

/// Gives each pixel of the largest copy a move of its own, in pixels of the whole picture: the mean of the up to four patches that
/// hold it, mostly of those that fit in just this pixel. That makes the edges of things.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn spread(one: &Copy, two: &Copy, field: &Field) -> Vec<Vector> {
    let long = one.w + 2 * PATCH;
    let all = long * (one.h + 2 * PATCH);
    let (mut x, mut y, mut weights) = (vec![0.0f32; all], vec![0.0f32; all], vec![0.0f32; all]);
    for (n, &to) in field.moves.iter().enumerate() {
        let (left, top) = (n % field.cols * CELL, n / field.cols * CELL);
        let there = two.patch(left as f32 - BEYOND as f32 + to[0], top as f32 - BEYOND as f32 + to[1]);
        let first = one.at(left, top) - BEYOND * (one.long + 1);
        let mut squares = [[0.0f32; PATCH]; PATCH];
        let mut sum = [0.0f32; PATCH];
        for i in 0..PATCH {
            let here = &one.px[first + i * one.long..][..PATCH];
            for j in 0..PATCH {
                let off = there[i][j] - here[j];
                squares[i][j] = off * off;
                sum[j] += off * off;
            }
        }
        // Where the patch does not fit at all, single pixels say nothing.
        let calm = 16.0 + 2.0 * total(sum) / AREA;
        for i in 0..PATCH {
            let at = (top + PATCH - BEYOND + i) * long + left + PATCH - BEYOND;
            let (x, y, weights) = (&mut x[at..][..PATCH], &mut y[at..][..PATCH], &mut weights[at..][..PATCH]);
            for j in 0..PATCH {
                let weight = TENT[i] * TENT[j] / (calm + squares[i][j]);
                x[j] += to[0] * weight;
                y[j] += to[1] * weight;
                weights[j] += weight;
            }
        }
    }
    let mut out = vec![[0.0f32; 2]; one.w * one.h];
    for (row, out) in out.chunks_exact_mut(one.w).enumerate() {
        let at = (row + PATCH) * long + PATCH;
        for (((out, x), y), weight) in out.iter_mut().zip(&x[at..]).zip(&y[at..]).zip(&weights[at..]) {
            let part = 2.0 / weight;
            *out = [x * part, y * part];
        }
    }
    out
}

/// Adds to each move how much of the pixel is seen in the other frame, by whether the way back meets it.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn seen(there: &[Vector], back: &[Vector], (w, h): (usize, usize)) -> Vec<[i16; 4]> {
    let mut out = vec![[0i16; 4]; w * h];
    for (row, (out, there)) in out.chunks_exact_mut(w).zip(there.chunks_exact(w)).enumerate() {
        for (col, (out, &[x, y])) in out.iter_mut().zip(there).enumerate() {
            let (to_x, to_y) = (col as f32 + x * 0.5 + 0.5, row as f32 + y * 0.5 + 0.5);
            let mut seen = 0.0;
            if to_x >= 0.0 && to_y >= 0.0 && to_x < w as f32 && to_y < h as f32 {
                let from = back[(to_y as i32 as usize * w + to_x as i32 as usize).min(back.len() - 1)];
                let slack = 1.4 + 0.07 * (x.abs() + y.abs());
                seen = (2.0 - apart([x, y], [-from[0], -from[1]]) / slack).clamp(0.0, 1.0);
            }
            let parts = |x: f32| signed((x * PARTS).clamp(-32_000.0, 32_000.0)) as i16;
            *out = [parts(x), parts(y), whole(seen * SEEN as f32) as i16, 0];
        }
    }
    out
}

// The picture in between

/// The moves at the moment `share`, with one more pixel on each side: x, y and the part of the second frame in the mix.
fn carried(way: &Way, (w, h): (usize, usize), share: f32) -> Vec<Sum> {
    let (cols, rows) = (w + 2, h + 2);
    let mut sums = vec![[0.0f32; 4]; cols * rows];
    carry(&way.there, w, share, 1.0, &mut sums);
    carry(&way.back, w, 1.0 - share, -1.0, &mut sums);
    fill(&mut sums, cols, rows, share);
    sums
}

/// Lays the moves of one frame where they are after `part` of their way, each on the four pixels around its place.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn carry(moves: &[[i16; 4]], w: usize, part: f32, sign: f32, sums: &mut [Sum]) {
    let cols = w + 2;
    let (right, bottom) = ((cols - 1) as f32, (sums.len() / cols - 1) as f32);
    // What is seen in this frame alone is taken from it alone, and gives way to what is seen in both. The nearer frame knows better.
    let kinds: Vec<[f32; 3]> = (0..=SEEN)
        .map(|seen| {
            let seen = seen as f32 / SEEN as f32;
            let other = part * seen / (1.0 - part + part * seen).max(1e-6);
            let weight = (0.02 + seen * seen) * (1.001 - part);
            [weight * sign / PARTS, weight * if sign > 0.0 { other } else { 1.0 - other }, weight]
        })
        .collect();
    let scale = part * 0.5 / PARTS;
    for (row, moves) in moves.chunks_exact(w).enumerate() {
        for (col, &[x, y, seen, _]) in moves.iter().enumerate() {
            let (x, y) = (x as f32, y as f32);
            let (to_x, to_y) = ((col + 1) as f32 + x * scale, (row + 1) as f32 + y * scale);
            if !(to_x >= 0.0 && to_y >= 0.0 && to_x < right && to_y < bottom) {
                continue;
            }
            let (left, top) = (to_x as i32, to_y as i32);
            let (fx, fy) = (to_x - left as f32, to_y - top as f32);
            let [step, second, weight] = kinds[(seen as usize).min(SEEN)];
            let one = [x * step, y * step, second, weight];
            let at = top as usize * cols + left as usize;
            for (at, k) in [(at, 1.0 - fy), (at + cols, fy)] {
                let Some([left, right]) = sums[at..].first_chunk_mut::<2>() else { continue };
                let (k_left, k_right) = (k * (1.0 - fx), k * fx);
                for i in 0..4 {
                    left[i] += one[i] * k_left;
                    right[i] += one[i] * k_right;
                }
            }
        }
    }
}

/// So much weight has what lies around a pixel, against 1 for a move that is sure and ends just there.
const AROUND: f32 = 0.3;

/// Divides the sums by their weights. Where little or nothing arrived, smaller and smaller copies of them help.
fn fill(sums: &mut [Sum], cols: usize, rows: usize, share: f32) {
    let mut around = vec![[0.0, 0.0, share, 0.0]];
    let (mut half_cols, mut half_rows) = (1, 1);
    if cols > 1 || rows > 1 {
        (half_cols, half_rows) = (cols.div_ceil(2), rows.div_ceil(2));
        around = vec![[0.0f32; 4]; half_cols * half_rows];
        gather(sums, cols, &mut around, half_cols);
        fill(&mut around, half_cols, half_rows, share);
    }
    divide(sums, cols, &around, half_cols, half_rows);
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn gather(sums: &[Sum], cols: usize, to: &mut [Sum], half_cols: usize) {
    for (row, sums) in sums.chunks_exact(cols).enumerate() {
        let to = &mut to[row / 2 * half_cols..][..half_cols];
        for (to, pair) in to.iter_mut().zip(sums.chunks(2)) {
            for sum in pair {
                for i in 0..4 {
                    to[i] += sum[i];
                }
            }
        }
    }
}

#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn divide(sums: &mut [Sum], cols: usize, around: &[Sum], half_cols: usize, half_rows: usize) {
    // A row of the smaller copy, with one more at each end.
    let mut line = vec![[0.0f32; 4]; half_cols + 2];
    for (row, sums) in sums.chunks_exact_mut(cols).enumerate() {
        let own = row / 2;
        let next = if row % 2 == 1 { (own + 1).min(half_rows - 1) } else { own.saturating_sub(1) };
        let (own, next) = (&around[own * half_cols..][..half_cols], &around[next * half_cols..][..half_cols]);
        for ((line, own), next) in line[1..].iter_mut().zip(own).zip(next) {
            *line = from_fn(|i| (own[i] * 0.75 + next[i] * 0.25) * AROUND);
        }
        (line[0], line[half_cols + 1]) = (line[1], line[half_cols]);
        for (col, sum) in sums.iter_mut().enumerate() {
            let (own, next) = (&line[col / 2 + 1], &line[col / 2 + col % 2 * 2]);
            let part = 1.0 / (sum[3] + AROUND);
            *sum = from_fn(|i| (sum[i] + (own[i] * 0.75 + next[i] * 0.25)) * part);
        }
    }
}

/// So many pixels are looked up in one go.
const RUN: usize = 16;
/// A place that lies less than this many pixels outside the four around the others is taken for the edge of them.
const SLIP: f32 = 1.0 / 32.0;

type Run = [f32; RUN];

/// A plane of a frame.
#[derive(Clone, Copy)]
struct Plane<'a> {
    px: &'a [u8],
    w: usize,
    h: usize,
}

/// The columns that are read for a run, one before it and the rest behind it. Three would do, but eight are read in one go.
const COLUMNS: usize = RUN + 8;

/// Where the pixels of a run lie in a frame: the pixel to the left and above, and the weights of the four around the place in each
/// direction. Those of the rows are meant for columns, which take them from the pixel beside them.
struct Places {
    /// All pixels keep their distance, so that `cols` and `rows` of the first one say it for all.
    is_together: bool,
    cols: [i32; RUN],
    rows: [i32; RUN],
    across: [Run; 4],
    down: [[f32; COLUMNS]; 4],
}

/// Rounds a number from 0 to 8 million. `as` also checks for numbers that do not fit, which keeps a loop from being fast.
#[inline(always)]
fn whole(x: f32) -> u32 {
    (x + 8_388_608.0).to_bits() & 0x7f_ffff
}

/// The same for a whole number between -4 and 4 million.
#[inline(always)]
fn signed(x: f32) -> i32 {
    const MIDDLE: f32 = 12_582_912.0;
    (x + MIDDLE).to_bits() as i32 - MIDDLE.to_bits() as i32
}

/// The weights of the four pixels around a place between the two in the middle (Catmull-Rom).
#[inline(always)]
fn weights<const N: usize>(parts: &[f32; N]) -> [[f32; N]; 4] {
    let mut out = [[0.0; N]; 4];
    for i in 0..N {
        // Rounded to 1/1024. The third power of a much smaller part is a number that processors need a hundred times as long for.
        let x = (parts[i] + 8192.0) - 8192.0;
        let (xx, xxx) = (x * x, x * x * x);
        out[0][i] = (2.0 * xx - xxx - x) * 0.5;
        out[1][i] = (3.0 * xxx - 5.0 * xx + 2.0) * 0.5;
        out[2][i] = (4.0 * xx - 3.0 * xxx + x) * 0.5;
        out[3][i] = (xxx - xx) * 0.5;
    }
    out
}

#[inline(always)]
fn columns(parts: &Run) -> [f32; COLUMNS] {
    let mut out = [parts[RUN - 1]; COLUMNS];
    out[0] = parts[0];
    out[1..=RUN].copy_from_slice(parts);
    out
}

/// The least and the most of these.
#[inline(always)]
fn ends(ways: &Run) -> [f32; 2] {
    let (mut least, mut most) = (*ways, *ways);
    // Each half with the other one, then their halves: this can be done in few steps, one after the other cannot.
    for half in [8, 4, 2, 1] {
        for i in 0..half {
            least[i] = if least[i + half] < least[i] { least[i + half] } else { least[i] };
            most[i] = if most[i + half] > most[i] { most[i + half] } else { most[i] };
        }
    }
    [least[0], most[0]]
}

/// The whole pixel that all ways between these ends have to their left, if there is one.
#[inline(always)]
fn together([one, other]: [f32; 2]) -> Option<f32> {
    let (least, most) = if one < other { (one, other) } else { (other, one) };
    let whole = (least + SLIP).floor();
    (most - whole <= 1.0 + SLIP).then_some(whole)
}

impl Places {
    /// The places of the pixels from `x` on in row `y`, after `part` of their moves, which lie between `ends`.
    #[inline(always)]
    fn new((x, y): (usize, usize), moves: [&Run; 2], ends: [[f32; 2]; 2], part: f32) -> Places {
        let (mut cols, mut rows, mut right, mut below) = ([0; RUN], [0; RUN], [0.0; RUN], [0.0; RUN]);
        let scaled = |[least, most]: [f32; 2]| [least * part, most * part];
        if let (Some(col), Some(row)) = (together(scaled(ends[0])), together(scaled(ends[1]))) {
            for i in 0..RUN {
                right[i] = (moves[0][i] * part - col).clamp(0.0, 1.0);
                below[i] = (moves[1][i] * part - row).clamp(0.0, 1.0);
            }
            (cols[0], rows[0]) = (x as i32 + signed(col), y as i32 + signed(row));
            return Places { is_together: true, cols, rows, across: weights(&right), down: weights(&columns(&below)) };
        }
        for i in 0..RUN {
            let (to_x, to_y) = (moves[0][i] * part, moves[1][i] * part);
            let (col, row) = (to_x.floor(), to_y.floor());
            (right[i], below[i]) = (to_x - col, to_y - row);
            (cols[i], rows[i]) = ((x + i) as i32 + signed(col), y as i32 + signed(row));
        }
        Places { is_together: false, cols, rows, across: weights(&right), down: weights(&columns(&below)) }
    }
}

impl Plane<'_> {
    #[inline(always)]
    fn look(&self, places: &Places) -> Run {
        let (w, h) = (self.w as i32, self.h as i32);
        let (col, row) = (places.cols[0], places.rows[0]);
        if places.is_together && col >= 1 && row >= 1 && col + COLUMNS as i32 - 1 <= w && row + 3 <= h {
            return self.look_together(places);
        }
        if places.is_together {
            return self.look_at_edge(places);
        }
        let (mut left, mut right, mut top, mut bottom) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
        for i in 0..RUN {
            (left, right) = (left.min(places.cols[i]), right.max(places.cols[i]));
            (top, bottom) = (top.min(places.rows[i]), bottom.max(places.rows[i]));
        }
        if left < 1 || top < 1 || right + 3 > w || bottom + 3 > h {
            return self.look_at_edge(places);
        }
        self.look_apart(places)
    }

    #[inline(always)]
    fn look_together(&self, places: &Places) -> Run {
        let first = (places.rows[0] - 1) as usize * self.w + (places.cols[0] - 1) as usize;
        let mut line = [0.0f32; COLUMNS];
        for (row, down) in places.down.iter().enumerate() {
            // The numbers of a copy are made wide in one go, those of a slice one by one.
            let mut px = [0u8; COLUMNS];
            px.copy_from_slice(&self.px[first + row * self.w..][..COLUMNS]);
            for i in 0..COLUMNS {
                line[i] += px[i] as i32 as f32 * down[i];
            }
        }
        let mut out = [0.0; RUN];
        let [a, b, c, d] = &places.across;
        for i in 0..RUN {
            out[i] = (line[i] * a[i] + line[i + 1] * b[i]) + (line[i + 2] * c[i] + line[i + 3] * d[i]);
        }
        out
    }

    #[inline(always)]
    fn look_apart(&self, places: &Places) -> Run {
        let mut out = [0.0; RUN];
        let (across, down) = (&places.across, &places.down);
        for i in 0..RUN {
            let part = &self.px[(places.rows[i] - 1) as usize * self.w + (places.cols[i] - 1) as usize..];
            let mut line = [0.0f32; 4];
            for (row, down) in down.iter().enumerate() {
                let px = part[row * self.w..].first_chunk::<4>().map_or([0.0; 4], |px| px.map(|px| px as f32));
                for k in 0..4 {
                    line[k] += px[k] * down[i + 1];
                }
            }
            out[i] = (line[0] * across[0][i] + line[1] * across[1][i]) + (line[2] * across[2][i] + line[3] * across[3][i]);
        }
        out
    }

    /// The same for places that may lie outside: there the edge goes on.
    #[inline(never)]
    fn look_at_edge(&self, places: &Places) -> Run {
        from_fn(|i| {
            let (first_col, first_row) = match places.is_together {
                true => (places.cols[0] + i as i32 - 1, places.rows[0] - 1),
                false => (places.cols[i] - 1, places.rows[i] - 1),
            };
            let mut sum = 0.0;
            for (row, down) in (first_row..).zip(&places.down) {
                let row = row.clamp(0, self.h as i32 - 1) as usize * self.w;
                for (col, across) in (first_col..).zip(&places.across) {
                    sum += self.px[row + col.clamp(0, self.w as i32 - 1) as usize] as f32 * across[i] * down[i + 1];
                }
            }
            sum
        })
    }
}

/// The moves of a row of pixels, each part in a line of its own. Its length is a multiple of `RUN`.
struct Line([Vec<f32>; 3]);

impl Line {
    fn new(w: usize) -> Line {
        Line(from_fn(|_| vec![0.0; w.next_multiple_of(RUN)]))
    }

    #[inline(always)]
    fn run(&self, n: usize) -> [&Run; 3] {
        const NONE: Run = [0.0; RUN];
        let [x, y, second] = &self.0;
        let at = n * RUN;
        [x[at..].first_chunk().unwrap_or(&NONE), y[at..].first_chunk().unwrap_or(&NONE), second[at..].first_chunk().unwrap_or(&NONE)]
    }
}

/// Makes the row `y` of some planes that have the same moves.
#[inline(always)]
fn row<const N: usize>(planes: &[[Plane; 2]; N], y: usize, line: &Line, parts: [f32; 2], out: [&mut [u8]; N]) {
    let mut out = out;
    let w = planes[0][0].w;
    for (n, x) in (0..w).step_by(RUN).enumerate() {
        let [to_x, to_y, second] = line.run(n);
        let (moves, ends) = ([to_x, to_y], [ends(to_x), ends(to_y)]);
        let (first_places, second_places) = (Places::new((x, y), moves, ends, parts[0]), Places::new((x, y), moves, ends, parts[1]));
        for ([a, b], out) in planes.iter().zip(&mut out) {
            let (one, two) = (a.look(&first_places), b.look(&second_places));
            let mut mixed = [0u8; RUN];
            for i in 0..RUN {
                mixed[i] = whole((one[i] + (two[i] - one[i]) * second[i]).clamp(0.0, 255.0)) as u8;
            }
            let long = RUN.min(w - x);
            out[x..x + long].copy_from_slice(&mixed[..long]);
        }
    }
}

/// Makes the plane of Y, which has two rows and two columns for each one of `sums`: the moves of its pixels lie in between.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn large(sums: &[Sum], planes: [Plane; 2], share: f32, out: &mut [u8]) {
    let w = planes[0].w;
    let cols = w / 2 + 2;
    let mut cells: [Vec<f32>; 3] = from_fn(|_| vec![0.0; cols]);
    let mut line = Line::new(w);
    for (y, out) in out.chunks_exact_mut(w).enumerate() {
        let own = y / 2 + 1;
        let next = if y % 2 == 1 { own + 1 } else { own - 1 };
        let (own, next) = (&sums[own * cols..][..cols], &sums[next * cols..][..cols]);
        for (i, (cells, line)) in cells.iter_mut().zip(&mut line.0).enumerate() {
            for ((cell, own), next) in cells.iter_mut().zip(own).zip(next) {
                *cell = own[i] * 0.75 + next[i] * 0.25;
            }
            for ((out, left), (own, right)) in line.as_chunks_mut::<2>().0.iter_mut().zip(&*cells).zip(cells[1..].iter().zip(&cells[2..])) {
                *out = [own * 0.75 + left * 0.25, own * 0.75 + right * 0.25];
            }
        }
        row(&[planes], y, &line, [-share, 1.0 - share], [out]);
    }
}

/// Makes the planes of U and V, which have the size of `sums`.
#[multiversion(targets("x86_64+avx512f+avx512bw+avx512vl+avx2", "x86_64+avx2", "x86_64+sse4.1"))]
fn little(sums: &[Sum], planes: [[Plane; 2]; 2], share: f32, u: &mut [u8], v: &mut [u8]) {
    let w = planes[0][0].w;
    let mut line = Line::new(w);
    for (y, (u, v)) in u.chunks_exact_mut(w).zip(v.chunks_exact_mut(w)).enumerate() {
        for (i, line) in line.0.iter_mut().enumerate() {
            for (out, sum) in line.iter_mut().zip(&sums[(y + 1) * (w + 2) + 1..][..w]) {
                *out = sum[i];
            }
        }
        row(&planes, y, &line, [-share * 0.5, (1.0 - share) * 0.5], [u, v]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (usize, usize) = (320, 192);

    /// Spots of light, without the sine of the system, which is not the same everywhere.
    fn texture(x: f32, y: f32, seed: u32) -> f32 {
        let corner = |x: f32, y: f32| {
            let n =
                (x as i32 as u32).wrapping_mul(0x9E37_79B1) ^ (y as i32 as u32).wrapping_mul(0x85EB_CA77) ^ seed.wrapping_mul(0xC2B2_AE3D);
            let n = (n ^ n >> 15).wrapping_mul(0x2C1B_3C6D);
            ((n ^ n >> 12) >> 8 & 255) as f32
        };
        let mut sum = 0.0;
        for (long, part) in [(23.0, 0.6), (9.0, 0.4)] {
            let (x, y) = (x / long + 100.0, y / long + 100.0);
            let (left, top) = (x.floor(), y.floor());
            let soft = |x: f32| x * x * x * (x * (x * 6.0 - 15.0) + 10.0);
            let (fx, fy) = (soft(x - left), soft(y - top));
            let above = corner(left, top) * (1.0 - fx) + corner(left + 1.0, top) * fx;
            let below = corner(left, top + 1.0) * (1.0 - fx) + corner(left + 1.0, top + 1.0) * fx;
            sum += (above * (1.0 - fy) + below * fy) * part;
        }
        sum
    }

    fn frame((w, h): (usize, usize), light: impl Fn(f32, f32) -> f32) -> Vec<u8> {
        let plane = |w: usize, h: usize, step: f32, part: f32| {
            let light = &light;
            (0..w * h).map(move |n| (light((n % w) as f32 * step, (n / w) as f32 * step) * part + 0.5) as u8).collect::<Vec<u8>>()
        };
        [plane(w, h, 1.0, 1.0), plane(w / 2, h / 2, 2.0, 0.5), plane(w / 2, h / 2, 2.0, 0.8)].concat()
    }

    fn made(a: &[u8], b: &[u8], size: (usize, usize), share: f32) -> Vec<u8> {
        let mut out = vec![0; a.len()];
        between(&way(a, b, size), a, b, size, share, &mut out);
        out
    }

    /// The root of the mean square of the differences, without the edges.
    fn error(a: &[u8], b: &[u8]) -> f32 {
        let (w, h) = SIZE;
        let inner = (0..w * h).filter(|n| (24..w - 24).contains(&(n % w)) && (24..h - 24).contains(&(n / w)));
        let squares: Vec<f32> = inner.map(|n| (a[n] as f32 - b[n] as f32).powi(2)).collect();
        (squares.iter().sum::<f32>() / squares.len() as f32).sqrt()
    }

    #[test]
    fn the_ends_are_the_frames_themselves() {
        let (a, b) = (frame(SIZE, |x, y| texture(x, y, 1)), frame(SIZE, |x, y| texture(x - 7.0, y, 1)));
        assert!(made(&a, &b, SIZE, 0.0) == a);
        assert!(made(&a, &b, SIZE, 1.0) == b);
        assert!(made(&a, &b, SIZE, f32::NAN) == a);
        assert!(made(&a, &a, SIZE, 0.3) == a, "what stands still stays as it is");
    }

    #[test]
    fn a_move_is_found_to_a_tenth_of_a_pixel() {
        for (x, y) in [(0.4, 0.0), (5.3, -2.6), (-31.7, 12.2)] {
            let (a, b) = (frame(SIZE, |px, py| texture(px, py, 2)), frame(SIZE, |px, py| texture(px - x, py - y, 2)));
            let way = way(&a, &b, SIZE);
            assert!(way.is_together());
            let (w, h) = (SIZE.0 / 2, SIZE.1 / 2);
            let inner = (0..w * h).filter(|n| (24..w - 24).contains(&(n % w)) && (16..h - 16).contains(&(n / w)));
            let mut off: Vec<f32> =
                inner.map(|n| (way.there[n][0] as f32 / PARTS - x).abs().max((way.there[n][1] as f32 / PARTS - y).abs())).collect();
            off.sort_by(f32::total_cmp);
            assert!(off[off.len() * 95 / 100] < 0.1, "{x} {y}: {}", off[off.len() * 95 / 100]);
            let true_one = frame(SIZE, |px, py| texture(px - x * 0.3, py - y * 0.3, 2));
            let mut out = vec![0; a.len()];
            between(&way, &a, &b, SIZE, 0.3, &mut out);
            assert!(error(&out, &true_one) < 1.5, "{x} {y}: {}", error(&out, &true_one));
        }
    }

    #[test]
    fn a_thing_moves_before_its_background() {
        let at = |t: f32| {
            frame(SIZE, |x, y| {
                let (left, top) = (90.0 + 30.0 * t, 60.0 + 8.0 * t);
                let is_thing = (left..left + 90.0).contains(&x) && (top..top + 70.0).contains(&y);
                if is_thing {
                    texture(x - left, y - top, 4)
                } else {
                    texture(x + 9.0 * t, y, 3) * 0.6
                }
            })
        };
        let (a, b, middle) = (at(0.0), at(1.0), at(0.5));
        let blend: Vec<u8> = a.iter().zip(&b).map(|(a, b)| ((*a as u16 + *b as u16) / 2) as u8).collect();
        let (made, blend) = (error(&made(&a, &b, SIZE, 0.5), &middle), error(&blend, &middle));
        assert!(made < blend * 0.4, "{made} {blend}");
    }

    #[test]
    fn light_may_change() {
        let at = |t: f32| frame(SIZE, |x, y| texture(x - 12.0 * t, y, 5) * (1.0 - 0.2 * t));
        let made = made(&at(0.0), &at(1.0), SIZE, 0.5);
        assert!(error(&made, &at(0.5)) < 2.0, "{}", error(&made, &at(0.5)));
    }

    #[test]
    fn a_cut_shows_the_nearer_frame() {
        let (a, b) = (frame(SIZE, |x, y| texture(x, y, 6)), frame(SIZE, |x, y| 255.0 - texture(x, y, 7) * 0.7));
        assert!(!way(&a, &b, SIZE).is_together());
        assert!(made(&a, &b, SIZE, 0.4) == a);
        assert!(made(&a, &b, SIZE, 0.6) == b);
    }

    #[test]
    fn odd_and_tiny_sizes_and_wrong_lengths_do_no_harm() {
        for size in [(2, 2), (2, 34), (16, 2), (6, 4), (18, 10), (34, 50), (130, 6)] {
            let (a, b) = (frame(size, |x, y| texture(x, y, 8)), frame(size, |x, y| texture(x - 1.0, y, 8)));
            for share in [0.1, 0.5, 0.9] {
                assert_eq!(made(&a, &b, size, share).len(), a.len());
            }
            let flat = vec![90; a.len()];
            assert!(made(&flat, &flat, size, 0.5) == flat);
        }
        let (a, b) = (vec![1; 54], vec![2; 54]);
        for size in [(0, 0), (7, 5), (5, 6), (6, 5), (8, 6), (usize::MAX, 2), (usize::MAX - 1, 4)] {
            assert!(made(&a, &b, size, 0.4) == a);
            assert!(made(&a, &b, size, 0.6) == b);
        }
        let right = way(&a, &b, (6, 6));
        let mut short = vec![0; 20];
        between(&right, &a, &b, (6, 6), 0.4, &mut short);
        assert!(short == a[..20]);
        let mut long = vec![0; 60];
        between(&right, &a, &b[..50], (6, 6), 0.6, &mut long);
        assert!(long[..50] == b[..50]);
        between(&right, &a, &b, (12, 3), 0.4, &mut long);
        between(&right, &[], &[], (6, 6), 0.4, &mut []);
    }

    /// The number was made with AVX-512, AVX2, SSE4.1 and without any of them.
    #[test]
    fn all_processors_make_the_same_picture() {
        let at = |t: f32| {
            frame(SIZE, |x, y| {
                if (x - 160.0 - 25.0 * t).abs() < 50.0 {
                    texture(x - 25.0 * t, y, 9)
                } else {
                    texture(x + 6.0 * t, y * (1.0 + 0.05 * t), 3)
                }
            })
        };
        let made = made(&at(0.0), &at(1.0), SIZE, 0.37);
        let sum = made.iter().fold(0xCBF2_9CE4_8422_2325u64, |sum, &px| (sum ^ px as u64).wrapping_mul(0x100_0000_01B3));
        assert_eq!(sum, 0x9C44_872F_DA4D_13E7);
    }
}
