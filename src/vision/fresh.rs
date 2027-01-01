//! What was not there before: a hand that comes into the picture, or a car that drives through it. A frame is laid over an older one
//! that shows the same room without it, in the place to which the camera has gone and in the light that it has now.

use super::Colour;

/// The longest side at which the two frames are compared.
pub(super) const SIDE: usize = 480;
/// Pixels by which what was there before may have gone aside on its own, such as somebody who breathes and leans.
const ASIDE: usize = 5;
/// From here on, in levels of light and colour together, something is another thing for sure, or may be.
const SURE: f32 = 40.0;
const MAYBE: f32 = 16.0;
/// How much a difference in colour counts against one in light: a hand before a light wall is hardly darker, but it has another
/// colour, and the noise of a camera has less colour than light.
const COLOUR: f32 = 1.6;
/// The smallest part of the picture that counts as a thing, and the largest hole in one that is none.
const LEAST: f32 = 0.004;
const HOLE: f32 = 0.12;

/// How much of every pixel of `now` was not there `before`. `way` (a, b, x, y, in pixels of both, which are of one size) is the move
/// of the room from the one to the other, and only what lies in `area` (x, y, width and height, in shares of the picture) counts.
pub(super) fn fresh(before: &Colour, now: &Colour, way: [f64; 4], area: Option<[f64; 4]>) -> Vec<u8> {
    let (w, h) = (now.w, now.h);
    if (before.w, before.h) != (w, h) || w < 16 || h < 16 {
        return vec![0; w * h];
    }
    let (old, new) = (softened(&laid(before, way), w, h), softened(&now.bgr.iter().map(|v| f32::from(*v)).collect::<Vec<_>>(), w, h));
    let gains = gains(&old, &new);
    // What was around a pixel, from the darkest to the lightest of each colour.
    let mut off = vec![0.0f32; w * h];
    let lit: Vec<f32> = old.iter().enumerate().map(|(i, v)| (v * gains[i % 3]).min(255.0)).collect();
    let shades: [fn(&[f32]) -> f32; 3] = [light, |p| (p[2] - p[1]) * COLOUR, |p| (p[0] - p[1]) * COLOUR];
    for shade in shades {
        let plane: Vec<f32> = lit.chunks_exact(3).map(shade).collect();
        let (low, high) = (around(&plane, w, h, ASIDE, f32::min), around(&plane, w, h, ASIDE, f32::max));
        for (i, (off, now)) in off.iter_mut().zip(new.chunks_exact(3)).enumerate() {
            let v = shade(now);
            *off += (low[i] - v).max(v - high[i]).max(0.0);
        }
    }
    if let Some([x, y, wide, high]) = area {
        for (i, off) in off.iter_mut().enumerate() {
            let at = [((i % w) as f64 + 0.5) / w as f64, ((i / w) as f64 + 0.5) / h as f64];
            if at[0] < x || at[1] < y || at[0] > x + wide || at[1] > y + high {
                *off = 0.0;
            }
        }
    }
    // Small spots and thin lines are noise and edges that moved.
    let of = |is_in: &dyn Fn(f32) -> bool| -> Vec<f32> { off.iter().map(|off| if is_in(*off) { 1.0 } else { 0.0 }).collect() };
    let opened = |mask: Vec<f32>, by: usize| around(&around(&mask, w, h, by, f32::min), w, h, by, f32::max);
    let (sure, maybe) = (opened(of(&|off| off > SURE), 2), opened(of(&|off| off > MAYBE), 2));
    let least = (LEAST * (w * h) as f32) as usize;
    let mut keeps = vec![false; w * h];
    for part in parts(w, h, |i| maybe[i] > 0.5) {
        let certain = part.iter().filter(|i| sure[**i] > 0.5).count();
        if part.len() >= least && certain * 5 >= part.len() {
            part.iter().for_each(|i| keeps[*i] = true);
        }
    }
    // Closed, and without holes.
    let mask: Vec<f32> = keeps.iter().map(|keeps| f32::from(u8::from(*keeps))).collect();
    let mut mask = around(&around(&mask, w, h, 3, f32::max), w, h, 3, f32::min);
    let most = (HOLE * (w * h) as f32) as usize;
    for hole in parts(w, h, |i| mask[i] < 0.5) {
        let is_inside = hole.iter().all(|i| !matches!(i % w, 0) && i % w != w - 1 && i / w != 0 && i / w != h - 1);
        if hole.len() < most && is_inside {
            hole.iter().for_each(|i| mask[*i] = 1.0);
        }
    }
    let three: Vec<f32> = mask.iter().flat_map(|v| [*v; 3]).collect();
    softened(&three, w, h).iter().step_by(3).map(|v| (v * 255.0).round() as u8).collect()
}

