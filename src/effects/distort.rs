//! Effects that move the points of the picture.

use std::f32::consts::{PI, TAU};

use skia_safe::Image;

use super::transform::{is_within, lay, replace, warp, whole, Around, Points, Reader};
use super::{choice, color, never, none, number, switch, Field, Given, Section, Spec};

const NOTHING: [Around; 2] = [Around::Nothing; 2];

fn moved(image: &Image, from: impl Fn(f32, f32) -> Option<[f32; 2]>) -> Option<Image> {
    let points = Points::of(image)?;
    let mut new = Points::empty(points.w, points.h);
    let reader = Reader::new(&points, NOTHING);
    warp(&mut new, &reader, |x, y| from(x, y).map(|at| (at, ())), |to, color, _| lay(to, color));
    new.image()
}

pub const EFFECTS: &[Spec] = &[
    Spec {
        name: "barrel",
        section: Section::Distort,
        about: "Bends straight lines outward as a wide lens does, or inward.",
        params: &[
            number("amount", [0.3, -1.0, 1.0], "", "how much; below 0 lines bend inward, as in a pincushion"),
            switch("fill", true, "enlarges the picture until it fills its box; otherwise its outline bends too"),
        ],
        reach: none,
        moves: never,
        run: |image, field, given| {
            let amount = given.n("amount");
            if amount == 0.0 {
                return Some(image.clone());
            }
            let ([x0, y0], area) = (field.at(0.5, 0.5), whole(field));
            let (w, h) = (field.own.width() / 2.0, field.own.height() / 2.0);
            let corner = w * w + h * h;
            let bent = |far: f32| if amount > 0.0 { 1.0 + amount * far } else { 1.0 / (1.0 - 0.6 * amount * far) };
            let still = if given.on("fill") == (amount > 0.0) { 1.0 } else { w.min(h).powi(2) / corner };
            let k = 1.0 / bent(still);
            moved(image, |x, y| {
                let (dx, dy) = (x - x0, y - y0);
                let k = k * bent((dx * dx + dy * dy) / corner);
                is_within(&area, x, y).then_some([x0 + dx * k, y0 + dy * k])
            })
        },
    },
    Spec {
        name: "chromatic-aberration",
        section: Section::Distort,
        about: "Pulls red and blue apart, as a cheap lens does.",
        params: &[
            number("amount", [8.0, 0.0, 200.0], "px", "how far red and blue lie from their place"),
            choice("way", &["radial", "along"], "from the middle outward, more towards the corners, or everywhere along `angle`"),
            number("angle", [90.0, -100000.0, 100000.0], "°", "where blue goes with `along`: 0 is up, 90 to the right"),
            number("x", [0.5, 0.0, 1.0], "", "the point that stays clean with `radial`, as a share of the width"),
            number("y", [0.5, 0.0, 1.0], "", "the point that stays clean with `radial`, as a share of the height"),
            choice("edge", &["free", "kept"], "colours leave the outline, or it stays as it is, as for a photo that fills the film"),
        ],
        reach: |given, _| if given.is("edge", "kept") { 0.0 } else { given.n("amount") + 1.0 },
        moves: never,
        run: |image, field, given| {
            let amount = given.n("amount") * field.k;
            if amount == 0.0 {
                return Some(image.clone());
            }
            let points = Points::of(image)?;
            let reader = Reader::new(&points, NOTHING);
            let is_kept = given.is("edge", "kept");
            let mut new = Points { w: points.w, h: points.h, all: points.all.clone() };
            if !is_kept {
                new.all.iter_mut().for_each(|point| (point[0], point[2]) = (0, 0));
            }
            let [x0, y0] = field.at(given.n("x"), given.n("y"));
            let far = amount / corner_from(field, x0, y0);
            let [dx, dy] = towards(given.n("angle")).map(|v| v * amount);
            for (channel, side) in [(0, 1.0), (2, -1.0)] {
                let put = |to: &mut [u8; 4], color: [f32; 4], _| {
                    let opacity = color[3].clamp(0.0, 255.0);
                    let color = color[channel].clamp(0.0, opacity);
                    if is_kept {
                        let (own, share) = (f32::from(to[3]), opacity / 255.0);
                        let moved = if opacity > 0.0 { color / opacity * own } else { 0.0 };
                        to[channel] = (f32::from(to[channel]) * (1.0 - share) + moved * share + 0.5) as u8;
                    } else {
                        to[channel] = (color + 0.5) as u8;
                        to[3] = to[3].max((opacity + 0.5) as u8);
                    }
                };
                if given.is("way", "radial") {
                    warp(&mut new, &reader, |x, y| Some(([x - (x - x0) * far * side, y - (y - y0) * far * side], ())), put);
                } else {
                    warp(&mut new, &reader, |x, y| Some(([x - dx * side, y - dy * side], ())), put);
                }
            }
            new.image()
        },
    },
    Spec {
        name: "magnify",
        section: Section::Distort,
        about: "Holds a magnifying glass over a part.",
        params: &[
            number("x", [0.5, 0.0, 1.0], "", "the middle of the glass, as a share of the width"),
            number("y", [0.5, 0.0, 1.0], "", "the middle of the glass, as a share of the height"),
            number("radius", [160.0, 1.0, 4000.0], "px", "from the middle of the glass to its edge"),
            number("zoom", [2.0, 0.1, 20.0], "×", "how much larger things get; 1 leaves them as they are"),
            choice("shape", &["round", "square"], "of the glass"),
            number(
                "bend",
                [0.3, 0.0, 1.0],
                "",
                "how wide the bent edge of a glass that enlarges is, as a share of the radius; 0 cuts hard",
            ),
        ],
        reach: |given, _| {
            let shift = |i: u8| {
                let far = f32::from(i) / 32.0;
                far * (1.0 - glass(given.n("zoom"), given.n("bend"), 1.0 - far))
            };
            given.n("radius") * (0..=32).map(shift).fold(0.0, f32::max) + if given.n("zoom") > 1.0 { 2.0 } else { 0.0 }
        },
        moves: never,
        run: |image, field, given| {
            let (zoom, radius) = (given.n("zoom"), given.n("radius") * field.k);
            if zoom == 1.0 {
                return Some(image.clone());
            }
            let ([x0, y0], bend) = (field.at(given.n("x"), given.n("y")), given.n("bend"));
            let corner = if given.is("shape", "round") { radius } else { radius * 0.12 };
            let inside = |dx: f32, dy: f32| {
                let (x, y) = (dx.abs() - radius + corner, dy.abs() - radius + corner);
                corner - x.max(0.0).hypot(y.max(0.0)) - x.max(y).min(0.0)
            };
            let mut new = Points::of(image)?;
            let reader = Reader::new(&new, NOTHING);
            let from = |x: f32, y: f32| {
                let (dx, dy) = (x - x0, y - y0);
                let inside = if dx.abs().max(dy.abs()) > radius + 1.0 { -1.0 } else { inside(dx, dy) };
                let k = glass(zoom, bend, inside / radius);
                (inside > -0.5).then(|| ([x0 + dx * k, y0 + dy * k], (inside + 0.5).min(1.0)))
            };
            warp(&mut new, &reader, from, replace);
            new.image()
        },
    },
    Spec {
        name: "fisheye",
        section: Section::Distort,
        about: "Bulges the middle towards the viewer, as a fisheye lens does.",
        params: &[
            number("amount", [0.6, 0.0, 1.0], "", "how wide the lens is"),
            choice("shape", &["full", "round"], "fills the box, or shows only the circle that such a lens draws"),
        ],
        reach: none,
        moves: never,
        run: |image, field, given| {
            let is_round = given.is("shape", "round");
            let amount = given.n("amount");
            if amount == 0.0 && !is_round {
                return Some(image.clone());
            }
            let ([x0, y0], area) = (field.at(0.5, 0.5), whole(field));
            let (w, h) = (field.own.width() / 2.0, field.own.height() / 2.0);
            let radius = if is_round { w.min(h) } else { w.hypot(h) };
            let angle = (amount * 75.0).max(0.01).to_radians();
            let points = Points::of(image)?;
            let mut new = Points::empty(points.w, points.h);
            const STEPS: usize = 2048;
            let bent = |i: usize| {
                let share = i.max(1) as f32 / STEPS as f32;
                (share * angle).tan() / (share * angle.tan())
            };
            let nearer: Vec<f32> = (0..=STEPS + 1).map(bent).collect();
            let from = |x: f32, y: f32| {
                let (dx, dy) = (x - x0, y - y0);
                let far = (dx * dx + dy * dy).sqrt();
                let step = (far / radius).min(1.0) * STEPS as f32;
                let i = step as usize;
                let k = nearer[i] + (nearer[i + 1] - nearer[i]) * (step - i as f32);
                let seen = if is_round { radius - far + 0.5 } else { 1.0 };
                (seen > 0.0 && is_within(&area, x, y)).then_some(([x0 + dx * k, y0 + dy * k], seen.min(1.0)))
            };
            warp(&mut new, &Reader::new(&points, NOTHING), from, |to, color, seen| lay(to, color.map(|v| v * seen)));
            new.image()
        },
    },
    Spec {
        name: "corner-pin",
        section: Section::Distort,
        about: "Pulls the four corners to new places, in perspective, as onto a screen.",
        params: &[
            number("top_left_x", [0.0, -5.0, 5.0], "", "all corners are shares of the width and the height"),
            number("top_left_y", [0.0, -5.0, 5.0], "", "0 is the top"),
            number("top_right_x", [1.0, -5.0, 5.0], "", "1 is the right edge"),
            number("top_right_y", [0.0, -5.0, 5.0], "", "0 is the top"),
            number("bottom_right_x", [1.0, -5.0, 5.0], "", "1 is the right edge"),
            number("bottom_right_y", [1.0, -5.0, 5.0], "", "1 is the bottom"),
            number("bottom_left_x", [0.0, -5.0, 5.0], "", "0 is the left edge"),
            number("bottom_left_y", [1.0, -5.0, 5.0], "", "1 is the bottom"),
        ],
        reach: |given, [w, h]| {
            let beyond = |v: f32, long: f32| (-v).max(v - 1.0) * long + 1.0;
            let corners = corners(given);
            if corners == UNPINNED {
                0.0
            } else {
                corners.into_iter().map(|[x, y]| beyond(x, w).max(beyond(y, h))).fold(0.0, f32::max)
            }
        },
        moves: never,
        run: |image, field, given| {
            let corners = corners(given);
            if corners == UNPINNED {
                return Some(image.clone());
            }
            let area = whole(field);
            let own = Points::part(image, area)?;
            let (w, h) = (own.w as f32, own.h as f32);
            let corners = corners.map(|[x, y]| field.at(x, y));
            let mut new = Points::empty(image.width() as usize, image.height() as usize);
            let Some(back) = unpinned(corners) else { return new.image() };
            let turn = if turned(corners) { -1.0 } else { 1.0 };
            let edges: [[f32; 3]; 4] = std::array::from_fn(|i| {
                let ([x, y], [to_x, to_y]) = (corners[i], corners[(i + 1) % 4]);
                let long = (to_x - x).hypot(to_y - y).max(1e-6) * turn;
                let (nx, ny) = ((y - to_y) / long, (to_x - x) / long);
                [nx, ny, -(nx * x + ny * y)]
            });
            let from = |x: f32, y: f32| {
                let seen = edges.iter().map(|[a, b, c]| a * x + b * y + c + 0.5).fold(1.0, f32::min);
                let [u, v, depth] = back.map(|[a, b, c]| a * x + b * y + c);
                (seen > 0.0 && depth > 1e-6).then(|| ([(u / depth).clamp(0.0, 1.0) * w, (v / depth).clamp(0.0, 1.0) * h], seen))
            };
            warp(&mut new, &Reader::new(&own, [Around::Mirrored; 2]), from, |to, color, seen| lay(to, color.map(|v| v * seen)));
            new.image()
        },
    },
    Spec {
        name: "page-turn",
        section: Section::Distort,
        about: "Turns the picture over like a page of paper.",
        params: &[
            number("progress", [0.45, 0.0, 1.0], "", "from lying flat to being gone; animate it"),
            number("angle", [300.0, -100000.0, 100000.0], "°", "where the page is pulled: 270 is to the left, 0 is up"),
            number("radius", [70.0, 2.0, 2000.0], "px", "how round the fold is"),
            color("back_color", "#f3efe6", "of the paper on its back"),
            number("through", [0.12, 0.0, 1.0], "", "how much of the picture is seen on the back"),
            number("shade", [0.6, 0.0, 1.0], "", "how strong light and shadow are"),
        ],
        reach: |given, [w, h]| {
            if given.n("progress") == 0.0 {
                return 0.0;
            }
            let page = Page::new(given, 1.0, [w / 2.0, h / 2.0], [w, h]);
            let far = (0..=32).flat_map(|i| {
                let (x, y) = (w * i as f32 / 32.0, h * i as f32 / 32.0);
                [[x, 0.0], [x, h], [0.0, y], [w, y]].map(|[x, y]| {
                    let [x, y] = page.lies(x, y);
                    (-x).max(x - w).max(-y).max(y - h)
                })
            });
            far.fold(0.0, f32::max) + 1.0 + if given.n("shade") > 0.0 { page.radius * SHADOW_REACH } else { 0.0 }
        },
        moves: never,
        run: |image, field, given| {
            if given.n("progress") == 0.0 {
                return Some(image.clone());
            }
            let page = Page::new(given, field.k, field.at(0.5, 0.5), [field.own.width(), field.own.height()]);
            let points = Points::of(image)?;
            let reader = Reader::new(&points, NOTHING);
            let mut new = Points::empty(points.w, points.h);
            let shade = given.n("shade");
            let front = |x: f32, y: f32| {
                let beyond = page.beyond(x, y);
                let round = (beyond / page.radius).clamp(0.0, 1.0);
                let seen = (page.radius - beyond + 0.5).min(1.0);
                let light = 1.0 - shade * 0.7 * (1.0 - (1.0 - round * round).sqrt());
                (seen > 0.0).then(|| (page.at(x, y, if beyond > 0.0 { page.radius * round.asin() } else { beyond }), (seen, light)))
            };
            warp(&mut new, &reader, front, |to, [b, g, r, a], (seen, light)| {
                lay(to, [b * light * seen, g * light * seen, r * light * seen, a * seen]);
            });
            if shade > 0.0 {
                let w = new.w;
                for (i, to) in new.all.iter_mut().enumerate() {
                    let dark = page.shadow((i % w) as f32 + 0.5, (i / w) as f32 + 0.5) * shade;
                    if dark > 0.002 {
                        lay(to, [0.0, 0.0, 0.0, dark * 255.0]);
                    }
                }
            }
            let [r, g, b, _] = given.rgba("back_color").map(|v| v * 255.0);
            let through = given.n("through");
            let back = |x: f32, y: f32| {
                let beyond = page.beyond(x, y);
                let seen = (page.radius - beyond + 0.5).min(1.0);
                let round = (beyond / page.radius).clamp(0.0, 1.0);
                let up = (1.0 - round * round).sqrt();
                let light = 1.0 - shade * (0.75 * (1.0 - up).powf(1.3) + 0.1 * (1.0 - smoothstep(-beyond / page.radius / 3.0)));
                let shine = shade * 0.16 * (1.0 - ((round - 0.45) / 0.3).powi(2)).max(0.0);
                (seen > 0.0).then(|| (page.at(x, y, page.over(beyond)), (seen, light + shine)))
            };
            warp(&mut new, &reader, back, |to, color, (seen, light)| {
                let a = color[3].clamp(0.0, 255.0);
                let paper = [b, g, r].map(|v| v * a / 255.0);
                let mixed: [f32; 3] = std::array::from_fn(|c| (paper[c] + (color[c] - paper[c]) * through) * light * seen);
                lay(to, [mixed[0], mixed[1], mixed[2], a * seen]);
            });
            new.image()
        },
    },
    Spec {
        name: "sphere",
        section: Section::Distort,
        about: "Wraps the picture around a ball that can turn.",
        params: &[
            number("turn", [0.0, -100000.0, 100000.0], "°", "turns the ball to the right; animate it"),
            number("tilt", [0.0, -90.0, 90.0], "°", "shows more of its top, or below 0 of its bottom"),
            number("size", [1.0, 0.05, 4.0], "×", "across, as a share of the shorter side of the box"),
            number("light", [0.6, 0.0, 1.0], "", "how strongly the light from the upper left shapes it"),
            number("inside", [1.0, 0.0, 1.0], "", "how much of its far side is seen where the near one is see-through"),
        ],
        reach: |given, [w, h]| ((given.n("size") - 1.0) * w.min(h) / 2.0).max(0.0) + 1.0,
        moves: never,
        run: |image, field, given| {
            let own = Points::part(image, whole(field))?;
            let (w, h) = (own.w as f32, own.h as f32);
            let [x0, y0] = field.at(0.5, 0.5);
            let radius = field.own.width().min(field.own.height()) / 2.0 * given.n("size");
            let (turn, (tilt_sin, tilt_cos)) = (given.n("turn").to_radians(), given.n("tilt").to_radians().sin_cos());
            let is_solid = own.all.iter().all(|point| point[3] == 255);
            let reader = Reader::new(&own, [Around::Again, Around::Mirrored]);
            let side = |front: f32| {
                move |x: f32, y: f32| {
                    let (x, y) = ((x - x0) / radius, (y - y0) / radius);
                    let far = (x * x + y * y).sqrt();
                    let seen = (1.0 - far) * radius + 0.5;
                    if seen <= 0.0 || is_solid && front < 0.0 {
                        return None;
                    }
                    let (x, y) = if far > 1.0 { (x / far, y / far) } else { (x, y) };
                    let z = (1.0 - x * x - y * y).max(0.0).sqrt() * front;
                    let (high, deep) = (y * tilt_cos - z * tilt_sin, y * tilt_sin + z * tilt_cos);
                    let level = (1.0 - high * high).max(0.0).sqrt();
                    let at = [((angle_of(x, deep) - turn) / TAU + 0.5) * w, (angle_of(high, level) / PI + 0.5) * h];
                    Some((at, (seen.min(1.0), [x, y, z])))
                }
            };
            round(image, &reader, given, side(-1.0), side(1.0))
        },
    },
    Spec {
        name: "cylinder",
        section: Section::Distort,
        about: "Bends the picture around a drum that can turn.",
        params: &[
            number("turn", [0.0, -100000.0, 100000.0], "°", "turns the drum to the right; animate it"),
            number("tilt", [0.0, -80.0, 80.0], "°", "shows it from above, or below 0 from below"),
            number("around", [360.0, 90.0, 360.0], "°", "how much of the drum the picture covers; less makes the drum larger"),
            number("light", [0.6, 0.0, 1.0], "", "how strongly the light from the upper left shapes it"),
            number("inside", [1.0, 0.0, 1.0], "", "how much of its far side is seen where the near one is see-through"),
        ],
        reach: |given, [w, h]| {
            let radius = w / given.n("around").to_radians();
            let (sin, cos) = given.n("tilt").to_radians().sin_cos();
            (radius - w / 2.0).max(h / 2.0 * (cos - 1.0) + radius * sin.abs()).max(0.0) + 1.0
        },
        moves: never,
        run: |image, field, given| {
            let own = Points::part(image, whole(field))?;
            let (w, h) = (own.w as f32, own.h as f32);
            let [x0, y0] = field.at(0.5, 0.5);
            let around = given.n("around").to_radians();
            let radius = field.own.width() / around;
            let (turn, (tilt_sin, tilt_cos)) = (given.n("turn").to_radians(), given.n("tilt").to_radians().sin_cos());
            let is_closed = given.n("around") == 360.0;
            let reader = Reader::new(&own, [if is_closed { Around::Again } else { Around::Nothing }, Around::Nothing]);
            let column = |x: usize, front: f32| {
                let x = (x as f32 + 0.5 - x0) / radius;
                let seen = (1.0 - x.abs()) * radius + 0.5;
                let x = x.clamp(-1.0, 1.0);
                let z = (1.0 - x * x).sqrt() * front;
                let angle = x.atan2(z) - turn;
                let angle = angle - TAU * (angle / TAU).round();
                // Behind an open drum the way around jumps, so nothing may be read from there.
                let is_there = seen > 0.0 && (is_closed || angle.abs() <= around / 2.0 + 2.0 / radius);
                is_there.then(|| ((angle / around + 0.5) * w, z * radius * tilt_sin, (seen.min(1.0), [x, z * tilt_sin, z * tilt_cos])))
            };
            let side = |front: f32| {
                let columns: Vec<_> = (0..=image.width() as usize).map(|x| column(x, front)).collect();
                move |x: f32, y: f32| {
                    let (u, deep, seen) = columns[x as usize]?;
                    Some(([u, (y - y0 - deep) / tilt_cos + h / 2.0], seen))
                }
            };
            round(image, &reader, given, side(-1.0), side(1.0))
        },
    },
    Spec {
        name: "wave",
        section: Section::Distort,
        about: "Bends the picture in even waves.",
        params: &[
            number("amplitude", [20.0, 0.0, 500.0], "px", "how far a wave swings"),
            number("length", [240.0, 4.0, 4000.0], "px", "from one wave to the next"),
            number("phase", [0.0, -100000.0, 100000.0], "°", "moves the waves along; animate it to let them run"),
            choice("direction", &["horizontal", "vertical"], "which way the points move"),
        ],
        reach: |given, _| given.n("amplitude") + 1.0,
        moves: never,
        run: |image, field, given| {
            let amplitude = given.n("amplitude") * field.k;
            if amplitude == 0.0 {
                return Some(image.clone());
            }
            let turns = TAU / (given.n("length") * field.k);
            let phase = given.n("phase").to_radians();
            // Counted from the corner of the element, so that the waves stay where they are when something sticks out of it.
            let [left, top] = field.at(0.0, 0.0);
            let is_level = given.is("direction", "horizontal");
            let (start, count) = if is_level { (top, image.height()) } else { (left, image.width()) };
            let swings: Vec<f32> = (0..=count).map(|i| amplitude * ((i as f32 + 0.5 - start) * turns + phase).sin()).collect();
            moved(image, |x, y| Some(if is_level { [x - swings[y as usize], y] } else { [x, y - swings[x as usize]] }))
        },
    },
    Spec {
        name: "skew",
        section: Section::Distort,
        about: "Slants the picture around its middle.",
        params: &[
            number("angle", [15.0, -80.0, 80.0], "°", "how much; the top goes to the right, or the right side down"),
            choice("direction", &["horizontal", "vertical"], "which way the points move"),
        ],
        reach: |given, [w, h]| {
            let long = if given.is("direction", "horizontal") { h } else { w };
            given.n("angle").to_radians().tan().abs() * long / 2.0 + 1.0
        },
        moves: never,
        run: |image, field, given| {
            let slope = given.n("angle").to_radians().tan();
            if slope == 0.0 {
                return Some(image.clone());
            }
            let [x0, y0] = field.at(0.5, 0.5);
            let is_level = given.is("direction", "horizontal");
            moved(image, |x, y| Some(if is_level { [x + (y - y0) * slope, y] } else { [x, y - (x - x0) * slope] }))
        },
    },
    Spec {
        name: "turbulence",
        section: Section::Distort,
        about: "Distorts the picture as moving water or hot air does.",
        params: &[
            number("amount", [30.0, 0.0, 1000.0], "px", "how far points move at most"),
            number("size", [180.0, 4.0, 4000.0], "px", "how large the whirls are"),
            choice("way", &["turbulent", "bulge", "twist"], "in every direction, blown up and drawn together, or in whirls"),
            number("detail", [2.0, 1.0, 6.0], "", "how many finer layers there are"),
            number("evolution", [0.0, -100000.0, 100000.0], "°", "changes the shape; animate it"),
            number("speed", [0.0, 0.0, 10.0], "×", "turns of `evolution` in a second, without a track"),
            number("seed", [1.0, 0.0, 10000.0], "", "another number gives another shape"),
            switch("pinned", false, "holds the edges of the box in place, for a picture that fills the film"),
        ],
        reach: |given, _| if given.on("pinned") { 0.0 } else { given.n("amount") + 1.0 },
        moves: |given| given.n("speed") > 0.0 && given.n("amount") > 0.0,
        run: |image, field, given| {
            let amount = given.n("amount") * field.k;
            if amount == 0.0 {
                return Some(image.clone());
            }
            let flow = Flow::new(image, field, given);
            let own = field.own;
            let is_pinned = given.on("pinned");
            let margin = (amount * 3.0).min(own.width().min(own.height()) / 2.0).max(1.0);
            moved(image, |x, y| {
                let [dx, dy] = flow.at(x, y);
                let mut far = amount;
                if is_pinned {
                    let edge = (x - own.left).min(own.right - x).min(y - own.top).min(own.bottom - y);
                    far *= smoothstep(edge / margin);
                }
                Some([x - dx * far, y - dy * far])
            })
        },
    },
];

