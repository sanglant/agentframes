//! Blending, masks and motion blur, and that only what changed is painted again without anything looking different for it.
mod common;

use std::path::Path;

use agentframes::draw::Shared;
use agentframes::frame::SceneRenderer;
use agentframes::model::Film;
use agentframes::render;
use common::{ffmpeg, film, pixel, TempDir};
use serde_json::{json, Value};

const W: usize = 320;
const H: usize = 180;
const FRAMES: usize = 24;
/// Half of a frame, as with a shutter of 180 degrees.
const HALF: f64 = 1.0 / 60.0;

fn movie(nodes: Value) -> String {
    let scene = json!({ "id": "a", "first": 0, "frames": FRAMES, "phase": 0.0, "under": nodes, "over": [] });
    json!({ "width": W, "height": H, "fps": 30, "fonts": { "jost": "Jost.ttf" }, "scenes": [scene], "audio": [] }).to_string()
}

/// A node at this box that turns around its middle, with more said about it.
fn node(kind: &str, [x, y, w, h]: [i32; 4], more: Value) -> Value {
    let mut node = json!({ "kind": kind, "x": x, "y": y, "w": w, "h": h, "origin": [x + w / 2, y + h / 2] });
    node.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    node
}

fn rect(area: [i32; 4], fill: &str, more: Value) -> Value {
    let mut rect = node("rect", area, json!({ "fill": fill }));
    rect.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    rect
}

fn text(area: [i32; 4], text: &str, more: Value) -> Value {
    let mut node = node("text", area, json!({ "font": "jost", "size": area[3] * 3 / 4, "spans": [{ "text": text, "color": "#ffffff" }] }));
    node.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    node
}

fn tween(prop: &str, from: f64, to: f64, at: f64, dur: f64) -> Value {
    json!({ "prop": prop, "from": from, "to": to, "at": at, "dur": dur, "ease": "none" })
}

fn ground() -> Value {
    rect([0, 0, W as i32, H as i32], "#204060", json!({}))
}

fn shot(nodes: Value, seconds: f64) -> (TempDir, std::path::PathBuf) {
    let (film, dir) = film(&movie(nodes));
    let png = dir.join("out.png");
    render::still(&film, dir.path(), seconds, &png).unwrap();
    (dir, png)
}

#[track_caller]
fn near(got: [u8; 3], want: [u8; 3]) {
    assert!(got.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 5), "{got:?} is not {want:?}");
}

fn clip(dir: &Path) {
    let to = dir.join("clip.mp4");
    let tags = ["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv"];
    let make = ["-f", "lavfi", "-i", "testsrc2=s=160x90:r=30:d=1", "-pix_fmt", "yuv420p", "-c:v", "libx264", "-crf", "10"];
    ffmpeg(&[&make[..], &tags[..], &[to.to_str().unwrap()]].concat());
}

fn video(area: [i32; 4], more: Value) -> Value {
    let mut node = node("video", area, json!({ "src": "clip.mp4", "at": 0.1, "seconds": 0.5, "size": [160, 90] }));
    node.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    node
}