/// The older frame as it would lie now. What it does not show goes on as its edge.
fn laid(before: &Colour, [a, b, x, y]: [f64; 4]) -> Vec<f32> {
    let (w, h) = (before.w, before.h);
    let size = (a * a + b * b).max(1e-9);
    let (ia, ib) = (a / size, -b / size);
    let mut all = Vec::with_capacity(w * h * 3);
    for row in 0..h {
        for column in 0..w {
            let (dx, dy) = (column as f64 - x, row as f64 - y);
            let fx = (ia * dx - ib * dy).clamp(0.0, (w - 1) as f64);
            let fy = (ib * dx + ia * dy).clamp(0.0, (h - 1) as f64);
            let (left, top) = ((fx as usize).min(w - 2), (fy as usize).min(h - 2));
            let (u, v) = ((fx - left as f64) as f32, (fy - top as f64) as f32);
            for c in 0..3 {
                let at = |x: usize, y: usize| f32::from(before.bgr[(y * w + x) * 3 + c]);
                let above = at(left, top) * (1.0 - u) + at(left + 1, top) * u;
                let below = at(left, top + 1) * (1.0 - u) + at(left + 1, top + 1) * u;
                all.push(above * (1.0 - v) + below * v);
            }
        }
    }
    all
}

/// The mean of 3 x 3 pixels with three colours each.
fn softened(from: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut wide = vec![0.0; from.len()];
    for y in 0..h {
        for x in 0..w {
            for c in 0..3 {
                let at = |x: usize| from[(y * w + x) * 3 + c];
                wide[(y * w + x) * 3 + c] = (at(x.saturating_sub(1)) + at(x) + at((x + 1).min(w - 1))) / 3.0;
            }
        }
    }
    let mut all = vec![0.0; from.len()];
    for y in 0..h {
        let (above, below) = (y.saturating_sub(1), (y + 1).min(h - 1));
        for i in 0..w * 3 {
            all[y * w * 3 + i] = (wide[above * w * 3 + i] + wide[y * w * 3 + i] + wide[below * w * 3 + i]) / 3.0;
        }
    }
    all
}

/// How light a pixel in blue, green and red is.
fn light(bgr: &[f32]) -> f32 {
    bgr[0] * 0.11 + bgr[1] * 0.59 + bgr[2] * 0.3
}

/// How much lighter each colour has become where nothing else changed. A camera that looks at a light hand makes all the rest darker.
/// What stayed has one answer and a new thing has many, so the one that most pixels give is right, also when they are few.
fn gains(old: &[f32], new: &[f32]) -> [f32; 3] {
    const STEPS: usize = 100;
    let light = |all: &[f32], i: usize| light(&all[i * 3..]);
    // In steps of 1/25 of a stop, from a quarter to four times.
    let step = |i: usize| ((light(new, i) + 3.0) / (light(old, i) + 3.0)).log2() * 25.0 + STEPS as f32 / 2.0;
    let is_clear = |i: usize| light(old, i) > 14.0 && light(new, i) < 246.0;
    let count = old.len() / 3;
    let mut votes = [0.0f32; STEPS];
    for i in (0..count).filter(|i| is_clear(*i)) {
        let at = step(i);
        if at >= 0.0 && at < STEPS as f32 {
            votes[at as usize] += 1.0;
        }
    }
    let near = |n: usize| (n.saturating_sub(1)..(n + 2).min(STEPS)).map(|n| votes[n]).sum::<f32>();
    let best = (0..STEPS).max_by(|a, b| near(*a).total_cmp(&near(*b))).unwrap_or(STEPS / 2);
    if near(best) < count as f32 * 0.03 {
        return [1.0; 3];
    }
    let own: Vec<usize> = (0..count).filter(|i| is_clear(*i) && (step(*i) - best as f32 - 0.5).abs() < 2.5).collect();
    std::array::from_fn(|c| {
        let mut ratios: Vec<f32> = own.iter().map(|i| (new[i * 3 + c] + 3.0) / (old[i * 3 + c] + 3.0)).collect();
        let half = ratios.len() / 2;
        *ratios.select_nth_unstable_by(half, f32::total_cmp).1
    })
}