fn smoothstep(share: f32) -> f32 {
    let share = share.clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

fn glass(zoom: f32, bend: f32, inside: f32) -> f32 {
    1.0 + (1.0 / zoom - 1.0) * if bend > 0.0 && zoom > 1.0 { smoothstep(inside / bend) } else { 1.0 }
}

/// `y.atan2(x)` to 0.00001 (Abramowitz and Stegun, 4.4.49), several times as fast.
fn angle_of(y: f32, x: f32) -> f32 {
    let (least, most) = (x.abs().min(y.abs()), x.abs().max(y.abs()));
    let v = if most > 0.0 { least / most } else { 0.0 };
    let s = v * v;
    let angle = v * (0.999_866 + s * (-0.330_299_5 + s * (0.180_141 + s * (-0.085_133 + s * 0.020_835_1))));
    let angle = if y.abs() > x.abs() { PI / 2.0 - angle } else { angle };
    let angle = if x < 0.0 { PI - angle } else { angle };
    angle.copysign(y)
}

pub(super) fn towards(angle: f32) -> [f32; 2] {
    let (sin, cos) = angle.to_radians().sin_cos();
    [sin, -cos]
}

fn corner_from(field: &Field, x: f32, y: f32) -> f32 {
    let own = field.own;
    (x - own.left).abs().max((own.right - x).abs()).hypot((y - own.top).abs().max((own.bottom - y).abs())).max(1.0)
}

const UNPINNED: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];

