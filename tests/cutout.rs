//! Videos and pictures without their background, measured in the frames that come out. Kept small, because every frame has to be
//! looked at by a network.
mod common;

use std::path::Path;

use agentframes::project::check::Severity;
use common::filmed::*;
use common::TempDir;
use serde_json::{json, Value};

const W: usize = 320;
const H: usize = 180;
const WALL: Rgb = [176, 190, 196];

fn whole(id: &str, kind: &str, more: Value) -> Value {
    let mut element = json!({ "id": id, "kind": kind, "x": 0, "y": 0, "w": W, "h": H });
    element.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    element
}

/// A red ball with a yellow band before a plain wall.
fn ball((x, y): (f64, f64), radius: f64) -> Picture {
    let mut picture = Picture::plain(W, H, WALL).disc((x, y), radius, [190, 40, 40]);
    for row in (y - 8.0) as usize..(y + 8.0) as usize {
        for column in 0..W {
            if (column as f64 + 0.5 - x).hypot(row as f64 + 0.5 - y) < radius - 1.0 {
                let i = (row * W + column) * 3;
                picture.rgb[i..i + 3].copy_from_slice(&YELLOW);
            }
        }
    }
    picture
}

fn around((x, y): (f64, f64), radius: f64) -> Value {
    json!([(x - radius) / W as f64, (y - radius) / H as f64, 2.0 * radius / W as f64, 2.0 * radius / H as f64])
}

/// The ball rolls to the right.
fn way(seconds: f64) -> (f64, f64) {
    (90.0 + 120.0 * seconds, 90.0)
}

#[test]
fn a_thing_in_a_video_stays_alone() {
    let dir = TempDir::new();
    record(&dir.join("ball.mp4"), 30, None, |n| ball(way(n as f64 / 30.0), 40.0));
    let cutout = json!({ "on": { "box": around(way(0.5), 40.0), "at": 0.5 } });
    // On green, in a clip that begins later in its file and in a video at another speed below it.
    let elements = json!([
        whole("back", "rect", json!({ "h": 2 * H, "fill": "#1ec81e" })),
        whole("screen", "clip", json!({})),
        whole("v", "video", json!({ "y": H, "src": "ball.mp4", "to": 0.6, "speed": 1.5, "cutout": cutout }))
    ]);
    let clips = json!([{ "id": "c", "slot": "screen", "src": "ball.mp4", "in": 0.2, "cutout": cutout }]);
    let scenes = json!([{ "id": "a", "layout": "main", "length": 0.6, "clips": clips }]);
    let p = project(&dir, (W, 2 * H), elements, json!({ "fps": 10, "scenes": scenes }));
    let (pictures, found) = export(&p);
    assert_eq!((pictures.len(), found), (6, vec![]));
    for (n, picture) in pictures.iter().enumerate() {
        let seconds = n as f64 / 10.0;
        for (part, second, what) in [(picture.rows(0, H), 0.2 + seconds, "clip"), (picture.rows(H, 2 * H), 1.5 * seconds, "video")] {
            let wanted = way((second * 30.0 + 0.01).floor() / 30.0);
            let what = format!("{what}, frame {n}");
            near(part.mark(YELLOW), wanted, 1.5, &what);
            // Around the ball it is green, and the ball is all there.
            let (mut lost, mut left) = (0, 0);
            for i in (0..W * H).step_by(3) {
                let (x, y) = (i % W, i / W);
                let far = (x as f64 + 0.5 - wanted.0).hypot(y as f64 + 0.5 - wanted.1);
                let [r, g, _] = part.pixel(x, y);
                let is_green = g > 150 && r < 80;
                lost += usize::from(far < 36.0 && is_green);
                left += usize::from(far > 45.0 && !is_green);
            }
            assert!(lost < 20 && left < 60, "{what}: {lost} points of the ball are gone, {left} of the wall are left");
        }
    }
}