/// The least or the most of all values in a square around each one.
fn around(from: &[f32], w: usize, h: usize, far: usize, best: fn(f32, f32) -> f32) -> Vec<f32> {
    let mut wide = vec![0.0; from.len()];
    for y in 0..h {
        let row = &from[y * w..][..w];
        for x in 0..w {
            wide[y * w + x] = row[x.saturating_sub(far)..(x + far + 1).min(w)].iter().copied().fold(row[x], best);
        }
    }
    let mut all = wide.clone();
    for y in 0..h {
        for other in y.saturating_sub(far)..(y + far + 1).min(h) {
            for x in 0..w {
                all[y * w + x] = best(all[y * w + x], wide[other * w + x]);
            }
        }
    }
    all
}

/// The pixels that hang together.
fn parts(w: usize, h: usize, is_in: impl Fn(usize) -> bool) -> Vec<Vec<usize>> {
    let mut seen = vec![false; w * h];
    let mut all = Vec::new();
    for start in 0..w * h {
        if seen[start] || !is_in(start) {
            continue;
        }
        seen[start] = true;
        let (mut part, mut next) = (vec![start], 0);
        while next < part.len() {
            let (x, y) = (part[next] % w, part[next] / w);
            next += 1;
            let beside = [
                (x > 0).then(|| y * w + x - 1),
                (x + 1 < w).then(|| y * w + x + 1),
                (y > 0).then(|| (y - 1) * w + x),
                (y + 1 < h).then(|| (y + 1) * w + x),
            ];
            for i in beside.into_iter().flatten() {
                if !seen[i] && is_in(i) {
                    seen[i] = true;
                    part.push(i);
                }
            }
        }
        all.push(part);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (usize, usize) = (240, 160);

    /// A wall with a pattern that has gone by `way`, in a light of its own, with a disc before it.
    fn seen(way: f64, light: f64, disc: Option<(f64, f64, f64)>) -> Colour {
        let (w, h) = SIZE;
        let mut bgr = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let (px, py) = (x as f64 - way, y as f64);
                let wall = 110.0 + 45.0 * ((px * 0.11).sin() * (py * 0.13).cos()) + 25.0 * (px * 0.31 + py * 0.17).sin();
                let is_disc = disc.is_some_and(|(cx, cy, r)| (x as f64 - cx).hypot(y as f64 - cy) < r);
                let own = if is_disc { [190.0, 190.0, 250.0] } else { [wall * 0.7 * light, wall * 0.9 * light, wall * light] };
                bgr.extend(own.map(|v: f64| v.round().clamp(0.0, 255.0) as u8));
            }
        }
        Colour { w, h, bgr }
    }

    #[test]
    fn only_what_is_new_stays() {
        let before = seen(0.0, 1.0, None);
        for (way, light, r) in [(0.0, 1.0, 30.0), (9.0, 1.0, 24.0), (-6.0, 0.6, 40.0), (4.0, 0.7, 105.0)] {
            let disc = (120.0, 80.0, r);
            let found = fresh(&before, &seen(way, light, Some(disc)), [1.0, 0.0, way, 0.0], None);
            let wrong = (0..found.len()).filter(|i| {
                let far = ((i % SIZE.0) as f64 - disc.0).hypot((i / SIZE.0) as f64 - disc.1) - r;
                far.abs() > 6.0 && (found[*i] > 127) != (far < 0.0)
            });
            let wrong = wrong.count() as f64 / found.len() as f64;
            assert!(wrong < 0.01, "{way} {light} {r}: {wrong}");
        }
        assert!(fresh(&before, &seen(7.0, 0.8, None), [1.0, 0.0, 7.0, 0.0], None).iter().all(|v| *v == 0));
        let (now, area) = (seen(0.0, 1.0, Some((120.0, 80.0, 30.0))), Some([0.5, 0.0, 0.5, 1.0]));
        let found = fresh(&before, &now, [1.0, 0.0, 0.0, 0.0], area);
        assert!(found[80 * 240 + 135] > 200 && found[80 * 240 + 105] == 0, "only in the area");
    }
}