fn corners(given: &Given) -> [[f32; 2]; 4] {
    [["top_left_x", "top_left_y"], ["top_right_x", "top_right_y"], ["bottom_right_x", "bottom_right_y"], ["bottom_left_x", "bottom_left_y"]]
        .map(|corner| corner.map(|name| given.n(name)))
}

fn turned(corners: [[f32; 2]; 4]) -> bool {
    let area = |i: usize| {
        let ([x, y], [to_x, to_y]) = (corners[i], corners[(i + 1) % 4]);
        x * to_y - to_x * y
    };
    (0..4).map(area).sum::<f32>() < 0.0
}

fn unpinned(corners: [[f32; 2]; 4]) -> Option<[[f32; 3]; 3]> {
    let [[x0, y0], [x1, y1], [x2, y2], [x3, y3]] = corners.map(|corner| corner.map(f64::from));
    let (sx, sy) = (x0 - x1 + x2 - x3, y0 - y1 + y2 - y3);
    let (ax, ay, bx, by) = (x1 - x2, y1 - y2, x3 - x2, y3 - y2);
    let whole = ax * by - bx * ay;
    if whole.abs() < 1e-6 {
        return None;
    }
    let (g, h) = ((sx * by - bx * sy) / whole, (ax * sy - sx * ay) / whole);
    let m = [[x1 - x0 + g * x1, x3 - x0 + h * x3, x0], [y1 - y0 + g * y1, y3 - y0 + h * y3, y0], [g, h, 1.0]];
    let cut = |r: usize, c: usize| {
        let (r1, r2, c1, c2) = ((r + 1) % 3, (r + 2) % 3, (c + 1) % 3, (c + 2) % 3);
        m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
    };
    let det = (0..3).map(|c| m[0][c] * cut(0, c)).sum::<f64>();
    if det.abs() < 1e-9 {
        return None;
    }
    let back: [[f64; 3]; 3] = std::array::from_fn(|r| std::array::from_fn(|c| cut(c, r) / det));
    Some(back.map(|row| row.map(|v| v as f32)))
}