/// Every way in which something can move, hide or mix, each with a name.
fn cases() -> Vec<(&'static str, Value)> {
    let moved = json!([tween("x", -60.0, 90.0, 0.1, 0.4)]);
    let turned = json!([tween("rotation", -300.0, 0.0, 0.1, 0.5), tween("scale", 0.5, 1.4, 0.0, 0.5)]);
    let again = |yoyo: bool| json!({ "at": 0.0, "length": 0.2, "pause": 0.05, "times": 9, "yoyo": yoyo });
    let looped = |yoyo: bool| json!([{ "prop": "y", "from": 0, "to": 60, "at": 0, "dur": 0.2, "ease": "power2In", "again": again(yoyo) }]);
    let ball = |more: Value| rect([90, 60, 50, 50], "#f4a261", more);
    let card = |radius: i32, more: Value| {
        let blink =
            rect([110, 60, 20, 20], "#ffffff", json!({ "base": { "opacity": 0 }, "tweens": [tween("opacity", 0.0, 1.0, 0.3, 0.0)] }));
        let mut group = node(
            "group",
            [100, 50, 100, 70],
            json!({ "children": [rect([100, 50, 100, 70], "#e63946", json!({ "radius": radius })), text([104, 70, 90, 40], "Card", json!({})), blink] }),
        );
        group.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        group
    };
    let two = json!([ball(json!({ "tweens": moved })), rect([100, 40, 60, 60], "#80c0ff", json!({ "blend": "multiply" }))]);
    vec![
        ("a mixed colour over what moves", rect([60, 30, 120, 90], "#ff8040", json!({ "blend": "multiply" }))),
        ("a moving mixed colour", ball(json!({ "blend": "screen", "tweens": moved }))),
        (
            "a group that fades with mixed colours in it",
            node("group", [0, 0, 320, 180], json!({ "children": two, "tweens": [tween("opacity", 0.0, 1.0, 0.0, 0.4)] })),
        ),
        ("a moving mask", card(0, json!({ "mask": { "node": ball(json!({ "tweens": moved, "base": { "blur": 4 } })) } }))),
        (
            "a hole that moves and is blurred",
            card(0, json!({ "mask": { "node": ball(json!({ "tweens": moved, "shutter": HALF })), "invert": true } })),
        ),
        ("a video as a mask", card(10, json!({ "mask": { "node": video([90, 40, 120, 90], json!({})), "by": "light" } }))),
        (
            "a video in a mask with an effect",
            node(
                "group",
                [60, 30, 160, 90],
                json!({ "children": [video([60, 30, 160, 90], json!({}))], "mask": { "node": text([60, 40, 160, 80], "OK", json!({})) }, "effects": [{ "kind": "glow" }] }),
            ),
        ),
        ("a fast ball", ball(json!({ "tweens": moved, "shutter": HALF }))),
        (
            "a turning card with a shadow",
            card(0, json!({ "tweens": turned, "shutter": HALF, "drop": { "dy": 6, "blur": 20, "color": "#000000a0" } })),
        ),
        (
            "an effect on a turning card",
            card(10, json!({ "tweens": turned, "shutter": HALF * 2.0, "effects": [{ "kind": "glow" }, { "kind": "grain" }] })),
        ),
        (
            "something fast in something fast",
            node(
                "group",
                [60, 30, 100, 100],
                json!({ "children": [rect([60, 30, 100, 100], "#264653", json!({})), ball(json!({ "tweens": looped(true), "shutter": HALF }))], "tweens": moved, "shutter": HALF }),
            ),
        ),
        ("a loop that starts again", ball(json!({ "tweens": looped(false), "shutter": HALF }))),
        ("a fast video", video([80, 40, 120, 68], json!({ "tweens": moved, "shutter": HALF }))),
        ("a fast mixed colour", ball(json!({ "tweens": moved, "shutter": HALF, "blend": "difference" }))),
        (
            "a window of matt glass that moves",
            node(
                "group",
                [90, 40, 80, 80],
                json!({ "children": [node("cover", [90, 40, 80, 80], json!({ "amount": 6, "radius": 8 })), rect([90, 40, 80, 80], "#ffffff40", json!({ "radius": 8 }))], "tweens": moved, "shutter": HALF }),
            ),
        ),
        (
            "fast letters",
            node(
                "group",
                [40, 60, 200, 50],
                json!({ "children": [text([40, 60, 200, 50], "Letters", json!({ "tweens": [tween("y", 80.0, 0.0, 0.1, 0.2)], "shutter": HALF })), text([40, 110, 200, 50], "come", json!({ "tweens": [tween("y", 80.0, 0.0, 0.2, 0.2), tween("opacity", 0.0, 1.0, 0.2, 0.2)], "shutter": HALF }))] }),
            ),
        ),
        (
            "a fast ball in a transition",
            json!({ "kind": "passage", "x": 0, "y": 0, "w": W, "h": H, "how": { "kind": "iris" }, "before": [ground(), ball(json!({ "tweens": moved, "shutter": HALF }))], "after": [rect([0, 0, 320, 180], "#c0a060", json!({}))], "base": { "drawn": 0 }, "tweens": [tween("drawn", 0.0, 1.0, 0.2, 0.4)] }),
        ),
        ("a soft mask that rests", card(10, json!({ "stencil": { "kind": "star", "values": { "feather": 12, "w": 0.8 } } }))),
        (
            "a mask that moves",
            card(
                0,
                json!({ "stencil": { "kind": "rectangle", "values": { "h": 0.6 }, "changes": [{ "name": "x", "from": 0.1, "to": 0.9, "at": 0.1, "dur": 0.5, "ease": "none" }] } }),
            ),
        ),
        (
            "a soft hole that moves over a fast video",
            video(
                [80, 40, 120, 68],
                json!({ "tweens": moved, "shutter": HALF, "stencil": { "kind": "heart", "values": { "feather": 9, "invert": true }, "changes": [{ "name": "w", "from": 0, "to": 0.9, "at": 0.1, "dur": 0.5, "ease": "none" }] } }),
            ),
        ),
        ("effects that come and go", {
            let blur =
                json!({ "kind": "blur", "values": { "amount": 9 }, "during": { "from": 0.1, "to": 0.5, "fade_in": 0.1, "fade_out": 0.2 } });
            let glow = json!({ "kind": "glow", "during": { "from": 0.3 } });
            card(0, json!({ "effects": [blur, glow] }))
        }),
        (
            "an effect that starts on a turning card",
            card(
                10,
                json!({ "tweens": turned, "shutter": HALF, "effects": [{ "kind": "glow", "during": { "from": 0.3, "fade_in": 0.1 } }] }),
            ),
        ),
    ]
}