/// 112 x 112 points of a portrait before a wall, twice as large.
fn portrait() -> Picture {
    let bgr = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/face.bgr")).unwrap();
    let mut picture = Picture::plain(W, H, WALL);
    for y in 0..H {
        for x in 0..180 {
            let from = (y * 112 / H * 112 + x * 112 / 180) * 3;
            let to = (y * W + x + 70) * 3;
            (0..3).for_each(|c| picture.rgb[to + c] = bgr[from + 2 - c]);
        }
    }
    picture
}

#[test]
fn a_picture_without_its_background() {
    let dir = TempDir::new();
    let radius = 45.0;
    ball((120.0, 85.0), radius).save(&dir.join("ball.png"));
    portrait().save(&dir.join("face.png"));
    let show = |src: &str, cutout: Value| {
        let elements = json!([
            whole("back", "rect", json!({ "fill": "#1ec81e" })),
            whole("picture", "image", json!({ "src": src, "cutout": cutout }))
        ]);
        let p = project(&dir, (W, H), elements, json!({ "fps": 10, "scenes": [{ "id": "a", "layout": "main", "length": 0.1 }] }));
        let (mut pictures, found) = export(&p);
        assert_eq!(found, []);
        pictures.remove(0)
    };
    let green = |picture: &Picture| {
        let is_green = |i: usize| picture.pixel(i % W, i / W)[1] > 150 && picture.pixel(i % W, i / W)[0] < 80;
        (0..W * H).filter(|i| is_green(*i)).count() as f64
    };
    let on = json!({ "box": around((120.0, 85.0), radius) });
    let plain = show("ball.png", json!({ "on": on }));
    let kept = (W * H) as f64 - green(&plain);
    let area = std::f64::consts::PI * radius * radius;
    assert!((kept / area - 1.0).abs() < 0.06, "{kept} points of a ball of {area}");
    near(plain.mark(YELLOW), (120.0, 85.0), 1.0, "the ball");
    // Four pixels wider all around, and four narrower.
    for (grow, wanted) in [(4.0, radius + 4.0), (-4.0, radius - 4.0)] {
        let kept = (W * H) as f64 - green(&show("ball.png", json!({ "on": on, "grow": grow })));
        assert!(((kept / std::f64::consts::PI).sqrt() - wanted).abs() < 2.0, "{grow}: {kept} points");
    }
    let face = show("face.png", json!("person"));
    let is_green = |(x, y): (usize, usize)| face.pixel(x, y)[1] > 150 && face.pixel(x, y)[0] < 80;
    assert!([(160, 60), (160, 90), (150, 120), (175, 110)].iter().all(|point| !is_green(*point)), "the face stays");
    assert!([(5, 5), (20, 90), (310, 90), (300, 10)].iter().all(|point| is_green(*point)), "the wall goes");
}

#[test]
fn wrong_values_are_told_with_their_place() {
    let dir = TempDir::new();
    ball((120.0, 85.0), 40.0).save(&dir.join("ball.png"));
    let errors = |cutout: Value| {
        let picture = whole("picture", "image", json!({ "src": "ball.png", "cutout": cutout }));
        let p = project(&dir, (W, H), json!([picture]), json!({ "scenes": [{ "id": "a", "layout": "main", "length": 0.5 }] }));
        check(&p).into_iter().filter(|one| one.severity == Severity::Error).map(|one| one.path).collect::<Vec<_>>()
    };
    for wrong in [
        json!("cat"),
        json!(true),
        json!({ "on": { "box": [0.9, 0.1, 0.5, 0.5] } }),
        json!({ "on": { "box": [0.1, 0.1, 0.0, 0.5] } }),
        json!({ "on": "person", "grow": 80 }),
        json!({ "on": "person", "soft": 1 }),
    ] {
        let found = errors(wrong.clone());
        assert!(
            !found.is_empty() && found.iter().all(|path| path.starts_with("template/layouts/main/elements/picture")),
            "{wrong}: {found:?}"
        );
    }
}