const SHADOW_REACH: f32 = 1.4;

/// Distances run against the pull, from the middle of the page.
struct Page {
    middle: [f32; 2],
    half: [f32; 2],
    end: [f32; 2],
    fold: f32,
    radius: f32,
}

impl Page {
    fn new(given: &Given, k: f32, middle: [f32; 2], [w, h]: [f32; 2]) -> Page {
        let end = towards(given.n("angle")).map(|v| -v);
        let (half, radius) = ([w / 2.0, h / 2.0], given.n("radius") * k);
        let last = end[0].abs() * half[0] + end[1].abs() * half[1];
        Page { middle, half, end, fold: last - given.n("progress") * (2.0 * last + radius), radius }
    }

    fn beyond(&self, x: f32, y: f32) -> f32 {
        (x - self.middle[0]) * self.end[0] + (y - self.middle[1]) * self.end[1] - self.fold
    }

    fn at(&self, x: f32, y: f32, along: f32) -> [f32; 2] {
        let way = along - self.beyond(x, y);
        [x + self.end[0] * way, y + self.end[1] * way]
    }

    fn over(&self, beyond: f32) -> f32 {
        if beyond <= 0.0 {
            self.radius * PI - beyond
        } else {
            self.radius * (PI - (beyond / self.radius).min(1.0).asin())
        }
    }