/// What changes everything below it by its effects.
fn adjust(area: [i32; 4], effects: Value, more: Value) -> Value {
    let mut node = node("adjust", area, json!({ "effects": effects, "ground": true }));
    node.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    node
}

/// Every way in which effects can change what lies below, each with a name.
fn adjusted() -> Vec<(&'static str, Value)> {
    let film = [0, 0, W as i32, H as i32];
    let moved = json!([tween("x", -60.0, 90.0, 0.1, 0.4)]);
    let turned = json!([tween("rotation", -90.0, 0.0, 0.1, 0.5), tween("scale", 0.5, 1.4, 0.0, 0.5)]);
    let some_time = json!({ "from": 0.2, "to": 0.6, "fade_in": 0.1, "fade_out": 0.1 });
    let blur = || json!([{ "kind": "blur", "values": { "amount": 8 } }]);
    let group = |children: Value, more: Value| {
        let mut group = node("group", [60, 30, 160, 100], json!({ "children": children }));
        group.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        group
    };
    let ball = || rect([90, 60, 50, 50], "#f4a261", json!({}));
    vec![
        ("a blur of a part", adjust([90, 40, 100, 80], blur(), json!({}))),
        ("a blur of everything", adjust(film, blur(), json!({}))),
        ("an effect that comes and goes", adjust(film, json!([{ "kind": "invert", "during": some_time }]), json!({}))),
        ("a grain that moves by itself", adjust([90, 40, 100, 80], json!([{ "kind": "grain" }, { "kind": "pixelate" }]), json!({}))),
        ("a part that moves", adjust([60, 40, 100, 80], blur(), json!({ "tweens": moved, "radius": 12 }))),
        (
            "a part that turns",
            adjust(
                [90, 40, 100, 80],
                json!([{ "kind": "halftone", "values": { "size": 6 } }]),
                json!({ "tweens": turned, "shutter": HALF }),
            ),
        ),
        (
            "a part with a soft mask",
            adjust(film, json!([{ "kind": "invert" }]), json!({ "stencil": { "kind": "circle", "values": { "feather": 20, "w": 0.4 } } })),
        ),
        ("a soft light", adjust(film, blur(), json!({ "blend": "screen", "base": { "opacity": 0.6 } }))),
        (
            "one that is alone in a group that fades",
            group(json!([adjust([60, 30, 160, 100], blur(), json!({}))]), json!({ "tweens": [tween("opacity", 0.0, 1.0, 0.1, 0.4)] })),
        ),
        (
            "one in a fast group with others",
            group(
                json!([ball(), adjust([60, 30, 60, 100], blur(), json!({ "ground": false }))]),
                json!({ "tweens": moved, "shutter": HALF }),
            ),
        ),
        (
            "one on something fast in a fast group",
            group(
                json!([
                    rect([60, 30, 40, 40], "#e63946", json!({ "tweens": moved, "shutter": HALF })),
                    adjust([60, 30, 60, 100], json!([{ "kind": "invert" }]), json!({ "ground": false }))
                ]),
                json!({ "tweens": [tween("y", 0.0, 60.0, 0.1, 0.3)], "shutter": HALF }),
            ),
        ),
        (
            "a transition with one on each side",
            json!({ "kind": "passage", "x": 0, "y": 0, "w": W, "h": H, "how": { "kind": "iris" },
                "before": [ground(), ball(), adjust(film, blur(), json!({}))], "after": [rect([0, 0, 320, 180], "#c0a060", json!({})), adjust([0, 0, 160, 180], json!([{ "kind": "invert" }]), json!({}))],
                "base": { "drawn": 0 }, "tweens": [tween("drawn", 0.0, 1.0, 0.2, 0.4)] }),
        ),
    ]
}