    fn lies(&self, x: f32, y: f32) -> [f32; 2] {
        let along = self.beyond(x, y);
        let now = match along / self.radius {
            turn if turn <= 0.0 => along,
            turn if turn < PI => self.radius * turn.sin(),
            _ => PI * self.radius - along,
        };
        [x + self.end[0] * (now - along), y + self.end[1] * (now - along)]
    }

    fn shadow(&self, x: f32, y: f32) -> f32 {
        let beyond = self.beyond(x, y);
        let after = ((beyond - self.radius) / (SHADOW_REACH * self.radius)).max(0.0);
        if after >= 1.0 {
            return 0.0;
        }
        let at = self.at(x, y, self.over(beyond));
        let outside: [f32; 2] = std::array::from_fn(|i| ((at[i] - self.middle[i]).abs() - self.half[i]).max(0.0));
        let beside = (outside[0].hypot(outside[1]) / (SHADOW_REACH * self.radius)).min(1.0);
        0.6 * (1.0 - beside).powi(2) * (1.0 - after).powi(2)
    }
}

type Seen = (f32, [f32; 3]);

fn round(
    image: &Image,
    reader: &Reader,
    given: &Given,
    far: impl Fn(f32, f32) -> Option<([f32; 2], Seen)>,
    near: impl Fn(f32, f32) -> Option<([f32; 2], Seen)>,
) -> Option<Image> {
    const LIGHT: [f32; 3] = [-0.42, -0.55, 0.722];
    const HALFWAY: [f32; 3] = [-0.226, -0.296, 0.928];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (light, inside) = (given.n("light"), given.n("inside"));
    let mut new = Points::empty(image.width() as usize, image.height() as usize);
    if inside > 0.0 {
        warp(&mut new, reader, far, |to, [b, g, r, a], (seen, out)| {
            let seen = seen * inside;
            let k = seen * (1.0 - light * (0.45 + 0.25 * out[2].abs()));
            lay(to, [b * k, g * k, r * k, a * seen]);
        });
    }
    warp(&mut new, reader, near, |to, [b, g, r, a], (seen, out)| {
        let k = seen * (1.0 - light + light * (0.22 + 1.0 * dot(out, LIGHT).max(0.0)));
        let gloss = seen * light * 0.35 * dot(out, HALFWAY).max(0.0).powi(48) * a;
        lay(to, [b * k + gloss, g * k + gloss, r * k + gloss, a * seen]);
    });
    new.image()
}

struct Flow {
    step: f32,
    wide: usize,
    ways: Vec<[f32; 2]>,
}

impl Flow {
    fn new(image: &Image, field: &Field, given: &Given) -> Flow {
        const SMALLEST: f32 = 6.0;
        let size = given.n("size") * field.k;
        let detail = given.n("detail");
        let step = (size / 2f32.powf(detail - 1.0) / 8.0).clamp(2.0 * field.k, 32.0 * field.k);
        let (wide, high) = ((image.width() as f32 / step) as usize + 3, (image.height() as f32 / step) as usize + 3);
        let seed = given.n("seed").round() as u32;
        let time = given.n("evolution") / 360.0 + given.n("speed") * field.t as f32;
        let [left, top] = field.at(0.0, 0.0);
        let is_turbulent = given.is("way", "turbulent");
        let weaker = if is_turbulent { 0.5 } else { 0.25 };
        let layers = |seed: u32| -> Vec<f32> {
            let at = |i: usize| {
                let (x, y) = (((i % (wide + 2)) as f32 - 1.0) * step - left, ((i / (wide + 2)) as f32 - 1.0) * step - top);
                let (mut sum, mut scale, mut share) = (0.0, 1.0, 1.0);
                for layer in 0..detail.ceil() as u32 {
                    let seen = (given.n("size") / scale / SMALLEST - 1.0).clamp(0.0, 1.0);
                    let part = (detail - layer as f32).min(1.0) * if layer == 0 { 1.0 } else { seen };
                    if part == 0.0 {
                        break;
                    }
                    sum += noise(x / size * scale, y / size * scale, time * scale.sqrt(), seed + 31 * layer) * share * part;
                    (scale, share) = (scale * 2.0, share * weaker);
                }
                sum
            };
            (0..(wide + 2) * (high + 2)).map(at).collect()
        };
        let first = layers(seed);
        let second = if is_turbulent { layers(seed + 7919) } else { Vec::new() };
        let is_twist = given.is("way", "twist");
        let at = |i: usize| {
            let i = (i / wide + 1) * (wide + 2) + i % wide + 1;
            let way = if second.is_empty() {
                let slope = [first[i + 1] - first[i - 1], first[i + wide + 2] - first[i - wide - 2]].map(|v| v * size / step * 0.2);
                if is_twist {
                    [slope[1], -slope[0]]
                } else {
                    slope
                }
            } else {
                [first[i] * 2.0, second[i] * 2.0]
            };
            let far = way[0].hypot(way[1]);
            way.map(|v| v / (1.0 + far.powi(4)).powf(0.25))
        };
        Flow { step, wide, ways: (0..wide * high).map(at).collect() }
    }