/// The pixels of these frames, each painted on the one before or each on its own.
fn painted(film: &Film, dir: &Path, scale: usize, is_new: bool) -> Vec<Vec<u8>> {
    let shared = Shared::default();
    let scene = &film.scenes[0];
    let open = |from: usize| SceneRenderer::new(film, scene, dir, scale, from..FRAMES, &shared).unwrap();
    let mut renderer = open(0);
    let frame = |i: usize| {
        if is_new && i > 0 {
            renderer = open(i);
        }
        renderer.advance(i).unwrap();
        renderer.pixels().to_vec()
    };
    (0..FRAMES).map(frame).collect()
}

#[test]
fn a_frame_looks_the_same_whatever_was_painted_before_it() {
    let mut bad = Vec::new();
    let mut check = |name: &str, nodes: Vec<Value>, scale: usize| {
        let (film, dir) = film(&movie(json!(nodes)));
        clip(dir.path());
        assert_eq!(render::validate(&film, dir.path()), Vec::<String>::new(), "{name}");
        let (run, single) = (painted(&film, dir.path(), scale, false), painted(&film, dir.path(), scale, true));
        for (i, (a, b)) in run.iter().zip(&single).enumerate() {
            let count = a.iter().zip(b).filter(|(a, b)| a != b).count();
            let most = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
            if count > 0 {
                let at = a.iter().zip(b).position(|(a, b)| a != b).unwrap();
                bad.push(format!(
                    "{name}, {scale} times the size, frame {i}: {count} bytes differ by at most {most}, first at {} {}",
                    at % (W * scale),
                    at / (W * scale)
                ));
            }
        }
        assert!(run.windows(2).any(|two| two[0] != two[1]), "{name}: nothing moves");
    };
    // Something always moves below, so that what lies above it is painted again in part. Where it would show, what rests has
    // straight sides, because Skia rounds a curved or slanted edge a little differently when only a part of it is
    // painted.
    let below = || rect([20, 70, 70, 70], "#2a9d8f", json!({ "tweens": [tween("x", 0.0, 200.0, 0.0, 0.8)] }));
    for (name, node) in cases() {
        check(name, vec![ground(), below(), node], 1);
    }
    let all: Vec<Value> = [ground(), below()].into_iter().chain(cases().into_iter().map(|(_, node)| node).take(16)).collect();
    check("all of them", all, 2);
    for (name, node) in adjusted() {
        check(name, vec![ground(), below(), node.clone()], 1);
        check(name, vec![ground(), below(), node, rect([0, 100, 320, 20], "#ffffff80", json!({}))], 2);
    }
    let all: Vec<Value> = [ground(), below()].into_iter().chain(adjusted().into_iter().map(|(_, node)| node).take(11)).collect();
    check("all that change what lies below", all, 1);
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

#[test]
fn colours_mix_with_what_lies_below() {
    let base = || rect([0, 0, 320, 180], "#808080", json!({}));
    let over = |blend: &str| rect([100, 40, 100, 100], "#ff8000", json!({ "blend": blend }));
    for (blend, want) in [
        ("multiply", [128, 64, 0]),
        ("screen", [255, 192, 128]),
        ("add", [255, 255, 128]),
        ("difference", [127, 0, 128]),
        ("darken", [128, 128, 0]),
        ("lighten", [255, 128, 128]),
    ] {
        let (_dir, png) = shot(json!([base(), over(blend)]), 0.0);
        near(pixel(&png, 150, 90), want);
        near(pixel(&png, 20, 90), [128, 128, 128]);
    }
    // Half of it, as if it lay on another film.
    let (_dir, png) =
        shot(json!([base(), rect([100, 40, 100, 100], "#ff8000", json!({ "blend": "multiply", "base": { "opacity": 0.5 } }))]), 0.0);
    near(pixel(&png, 150, 90), [128, 96, 64]);
}

#[test]
fn colours_mix_only_inside_of_their_group() {
    let red = || rect([100, 40, 50, 100], "#ff0000", json!({}));
    let mixed = || rect([100, 40, 100, 100], "#ffff00", json!({ "blend": "multiply" }));
    let group =
        |children: Value, opacity: f64| node("group", [0, 0, 320, 180], json!({ "children": children, "base": { "opacity": opacity } }));
    let base = || rect([0, 0, 320, 180], "#0000ff", json!({}));
    // On the red one it is red. Beside that nothing lies below it in the group, so it keeps its own colour.
    let (_dir, png) = shot(json!([base(), group(json!([red(), mixed()]), 1.0)]), 0.0);
    (near(pixel(&png, 125, 90), [255, 0, 0]), near(pixel(&png, 175, 90), [255, 255, 0]));
    // It does not jump when the group begins to fade.
    let (_dir, png) = shot(json!([base(), group(json!([red(), mixed()]), 0.99)]), 0.0);
    (near(pixel(&png, 125, 90), [252, 0, 3]), near(pixel(&png, 175, 90), [252, 252, 3]));
    // A group that holds nothing else is no ground, whether it fades or not.
    for (opacity, want) in [(1.0, [0, 0, 0]), (0.98, [0, 0, 5])] {
        let (_dir, png) = shot(json!([base(), group(json!([mixed()]), opacity)]), 0.0);
        near(pixel(&png, 175, 90), want);
    }
}

#[test]
fn a_mask_shows_and_hides() {
    let base = || rect([0, 0, 320, 180], "#0000ff", json!({}));
    let half = json!({ "linear": { "angle": 90, "stops": [[0, "#000000"], [1, "#ffffff"]] } });
    let masked = |mask: Value| {
        node("group", [100, 40, 100, 100], json!({ "children": [rect([100, 40, 100, 100], "#ff0000", json!({}))], "mask": mask }))
    };
    let points = |nodes: Value| {
        let (_dir, png) = shot(nodes, 0.0);
        [110, 150, 190].map(|x| pixel(&png, x, 90))
    };
    let (red, blue) = ([255, 0, 0], [0, 0, 255]);
    let window = || rect([130, 0, 40, 180], "#000000", json!({}));
    let seen = points(json!([base(), masked(json!({ "node": window() }))]));
    (near(seen[0], blue), near(seen[1], red), near(seen[2], blue));
    let seen = points(json!([base(), masked(json!({ "node": window(), "invert": true }))]));
    (near(seen[0], red), near(seen[1], blue), near(seen[2], red));
    // Black hides and white shows, whatever it covers.
    let light = node("rect", [100, 40, 100, 100], json!({ "fill": half }));
    let seen = points(json!([base(), masked(json!({ "node": light, "by": "light" }))]));
    assert!(seen[0][0] < 40 && seen[1][0].abs_diff(128) < 12 && seen[2][0] > 215, "{seen:?}");
    let seen = points(json!([base(), masked(json!({ "node": light, "by": "light", "invert": true }))]));
    assert!(seen[0][0] > 215 && seen[1][0].abs_diff(128) < 12 && seen[2][0] < 40, "{seen:?}");
    // The mask is seen itself nowhere, also not where there is no content.
    let seen = points(json!([base(), node("group", [100, 40, 100, 100], json!({ "children": [], "mask": { "node": window() } }))]));
    (near(seen[0], blue), near(seen[1], blue));
}

#[test]
fn what_moves_is_blurred_along_its_way() {
    let base = || rect([0, 0, 320, 180], "#000000", json!({}));
    // 1200 pixels a second for a sixtieth of one: every edge is 20 pixels wide.
    let ball = |more: Value| rect([-100, 40, 100, 100], "#ffffff", more);
    let fast = json!([tween("x", 0.0, 1200.0, 0.0, 1.0)]);
    let (_dir, png) = shot(json!([base(), ball(json!({ "tweens": fast, "shutter": HALF }))]), 0.2);
    let row: Vec<u8> = (120..260).map(|x| pixel(&png, x, 90)[0]).collect();
    let at = |x: usize| row[x - 120];
    assert!(at(128) < 8 && at(152) > 247 && at(228) > 247 && at(252) < 8, "{row:?}");
    assert!(at(140).abs_diff(128) < 14 && at(240).abs_diff(128) < 14, "{row:?}");
    assert!(row[10..30].windows(2).all(|two| two[1] >= two[0] && two[1] - two[0] < 24), "no single pictures: {row:?}");
    // What appears at once is there at once, and what stands is sharp.
    let sudden = json!([tween("x", 0.0, 200.0, 0.2, 0.0)]);
    let (_dir, png) = shot(json!([base(), ball(json!({ "tweens": sudden, "shutter": HALF }))]), 0.2);
    (near(pixel(&png, 102, 90), [255; 3]), near(pixel(&png, 97, 90), [0; 3]));
}

#[test]
fn a_shutter_costs_nothing_where_nothing_moves() {
    let card = |more: Value| rect([100, 40, 100, 100], "#ffffff", more);
    let painted = |node: Value| {
        let (film, dir) = film(&movie(json!([ground(), node])));
        let shared = Shared::default();
        let mut renderer = SceneRenderer::new(&film, &film.scenes[0], dir.path(), 1, 0..FRAMES, &shared).unwrap();
        (0..FRAMES).for_each(|i| renderer.advance(i).unwrap());
        renderer.painted_px
    };
    let early = |more: Value| {
        let mut own = json!({ "tweens": [tween("x", 0.0, 40.0, 0.0, 0.1)] });
        own.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        card(own)
    };
    let (without, with) = (painted(early(json!({}))), painted(early(json!({ "shutter": HALF }))));
    // One frame more, in which the blur goes away, and wider boxes on the way.
    assert!(with < without + 3 * 160 * 110, "{without} and {with} pixels");
}