    fn at(&self, x: f32, y: f32) -> [f32; 2] {
        let (x, y) = (x / self.step, y / self.step);
        let (left, top) = (x as usize, y as usize);
        let (fx, fy) = (x - left as f32, y - top as f32);
        let upper = &self.ways[top * self.wide + left..][..2];
        let lower = &self.ways[(top + 1) * self.wide + left..][..2];
        std::array::from_fn(|i| {
            let (over, under) = (upper[0][i] + (upper[1][i] - upper[0][i]) * fx, lower[0][i] + (lower[1][i] - lower[0][i]) * fx);
            over + (under - over) * fy
        })
    }
}

fn noise(x: f32, y: f32, z: f32, seed: u32) -> f32 {
    let base = [x.floor(), y.floor(), z.floor()];
    let [fx, fy, fz] = [x - base[0], y - base[1], z - base[2]];
    let [ix, iy, iz] = base.map(|v| v as i32 as u32);
    let soft = |f: f32| f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let corner = |dx: u32, dy: u32, dz: u32| {
        let mut mixed = (ix.wrapping_add(dx)).wrapping_mul(0x8da6_b343) ^ (iy.wrapping_add(dy)).wrapping_mul(0xd816_3841);
        mixed ^= (iz.wrapping_add(dz)).wrapping_mul(0xcb1a_b31f) ^ seed.wrapping_mul(0x9e37_79b9);
        mixed = (mixed ^ (mixed >> 15)).wrapping_mul(0x2c1b_3c6d);
        mixed = (mixed ^ (mixed >> 12)).wrapping_mul(0x297a_2d39);
        mixed ^= mixed >> 15;
        let (x, y, z) = (fx - dx as f32, fy - dy as f32, fz - dz as f32);
        let (u, v) = match mixed % 12 {
            0..4 => (x, y),
            4..8 => (x, z),
            _ => (y, z),
        };
        (if mixed & 16 == 0 { u } else { -u }) + (if mixed & 32 == 0 { v } else { -v })
    };
    let mix = |a: f32, b: f32, f: f32| a + (b - a) * f;
    let (u, v, w) = (soft(fx), soft(fy), soft(fz));
    let plane = |dz: u32| mix(mix(corner(0, 0, dz), corner(1, 0, dz), u), mix(corner(0, 1, dz), corner(1, 1, dz), u), v);
    mix(plane(0), plane(1), w)
}

#[cfg(test)]
mod tests {
    use skia_safe::Color;

    use super::super::transform::tests::{bytes, given, layer, reaches, stays};
    use super::*;

    #[test]
    fn nothing_leaves_the_reach() {
        for what in [
            "barrel",
            "barrel amount=1 fill=false",
            "barrel amount=-1",
            "barrel amount=-1 fill=false",
            "chromatic-aberration",
            "chromatic-aberration way=along angle=45 amount=20.5",
            "chromatic-aberration edge=kept",
            "magnify",
            "magnify x=0 zoom=20 radius=60",
            "magnify x=1 y=1 shape=square bend=0 radius=50",
            "magnify zoom=0.3",
            "fisheye",
            "fisheye shape=round",
            "corner-pin top_left_x=-0.5 bottom_right_y=2",
            "corner-pin top_left_x=0.4 bottom_right_y=0.5",
            "page-turn",
            "page-turn progress=0.1 radius=20",
            "page-turn progress=0.5 radius=20",
            "page-turn progress=0.8 radius=20 angle=20",
            "page-turn progress=0.95 radius=20 angle=270",
            "page-turn progress=1 shade=0",
            "sphere",
            "sphere size=2",
            "cylinder",
            "cylinder tilt=60",
            "cylinder around=90 turn=80 tilt=-30",
            "wave",
            "wave direction=vertical amplitude=60",
            "skew",
            "skew direction=vertical angle=-50",
            "turbulence",
            "turbulence way=twist amount=100 detail=4",
            "turbulence way=bulge",
            "turbulence pinned=true",
        ] {
            reaches(what);
        }
    }

    #[test]
    fn at_rest_nothing_changes() {
        for what in [
            "barrel amount=0",
            "chromatic-aberration amount=0",
            "magnify zoom=1",
            "fisheye amount=0",
            "corner-pin",
            "page-turn progress=0",
            "wave amplitude=0",
            "skew angle=0",
            "turbulence amount=0",
        ] {
            stays(what);
        }
    }

    #[test]
    fn a_page_that_has_been_turned_is_gone() {
        let (image, field) = layer(1.0, 0.0, Color::RED);
        let (spec, given) = given("page-turn progress=1 shade=0 radius=30");
        assert!(bytes(&(spec.run)(&image, &field, &given).unwrap()).iter().all(|v| *v == 0));
    }

    #[test]
    fn corners_are_pinned_in_perspective() {
        let corners = [[30.0, 20.0], [90.0, 5.0], [110.0, 90.0], [10.0, 70.0]];
        let back = unpinned(corners).unwrap();
        let at = |x: f32, y: f32| {
            let [u, v, depth] = back.map(|[a, b, c]| a * x + b * y + c);
            [u / depth, v / depth]
        };
        for (corner, wanted) in corners.iter().zip(UNPINNED) {
            let found = at(corner[0], corner[1]);
            assert!((found[0] - wanted[0]).abs() < 1e-3 && (found[1] - wanted[1]).abs() < 1e-3, "{found:?} instead of {wanted:?}");
        }
        let [[ax, ay], [bx, by], [cx, cy], [dx, dy]] = corners;
        let share = ((bx - ax) * (dy - by) - (by - ay) * (dx - bx)) / ((cx - ax) * (dy - by) - (cy - ay) * (dx - bx));
        let middle = at(ax + (cx - ax) * share, ay + (cy - ay) * share);
        assert!((middle[0] - 0.5).abs() < 1e-3 && (middle[1] - 0.5).abs() < 1e-3, "{middle:?}");
    }

    #[test]
    fn a_ball_has_no_seam() {
        let (image, field) = layer(2.0, 0.0, Color::from_rgb(200, 100, 50));
        for what in ["sphere turn=180 light=0", "cylinder turn=180 light=0"] {
            let (spec, given) = given(what);
            let done = Points::of(&(spec.run)(&image, &field, &given).unwrap()).unwrap();
            let row = &done.all[80 * 240 + 90..][..60];
            assert!(row.iter().all(|point| point[2].abs_diff(200) <= 1 && point[3] == 255), "{what}: {row:?}");
        }
    }

    #[test]
    fn turbulence_moves_only_when_it_has_a_speed() {
        let (spec, still) = given("turbulence");
        assert!(!(spec.moves)(&still) && (spec.moves)(&given("turbulence speed=0.5").1));
    }
}
